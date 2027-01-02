//! dsh (DeepSeek Harness) adapter: native ACP (`dsh --profile acp`) with a
//! plain-text headless fallback (`dsh --profile headless`).

use astrism_adapter_runtime::*;
use std::path::{Path, PathBuf};

pub struct Dsh;

/// DSH keeps all user data under `$DSH_HOME` (default `~/.dsh`).
pub(crate) fn dsh_home_for(home: &Path) -> PathBuf {
    std::env::var_os("DSH_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".dsh"))
}

fn dsh_home() -> PathBuf {
    dsh_home_for(&home_dir_path())
}

fn node_executable() -> Option<String> {
    let found = find_agent_executable("node")?;
    let path = Path::new(&found);
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    #[cfg(windows)]
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return None;
    }
    Some(found)
}

fn is_script(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case("js") || e.eq_ignore_ascii_case("mjs") || e.eq_ignore_ascii_case("cjs")
    })
}

/// npm's Windows `.cmd` shim cannot carry an ACP stdio pipe; launch the official
/// package entry with Node instead.
fn entry_from_shim(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let is_shim = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat")
        });
        if !is_shim {
            return None;
        }
        let dir = path.parent()?;
        let entry = dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js");
        return entry.is_file().then_some(entry);
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// Profiles keep their dependencies in a hoisted `node_modules`; an `npx` or
/// profile-only install therefore has no `dsh` on PATH.
fn profile_entry() -> Option<PathBuf> {
    let home = dsh_home();
    let direct = home.join("profiles/node_modules/@deepseek-ai/dsh/lib/bin.js");
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(home.join("profiles")).ok()?;
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|dir| dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js"))
        .find(|path| path.is_file())
}

pub(crate) fn resolve_display_executable(cli_path: Option<&str>) -> Result<String, String> {
    if let Some(raw) = cli_path.map(str::trim).filter(|s| !s.is_empty()) {
        let path = Path::new(raw);
        if !path.is_absolute() || !path.is_file() {
            return Err("DSH CLI 路径必须是存在的绝对路径".into());
        }
        if let Some(entry) = entry_from_shim(path) {
            return Ok(entry.to_string_lossy().into_owned());
        }
        return Ok(path.to_string_lossy().into_owned());
    }
    if let Some(found) = find_agent_executable("dsh") {
        if let Some(entry) = entry_from_shim(Path::new(&found)) {
            return Ok(entry.to_string_lossy().into_owned());
        }
        return Ok(found);
    }
    if let Some(entry) = profile_entry() {
        return Ok(entry.to_string_lossy().into_owned());
    }
    Err("未找到 dsh CLI，请先安装 @deepseek-ai/dsh 或在插件设置中填写路径".into())
}

pub(crate) fn resolve_launch_prefix(cli_path: Option<&str>) -> Result<Vec<String>, String> {
    let executable = resolve_display_executable(cli_path)?;
    let path = Path::new(&executable);
    if is_script(path) {
        let node = node_executable().ok_or("DSH CLI 需要可用的 Node.js")?;
        return Ok(vec![node, executable]);
    }
    #[cfg(windows)]
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Err("DSH CLI 路径不可用：需要 dsh.exe、带包的 .cmd shim 或 lib/bin.js".into());
    }
    Ok(vec![executable])
}

pub(crate) fn normalize_dsh_mode(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "standard" => Some("standard"),
        "chat" => Some("chat"),
        "ptc" => Some("ptc"),
        "minimal" => Some("minimal"),
        "cordis" => Some("cordis"),
        _ => None,
    }
}

fn dsh_mode_file() -> PathBuf {
    dsh_home().join("astrism-mode.json")
}

pub(crate) fn read_dsh_mode() -> String {
    std::fs::read_to_string(dsh_mode_file())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["mode"].as_str().and_then(normalize_dsh_mode))
        .unwrap_or("standard")
        .to_owned()
}

pub(crate) fn write_dsh_mode(raw: &str) -> Result<String, String> {
    let mode = normalize_dsh_mode(raw)
        .ok_or_else(|| format!("不支持的 DSH 模式：{}", raw.trim()))?;
    let path = dsh_mode_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let body = serde_json::json!({ "mode": mode }).to_string();
    std::fs::write(&path, body).map_err(|e| format!("保存 DSH 模式失败: {e}"))?;
    Ok(mode.to_owned())
}

fn preset_patch_body(dsh_mode: &str) -> &'static str {
    match dsh_mode {
        "chat" => concat!(
            "- id: system-prompt\n",
            "  config:\n",
            "    personaPrefix: \"该助手为DeepSeek，由深度求索公司创造。\"\n",
            "- id: tool-registry-native\n",
            "  config:\n",
            "    allow: [web_search, web_fetch]\n",
            "- id: tool-bash\n  disabled: true\n",
            "- id: tool-pwsh\n  disabled: true\n",
            "- id: tool-fs\n  disabled: true\n",
            "- id: tool-fs-search\n  disabled: true\n",
            "- id: tool-jobs\n  disabled: true\n",
            "- id: tool-subagent\n  disabled: true\n",
            "- id: tool-subagent-fork\n  disabled: true\n",
            "- id: tool-subagent-control\n  disabled: true\n",
            "- id: tool-agent-team\n  disabled: true\n",
            "- id: tool-todo\n  disabled: true\n",
            "- id: tool-goal\n  disabled: true\n",
            "- id: plan-mode\n  disabled: true\n",
        ),
        "ptc" => concat!(
            "- id: tool-registry-native\n  disabled: true\n",
            "- id: tool-registry-ptc\n  disabled: false\n",
        ),
        "minimal" => concat!(
            "- id: system-prompt\n",
            "  config:\n",
            "    personaPrefix: \"You are a helpful software engineer assistant.\"\n",
            "- id: tool-fs\n",
            "  config:\n",
            "    read: false\n",
            "    readImage: true\n",
            "    write: false\n",
            "    edit: false\n",
            "- id: tool-fs-search\n  disabled: true\n",
            "- id: tool-subagent\n  disabled: true\n",
            "- id: tool-subagent-fork\n  disabled: true\n",
            "- id: tool-subagent-control\n  disabled: true\n",
            "- id: tool-agent-team\n  disabled: true\n",
            "- id: tool-todo\n  disabled: true\n",
            "- id: tool-goal\n  disabled: true\n",
            "- id: plan-mode\n  disabled: true\n",
            "- id: tool-web\n  disabled: true\n",
        ),
        "cordis" => concat!(
            "- id: system-prompt\n",
            "  config:\n",
            "    personaPrefix: \"You are a coding agent powered by the {{model}} model. You help the user customize DeepSeek Harness itself.\"\n",
        ),
        _ => "",
    }
}

/// DSH reads its permission preset from sandbox-policy + approval rows, and
/// mode overlays from system-prompt / tool-registry rows. A `--patch` overlay
/// pins both per Astrism permission mode and DSH mode; `None` means an unknown
/// permission mode (fail closed).
fn build_patch(mode: &str, dsh_mode: &str) -> Option<Option<PathBuf>> {
    let trimmed = mode.trim();
    let preset_mode = normalize_dsh_mode(dsh_mode).unwrap_or("standard");
    let perm_spec: Option<(&str, &str, &str, &str)> = match trimmed {
        "" | "inherit" => None,
        "readonly" => Some(("readonly", "read-only", "never", "astrism-readonly")),
        "standard" => Some(("standard", "workspace-write", "ask", "workspace-write")),
        "yolo" => Some(("yolo", "danger-full-access", "never", "danger-full-access")),
        _ => return None,
    };
    let preset_body = preset_patch_body(preset_mode);
    if perm_spec.is_none() && preset_body.is_empty() {
        return Some(None);
    }
    let dir = std::env::temp_dir().join("astrism-dsh");
    std::fs::create_dir_all(&dir).ok()?;
    let perm_name = perm_spec.map(|(n, _, _, _)| n).unwrap_or("inherit");
    let filename = if preset_mode == "standard" {
        format!("{perm_name}.yml")
    } else {
        format!("{perm_name}-{preset_mode}.yml")
    };
    let path = dir.join(filename);
    let mut body = format!(
        "# Generated by the Astrism DSH plugin (permission: {perm_name}, mode: {preset_mode}).\n"
    );
    if let Some((_, sandbox, approval, preset)) = perm_spec {
        body.push_str(&format!(
            "- id: sandbox-policy\n  name: '@deepseek-ai/dsh-sandbox-policy'\n  config:\n    mode: {sandbox}\n\
             - id: approval\n  name: '@deepseek-ai/dsh-user-approval'\n  config:\n    policy: {approval}\n\
             - id: permission\n  name: '@deepseek-ai/dsh-permission-presets'\n  config:\n    defaultPreset: {preset}\n    presets:\n      read-only:\n        sandbox: read-only\n        approval: ask\n      workspace-write:\n        sandbox: workspace-write\n        approval: ask\n      danger-full-access:\n        sandbox: danger-full-access\n        approval: never\n      astrism-readonly:\n        sandbox: read-only\n        approval: never\n"
        ));
    }
    body.push_str(preset_body);
    std::fs::write(&path, body).ok()?;
    Some(Some(path))
}

fn permission_patch(mode: &str) -> Option<Option<PathBuf>> {
    build_patch(mode, &read_dsh_mode())
}

fn push_launcher_args(argv: &mut Vec<String>, args: Vec<String>) {
    if args.is_empty() {
        return;
    }
    let at = argv.iter().position(|s| s == "--").unwrap_or(argv.len());
    argv.splice(at..at, args);
}

fn headless_argv(cli_path: Option<&str>, prompt: &str) -> Vec<String> {
    let mut argv = resolve_launch_prefix(cli_path).unwrap_or_else(|_| vec!["dsh".to_string()]);
    argv.extend(["--profile".into(), "headless".into()]);
    // The launcher consumes its own end-of-options marker before forwarding
    // args; the second one keeps a dash-leading task positional for headless.
    argv.extend(["--".into(), "--".into(), prompt.to_string()]);
    argv
}

pub(crate) fn parse_plain_output(stdout: &str) -> AgentTurnResult {
    AgentTurnResult {
        mode: "text".to_string(),
        reply: stdout.trim().to_string(),
        ..Default::default()
    }
}

impl AgentAdapter for Dsh {
    fn key(&self) -> &'static str {
        "dsh"
    }

    fn acp_extension_launch(
        &self,
        cfg: &AgentPluginConfig,
        mode: &str,
    ) -> Option<Launch> {
        let patch = permission_patch(mode)?;
        let mut argv = resolve_launch_prefix(Some(cfg.cli_path.trim())).ok()?;
        argv.extend(["--profile".into(), "acp".into()]);
        if let Some(path) = patch {
            argv.extend(["--patch".into(), path.to_string_lossy().into_owned()]);
        }
        // dsh-acp exposes no ACP modes; permissions are pinned by the patch.
        Some(Launch { argv, mode: None })
    }

    fn terminal_launch(&self, _model: Option<&str>) -> Vec<String> {
        let mut argv = resolve_launch_prefix(None).unwrap_or_else(|_| vec!["dsh".to_string()]);
        argv.extend(["--profile".into(), "web".into()]);
        argv
    }

    fn terminal_launch_with_config(
        &self,
        _model: Option<&str>,
        cfg: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let mut argv = resolve_launch_prefix(Some(cfg.cli_path.trim()))?;
        argv.extend(["--profile".into(), "web".into()]);
        Ok(argv)
    }

    fn turn_argv(&self, spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        headless_argv(None, spec.prompt)
    }

    fn turn_argv_with_config(
        &self,
        spec: &TurnSpec,
        _pi_entry: Option<&str>,
        _pi_ext: Option<&Path>,
        plugin_cfg: &AgentPluginConfig,
    ) -> Result<Vec<String>, String> {
        let patch = permission_patch(&plugin_cfg.permission_mode)
            .ok_or_else(|| format!("不支持的 DSH 权限模式：{}", plugin_cfg.permission_mode.trim()))?;
        let mut argv = headless_argv(Some(plugin_cfg.cli_path.trim()), spec.prompt);
        let mut extras = Vec::new();
        if let Some(path) = patch {
            extras.extend(["--patch".to_string(), path.to_string_lossy().into_owned()]);
        }
        extras.extend(crate::flags::extra_turn_args(plugin_cfg));
        push_launcher_args(&mut argv, extras);
        Ok(argv)
    }

    fn append_system_prompt(&self, argv: &mut Vec<String>, prompt: &str) {
        // The headless profile has no system-prompt flag; degrade to prefixing.
        let system = prompt.trim();
        let Some(task) = argv.last_mut() else { return };
        if system.is_empty() || task.trim().is_empty() {
            return;
        }
        *task = format!("{system}\n\n{}", task.trim_start());
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        let mut result = parse_plain_output(stdout);
        if result.agent_session_id.is_none() {
            result.agent_session_id = fallback_session.map(str::to_string);
        }
        if result.reply.trim().is_empty() {
            result.reply = fallback.reply.clone();
        }
        result
    }

    fn catalog_static(&self) -> Option<CatalogResult> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_exe(dir: &tempfile::TempDir) -> String {
        #[cfg(windows)]
        let name = "dsh.exe";
        #[cfg(not(windows))]
        let name = "dsh";
        let path = dir.path().join(name);
        std::fs::write(&path, b"").unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn rejects_relative_missing_and_directory_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.js");
        for path in [Path::new("Cargo.toml"), &missing, dir.path()] {
            assert_eq!(
                resolve_display_executable(path.to_str()).unwrap_err(),
                "DSH CLI 路径必须是存在的绝对路径"
            );
        }
    }

    #[test]
    fn acp_launch_maps_permission_modes_to_patch_overlays() {
        let dir = tempfile::tempdir().unwrap();
        let executable = temp_exe(&dir);
        let cfg = AgentPluginConfig {
            cli_path: executable.clone(),
            ..Default::default()
        };
        let inherit = acp_launch(&cfg, "inherit").unwrap();
        assert_eq!(inherit.argv, vec![executable.clone(), "--profile".into(), "acp".into()]);
        assert!(inherit.mode.is_none());
        assert_eq!(acp_launch(&cfg, "").unwrap().argv, inherit.argv);
        for (mode, sandbox, approval, preset) in [
            ("readonly", "read-only", "never", "astrism-readonly"),
            ("standard", "workspace-write", "ask", "workspace-write"),
            ("yolo", "danger-full-access", "never", "danger-full-access"),
        ] {
            let launch = acp_launch(&cfg, mode).unwrap();
            assert_eq!(
                launch.argv[..4].to_vec(),
                vec![executable.clone(), "--profile".into(), "acp".into(), "--patch".into()]
            );
            let body = std::fs::read_to_string(&launch.argv[4]).unwrap();
            assert!(body.contains(&format!("mode: {sandbox}")), "{mode}: {body}");
            assert!(body.contains(&format!("policy: {approval}")), "{mode}: {body}");
            assert!(body.contains(&format!("defaultPreset: {preset}")), "{mode}: {body}");
            assert!(launch.mode.is_none());
        }
        assert!(acp_launch(&cfg, "bogus").is_none());
    }

    #[test]
    fn headless_turn_uses_plain_profile_and_real_task_position() {
        let dir = tempfile::tempdir().unwrap();
        let executable = temp_exe(&dir);
        let cfg = AgentPluginConfig {
            cli_path: executable.clone(),
            permission_mode: "readonly".into(),
            extra_args: "--patch extra.yml".into(),
            ..Default::default()
        };
        let spec = TurnSpec {
            agent_session_id: Some("session-ignored"),
            model: None,
            thinking: None,
            ephemeral: false,
            prompt: "-task",
        };
        let argv = Dsh.turn_argv_with_config(&spec, None, None, &cfg).unwrap();
        assert_eq!(
            argv[..3].to_vec(),
            vec![executable, "--profile".into(), "headless".into()]
        );
        assert!(!argv.iter().any(|a| a == "--json" || a == "--session-id"));
        assert!(argv.ends_with(&["--".into(), "--".into(), "-task".into()]));
        let first_sep = argv.iter().position(|s| s == "--").unwrap();
        assert!(argv[..first_sep].windows(2).any(|w| w == ["--patch", "extra.yml"]));
        assert!(argv[..first_sep].iter().any(|s| s.ends_with("readonly.yml")));
        let invalid = AgentPluginConfig {
            cli_path: cfg.cli_path.clone(),
            permission_mode: "bogus".into(),
            ..Default::default()
        };
        assert!(Dsh.turn_argv_with_config(&spec, None, None, &invalid).is_err());
    }

    #[test]
    fn headless_system_prompt_is_prefixed_and_plain_stdout_parsed() {
        let mut argv = vec!["node".into(), "bin.js".into(), "--".into(), "--".into(), "task".into()];
        Dsh.append_system_prompt(&mut argv, "rules");
        assert_eq!(argv.last().unwrap(), "rules\n\ntask");

        let parsed = parse_plain_output("final answer\n");
        assert_eq!(parsed.reply, "final answer");
        assert_eq!(parsed.mode, "text");
        let fallback = AgentTurnResult { reply: "fallback".into(), ..Default::default() };
        let parsed = Dsh.parse_turn_output("  \n", Some("session-1"), &fallback);
        assert_eq!(parsed.reply, "fallback");
        assert_eq!(parsed.agent_session_id.as_deref(), Some("session-1"));
    }

    #[test]
    fn terminal_launch_uses_cli_web_profile() {
        let dir = tempfile::tempdir().unwrap();
        let executable = temp_exe(&dir);
        let cfg = AgentPluginConfig {
            cli_path: executable.clone(),
            ..Default::default()
        };
        assert_eq!(
            Dsh.terminal_launch_with_config(None, &cfg).unwrap(),
            vec![executable, "--profile".into(), "web".into()]
        );
    }
}

#[cfg(test)]
fn acp_launch(cfg: &AgentPluginConfig, mode: &str) -> Option<Launch> {
    Dsh.acp_extension_launch(cfg, mode)
}
