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

fn claude_settings() -> Value {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from).unwrap_or_else(|| home_dir_path().join(".claude"));
    read_json_file(&dir.join("settings.json")).unwrap_or_default()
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

fn claude_catalog(settings: &Value) -> Value {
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
    if models.is_empty() {
        source = "Claude Code built-in defaults";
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
    json!({
        "source": source,
        "configured_model": claude_default(settings).or(Some("claude-opus-4-6")),
        "configured_thinking": configured_thinking,
        "thinking_embedded": false,
        "thinking_levels": thinking_levels,
        "warning": Value::Null,
        "models": models,
    })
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

/// Resolve the catalog from the same local agent used to run chat turns.
#[tauri::command]
pub async fn herdr_agent_catalog(state: State<'_, AppState>, agent: String) -> Result<Value, String> {
    let key = crate::plugins::agents::canonical_key(&agent)
        .map(str::to_string)
        .unwrap_or_else(|| normalize_agent_key(&agent));
    match key.as_str() {
        "pi" => {
            let adapter = crate::commands::agents::adapter_for("pi");
            let argv = adapter.catalog_argv().ok_or("Pi 未提供模型目录命令")?;
            let mut cmd = Command::new(&argv[0]);
            cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
            hide_console(&mut cmd);
            inject_proxy_env(&mut cmd);
            let root = home_dir_path().join(".pi/agent");
            let config = read_json_file(&root.join("models.json")).unwrap_or_default();
            let settings = read_json_file(&root.join("settings.json")).unwrap_or_default();
            let output = tokio::time::timeout(Duration::from_secs(8),cmd.output()).await;
            let listing = match output {
                Ok(Ok(out)) if out.status.success() => adapter.parse_catalog(&String::from_utf8_lossy(&out.stdout)),
                _ => Default::default(),
            };
            let source = if listing.models.is_empty() { "pi models.json" } else { "pi --list-models" };
            let models = crate::commands::agents::pi::picker_models(listing, &config, &settings);
            if models.is_empty() { return Err("未读取到 Pi 模型目录".into()); }
            let (configured_model, configured_thinking) = pi_configured_default();
            Ok(json!({
                "models": models, "thinking_embedded": false,
                "configured_model": configured_model, "configured_thinking": configured_thinking,
                "source": source,
            }))
        }
        "omp" => {
            // Use the same local executable and profile as the chat itself.
            let adapter = crate::commands::agents::adapter_for("omp");
            let mut cmd = Command::new(crate::commands::agents::omp::executable());
            let argv = adapter.catalog_argv().ok_or("OMP 未提供模型列表命令")?;
            cmd.args(&argv[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
            hide_console(&mut cmd);
            inject_proxy_env(&mut cmd);
            let output = tokio::time::timeout(Duration::from_secs(20), cmd.output())
                .await.map_err(|_| "读取 OMP 模型列表超时")?
                .map_err(|e| format!("无法启动 OMP。{e}"))?;
            if !output.status.success() {
                return Err("读取 OMP 模型列表失败，请检查本地 OMP 配置".into());
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            let catalog = adapter.parse_catalog(&stdout);
            if catalog.models.is_empty() {
                return Err("OMP 没有返回可用的聊天模型".into());
            }
            let (model, thinking) = omp_configured_default();
            let mut data = catalog.to_json();
            data["configured_model"] = json!(model);
            data["configured_thinking"] = json!(thinking);
            Ok(data)
        }
        "claude" => Ok(claude_catalog(&claude_settings())),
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
            let mut sign_in = false;
            let mut catalog = adapter.parse_catalog("");
            if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(25), cmd.output()).await {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                sign_in = stderr.contains("Please sign in") || stdout.contains("Please sign in");
                if out.status.success() {
                    catalog = adapter.parse_catalog(&stdout);
                    if catalog.models.is_empty() {
                        catalog = adapter.parse_catalog(&stderr);
                    } else if let Some(parent) = cache_path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                        let _ = std::fs::write(&cache_path, stdout.as_bytes());
                    }
                }
            }
            if catalog.models.is_empty() {
                if let Ok(res) = herdr_request(&state, "machine.exec", json!({"argv":["agy","models"],"timeout":25}), Duration::from_secs(27)).await {
                    let bytes = base64_decode(res["stdout"].as_str().unwrap_or_default());
                    let text = String::from_utf8_lossy(&bytes);
                    catalog = adapter.parse_catalog(&text);
                    if !catalog.models.is_empty() {
                        if let Some(parent) = cache_path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                            let _ = std::fs::write(&cache_path, text.as_bytes());
                        }
                    }
                    sign_in |= String::from_utf8_lossy(&base64_decode(res["stderr"].as_str().unwrap_or_default())).contains("Please sign in");
                }
            }
            if catalog.models.is_empty() {
                if let Ok(cached_raw) = std::fs::read_to_string(&cache_path) {
                    let cached_cat = adapter.parse_catalog(&cached_raw);
                    if !cached_cat.models.is_empty() {
                        catalog = cached_cat;
                        catalog.source = "agy models (cached)".to_string();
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
                data["warning"] = json!(if sign_in { "agy models 提示需要登录，请登录 agy 后刷新" }
                    else { "未能读取 agy models，请检查 CLI 后刷新" });
            }
            Ok(data)
        }
        "codex" => {
            use crate::commands::agents::codex;
            let home = codex::home().ok_or("未找到 Codex 主目录")?;
            let content = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
            let (configured, effort) = codex_configured_default(&content);
            let rows = crate::commands::approvals::codex_models().await.unwrap_or_default();
            let mut models = codex::picker_models(&rows);
            let mut source = "codex model/list";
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
            if models.is_empty() { return Err("未读取到 Codex 模型目录".into()); }
            let fallback_levels = json!(crate::plugins::agents::codex::THINKING_LEVELS);
            for model in &mut models {
                if model["thinking"].as_array().is_none_or(|a| a.is_empty()) {
                    model["thinking"] = fallback_levels.clone();
                }
            }
            let selected = configured.or_else(|| models.iter().find(|m| m["is_default"] == true)
                .and_then(|m| m["id"].as_str().map(str::to_owned)));
            Ok(json!({
                "models": models, "thinking_embedded": false,
                "configured_model": selected, "configured_thinking": effort, "source": source,
            }))
        }
        _ => Ok(json!({
            "models": [],
            "thinking_embedded": false,
            "configured_model": null,
            "configured_thinking": null,
            "source": "none",
        })),
    }
}

fn command_on_path(name: &str) -> Option<String> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    #[cfg(windows)]
    {
        let home = home_dir_path();
        if let Ok(appdata) = std::env::var("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local_pb = PathBuf::from(local);
            dirs.push(local_pb.join("npm"));
            dirs.push(local_pb.join("Programs").join("claude"));
            dirs.push(local_pb.join("AnthropicClaude"));
        }
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".claude").join("local"));
        dirs.push(home.join(".bun").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join(".antigravity").join("bin"));
    }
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
    let executable = find_agent_executable_with_plugin(id, &plugin_cfg);
    let available = executable.is_some();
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
            "plugin_id": Value::Null,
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
    {
        let mut cfg = state.config.write().await;
        cfg.custom_agents.retain(|c| c.id != id);
        cfg.agent_disabled.retain(|d| normalize_agent_key(d) != id);
        crate::commands::persist_config(&state, &cfg)?;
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
    Ok(json!({ "ok": true, "agent": key, "enabled": enabled }))
}
