use super::*;

pub fn validate_terminal_id(terminal: &str) -> Result<&str, String> {
    let trimmed = terminal.trim();
    if trimmed.is_empty() {
        return Err("终端标识不能为空".to_string());
    }
    if trimmed.len() > 64
        || trimmed
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ';' | '|' | '$' | '`'))
    {
        return Err("终端标识包含非法字符".to_string());
    }
    Ok(trimmed)
}

/// Canonical agent key: `custom:omp` → `omp`, `Antigravity` → `antigravity`.
pub use crate::commands::agents::normalize_agent_key;

/// A Herdr machine can use different path separators from the desktop.
/// Only remove executable suffixes, so e.g. "codex.backup" stays distinct.
pub fn terminal_program_stem(raw: &str) -> &str {
    let name = raw.trim().rsplit(['/', '\\']).next().unwrap_or_default();
    if let Some((stem, ext)) = name.rsplit_once('.') {
        if !stem.is_empty() && ["exe", "cmd", "bat", "ps1", "com"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        {
            return stem;
        }
    }
    name
}

pub fn terminal_program(term: &Value) -> String {
    term["template"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| term["argv"][0].as_str())
        .map(|raw| terminal_program_stem(raw).to_lowercase())
        .unwrap_or_default()
}

/// Launch argv for an agent type; known agents get a model flag when set.

pub fn format_created_ms(ms: u64) -> String {
    // Local "MM-DD HH:MM" without pulling chrono in.
    let secs = ms / 1000;
    // Days since epoch → y/m/d via civil algorithm (Howard Hinnant).
    let days = (secs / 86_400) as i64;
    let rem = (secs % 86_400) as i64;
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);
    let z = days + 719_468;
    let _era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:02}-{:02} {:02}:{:02}", m, d, h, mi)
}

pub fn session_from_terminal(term: &Value) -> HerdrSession {
    let address = term["address"].as_str().unwrap_or("t0").to_string();
    let state = term["state"].as_str().unwrap_or("finished");
    let program = {
        let p = terminal_program(term);
        if p.is_empty() {
            "shell".to_string()
        } else {
            p
        }
    };
    let agent = normalize_agent_key(&program);
    let title = ["name", "title"]
        .iter()
        .find_map(|k| term[*k].as_str().map(str::to_string).filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| program.clone());
    let status = if state == "finished" {
        let reason = term["reason"].as_str().unwrap_or("exited");
        format!("finished ({reason})")
    } else {
        match term["status"]["state"].as_str() {
            Some(word) if !word.is_empty() => word.to_string(),
            _ => "live".to_string(),
        }
    };
    let labels = term["labels"].clone();
    let model = labels["model"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let created_ms = term["created_ms"].as_u64().unwrap_or_else(now_ms);
    HerdrSession {
        id: address,
        instance_id: None,
        exit_code: (state == "finished").then(|| term["exit_code"].as_i64()
            .or_else(|| term["exitCode"].as_i64())).flatten(),
        title,
        agent,
        model,
        status,
        project: term["cwd"].as_str().unwrap_or("-").to_string(),
        is_live: state == "live",
        updated_at: Some(format_created_ms(created_ms)),
        labels,
        raw: term.clone(),
    }
}

pub async fn herdr_request(
    state: &AppState,
    method: &str,
    params: Value,
    timeout: impl Into<Option<Duration>>,
) -> Result<Value, String> {
    let configured = state.config.read().await.herdr_hc_path.clone();
    state.herdr.request(&configured, method, params, timeout).await
}

/// Status inspection must never start a daemon, helper, or Agent. Reuse the
/// current RPC connection or connect directly to an already listening core.
/// Includes internal ACP relays solely for identity checks, not UI exposure.
pub async fn live_status_terminal_facts(state: &AppState) -> Result<Vec<Value>, String> {
    async fn read(state: &AppState) -> Result<Vec<Value>, String> {
        #[cfg(test)]
        if let Some(tx) = &state.herdr.fixture {
            let (reply, rx) = oneshot::channel();
            tx.send((json!({"method":"terminal.list","all":true}), reply)).map_err(|_| "fixture gone")?;
            let result = rx.await.map_err(|_| "fixture disconnected")?;
            return result["terminals"].as_array().cloned().ok_or("invalid terminal list".into());
        }
        let configured = state.config.read().await.herdr_hc_path.clone();
        state.herdr.passive_terminal_list(&HerdrTarget::current(&configured)).await
    }
    tokio::time::timeout(Duration::from_secs(5), read(state)).await
        .map_err(|_| "Herdr 状态查询超时".to_string())?
}

/// Start a terminal for an agent; returns its address.
pub async fn run_agent_terminal(
    state: &AppState,
    agent_type: &str,
    working_dir: Option<&str>,
    model: Option<&str>,
) -> Result<String, String> {
    if crate::commands::aureole_agent::is_native(agent_type) {
        return Err("Aureole 是应用内代理，请通过新建对话使用，不启动终端".into());
    }

    let custom_cmd = {
        let cfg = state.config.read().await;
        let custom = custom_agent_command(&cfg, agent_type);
        check_agent_dispatch_allowed_for(&state,&cfg, agent_type, custom.is_some())?;
        custom
    };
    let key = normalize_agent_key(agent_type);
    let mut argv = match custom_cmd {
        Some(cmd) => vec![cmd],
        None if crate::plugins::packages::adapters::find(state,agent_type).is_some()=>{
            let r=crate::plugins::packages::adapters::find(state,agent_type).ok_or("适配器已停用")?;
            crate::plugins::packages::adapters::request(&r,"agent.terminal",json!({"model":model,"config":crate::plugins::packages::adapters::config(&r)?})).await?
        },
        None => {
            let adapter = crate::commands::agents::adapter_for(agent_type);
            let cfg = state.config.read().await.plugins.agent_config(adapter.key());
            adapter.terminal_launch_with_config(model, &cfg)?
        },
    };
    if argv.is_empty() {
        argv.push(key.clone());
    }
    let mut params = json!({
        "argv": argv,
        "keep": true,
        "labels": {"panel": "hub", "agent": key},
    });
    if let Some(dir) = working_dir.map(str::trim).filter(|s| !s.is_empty()) {
        params["cwd"] = json!(dir);
    }
    let res = herdr_request(state, "terminal.run", params, Duration::from_secs(20)).await?;
    res["address"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("herdr terminal.run 未返回终端地址: {res}"))
}

