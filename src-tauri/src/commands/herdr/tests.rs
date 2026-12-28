use super::{
    build_agy_steer_prompt, diff_suffix, normalize_agent_key,
    resolve_hc_path, session_from_terminal, validate_terminal_id,
};
use serde_json::json;

#[test]
fn agy_steer_prompt_resumes_directly_when_bound_and_merges_when_unbound() {
    assert_eq!(
        build_agy_steer_prompt("先写文档", "  改用英文写  ", true),
        "改用英文写"
    );
    let merged = build_agy_steer_prompt("先写文档", "改用英文写", false);
    assert!(merged.contains("先写文档"));
    assert!(merged.contains("改用英文写"));
}

#[test]
fn bind_once_without_replacing_live_chat_or_resurrecting_deleted_rows() {
    let launch = super::AgentChatSession {
        id: "chat-one".into(), agent: "codex".into(), agent_session_id: Some("hub-local".into()),
        title: "original".into(), ..Default::default()
    };
    let mut sessions = vec![launch.clone()];
    sessions[0].title = "renamed".into();
    assert!(super::attach_native_id(&mut sessions,&launch,"thread-a").unwrap());
    assert_eq!(sessions[0].id, "chat-one");
    assert_eq!(sessions[0].title, "renamed");
    assert!(!super::attach_native_id(&mut sessions,&launch,"thread-a").unwrap());
    assert!(super::attach_native_id(&mut sessions,&launch,"thread-b").is_err());
    assert_eq!(sessions[0].agent_session_id.as_deref(), Some("thread-a"));
    assert!(!super::attach_native_id(&mut [],&launch,"thread-a").unwrap());
}

pub(super) fn rpc_pair() -> (super::RpcConn, tokio::io::DuplexStream) {
    rpc_pair_target(super::HerdrTarget::current(""))
}
fn rpc_pair_target(target: super::HerdrTarget) -> (super::RpcConn, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(client);
    let conn = super::HerdClient::start_rpc(super::HerdrIo {
        core_id: Some("core-a".into()),
        reader: tokio::io::BufReader::new(Box::new(reader)),
        writer: Box::new(writer),
        child: None,
    }, target);
    (conn, server)
}

#[tokio::test]
async fn herdr_heartbeat_survives_rpc_timeout_and_late_disconnect() {
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = super::HerdClient::default();
    let (rpc, stalled) = rpc_pair();
    let (heartbeat, server) = rpc_pair();
    *client.rpc.lock().await = Some(rpc.clone());
    *client.heartbeat.lock().await = Some(heartbeat);
    let failed = client.request("", "terminal.list", json!({}), Duration::from_millis(30)).await;
    assert!(failed.unwrap_err().contains("超时"));
    assert!(!rpc.alive.load(Ordering::Acquire));
    assert!(rpc.pending.lock().unwrap().is_empty());

    let health = client.request("", "server.status", json!({}), Duration::from_secs(2));
    let respond = async {
        let mut server = BufReader::new(server);
        let mut line = String::new();
        server.read_line(&mut line).await.unwrap();
        let call: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(call["method"], "server.status");
        drop(stalled);
        tokio::task::yield_now().await;
        let reply = json!({"jsonrpc":"2.0","id":call["id"],"result":{"live":1}});
        server.write_all(super::json_line(&reply).as_bytes()).await.unwrap();
    };
    let (result, ()) = tokio::join!(health, respond);
    assert_eq!(result.unwrap()["live"], 1);
}

#[tokio::test]
async fn herdr_disconnect_fails_pending_without_replaying() {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let client = super::HerdClient::default();
    let (conn, server) = rpc_pair();
    let send = client.call(&conn, "terminal.send", json!({}), Duration::from_secs(1));
    let disconnect = async {
        let mut line = String::new();
        BufReader::new(server).read_line(&mut line).await.unwrap();
        assert!(line.contains("terminal.send"));
    };
    let (result, ()) = tokio::join!(send, disconnect);
    assert!(result.unwrap_err().contains("断开"));
    assert!(conn.pending.lock().unwrap().is_empty());
}

#[test]
fn validates_terminal_ids() {
    assert!(validate_terminal_id("t7").is_ok());
    assert!(validate_terminal_id("machine/t3").is_ok());
    assert!(validate_terminal_id("my-agent.01").is_ok());
    assert!(validate_terminal_id("").is_err());
    assert!(validate_terminal_id("t7 calc").is_err());
    assert!(validate_terminal_id("t7;rm").is_err());
}

#[test]
fn normalizes_agent_keys() {
    assert_eq!(normalize_agent_key("custom:omp"), "omp");
    assert_eq!(normalize_agent_key(" Antigravity "), "antigravity");
    assert_eq!(normalize_agent_key("AGY"), "agy");
}

#[test]
fn builds_launch_argv_via_registry() {
    use crate::commands::agents::adapter_for;
    assert_eq!(adapter_for("codex").terminal_launch(None), ["codex"]);
    assert_eq!(adapter_for("codex").terminal_launch(Some("gpt-6.2-sol")), ["codex", "-m", "gpt-6.2-sol"]);
    assert_eq!(adapter_for("pi").terminal_launch(Some("opencode-zen-free/seaglass")), ["pi", "--model", "opencode-zen-free/seaglass"]);
    assert_eq!(adapter_for("custom:omp").terminal_launch(Some("x")), ["omp", "--model", "x"]);
}

#[test]
fn matches_terminals_by_template_argv_and_label() {
    let codex_term = json!({"address": "t1", "argv": ["codex"], "template": null, "labels": {}});
    assert!(super::agent_matches_terminal(&codex_term, "codex"));
    assert!(!super::agent_matches_terminal(&codex_term, "pi"));

    let exe_term = json!({"address": "t2", "argv": ["C:\\bin\\agy.exe"], "template": null, "labels": {}});
    assert!(super::agent_matches_terminal(&exe_term, "antigravity"));

    let labeled = json!({"address": "t3", "argv": ["pwsh"], "template": null, "labels": {"agent": "codex"}});
    assert!(super::agent_matches_terminal(&labeled, "codex"));
}

#[test]
fn maps_terminal_facts_to_sessions() {
    let term = json!({
        "address": "t9",
        "argv": ["C:\\bin\\codex.exe"],
        "state": "live",
        "status": {"state": "working"},
        "cwd": "D:\\code\\panel",
        "created_ms": 1_797_056_328_480u64,
        "labels": {"agent": "codex"},
        "title": "",
        "name": null,
        "template": null,
    });
    let s = session_from_terminal(&term);
    assert_eq!(s.id, "t9");
    assert_eq!(s.agent, "codex");
    assert_eq!(s.status, "working");
    assert!(s.is_live);
    assert_eq!(s.project, "D:\\code\\panel");

    let fin = json!({"address": "t8", "argv": ["pi"], "state": "finished", "reason": "exited", "labels": {}, "cwd": "", "title": "job"});
    let s = session_from_terminal(&fin);
    assert!(!s.is_live);
    assert_eq!(s.status, "finished (exited)");
    assert_eq!(s.title, "job");
    assert_eq!(s.exit_code, None);
    let mut exit = fin;
    for code in [0, 17, -1] {
        exit["exit_code"] = json!(code);
        assert_eq!(session_from_terminal(&exit).exit_code, Some(code));
    }
    exit["state"] = json!("live");
    assert_eq!(session_from_terminal(&exit).exit_code, None);
}

#[test]
fn diffs_read_text_suffixes() {
    assert_eq!(diff_suffix("abc", "abc"), "");
    assert_eq!(diff_suffix("abc", "abcd"), "d");
    assert_eq!(diff_suffix("abcdef", "abc"), ""); // shrank
    assert_eq!(diff_suffix("", "hello"), "hello");
}


#[cfg(windows)]
#[tokio::test]
async fn herdr_native_pipe_handshake_and_status() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::windows::named_pipe::ServerOptions;
    use std::time::Duration;
    let name = format!(r"\\.\pipe\astrism-test-{}-{}", std::process::id(), super::now_ms());
    let server = ServerOptions::new().first_pipe_instance(true).create(&name).unwrap();
    let responder = async {
        server.connect().await.unwrap();
        let mut reader = BufReader::new(server);
        for method in ["hello", "server.status"] {
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let call: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(call["method"], method);
            let reply = json!({"jsonrpc":"2.0", "id":call["id"], "result":{"live":2,"generation":1}});
            reader.write_all(super::json_line(&reply).as_bytes()).await.unwrap();
        }
        // Keep the pipe open until the client has consumed the last reply.
        let mut eof = String::new();
        assert_eq!(reader.read_line(&mut eof).await.unwrap_or(0), 0);
    };
    let request = async {
        let mut io = super::open_direct(std::path::Path::new(&name)).await.unwrap();
        super::handshake(&mut io).await.unwrap();
        let client = super::HerdClient::default();
        *client.heartbeat.lock().await = Some(super::HerdClient::start_rpc(io, super::HerdrTarget::current("")));
        let reply = client.request("", "server.status", json!({}), Duration::from_secs(2)).await.unwrap();
        assert_eq!(reply["live"], 2);
        // A live connection for the previous path must never service the new selection.
        let missing = std::env::temp_dir().join(format!("missing-hc-{}", super::now_ms()));
        let err = client.request(missing.to_str().unwrap(), "server.status", json!({}),
            Duration::from_secs(2)).await.unwrap_err();
        assert!(!err.is_empty());
        assert!(client.heartbeat.lock().await.is_none());
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(responder, request);
    }).await.unwrap();
}

#[test]
fn resolves_hc_path_from_default_install_dir() {
    // Do not require the developer's real hc installation in unit tests.
    #[cfg(windows)]
    {
        let root = std::env::temp_dir().join(format!("hub-hc-{}-{}", std::process::id(), super::now_ms()));
        let dir = root.join("Programs").join("herdr-core");
        let hc = dir.join("hc.exe");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::resolve_hc_path_in("", None, Some(root.as_os_str())).is_err());
        std::fs::write(&hc, []).unwrap();
        assert_eq!(super::resolve_hc_path_in("", None, Some(root.as_os_str())).unwrap(), hc);
        assert_eq!(super::resolve_hc_path_in("", Some(dir.as_os_str()), None).unwrap(), hc);
        assert_eq!(resolve_hc_path(hc.to_str().unwrap()).unwrap(), hc);
        std::fs::remove_file(hc).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        std::fs::remove_dir(root.join("Programs")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    assert!(resolve_hc_path("Z:\\definitely\\missing\\hc.exe").is_err());
}

#[test]
fn validates_native_agent_launch_arguments() {
    let mut s = super::AgentChatSession {
        agent: "pi".to_string(),
        agent_session_id: Some("sess_01-ab".to_string()),
        model: Some("magpie/codex/gpt-6.2-sol".to_string()),
        ..Default::default()
    };
    assert_eq!(
        super::build_native_agent_argv(&s).unwrap(),
        vec!["pi", "--session-id", "sess_01-ab", "--model", "magpie/codex/gpt-6.2-sol"]
    );
    s.agent_session_id = Some("bad & calc.exe".to_string());
    assert!(super::build_native_agent_argv(&s).is_err());
    s.agent_session_id = None;
    s.model = Some("m|whoami".to_string());
    assert!(super::build_native_agent_argv(&s).is_err());
    s.model = None;
    s.agent = "codex;dir".to_string();
    assert!(super::build_native_agent_argv(&s).is_err());
    assert!(super::validate_native_cwd("Z:\\definitely\\missing\\dir").is_err());
    assert!(super::validate_native_cwd("C:\\Windows\ncalc").is_err());
}

#[test]
fn managed_agent_rows_expose_plugin_contract_and_block_disabled_dispatch() {
    let mut cfg = crate::models::HubConfig::default();
    let row = super::build_managed_agent_row("claude", "Claude", &cfg);
    assert_eq!(row["plugin_id"], "agent-claude");
    assert_eq!(row["enabled"], true);
    assert_eq!(row["capabilities"]["thinking_levels"], json!(["low", "medium", "high", "max"]));
    assert_eq!(row["capabilities"]["supports_approvals"], true);
    assert!(super::check_agent_dispatch_allowed(&cfg, "claude", false).is_ok());

    // Disable via plugin config
    cfg.plugins.set_agent_plugin_enabled("claude", false);
    let row_disabled = super::build_managed_agent_row("claude", "Claude", &cfg);
    assert_eq!(row_disabled["enabled"], false);
    let err = super::check_agent_dispatch_allowed(&cfg, "claude", false).unwrap_err();
    assert!(err.contains("agent-claude") && err.contains("停用") && err.contains("插件面板"));

    // Disable alias (antigravity -> agent-agy) via legacy agent_disabled
    cfg.agent_disabled.push("antigravity".into());
    let agy_row = super::build_managed_agent_row("antigravity", "Antigravity", &cfg);
    assert_eq!(agy_row["plugin_id"], "agent-agy");
    assert_eq!(agy_row["enabled"], false);
    assert_eq!(agy_row["capabilities"]["thinking_embedded"], true);
    assert!(super::check_agent_dispatch_allowed(&cfg, "agy", false)
        .unwrap_err()
        .contains("agent-agy"));

    // Custom agents bypass built-in plugin disable gate
    assert!(super::check_agent_dispatch_allowed(&cfg, "my-custom", true).is_ok());
}

#[test]
fn pi_readonly_plugin_passes_tools_flag_and_default_thinking() {
    let plugin_cfg = crate::plugins::agents::AgentPluginConfig {
        permission_mode: "readonly".into(),
        default_thinking: "low".into(),
        extra_args: "--verbose".into(),
        ..Default::default()
    };
    let argv = crate::commands::agents::turn_argv_for_with_config(
        "pi",
        &crate::commands::agents::TurnSpec {
            agent_session_id: Some("hub-1"),
            model: Some("p/m"),
            thinking: None,
            ephemeral: false,
            prompt: "inspect",
        },
        Some("C:/pi/cli.js"),
        None,
        &plugin_cfg,
    )
    .unwrap();
    assert!(argv.windows(2).any(|w| w == ["--tools", "read,grep,find,ls"]));
    assert!(argv.windows(2).any(|w| w == ["--thinking", "low"]));
    assert!(argv.iter().any(|s| s == "--verbose"));
    assert_eq!(argv.last().map(String::as_str), Some("inspect"));
}

#[test]
fn agent_slash_commands_scan_real_dirs_and_deduplicate() {
    let root = std::env::temp_dir().join(format!("hub-slash-{}-{}", std::process::id(), super::now_ms()));
    let home = root.join("home");
    let cwd = root.join("project");

    // Claude user + project commands/skills (including nested command and duplicate /review)
    let c_cmd = home.join(".claude").join("commands");
    std::fs::create_dir_all(c_cmd.join("git")).unwrap();
    std::fs::write(c_cmd.join("review.md"), "---\ndescription: 自定义审查覆盖\n---\nignored").unwrap();
    std::fs::write(c_cmd.join("git").join("ship.md"), "# 打包并推送\n\nbody").unwrap();
    let c_skill = home.join(".claude").join("skills").join("wf");
    std::fs::create_dir_all(&c_skill).unwrap();
    std::fs::write(c_skill.join("SKILL.md"), "---\nname: workflow-authoring\ndescription: >-\n  编写与校验\n  工作流\n---\n").unwrap();
    let p_skill = cwd.join(".claude").join("skills").join("local-qa");
    std::fs::create_dir_all(&p_skill).unwrap();
    std::fs::write(p_skill.join("SKILL.md"), "# 项目 QA 检查\n").unwrap();

    let claude = super::collect_agent_slash_commands("claude", &home, None, None, None, Some(&cwd));
    let find = |rows: &[serde_json::Value], cmd: &str| rows.iter().find(|r| r["cmd"] == cmd).cloned();
    assert_eq!(find(&claude, "/model").unwrap()["panel"], true);
    assert_eq!(find(&claude, "/compact").unwrap()["source"], "builtin");
    assert_eq!(find(&claude, "/permissions").unwrap()["source"], "builtin");
    // Builtin /review wins deduplication over commands/review.md
    assert_eq!(claude.iter().filter(|r| r["cmd"] == "/review").count(), 1);
    assert_eq!(find(&claude, "/review").unwrap()["source"], "builtin");
    assert_eq!(find(&claude, "/git:ship").unwrap()["desc"], "打包并推送");
    assert_eq!(find(&claude, "/workflow-authoring").unwrap()["source"], "skill");
    assert_eq!(find(&claude, "/workflow-authoring").unwrap()["desc"], "编写与校验 工作流");
    assert_eq!(find(&claude, "/local-qa").unwrap()["source"], "skill");
    assert_eq!(find(&claude, "/local-qa").unwrap()["desc"], "项目 QA 检查");

    // Codex prompts + global/project skills
    let cx_prompt = home.join(".codex").join("prompts");
    std::fs::create_dir_all(&cx_prompt).unwrap();
    std::fs::write(cx_prompt.join("audit.md"), "---\ndescription: 安全审计\n---\n").unwrap();
    let cx_skill = cwd.join(".codex").join("skills").join("bench");
    std::fs::create_dir_all(&cx_skill).unwrap();
    std::fs::write(cx_skill.join("SKILL.md"), "---\nname: bench\ndescription: 基准测试\n---\n").unwrap();
    let codex = super::collect_agent_slash_commands("codex", &home, None, None, None, Some(&cwd));
    assert_eq!(find(&codex, "/approvals").unwrap()["source"], "builtin");
    assert_eq!(find(&codex, "/audit").unwrap()["source"], "command");
    assert_eq!(find(&codex, "/bench").unwrap()["source"], "skill");

    // OMP builtins + commands + project skills
    let omp_cmd = home.join(".omp").join("agent").join("commands");
    std::fs::create_dir_all(&omp_cmd).unwrap();
    std::fs::write(omp_cmd.join("lint.md"), "检查格式\n").unwrap();
    let omp_skill = cwd.join(".omp").join("skills").join("trace");
    std::fs::create_dir_all(&omp_skill).unwrap();
    std::fs::write(omp_skill.join("SKILL.md"), "---\ndescription: 追踪日志\n---\n").unwrap();
    let omp = super::collect_agent_slash_commands("omp", &home, None, None, None, Some(&cwd));
    assert_eq!(find(&omp, "/prewalk").unwrap()["source"], "builtin");
    assert_eq!(find(&omp, "/checkpoint").unwrap()["source"], "builtin");
    assert_eq!(find(&omp, "/lint").unwrap()["source"], "command");
    assert_eq!(find(&omp, "/trace").unwrap()["source"], "skill");

    // Pi retains slash-commands.md parsing + scans ~/.pi/agent/{commands,skills}
    let pi_skill = home.join(".pi").join("agent").join("skills").join("helper");
    std::fs::create_dir_all(&pi_skill).unwrap();
    std::fs::write(pi_skill.join("SKILL.md"), "---\ndescription: 辅助技能\n---\n").unwrap();
    let pi = super::collect_agent_slash_commands(
        "pi",
        &home,
        None,
        None,
        Some("| `/export <file>` | 导出会话 |\n| `/model` | 覆盖面板 |\n"),
        None,
    );
    assert_eq!(find(&pi, "/export").unwrap()["usage"], "/export <file>");
    assert_eq!(find(&pi, "/export").unwrap()["source"], "builtin");
    assert_eq!(find(&pi, "/model").unwrap()["panel"], true);
    assert_eq!(find(&pi, "/helper").unwrap()["source"], "skill");

    // AGY (alias antigravity) and DSH
    let agy_skill = home.join(".gemini").join("config").join("skills").join("diagram");
    std::fs::create_dir_all(&agy_skill).unwrap();
    std::fs::write(agy_skill.join("SKILL.md"), "---\ndescription: 架构图\n---\n").unwrap();
    let agy = super::collect_agent_slash_commands("antigravity", &home, None, None, None, None);
    assert_eq!(find(&agy, "/compact").unwrap()["source"], "builtin");
    assert_eq!(find(&agy, "/diagram").unwrap()["source"], "skill");

    let dsh_cmd = home.join(".dsh").join("commands");
    std::fs::create_dir_all(&dsh_cmd).unwrap();
    std::fs::write(dsh_cmd.join("deploy.md"), "部署服务\n").unwrap();
    let dsh = super::collect_agent_slash_commands("dsh", &home, None, None, None, None);
    assert_eq!(find(&dsh, "/deploy").unwrap()["source"], "command");

    // Bounded scan rejects path-traversal names
    let (bad_name, bad_desc) = super::parse_markdown_command_meta("\u{feff}---\nname: \"../evil\"\ndescription: \"说明\"\n---\n");
    assert_eq!(bad_name.as_deref(), Some("../evil"));
    assert!(super::clean_slash_token("../evil").is_none());
    assert_eq!(bad_desc.as_deref(), Some("说明"));

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agent_slash_commands_enforces_file_budget() {
    let root = std::env::temp_dir().join(format!("hub-slash-cap-{}-{}", std::process::id(), super::now_ms()));
    let cmds = root.join(".dsh").join("commands");
    std::fs::create_dir_all(&cmds).unwrap();
    for i in 0..(super::MAX_SLASH_SCAN_FILES + 20) {
        std::fs::write(cmds.join(format!("cmd-{i:03}.md")), "desc\n").unwrap();
    }
    let rows = super::collect_agent_slash_commands("dsh", &root, None, None, None, None);
    let scanned = rows.iter().filter(|r| r["source"] == "command").count();
    assert_eq!(scanned, super::MAX_SLASH_SCAN_FILES);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agent_mentions_scan_real_plugins_mcps_extensions_and_skills() {
    let root = std::env::temp_dir().join(format!("hub-mentions-{}-{}", std::process::id(), super::now_ms()));
    let home = root.join("home");
    let cwd = root.join("project");
    let find = |res: &serde_json::Value, id: &str| {
        res["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
    };

    // Claude: settings.json, ~/.claude.json, <cwd>/.mcp.json, installed_plugins.json, plugins/, skills/
    let claude_dir = home.join(".claude");
    std::fs::create_dir_all(claude_dir.join("plugins").join("cache")).unwrap();
    std::fs::create_dir_all(claude_dir.join("plugins").join("my-plugin")).unwrap();
    std::fs::create_dir_all(claude_dir.join("skills").join("wf")).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(
        claude_dir.join("settings.json"),
        r#"{"enabledPlugins":{"alpha@mkt":true,"disabled@mkt":false},"mcpServers":{"gh":{}}}"#,
    ).unwrap();
    std::fs::write(home.join(".claude.json"), r#"{"mcpServers":{"fetch":{},"gh":{}}}"#).unwrap();
    std::fs::write(cwd.join(".mcp.json"), r#"{"mcpServers":{"proj-db":{}}}"#).unwrap();
    std::fs::write(
        claude_dir.join("plugins").join("installed_plugins.json"),
        r#"{"plugins":{"beta@mkt":{"description":"Beta 插件"}}}"#,
    ).unwrap();
    std::fs::write(
        claude_dir.join("skills").join("wf").join("SKILL.md"),
        "---\nname: workflow-authoring\ndescription: 编写工作流\n---\n",
    ).unwrap();
    let claude = super::collect_agent_mentions("claude", &home, None, None, Some(&cwd));
    assert_eq!(claude["agent"], "claude");
    assert_eq!(find(&claude, "alpha@mkt").unwrap()["kind"], "plugin");
    assert!(find(&claude, "disabled@mkt").is_none());
    assert_eq!(find(&claude, "beta@mkt").unwrap()["desc"], "Beta 插件");
    assert_eq!(find(&claude, "my-plugin").unwrap()["kind"], "plugin");
    assert!(find(&claude, "cache").is_none());
    assert_eq!(find(&claude, "gh").unwrap()["kind"], "mcp");
    assert_eq!(find(&claude, "fetch").unwrap()["kind"], "mcp");
    assert_eq!(find(&claude, "proj-db").unwrap()["kind"], "mcp");
    assert_eq!(find(&claude, "workflow-authoring").unwrap()["kind"], "skill");

    // Codex: config.toml [mcp_servers.*] & [plugins.*], ignoring subtables & enabled=false
    let codex_dir = home.join(".codex");
    std::fs::create_dir_all(cwd.join(".codex").join("skills").join("perf")).unwrap();
    std::fs::write(
        codex_dir_create(&codex_dir).join("config.toml"),
        r#"
[mcp_servers.astrism]
url = "http://127.0.0.1:9999/mcp"

[mcp_servers.astrism.env]
FOO = "bar"

[mcp_servers."my-fs"]
command = "npx"

[plugins.reviewer]
enabled = true

[plugins.off_plugin]
enabled = false
"#,
    ).unwrap();
    std::fs::write(
        cwd.join(".codex").join("skills").join("perf").join("SKILL.md"),
        "---\ndescription: 性能分析\n---\n",
    ).unwrap();
    let codex = super::collect_agent_mentions("codex", &home, None, None, Some(&cwd));
    assert_eq!(find(&codex, "astrism").unwrap()["kind"], "mcp");
    assert_eq!(find(&codex, "my-fs").unwrap()["kind"], "mcp");
    assert_eq!(find(&codex, "reviewer").unwrap()["kind"], "plugin");
    assert!(find(&codex, "off_plugin").is_none());
    assert_eq!(find(&codex, "perf").unwrap()["kind"], "skill");

    // OMP: plugins/, extensions/, mcp.json, config.yml, skills/
    let omp_dir = home.join(".omp").join("agent");
    std::fs::create_dir_all(omp_dir.join("plugins").join("omp-kit")).unwrap();
    std::fs::create_dir_all(omp_dir.join("extensions")).unwrap();
    std::fs::write(omp_dir.join("extensions").join("subagent.ts"), "").unwrap();
    std::fs::write(omp_dir.join("mcp.json"), r#"{"mcpServers":{"omp-mcp":{}}}"#).unwrap();
    std::fs::write(omp_dir.join("config.yml"), "mcp:\n  yaml-mcp:\n    url: x\n").unwrap();
    let omp = super::collect_agent_mentions("omp", &home, None, None, None);
    assert_eq!(find(&omp, "omp-kit").unwrap()["kind"], "plugin");
    assert_eq!(find(&omp, "subagent").unwrap()["kind"], "extension");
    assert_eq!(find(&omp, "omp-mcp").unwrap()["kind"], "mcp");
    assert_eq!(find(&omp, "yaml-mcp").unwrap()["kind"], "mcp");

    // Pi: settings.json packages/extensions + extensions/ + skills/
    let pi_dir = home.join(".pi").join("agent");
    std::fs::create_dir_all(pi_dir.join("extensions")).unwrap();
    std::fs::write(
        pi_dir.join("settings.json"),
        r#"{"packages":["npm:@scope/pi-tools@1.2.0"],"extensions":["/tmp/custom-ext.ts"]}"#,
    ).unwrap();
    std::fs::write(pi_dir.join("extensions").join("local-ext.js"), "").unwrap();
    let pi = super::collect_agent_mentions("pi", &home, None, None, None);
    assert_eq!(find(&pi, "@scope/pi-tools").unwrap()["kind"], "plugin");
    assert_eq!(find(&pi, "custom-ext").unwrap()["kind"], "extension");
    assert_eq!(find(&pi, "local-ext").unwrap()["kind"], "extension");

    // AGY & DSH
    let agy_plugin = home.join(".gemini").join("config").join("plugins").join("canvas");
    std::fs::create_dir_all(&agy_plugin).unwrap();
    let agy = super::collect_agent_mentions("antigravity", &home, None, None, None);
    assert_eq!(find(&agy, "canvas").unwrap()["kind"], "plugin");

    let dsh_dir = home.join(".dsh");
    std::fs::create_dir_all(dsh_dir.join("plugins").join("dsh-git")).unwrap();
    std::fs::write(dsh_dir.join("config.json"), r#"{"plugins":["dsh-extra"]}"#).unwrap();
    let dsh = super::collect_agent_mentions("dsh", &home, None, None, None);
    assert_eq!(find(&dsh, "dsh-git").unwrap()["kind"], "plugin");
    assert_eq!(find(&dsh, "dsh-extra").unwrap()["kind"], "plugin");

    let _ = std::fs::remove_dir_all(root);
}

fn codex_dir_create(dir: &std::path::Path) -> &std::path::Path {
    std::fs::create_dir_all(dir).unwrap();
    dir
}

#[test]
fn rpc_turn_argv_converts_pi_and_omp_print_args_to_rpc_mode() {
    let pi_args = super::rpc_turn_argv(
        "pi",
        vec![
            "node".into(),
            "cli.js".into(),
            "-p".into(),
            "--mode".into(),
            "json".into(),
            "--session-id".into(),
            "s-1".into(),
            "--model".into(),
            "m".into(),
            "hello".into(),
        ],
    );
    assert_eq!(
        pi_args,
        vec!["node", "cli.js", "--mode", "rpc", "--session-id", "s-1", "--model", "m"]
    );

    let omp_args = super::rpc_turn_argv(
        "omp",
        vec![
            "omp".into(),
            "-p".into(),
            "--mode".into(),
            "json".into(),
            "--resume".into(),
            "r-1".into(),
            "--".into(),
            "hello".into(),
        ],
    );
    assert_eq!(
        omp_args,
        vec!["omp", "--mode", "rpc", "--resume", "r-1"]
    );
}

#[test]
fn reads_agy_transcript_thinking_after_turn_boundary() {
    let path = std::env::temp_dir().join(format!(
        "astrism-agy-thinking-{}.jsonl",
        std::process::id()
    ));
    let sample = [
        r#"{"step_index":0,"type":"USER_INPUT","content":"old turn"}"#,
        r#"{"step_index":2,"type":"PLANNER_RESPONSE","thinking":"old thinking should be skipped","content":"old reply"}"#,
        r#"{"step_index":3,"type":"USER_INPUT","content":"new turn"}"#,
        r#"{"step_index":5,"type":"PLANNER_RESPONSE","thinking":"First check the transcript schema.","tool_calls":[{"id":"c1","name":"view_file"}]}"#,
        r#"{"step_index":7,"type":"PLANNER_RESPONSE","thinking":"Patch parser and streaming turn.","content":"Fixed."}"#,
    ]
    .join("\n");
    std::fs::write(&path, sample).unwrap();
    let rows = super::read_agy_transcript_thinking_from_path(&path, 3);
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        rows,
        vec![
            (5, "First check the transcript schema.".to_string()),
            (7, "Patch parser and streaming turn.".to_string()),
        ]
    );
}

#[test]
fn enriches_agy_tool_args_from_transcript_full() {
    let path = std::env::temp_dir().join(format!(
        "astrism-agy-tool-args-{}.jsonl",
        std::process::id()
    ));
    let sample = [
        r#"{"step_index":4,"type":"PLANNER_RESPONSE","tool_calls":[{"name":"edit_file","args":{"Path":"D:\\code\\a.rs","Target":"line2","Replacement":"line2_edited"}}]}"#,
        r#"{"step_index":6,"type":"PLANNER_RESPONSE","tool_calls":[{"name":"update_steps","args":{"steps":[{"title":"Step A","status":"in_progress"}]}}]}"#,
    ]
    .join("\n");
    std::fs::write(&path, sample).unwrap();

    let partial = json!({"Path": "D:\\code\\a.rs"});
    let full = super::lookup_agy_transcript_tool_args_from_path(
        &path,
        5,
        "edit_file",
        &partial,
    )
    .unwrap();
    assert_eq!(full["Path"], "D:\\code\\a.rs");
    assert_eq!(full["Target"], "line2");
    assert_eq!(full["Replacement"], "line2_edited");

    let steps = super::lookup_agy_transcript_tool_args_from_path(
        &path,
        7,
        "update_steps",
        &serde_json::Value::Null,
    )
    .unwrap();
    assert_eq!(steps["steps"][0]["title"], "Step A");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn validates_agy_continue_chat_targets() {
    assert!(super::validate_continue_target("agy", "cid-123", "D:\\code\\panel").is_ok());
    assert!(super::validate_continue_target("agy", "cid-123", "").is_ok());
    assert!(super::validate_continue_target("antigravity", "cid-123", "").is_ok());
    assert!(super::validate_continue_target("agy", "", "D:\\code\\panel").is_err());
    assert!(super::validate_continue_target("codex", "cid-123", "").is_err());
    assert!(super::validate_continue_target("unknown", "cid-123", "D:\\code\\panel").is_err());
}

#[test]
fn hc_selection_and_hello_contract() {
    let socket = |pairs: &[(&str, &str)]| super::selected_socket(|k| {
        pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string())
    });
    assert_eq!(socket(&[("HC_SOCKET"," chosen "),("HERDR_SOCKET","old")]), Some("chosen".into()));
    assert_eq!(socket(&[("HC_SESSION","scratch"),("HERDR_SOCKET","old")]), None);
    assert_eq!(socket(&[("HERDR_SOCKET","old")]), Some("old".into()));
    let good = json!({"jsonrpc":"2.0","id":1,"result":{"generation":1}});
    assert!(super::validate_hello(&good).is_ok());
    for (key, bad) in [("id",json!(2)),("jsonrpc",json!("1.0")),("error",json!({})),
                       ("result",json!({})),("result",json!({"generation":2})),("method",json!("hello"))] {
        let mut reply = good.clone();
        reply[key] = bad;
        assert!(super::validate_hello(&reply).is_err());
    }
}


#[test]
fn herdr_connection_target_is_shared_and_explicit() {
    let target = |configured: &str, pairs: &[(&str, &str)]| {
        super::HerdrTarget::select(configured, |key| {
            pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
        })
    };
    let selected = target("", &[("HC_SOCKET", "chosen"), ("HERDR_SOCKET", "old"), ("HC_SESSION", "s")]);
    assert_eq!(selected.direct.as_deref(), Some(std::path::Path::new("chosen")));
    assert_eq!(selected.explicit_socket, selected.direct);
    let configured = target(" custom-hc ", &[("HC_SOCKET", "chosen"), ("HC_SESSION", "s")]);
    assert_eq!(configured.configured, "custom-hc");
    assert!(configured.direct.is_none(), "passive read must not bypass configured hc");
    assert_eq!(configured.explicit_socket.as_deref(), Some(std::path::Path::new("chosen")));
    assert_eq!(configured.session.as_deref(), Some("s"));
    let session = target("", &[("HC_SESSION", "scratch"), ("HERDR_SOCKET", "old"), ("HERDR_SESSION", "legacy")]);
    assert!(session.direct.is_none());
    assert!(session.explicit_socket.is_none());
    assert_eq!(session.session.as_deref(), Some("scratch"));
    let legacy = target("custom-hc", &[("HERDR_SOCKET_PATH","legacy.sock"),("HERDR_SESSION","work")]);
    let mut command = std::process::Command::new("hc");
    legacy.configure_hc_environment(&mut command);
    let env = command.get_envs().collect::<std::collections::HashMap<_,_>>();
    assert_eq!(env[std::ffi::OsStr::new("HC_SOCKET")], Some(std::ffi::OsStr::new("legacy.sock")));
    assert_eq!(env[std::ffi::OsStr::new("HC_SESSION")], Some(std::ffi::OsStr::new("work")));
    assert_ne!(configured, session);
}

#[tokio::test]
async fn passive_status_reuses_matching_heartbeat_and_rejects_stale_cache() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = super::HerdClient::default();
    let current = super::HerdrTarget::select("explicit-hc", |_| None);
    let old = super::HerdrTarget::select("old-hc", |_| None);
    let (old_conn, _old_server) = rpc_pair_target(old);
    *client.rpc.lock().await = Some(old_conn.clone());
    assert!(client.passive_terminal_list(&current).await.unwrap_err().contains("没有可复用连接"));
    assert!(old_conn.pending.lock().unwrap().is_empty());
    let (heartbeat, server) = rpc_pair_target(current.clone());
    *client.heartbeat.lock().await = Some(heartbeat.clone());
    let respond = async {
        let mut server = BufReader::new(server);
        let mut line = String::new();
        server.read_line(&mut line).await.unwrap();
        let req: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(req["method"], "terminal.list");
        assert_eq!(req["params"]["all"], true);
        let reply = json!({"jsonrpc":"2.0","id":req["id"],"result":{"terminals":[{"address":"selected"}]}});
        server.write_all(super::json_line(&reply).as_bytes()).await.unwrap();
    };
    let (facts, ()) = tokio::join!(client.passive_terminal_list(&current), respond);
    assert_eq!(facts.unwrap()[0]["address"], "selected");
    assert!(old_conn.pending.lock().unwrap().is_empty());
}

#[tokio::test]
async fn passive_read_timeout_and_cancellation_keep_shared_rpc_healthy() {
    use std::{sync::atomic::Ordering,time::Duration};
    let client = super::HerdClient::default();
    let (conn, _server) = rpc_pair();
    let result = client.call_with_policy(&conn,"terminal.list",json!({}),Duration::from_millis(25),false).await;
    assert!(result.unwrap_err().contains("超时"));
    assert!(conn.alive.load(Ordering::Acquire));
    assert!(conn.pending.lock().unwrap().is_empty());
    let result = tokio::time::timeout(Duration::from_millis(25),
        client.call_with_policy(&conn,"terminal.list",json!({}),Duration::from_secs(5),false)
    ).await;
    assert!(result.is_err());
    assert!(conn.alive.load(Ordering::Acquire));
    assert!(conn.pending.lock().unwrap().is_empty());
}

#[test]
fn group_resume_uses_explicit_project_and_native_launcher() {
    let cwd = std::env::current_dir().unwrap();
    let cwd = cwd.to_str().unwrap();
    let bin = std::env::current_exe().unwrap();
    let bin = bin.to_str().unwrap();
    for agent in ["codex", "claude"] {
        let mut argv = if agent == "codex" {
            vec!["codex", "exec", "resume", "--", "thread", "prompt"]
        } else {
            vec!["claude", "-p", "--resume", "thread", "prompt"]
        }.into_iter().map(str::to_owned).collect();
        super::prepare_project_argv(agent, bin, cwd, &mut argv).unwrap();
        assert_eq!(argv[0], bin);
        if agent == "codex" {
            assert_eq!(&argv[1..5], ["exec", "--cd", cwd, "resume"]);
        }
        assert_eq!(&argv[argv.len()-2..], ["thread","prompt"]);
        assert!(super::prepare_project_argv(agent, bin, "../missing", &mut argv).is_err());
    }
}

#[tokio::test]
async fn rpc_contract_envelopes() {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = super::HerdClient::default();
    for (mut reply, ok) in [
        (json!({"jsonrpc":"2.0","result":null}), true),
        (json!({"jsonrpc":"2.0","result":{"live":1}}), true),
        (json!({"jsonrpc":"2.0"}), false),
        (json!({"result":{}}), false),
        (json!({"jsonrpc":"1.0","result":null}), false),
        (json!({"jsonrpc":"2.0","method":"hello","result":{}}), false),
        (json!({"jsonrpc":"2.0","error":{"code":-1,"message":"test"},"result":{}}), false),
        (json!({"jsonrpc":"2.0","error":{"code":-1,"message":"test"}}), false),
    ] {
        let (conn, server) = rpc_pair();
        let respond = async {
            let mut stream = BufReader::new(server);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let call: serde_json::Value = serde_json::from_str(&line).unwrap();
            reply["id"] = call["id"].clone();
            stream.write_all(super::json_line(&reply).as_bytes()).await.unwrap();
        };
        let call = client.call(&conn, "test", json!({}), Duration::from_secs(2));
        let (result, ()) = tokio::join!(call, respond);
        assert_eq!(result.is_ok(), ok, "{reply}");
        if ok {
            assert_eq!(result.unwrap(), reply["result"]);
        }
    }
}

fn subscription_pair() -> (super::HerdrIo, tokio::io::DuplexStream) {
    let (io, server) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(io);
    let io = super::HerdrIo {
        core_id: Some("core-a".into()),
        reader: tokio::io::BufReader::new(Box::new(reader)),
        writer: Box::new(writer),
        child: None,
    };
    (io, server)
}

#[tokio::test]
async fn rpc_contract_subscription_snapshot() {
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;
    for (reply, ok) in [
        (json!({"jsonrpc":"2.0","id":2,"result":{"channel":null,"seq":0,"terminals":[]}}), true),
        (json!({"jsonrpc":"2.0","id":2}), false),
        (json!({"jsonrpc":"2.0","id":2,"result":null}), false),
        (json!({"id":2,"result":{"seq":0,"terminals":[]}}), false),
        (json!({"jsonrpc":"2.0","id":2,"result":{"seq":-1,"terminals":[]}}), false),
        (json!({"jsonrpc":"2.0","id":2,"result":{"seq":0,"terminals":{}}}), false),
        (json!({"jsonrpc":"2.0","id":2,"error":{"code":-1,"message":"failed"}}), false),
    ] {
        let (io, mut server) = subscription_pair();
        let unrelated = json!({"jsonrpc":"2.0","id":1,"result":null});
        server.write_all(super::json_line(&unrelated).as_bytes()).await.unwrap();
        server.write_all(super::json_line(&reply).as_bytes()).await.unwrap();
        let result = super::subscribe_events(io, Duration::from_secs(1)).await;
        assert_eq!(result.is_ok(), ok, "{reply}");
    }
}

#[tokio::test]
async fn rpc_contract_subscription_deadline() {
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;
    let (io, mut server) = subscription_pair();
    let noise = tokio::spawn(async move {
        let event = super::json_line(&json!({"jsonrpc":"2.0","method":"event"}));
        while server.write_all(event.as_bytes()).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        super::subscribe_events(io, Duration::from_secs(1)),
    ).await;
    noise.abort();
    assert!(matches!(result, Ok(Err(_))), "notifications must not renew the deadline");
}

// In-process fixtures; no service, real account, network, or provider is needed.
#[tokio::test]
async fn rpc_audit_timeout_exact_and_bounded_with_noise() {
    use std::time::{Duration, Instant};
    use tokio::io::AsyncWriteExt;
    let (io, mut server) = subscription_pair();
    let noise = tokio::spawn(async move {
        let line = super::json_line(&json!({"jsonrpc":"2.0","method":"synthetic-notice"}));
        while server.write_all(line.as_bytes()).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    });
    let budget = Duration::from_millis(250);
    let start = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(2), super::subscribe_events(io, budget)).await;
    let elapsed = start.elapsed();
    noise.abort();
    match result {
        Ok(Err(message)) => assert_eq!(message, "herdr events.subscribe 超时"),
        Ok(Ok(_)) => panic!("an unrelated message must never acknowledge subscription"),
        Err(_) => panic!("outer watchdog expired; the subscription deadline did not bound the operation"),
    }
    assert!(elapsed >= budget.saturating_sub(Duration::from_millis(15)), "returned too soon: {elapsed:?}");
    assert!(elapsed <= budget + Duration::from_secs(1), "deadline exceeded beyond scheduling tolerance: {elapsed:?}");
}

#[tokio::test]
async fn rpc_audit_subscription_write_backpressure_is_bounded() {
    use std::time::{Duration, Instant};
    // One-byte buffer cannot accommodate the request. The server intentionally
    // retains its endpoint without reading, so write_all remains pending.
    let (io, server) = tokio::io::duplex(1);
    let (reader, writer) = tokio::io::split(io);
    let io = super::HerdrIo { core_id: None, reader: tokio::io::BufReader::new(Box::new(reader)), writer: Box::new(writer), child: None };
    let budget = Duration::from_millis(250);
    let start = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(2), super::subscribe_events(io, budget)).await;
    let elapsed = start.elapsed();
    drop(server);
    match result {
        Ok(Err(message)) => assert_eq!(message, "herdr events.subscribe 超时"),
        Ok(Ok(_)) => panic!("blocked writer cannot have obtained an acknowledgement"),
        Err(_) => panic!("outer watchdog expired; write was not covered by the deadline"),
    }
    assert!(elapsed >= budget.saturating_sub(Duration::from_millis(15)), "returned too soon: {elapsed:?}");
    assert!(elapsed <= budget + Duration::from_secs(1), "deadline exceeded beyond scheduling tolerance: {elapsed:?}");
}

#[tokio::test]
async fn rpc_audit_correlated_error_hint_and_null_replies() {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = super::HerdClient::default();
    // Same real pending-call dispatch/decoder used by ordinary RPC; peer only sends synthetic values.
    for (reply, expected) in [
        (json!({"jsonrpc":"2.0","error":{"code":-1,"message":"fixture denied","data":{"hint":"fixture hint"}}}), Err("fixture denied (fixture hint)".to_string())),
        (json!({"jsonrpc":"2.0","error":{"code":-1,"message":"fixture no hint"}}), Err("fixture no hint".to_string())),
        (json!({"jsonrpc":"2.0","result":null}), Ok(serde_json::Value::Null)),
        (json!({"jsonrpc":"2.0"}), Err("herdr RPC 响应格式无效".to_string())),
    ] {
        let (conn, server) = rpc_pair();
        let respond = async {
            let mut stream = BufReader::new(server);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let call: serde_json::Value = serde_json::from_str(&line).unwrap();
            let mut correlated = reply;
            correlated["id"] = call["id"].clone();
            stream.write_all(super::json_line(&correlated).as_bytes()).await.unwrap();
        };
        let (result, ()) = tokio::join!(client.call(&conn, "synthetic.test", json!({}), Duration::from_secs(2)), respond);
        assert_eq!(result, expected);
    }
}
