use super::*;

pub(crate) const MAX_MENTION_FILE_BYTES: u64 = 256 * 1024;

fn clean_mention_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return None;
    }
    if trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.to_string())
}

pub(crate) fn push_mention(
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
    id: &str,
    label: &str,
    kind: &str,
    desc: &str,
    source: &str,
) {
    let Some(clean_id) = clean_mention_id(id) else {
        return;
    };
    let dedup = clean_id.to_ascii_lowercase();
    if !seen.insert(dedup) {
        return;
    }
    let clean_label = if label.trim().is_empty() {
        clean_id.clone()
    } else {
        label.trim().to_string()
    };
    let clean_desc = desc.split_whitespace().collect::<Vec<_>>().join(" ");
    items.push(json!({
        "id": clean_id,
        "label": clean_label,
        "kind": kind,
        "desc": truncate_chars(&clean_desc, MAX_SLASH_DESC_CHARS),
        "source": source,
    }));
}

pub(crate) fn read_bounded_json(path: &Path) -> Option<Value> {
    let text = read_bounded_utf8(path, MAX_MENTION_FILE_BYTES)?;
    serde_json::from_str(&text).ok()
}

pub(crate) fn add_json_object_keys(
    val: Option<&Value>,
    kind: &str,
    desc: &str,
    source: &str,
    only_truthy: bool,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let Some(obj) = val.and_then(Value::as_object) else {
        return;
    };
    let mut keys: Vec<&String> = obj.keys().collect();
    keys.sort();
    for k in keys {
        if *budget == 0 {
            break;
        }
        let v = &obj[k];
        if only_truthy && v.as_bool() == Some(false) {
            continue;
        }
        let label = k.split('@').next().unwrap_or(k).trim();
        let entry_desc = v
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(desc);
        *budget = budget.saturating_sub(1);
        push_mention(items, seen, k, label, kind, entry_desc, source);
    }
}

pub(crate) fn scan_mention_entries(
    root: &Path,
    kind: &str,
    default_desc: &str,
    source: &str,
    include_files: bool,
    skip_dirs: &[&str],
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    if *budget == 0 || !root.is_dir() {
        return;
    }
    let Ok(root_meta) = std::fs::symlink_metadata(root) else {
        return;
    };
    if root_meta.file_type().is_symlink() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if *budget == 0 {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.starts_with('.') {
            continue;
        }
        if ft.is_dir() {
            if skip_dirs.iter().any(|s| s.eq_ignore_ascii_case(fname)) {
                continue;
            }
            *budget = budget.saturating_sub(1);
            push_mention(items, seen, fname, fname, kind, default_desc, source);
        } else if include_files && ft.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "ts" | "js" | "mjs" | "cjs" | "json") {
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(fname);
                *budget = budget.saturating_sub(1);
                push_mention(items, seen, stem, stem, kind, default_desc, source);
            }
        }
    }
}

pub(crate) fn scan_mention_skills(
    root: &Path,
    source: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
) {
    let mut tmp = Vec::new();
    let mut local_seen = std::collections::HashSet::new();
    scan_skill_dirs(root, budget, &mut tmp, &mut local_seen);
    for entry in tmp {
        let Some(raw_cmd) = entry["cmd"].as_str() else {
            continue;
        };
        let id = raw_cmd.trim_start_matches('/');
        let desc = entry["desc"].as_str().unwrap_or("技能");
        push_mention(items, seen, id, id, "skill", desc, source);
    }
}

pub(super) fn collect_agent_mentions(
    key: &str,
    home: &Path,
    cwd: Option<&Path>,
) -> Value {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut budget = MAX_SLASH_SCAN_FILES;

    if let Some(collect) = crate::plugins::agents::spec_for(key).and_then(|s| s.mentions) {
        collect(home, cwd, &mut budget, &mut items, &mut seen);
    }

    json!({
        "agent": key,
        "items": items,
    })
}

/// Read-only list of real installed plugins, MCP servers, extensions and skills
/// for the given agent, used to populate the `@` mention menu.
#[tauri::command]
pub async fn herdr_agent_mentions(
    state: State<'_, AppState>,
    agent: String,
    cwd: Option<String>,
) -> Result<Value, String> {
    if let Some(r)=crate::plugins::packages::adapters::find(&state,&agent) {
        let items=if r.manifest["agent"]["runtime"]["mentions"]==true{
            r.call("agent.mentions",json!({"home":home_dir_path(),"cwd":validate_slash_cwd(cwd.as_deref()),"seen":[]})).await?
        }else{json!([])};
        return Ok(json!({"agent":r.manifest["agent"]["key"],"items":items}));
    }
    let key = normalize_agent_key(&agent);
    tokio::task::spawn_blocking(move || {
        let home = home_dir_path();
        let cwd_path = validate_slash_cwd(cwd.as_deref());
        collect_agent_mentions(
            &key,
            &home,
            cwd_path.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("读取提及列表失败: {e}"))
}
