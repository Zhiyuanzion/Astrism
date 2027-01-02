//! Claude Code's SDK stream-json host permission channel. Preserve existing
//! project/CLI policy. Re-send the exact tool input only on explicit allow.
use astrism_adapter_runtime::{*,interactive::*};
use serde_json::{json,Value};
use std::{collections::HashMap,path::PathBuf,process::Stdio,time::Duration};
use tokio::process::Command;

use base64::{engine::general_purpose::STANDARD, Engine};

pub(super) fn configure_with_plugin(
    cmd: &mut Command,
    session: &AgentChatSession,
    model: Option<&str>,
    thinking: Option<&str>,
    permission_mode: Option<&str>,
    plugin_cfg: &astrism_adapter_runtime::AgentPluginConfig,
) -> Result<(), String> {
    cmd.args([
        "--print",
        "--verbose",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]);
    let (flags, envs) =
        crate::flags::build_cli_flags(permission_mode, thinking, plugin_cfg)?;
    cmd.args(flags);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    if let Some(sid) = resume_id(session) {
        if !sid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || sid.starts_with('-')
        {
            return Err("Claude 会话编号无效".into());
        }
        cmd.args(["--resume", sid]);
    }
    if let Some(m) = model.filter(|s| !s.is_empty()) {
        if m.starts_with('-') {
            return Err("Claude 模型名称无效".into());
        }
        cmd.args(["--model", m]);
    }
    Ok(())
}

pub(super) fn apply_system_prompt(cmd: &mut Command, prompt: Option<&str>) {
    if let Some(text) = prompt.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(["--append-system-prompt", text]);
    }
}

pub(super) async fn input(prompt: &str, images: &[PathBuf]) -> Result<Value, String> {
    let mut content = vec![json!({"type":"text","text":prompt})];
    let mut total = 0;
    for path in images {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|e| format!("读取图片失败：{e}"))?;
        total += bytes.len();
        if bytes.len() > 5 * 1024 * 1024 || total > 20 * 1024 * 1024 {
            return Err("Claude 图片过大，请将每张图缩小到 5 MiB 以内、合计 20 MiB 以内。".into());
        }
        let media = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            "image/gif"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err("Claude 不支持这张图片的格式".into());
        };
        content.push(json!({"type":"image","source":{"type":"base64", "media_type":media, "data":STANDARD.encode(bytes)}}));
    }
    Ok(
        json!({"type":"user", "message":{"role":"user","content":content}, "parent_tool_use_id":null, "session_id":""}),
    )
}

#[derive(Default)]
pub(super) struct Claude {
    session_id: String,
    model: Value,
    context_usage: Value,
    last_text: String,
    tools: HashMap<String, String>,
    streaming_tools: HashMap<u64, (String, String, String)>,
    thinking: String,
    requested_mode: String,
    effective_mode: Option<String>,
    /// `bypassPermissions` (YOLO) auto-approves the requests the CLI still
    /// forwards to its permission host (ask rules, protected paths, the
    /// dangerous-rm safety check) instead of surfacing approval cards.
    auto_allow: bool,
}

impl Claude {
    pub(super) fn with_auto_allow(mut self, auto_allow: bool) -> Self {
        self.auto_allow = auto_allow;
        self
    }

    pub(super) fn with_requested_mode(mut self, mode: &str) -> Self {
        self.requested_mode = mode.trim().to_string();
        self
    }
}

fn response(id: &Value, result: Value) -> Value {
    json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":result}})
}

fn request(t: &mut Turn<'_>, event: &Value, auto_allow: bool) -> Result<(), String> {
    let id = &event["request_id"];
    let req = &event["request"];
    if !id.as_str().is_some_and(|s| !s.is_empty()) {
        return Err("Claude 未提供有效的请求编号".into());
    }
    if req["subtype"] != "can_use_tool" {
        t.outbox.push(json!({"type":"control_response", "response":{
            "subtype":"error", "request_id":id, "error":"Unsupported host request"
        }}));
        return Ok(());
    }
    let tool = req["tool_name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Claude 缺少工具名称")?;
    let input = &req["input"];
    let mut accept = json!({"behavior":"allow", "updatedInput":input});
    if let Some(uid) = req["tool_use_id"].as_str() {
        accept["toolUseID"] = json!(uid);
    }
    if auto_allow {
        let reason = req["decision_reason"]
            .as_str()
            .or_else(|| req["description"].as_str())
            .unwrap_or("");
        let mut note = format!("YOLO 自动通过：使用 {tool}");
        if !reason.is_empty() {
            note.push_str(&format!("（{reason}）"));
        }
        t.log("approval", &note, json!({"tool":tool, "input":input}));
        t.outbox.push(response(id, accept));
        return Ok(());
    }
    let mut decline = json!({"behavior":"deny", "message":"用户拒绝了本次请求。"});
    decline["toolUseID"] = accept["toolUseID"].clone();
    let mut detail = serde_json::to_string_pretty(input).unwrap_or_default();
    if let Some(path) = req["blocked_path"].as_str() {
        detail.push_str(&format!("\n\n受限路径：{path}"));
    }
    if let Some(agent) = req["agent_id"].as_str() {
        detail.push_str(&format!("\n\n子代理：{agent}"));
    }
    let session = req["permission_suggestions"].as_array().filter(|rows| !rows.is_empty()).map(|rows| {
        let mut update = accept.clone();
        update["updatedPermissions"] = json!(rows);
        detail.push_str(&format!("\n\n始终允许将应用以下 Claude Code 规则（含保存位置）\n{}",
            serde_json::to_string_pretty(rows).unwrap_or_default()));
        response(id, update)
    });
    t.request(Request {
        id: id.clone(),
        action: format!("使用 {tool}"),
        detail,
        reason: req["decision_reason"]
            .as_str()
            .or_else(|| req["description"].as_str())
            .unwrap_or("")
            .into(),
        cwd: None,
        scope: if session.is_some() { "rules" } else { "once" }.to_owned(),
        session,
        accept: Some(response(id, accept)),
        decline: response(id, decline),
    })
}

impl Protocol for Claude {
    fn native_id(&self) -> &str {
        &self.session_id
    }

    fn steer(&self, text: &str, _id: u64) -> Result<SteerAction, String> {
        Ok(SteerAction::Immediate(json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{ "type": "text", "text": text }]
            },
            "parent_tool_use_id": null,
            "session_id": self.session_id,
        })))
    }

    fn receive(&mut self, t: &mut Turn<'_>, event: &Value) -> Result<Option<Value>, String> {
        let typ = event["type"].as_str().unwrap_or("");
        if let Some(sid) = event["session_id"].as_str().filter(|s| !s.is_empty()) {
            if (!self.session_id.is_empty() && self.session_id != sid)
                || resume_id(t.session).is_some_and(|id| id != sid)
            {
                return Err("Claude 会话编号不匹配，已停止本轮。".into());
            }
            self.session_id = sid.into();
        }
        match typ {
            "system" if event["subtype"] == "init" => {
                self.model = event["model"].clone();
                if let Some(cmds) = event["slash_commands"].as_array() {
                    crate::discovery::cache_runtime_slash_commands(cmds);
                }
                if let Some(actual) = event["permissionMode"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    self.effective_mode = Some(actual.to_string());
                    let requested = self.requested_mode.as_str();
                    if actual == "plan" && requested != "plan" {
                        let note = if requested == "bypassPermissions" {
                            "提示：当前请求的权限模式为 YOLO (bypassPermissions)，但 Claude Code 实际以 plan（仅规划）模式启动，可能受本机 ~/.claude/settings.json 的 defaultMode 或 disableBypassPermissionsMode 限制。"
                        } else {
                            "提示：Claude Code 实际以 plan（仅规划）模式启动，可能受本机 ~/.claude/settings.json 的 permissions.defaultMode 配置影响。"
                        };
                        t.log("system", note, json!({"requestedMode": requested, "effectiveMode": actual}));
                    } else if requested == "bypassPermissions" && actual != "bypassPermissions" {
                        let note = format!(
                            "提示：当前请求的权限模式为 YOLO (bypassPermissions)，但 Claude Code 实际以 {actual} 模式启动，请检查本机 ~/.claude/settings.json 是否设置了 disableBypassPermissionsMode。"
                        );
                        t.log("system", &note, json!({"requestedMode": requested, "effectiveMode": actual}));
                    }
                }
            }
            "system" if event["subtype"] == "api_error" => {
                let err_msg = event["error"]["formatted"]
                    .as_str()
                    .or_else(|| event["error"]["message"].as_str())
                    .or_else(|| event["message"].as_str())
                    .unwrap_or("API 请求失败")
                    .trim();
                let short_err: String = err_msg
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(160)
                    .collect();
                let attempt = event["retryAttempt"].as_u64().unwrap_or(0);
                let retry_ms = event["retryInMs"].as_u64().unwrap_or(0);
                let status = if attempt > 0 && retry_ms > 0 {
                    format!(
                        "API 错误（第 {attempt} 次重试，{:.1}s 后）：{short_err}",
                        retry_ms as f64 / 1000.0
                    )
                } else if attempt > 0 {
                    format!("API 错误（第 {attempt} 次重试）：{short_err}")
                } else {
                    format!("API 错误：{short_err}")
                };
                t.log(
                    "progress",
                    &status,
                    json!({
                        "apiError": true,
                        "status": event["error"]["status"],
                        "retryAttempt": attempt,
                        "retryInMs": retry_ms,
                    }),
                );
            }
            "control_request" => request(t, event, self.auto_allow)?,
            "control_cancel_request" => t.cancel(&event["request_id"]),
            "stream_event" if event["event"]["delta"]["type"] == "text_delta" => {
                if let Some(text) = event["event"]["delta"]["text"].as_str() {
                    t.log("assistant", text, json!({"delta":true}));
                }
            }
            "stream_event" if event["event"]["delta"]["type"] == "thinking_delta" => {
                if let Some(text) = event["event"]["delta"]["thinking"].as_str().filter(|t| !t.is_empty()) {
                    self.thinking.push_str(text);
                    t.log("thinking", text, json!({"delta":true}));
                }
            }
            "stream_event" if event["event"]["type"] == "content_block_start"
                && event["event"]["content_block"]["type"] == "tool_use" =>
            {
                let idx = event["event"]["index"].as_u64().unwrap_or(0);
                let blk = &event["event"]["content_block"];
                let id = blk["id"].as_str().unwrap_or("").to_string();
                let name = blk["name"].as_str().unwrap_or("tool").to_string();
                if !id.is_empty() {
                    self.tools.insert(id.clone(), name.clone());
                    self.streaming_tools
                        .insert(idx, (id.clone(), name.clone(), String::new()));
                    t.log(
                        "tool",
                        &name,
                        json!({
                            "phase": "start",
                            "toolName": name,
                            "toolCallId": id,
                            "args": blk.get("input").cloned().unwrap_or_else(|| json!({}))
                        }),
                    );
                }
            }
            "stream_event" if event["event"]["type"] == "content_block_delta"
                && event["event"]["delta"]["type"] == "input_json_delta" =>
            {
                let idx = event["event"]["index"].as_u64().unwrap_or(0);
                if let Some(partial) = event["event"]["delta"]["partial_json"].as_str() {
                    if let Some((_, _, buf)) = self.streaming_tools.get_mut(&idx) {
                        buf.push_str(partial);
                    }
                }
            }
            "stream_event" if event["event"]["type"] == "content_block_stop" => {
                let idx = event["event"]["index"].as_u64().unwrap_or(0);
                if let Some((id, name, buf)) = self.streaming_tools.remove(&idx) {
                    let args = serde_json::from_str::<Value>(buf.trim()).unwrap_or_else(|_| json!({}));
                    t.log(
                        "tool",
                        &name,
                        json!({
                            "phase": "update",
                            "toolName": name,
                            "toolCallId": id,
                            "args": args
                        }),
                    );
                }
            }
            "assistant" | "user" => {
                if typ == "assistant" && event["message"]["model"].is_string() {
                    self.model = event["message"]["model"].clone();
                }
                if typ == "assistant" && event["message"]["usage"]["input_tokens"].is_u64() {
                    self.context_usage = crate::flags::claude_usage(
                        &event["message"]["usage"], &Value::Null,
                    );
                    self.context_usage["model"] = self.model.clone();
                    self.context_usage["source"] = json!("input");
                }
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") if typ == "assistant" => {
                            if let Some(text) = block["text"].as_str() {
                                self.last_text = text.into();
                            }
                        }
                        // Older CLIs without partial messages only report the
                        // finished block; skip it when deltas already streamed.
                        Some("thinking") if typ == "assistant" => {
                            if let Some(text) = block["thinking"].as_str().filter(|t| !t.trim().is_empty()) {
                                if !self.thinking.contains(text.trim()) {
                                    self.thinking.push_str(text);
                                    t.log("thinking", text, json!({"complete":true}));
                                }
                            }
                        }
                        Some("tool_use") if typ == "assistant" => {
                            let id = block["id"].as_str().unwrap_or("");
                            let name = block["name"].as_str().unwrap_or("tool");
                            let already_started = !id.is_empty() && self.tools.contains_key(id);
                            self.tools.insert(id.into(), name.into());
                            t.log("tool", name, json!({
                                "phase": if already_started { "update" } else { "start" },
                                "toolName": name,
                                "toolCallId": id,
                                "args": block["input"]
                            }));
                        }
                        Some("tool_result") if typ == "user" => {
                            let id = block["tool_use_id"].as_str().unwrap_or("");
                            if let Some(name) = self.tools.remove(id) {
                                let text: String = block["content"]
                                    .as_str()
                                    .unwrap_or("")
                                    .chars()
                                    .take(4096)
                                    .collect();
                                t.log("tool", &text, json!({
                                    "phase":"end","toolName":name,"toolCallId":id,"text":text,"isError":block["is_error"]
                                }));
                            }
                        }
                        _ => (),
                    }
                }
            }
            "result" => {
                let reply = event["result"].as_str().filter(|s| !s.trim().is_empty());
                if event["is_error"] == true || event["subtype"] != "success" {
                    return Err(reply
                        .or_else(|| event["errors"][0].as_str())
                        .unwrap_or("Claude 本轮未完成。")
                        .into());
                }
                if self.session_id.is_empty() {
                    return Err("Claude 未提供会话编号。".into());
                }
                return t
                    .finish(
                        reply.unwrap_or(&self.last_text),
                        &self.session_id,
                        &self.model,
                        &Value::Null,
                        &event["usage"]["output_tokens"],
                        &event["total_cost_usd"],
                    )
                    .map(|mut result| {
                        result["thinking_text"] = json!(self.thinking);
                        if let Some(model) = self.context_usage["model"].as_str() {
                            let window = event["modelUsage"][model]["contextWindow"].clone();
                            self.context_usage["window"] = window;
                        }
                        result["context_usage"] = self.context_usage.clone();
                        result["turn_usage"] = crate::flags::claude_usage(&event["usage"], &event["total_cost_usd"]);
                        Some(result)
                    });
            }
            _ => (),
        }
        Ok(None)
    }
}

pub(crate) async fn begin_turn(p:&Value)->Reply{
    let cfg:AgentPluginConfig=decode(&p["config"])?;
    let session:AgentChatSession=decode(&p["session"])?;
    let mut cmd=Command::new("claude");
    if let Some(file)=p["file"].as_str(){cmd.args(crate::flags::mcp_args(std::path::Path::new(file)));}
    configure_with_plugin(&mut cmd,&session,p["model"].as_str(),p["thinking"].as_str(),p["mode"].as_str(),&cfg)?;
    apply_system_prompt(&mut cmd,p["system"].as_str());
    let mode=resolve_permission_mode(p["mode"].as_str(),&cfg);
    let protocol=Claude::default().with_requested_mode(mode).with_auto_allow(mode=="bypassPermissions");
    let images:Vec<PathBuf>=decode(&p["images"])?;
    begin(p,protocol,&cmd,input(text(p,"prompt")?,&images).await?)
}

/// Native forked prediction with the session's ACL and prompt prefix.
pub(crate) async fn sample(p:&Value)->Reply{
    let session:&AgentChatSession=&decode(&p["session"])?;
    let plugin_cfg:&AgentPluginConfig=&decode(&p["config"])?;
    let model=p["model"].as_str();
    let prompt=text(p,"prompt")?;
    let permission_mode=p["mode"].as_str();
    let thinking=p["thinking"].as_str();
    let system_tools_prompt=p["system"].as_str();
    let timeout_secs=decode(&p["timeout"])?;
    let answer=async {
    let sid = resume_id(session)
        .ok_or_else(|| "当前 Claude 对话尚未建立会话，跳过预测".to_string())?;
    if !sid
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || sid.starts_with('-')
    {
        return Err("Claude 会话编号无效".into());
    }
    let mut cmd=native_command(&crate::adapter::Claude,Some(&plugin_cfg.cli_path))?;
    cmd.current_dir(&session.cwd);
    if let Some(file)=p["file"].as_str(){cmd.args(crate::flags::mcp_args(std::path::Path::new(file)));}
    if let Some(env)=p["env"].as_object(){for(k,v)in env{if let Some(v)=v.as_str(){cmd.env(k,v);}}}
    cmd.args([
        "-p",
        "--output-format",
        "json",
        "--resume",
        sid,
        "--fork-session",
        "--no-session-persistence",
    ]);
    let (flags, envs) =
        crate::flags::build_cli_flags(permission_mode, thinking, plugin_cfg)?;
    cmd.args(flags);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('-')) {
        cmd.args(["--model", m]);
    }
    if let Some(sys_prompt) = system_tools_prompt
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        apply_system_prompt(&mut cmd, Some(sys_prompt));
    }
    cmd.stdin(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 Claude 预测进程：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let output=tokio::time::timeout(Duration::from_secs(timeout_secs),child.wait_with_output()).await
        .map_err(|_|"Claude 预测超时，已取消".to_string())?.map_err(|e|format!("等待 Claude 预测失败：{e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Claude 预测返回错误：{}", stderr.trim().chars().take(200).collect::<String>()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Ok(event) = serde_json::from_str::<Value>(stdout.trim()) {
        if event["type"] == "result" && event["is_error"] != true {
            return Ok(event["result"].as_str().unwrap_or_default().trim().to_string());
        }
    }
    Ok(stdout.trim().to_string())

}.await?;
    Ok(json!(answer))
}
