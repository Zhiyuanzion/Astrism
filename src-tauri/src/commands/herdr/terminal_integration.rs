//! Optional integration test. Only ever use the fixture's private socket,
// state, shell environment and project. Never address the user's hc server.
use super::*;
use std::process::Command as Process;

struct Core {
    home: tempfile::TempDir,
    binary: PathBuf,
}

impl Core {
    fn socket(&self) -> PathBuf {
        self.home.path().join("hc.sock")
    }
    fn command(&self) -> Process {
        let root = self.home.path();
        let mut cmd = Process::new(&self.binary);
        cmd.env_clear()
            .current_dir(root)
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root)
            .env("SHELL", "/bin/sh")
            .env("HC_SESSION", "astrism-test")
            .env("HC_SOCKET", self.socket())
            .env("HC_TEST_ISOLATED", "1")
            .env("HC_SETTLE_MS", "0")
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_CONFIG_HOME", root.join("config"));
        cmd
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.command().args(["server", "stop"]).output();
    }
}

#[tokio::test]
#[ignore = "set ASTRISM_TEST_HC to a local herdr-core binary"]
async fn real_core_reconnect_preserves_one_delivery_and_exit_code() {
    let home = tempfile::Builder::new()
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    let binary = PathBuf::from(std::env::var_os("ASTRISM_TEST_HC").unwrap())
        .canonicalize()
        .unwrap();
    for name in ["run", "state", "config"] {
        std::fs::create_dir(home.path().join(name)).unwrap();
    }
    let core = Core { home, binary };
    let run = core.command().args([
        "run", "--json", "--bg", "--", "/bin/sh", "-c",
        "printf 'READY\\n'; while IFS= read -r value; do printf '%s\\n' \"$value\" >> received; [ \"$value\" = finish ] && break; done; printf 'RESULT-17\\n'; exit 17",
    ]).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    // The configured CLI owns endpoint discovery, including hc's
    // authenticated loopback transport where Unix sockets are unavailable.
    let target = HerdrTarget::select(core.binary.to_str().unwrap(), |key| match key {
        "HC_SOCKET" => Some(core.socket().to_str().unwrap().to_owned()),
        "HC_SESSION" => Some("astrism-test".into()),
        _ => None,
    });
    let client = HerdClient::default();
    let timeout = Duration::from_secs(10);
    let conn = client
        .connection(&target, "terminal.list", &json!({}))
        .await
        .unwrap();
    let list = client
        .call(&conn, "terminal.list", json!({"all":true}), timeout)
        .await
        .unwrap();
    let term = &list["terminals"][0];
    let address = term["address"].as_str().unwrap();
    let id = instance(&conn, term, &list["machines"]).expect("missing backend terminal identity");
    assert_eq!(
        Path::new(term["cwd"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        core.home.path()
    );
    let params = |text: &str| json!({"terminal":address,"text":text,"caller":"astrism"});
    let stale = client
        .checked_action(
            &conn,
            "wrong-instance",
            "terminal.send",
            params("never"),
            timeout,
        )
        .await
        .unwrap_err();
    assert!(!stale.attempted);
    client
        .checked_action(&conn, &id, "terminal.send", params("once"), timeout)
        .await
        .unwrap();
    let received = core.home.path().join("received");
    tokio::time::timeout(timeout, async {
        while !received.is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(conn);
    client.rpc.lock().await.take();
    let reconnected = client
        .connection(&target, "terminal.read", &json!({}))
        .await
        .unwrap();
    let (_, screen) = client
        .checked_screen(&reconnected, address, &id, 500)
        .await
        .unwrap();
    assert!(screen.contains("READY"));
    client
        .checked_action(
            &reconnected,
            &id,
            "terminal.send",
            params("finish"),
            timeout,
        )
        .await
        .unwrap();
    let (facts, screen) = tokio::time::timeout(timeout, async {
        loop {
            let result = client
                .checked_screen(&reconnected, address, &id, 500)
                .await
                .unwrap();
            if result.0["state"] == "finished" && result.1.contains("RESULT-17") {
                break result;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert!(screen.contains("RESULT-17"));
    assert_eq!(session_from_terminal(&facts).exit_code, Some(17));
    assert_eq!(std::fs::read_to_string(received).unwrap(), "once\nfinish\n");
    let after = client
        .checked_action(&reconnected, &id, "terminal.send", params("never"), timeout)
        .await
        .unwrap_err();
    assert!(!after.attempted);
    println!("hc terminal {address} reconnected with two intentional sends, no replay, final screen and exit code 17");
}
