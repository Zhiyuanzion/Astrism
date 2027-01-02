use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use serde_json::Value;
use astrism_adapter_runtime::discovery::*;

/// DSH skill roots: user `$DSH_HOME/skills`, shared `~/.agents/skills`, and the
/// project roots under the nearest `.git` ancestor.
fn skill_roots(home: &Path, cwd: Option<&Path>) -> Vec<(PathBuf, &'static str)> {
    let dsh = crate::adapter::dsh_home_for(home);
    let mut roots = vec![
        (dsh.join("skills"), "dsh:skills"),
        (home.join(".agents").join("skills"), "agents:skills"),
    ];
    if let Some(project) = cwd {
        let root = project_root(project);
        roots.push((root.join(".dsh").join("skills"), "project:dsh"));
        roots.push((root.join(".agents").join("skills"), "project:agents"));
    }
    roots
}

fn project_root(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cwd.to_path_buf())
}

/// A DSH skill root contains directory bundles (`<name>/SKILL.md`) and flat
/// top-level `<name>.md` files with YAML frontmatter.
fn scan_skill_root(
    root: &Path,
    budget: &mut usize,
    out: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    if *budget == 0 || !root.is_dir() {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(root) else { return };
    if meta.file_type().is_symlink() {
        return;
    }
    scan_skill_dirs(root, budget, out, seen);
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if *budget == 0 {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        let is_md = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
        if !is_md {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else { continue };
        if stem.eq_ignore_ascii_case("SKILL") {
            continue;
        }
        *budget = budget.saturating_sub(1);
        let (fm_name, fm_desc) = read_bounded_utf8(&path, 4 * 1024)
            .map(|text| parse_markdown_command_meta(&text))
            .unwrap_or((None, None));
        let cmd = fm_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(stem);
        let desc = fm_desc.unwrap_or_else(|| "DSH 技能".to_string());
        push_slash_cmd(out, seen, cmd, &desc, false, "skill", None);
    }
}

pub(super) fn slash_commands(
    home: &Path,
    cwd: Option<&Path>,
    budget: &mut usize,
    commands: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    // Local skills are DSH's only user-invocable command source here; built-in
    // commands never reach the ACP surface, so do not hardcode them.
    for (root, _) in skill_roots(home, cwd) {
        scan_skill_root(&root, budget, commands, seen);
    }
}

fn mention_skills(
    root: &Path,
    source: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    let mut found = Vec::new();
    let mut local = HashSet::new();
    scan_skill_root(root, budget, &mut found, &mut local);
    for entry in found {
        let Some(raw_cmd) = entry["cmd"].as_str() else { continue };
        let id = raw_cmd.trim_start_matches('/');
        let desc = entry["desc"].as_str().unwrap_or("技能");
        push_mention(items, seen, id, id, "skill", desc, source);
    }
}

fn scan_profile_package(
    path: &Path,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    let Some(cfg) = read_bounded_json(path) else { return };
    let mut names: Vec<String> = Vec::new();
    if let Some(deps) = cfg.get("dependencies").and_then(Value::as_object) {
        names.extend(deps.keys().cloned());
    }
    if let Some(bundles) = cfg
        .get("dsh")
        .and_then(|dsh| dsh.get("profile"))
        .and_then(|profile| profile.get("bundles"))
        .and_then(Value::as_array)
    {
        names.extend(
            bundles
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
    }
    names.sort();
    names.dedup();
    for name in names {
        if *budget == 0 {
            break;
        }
        // DSH's own bundles ship with the harness; only out-of-tree plugins matter.
        if name.starts_with("@deepseek-ai/dsh") || name.starts_with("@deepseek-ai/cordis") {
            continue;
        }
        *budget = budget.saturating_sub(1);
        push_mention(items, seen, &name, &name, "plugin", "DSH 插件", "dsh:profile");
    }
}

fn scan_mcp_patch(
    path: &Path,
    source: &str,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    if *budget == 0 {
        return;
    }
    let Some(text) = read_bounded_utf8(path, MAX_MENTION_FILE_BYTES) else { return };
    let mut servers: Vec<String> = Vec::new();
    let mut in_mcp = false;
    let mut server: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("- ") || trimmed == "-" {
            if in_mcp {
                if let Some(name) = server.take() {
                    servers.push(name);
                }
            }
            in_mcp = false;
            server = None;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.contains("@deepseek-ai/dsh-mcp-client") {
            in_mcp = true;
        }
        if in_mcp {
            if let Some(rest) = trimmed.strip_prefix("serverName:") {
                let name = unquote_yaml_scalar(rest);
                if !name.is_empty() {
                    server = Some(name);
                }
            }
        }
    }
    if in_mcp {
        if let Some(name) = server.take() {
            servers.push(name);
        }
    }
    for name in servers {
        if *budget == 0 {
            break;
        }
        *budget = budget.saturating_sub(1);
        push_mention(items, seen, &name, &name, "mcp", "DSH MCP 服务", source);
    }
}

pub(super) fn mentions(
    home: &Path,
    cwd: Option<&Path>,
    budget: &mut usize,
    items: &mut Vec<Value>,
    seen: &mut HashSet<String>,
) {
    for (root, source) in skill_roots(home, cwd) {
        mention_skills(&root, source, budget, items, seen);
    }
    let dsh = crate::adapter::dsh_home_for(home);
    scan_mcp_patch(&dsh.join("cordis.patch.yml"), "dsh:cordis", budget, items, seen);
    let Ok(entries) = std::fs::read_dir(dsh.join("profiles")) else { return };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        if dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'))
        {
            continue;
        }
        scan_profile_package(&dir.join("package.json"), budget, items, seen);
        scan_mcp_patch(
            &dir.join("cordis.patch.yml"),
            "dsh:profile",
            budget,
            items,
            seen,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn discovers_dsh_skills_flat_files_profile_plugins_and_mcp() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        write(
            &home.join(".dsh/skills/bundle/SKILL.md"),
            "---\nname: alpha\ndescription: \"Alpha skill\"\n---\nbody",
        );
        write(
            &home.join(".dsh/skills/flat.md"),
            "---\nname: flat\ndescription: Flat skill\n---\n",
        );
        write(
            &home.join(".dsh/profiles/web/package.json"),
            r#"{"dependencies":{"dshmarket":"^1","@deepseek-harness-tui/dsh-tui":"0.21.2"},"dsh":{"profile":{"bundles":["@deepseek-ai/dsh-base","dshmarket"]}}}"#,
        );
        write(
            &home.join(".dsh/cordis.patch.yml"),
            "- id: mcp-gh\n  name: '@deepseek-ai/dsh-mcp-client'\n  config:\n    serverName: github\n",
        );
        write(
            &home.join(".dsh/profiles/web/cordis.patch.yml"),
            "- id: mcp-docs\n  name: '@deepseek-ai/dsh-mcp-client'\n  config:\n    serverName: docs\n",
        );
        let project = dir.path().join("repo");
        write(&project.join(".git/HEAD"), "ref: refs/heads/main\n");
        write(
            &project.join(".dsh/skills/repo-skill/SKILL.md"),
            "---\nname: repo\ndescription: Repo skill\n---\n",
        );
        let nested = project.join("sub/dir");
        std::fs::create_dir_all(&nested).unwrap();

        let mut budget = 64;
        let mut commands = Vec::new();
        let mut seen = HashSet::new();
        slash_commands(home, Some(&nested), &mut budget, &mut commands, &mut seen);
        let cmds: Vec<&str> = commands.iter().filter_map(|c| c["cmd"].as_str()).collect();
        assert!(cmds.contains(&"/alpha"), "{cmds:?}");
        assert!(cmds.contains(&"/flat"), "{cmds:?}");
        assert!(cmds.contains(&"/repo"), "{cmds:?}");
        assert!(commands.iter().all(|c| c["source"] == "skill"));

        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut budget = 64;
        mentions(home, Some(&nested), &mut budget, &mut items, &mut seen);
        let ids: Vec<(&str, &str)> = items
            .iter()
            .map(|i| (i["id"].as_str().unwrap(), i["kind"].as_str().unwrap()))
            .collect();
        assert!(ids.contains(&("alpha", "skill")), "{ids:?}");
        assert!(ids.contains(&("flat", "skill")), "{ids:?}");
        assert!(ids.contains(&("repo", "skill")), "{ids:?}");
        assert!(ids.contains(&("dshmarket", "plugin")), "{ids:?}");
        assert!(ids.contains(&("@deepseek-harness-tui/dsh-tui", "plugin")), "{ids:?}");
        assert!(!ids.iter().any(|(id, _)| *id == "@deepseek-ai/dsh-base"));
        assert!(ids.contains(&("github", "mcp")), "{ids:?}");
        assert!(ids.contains(&("docs", "mcp")), "{ids:?}");
    }
}
