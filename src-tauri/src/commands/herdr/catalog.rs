use super::*;

pub(crate) fn home_dir_path() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub(crate) fn read_json_file(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn strip_ansi_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn redact_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        let lower = rest.to_ascii_lowercase();
        let scheme_len = ["https://", "http://", "wss://", "ws://"]
            .into_iter()
            .find(|s| lower.starts_with(s))
            .map(str::len);
        if let Some(len) = scheme_len {
            out.push_str("[url]");
            i += len;
            while i < input.len() {
                let ch = input[i..].chars().next().unwrap();
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',' | ';') {
                    break;
                }
                i += ch.len_utf8();
            }
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_token_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '+' | '/' | '=')
}

fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        let lower = rest.to_ascii_lowercase();

        // Bearer <token>
        if lower.starts_with("bearer ") && (i == 0 || !input[..i].chars().next_back().unwrap_or(' ').is_ascii_alphanumeric()) {
            let prefix_len = "bearer ".len();
            out.push_str(&rest[..prefix_len]);
            i += prefix_len;
            while i < input.len() && input[i..].chars().next().unwrap().is_whitespace() {
                let ch = input[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
            let start = i;
            while i < input.len() && is_token_char(input[i..].chars().next().unwrap()) {
                i += input[i..].chars().next().unwrap().len_utf8();
            }
            if i > start {
                out.push_str("[redacted]");
            }
            continue;
        }

        // key=value / key: value for common secret names
        let key_match = [
            "api_key",
            "api-key",
            "apikey",
            "access_token",
            "auth_token",
            "token",
            "secret",
            "password",
            "authorization",
        ]
        .into_iter()
        .find(|k| lower.starts_with(k));
        if let Some(key) = key_match {
            let prev_ok = i == 0 || {
                let prev = input[..i].chars().next_back().unwrap();
                !prev.is_ascii_alphanumeric() && prev != '_' && prev != '-'
            };
            if prev_ok {
                let after = &rest[key.len()..];
                let sep_len = if let Some(stripped) = after.strip_prefix('=') {
                    let ws = stripped.len() - stripped.trim_start().len();
                    Some(1 + ws)
                } else if let Some(stripped) = after.strip_prefix(':') {
                    let ws = stripped.len() - stripped.trim_start().len();
                    Some(1 + ws)
                } else {
                    None
                };
                if let Some(sep_len) = sep_len {
                    let head_len = key.len() + sep_len;
                    let val_slice = &rest[head_len..];
                    let val_lower = val_slice.to_ascii_lowercase();
                    if key == "authorization"
                        && (val_lower.starts_with("bearer ") || val_lower.starts_with("basic "))
                    {
                        let scheme_len = val_slice.find(' ').unwrap_or(0) + 1;
                        out.push_str(&rest[..head_len + scheme_len]);
                        i += head_len + scheme_len;
                        while i < input.len() && input[i..].chars().next().unwrap().is_whitespace() {
                            let ch = input[i..].chars().next().unwrap();
                            out.push(ch);
                            i += ch.len_utf8();
                        }
                        let val_start = i;
                        while i < input.len() && is_token_char(input[i..].chars().next().unwrap()) {
                            i += input[i..].chars().next().unwrap().len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                        continue;
                    }
                    out.push_str(&rest[..head_len]);
                    i += head_len;
                    if let Some(q) = input[i..].chars().next().filter(|c| *c == '"' || *c == '\'') {
                        out.push(q);
                        i += q.len_utf8();
                        let val_start = i;
                        while i < input.len() && !input[i..].starts_with(q) {
                            i += input[i..].chars().next().unwrap().len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                        if i < input.len() {
                            out.push(q);
                            i += q.len_utf8();
                        }
                    } else {
                        let val_start = i;
                        while i < input.len() {
                            let ch = input[i..].chars().next().unwrap();
                            if ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | ';' | ')' | ']' | '}') {
                                break;
                            }
                            i += ch.len_utf8();
                        }
                        if i > val_start {
                            out.push_str("[redacted]");
                        }
                    }
                    continue;
                }
            }
        }

        // Prefixed API keys (sk-, AIza, ghp_, gho_, xoxb-, AKIA)
        let prefixed = ["sk-", "AIza", "ghp_", "gho_", "xoxb-", "AKIA"]
            .into_iter()
            .find(|p| rest.starts_with(p));
        if let Some(prefix) = prefixed {
            let prev_ok = i == 0 || !is_token_char(input[..i].chars().next_back().unwrap());
            if prev_ok {
                let mut end = i + prefix.len();
                while end < input.len() {
                    let ch = input[end..].chars().next().unwrap();
                    if !(ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
                        break;
                    }
                    end += ch.len_utf8();
                }
                if end - (i + prefix.len()) >= 8 {
                    out.push_str("[redacted]");
                    i = end;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn sanitize_catalog_warning(raw: &str) -> String {
    const MAX_CHARS: usize = 160;
    let first_line = raw
        .lines()
        .map(strip_ansi_escapes)
        .map(|l| l.trim().to_string())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if first_line.is_empty() {
        return String::new();
    }
    let redacted = redact_secrets(&redact_urls(&first_line));
    let collapsed = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_CHARS {
        collapsed
    } else {
        let mut s: String = collapsed.chars().take(MAX_CHARS - 1).collect();
        s.push('…');
        s
    }
}

fn is_auth_failure_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "please sign in",
        "not signed in",
        "not logged in",
        "login required",
        "please log in",
        "unauthorized",
        "unauthenticated",
        "invalid api key",
        "invalid_api_key",
        "missing api key",
        "authentication failed",
        "auth failed",
        "auth required",
        "re-authenticate",
        "token expired",
        "401 unauthorized",
        "status 401",
        "http 401",
        "error: 401",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

pub(crate) fn classify_catalog_problem(io_not_found: bool, timed_out: bool, exit_ok: bool, text: &str) -> &'static str {
    if timed_out {
        return "timeout";
    }
    if io_not_found {
        return "missing";
    }
    if is_auth_failure_text(text) {
        return "auth";
    }
    if !exit_ok {
        return "failed";
    }
    "empty"
}

pub(crate) fn classify_codex_error(err: &str) -> &'static str {
    let lower = err.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") || err.contains("超时") {
        return "timeout";
    }
    if lower.contains("not found")
        || lower.contains("no such file")
        || lower.contains("os error 2")
        || lower.contains("os error 3")
        || err.contains("未找到")
    {
        return "missing";
    }
    if is_auth_failure_text(err) {
        return "auth";
    }
    "failed"
}

pub(crate) fn build_catalog_warning(agent_label: &str, problem: &str, detail: &str) -> String {
    let sanitized = sanitize_catalog_warning(detail);
    match problem {
        "missing" => format!("{agent_label} CLI 未安装或不在 PATH 中"),
        "timeout" => format!("读取 {agent_label} 模型列表超时，请检查网络或代理后重试"),
        "auth" => {
            if sanitized.is_empty() {
                format!("{agent_label} 需要登录，请完成登录后刷新")
            } else {
                format!("{agent_label} 需要登录或鉴权：{sanitized}")
            }
        }
        "empty" => {
            if sanitized.is_empty() {
                format!("{agent_label} 未返回可用模型，请检查本地配置或刷新重试")
            } else {
                format!("{agent_label} 未返回可用模型：{sanitized}")
            }
        }
        _ => {
            if sanitized.is_empty() {
                format!("读取 {agent_label} 模型列表失败，请检查本地 CLI 配置")
            } else {
                format!("读取 {agent_label} 模型列表失败：{sanitized}")
            }
        }
    }
}

pub(crate) fn resolve_command_program(program: &str) -> String {
    if Path::new(program).components().count() == 1 {
        command_on_path(program).unwrap_or_else(|| program.to_string())
    } else {
        program.to_string()
    }
}

pub(crate) fn combine_probe_text(stderr: &str, stdout: &str) -> String {
    let se = stderr.trim();
    let so = stdout.trim();
    match (se.is_empty(), so.is_empty()) {
        (true, true) => String::new(),
        (false, true) => se.to_string(),
        (true, false) => so.to_string(),
        (false, false) => format!("{se}\n{so}"),
    }
}

pub(crate) fn pick_probe_detail(stderr: &str, stdout: &str) -> String {
    let first_err = sanitize_catalog_warning(stderr);
    if !first_err.is_empty() {
        return first_err;
    }
    sanitize_catalog_warning(stdout)
}

pub(crate) fn is_missing_spawn_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

/// Resolve the catalog from the same local agent used to run chat turns.
#[tauri::command]
pub async fn herdr_agent_catalog(state: State<'_, AppState>, agent: String, selected_model: Option<String>) -> Result<Value, String> {
    if let Some(r)=crate::plugins::packages::adapters::find(&state,&agent) {
        let spec=&r.manifest["agent"];
        let cfg=crate::plugins::packages::adapters::config(&r)?;
        if spec["runtime"]["catalog"]=="acp" {
            let key=spec["key"].as_str().unwrap_or(&agent);
            // Use the same registered distribution for catalog discovery and chat.
            // Registry launch metadata includes the platform-specific launcher.
            let registered = if !spec["runtime"]["nativeAcp"].is_object() && !cfg.force_legacy_connection && cfg.acp_adapter_path.trim().is_empty() {
                state.config.read().await.registry_connection(key).cloned()
            } else { None };
            let launch = if let Some(reg) = registered {
                let profile = reg.adapter.as_ref().ok_or("Missing ACP registry profile")?;
                let mut argv = vec![reg.command.clone()];
                argv.extend(profile.args.iter().cloned());
                json!({"argv":argv,"registry":profile.registry,"mode":null})
            } else {
                r.call("agent.acp",json!({"config":cfg,"mode":"inherit"})).await?
            };
            let progressive=spec["runtime"]["catalogDiscovery"]=="selected";
            return crate::commands::approvals::acp::package_catalog(
                &state,key,&spec["displayName"],launch,progressive,selected_model.as_deref()
            ).await;
        }
        let catalog=r.call("agent.catalog",json!({"config":cfg})).await?;
        return Ok(if catalog.is_null(){json!({"models":[],"source":r.id(),"problem":"empty"})}else{catalog});
    }
    let key = crate::plugins::agents::canonical_key(&agent)
        .map(str::to_string)
        .unwrap_or_else(|| normalize_agent_key(&agent));
    if let Some(plugin_id) = crate::plugins::agents::plugin_id_for(&key) {
        if !state.config.read().await.plugins.is_plugin_installed(plugin_id) {
            return Err("请先在插件市场下载此适配器".into());
        }
    }
    match key.as_str() {
        "native" => {
            crate::plugins::require_model_gateway(&state).await?;
            let cfg = state.config.read().await.plugins.clone();
            let models = crate::plugins::gateway::models(&state).await?;
            let configured: Option<String> = None;
            Ok(json!({"source":"Astrism · Aureole","configured_model":configured,
                "configured_thinking":cfg.agent_config("native").default_thinking,
                "thinking_embedded":false,
                "models":models.iter().map(|m|json!({"id":m.id,"label":m.display_name,
                    "sub":m.owned_by,"context_length":m.context_length,"thinking":m.reasoning_levels})).collect::<Vec<_>>()
            }))
        }
        _ => {
            let adapter = crate::commands::agents::adapter_for(&key);
            if let Some(catalog) = adapter.model_catalog(&state) {
                return catalog.await;
            }
            if let Some(custom) = super::onboarding::installed(&state, &key).await? {
                if let Some(profile) = custom.adapter.as_ref() {
                    match super::onboarding::manifest_catalog(profile) {
                        Ok(Some(catalog)) => return Ok(catalog),
                        Ok(None) => {}
                        Err(err) => return Err(format!("插件 {} 的模型目录配置错误：{err}", custom.id)),
                    }
                }
            }
            Ok(json!({
                "models": [],
                "thinking_embedded": false,
                "configured_model": null,
                "configured_thinking": null,
                "source": "none",
                "problem": "empty",
                "warning": "该 Agent 未提供模型目录",
            }))
        }
    }
}

fn normalize_path_entry(dir: &str) -> String {
    dir.trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

/// Merge `current` PATH entries (preserved first) with newly discovered `fresh`
/// entries, deduplicating case-insensitively while ignoring trailing slashes.
/// Mirrors Alma's `winpath.Widen` semantics using `;` as the Windows separator.
fn widen_path_entries(current: &str, fresh: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in current.split(';').chain(fresh.split(';')) {
        let trimmed = raw.trim();
        let norm = normalize_path_entry(trimmed);
        if norm.is_empty() || !seen.insert(norm) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

#[cfg(windows)]
fn expand_windows_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let mut end = None;
        for (j, c) in raw[idx + 1..].char_indices() {
            if c == '%' {
                end = Some(idx + 1 + j);
                break;
            }
        }
        let Some(close_idx) = end else {
            out.push('%');
            continue;
        };
        let name = &raw[idx + 1..close_idx];
        if !name.is_empty() {
            if let Ok(val) = std::env::var(name) {
                out.push_str(&val);
                while let Some(&(next_idx, _)) = chars.peek() {
                    if next_idx <= close_idx {
                        chars.next();
                    } else {
                        break;
                    }
                }
                continue;
            }
        }
        out.push('%');
    }
    out
}

#[cfg(windows)]
fn parse_reg_path_output(output: &str, value_name: &str) -> Option<String> {
    let target = value_name.to_ascii_lowercase();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with(&target) {
            continue;
        }
        let after_name = &trimmed[value_name.len()..];
        let Some(first_ws) = after_name.chars().next().filter(|c| c.is_whitespace()) else {
            continue;
        };
        let _ = first_ws;
        let rest = after_name.trim_start();
        let Some((reg_type, tail)) = rest.split_once(char::is_whitespace) else {
            continue;
        };
        if !reg_type.to_ascii_uppercase().starts_with("REG_") {
            continue;
        }
        let value = tail.trim();
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

#[cfg(windows)]
fn query_registry_path_value(key: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("reg")
        .args(["query", key, "/v", "Path"])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_reg_path_output(&text, "Path").map(|v| expand_windows_env_vars(&v))
}

#[cfg(windows)]
fn known_windows_cli_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = home_dir_path();
    if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let local_pb = PathBuf::from(local);
        dirs.push(local_pb.join("npm"));
        dirs.push(local_pb.join("Programs").join("OpenAI").join("Codex").join("bin"));
        dirs.push(local_pb.join("Programs").join("claude"));
        dirs.push(local_pb.join("AnthropicClaude"));
    }
    dirs.push(home.join(".local").join("bin"));
    dirs.push(home.join(".claude").join("local"));
    dirs.push(home.join(".bun").join("bin"));
    dirs.push(home.join(".cargo").join("bin"));
    dirs.push(home.join(".antigravity").join("bin"));
    dirs
}

#[cfg(windows)]
fn refreshed_windows_fresh_path() -> String {
    use std::sync::{Mutex, OnceLock};
    const TTL: Duration = Duration::from_secs(15);
    static CACHE: OnceLock<Mutex<Option<(std::time::Instant, String)>>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock() {
        if let Some((at, ref cached)) = *guard {
            if at.elapsed() < TTL {
                return cached.clone();
            }
        }
    }
    let mut parts = Vec::new();
    if let Some(machine) = query_registry_path_value(
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
    ) {
        parts.push(machine);
    }
    if let Some(user) = query_registry_path_value(r"HKCU\Environment") {
        parts.push(user);
    }
    for dir in known_windows_cli_dirs() {
        parts.push(dir.to_string_lossy().into_owned());
    }
    let fresh = parts.join(";");
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((std::time::Instant::now(), fresh.clone()));
    }
    fresh
}

#[cfg(windows)]
fn widened_process_path() -> Option<String> {
    let current = std::env::var("PATH").unwrap_or_default();
    let fresh = refreshed_windows_fresh_path();
    let merged = widen_path_entries(&current, &fresh);
    (!merged.is_empty()).then(|| merged.join(";"))
}

#[cfg(windows)]
pub(crate) fn inject_widened_path(cmd: &mut Command) {
    if let Some(path) = widened_process_path() {
        cmd.env("PATH", path);
    }
}

#[cfg(not(windows))]
pub(crate) fn inject_widened_path(_cmd: &mut Command) {}

pub(super) fn command_on_path(name: &str) -> Option<String> {
    #[cfg(windows)]
    let dirs: Vec<PathBuf> = {
        let current = std::env::var("PATH").unwrap_or_default();
        let fresh = refreshed_windows_fresh_path();
        widen_path_entries(&current, &fresh)
            .into_iter()
            .map(PathBuf::from)
            .collect()
    };
    #[cfg(not(windows))]
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for dir in dirs {
        for ext in ["exe", "cmd", "bat"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
        let bare = dir.join(name);
        if bare.is_file() {
            return Some(bare.to_string_lossy().into_owned());
        }
    }
    None
}

pub(crate) fn find_agent_executable(agent: &str) -> Option<String> {
    command_on_path(agent)
}

pub(crate) fn find_agent_executable_with_plugin(
    agent: &str,
    plugin_cfg: &crate::plugins::agents::AgentPluginConfig,
) -> Option<String> {
    let custom = plugin_cfg.cli_path.trim();
    if !custom.is_empty() && Path::new(custom).is_file() {
        return Some(custom.to_string());
    }
    find_agent_executable(agent)
}

fn aureole_row(cfg:&crate::models::HubConfig)->Value {
    let spec=&crate::plugins::agents::aureole::SPEC;
    let p=cfg.plugins.agent_config(spec.agent_key);
    json!({"agent_type":spec.dispatch_key,"plugin_id":spec.plugin_id,"name":spec.display_name,
      "installed":true,"available":crate::plugins::gateway::available(&cfg.plugins),"transport":"builtin",
      "enabled":!cfg.plugins.is_agent_plugin_disabled(spec.agent_key) && !cfg.agent_disabled.iter().any(|a|crate::commands::aureole_agent::is_native(a)),
      "executable":null,"configured_model":null,"configured_thinking":null,"custom":false,
      "capabilities":crate::plugins::agents::capabilities_value(spec,&p)})
}

/// List every manageable agent with availability, enabled flag, plugin capabilities and configured model.
#[tauri::command]
pub async fn herdr_list_agents(state: State<'_, AppState>) -> Result<Value, String> {
    list_agent_rows(&state).await
}

pub(crate) async fn list_agent_rows(state: &AppState) -> Result<Value, String> {
    let cfg = state.config.read().await.clone();
    let mut rows = Vec::new();
    let catalog=state.package_registry.all();
    rows.push(aureole_row(&cfg));
    for provider in catalog.iter().filter(|r|r.manifest["agent"]["engine"]!="native" && r.manifest["agent"]["key"].is_string()){
        let spec=&provider.manifest["agent"];
        let key=spec["key"].as_str().unwrap();
        let p=crate::plugins::packages::adapters::config(provider)?;
        let override_cli=(!p.cli_path.is_empty() && Path::new(&p.cli_path).is_file()).then(||Value::String(p.cli_path.clone()));
        let exe=match override_cli { Some(exe)=>exe,None=>provider.call("agent.executable",json!({})).await.unwrap_or_default() };
        let picked=provider.call("agent.configuredModel",json!({})).await.unwrap_or_default();
        let registry=cfg.registry_connection(key).filter(|a|!p.force_legacy_connection && p.acp_adapter_path.is_empty() && Path::new(&a.command).is_file());
        let native_acp=spec["runtime"]["nativeAcp"].is_object();
        rows.push(json!({"agent_type":spec["dispatchKey"].as_str().unwrap_or(key),"plugin_id":provider.id(),
          "installed":true,"enabled":true,"available":exe.is_string() || registry.is_some(),"name":spec["displayName"],"executable":exe,
          "configured_model":picked[0],"configured_thinking":picked[1],"capabilities":crate::plugins::packages::adapters::capabilities(provider),"custom":false,
          "transport":if native_acp || registry.is_some(){"acp"}else{"cli"}}));
    }
    for item in crate::plugins::packages::store(&state)?.list()?.into_iter().filter(|r|!r.enabled){
        let manifest=item.manifest()?; let spec=&manifest["agent"];
        if let Some(key)=spec["key"].as_str().filter(|_|spec["engine"]!="native"){
          rows.push(json!({"agent_type":spec["dispatchKey"].as_str().unwrap_or(key),"plugin_id":item.id,"installed":true,
            "available":false,"enabled":false,"name":spec["displayName"],"custom":false}));
        }
    }
    let disabled = &cfg.agent_disabled;
    for custom in &cfg.custom_agents {
        if cfg.registry_plugin(custom).is_some() { continue; }
        let is_disabled = disabled
            .iter()
            .any(|d| normalize_agent_key(d) == custom.id);
        let direct = PathBuf::from(&custom.command);
        let executable = if direct.is_file() {
            Some(custom.command.clone())
        } else {
            command_on_path(&custom.command)
        };
        rows.push(json!({
            "agent_type": custom.id,
            "plugin_id": custom.adapter.as_ref().map(|_| format!("agent-{}",custom.id)),
            "adapter": custom.adapter,
            "name": custom.name,
            "available": executable.is_some(),
            "enabled": !is_disabled,
            "executable": executable.or_else(|| Some(custom.command.clone())),
            "configured_model": null,
            "configured_thinking": null,
            "capabilities": Value::Null,
            "custom": true,
        }));
    }
    Ok(json!(rows))
}

fn slugify_agent_id(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch);
        } else if ch.is_whitespace() || ch == '.' {
            if !slug.ends_with('-') {
                slug.push('-');
            }
        }
    }
    slug.trim_matches('-').to_string()
}

#[tauri::command]
pub async fn herdr_add_custom_agent(
    state: State<'_, AppState>,
    name: String,
    command: String,
) -> Result<Value, String> {
    let name = name.trim().to_string();
    let command = command.trim().to_string();
    if name.is_empty() || command.is_empty() {
        return Err("名称和命令不能为空".to_string());
    }
    let mut id = slugify_agent_id(&name);
    if id.is_empty() {
        id = format!("agent-{}", now_ms() % 100_000);
    }
    {
        let mut cfg = state.config.write().await;
        if crate::plugins::agents::canonical_key(&id).is_some() || crate::plugins::packages::adapters::find(&state,&id).is_some() {
            id = format!("{id}-custom");
        }
        if cfg.custom_agents.iter().any(|c| c.id == id) {
            return Err("同名 Agent 已存在".to_string());
        }
        cfg.custom_agents.push(crate::models::CustomAgent {
            id: id.clone(),
            name,
            command,
            adapter: None,
        });
        crate::commands::persist_config(&state, &cfg)?;
    }
    Ok(json!({ "ok": true, "id": id }))
}

#[tauri::command]
pub async fn herdr_remove_custom_agent(
    state: State<'_, AppState>,
    agent: String,
) -> Result<Value, String> {
    let id = normalize_agent_key(&agent);
    let removed = {
        let mut cfg = state.config.write().await;
        let mut updated = cfg.clone();
        let old = updated.custom_agents.iter().find(|c| c.id == id).cloned();
        updated.custom_agents.retain(|c| c.id != id);
        updated.agent_disabled.retain(|d| normalize_agent_key(d) != id);
        crate::commands::persist_config(&state, &updated)?;
        *cfg = updated;
        old
    };
    crate::commands::approvals::acp::forget_agent(&state, &id).await;
    if let Some(old) = removed {
        super::onboarding::cleanup_registry(&old);
    }
    Ok(json!({ "ok": true }))
}

pub(super) fn custom_agent_command(cfg: &crate::models::HubConfig, agent: &str) -> Option<String> {
    let key = normalize_agent_key(agent);
    cfg.custom_agents
        .iter()
        .find(|c| c.id == key)
        .map(|c| c.command.clone())
}

/// Enable or disable one agent and persist the choice in config.json.
#[tauri::command]
pub async fn herdr_set_agent_enabled(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    agent: String,
    enabled: bool,
) -> Result<Value, String> {
    if let Some(item)=crate::plugins::packages::adapters::installed(&state,&agent)? {
        let cfg=state.config.read().await.plugins.clone();
        crate::plugins::packages::enable(&app,&state,&item.id,enabled,&cfg).await?;
        if !enabled {crate::commands::approvals::acp::forget_agent(&state,&agent).await;}
        return Ok(json!({"ok":true,"agent":agent,"enabled":enabled}));
    }
    let key = normalize_agent_key(&agent);
    {
        let mut cfg = state.config.write().await;
        let canonical = crate::plugins::agents::canonical_key(&key);
        if canonical.and_then(crate::plugins::agents::plugin_id_for)
            .is_some_and(|p| !cfg.plugins.is_plugin_installed(p)) {
            return Err("请先在插件市场下载此适配器".into());
        }
        cfg.agent_disabled.retain(|d| {
            let dk = normalize_agent_key(d);
            dk != key && !(canonical.is_some() && crate::plugins::agents::canonical_key(&dk) == canonical)
        });
        if !enabled {
            cfg.agent_disabled.push(key.clone());
        }
        cfg.plugins.set_agent_plugin_enabled(&key, enabled);
        crate::commands::persist_config(&state, &cfg)?;
    }
    if !enabled {
        crate::commands::approvals::acp::forget_agent(&state, &key).await;
    }
    Ok(json!({ "ok": true, "agent": key, "enabled": enabled }))
}
