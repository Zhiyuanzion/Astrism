use super::*;

pub(super) fn home_dir_path() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn read_json_file(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// pi's own configured default: `~/.pi/agent/settings.json`.
fn pi_configured_default() -> (Option<String>, Option<String>) {
    let path = home_dir_path().join(".pi").join("agent").join("settings.json");
    let Some(settings) = read_json_file(&path) else {
        return (None, None);
    };
    let provider = settings["defaultProvider"].as_str().unwrap_or("").trim();
    let model = settings["defaultModel"].as_str().unwrap_or("").trim();
    if model.is_empty() {
        return (None, None);
    }
    let full = if provider.is_empty() {
        model.to_string()
    } else {
        format!("{provider}/{model}")
    };
    let thinking = settings["modelThinkingLevels"][&full]
        .as_str()
        .or_else(|| settings["defaultThinkingLevel"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (Some(full), thinking)
}

/// omp's own configured default: `~/.omp/agent/config.yml` `modelRoles.default`.
fn omp_configured_default() -> (Option<String>, Option<String>) {
    let path = home_dir_path()
        .join(".omp")
        .join("agent")
        .join("config.yml");
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let mut in_roles = false;
    for line in content.lines() {
        if !line.starts_with(char::is_whitespace) {
            in_roles = line.trim_end().ends_with("modelRoles:");
            continue;
        }
        if !in_roles {
            continue;
        }
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("default:") else {
            continue;
        };
        let value = rest.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            continue;
        }
        if let Some((model, level)) = value.rsplit_once(':') {
            if ["off", "minimal", "low", "medium", "high", "xhigh", "max"].contains(&level) {
                return (Some(model.to_string()), Some(level.to_string()));
            }
        }
        return (Some(value.to_string()), None);
    }
    (None, None)
}

/// Codex's own configured default: top-level `model` / `model_reasoning_effort`.
fn codex_configured_default(content: &str) -> (Option<String>, Option<String>) {
    let mut model = None;
    let mut effort = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            break;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let value = v.trim().trim_matches('"').trim().to_string();
        match k.trim() {
            "model" if model.is_none() && !value.is_empty() => model = Some(value),
            "model_reasoning_effort" if effort.is_none() && !value.is_empty() => effort = Some(value),
            _ => {}
        }
    }
    (model, effort)
}

fn claude_settings_with_issue() -> (Value, Option<(&'static str, String)>) {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from).unwrap_or_else(|| home_dir_path().join(".claude"));
    let path = dir.join("settings.json");
    if !path.exists() {
        return (Value::Null, None);
    }
    match std::fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(val) => (val, None),
            Err(err) => (Value::Null, Some(("failed", format!("settings.json 解析失败：{err}")))),
        },
        Err(err) => (Value::Null, Some(("failed", format!("settings.json 读取失败：{err}")))),
    }
}

fn claude_settings() -> Value {
    claude_settings_with_issue().0
}

fn claude_default(settings: &Value) -> Option<&str> {
    [&settings["model"], &settings["env"]["ANTHROPIC_MODEL"]].into_iter()
        .filter_map(Value::as_str).map(str::trim).find(|s| !s.is_empty())
}

fn claude_configured_thinking(settings: &Value) -> Option<String> {
    settings["effortLevel"]
        .as_str()
        .map(str::trim)
        .filter(|s| crate::plugins::agents::claude::THINKING_LEVELS.contains(s))
        .map(str::to_string)
}

fn claude_catalog_with_issue(settings: &Value, issue: Option<(&str, &str)>) -> Value {
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let options = settings["modelPicker"]["options"].as_array().filter(|a| !a.is_empty())
        .or_else(|| settings["availableModels"].as_array());
    let env = &settings["env"];
    let fallback = ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL",
        "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL", "ANTHROPIC_SMALL_FAST_MODEL"]
        .map(|key| &env[key]);
    let rows: Vec<_> = options.map(|a| a.iter().collect()).unwrap_or_else(|| fallback.to_vec());
    let thinking_levels = crate::plugins::agents::claude::THINKING_LEVELS;
    let configured_thinking = claude_configured_thinking(settings);
    for row in rows {
        let Some(id) = row.as_str().or_else(|| row["model"].as_str()).map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.contains(char::is_control)) else { continue };
        if !seen.insert(id) { continue; }
        let label = row["label"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id);
        let mut model = json!({
            "id": id,
            "label": label,
            "sub": row["description"].as_str().unwrap_or(""),
            "thinking": thinking_levels,
        });
        if let Some(level) = configured_thinking.as_deref() {
            model["default_thinking"] = json!(level);
        }
        models.push(model);
    }
    let mut source = "Claude Code settings.json";
    let mut used_defaults = false;
    if models.is_empty() {
        source = "Claude Code built-in defaults";
        used_defaults = true;
        for (id, label, sub) in [
            ("claude-opus-4-6", "Claude Opus 4.6", "旗舰深度推理与复杂工程"),
            ("claude-sonnet-4-6", "Claude Sonnet 4.6", "均衡速度与编码能力"),
            ("claude-haiku-4-5", "Claude Haiku 4.5", "轻量快速响应"),
        ] {
            let mut model = json!({
                "id": id,
                "label": label,
                "sub": sub,
                "thinking": thinking_levels,
            });
            if let Some(level) = configured_thinking.as_deref() {
                model["default_thinking"] = json!(level);
            }
            models.push(model);
        }
    }
    let (problem, warning) = if let Some((prob, detail)) = issue {
        let base = build_catalog_warning("Claude Code", prob, detail);
        let msg = if used_defaults {
            format!("{base}（已回退到内置默认模型）")
        } else {
            base
        };
        (json!(prob), json!(msg))
    } else if used_defaults {
        (
            json!("empty"),
            json!("未在 Claude Code 配置中找到模型列表，已回退到内置默认模型"),
        )
    } else {
        (Value::Null, Value::Null)
    };
    json!({
        "source": source,
        "configured_model": claude_default(settings).or(Some("claude-opus-4-6")),
        "configured_thinking": configured_thinking,
        "thinking_embedded": false,
        "thinking_levels": thinking_levels,
        "problem": problem,
        "warning": warning,
        "models": models,
    })
}

#[cfg(test)]
fn claude_catalog(settings: &Value) -> Value {
    claude_catalog_with_issue(settings, None)
}

#[test]
fn claude_model_picker() {
    let cfg = json!({"model":"vendor/a[1m]", "effortLevel":"high", "modelPicker":{"options":[
        {"model":"vendor/a[1m]", "label":"A"}, {"model":"vendor/a[1m]"}, "other/a", {}]}});
    let result = claude_catalog(&cfg);
    assert_eq!(result["models"].as_array().unwrap().len(), 2);
    assert_eq!(result["models"][0]["id"], result["configured_model"]);
    assert_eq!(result["models"][0]["label"], "A");
    assert_eq!(result["models"][0]["thinking"], json!(["low", "medium", "high", "max"]));
    assert_eq!(result["models"][0]["default_thinking"], "high");
    assert_eq!(result["configured_thinking"], "high");
    assert_eq!(result["thinking_embedded"], false);
}

#[test]
#[ignore = "uses local CLI settings"]
fn local_claude_picker() {
    let settings = claude_settings();
    let result = claude_catalog(&settings);
    let rows = result["models"].as_array().unwrap();
    assert_eq!(rows.len(), settings["modelPicker"]["options"].as_array().unwrap().len());
    assert!(rows.iter().any(|m| m["id"] == result["configured_model"]));
    println!("Claude Code models: {}", rows.len());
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

fn classify_catalog_problem(io_not_found: bool, timed_out: bool, exit_ok: bool, text: &str) -> &'static str {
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

fn classify_codex_error(err: &str) -> &'static str {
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

fn build_catalog_warning(agent_label: &str, problem: &str, detail: &str) -> String {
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

fn resolve_command_program(program: &str) -> String {
    if Path::new(program).components().count() == 1 {
        command_on_path(program).unwrap_or_else(|| program.to_string())
    } else {
        program.to_string()
    }
}

fn combine_probe_text(stderr: &str, stdout: &str) -> String {
    let se = stderr.trim();
    let so = stdout.trim();
    match (se.is_empty(), so.is_empty()) {
        (true, true) => String::new(),
        (false, true) => se.to_string(),
        (true, false) => so.to_string(),
        (false, false) => format!("{se}\n{so}"),
    }
}

fn pick_probe_detail(stderr: &str, stdout: &str) -> String {
    let first_err = sanitize_catalog_warning(stderr);
    if !first_err.is_empty() {
        return first_err;
    }
    sanitize_catalog_warning(stdout)
}

fn is_missing_spawn_error(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

/// Resolve the catalog from the same local agent used to run chat turns.
#[tauri::command]
pub async fn herdr_agent_catalog(state: State<'_, AppState>, agent: String) -> Result<Value, String> {
    let key = crate::plugins::agents::canonical_key(&agent)
        .map(str::to_string)
        .unwrap_or_else(|| normalize_agent_key(&agent));
    match key.as_str() {
        "native" => {
            crate::plugins::require_gateway(&state).await?;
            let cfg = state.config.read().await.plugins.clone();
            let models = crate::plugins::magpie::magpie_list_models(
                &state, cfg.magpie.magpie_url.clone(), Some(cfg.magpie.magpie_token.clone()).filter(|x|!x.is_empty())
            ).await?;
            let configured = models.first().map(|m|m.id.clone());
            Ok(json!({"source":"Magpie · Aureole","configured_model":configured,
                "configured_thinking":cfg.agent_config("native").default_thinking,
                "thinking_embedded":false,
                "models":models.iter().map(|m|json!({"id":m.id,"label":m.display_name,
                    "sub":m.owned_by,"thinking":m.reasoning_levels})).collect::<Vec<_>>()
            }))
        }
        "pi" => {
            let adapter = crate::commands::agents::adapter_for("pi");
            let Some(argv) = adapter.catalog_argv() else {
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": null, "configured_thinking": null,
                    "source": "none", "problem": "missing",
                    "warning": build_catalog_warning("Pi", "missing", ""),
                }));
            };
            let program = resolve_command_program(&argv[0]);
            let mut cmd = Command::new(&program);
            cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
            hide_console(&mut cmd);
            inject_proxy_env(&mut cmd);
            inject_widened_path(&mut cmd);
            let root = home_dir_path().join(".pi/agent");
            let config = read_json_file(&root.join("models.json")).unwrap_or_default();
            let settings = read_json_file(&root.join("settings.json")).unwrap_or_default();
            let output = tokio::time::timeout(Duration::from_secs(8), cmd.output()).await;
            let mut issue: Option<(&'static str, String)> = None;
            let listing = match output {
                Ok(Ok(out)) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let parsed = if out.status.success() {
                        adapter.parse_catalog(&stdout)
                    } else {
                        Default::default()
                    };
                    if parsed.models.is_empty() {
                        let combined = combine_probe_text(&stderr, &stdout);
                        let prob = classify_catalog_problem(false, false, out.status.success(), &combined);
                        let detail = pick_probe_detail(&stderr, &stdout);
                        issue = Some((prob, detail));
                    }
                    parsed
                }
                Ok(Err(err)) => {
                    let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
                    issue = Some((prob, err.to_string()));
                    Default::default()
                }
                Err(_) => {
                    issue = Some((classify_catalog_problem(false, true, false, ""), String::new()));
                    Default::default()
                }
            };
            let source = if listing.models.is_empty() { "pi models.json" } else { "pi --list-models" };
            let models = crate::commands::agents::pi::picker_models(listing, &config, &settings);
            let (configured_model, configured_thinking) = pi_configured_default();
            if models.is_empty() {
                let (prob, detail) = issue.unwrap_or(("empty", String::new()));
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": configured_model, "configured_thinking": configured_thinking,
                    "source": "none", "problem": prob,
                    "warning": build_catalog_warning("Pi", prob, &detail),
                }));
            }
            let (problem, warning) = match issue {
                Some((prob, detail)) => {
                    let base = build_catalog_warning("Pi", prob, &detail);
                    (json!(prob), json!(format!("{base}（已回退到 pi models.json）")))
                }
                None => (Value::Null, Value::Null),
            };
            Ok(json!({
                "models": models, "thinking_embedded": false,
                "configured_model": configured_model, "configured_thinking": configured_thinking,
                "source": source, "problem": problem, "warning": warning,
            }))
        }
        "omp" => {
            // Use the same local executable and profile as the chat itself.
            let adapter = crate::commands::agents::adapter_for("omp");
            let Some(argv) = adapter.catalog_argv() else {
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": null, "configured_thinking": null,
                    "source": "none", "problem": "missing",
                    "warning": build_catalog_warning("OMP", "missing", ""),
                }));
            };
            let exe = crate::commands::agents::omp::executable();
            let program = resolve_command_program(&exe.to_string_lossy());
            let mut cmd = Command::new(&program);
            cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
            hide_console(&mut cmd);
            inject_proxy_env(&mut cmd);
            inject_widened_path(&mut cmd);
            let (model, thinking) = omp_configured_default();
            let output = match tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
                Ok(Ok(out)) => out,
                Ok(Err(err)) => {
                    let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
                    return Ok(json!({
                        "models": [], "thinking_embedded": false,
                        "configured_model": model, "configured_thinking": thinking,
                        "source": "none", "problem": prob,
                        "warning": build_catalog_warning("OMP", prob, &err.to_string()),
                    }));
                }
                Err(_) => {
                    return Ok(json!({
                        "models": [], "thinking_embedded": false,
                        "configured_model": model, "configured_thinking": thinking,
                        "source": "none", "problem": "timeout",
                        "warning": build_catalog_warning("OMP", "timeout", ""),
                    }));
                }
            };
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let combined = combine_probe_text(&stderr, &stdout);
            if !output.status.success() {
                let prob = classify_catalog_problem(false, false, false, &combined);
                let detail = pick_probe_detail(&stderr, &stdout);
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": model, "configured_thinking": thinking,
                    "source": "none", "problem": prob,
                    "warning": build_catalog_warning("OMP", prob, &detail),
                }));
            }
            let catalog = adapter.parse_catalog(&stdout);
            if catalog.models.is_empty() {
                let prob = classify_catalog_problem(false, false, true, &combined);
                let detail = pick_probe_detail(&stderr, &stdout);
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": model, "configured_thinking": thinking,
                    "source": "none", "problem": prob,
                    "warning": build_catalog_warning("OMP", prob, &detail),
                }));
            }
            let mut data = catalog.to_json();
            data["configured_model"] = json!(model);
            data["configured_thinking"] = json!(thinking);
            data["problem"] = Value::Null;
            data["warning"] = Value::Null;
            Ok(data)
        }
        "claude" => {
            let (settings, issue) = claude_settings_with_issue();
            Ok(claude_catalog_with_issue(
                &settings,
                issue.as_ref().map(|(p, d)| (*p, d.as_str())),
            ))
        }
        "agy" => {
            let adapter = crate::commands::agents::adapter_for("agy");
            let agy_bin = {
                let native = crate::commands::agents::agy::resolve_agy_binary();
                if native.is_file() {
                    native.to_string_lossy().into_owned()
                } else {
                    find_agent_executable("antigravity").unwrap_or_else(|| "agy".into())
                }
            };
            let cache_path = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(home_dir_path)
                .join("herdr")
                .join("agy_models_cache.txt");
            let mut cmd = Command::new(&agy_bin);
            cmd.arg("models").stdin(std::process::Stdio::null()).kill_on_drop(true);
            hide_console(&mut cmd);
            inject_proxy_env(&mut cmd);
            inject_widened_path(&mut cmd);
            let mut issue: Option<(&'static str, String)> = None;
            let mut catalog = adapter.parse_catalog("");
            match tokio::time::timeout(Duration::from_secs(25), cmd.output()).await {
                Ok(Ok(out)) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    if out.status.success() {
                        catalog = adapter.parse_catalog(&stdout);
                        if catalog.models.is_empty() {
                            catalog = adapter.parse_catalog(&stderr);
                        } else if let Some(parent) = cache_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                            let _ = std::fs::write(&cache_path, stdout.as_bytes());
                        }
                    }
                    if catalog.models.is_empty() {
                        let combined = combine_probe_text(&stderr, &stdout);
                        let prob = classify_catalog_problem(false, false, out.status.success(), &combined);
                        let detail = pick_probe_detail(&stderr, &stdout);
                        issue = Some((prob, detail));
                    }
                }
                Ok(Err(err)) => {
                    let prob = classify_catalog_problem(is_missing_spawn_error(&err), false, false, &err.to_string());
                    issue = Some((prob, err.to_string()));
                }
                Err(_) => {
                    issue = Some(("timeout", String::new()));
                }
            }
            if catalog.models.is_empty() {
                match herdr_request(&state, "machine.exec", json!({"argv":["agy","models"],"timeout":25}), Duration::from_secs(27)).await {
                    Ok(res) => {
                        let stdout = String::from_utf8_lossy(&base64_decode(res["stdout"].as_str().unwrap_or_default())).into_owned();
                        let stderr = String::from_utf8_lossy(&base64_decode(res["stderr"].as_str().unwrap_or_default())).into_owned();
                        catalog = adapter.parse_catalog(&stdout);
                        if !catalog.models.is_empty() {
                            issue = None;
                            if let Some(parent) = cache_path.parent() {
                                let _ = std::fs::create_dir_all(parent);
                                let _ = std::fs::write(&cache_path, stdout.as_bytes());
                            }
                        } else {
                            let combined = combine_probe_text(&stderr, &stdout);
                            let remote_prob = classify_catalog_problem(false, false, res["exit_code"].as_i64().unwrap_or(1) == 0, &combined);
                            let remote_detail = pick_probe_detail(&stderr, &stdout);
                            if remote_prob == "auth" || issue.is_none() || (issue.as_ref().is_some_and(|(p, _)| *p == "missing") && remote_prob != "missing") {
                                issue = Some((remote_prob, remote_detail));
                            }
                        }
                    }
                    Err(err) => {
                        if issue.is_none() {
                            issue = Some((classify_codex_error(&err), err));
                        }
                    }
                }
            }
            let mut from_cache = false;
            if catalog.models.is_empty() {
                if let Ok(cached_raw) = std::fs::read_to_string(&cache_path) {
                    let cached_cat = adapter.parse_catalog(&cached_raw);
                    if !cached_cat.models.is_empty() {
                        catalog = cached_cat;
                        catalog.source = "agy models (cached)".to_string();
                        from_cache = true;
                    }
                }
            }
            let (configured, _) = agent_configured_model("antigravity");
            let selected = configured.as_ref().and_then(|v| catalog.models.iter()
                .find(|m| m.id == *v || m.label.eq_ignore_ascii_case(v.trim())));
            let mut data = catalog.to_json();
            data["configured_model"] = json!(selected.map(|m| &m.id));
            data["configured_label"] = json!(configured);
            if catalog.models.is_empty() {
                let (prob, detail) = issue.unwrap_or(("empty", String::new()));
                data["problem"] = json!(prob);
                data["warning"] = json!(build_catalog_warning("agy", prob, &detail));
            } else if from_cache {
                let (prob, detail) = issue.unwrap_or(("failed", String::new()));
                let base = build_catalog_warning("agy", prob, &detail);
                data["problem"] = json!(prob);
                data["warning"] = json!(format!("{base}（已回退到缓存）"));
            } else {
                data["problem"] = Value::Null;
                data["warning"] = Value::Null;
            }
            Ok(data)
        }
        "codex" => {
            use crate::commands::agents::codex;
            let Some(home) = codex::home() else {
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": null, "configured_thinking": null,
                    "source": "none", "problem": "missing",
                    "warning": build_catalog_warning("Codex", "missing", "未找到 Codex 主目录"),
                }));
            };
            let content = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
            let (configured, effort) = codex_configured_default(&content);
            let mut issue: Option<(&'static str, String)> = None;
            let rows = match crate::commands::approvals::codex_models().await {
                Ok(rows) => rows,
                Err(err) => {
                    let prob = classify_codex_error(&err);
                    issue = Some((prob, err));
                    Vec::new()
                }
            };
            let mut models = codex::picker_models(&rows);
            let mut source = "codex model/list";
            if models.is_empty() && issue.is_none() {
                issue = Some(("empty", String::new()));
            }
            if models.is_empty() {
                source = "codex models_cache.json";
                let cache = read_json_file(&home.join("models_cache.json")).unwrap_or_default();
                if let Some(rows) = cache["models"].as_array() {
                    models = codex::picker_models(rows);
                }
            }
            if models.is_empty() {
                source = "codex config.toml";
                models = codex::parse_config_catalog(&content).models.iter().map(|m| m.to_json()).collect();
            }
            if models.is_empty() {
                let (prob, detail) = issue.unwrap_or(("empty", String::new()));
                return Ok(json!({
                    "models": [], "thinking_embedded": false,
                    "configured_model": configured, "configured_thinking": effort,
                    "source": "none", "problem": prob,
                    "warning": build_catalog_warning("Codex", prob, &detail),
                }));
            }
            let fallback_levels = json!(crate::plugins::agents::codex::THINKING_LEVELS);
            for model in &mut models {
                if model["thinking"].as_array().is_none_or(|a| a.is_empty()) {
                    model["thinking"] = fallback_levels.clone();
                }
            }
            let selected = configured.or_else(|| models.iter().find(|m| m["is_default"] == true)
                .and_then(|m| m["id"].as_str().map(str::to_owned)));
            let (problem, warning) = if source != "codex model/list" {
                let (prob, detail) = issue.unwrap_or(("empty", String::new()));
                let base = build_catalog_warning("Codex", prob, &detail);
                (json!(prob), json!(format!("{base}（已回退到 {source}）")))
            } else {
                (Value::Null, Value::Null)
            };
            Ok(json!({
                "models": models, "thinking_embedded": false,
                "configured_model": selected, "configured_thinking": effort,
                "source": source, "problem": problem, "warning": warning,
            }))
        }
        _ => {
            if let Some(custom) = super::onboarding::installed(&state, &key).await? {
                if custom.adapter.as_ref().is_some_and(|p| p.transport == "acp") {
                    return match crate::commands::approvals::acp::custom_model_catalog(&state, &custom).await {
                        Ok(catalog) => Ok(catalog),
                        Err(err) => Ok(json!({
                            "models": [],
                            "thinking_embedded": false,
                            "configured_model": null,
                            "configured_thinking": null,
                            "source": "ACP session/new",
                            "problem": "failed",
                            "warning": format!("ACP 模型目录读取失败：{err}"),
                        })),
                    };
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
    match crate::plugins::agents::canonical_key(agent) {
        Some("pi") => pi_cli_entry().or_else(|| command_on_path("pi")),
        Some("codex") => command_on_path("codex"),
        Some("omp") => command_on_path("omp"),
        Some("agy") => command_on_path("agy").or_else(|| {
            let bin = crate::commands::agents::agy::resolve_agy_binary();
            bin.is_file().then(|| bin.to_string_lossy().into_owned())
        }).or_else(|| command_on_path("antigravity")),
        Some("claude") => command_on_path("claude"),
        Some("dsh") => command_on_path("dsh"),
        _ => command_on_path(agent),
    }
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

fn agent_configured_model(agent: &str) -> (Option<String>, Option<String>) {
    match crate::plugins::agents::canonical_key(agent) {
        Some("claude") => {
            let settings = claude_settings();
            (
                claude_default(&settings).map(str::to_owned),
                claude_configured_thinking(&settings),
            )
        }
        Some("pi") => pi_configured_default(),
        Some("omp") => omp_configured_default(),
        Some("codex") => {
            let Some(path) = crate::commands::agents::codex::config_path() else { return (None, None) };
            let content = std::fs::read_to_string(path).unwrap_or_default();
            codex_configured_default(&content)
        }
        Some("agy") => {
            let path = home_dir_path()
                .join(".gemini")
                .join("antigravity-cli")
                .join("settings.json");
            let label = read_json_file(&path)
                .and_then(|v| v["model"].as_str().map(str::trim).map(str::to_string));
            (label, None)
        }
        _ => (None, None),
    }
}

pub(crate) fn build_managed_agent_row(id: &str, label: &str, cfg: &crate::models::HubConfig) -> Value {
    let plugin_id = crate::plugins::agents::plugin_id_for(id);
    let plugin_cfg = cfg.plugins.agent_config(id);
    let builtin = crate::commands::aureole_agent::is_native(id);
    let executable = if builtin { None } else { find_agent_executable_with_plugin(id, &plugin_cfg) };
    let registry = cfg.registry_connection(id).filter(|a| !plugin_cfg.force_legacy_connection
        && plugin_cfg.acp_adapter_path.is_empty() && Path::new(&a.command).is_file());
    let available = if builtin { !cfg.plugins.is_plugin_disabled("magpie") } else { executable.is_some() || registry.is_some() };
    let legacy_disabled = cfg
        .agent_disabled
        .iter()
        .any(|d| normalize_agent_key(d) == normalize_agent_key(id));
    let plugin_disabled = cfg.plugins.is_agent_plugin_disabled(id);
    let (configured_model, configured_thinking) = agent_configured_model(id);
    let capabilities = crate::plugins::agents::capabilities_for(id, &cfg.plugins);
    json!({
        "agent_type": id,
        "plugin_id": plugin_id,
        "name": label,
        "available": available,
        "transport": if builtin { "builtin" } else if registry.is_some() { "acp" } else { "cli" },
        "enabled": !legacy_disabled && !plugin_disabled,
        "executable": executable,
        "configured_model": configured_model,
        "configured_thinking": configured_thinking,
        "capabilities": capabilities,
        "custom": false,
    })
}

/// List every manageable agent with availability, enabled flag, plugin capabilities and configured model.
#[tauri::command]
pub async fn herdr_list_agents(state: State<'_, AppState>) -> Result<Value, String> {
    let cfg = state.config.read().await.clone();
    let mut rows = Vec::new();
    for spec in crate::plugins::agents::ALL_SPECS {
        rows.push(build_managed_agent_row(spec.dispatch_key, spec.display_name, &cfg));
    }
    let disabled = &cfg.agent_disabled;
    for custom in &cfg.custom_agents {
        if custom.registry_plugin().is_some() { continue; }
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
        if crate::plugins::agents::canonical_key(&id).is_some() {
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
    state: State<'_, AppState>,
    agent: String,
    enabled: bool,
) -> Result<Value, String> {
    let key = normalize_agent_key(&agent);
    {
        let mut cfg = state.config.write().await;
        let canonical = crate::plugins::agents::canonical_key(&key);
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

#[cfg(test)]
mod catalog_tests {
    use super::*;

    #[test]
    fn widen_path_entries_preserves_order_and_dedups_case_and_slashes() {
        let current = r"C:\Windows\System32;C:\Tools\;C:\windows\system32\";
        let fresh = r"c:\tools/;D:\NewCLI\bin\;d:\newcli\bin;C:\Users\me\AppData\Local\Programs\OpenAI\Codex\bin; ;";
        let merged = widen_path_entries(current, fresh);
        assert_eq!(
            merged,
            vec![
                r"C:\Windows\System32",
                r"C:\Tools\",
                r"D:\NewCLI\bin\",
                r"C:\Users\me\AppData\Local\Programs\OpenAI\Codex\bin",
            ]
        );
    }

    #[test]
    fn widen_path_entries_handles_empty_inputs() {
        assert!(widen_path_entries("", "").is_empty());
        assert_eq!(widen_path_entries("", r"C:\A;C:\a\"), vec![r"C:\A"]);
        assert_eq!(widen_path_entries(r"C:\A", ""), vec![r"C:\A"]);
    }

    #[cfg(windows)]
    #[test]
    fn parse_reg_path_output_preserves_spaces() {
        let raw = "HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment\r\n    Path    REG_EXPAND_SZ    %SystemRoot%\\system32;C:\\Program Files\\OpenAI\\Codex\\bin\r\n";
        let parsed = parse_reg_path_output(raw, "Path").unwrap();
        assert_eq!(parsed, r"%SystemRoot%\system32;C:\Program Files\OpenAI\Codex\bin");
    }

    #[cfg(windows)]
    #[test]
    fn known_windows_cli_dirs_includes_codex_bin() {
        let dirs = known_windows_cli_dirs();
        let has_codex = dirs.iter().any(|p| {
            p.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(r"programs\openai\codex\bin")
        });
        assert!(has_codex || std::env::var_os("LOCALAPPDATA").is_none());
    }

    #[test]
    fn classify_catalog_problem_covers_all_five_kinds() {
        assert_eq!(classify_catalog_problem(true, false, false, "not found"), "missing");
        assert_eq!(classify_catalog_problem(false, true, false, ""), "timeout");
        assert_eq!(classify_catalog_problem(false, false, false, "Please sign in first"), "auth");
        assert_eq!(classify_catalog_problem(false, false, true, "HTTP 401 Unauthorized"), "auth");
        assert_eq!(classify_catalog_problem(false, false, false, "native module mismatch"), "failed");
        assert_eq!(classify_catalog_problem(false, false, true, ""), "empty");
    }

    #[test]
    fn classify_codex_error_covers_missing_timeout_auth_failed() {
        assert_eq!(classify_codex_error("Codex 模型目录请求超时"), "timeout");
        assert_eq!(classify_codex_error("program not found"), "missing");
        assert_eq!(classify_codex_error("Invalid API key provided"), "auth");
        assert_eq!(classify_codex_error("无法解析模型目录"), "failed");
    }

    #[test]
    fn sanitize_catalog_warning_takes_first_line_and_redacts_urls_and_keys() {
        let raw = "\n  \x1b[31mRequest to https://api.example.com/v1/models?x=1 failed with sk-1234567890abcdef and Authorization: Bearer eyJhbGci.xyz_123\x1b[0m\nsecond line ignored";
        let out = sanitize_catalog_warning(raw);
        assert!(!out.contains('\n'));
        assert!(!out.contains("api.example.com"));
        assert!(!out.contains("sk-1234567890abcdef"));
        assert!(!out.contains("eyJhbGci.xyz_123"));
        assert!(!out.contains("\x1b["));
        assert!(out.contains("[url]"));
        assert!(out.contains("[redacted]"));
    }

    #[test]
    fn sanitize_catalog_warning_redacts_key_value_pairs() {
        let out = sanitize_catalog_warning("Error: api_key=my_secret_value_12345 token:\"tok_abc_999\"");
        assert!(!out.contains("my_secret_value_12345"));
        assert!(!out.contains("tok_abc_999"));
        assert!(out.contains("api_key=[redacted]"));
        assert!(out.contains("token:\"[redacted]\""));
    }

    #[test]
    fn claude_catalog_reports_empty_defaults_and_parse_issue() {
        let empty = claude_catalog_with_issue(&json!({}), None);
        assert_eq!(empty["source"], "Claude Code built-in defaults");
        assert_eq!(empty["problem"], "empty");
        assert!(empty["warning"].as_str().unwrap_or("").contains("内置默认"));

        let broken = claude_catalog_with_issue(&Value::Null, Some(("failed", "settings.json 解析失败：expected value")));
        assert_eq!(broken["problem"], "failed");
        assert!(broken["warning"].as_str().unwrap_or("").contains("settings.json"));
    }

    #[test]
    fn build_catalog_warning_formats_all_problems() {
        assert!(build_catalog_warning("OMP", "missing", "").contains("PATH"));
        assert!(build_catalog_warning("Pi", "timeout", "").contains("超时"));
        assert!(build_catalog_warning("agy", "auth", "Please sign in").contains("Please sign in"));
        assert!(build_catalog_warning("Codex", "failed", "boom").contains("boom"));
        assert!(build_catalog_warning("OMP", "empty", "").contains("未返回可用模型"));
    }
}
