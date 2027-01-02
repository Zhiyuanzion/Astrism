//! Codex app-server v2. One process, one optional resume, one active turn.
//! The JSON-RPC id (not itemId) identifies the approval callback.
use astrism_adapter_runtime::{*, interactive::*};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, path::PathBuf, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, BufReader};
use tokio::process::Command;

pub(super) fn initialize() -> Value {
    json!({"id":1, "method":"initialize", "params":{
        "clientInfo":{"name":"astrism", "title":"Astrism", "version":env!("CARGO_PKG_VERSION")},
        "capabilities":{"experimentalApi":true, "requestAttestation":false, "requiredHumanApproval":true}
    }})
}

/// Single source of truth for slash commands actually implemented by Codex's app-server protocol adapter.
/// Keep strictly 1:1 with `parse_slash_command`; never advertise unimplemented commands.
pub(crate) const SUPPORTED_SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/compact", "压缩当前对话上下文（thread/compact/start）"),
    ("/review", "审查代码变更（review/start）"),
    ("/mcp", "查看已配置的 MCP 服务器状态（mcpServerStatus/list）"),
    ("/status", "查看会话、模型与配额状态"),
    ("/approvals", "查看当前审批与沙箱策略"),
    ("/diff", "查看当前 Git 变更差异"),
    ("/init", "为项目生成或更新 AGENTS.md"),
    ("/mention", "引用文件、目录或技能（@）"),
];

#[derive(Debug, Clone, PartialEq)]
enum SlashAction {
    Compact,
    Review(Value),
    Mcp,
    Status,
    Approvals,
    Diff(String),
    Mention,
}

fn parse_review_target(args: &str) -> Value {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return json!({"type": "uncommittedChanges"});
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let head = parts.next().unwrap_or("");
    let rest = parts.next().map(str::trim).unwrap_or("");
    if (head.eq_ignore_ascii_case("branch") || head.eq_ignore_ascii_case("base")) && !rest.is_empty() {
        return json!({"type": "baseBranch", "branch": rest});
    }
    if head.eq_ignore_ascii_case("commit") && !rest.is_empty() {
        return json!({"type": "commit", "sha": rest});
    }
    json!({"type": "custom", "instructions": trimmed})
}

fn parse_slash_command(prompt: &str, has_images: bool) -> (Option<SlashAction>, String) {
    if has_images {
        return (None, prompt.to_string());
    }
    let trimmed = prompt.trim();
    let Some(rest_after_slash) = trimmed.strip_prefix('/') else {
        return (None, prompt.to_string());
    };
    let mut parts = rest_after_slash.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
    let args = parts.next().map(str::trim).unwrap_or("");
    match cmd.as_str() {
        "compact" => (Some(SlashAction::Compact), trimmed.to_string()),
        "review" => (Some(SlashAction::Review(parse_review_target(args))), trimmed.to_string()),
        "mcp" => (Some(SlashAction::Mcp), trimmed.to_string()),
        "status" => (Some(SlashAction::Status), trimmed.to_string()),
        "approvals" => (Some(SlashAction::Approvals), trimmed.to_string()),
        "diff" => (Some(SlashAction::Diff(args.to_string())), trimmed.to_string()),
        "mention" => (Some(SlashAction::Mention), trimmed.to_string()),
        "init" => {
            let mut instruction = String::from(
                "请检查当前项目目录结构、技术栈、构建/测试命令与现有约定，在项目根目录生成或更新一份简洁实用的 AGENTS.md。",
            );
            if !args.is_empty() {
                instruction.push_str("\n\n补充要求：");
                instruction.push_str(args);
            }
            (None, instruction)
        }
        _ => (None, prompt.to_string()),
    }
}

fn run_git_diff_report(cwd: &str, extra_arg: &str) -> String {
    if cwd.trim().is_empty() {
        return "当前会话缺少工作目录，无法查看 Git 变更差异。".to_string();
    }
    let run_git = |args: &[&str]| -> Result<std::process::Output, String> {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(cwd).args(args);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        cmd.output().map_err(|e| format!("无法执行 git：{e}"))
    };
    let status = match run_git(&["status", "--short"]) {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return if err.is_empty() {
                "当前目录不是 Git 仓库或无法读取 Git 状态。".to_string()
            } else {
                format!("读取 Git 状态失败：{err}")
            };
        }
        Err(e) => return e,
    };
    let mut diff_args = vec!["diff"];
    if extra_arg == "--staged" || extra_arg == "--cached" || extra_arg == "staged" {
        diff_args.push("--cached");
    } else if !extra_arg.is_empty() && !extra_arg.starts_with('-') {
        diff_args.push(extra_arg);
    }
    let diff = run_git(&diff_args)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    if status.is_empty() && diff.trim().is_empty() {
        return "工作区干净，暂无未提交的 Git 变更。".to_string();
    }
    let mut out = String::new();
    if !status.is_empty() {
        out.push_str("### Git 状态\n```text\n");
        out.push_str(&status);
        out.push_str("\n```\n");
    }
    let trimmed_diff = diff.trim();
    if !trimmed_diff.is_empty() {
        const MAX_CHARS: usize = 12_000;
        let snippet: String = trimmed_diff.chars().take(MAX_CHARS).collect();
        let truncated = trimmed_diff.chars().count() > MAX_CHARS;
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("### Git 差异\n```diff\n");
        out.push_str(&snippet);
        if truncated {
            out.push_str("\n... (差异较长，已截断)");
        }
        out.push_str("\n```");
    }
    out
}

fn format_mcp_status(res: &Value) -> String {
    let servers = res["data"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if servers.is_empty() {
        return "当前未配置任何 Codex MCP 服务器。".to_string();
    }
    let mut lines = vec![
        "### Codex MCP 服务器状态".to_string(),
        String::new(),
        "| 服务器 | 状态 | 认证 | 工具数 |".to_string(),
        "| --- | --- | --- | ---: |".to_string(),
    ];
    for srv in servers {
        let name = str_val(&srv["name"]);
        let runtime = srv["runtimeStatus"].as_str().unwrap_or("unknown");
        let auth = srv["authStatus"].as_str().unwrap_or("unknown");
        let tool_count = srv["tools"].as_object().map(|m| m.len()).unwrap_or(0);
        let err = srv["toolsError"].as_str().filter(|s| !s.trim().is_empty());
        let status_cell = match err {
            Some(e) => format!("{runtime}（{e}）"),
            None => runtime.to_string(),
        };
        lines.push(format!("| `{name}` | {status_cell} | {auth} | {tool_count} |"));
    }
    lines.join("\n")
}

fn format_status_report(
    thread: &str,
    cwd: &str,
    model: &Value,
    effort: &Value,
    approval_policy: &str,
    sandbox_type: &str,
    rate_limits: Option<&Value>,
) -> String {
    let mut lines = vec![
        "### Codex 会话状态".to_string(),
        String::new(),
        format!("- **会话 ID**：`{thread}`"),
        format!("- **工作目录**：`{cwd}`"),
        format!("- **模型**：`{}`", model.as_str().unwrap_or("默认")),
        format!("- **思考强度**：`{}`", effort.as_str().unwrap_or("默认")),
        format!("- **审批策略**：`{approval_policy}`"),
        format!("- **沙箱模式**：`{sandbox_type}`"),
    ];
    if let Some(rl) = rate_limits {
        if let Some(plan) = rl["rateLimits"]["planType"].as_str().or_else(|| rl["planType"].as_str()) {
            lines.push(format!("- **订阅计划**：`{plan}`"));
        }
        if let Some(primary) = rl["rateLimits"]["primary"].as_object().or_else(|| rl["primary"].as_object()) {
            if let Some(used) = primary.get("usedPercent").and_then(Value::as_f64) {
                lines.push(format!("- **主窗口配额已用**：`{used:.0}%`"));
            }
        }
        if let Some(secondary) = rl["rateLimits"]["secondary"].as_object().or_else(|| rl["secondary"].as_object()) {
            if let Some(used) = secondary.get("usedPercent").and_then(Value::as_f64) {
                lines.push(format!("- **次窗口配额已用**：`{used:.0}%`"));
            }
        }
    }
    lines.join("\n")
}

pub(super) struct Codex {
    model: Value,
    effort: Value,
    inputs: Vec<Value>,
    slash: Option<SlashAction>,
    thread: String,
    turn: String,
    permissions: Option<(&'static str, &'static str, &'static str)>,
    effective_approval: String,
    effective_sandbox: String,
    waiting_for: i64,
    compacted: bool,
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
        let (slash, effective_prompt) = parse_slash_command(prompt, !images.is_empty());
        let mut inputs = vec![json!({"type":"text", "text":effective_prompt, "text_elements":[]})];
        inputs.extend(images.iter().map(|p| json!({"type":"localImage","path":p})));
        Self {
            model: json!(model.filter(|m| !m.is_empty() && !m.contains('/'))),
            effort: json!(effort.filter(|e| !e.is_empty() && *e != "default")),
            inputs,
            slash,
            thread: String::new(),
            turn: String::new(),
            permissions: None,
            effective_approval: String::new(),
            effective_sandbox: String::new(),
            waiting_for: 1,
            compacted: false,
            items: HashMap::new(),
            last_text: String::new(),
            tokens: Value::Null,
            context_usage: Value::Null,
        }
    }

    pub(super) fn with_permissions(mut self, mode: Option<&str>) -> Result<Self, String> {
        self.permissions = crate::flags::permission_policy(mode.unwrap_or("inherit"))?;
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

    fn finish_with_reply(&mut self, t: &mut Turn<'_>, reply: &str) -> Result<Option<Value>, String> {
        self.last_text = reply.to_string();
        t.log("assistant", reply, json!({"complete": true}));
        t.finish(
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
        })
    }

    fn response(&mut self, t: &mut Turn<'_>, event: &Value) -> Result<Option<Value>, String> {
        let id = event["id"].as_i64().ok_or("Codex 响应编号无效")?;
        if id != self.waiting_for || !(1..=3).contains(&id) {
            return Err("Codex 返回了未请求的响应，已停止本轮。".into());
        }
        // For /status, rateLimits read is best-effort; do not abort status output if unavailable.
        if !event["error"].is_null() {
            if id == 3 && matches!(self.slash, Some(SlashAction::Status)) {
                let report = format_status_report(
                    &self.thread,
                    &t.session.cwd,
                    &self.model,
                    &self.effort,
                    &self.effective_approval,
                    &self.effective_sandbox,
                    None,
                );
                return self.finish_with_reply(t, &report);
            }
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
                if !self.effort.is_string() {
                    self.effort = res["reasoningEffort"].clone();
                }
                self.effective_approval = res["approvalPolicy"].as_str().unwrap_or("默认").to_string();
                self.effective_sandbox = res["sandbox"]["type"]
                    .as_str()
                    .or_else(|| res["sandbox"].as_str())
                    .unwrap_or("默认")
                    .to_string();

                match self.slash.clone() {
                    Some(SlashAction::Compact) => {
                        if resume_id(t.session).is_none() {
                            return self.finish_with_reply(t, "当前为新对话，暂无可压缩的历史上下文。");
                        }
                        t.outbox.push(json!({
                            "id": 3,
                            "method": "thread/compact/start",
                            "params": { "threadId": self.thread }
                        }));
                    }
                    Some(SlashAction::Review(target)) => {
                        t.outbox.push(json!({
                            "id": 3,
                            "method": "review/start",
                            "params": {
                                "threadId": self.thread,
                                "target": target,
                                "delivery": "inline"
                            }
                        }));
                    }
                    Some(SlashAction::Mcp) => {
                        t.outbox.push(json!({
                            "id": 3,
                            "method": "mcpServerStatus/list",
                            "params": { "detail": "full" }
                        }));
                    }
                    Some(SlashAction::Status) => {
                        t.outbox.push(json!({
                            "id": 3,
                            "method": "account/rateLimits/read",
                            "params": {}
                        }));
                    }
                    Some(SlashAction::Approvals) => {
                        let msg = format!(
                            "### Codex 审批与沙箱策略\n\n- **当前审批策略**：`{}`\n- **当前沙箱模式**：`{}`\n\n可在输入框下方的权限下拉菜单中切换单次会话模式，或在「插件 → Codex」中修改默认权限策略。",
                            self.effective_approval, self.effective_sandbox
                        );
                        return self.finish_with_reply(t, &msg);
                    }
                    Some(SlashAction::Diff(arg)) => {
                        let report = run_git_diff_report(&t.session.cwd, &arg);
                        return self.finish_with_reply(t, &report);
                    }
                    Some(SlashAction::Mention) => {
                        return self.finish_with_reply(t, "请在输入框中直接输入 `@` 引用文件、目录、技能或 MCP 服务。");
                    }
                    None => {
                        let mut p = json!({"threadId": self.thread, "input": std::mem::take(&mut self.inputs)});
                        if self.effort.is_string() {
                            p["effort"] = self.effort.clone();
                        }
                        t.outbox.push(json!({"id":3, "method":"turn/start", "params":p}));
                    }
                }
            }
            3 => match self.slash {
                Some(SlashAction::Compact) => {
                    if let Some(tid) = res["turn"]["id"].as_str().filter(|s| !s.is_empty()) {
                        self.start_turn(&json!(tid))?;
                    }
                }
                Some(SlashAction::Mcp) => {
                    let report = format_mcp_status(res);
                    return self.finish_with_reply(t, &report);
                }
                Some(SlashAction::Status) => {
                    let report = format_status_report(
                        &self.thread,
                        &t.session.cwd,
                        &self.model,
                        &self.effort,
                        &self.effective_approval,
                        &self.effective_sandbox,
                        Some(res),
                    );
                    return self.finish_with_reply(t, &report);
                }
                _ => self.start_turn(&res["turn"]["id"])?,
            },
            _ => unreachable!(),
        }
        self.waiting_for += 1;
        Ok(None)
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
            scope: scope.to_owned(),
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
            .then(|| json!({"turn":self.turn, "model":item["model"],"requestedModel":self.model}));
        let (name, args) = match ty {
            "commandExecution" => (
                "shell",
                json!({"command":item["command"], "cwd":item["cwd"]}),
            ),
            "fileChange" => ("apply_patch", json!({"files": files})),
            "mcpToolCall" => (str_val(&item["tool"]), item["arguments"].clone()),
            "contextCompaction" => {
                if done {
                    self.compacted = true;
                }
                return;
            }
            "exitedReviewMode" if done => {
                if let Some(review) = item["review"].as_str().filter(|s| !s.trim().is_empty()) {
                    self.last_text = review.to_string();
                    t.log("assistant", review, json!({"complete":true,"itemId":id}));
                }
                return;
            }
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
        t.log(
            "tool",
            if done { &text } else { name },
            json!({
                "toolName":name, "toolCallId":id, "args":args, "files":files,"attributionContext":attribution,
                "phase":if done {"end"} else {"start"}, "isError": matches!(status,"failed"|"declined"|"cancelled"),
                "durationMs":item["durationMs"], "text":text,
            }),
        );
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
            return self.response(t, event);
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
            "thread/compacted" => {
                self.compacted = true;
            }
            "serverRequest/resolved" => t.cancel(&p["requestId"]),
            "turn/completed"
                if (!self.turn.is_empty() && str_val(&p["turn"]["id"]) == self.turn)
                    || (matches!(self.slash, Some(SlashAction::Compact)) && self.turn.is_empty()) =>
            {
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
                if matches!(self.slash, Some(SlashAction::Compact)) && self.last_text.trim().is_empty() {
                    let msg = if self.compacted {
                        "已完成 Codex 上下文压缩。"
                    } else {
                        "已触发 Codex 上下文压缩。"
                    };
                    self.last_text = msg.to_string();
                    t.log("assistant", msg, json!({"complete": true}));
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
    let mut child = native_command(&crate::adapter::Codex, None)?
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

pub(crate) async fn begin_turn(p: &Value) -> Reply {
    let cfg: AgentPluginConfig = decode(&p["config"])?;
    let session: AgentChatSession = decode(&p["session"])?;
    let mut cmd = Command::new("codex");
    if let Some(url) = p["url"].as_str() {
        cmd.args(crate::flags::mcp_args(url, &session.id));
    }
    if let Some(prompt) = p["system"].as_str() {
        cmd.args(crate::flags::developer_instructions_args(prompt));
    }
    cmd.args(crate::flags::fast_mode_args(cfg.setting_bool("fast_mode")));
    cmd.args(["app-server", "--stdio"]);
    let images: Vec<PathBuf> = decode(&p["images"])?;
    let protocol = Codex::new(
        text(p, "prompt")?,
        p["model"].as_str(),
        resolve_thinking(p["thinking"].as_str(), &cfg),
        &images,
    )
    .with_permissions(Some(resolve_permission_mode(p["mode"].as_str(), &cfg)))?;
    begin(p, protocol, &cmd, initialize())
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

pub(crate) async fn fork(p: &Value) -> Reply {
    let mut cmd = native_command(&crate::adapter::Codex, p["cli"].as_str())?;
    cmd.current_dir(text(p, "cwd")?).args(["app-server", "--stdio"]);
    Ok(json!(run(&mut cmd, text(p, "parent")?).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_codex_builtin_slash_commands() {
        assert_eq!(parse_slash_command("/compact", false).0, Some(SlashAction::Compact));
        assert_eq!(parse_slash_command("  /COMPACT now", false).0, Some(SlashAction::Compact));
        assert_eq!(
            parse_slash_command("/review", false).0,
            Some(SlashAction::Review(json!({"type": "uncommittedChanges"})))
        );
        assert_eq!(
            parse_slash_command("/review branch main", false).0,
            Some(SlashAction::Review(json!({"type": "baseBranch", "branch": "main"})))
        );
        assert_eq!(
            parse_slash_command("/review commit abc1234", false).0,
            Some(SlashAction::Review(json!({"type": "commit", "sha": "abc1234"})))
        );
        assert_eq!(
            parse_slash_command("/review check auth", false).0,
            Some(SlashAction::Review(json!({"type": "custom", "instructions": "check auth"})))
        );
        assert_eq!(parse_slash_command("/mcp", false).0, Some(SlashAction::Mcp));
        assert_eq!(parse_slash_command("/status", false).0, Some(SlashAction::Status));
        assert_eq!(parse_slash_command("/approvals", false).0, Some(SlashAction::Approvals));
        assert_eq!(parse_slash_command("/diff --staged", false).0, Some(SlashAction::Diff("--staged".into())));
        assert_eq!(parse_slash_command("/mention", false).0, Some(SlashAction::Mention));

        let (init_action, init_prompt) = parse_slash_command("/init focus on tests", false);
        assert_eq!(init_action, None);
        assert!(init_prompt.contains("AGENTS.md"));
        assert!(init_prompt.contains("focus on tests"));

        // Images disable slash interception so user prompts with images pass through untouched.
        assert_eq!(parse_slash_command("/compact", true).0, None);
    }

    #[test]
    fn formats_mcp_server_status_table() {
        let out = format_mcp_status(&json!({
            "data": [
                { "name": "github", "runtimeStatus": "connected", "authStatus": "oAuth", "tools": { "a": {}, "b": {} } },
                { "name": "broken", "runtimeStatus": "failed", "authStatus": "notLoggedIn", "tools": {}, "toolsError": "timeout" }
            ]
        }));
        assert!(out.contains("| `github` | connected | oAuth | 2 |"));
        assert!(out.contains("| `broken` | failed（timeout） | notLoggedIn | 0 |"));
    }
}
