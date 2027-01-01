use crate::commands::stella::tools;
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use tempfile::TempDir;

#[test]
fn work_mode_exposes_core_execution_and_session_tools() {
    let defs = tools::definitions();
    let names: HashSet<&str> = defs
        .iter()
        .filter_map(|d| d.get("function")?.get("name")?.as_str())
        .collect();
    for required in [
        "read_file",
        "write_file",
        "run_command",
        "read_command_output",
        "list_directory",
        "search_files",
        "send_to_session",
        "create_agent_session",
    ] {
        assert!(names.contains(required), "missing Stella Work tool: {required}");
    }
    assert!(!names.contains("edit_file"), "edit_file should be unified into Aureole write_file");
}

#[tokio::test]
async fn file_write_read_edit_search_and_command_roundtrip() {
    let (_cfg_dir, state) = super::test_state();
    let workspace = TempDir::new().expect("workspace");
    let target = workspace.path().join("notes/demo.txt");

    // 1. write_file (Aureole hashline mode=create) creates parent dirs and writes content
    let write_args = json!({
        "path": target.to_string_lossy(),
        "mode": "create",
        "content": "hello world\nline two\n"
    });
    let (_, summary) = tools::execute(&state, "write_file", &write_args.to_string())
        .await
        .expect("write_file");
    assert!(!summary.is_empty());
    assert_eq!(fs::read_to_string(&target).unwrap(), "hello world\nline two\n");

    // 2. read_file (Aureole hashline) returns revision + line anchors
    let read_args = json!({ "path": target.to_string_lossy() });
    let (read_out, _) = tools::execute(&state, "read_file", &read_args.to_string())
        .await
        .expect("read_file");
    assert!(read_out.contains("hello world"));
    let parsed_read: serde_json::Value = serde_json::from_str(&read_out).expect("hashline json");
    let rev = parsed_read["revision"].as_str().expect("revision");
    let first_line = parsed_read["content"].as_str().expect("content").lines().next().expect("line 1");
    let anchor = first_line.split('|').next().expect("anchor");

    // 3. write_file (Aureole hashline mode=edit) replaces line 1 by anchor
    let edit_args = json!({
        "path": target.to_string_lossy(),
        "mode": "edit",
        "revision": rev,
        "edits": [{ "op": "replace", "start": anchor, "lines": ["hello astrism"] }]
    });
    tools::execute(&state, "write_file", &edit_args.to_string())
        .await
        .expect("write_file mode=edit");
    assert_eq!(fs::read_to_string(&target).unwrap(), "hello astrism\nline two\n");

    // 4. search_files finds edited string
    let search_args = json!({
        "path": workspace.path().to_string_lossy(),
        "query": "astrism"
    });
    let (search_out, _) = tools::execute(&state, "search_files", &search_args.to_string())
        .await
        .expect("search_files");
    assert!(search_out.contains("demo.txt"));

    // 5. run_command executes in cwd and captures stdout
    let cmd_args = json!({
        "command": "echo stella-ok",
        "cwd": workspace.path().to_string_lossy()
    });
    let (cmd_out, _) = tools::execute(&state, "run_command", &cmd_args.to_string())
        .await
        .expect("run_command");
    assert!(cmd_out.contains("stella-ok"));
}

#[tokio::test]
async fn sensitive_files_and_writes_are_blocked() {
    let (_cfg_dir, state) = super::test_state();
    let workspace = TempDir::new().expect("workspace");

    for name in [".env", ".env.local", "id_rsa", "credentials.json"] {
        let p = workspace.path().join(name);
        let write_args = json!({ "path": p.to_string_lossy(), "mode": "create", "content": "secret" });
        assert!(
            tools::execute(&state, "write_file", &write_args.to_string())
                .await
                .is_err(),
            "write_file should block sensitive path: {name}"
        );
        fs::write(&p, "secret").unwrap();
        let read_args = json!({ "path": p.to_string_lossy() });
        assert!(
            tools::execute(&state, "read_file", &read_args.to_string())
                .await
                .is_err(),
            "read_file should block sensitive path: {name}"
        );
    }
}

#[tokio::test]
async fn stella_uses_the_same_panel_session_and_lsp_state_as_the_ui() {
    let (_cfg, state) = super::test_state();
    let workspace = TempDir::new().unwrap();
    let cwd = workspace.path().to_string_lossy().into_owned();
    let sid = "chat-native-fixture";
    state.agent_sessions.write().await.push(crate::commands::herdr::AgentChatSession {
        id: sid.into(), agent: "native".into(), cwd: cwd.clone(), title: "LSP diagnosis".into(),
        ..Default::default()
    });
    let records = state.config_path.parent().unwrap().join("native_sessions");
    fs::create_dir_all(&records).unwrap();
    fs::write(records.join(format!("{sid}.json")), serde_json::to_vec(&json!([{
        "id":"turn1", "role":"user", "timestamp":null, "blocks":[{"block_type":"text",
            "text":"rust-analyzer probe", "tool_use_id":null, "tool_name":null,
            "input_preview":null,"output_preview":null,"is_error":false}]
    }])).unwrap()).unwrap();

    // Unbound "current" is an empty result, not a global enumeration.
    let (current, _) = tools::execute(&state, "list_projects", r#"{"scope":"current"}"#).await.unwrap();
    let current: serde_json::Value = serde_json::from_str(&current).unwrap();
    assert_eq!(current["scope"], "current");
    assert_eq!(current["projects"], json!([]));
    let (all, _) = tools::execute(&state, "list_projects", r#"{"scope":"all"}"#).await.unwrap();
    assert!(all.contains(workspace.path().file_name().unwrap().to_str().unwrap()));

    let (sessions, _) = tools::execute(&state, "list_sessions", "{}").await.unwrap();
    assert!(sessions.contains(sid));
    let (record, _) = tools::execute(&state, "read_session", &json!({"session_id":sid}).to_string()).await.unwrap();
    assert!(record.contains("rust-analyzer probe"));

    // The default working directory must be normalized just like an explicit one.
    let (command, _) = tools::execute(&state, "run_command", r#"{"command":"echo stella-ok"}"#).await.unwrap();
    assert!(command.contains("stella-ok"));

    fs::write(workspace.path().join("main.rs"), "fn main() {}").unwrap();
    let (lsp, _) = tools::execute(&state, "inspect_lsp", &json!({"path":cwd}).to_string()).await.unwrap();
    let lsp: serde_json::Value = serde_json::from_str(&lsp).unwrap();
    assert!(lsp["rows"].as_array().unwrap().iter().any(|row| row["language"] == "rust"));
}
