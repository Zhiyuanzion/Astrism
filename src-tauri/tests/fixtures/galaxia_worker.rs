//! Standalone, offline CLI used by the MCP Galaxia integration test.
//! Compiled as a native executable, not launched through a shell: the test
//! exercises the same discovery, argv, project cwd and process supervision
//! as real Codex and Claude workers.
use std::{env, fs, io::Write, path::Path, thread, time::{Duration, Instant}};

fn pair(args: &[String], key: &str, value: &str) -> bool {
    args.windows(2).any(|w| w[0] == key && w[1] == value)
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let prompt = args.last().expect("worker prompt");
    // Verify dispatch is rooted in the registered project, not just that the
    // prompt has the expected text.
    let cwd = env::current_dir().unwrap();
    assert_eq!(fs::read_to_string(cwd.join("fixture-project")).unwrap(), "galaxia-test");
    let agent = match args.first().map(String::as_str) {
        Some("exec") => {
            let cd = args.windows(2).find(|w| w[0] == "--cd").expect("Codex project flag");
            assert_eq!(fs::canonicalize(&cd[1]).unwrap(), fs::canonicalize(&cwd).unwrap());
            assert!(args.iter().any(|a| a == "--json"));
            assert!(args.iter().any(|a| a == "--ephemeral"));
            assert_eq!(args[args.len() - 2], "--");
            "codex"
        }
        Some("-p") => {
            assert!(pair(&args, "--output-format", "json"));
            assert!(args.iter().any(|a| a == "--no-session-persistence"));
            "claude"
        }
        _ => panic!("unexpected argv: {args:?}"),
    };
    let case = if prompt.contains("[fixture:fail]") {
        "fail"
    } else if prompt.contains("[fixture:cancel]") {
        "cancel"
    } else if prompt.contains("[fixture:wait]") {
        "wait"
    } else if prompt.contains("[fixture:other]") {
        "other"
    } else if agent == "codex" {
        assert!(prompt.contains("编写后端接口"));
        assert!(prompt.contains("src/a.rs"));
        assert!(pair(&args, "-c", "model_reasoning_effort=\"high\""));
        assert!(pair(&args, "-s", "read-only"));
        "delegate"
    } else {
        assert!(prompt.contains("已实现接口，请检查鉴权与边界"));
        "handoff"
    };
    let mut log = fs::OpenOptions::new()
        .create(true).append(true).open("dispatch.log").unwrap();
    writeln!(log, "{agent}:{case}").unwrap();
    drop(log);
    if matches!(case, "cancel" | "wait") {
        fs::write("worker-started", b"ready").unwrap();
        // The test sets this sentinel after advancing the clock or after
        // cancellation (a leaked process would then leave worker-finished).
        // Bound the fixture itself in case the test is interrupted.
        let deadline = Instant::now() + Duration::from_secs(30);
        while !Path::new("release-worker").exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        fs::write("worker-finished", b"late").unwrap();
    }
    if agent == "codex" {
        println!("{}", r#"{"type":"item.completed","item":{"type":"agent_message","text":"Codex 完成实现"}}"#);
    } else {
        println!("{}", r#"{"type":"result","result":"Claude 完成审查","session_id":"c-1"}"#);
    }
    if case == "fail" {
        // A partial/optimistic reply must not make a failed process look
        // successful or cause the empty-output nudge to re-run it.
        eprintln!("fixture exit failure");
        std::process::exit(7);
    }
}
