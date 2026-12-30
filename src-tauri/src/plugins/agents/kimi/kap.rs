//! Kimi Agent Protocol for cross-agent collaboration. Uses Kimi's official
//! local server, credentials and native sessions, not model impersonation.
use crate::commands::{
    agent_engine::PreparedTurnContext,
    herdr::{hide_console, inject_proxy_env, inject_widened_path, AgentTurnResult, LspProcessTree},
};
use crate::models::{now_ms, AppState};
use reqwest::{Client, Method, Url};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, process::Stdio, sync::atomic::{AtomicU64, Ordering}, time::Duration};
use tokio::{io::{AsyncBufReadExt, BufReader}, process::{Child, Command}, time::timeout};

struct Kap {
    http: Client,
    origin: Url,
    token: String,
    child: Child,
    _tree: LspProcessTree,
}

impl Kap {
    async fn start(configured_path: &str) -> Result<Self, String> {
        let argv = super::adapter::resolve_launch(Some(configured_path))?;
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]).args(["web", "--json", "--port", "0", "--host", "127.0.0.1"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        hide_console(&mut cmd);
        inject_proxy_env(&mut cmd);
        inject_widened_path(&mut cmd);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().map_err(|_| "无法启动 Kimi Code KAP 本地服务")?;
        let tree = LspProcessTree::attach(&child)?;
        // Startup is distinct from the model turn, which has no wall-clock cap.
        let stdout = child.stdout.take().ok_or("KAP 缺少启动响应")?;
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        timeout(Duration::from_secs(45), reader.read_line(&mut line)).await
            .map_err(|_| "KAP 服务启动未响应")?.map_err(|_| "无法读取 KAP 服务启动响应")?;
        let ready: Value = serde_json::from_str(&line)
            .map_err(|_| "无法识别 KAP 启动响应，请升级 Kimi Code CLI（KAP 需要 2.7.0+）")?;
        let origin = Url::parse(ready["origin"].as_str().unwrap_or_default())
            .map_err(|_| "KAP 服务未返回本地地址")?;
        if origin.scheme() != "http" || origin.host_str() != Some("127.0.0.1")
            || origin.port().is_none() || !origin.username().is_empty() || origin.password().is_some()
            || origin.path() != "/" || origin.query().is_some() || origin.fragment().is_some()
        {
            return Err("KAP 服务未返回本机回环地址".into());
        }
        let token = ready["token"].as_str().filter(|s| !s.is_empty())
            .ok_or("KAP 服务未提供临时连接凭据")?.to_owned();
        if !ready["kimi_agent_protocol_version"].as_str().is_some_and(|s| s.starts_with("1.")) {
            return Err("此 Kimi Code CLI 未提供兼容的 KAP 1.x 协议".into());
        }
        // Never send the ephemeral local server bearer through a proxy or
        // follow redirects to another origin. Do not log the ready response.
        let http = Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10)).build()
            .map_err(|_| "无法初始化 KAP 本地连接")?;
        // The server's ready JSON is its sole stdout record in --json mode;
        // keep the pipe drained if a newer version emits further diagnostics.
        tokio::spawn(async move { let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await; });
        Ok(Self { http, origin, token, child, _tree: tree })
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = self.origin.join(path).map_err(|_| "KAP 请求路径无效")?;
        let mut request = self.http.request(method, url).bearer_auth(&self.token);
        if let Some(body) = body { request = request.json(&body); }
        let response = request.send().await.map_err(|_| "KAP 本地连接已断开，未自动重发")?;
        let status = response.status();
        let envelope: Value = response.json().await.map_err(|_| "KAP 返回了不可识别的响应")?;
        let code = envelope["code"].as_i64().unwrap_or(-1);
        if !status.is_success() || code != 0 {
            return Err(match code {
                40113 => "请先执行 kimi login，或在 Kimi Code 配置可用模型".into(),
                40901 => "Kimi Code 会话正在执行其他轮次，未提交重复消息".into(),
                40931 => "Kimi Code 会话正被另一个原生客户端持有，请先结束该会话的活动".into(),
                _ => {
                    let msg = envelope["msg"].as_str().unwrap_or("请求未完成");
                    format!("KAP 请求失败（{code}）：{}", msg.replace(&self.token, "[redacted]"))
                }
            });
        }
        Ok(envelope["data"].clone())
    }

    async fn shutdown(mut self) {
        let _ = timeout(Duration::from_secs(5), self.call(Method::POST, "/api/v1/shutdown", Some(json!({})))).await;
        let _ = timeout(Duration::from_secs(10), self.child.wait()).await;
    }
}

fn same_dir(a: &str, b: &str) -> bool {
    let normalize = |p: &str| {
        let path = Path::new(p).canonicalize().unwrap_or_else(|_| PathBuf::from(p));
        #[cfg(windows)]
        { path.to_string_lossy().replace('\\', "/").to_ascii_lowercase() }
        #[cfg(not(windows))]
        { path.to_string_lossy().into_owned() }
    };
    normalize(a) == normalize(b)
}

fn native_sid(value: &Value) -> Result<&str, String> {
    value.as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
        .ok_or_else(|| "KAP 未返回有效的原生会话 ID".into())
}

fn session_path(sid: &str, suffix: &str) -> String { format!("/api/v1/sessions/{sid}{suffix}") }

/// KAP's model ID is the local profile alias, not the provider's underlying
/// wire model name. Honor exact ACP aliases and KAP provider/alias selectors.
async fn model_alias(kap: &Kap, wanted: &str) -> Result<String, String> {
    let catalog = kap.call(Method::GET, "/api/v1/models", None).await?;
    let models = catalog["items"].as_array().ok_or("KAP 未公开模型列表")?;
    let mut exact = models.iter().filter_map(|m| {
        let alias = m["model"].as_str()?;
        let full = format!("{}/{}", m["provider"].as_str().unwrap_or_default(), alias);
        (wanted == alias || wanted == full).then_some(alias)
    });
    if let Some(alias) = exact.next() {
        if exact.next().is_none() { return Ok(alias.to_owned()); }
    }
    Err(format!("Kimi Code 未配置模型 {wanted}"))
}

async fn agent_config(kap: &Kap, cfg: &crate::plugins::agents::AgentPluginConfig, model: Option<&str>, thinking: Option<&str>) -> Result<Value, String> {
    let mut patch = json!({});
    if let Some(model) = model.filter(|s| !s.trim().is_empty()) {
        patch["model"] = json!(model_alias(kap, model).await?);
    }
    if let Some(level) = crate::plugins::agents::resolve_thinking(thinking, cfg) {
        patch["thinking"] = json!(level);
    }
    match crate::plugins::agents::resolve_permission_mode(None, cfg) {
        "inherit" => {}
        "default" => { patch["permission_mode"] = json!("manual"); patch["plan_mode"] = json!(false); }
        "plan" => { patch["plan_mode"] = json!(true); }
        mode @ ("auto" | "yolo") => { patch["permission_mode"] = json!(mode); patch["plan_mode"] = json!(false); }
        mode => return Err(format!("Kimi Code 不支持权限模式 {mode}")),
    }
    Ok(patch)
}

fn matching_turn<'a>(turns: &'a Value, prompt_id: &str) -> Option<&'a Value> {
    turns["turns"].as_array()?.iter().find(|row| {
        row["prompt_ids"].as_array().is_some_and(|ids| ids.iter().any(|id| id == prompt_id))
            || row["items"].as_array().is_some_and(|items| items.iter().any(|item|
                item["type"] == "user_message" && item["prompt_ids"].as_array()
                    .is_some_and(|ids| ids.iter().any(|id| id == prompt_id))))
    })
}

fn turn_result(turns: &Value, prompt_id: &str, session: &str) -> Result<AgentTurnResult, String> {
    let matching = matching_turn(turns, prompt_id).ok_or("KAP 未找到本次提交对应的轮次，未自动重发")?;
    if matching["status"] != "ended" || matching["outcome"] != "completed" {
        return Err(format!("Kimi Code 本轮未完成，原生会话：{session}"));
    }
    let mut result = AgentTurnResult { mode: "kap".into(), agent_session_id: Some(session.into()), ..Default::default() };
    for item in matching["items"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("assistant_message") => {
                if let Some(text) = item["text"].as_str() {
                    if !result.reply.is_empty() { result.reply.push_str("\n\n"); }
                    result.reply.push_str(text);
                }
                if let Some(model) = item["debug"]["model"].as_str() {
                    result.actual_model = Some(model.into());
                }
            }
            Some("reasoning") => {
                if let Some(text) = item["text"].as_str() { result.thinking_text.push_str(text); }
            }
            Some("tool_call") => result.tools.push(json!({
                "name": item["name"], "id": item["item_id"],
                "input": item["input"], "output": item["output"],
                "is_error": item["outcome"] == "failed" || item["error"].is_string(),
            })),
            _ => {}
        }
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn run(
    kap: &Kap, cwd: Option<&str>, native: Option<&str>, model: Option<&str>, thinking: Option<&str>,
    ephemeral: bool, prompt: &str, cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Result<AgentTurnResult, String> {
    let explicit_cwd = cwd.filter(|s| !s.trim().is_empty());
    let patch = agent_config(kap, cfg, model, thinking).await?;
    let native = native.filter(|s| !ephemeral && !s.trim().is_empty() && !s.starts_with("hub-"));
    let session = if let Some(native) = native {
        let raw = json!(native);
        let native = native_sid(&raw)?;
        let session = kap.call(Method::GET, &session_path(native, ""), None).await?;
        if session["id"] != native { return Err("KAP 返回了不同的原生会话".into()); }
        if let Some(cwd) = explicit_cwd {
            if !session["cwd"].as_str().is_some_and(|dir| same_dir(cwd, dir)) {
                return Err("Kimi Code 原生会话属于另一个工作目录".into());
            }
        }
        session
    } else {
        let neutral = std::env::temp_dir().to_string_lossy().into_owned();
        let cwd = explicit_cwd.unwrap_or(&neutral);
        let workspaces = kap.call(Method::GET, "/api/v1/workspaces", None).await?;
        let mut request = json!({"workspace_root": cwd});
        let existing = workspaces["items"].as_array().into_iter().flatten()
            .filter(|item| item["root"].as_str().is_some_and(|dir| same_dir(cwd, dir)))
            .min_by_key(|item| if item["kind"] == "managed" { 0 } else { 1 });
        if let Some(id) = existing.and_then(|item| item["id"].as_str()) {
            request["workspace_id"] = json!(id);
        }
        if patch.as_object().is_some_and(|m| !m.is_empty()) { request["agent_config"] = patch.clone(); }
        let session = kap.call(Method::POST, "/api/v1/sessions", Some(request)).await?;
        if !session["cwd"].as_str().is_some_and(|dir| same_dir(cwd, dir)) {
            return Err("KAP 未在请求的工作目录创建会话".into());
        }
        session
    };
    let sid = native_sid(&session["id"])?.to_owned();
    let mut confirmed_thinking = None;
    if native.is_some() && patch.as_object().is_some_and(|m| !m.is_empty()) {
        let profile = kap.call(Method::POST, &session_path(&sid, "/profile"), Some(json!({"agent_config":patch}))).await?;
        confirmed_thinking = profile["agent"]["thinking"].as_str().map(str::to_owned);
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let prompt_id = format!("astrism-{}-{}-{}", std::process::id(), now_ms(), NEXT.fetch_add(1, Ordering::Relaxed));
    let receipt = kap.call(Method::PUT, &session_path(&sid, &format!("/prompts/{prompt_id}")),
        Some(json!({"content":[{"type":"text","text":prompt}]}))).await?;
    if receipt["prompt_id"] != prompt_id || !(receipt["submitted"] == true ||
        matches!(receipt["status"].as_str(), Some("running" | "queued"))) {
        return Err(format!("KAP 未确认接收本次消息，原生会话：{sid}"));
    }
    loop {
        let wait = kap.call(Method::POST, &session_path(&sid, ":wait"), Some(json!({"timeout_ms":15000}))).await?;
        if wait["pending_interactions"].as_array().is_some_and(|v| !v.is_empty()) {
            // This caller has no user approval form. Do not forge permission
            // or answers. Keep the native ID so the user can continue in Kimi.
            let _ = kap.call(Method::POST, &session_path(&sid, ":cancel"), Some(json!({"include_background":false}))).await;
            return Err(format!("Kimi Code 本轮需要交互确认，可在原生会话 {sid} 中继续"));
        }
        if wait["timed_out"] == true || wait["session"]["activity"] == "turn" { continue; }
        // The temporary server must not be shut down while its native
        // background work is running. Galaxia cancellation still drops it.
        if wait["session"]["activity"] == "background" {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        break;
    }
    let mut before = None;
    loop {
        let mut suffix = "/agents/main/turns?page_size=20".to_owned();
        if let Some(ordinal) = before { suffix.push_str(&format!("&before_ordinal={ordinal}")); }
        let turns = kap.call(Method::GET, &session_path(&sid, &suffix), None).await?;
        if matching_turn(&turns, &prompt_id).is_some() || turns["has_more"] != true {
            let mut result = turn_result(&turns, &prompt_id, &sid)?;
            result.actual_thinking = confirmed_thinking;
            return Ok(result);
        }
        let next = turns["turns"].as_array().into_iter().flatten().filter_map(|row| row["ordinal"].as_u64()).min();
        if next.is_none() || before == next { return Err("KAP 未找到本次轮次".into()); }
        before = next;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn headless_turn(
    _state: &AppState, cwd: Option<&str>, native: Option<&str>, model: Option<&str>, thinking: Option<&str>,
    ephemeral: bool, prompt: &str, prepared: &PreparedTurnContext,
) -> Result<AgentTurnResult, String> {
    let text = crate::plugins::mirage::prepend_prompt_memory(prompt, prepared.memory_block.as_deref());
    let text = match prepared.system_prompt.as_deref() {
        Some(context) => format!("<astrism_context>\n{context}\n</astrism_context>\n\n{text}"),
        None => text,
    };
    let kap = Kap::start(prepared.plugin_cfg.cli_path.trim()).await?;
    let result = run(&kap, cwd, native, model, thinking, ephemeral, &text, &prepared.plugin_cfg).await;
    kap.shutdown().await;
    if let Ok(out) = &result {
        crate::agent_hooks::commit_session_turn_context(out.agent_session_id.as_deref().unwrap_or(""), prepared.memory_block.as_deref());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_the_submitted_native_prompt() {
        let rows = json!({"turns":[
            {"status":"ended","outcome":"completed","items":[
                {"type":"user_message","prompt_ids":["old"]},
                {"type":"assistant_message","text":"old reply"}]},
            {"status":"ended","outcome":"completed","items":[
                {"type":"user_message","prompt_ids":["new"]},
                {"type":"assistant_message","text":"new reply","debug":{"model":"fixture"}}]}
        ]});
        let result = turn_result(&rows, "new", "session_fixture").unwrap();
        assert_eq!(result.reply, "new reply");
        assert_eq!(result.actual_model.as_deref(), Some("fixture"));
        assert!(turn_result(&rows, "missing", "session_fixture").is_err());
        let tool_only = json!({"turns":[{"status":"ended","outcome":"completed",
            "prompt_ids":["new"],"items":[{"type":"tool_call","name":"read_file","outcome":"completed"}]}]});
        let result = turn_result(&tool_only, "new", "session_fixture").unwrap();
        assert!(result.reply.is_empty());
        assert_eq!(result.tools.len(), 1);
    }
}
