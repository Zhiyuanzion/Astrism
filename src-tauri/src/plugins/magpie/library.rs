use super::Config;
use crate::plugins::PluginConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn is_managed_magpie_id(id: &str) -> bool {
    crate::plugins::agents::spec_for_magpie_id(id).is_some()
}

fn canonical_managed_magpie_id(id: &str) -> Option<&'static str> {
    crate::plugins::agents::spec_for_magpie_id(id).map(|s| s.magpie_id)
}

fn native_agent_label_to_managed(label: &str) -> Option<(&'static str, &'static str)> {
    crate::plugins::agents::spec_for(label).map(|s| (s.magpie_id, s.display_name))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedAgentInfo {
    pub panel_key: String,
    pub magpie_id: String,
    pub label: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibrarySkillItem {
    pub name: String,
    pub description: String,
    pub bundle: String,
    pub source: String,
    pub router: String,
    pub own: bool,
    pub off_here: bool,
    pub agents: Vec<String>,
    pub other_agent_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryMcpItem {
    pub name: String,
    pub transport: String,
    pub target_preview: String,
    pub bundle: String,
    pub paused: bool,
    pub hidden: bool,
    pub local: bool,
    pub router_mode: String,
    pub env_keys: Vec<String>,
    pub header_keys: Vec<String>,
    pub agents: Vec<String>,
    pub other_agent_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryPluginItem {
    pub name: String,
    pub description: String,
    pub version: String,
    pub source: String,
    pub installed: String,
    pub paused: bool,
    pub skill_names: Vec<String>,
    pub mcp_names: Vec<String>,
    pub agents: Vec<String>,
    pub other_agent_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativePluginItem {
    pub agent_label: String,
    pub magpie_id: String,
    pub name: String,
    pub version: String,
    pub status: String,
    pub skills: Vec<String>,
    pub mcps: Vec<String>,
    pub hooks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryOverview {
    pub available: bool,
    pub cli_path: Option<String>,
    pub config_dir: String,
    pub library_exists: bool,
    pub warning: Option<String>,
    pub agents: Vec<ManagedAgentInfo>,
    pub mcp_hub: bool,
    pub skill_router: bool,
    pub skills: Vec<LibrarySkillItem>,
    pub mcp: Vec<LibraryMcpItem>,
    pub plugins: Vec<LibraryPluginItem>,
    pub native_plugins: Vec<NativePluginItem>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LibraryActionRequest {
    Sync,
    SetSkillAgents {
        name: String,
        #[serde(default)]
        agents: Vec<String>,
    },
    SetSkillRouter {
        enabled: bool,
    },
    SetSkillRouterMode {
        name: String,
        mode: String,
    },
    SetSkillHere {
        name: String,
        enabled: bool,
    },
    UpdateSkill {
        #[serde(default)]
        name: Option<String>,
    },
    RemoveSkill {
        name: String,
    },
    SetMcpAgents {
        name: String,
        #[serde(default)]
        agents: Vec<String>,
    },
    SetMcpEnabled {
        name: String,
        enabled: bool,
    },
    SetMcpRouter {
        enabled: bool,
    },
    SetMcpRouterMode {
        name: String,
        mode: String,
    },
    AddMcp {
        name: String,
        transport: String,
        target: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        agents: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        local: bool,
    },
    RemoveMcp {
        name: String,
    },
    ImportPlugin {
        source: String,
        #[serde(default)]
        plugin: Option<String>,
        #[serde(default)]
        agents: Vec<String>,
    },
    SetPluginAgents {
        name: String,
        #[serde(default)]
        agents: Vec<String>,
    },
    SetPluginEnabled {
        name: String,
        enabled: bool,
    },
    UpdatePlugin {
        name: String,
    },
    RemovePlugin {
        name: String,
    },
}

fn managed_agent_infos(all: &PluginConfig) -> Vec<ManagedAgentInfo> {
    crate::plugins::agents::ALL_SPECS
        .iter()
        .filter(|spec| spec.agent_key != "native")
        .map(|spec| ManagedAgentInfo {
            panel_key: spec.agent_key.to_string(),
            magpie_id: spec.magpie_id.to_string(),
            label: spec.display_name.to_string(),
            enabled: !all.is_agent_plugin_disabled(spec.agent_key),
        })
        .collect()
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn resolve_cli_path(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return Some(PathBuf::from(trimmed));
    }

    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("Programs").join("MagpieAI");
            candidates.push(base.join("magpie.com"));
            candidates.push(base.join("magpie.exe"));
        }
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            let base = PathBuf::from(pf).join("MagpieAI");
            candidates.push(base.join("magpie.com"));
            candidates.push(base.join("magpie.exe"));
        }
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
        }
        find_in_path(&["magpie.com", "magpie.exe", "magpie"])
    }

    #[cfg(not(target_os = "windows"))]
    {
        find_in_path(&["magpie"])
    }
}

pub fn resolve_config_dir(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }

    let mut candidates = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            candidates.push(PathBuf::from(xdg).join("magpie"));
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        if !home.is_empty() {
            candidates.push(PathBuf::from(home).join(".config").join("magpie"));
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        if !appdata.is_empty() {
            candidates.push(PathBuf::from(appdata).join("magpie"));
        }
    }

    if let Some(found) = candidates.iter().find(|dir| dir.join("library.json").is_file()) {
        return found.clone();
    }
    if let Some(found) = candidates.iter().find(|dir| dir.is_dir()) {
        return found.clone();
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from(".config/magpie"))
}

fn validate_item_name(name: &str, label: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} 名称不能为空"));
    }
    if trimmed.len() > 160 {
        return Err(format!("{label} 名称过长"));
    }
    if trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("{label} 名称包含非法字符：{trimmed}"));
    }
    Ok(trimmed.to_string())
}

fn validate_source_str(source: &str) -> Result<String, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("插件来源不能为空".to_string());
    }
    if trimmed.starts_with('-') || trimmed.chars().any(|c| c.is_control()) {
        return Err("插件来源格式无效".to_string());
    }
    Ok(trimmed.to_string())
}

fn validate_kv_key(key: &str, label: &str) -> Result<String, String> {
    let trimmed = key.trim();
    if trimmed.is_empty()
        || trimmed.contains('=')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("{label} 键名无效：{key}"));
    }
    Ok(trimmed.to_string())
}

fn validate_managed_agents(agents: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in agents {
        let Some(canon) = canonical_managed_magpie_id(raw) else {
            return Err(format!("不支持未接入的 Agent 标识：{raw}"));
        };
        if seen.insert(canon) {
            out.push(canon.to_string());
        }
    }
    Ok(out)
}

fn partition_agents(raw_agents: &[String]) -> (Vec<String>, usize) {
    let mut managed = Vec::new();
    let mut seen_managed = BTreeSet::new();
    let mut other_count = 0usize;
    for a in raw_agents {
        let trimmed = a.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(canon) = canonical_managed_magpie_id(trimmed) {
            if seen_managed.insert(canon) {
                managed.push(canon.to_string());
            }
        } else {
            other_count += 1;
        }
    }
    (managed, other_count)
}

pub fn merge_managed_agents_preserving_external(
    existing_agents: &[String],
    requested_managed: &[String],
) -> Result<String, String> {
    let validated = validate_managed_agents(requested_managed)?;
    let mut merged = Vec::new();
    let mut seen = BTreeSet::new();

    for a in existing_agents {
        let trimmed = a.trim();
        if trimmed.is_empty() || is_managed_magpie_id(trimmed) {
            continue;
        }
        let key = trimmed.to_ascii_lowercase();
        if seen.insert(key) {
            merged.push(trimmed.to_string());
        }
    }
    for m in validated {
        if seen.insert(m.clone()) {
            merged.push(m);
        }
    }
    if merged.is_empty() {
        Ok("none".to_string())
    } else {
        Ok(merged.join(","))
    }
}

fn str_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn flatten_string_leaves(val: Option<&Value>) -> Vec<String> {
    fn walk(v: &Value, set: &mut BTreeSet<String>) {
        match v {
            Value::String(s) => {
                let t = s.trim();
                if !t.is_empty() {
                    set.insert(t.to_string());
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, set);
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    walk(item, set);
                }
            }
            _ => {}
        }
    }
    let mut set = BTreeSet::new();
    if let Some(v) = val {
        walk(v, &mut set);
    }
    set.into_iter().collect()
}

fn object_sorted_keys(val: Option<&Value>) -> Vec<String> {
    let Some(map) = val.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut keys: Vec<String> = map.keys().cloned().collect();
    keys.sort();
    keys
}

fn pick_str(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    String::new()
}

fn pick_bool(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> bool {
    for k in keys {
        if let Some(v) = obj.get(*k) {
            if let Some(b) = v.as_bool() {
                return b;
            }
        }
    }
    false
}

fn sanitize_url_preview(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut parsed) = reqwest::Url::parse(trimmed) else {
        return trimmed.split('?').next().unwrap_or(trimmed).to_string();
    };
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    parsed.to_string()
}

fn looks_sensitive_key(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["token", "secret", "key", "password", "passwd", "auth", "bearer"]
        .iter()
        .any(|kw| lower.contains(kw))
}

fn sanitize_command_preview(command: &str, args: &[String]) -> String {
    let mut parts = Vec::new();
    let cmd = command.trim();
    if !cmd.is_empty() {
        parts.push(cmd.to_string());
    }
    let mut redact_next = false;
    for arg in args {
        if redact_next {
            parts.push("***".to_string());
            redact_next = false;
            continue;
        }
        if let Some((k, _)) = arg.split_once('=') {
            if looks_sensitive_key(k) {
                parts.push(format!("{k}=***"));
                continue;
            }
        }
        if arg.starts_with('-') && looks_sensitive_key(arg) {
            parts.push(arg.clone());
            redact_next = true;
            continue;
        }
        parts.push(arg.clone());
    }
    parts.join(" ")
}

fn extract_skill_description(config_dir: &Path, name: &str, home: &str) -> String {
    let mut candidates = Vec::new();
    if !home.trim().is_empty() {
        let p = PathBuf::from(home.trim());
        candidates.push(p.join("SKILL.md"));
        candidates.push(p.join("skill.md"));
    }
    let lib_skill_dir = config_dir.join("library").join("skills").join(name);
    candidates.push(lib_skill_dir.join("SKILL.md"));
    candidates.push(lib_skill_dir.join("skill.md"));

    for path in candidates {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(desc) = parse_frontmatter_description(&raw) {
            return desc;
        }
    }
    String::new()
}

fn parse_frontmatter_description(raw: &str) -> Option<String> {
    let mut lines = raw.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    let mut collected = String::new();
    let mut capturing_block = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if capturing_block {
            if line.starts_with(' ') || line.starts_with('\t') {
                if !collected.is_empty() {
                    collected.push(' ');
                }
                collected.push_str(trimmed);
                continue;
            } else {
                break;
            }
        }
        if let Some(rest) = trimmed.strip_prefix("description:") {
            let val = rest.trim();
            if val == ">" || val == "|" || val == ">-" || val == "|-" {
                capturing_block = true;
                continue;
            }
            let unquoted = val.trim_matches('"').trim_matches('\'').trim();
            if !unquoted.is_empty() {
                collected = unquoted.to_string();
                break;
            }
        }
    }
    let cleaned = collected.trim();
    if cleaned.is_empty() {
        return None;
    }
    let truncated: String = cleaned.chars().take(220).collect();
    Some(truncated)
}

pub fn parse_library_json_value(
    raw: &Value,
    config_dir: Option<&Path>,
) -> (bool, bool, Vec<LibrarySkillItem>, Vec<LibraryMcpItem>, Vec<LibraryPluginItem>) {
    let mcp_hub = raw.get("mcpHub").and_then(Value::as_bool).unwrap_or(false);
    let skill_router = raw
        .get("skillRouter")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let mut skills = Vec::new();
    if let Some(arr) = raw.get("skills").and_then(Value::as_array) {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let name = pick_str(obj, &["name"]);
            if name.is_empty() {
                continue;
            }
            let raw_agents = str_array(obj.get("agents"));
            let (agents, other_agent_count) = partition_agents(&raw_agents);
            let home = pick_str(obj, &["home"]);
            let description = config_dir
                .map(|dir| extract_skill_description(dir, &name, &home))
                .unwrap_or_default();
            let own = match obj.get("own") {
                Some(Value::Bool(b)) => *b,
                Some(Value::String(s)) => !s.trim().is_empty(),
                Some(Value::Object(m)) => !m.is_empty(),
                Some(Value::Array(a)) => !a.is_empty(),
                _ => false,
            };
            let off_here = pick_bool(obj, &["offHere", "off_here", "paused", "off", "disabled"]);
            skills.push(LibrarySkillItem {
                name,
                description,
                bundle: pick_str(obj, &["bundle"]),
                source: pick_str(obj, &["source", "from"]),
                router: pick_str(obj, &["router"]),
                own,
                off_here,
                agents,
                other_agent_count,
            });
        }
    }
    skills.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    let mut mcp = Vec::new();
    if let Some(arr) = raw.get("mcp").and_then(Value::as_array) {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let name = pick_str(obj, &["name"]);
            if name.is_empty() {
                continue;
            }
            let transport = {
                let t = pick_str(obj, &["transport"]);
                if !t.is_empty() {
                    t
                } else if !pick_str(obj, &["url"]).is_empty() {
                    "http".to_string()
                } else {
                    "stdio".to_string()
                }
            };
            let url = pick_str(obj, &["url"]);
            let command = pick_str(obj, &["command"]);
            let args = str_array(obj.get("args"));
            let target_preview = if !url.is_empty() {
                sanitize_url_preview(&url)
            } else {
                sanitize_command_preview(&command, &args)
            };
            let raw_agents = str_array(obj.get("agents"));
            let (agents, other_agent_count) = partition_agents(&raw_agents);
            let direct_flag = pick_bool(obj, &["direct"]);
            let router_str = pick_str(obj, &["router", "routerMode", "router_mode"]);
            let router_mode = if direct_flag || router_str.eq_ignore_ascii_case("direct") {
                "direct".to_string()
            } else {
                "shared".to_string()
            };
            mcp.push(LibraryMcpItem {
                name,
                transport,
                target_preview,
                bundle: pick_str(obj, &["bundle"]),
                paused: pick_bool(obj, &["paused", "off", "disabled"]),
                hidden: pick_bool(obj, &["hidden"]),
                local: pick_bool(obj, &["local"]),
                router_mode,
                env_keys: object_sorted_keys(obj.get("env")),
                header_keys: object_sorted_keys(obj.get("headers")),
                agents,
                other_agent_count,
            });
        }
    }
    mcp.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    let mut plugins = Vec::new();
    if let Some(arr) = raw.get("plugins").and_then(Value::as_array) {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let name = pick_str(obj, &["name"]);
            if name.is_empty() {
                continue;
            }
            let raw_agents = str_array(obj.get("agents"));
            let (agents, other_agent_count) = partition_agents(&raw_agents);
            plugins.push(LibraryPluginItem {
                name,
                description: pick_str(obj, &["description"]),
                version: pick_str(obj, &["version"]),
                source: pick_str(obj, &["source"]),
                installed: pick_str(obj, &["installed"]),
                paused: pick_bool(obj, &["paused", "off", "disabled"]),
                skill_names: flatten_string_leaves(obj.get("skillNames")),
                mcp_names: flatten_string_leaves(obj.get("mcpNames")),
                agents,
                other_agent_count,
            });
        }
    }
    plugins.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    (mcp_hub, skill_router, skills, mcp, plugins)
}

pub fn parse_native_plugins_output(stdout: &str) -> Vec<NativePluginItem> {
    let mut items: Vec<NativePluginItem> = Vec::new();
    let mut current_included = false;

    for raw_line in stdout.lines() {
        if raw_line.trim().is_empty() {
            continue;
        }
        if raw_line.starts_with(' ') || raw_line.starts_with('\t') {
            if !current_included {
                continue;
            }
            let Some(cur) = items.last_mut() else {
                continue;
            };
            let trimmed = raw_line.trim();
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            let kind = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").trim();
            if rest.is_empty() {
                continue;
            }
            match kind {
                "skill" => cur.skills.push(rest.to_string()),
                "mcp" => {
                    let mcp_name = rest.split_whitespace().next().unwrap_or(rest);
                    cur.mcps.push(mcp_name.to_string());
                }
                "hook" => cur.hooks.push(rest.to_string()),
                _ => {}
            }
            continue;
        }

        // Top-level header: "<Agent>  <name> [version]  (<status>)"
        let segments: Vec<&str> = raw_line
            .split("  ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if segments.len() < 2 {
            current_included = false;
            continue;
        }
        let Some((magpie_id, agent_label)) = native_agent_label_to_managed(segments[0]) else {
            current_included = false;
            continue;
        };

        let mut name_ver = segments[1].split_whitespace();
        let name = name_ver.next().unwrap_or("").to_string();
        if name.is_empty() {
            current_included = false;
            continue;
        }
        let version = name_ver.collect::<Vec<_>>().join(" ");
        let status = segments
            .get(2)
            .map(|s| s.trim_start_matches('(').trim_end_matches(')').trim().to_string())
            .unwrap_or_default();

        items.push(NativePluginItem {
            agent_label: agent_label.to_string(),
            magpie_id: magpie_id.to_string(),
            name,
            version,
            status,
            skills: Vec::new(),
            mcps: Vec::new(),
            hooks: Vec::new(),
        });
        current_included = true;
    }

    items
}

fn read_library_raw(config_dir: &Path) -> Result<Option<Value>, String> {
    let path = config_dir.join("library.json");
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
    Ok(Some(val))
}

fn find_existing_agents(raw: Option<&Value>, section: &str, name: &str) -> Vec<String> {
    let Some(arr) = raw.and_then(|v| v.get(section)).and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .find(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n == name)
        })
        .map(|item| str_array(item.get("agents")))
        .unwrap_or_default()
}

pub fn build_action_cli_args(
    req: &LibraryActionRequest,
    raw_library: Option<&Value>,
) -> Result<(Vec<String>, String, Vec<String>), String> {
    let mut secrets_to_redact = Vec::new();
    let (args, msg) = match req {
        LibraryActionRequest::Sync => (
            vec!["library".into(), "sync".into()],
            "已同步 Magpie 资源库到已接入 Agent".into(),
        ),
        LibraryActionRequest::SetSkillAgents { name, agents } => {
            let name = validate_item_name(name, "Skill")?;
            let existing = find_existing_agents(raw_library, "skills", &name);
            let merged = merge_managed_agents_preserving_external(&existing, agents)?;
            (
                vec![
                    "library".into(),
                    "skill".into(),
                    "agents".into(),
                    name.clone(),
                    merged,
                ],
                format!("已更新 Skill {name} 的接入 Agent 分配"),
            )
        }
        LibraryActionRequest::SetSkillRouter { enabled } => (
            vec![
                "library".into(),
                "skill".into(),
                "router".into(),
                if *enabled { "on" } else { "off" }.into(),
            ],
            format!("Skill Router 已{}", if *enabled { "开启" } else { "关闭" }),
        ),
        LibraryActionRequest::SetSkillRouterMode { name, mode } => {
            let name = validate_item_name(name, "Skill")?;
            let mode = match mode.trim() {
                "routed" => "routed",
                "direct" => "direct",
                other => return Err(format!("无效的 Skill 路由模式：{other}")),
            };
            (
                vec![
                    "library".into(),
                    "skill".into(),
                    "router".into(),
                    name.clone(),
                    mode.into(),
                ],
                format!(
                    "Skill {name} 已切换为{}",
                    if mode == "direct" { "直连" } else { "路由" }
                ),
            )
        }
        LibraryActionRequest::SetSkillHere { name, enabled } => {
            let name = validate_item_name(name, "Skill")?;
            (
                vec![
                    "library".into(),
                    "skill".into(),
                    if *enabled { "on-here" } else { "off-here" }.into(),
                    name.clone(),
                ],
                format!(
                    "Skill {name} 已在本机{}",
                    if *enabled { "启用" } else { "停用" }
                ),
            )
        }
        LibraryActionRequest::UpdateSkill { name } => {
            let mut cmd = vec!["library".into(), "skill".into(), "update".into()];
            let msg = if let Some(n) = name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let valid = validate_item_name(n, "Skill")?;
                cmd.push(valid.clone());
                format!("已更新 Skill {valid}")
            } else {
                "已检查并更新全部 Skill".into()
            };
            (cmd, msg)
        }
        LibraryActionRequest::RemoveSkill { name } => {
            let name = validate_item_name(name, "Skill")?;
            (
                vec!["library".into(), "skill".into(), "rm".into(), name.clone()],
                format!("已移除 Skill {name}（已保留 Magpie 备份）"),
            )
        }
        LibraryActionRequest::SetMcpAgents { name, agents } => {
            let name = validate_item_name(name, "MCP")?;
            let existing = find_existing_agents(raw_library, "mcp", &name);
            let merged = merge_managed_agents_preserving_external(&existing, agents)?;
            (
                vec![
                    "library".into(),
                    "mcp".into(),
                    "agents".into(),
                    name.clone(),
                    merged,
                ],
                format!("已更新 MCP {name} 的接入 Agent 分配"),
            )
        }
        LibraryActionRequest::SetMcpEnabled { name, enabled } => {
            let name = validate_item_name(name, "MCP")?;
            (
                vec![
                    "library".into(),
                    "mcp".into(),
                    if *enabled { "on" } else { "off" }.into(),
                    name.clone(),
                ],
                format!(
                    "MCP {name} 已{}",
                    if *enabled { "启用" } else { "停用" }
                ),
            )
        }
        LibraryActionRequest::SetMcpRouter { enabled } => (
            vec![
                "library".into(),
                "mcp".into(),
                "router".into(),
                if *enabled { "on" } else { "off" }.into(),
            ],
            format!("MCP Hub 已{}", if *enabled { "开启" } else { "关闭" }),
        ),
        LibraryActionRequest::SetMcpRouterMode { name, mode } => {
            let name = validate_item_name(name, "MCP")?;
            let mode = match mode.trim() {
                "shared" => "shared",
                "direct" => "direct",
                other => return Err(format!("无效的 MCP 路由模式：{other}")),
            };
            (
                vec![
                    "library".into(),
                    "mcp".into(),
                    "router".into(),
                    name.clone(),
                    mode.into(),
                ],
                format!(
                    "MCP {name} 已切换为{}",
                    if mode == "direct" { "直连" } else { "Hub 共享" }
                ),
            )
        }
        LibraryActionRequest::AddMcp {
            name,
            transport,
            target,
            args: extra_args,
            agents,
            env,
            headers,
            local,
        } => {
            let name = validate_item_name(name, "MCP")?;
            let transport = transport.trim().to_ascii_lowercase();
            let target = target.trim();
            if target.is_empty() || target.chars().any(|c| c.is_control()) {
                return Err("MCP 命令或 URL 不能为空且不能包含控制字符".into());
            }
            let validated_agents = validate_managed_agents(agents)?;
            let agents_arg = if validated_agents.is_empty() {
                "agents=none".to_string()
            } else {
                format!("agents={}", validated_agents.join(","))
            };

            let mut cmd = vec!["library".into(), "mcp".into(), "add".into(), name.clone()];
            match transport.as_str() {
                "http" => {
                    if !(target.starts_with("http://") || target.starts_with("https://")) {
                        return Err("HTTP MCP 地址必须以 http:// 或 https:// 开头".into());
                    }
                    cmd.push(target.to_string());
                    cmd.push(agents_arg);
                    for (k, v) in headers {
                        let key = validate_kv_key(k, "Header")?;
                        if v.chars().any(|c| c.is_control()) {
                            return Err(format!("Header {key} 的值包含非法控制字符"));
                        }
                        if !v.trim().is_empty() {
                            secrets_to_redact.push(v.clone());
                        }
                        cmd.push(format!("header={key}={v}"));
                    }
                    if *local {
                        cmd.push("--local".into());
                    }
                }
                "stdio" => {
                    cmd.push(agents_arg);
                    for (k, v) in env {
                        let key = validate_kv_key(k, "环境变量")?;
                        if v.chars().any(|c| c.is_control()) {
                            return Err(format!("环境变量 {key} 的值包含非法控制字符"));
                        }
                        if !v.trim().is_empty() {
                            secrets_to_redact.push(v.clone());
                        }
                        cmd.push(format!("env={key}={v}"));
                    }
                    if *local {
                        cmd.push("--local".into());
                    }
                    cmd.push("--".into());
                    cmd.push(target.to_string());
                    for arg in extra_args {
                        if arg.chars().any(|c| c.is_control()) {
                            return Err("MCP 启动参数包含非法控制字符".into());
                        }
                        cmd.push(arg.clone());
                    }
                }
                other => return Err(format!("不支持的 MCP 传输方式：{other}")),
            }
            (cmd, format!("已添加 MCP {name}"))
        }
        LibraryActionRequest::RemoveMcp { name } => {
            let name = validate_item_name(name, "MCP")?;
            (
                vec!["library".into(), "mcp".into(), "rm".into(), name.clone()],
                format!("已移除 MCP {name}"),
            )
        }
        LibraryActionRequest::ImportPlugin {
            source,
            plugin,
            agents,
        } => {
            let source = validate_source_str(source)?;
            let validated_agents = validate_managed_agents(agents)?;
            let agents_arg = if validated_agents.is_empty() {
                "agents=none".to_string()
            } else {
                format!("agents={}", validated_agents.join(","))
            };
            let mut cmd = vec!["library".into(), "plugin".into(), "import".into(), source.clone()];
            if let Some(p) = plugin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                cmd.push(validate_item_name(p, "子插件")?);
            }
            cmd.push(agents_arg);
            (cmd, format!("已导入插件来源 {source}"))
        }
        LibraryActionRequest::SetPluginAgents { name, agents } => {
            let name = validate_item_name(name, "插件")?;
            let existing = find_existing_agents(raw_library, "plugins", &name);
            let merged = merge_managed_agents_preserving_external(&existing, agents)?;
            (
                vec![
                    "library".into(),
                    "plugin".into(),
                    "agents".into(),
                    name.clone(),
                    merged,
                ],
                format!("已更新插件 {name} 的接入 Agent 分配"),
            )
        }
        LibraryActionRequest::SetPluginEnabled { name, enabled } => {
            let name = validate_item_name(name, "插件")?;
            (
                vec![
                    "library".into(),
                    "plugin".into(),
                    if *enabled { "on" } else { "off" }.into(),
                    name.clone(),
                ],
                format!(
                    "插件 {name} 已{}",
                    if *enabled { "启用" } else { "停用" }
                ),
            )
        }
        LibraryActionRequest::UpdatePlugin { name } => {
            let name = validate_item_name(name, "插件")?;
            (
                vec![
                    "library".into(),
                    "plugin".into(),
                    "update".into(),
                    name.clone(),
                ],
                format!("已更新插件 {name}"),
            )
        }
        LibraryActionRequest::RemovePlugin { name } => {
            let name = validate_item_name(name, "插件")?;
            (
                vec!["library".into(), "plugin".into(), "rm".into(), name.clone()],
                format!("已移除插件 {name}"),
            )
        }
    };

    Ok((args, msg, secrets_to_redact))
}

fn redact_secrets(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            out = out.replace(trimmed, "***");
        }
    }
    out
}

async fn exec_magpie_cli(
    cli: &Path,
    args: &[String],
    timeout_secs: u64,
    secrets: &[String],
) -> Result<String, String> {
    let mut cmd = tokio::process::Command::new(cli);
    cmd.args(args);
    cmd.kill_on_drop(true).stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| format!("执行 Magpie CLI 超时（{timeout_secs}s）"))?
        .map_err(|e| format!("无法启动 Magpie CLI ({})：{e}", cli.display()))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("退出码 {:?}", output.status.code())
        };
        let safe = redact_secrets(&detail, secrets);
        let clipped: String = safe.chars().take(400).collect();
        return Err(format!("Magpie CLI 执行失败：{clipped}"));
    }
    Ok(stdout)
}

pub async fn get_overview(all: &PluginConfig, cfg: &Config) -> Result<LibraryOverview, String> {
    let cli = resolve_cli_path(&cfg.magpie_cli_path);
    let cli_exists = cli.as_ref().is_some_and(|p| p.is_file());
    let config_dir = resolve_config_dir(&cfg.magpie_config_dir);
    let agents = managed_agent_infos(all);

    let mut warnings = Vec::new();
    let raw = match read_library_raw(&config_dir) {
        Ok(v) => v,
        Err(err) => {
            warnings.push(err);
            None
        }
    };
    let library_exists = raw.is_some();

    let (mcp_hub, skill_router, skills, mcp, plugins) = if let Some(ref val) = raw {
        parse_library_json_value(val, Some(&config_dir))
    } else {
        (false, false, Vec::new(), Vec::new(), Vec::new())
    };

    let native_plugins = if cli_exists {
        let cli_path = cli.as_ref().unwrap();
        let args = vec!["library".to_string(), "native".to_string()];
        match exec_magpie_cli(cli_path, &args, 10, &[]).await {
            Ok(out) => parse_native_plugins_output(&out),
            Err(err) => {
                warnings.push(format!("读取原生插件列表失败：{err}"));
                Vec::new()
            }
        }
    } else {
        if cli.is_some() {
            warnings.push(format!(
                "配置的 Magpie CLI 路径不存在：{}",
                cli.as_ref().unwrap().display()
            ));
        } else {
            warnings.push("未检测到 Magpie CLI，仅可只读查看；请在插件设置中填写 Magpie CLI 路径。".into());
        }
        Vec::new()
    };

    if !library_exists {
        warnings.push(format!(
            "未在 {} 找到 library.json，请确认 Magpie 配置目录。",
            config_dir.display()
        ));
    }

    Ok(LibraryOverview {
        available: cli_exists,
        cli_path: cli.map(|p| p.display().to_string()),
        config_dir: config_dir.display().to_string(),
        library_exists,
        warning: if warnings.is_empty() {
            None
        } else {
            Some(warnings.join(" "))
        },
        agents,
        mcp_hub,
        skill_router,
        skills,
        mcp,
        plugins,
        native_plugins,
    })
}

pub async fn run_action(
    all: &PluginConfig,
    cfg: &Config,
    input: Value,
) -> Result<Value, String> {
    let req: LibraryActionRequest =
        serde_json::from_value(input).map_err(|e| format!("资源库操作参数无效：{e}"))?;
    let cli = resolve_cli_path(&cfg.magpie_cli_path)
        .filter(|p| p.is_file())
        .ok_or_else(|| "未检测到可用的 Magpie CLI，请先在插件设置中配置 Magpie CLI 路径".to_string())?;
    let config_dir = resolve_config_dir(&cfg.magpie_config_dir);
    let raw_library = read_library_raw(&config_dir)?;
    let (args, msg, secrets) = build_action_cli_args(&req, raw_library.as_ref())?;
    let _stdout = exec_magpie_cli(&cli, &args, 60, &secrets).await?;
    let overview = get_overview(all, cfg).await?;
    Ok(json!({
        "ok": true,
        "message": msg,
        "overview": overview,
    }))
}

fn write_file_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if let Ok(existing) = std::fs::read_to_string(path) {
        if existing == content {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 Magpie Skill 目录失败（{}）：{e}", parent.display()))?;
    }
    crate::commands::write_atomic(path, content.as_bytes())
        .map_err(|e| format!("写入 Magpie Skill 失败（{}）：{e}", path.display()))?;
    Ok(true)
}

/// Register or update a built-in skill inside a Magpie config directory
/// (`<config_dir>/library/skills/<name>/SKILL.md` + `library.json`).
/// Returns `Ok(true)` if the skill file or `library.json` changed.
pub(crate) fn register_builtin_skill_in_dir(
    config_dir: &Path,
    all: &PluginConfig,
    name: &str,
    skill_md: &str,
) -> Result<bool, String> {
    let name = validate_item_name(name, "Skill")?;
    let lib_path = config_dir.join("library.json");
    if !lib_path.is_file() {
        return Ok(false);
    }

    let skill_path = config_dir
        .join("library")
        .join("skills")
        .join(&name)
        .join("SKILL.md");
    let mut changed = write_file_if_changed(&skill_path, skill_md)?;

    let raw_text = std::fs::read_to_string(&lib_path)
        .map_err(|e| format!("读取 {} 失败：{e}", lib_path.display()))?;
    let mut raw: Value = serde_json::from_str(&raw_text)
        .map_err(|e| format!("解析 {} 失败：{e}", lib_path.display()))?;

    let Some(root_obj) = raw.as_object_mut() else {
        return Err(format!("{} 根节点不是 JSON 对象", lib_path.display()));
    };
    let skills_arr = root_obj
        .entry("skills".to_string())
        .or_insert_with(|| json!([]));
    let Some(skills) = skills_arr.as_array_mut() else {
        return Err(format!("{} 中的 skills 字段不是数组", lib_path.display()));
    };

    let exists = skills.iter().any(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n == name)
    });
    if !exists {
        let default_agents: Vec<String> = crate::plugins::agents::ALL_SPECS
            .iter()
            .filter(|spec| spec.agent_key != "native" && !all.is_agent_plugin_disabled(spec.agent_key))
            .map(|spec| spec.magpie_id.to_string())
            .collect();
        skills.push(json!({
            "name": name,
            "bundle": "",
            "source": "astrism-builtin",
            "own": true,
            "agents": default_agents,
        }));
        let mut serialized = serde_json::to_string_pretty(&raw)
            .map_err(|e| format!("序列化 {} 失败：{e}", lib_path.display()))?;
        serialized.push('\n');
        crate::commands::write_atomic(&lib_path, serialized.as_bytes())
            .map_err(|e| format!("写入 {} 失败：{e}", lib_path.display()))?;
        changed = true;
    }

    Ok(changed)
}

/// Register a built-in skill in Magpie's library and trigger `magpie library sync`
/// when changes are written and the Magpie CLI is available.
pub(crate) async fn register_builtin_skill(
    all: &PluginConfig,
    cfg: &Config,
    name: &str,
    skill_md: &str,
) -> Result<bool, String> {
    let config_dir = resolve_config_dir(&cfg.magpie_config_dir);
    let changed = register_builtin_skill_in_dir(&config_dir, all, name, skill_md)?;
    if changed {
        if let Some(cli) = resolve_cli_path(&cfg.magpie_cli_path).filter(|p| p.is_file()) {
            let args = vec!["library".to_string(), "sync".to_string()];
            exec_magpie_cli(&cli, &args, 30, &[]).await?;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_managed_agents_preserves_external_agents() {
        let existing: Vec<String> = vec![
            "alma",
            "claude",
            "codex",
            "copilot",
            "cursor",
            "dsh",
            "hermes",
            "omp",
            "workbuddy",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let merged = merge_managed_agents_preserving_external(
            &existing,
            &["claude".into(), "antigravity".into(), "pi".into()],
        )
        .unwrap();
        assert_eq!(
            merged,
            "alma,copilot,cursor,hermes,workbuddy,claude,antigravity,pi"
        );

        let cleared_managed =
            merge_managed_agents_preserving_external(&existing, &[]).unwrap();
        assert_eq!(cleared_managed, "alma,copilot,cursor,hermes,workbuddy");

        let all_empty = merge_managed_agents_preserving_external(
            &["claude".into(), "codex".into()],
            &[],
        )
        .unwrap();
        assert_eq!(all_empty, "none");
    }

    #[test]
    fn parses_library_json_and_masks_secrets() {
        let fixture = json!({
            "mcpHub": true,
            "skillRouter": true,
            "skills": [
                {
                    "name": "agent-browser",
                    "bundle": "",
                    "source": "vercel-labs/agent-browser",
                    "router": "direct",
                    "own": true,
                    "offHere": true,
                    "agents": ["antigravity", "claude", "codex", "copilot", "cursor", "dsh", "omp", "pi", "workbuddy"]
                }
            ],
            "mcp": [
                {
                    "name": "secret-http",
                    "transport": "http",
                    "url": "https://user:superpass@example.com/mcp?api_key=sk-secret-123",
                    "headers": { "Authorization": "Bearer secret-header-999", "X-Team": "alpha" },
                    "agents": ["claude", "cursor", "alma"],
                    "paused": false,
                    "local": true,
                    "direct": true
                },
                {
                    "name": "secret-stdio",
                    "transport": "stdio",
                    "command": "npx",
                    "args": ["-y", "demo-mcp", "--api-key", "raw-secret-cli", "TOKEN=inline-secret"],
                    "env": { "MY_API_KEY": "env-secret-value" },
                    "agents": ["codex", "omp"]
                }
            ],
            "plugins": [
                {
                    "name": "chrome-devtools-mcp",
                    "description": "Chrome DevTools integration",
                    "version": "1.17.0",
                    "source": "anthropics/claude-plugins-official",
                    "installed": "2026-12-19T14:50:37+08:00",
                    "agents": ["claude", "copilot", "omp", "pi"],
                    "skillNames": {
                        "skills/a11y:a11y": ["a11y-debugging"],
                        "skills/cdp:cdp": ["chrome-devtools"]
                    },
                    "mcpNames": {
                        "chrome-devtools": ["chrome-devtools-mcp-chrome-devtools"]
                    }
                }
            ]
        });

        let (mcp_hub, skill_router, skills, mcp, plugins) =
            parse_library_json_value(&fixture, None);
        assert!(mcp_hub);
        assert!(skill_router);

        assert_eq!(skills.len(), 1);
        assert_eq!(
            skills[0].agents,
            vec!["antigravity", "claude", "codex", "dsh", "omp", "pi"]
        );
        assert_eq!(skills[0].other_agent_count, 3);
        assert!(skills[0].own);
        assert!(skills[0].off_here);

        assert_eq!(mcp.len(), 2);
        let http_item = mcp.iter().find(|m| m.name == "secret-http").unwrap();
        assert_eq!(http_item.agents, vec!["claude"]);
        assert_eq!(http_item.other_agent_count, 2);
        assert_eq!(http_item.router_mode, "direct");
        assert!(http_item.local);
        assert_eq!(http_item.header_keys, vec!["Authorization", "X-Team"]);
        assert_eq!(http_item.target_preview, "https://example.com/mcp");

        let stdio_item = mcp.iter().find(|m| m.name == "secret-stdio").unwrap();
        assert_eq!(stdio_item.env_keys, vec!["MY_API_KEY"]);
        assert_eq!(
            stdio_item.target_preview,
            "npx -y demo-mcp --api-key *** TOKEN=***"
        );

        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].agents, vec!["claude", "omp", "pi"]);
        assert_eq!(plugins[0].other_agent_count, 1);
        assert_eq!(
            plugins[0].skill_names,
            vec!["a11y-debugging", "chrome-devtools"]
        );
        assert_eq!(
            plugins[0].mcp_names,
            vec!["chrome-devtools-mcp-chrome-devtools"]
        );

        let serialized = serde_json::to_string(&(&skills, &mcp, &plugins)).unwrap();
        for leaked in [
            "superpass",
            "sk-secret-123",
            "secret-header-999",
            "raw-secret-cli",
            "inline-secret",
            "env-secret-value",
        ] {
            assert!(!serialized.contains(leaked), "leaked secret: {leaked}");
        }
    }

    #[test]
    fn parses_native_plugins_filtered_to_managed_agents() {
        let sample = "\
Codex  visualize 1.1.1  (user, on in its settings)
    skill    visualize
Codex  defense-factory 0.1.24  (user, state unknown)
    skill    security-scan
    mcp      daybreak-local  stdio
    hook     Stop  mcp_tool test/stop
Cursor  cursor-only 0.5.0  (user, on in its settings)
    skill    should-be-filtered
Pi  pi-subagents 0.88.1  (user, on in its settings)
    skill    council-mode
    skill    pi-subagents
";
        let parsed = parse_native_plugins_output(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].magpie_id, "codex");
        assert_eq!(parsed[0].name, "visualize");
        assert_eq!(parsed[0].skills, vec!["visualize"]);
        assert_eq!(parsed[1].mcps, vec!["daybreak-local"]);
        assert_eq!(parsed[1].hooks.len(), 1);
        assert_eq!(parsed[2].magpie_id, "pi");
        assert_eq!(parsed[2].skills, vec!["council-mode", "pi-subagents"]);
    }

    #[test]
    fn builds_safe_cli_args_and_rejects_bad_inputs() {
        let add_stdio = LibraryActionRequest::AddMcp {
            name: "context7".into(),
            transport: "stdio".into(),
            target: "npx".into(),
            args: vec!["-y".into(), "@upstash/context7-mcp".into()],
            agents: vec!["claude".into(), "codex".into()],
            env: BTreeMap::from([("API_KEY".into(), "topsecret".into())]),
            headers: BTreeMap::new(),
            local: true,
        };
        let (args, _, secrets) = build_action_cli_args(&add_stdio, None).unwrap();
        assert_eq!(
            args,
            vec![
                "library",
                "mcp",
                "add",
                "context7",
                "agents=claude,codex",
                "env=API_KEY=topsecret",
                "--local",
                "--",
                "npx",
                "-y",
                "@upstash/context7-mcp",
            ]
        );
        assert_eq!(secrets, vec!["topsecret"]);

        let import_none = LibraryActionRequest::ImportPlugin {
            source: "anthropics/claude-plugins-official".into(),
            plugin: Some("chrome-devtools-mcp".into()),
            agents: vec![],
        };
        let (args, _, _) = build_action_cli_args(&import_none, None).unwrap();
        assert_eq!(
            args,
            vec![
                "library",
                "plugin",
                "import",
                "anthropics/claude-plugins-official",
                "chrome-devtools-mcp",
                "agents=none",
            ]
        );

        let bad_name = LibraryActionRequest::RemoveSkill {
            name: "--all".into(),
        };
        assert!(build_action_cli_args(&bad_name, None).is_err());

        let bad_agent = LibraryActionRequest::SetSkillAgents {
            name: "demo".into(),
            agents: vec!["cursor".into()],
        };
        assert!(build_action_cli_args(&bad_agent, None).is_err());
    }
}
