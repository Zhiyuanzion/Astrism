#![cfg(feature = "host-fixture")]
#[test]
fn core_version_is_available_without_configuration() {
    for flag in ["--version", "-V"] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_aureole-host-fixture"))
            .args([flag, "--config", "nonexistent-config.json"])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            format!("Aureole Core {}", astrism_lib::AUREOLE_CORE_VERSION)
        );
    }
}
