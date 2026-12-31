//! Codex app-server v2. One process, one optional resume, one active turn.
//! The JSON-RPC id (not itemId) identifies the approval callback.
use super::*;

pub(super) fn initialize() -> Value {
    json!({"id":1, "method":"initialize", "params":{
        "clientInfo":{"name":"astrism", "title":"Astrism", "version":env!("CARGO_PKG_VERSION")},
        "capabilities":{"experimentalApi":true, "requestAttestation":false, "requiredHumanApproval":true}
    }})
}

/// Inject Astrism's loopback MCP server `-c` overrides and env vars into Codex.
pub(super) fn apply_mcp(
    cmd: &mut Command,
    session_id: &str,
    mcp: &crate::mcp_bridge::McpBridge,
) {
    mcp.apply_env(cmd, session_id);
    cmd.args(mcp.codex_mcp_args(session_id));
}

/// Inject Astrism's developer instructions override into Codex when enabled.
pub(super) fn apply_system_prompt(cmd: &mut Command, prompt: Option<&str>) {
    if let Some(text) = prompt.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(crate::plugins::agents::codex::developer_instructions_args(
            text,
        ));
    }
}

/// Inject Codex Fast Mode (`service_tier="fast"`) override when enabled.
pub(super) fn apply_fast_mode(cmd: &mut Command, enabled: bool) {
    cmd.args(crate::plugins::agents::codex::fast_mode_args(enabled));
}

pub(super) struct Codex {
    model: Value,
    effort: Value,
    inputs: Vec<Value>,
    thread: String,
    turn: String,
    permissions: Option<(&'static str, &'static str, &'static str)>,
    waiting_for: i64,
    items: HashMap<String, Value>,
    last_text: String,
    tokens: Value,
    context_usage: Value,
}

fn str_val(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

impl Codex {
    pub(super) fn new(
        prompt: &str,
        model: Option<&str>,
        effort: Option<&str>,
        images: &[PathBuf],
    ) -> Self {
        let mut inputs = vec![json!({"type":"text", "text":prompt, "text_elements":[]})];
        inputs.extend(images.iter().map(|p| json!({"type":"localImage","path":p})));
        Self {
            model: json!(model.filter(|m| !m.is_empty() && !m.contains('/'))),
            effort: json!(effort.filter(|e| !e.is_empty() && *e != "default")),
            inputs,
            thread: String::new(),
            turn: String::new(),
            permissions: None,
            waiting_for: 1,
            items: HashMap::new(),
            last_text: String::new(),
            tokens: Value::Null,
            context_usage: Value::Null,
        }
    }

    pub(super) fn with_permissions(mut self, mode: Option<&str>) -> Result<Self, String> {
        self.permissions =
            crate::plugins::agents::codex::permission_policy(mode.unwrap_or("inherit"))?;
        Ok(self)
    }

    fn start_turn(&mut self, v: &Value) -> Result<(), String> {
        let id = v
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Codex 未提供本轮编号")?;
        if !self.turn.is_empty() && id != self.turn {
            return Err("Codex 返回的轮次不匹配，已停止本轮。".into());
        }
        self.turn = id.into();
        Ok(())
    }

    fn response(&mut self, t: &mut Turn<'_>, event: &Value) -> Result<(), String> {
        let id = event["id"].as_i64().ok_or("Codex 响应编号无效")?;
        if id != self.waiting_for || !(1..=3).contains(&id) {
            return Err("Codex 返回了未请求的响应，已停止本轮。".into());
        }
        if !event["error"].is_null() {
            return Err(format!(
                "Codex：{}",
                event["error"]["message"].as_str().unwrap_or("请求失败")
            ));
        }
        let res = &event["result"];
        match id {
            1 => {
                t.outbox.push(json!({"method":"initialized", "params":{}}));
                // Apply explicit choices only to this chat process. CLI configuration stays intact.
                let mut p = json!({"cwd":t.session.cwd, "approvalsReviewer":"user"});
                if let Some((policy, sandbox, _)) = self.permissions {
                    p["approvalPolicy"] = json!(policy);
                    p["sandbox"] = json!(sandbox);
                }
                if self.model.is_string() {
                    p["model"] = self.model.clone();
                }
                let method = if let Some(sid) = resume_id(t.session) {
                    p["threadId"] = json!(sid);
                    p["excludeTurns"] = json!(true);
                    "thread/resume"
                } else {
                    "thread/start"
                };
                t.outbox.push(json!({"id":2, "method":method, "params":p}));
            }
            2 => {
                self.thread = res["thread"]["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Codex 未提供会话编号")?
                    .into();
                if resume_id(t.session).is_some_and(|sid| sid != self.thread) {
                    return Err("Codex 恢复了错误的会话，未发送消息。".into());
                }
                if res["approvalsReviewer"]
                    .as_str()
                    .is_some_and(|s| s != "user")
                {
                    return Err("当前 Codex 不支持人工审批，未发送消息。".into());
                }
                if let Some((policy, _, sandbox)) = self.permissions {
                    if res["approvalPolicy"] != policy || res["sandbox"]["type"] != sandbox {
                        return Err(
                            "Codex 未应用所选审批或沙箱模式，请检查本机限制。本轮未发送。".into(),
                        );
                    }
                }
                if res["model"].is_string() {
                    self.model = res["model"].clone();
                }
                let mut p =
                    json!({"threadId": self.thread, "input": std::mem::take(&mut self.inputs)});
                if self.effort.is_string() {
                    p["effort"] = self.effort.clone();
                } else {
                    self.effort = res["reasoningEffort"].clone();
                }
                t.outbox
                    .push(json!({"id":3, "method":"turn/start", "params":p}));
            }
            3 => self.start_turn(&res["turn"]["id"])?,
            _ => unreachable!(),
        }
        self.waiting_for += 1;
        Ok(())
    }

    fn approval(
        &self,
        t: &mut Turn<'_>,
        method: &str,
        id: &Value,
        p: &Value,
    ) -> Result<(), String> {
        let item_id = str_val(&p["itemId"]);
        if self.thread.is_empty()
            || self.turn.is_empty()
            || item_id.is_empty()
            || str_val(&p["threadId"]) != self.thread
            || str_val(&p["turnId"]) != self.turn
        {
            return Err("Codex 审批不属于当前会话或轮次，已阻止。".into());
        }
        let item = self.items.get(item_id).unwrap_or(&Value::Null);
        let cwd = p["cwd"]
            .as_str()
            .or_else(|| item["cwd"].as_str())
            .map(str::to_string);
        let mut reason = str_val(&p["reason"]).to_string();
        let mut session = None;
        let mut accept = Some(json!({"decision":"accept"}));
        let mut decline = json!({"decision":"decline"});
        let mut scope = "once";
        let (action, mut detail) = match method {
            "item/commandExecution/requestApproval" => {
                let command = p["command"]
                    .as_str()
                    .or_else(|| item["command"].as_str())
                    .unwrap_or("");
                let name = match str_val(&p["kind"]) {
                    "writeStdin" => "向现有终端输入",
                    _ => "执行命令",
                };
                let mut details = if command.trim().is_empty() { pretty(&p) } else { command.to_string() };
                for (key, label) in [
                    ("networkApprovalContext", "网络访问"),
                    ("additionalPermissions", "附加权限"),
                ] {
                    if !p[key].is_null() {
                        details.push_str(&format!("\n\n{label}：{}", pretty(&p[key])));
                    }
                }
                if p["availableDecisions"].as_array()
                    .is_none_or(|opts| opts.iter().any(|v| v == "acceptForSession")) {
                    session = Some(json!({"decision":"acceptForSession"}));
                }
                if let Some(options) = p["availableDecisions"].as_array() {
                    if !options.iter().any(|v| v == "accept") {
                        accept = None;
                    }
                    if !options.iter().any(|v| v == "decline") {
                        decline = json!({"decision":"cancel"});
                    }
                }
                (name, details)
            }
            "item/fileChange/requestApproval" => {
                let mut detail = patch_detail(&item["changes"]);
                if detail.trim().is_empty() {
                    detail = format!("Agent 未提供补丁。请求详情\n{}", pretty(&p));
                }
                session = Some(json!({"decision":"acceptForSession"}));
                if let Some(root) = p["grantRoot"].as_str() {
                    detail.push_str(&format!("\n会话写入范围：{root}"));
                }
                ("修改文件", detail)
            }
            "item/permissions/requestApproval" => {
                scope = "turn";
                let mut grant = p["permissions"].clone();
                if let Some(fields) = grant.as_object_mut() {
                    fields.retain(|_, v| !v.is_null());
                    accept = Some(json!({"permissions":grant, "scope":"turn"}));
                    session = Some(json!({"permissions":grant, "scope":"session"}));
                } else {
                    accept = None;
                }
                decline = json!({"permissions":{}, "scope":"turn"});
                ("申请本轮权限", pretty(&p["permissions"]))
            }
            _ => return Err("不支持的审批类型".into()),
        };
        if let Some(env) = p["environmentId"].as_str() {
            detail.push_str(&format!("\n\n执行环境：{env}"));
        }
        if let Some(callback) = p["approvalId"].as_str() {
            reason.push_str(&format!("\n回调：{callback}"));
        }
        t.request(Request {
            id: id.clone(),
            action: action.into(),
            detail,
            reason,
            cwd,
            scope,
            session: session.map(|value| json!({"id":id,"result":value})),
            accept: accept.map(|value| json!({"id":id,"result":value})),
            decline: json!({"id":id, "result":decline}),
        })
    }

    fn item(&mut self, t: &mut Turn<'_>, item: &Value, done: bool) {
        let id = str_val(&item["id"]);
        let ty = str_val(&item["type"]);
        let mut files = files(&item["changes"]);
        if ty == "fileChange" && done && str_val(&item["status"]) == "completed" {
            if let Some(app) = t.app {
                use tauri::Manager;
                let state = app.state::<crate::models::AppState>();
                if crate::plugins::trail::provenance::enabled(&state) {
                for file in &mut files {
                    let path = file["move_path"].as_str().or_else(||file["path"].as_str()).unwrap_or_default();
                    let hunks = file["diff"].as_str().map(crate::plugins::trail::provenance::fingerprints).unwrap_or_default();
                    let observed = crate::plugins::trail::provenance::record(&state.config_path, &t.session.cwd, path,
                        &t.session.agent, item["model"].as_str().map(str::to_owned), self.model.as_str().map(str::to_owned).or_else(|| t.session.model.clone()),
                        &t.session.id, Some(self.turn.clone()), id, hunks, "structured_file_change");
                    if let Some(source) = observed { file["attribution"] = source; }
                }
                }
            }
        }
        let (name, args) = match ty {
            "commandExecution" => (
                "shell",
                json!({"command":item["command"], "cwd":item["cwd"]}),
            ),
            "fileChange" => ("apply_patch", json!({"files": files})),
            "mcpToolCall" => (str_val(&item["tool"]), item["arguments"].clone()),
            "agentMessage" if done => {
                if let Some(text) = item["text"].as_str().filter(|s| !s.trim().is_empty()) {
                    self.last_text = text.to_string();
                    t.log("assistant", text, json!({"complete":true,"itemId":id}));
                }
                return;
            }
            _ => return,
        };
        if !done {
            self.items.insert(id.to_string(), item.clone());
        } else {
            self.items.remove(id);
        }
        let status = str_val(&item["status"]);
        let text = item["aggregatedOutput"]
            .as_str()
            .unwrap_or(status)
            .chars()
            .take(4096)
            .collect::<String>();
        t.log("tool", if done {&text} else {name}, json!({
            "toolName":name, "toolCallId":id, "args":args, "files":files,
            "phase":if done {"end"} else {"start"}, "isError": matches!(status,"failed"|"declined"|"cancelled"),
            "durationMs":item["durationMs"], "text":text,
        }));
    }
}

fn files(changes: &Value) -> Vec<Value> {
    changes.as_array().into_iter().flatten().filter_map(|f| {
        let path = f["path"].as_str()?;
        let kind = f["kind"]["type"].as_str().or_else(||f["kind"].as_str()).unwrap_or("update");
        Some(json!({"path":path, "kind":kind, "move_path":f["kind"].get("move_path").or_else(||f["kind"].get("movePath")).or_else(||f.get("movePath")), "diff":f["diff"]}))
    }).collect()
}

fn patch_detail(changes: &Value) -> String {
    let Some(changes) = changes.as_array() else {
        return String::new();
    };
    let mut blocks = Vec::new();
    for f in changes {
        let kind = match str_val(&f["kind"]["type"]) {
            "add" => "新增",
            "delete" => "删除",
            "update" => "更新",
            _ => return String::new(),
        };
        let path = str_val(&f["path"]);
        if path.is_empty() || !f["diff"].is_string() {
            return String::new();
        }
        let to = f["kind"]["move_path"]
            .as_str()
            .map(|s| format!(" → {s}"))
            .unwrap_or_default();
        blocks.push(format!("{kind}  {path}{to}\n{}", str_val(&f["diff"])));
    }
    blocks.join("\n\n")
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

impl Protocol for Codex {
    fn native_id(&self) -> &str {
        &self.thread
    }

    fn steer(&self, text: &str, id: u64) -> Result<SteerAction, String> {
        if self.thread.is_empty() || self.turn.is_empty() {
            return Err("Codex 尚未开始回复，请稍后插话".into());
        }
        Ok(SteerAction::AwaitTurnId {
            packet: json!({"id":id,"method":"turn/steer","params":{
                "threadId":self.thread, "expectedTurnId":self.turn,
                "input":[{"type":"text","text":text,"text_elements":[]}]
            }}),
            expected_turn_id: self.turn.clone(),
        })
    }

    fn receive(&mut self, t: &mut Turn<'_>, event: &Value) -> Result<Option<Value>, String> {
        let Some(method) = event["method"].as_str() else {
            self.response(t, event)?;
            return Ok(None);
        };
        let p = &event["params"];
        if let Some(id) = event.get("id") {
            match method {
                "item/commandExecution/requestApproval"
                | "item/fileChange/requestApproval"
                | "item/permissions/requestApproval" => self.approval(t, method, id, p)?,
                _ => {
                    // Never treat unknown user-input/MCP requests as consent.
                    t.outbox.push(json!({"id":id, "error":{"code":-32601,"message":"Unsupported client request"}}));
                }
            }
            return Ok(None);
        }
        if self.thread.is_empty() || str_val(&p["threadId"]) != self.thread {
            return Ok(None);
        }
        match method {
            "turn/started" => self.start_turn(&p["turn"]["id"])?,
            "serverRequest/resolved" => t.cancel(&p["requestId"]),
            "turn/completed" if !self.turn.is_empty() && str_val(&p["turn"]["id"]) == self.turn => {
                let v = &p["turn"];
                // On some versions a one-off denial interrupts rather than
                // continuing. Return the real thread ID even on the first turn.
                if v["status"] == "interrupted" && t.declined {
                    return Ok(Some(json!({
                        "agent_session_id": self.thread, "mode": "approval-denied",
                        "reply": "已拒绝这次请求，Codex 已结束本轮。此前执行的操作不会撤销。",
                        "actual_model": self.model, "actual_thinking": self.effort,
                        "context_usage": self.context_usage,
                    })));
                }
                if v["status"] != "completed" {
                    return Err(v["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex 本轮未完成。")
                        .to_string());
                }
                return t
                    .finish(
                        &self.last_text,
                        &self.thread,
                        &self.model,
                        &self.effort,
                        &self.tokens,
                        &Value::Null,
                    )
                    .map(|mut result| {
                        result["context_usage"] = self.context_usage.clone();
                        Some(result)
                    });
            }
            _ if self.turn.is_empty() || str_val(&p["turnId"]) != self.turn => (),
            "item/started" => self.item(t, &p["item"], false),
            "item/completed" => self.item(t, &p["item"], true),
            "turn/plan/updated" => t.log("plan", "", json!({"plan":p["plan"]})),
            "item/agentMessage/delta" => t.log(
                "assistant",
                str_val(&p["delta"]),
                json!({"delta":true,"itemId":p["itemId"]}),
            ),
            "thread/tokenUsage/updated" => {
                let usage = &p["tokenUsage"];
                let last = &usage["last"];
                self.tokens = last["outputTokens"].clone();
                if last["inputTokens"].is_u64() {
                    self.context_usage = json!({
                        "input":last["inputTokens"], "cached":last["cachedInputTokens"],
                        "output":last["outputTokens"], "window":usage["modelContextWindow"],
                        "source":"input", "model":self.model
                    });
                }
            }
            _ => (),
        }
        Ok(None)
    }
}

/// Query only the CLI catalog. Never start a thread or answer approval requests here.
pub(in crate::commands) async fn codex_models() -> Result<Vec<Value>, String> {
    let mut child = native_command("codex")?
        .args(["app-server", "--stdio"])
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("Codex stdin")?;
    let mut output = BufReader::new(child.stdout.take().ok_or("Codex stdout")?).lines();
    let query = async {
        send(&mut input, &initialize()).await?;
        let mut rows = Vec::new();
        let mut id = 1;
        let mut cursors = HashSet::new();
        while let Some(line) = output.next_line().await.map_err(|e| e.to_string())? {
            let event: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if event.get("method").is_some() || event["id"] != id {
                continue;
            }
            let result = event.get("result").ok_or("Codex 未返回模型目录")?;
            let cursor = if id == 1 {
                send(&mut input, &json!({"method":"initialized","params":{}})).await?;
                None
            } else {
                rows.extend(
                    result["data"]
                        .as_array()
                        .ok_or("无法解析模型目录")?
                        .iter()
                        .cloned(),
                );
                let Some(next) = result["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                    return Ok(rows);
                };
                if !cursors.insert(next.to_string()) {
                    return Err("Codex 模型列表分页重复".into());
                }
                Some(next.to_string())
            };
            id += 1;
            send(
                &mut input,
                &json!({"id":id,"method":"model/list",
                "params":{"limit":100,"includeHidden":false,"cursor":cursor}}),
            )
            .await?;
        }
        Err("Codex 模型目录请求中断".to_string())
    };
    let result = tokio::time::timeout(Duration::from_secs(8), query).await;
    drop(input);
    if tokio::time::timeout(Duration::from_millis(500), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result.map_err(|_| "Codex 模型目录请求超时".to_string())?
}

#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn codex_turn(
    app: &AppHandle,
    session: &AgentChatSession,
    prompt: &str,
    model: Option<&str>,
    thinking: Option<&str>,
    images: &[PathBuf],
    approval_mode: Option<&str>,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
    mcp: Option<&crate::mcp_bridge::McpBridge>,
    system_tools_prompt: Option<&str>,
    memory_prompt: Option<&str>,
) -> Result<Value, String> {
    let effective_mode =
        crate::plugins::agents::resolve_permission_mode(approval_mode, plugin_cfg);
    let effective_thinking =
        crate::plugins::agents::resolve_thinking(thinking, plugin_cfg);
    crate::commands::run_control::controlled(app, &session.id, async {
        let mut cmd = local_command_with_path(session, Some(&plugin_cfg.cli_path))?;
        if let Some(bridge) = mcp {
            apply_mcp(&mut cmd, &session.id, bridge);
        }
        if let Some(sys_prompt) = system_tools_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            apply_system_prompt(&mut cmd, Some(sys_prompt));
        }
        apply_fast_mode(&mut cmd, plugin_cfg.setting_bool("fast_mode"));
        let effective_prompt =
            crate::plugins::mirage::prepend_prompt_memory(prompt, memory_prompt);
        cmd.args(["app-server", "--stdio"]);
        run(
            app,
            session,
            cmd,
            Codex::new(&effective_prompt, model, effective_thinking, images)
                .with_permissions(Some(effective_mode))?,
            initialize(),
        )
        .await
    })
    .await
}
