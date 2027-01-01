//! Codex app-server v2. One process, one optional resume, one active turn.
//! The JSON-RPC id (not itemId) identifies the approval callback.
use astrism_adapter_runtime::{*,interactive::*};
use serde_json::{json,Value};
use std::{collections::HashMap,path::PathBuf,time::Duration};
use tokio::process::Command;
use std::collections::HashSet;
use tokio::io::{AsyncBufReadExt,AsyncRead, AsyncWrite,BufReader};


pub(super) fn initialize() -> Value {
    json!({"id":1, "method":"initialize", "params":{
        "clientInfo":{"name":"astrism", "title":"Astrism", "version":env!("CARGO_PKG_VERSION")},
        "capabilities":{"experimentalApi":true, "requestAttestation":false, "requiredHumanApproval":true}
    }})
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
            crate::flags::permission_policy(mode.unwrap_or("inherit"))?;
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
            scope:scope.to_owned(),
            session: session.map(|value| json!({"id":id,"result":value})),
            accept: accept.map(|value| json!({"id":id,"result":value})),
            decline: json!({"id":id, "result":decline}),
        })
    }

    fn item(&mut self, t: &mut Turn<'_>, item: &Value, done: bool) {
        let id = str_val(&item["id"]);
        let ty = str_val(&item["type"]);
        let files = files(&item["changes"]);
        let attribution = (ty == "fileChange" && done && str_val(&item["status"]) == "completed")
            .then(||json!({"turn":self.turn, "model":item["model"],"requestedModel":self.model}));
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
            "toolName":name, "toolCallId":id, "args":args, "files":files,"attributionContext":attribution,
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
pub(crate) async fn codex_models() -> Result<Vec<Value>, String> {
    let mut child = native_command(&crate::adapter::Codex,None)?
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


pub(crate) async fn begin_turn(p:&Value)->Reply{
    let cfg:AgentPluginConfig=decode(&p["config"])?;
    let session:AgentChatSession=decode(&p["session"])?;
    let mut cmd=Command::new("codex");
    if let Some(url)=p["url"].as_str(){cmd.args(crate::flags::mcp_args(url,&session.id));}
    if let Some(prompt)=p["system"].as_str(){cmd.args(crate::flags::developer_instructions_args(prompt));}
    cmd.args(crate::flags::fast_mode_args(cfg.setting_bool("fast_mode")));
    cmd.args(["app-server","--stdio"]);
    let images:Vec<PathBuf>=decode(&p["images"])?;
    let protocol=Codex::new(text(p,"prompt")?,p["model"].as_str(),resolve_thinking(p["thinking"].as_str(),&cfg),&images)
        .with_permissions(Some(resolve_permission_mode(p["mode"].as_str(),&cfg)))?;
    begin(p,protocol,&cmd,initialize())
}

async fn exchange(
    parent: &str,
    output: impl AsyncRead + Unpin,
    mut input: impl AsyncWrite + Unpin,
) -> Result<String, String> {
    let mut output = BufReader::new(output).lines();
    send(&mut input, &initialize()).await?;
    let mut expected = 1;
    while let Some(line) = output.next_line().await.map_err(|e| e.to_string())? {
        let packet: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if packet.get("method").is_some() {
            if packet.get("id").is_some() {
                return Err("创建分支时收到意外的交互请求，已停止。".into());
            }
            continue;
        }
        if packet["id"] != expected {
            return Err("Codex 分支响应编号不匹配".into());
        }
        if !packet["error"].is_null() {
            return Err(format!(
                "Codex：{}",
                packet["error"]["message"]
                    .as_str()
                    .unwrap_or("无法创建分支")
            ));
        }
        if expected == 1 {
            if !packet["result"].is_object() {
                return Err("Codex 初始化失败".into());
            }
            send(&mut input, &json!({"method":"initialized","params":{}})).await?;
            send(
                &mut input,
                &json!({"id":2,"method":"thread/fork","params":{
                    "threadId":parent, "excludeTurns":true
                }}),
            )
            .await?;
            expected = 2;
            continue;
        }
        let thread = &packet["result"]["thread"];
        let id = thread["id"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && *s != parent)
            .ok_or("Codex 没有返回独立的分支编号")?;
        if thread["forkedFromId"].as_str().is_some_and(|p| p != parent) {
            return Err("Codex 返回了另一会话的分支".into());
        }
        return Ok(id.into());
    }
    Err("创建分支时 Codex 连接中断".into())
}

pub(super) async fn run(command: &mut Command, parent: &str) -> Result<String, String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动 Codex：{e}"))?;
    let output = child.stdout.take().ok_or("无法读取 Codex 输出")?;
    let input = child.stdin.take().ok_or("无法写入 Codex 输入")?;
    let result =
        tokio::time::timeout(Duration::from_secs(30), exchange(parent, output, input)).await;
    if tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result.map_err(|_| "等待 Codex 创建分支超时，请先刷新列表查看结果".to_string())?
}


pub(crate) async fn fork(p:&Value)->Reply{
    let mut cmd=native_command(&crate::adapter::Codex,p["cli"].as_str())?;
    cmd.current_dir(text(p,"cwd")?).args(["app-server","--stdio"]);
    Ok(json!(run(&mut cmd,text(p,"parent")?).await?))
}
