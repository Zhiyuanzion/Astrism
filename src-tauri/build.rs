use std::path::Path;
use std::process::Command;

fn git_output(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn resolve_build_version() -> String {
    if let Ok(v) = std::env::var("ASTRISM_VERSION") {
        let trimmed = v.trim().trim_start_matches(['v', 'V']);
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let (Ok(r), Ok(name)) = (std::env::var("GITHUB_REF"), std::env::var("GITHUB_REF_NAME")) {
        if r.starts_with("refs/tags/") {
            let trimmed = name.trim().trim_start_matches(['v', 'V']);
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    if let Some(tag) = git_output(&["describe", "--tags", "--exact-match", "HEAD"]) {
        let trimmed = tag.trim_start_matches(['v', 'V']);
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(desc) = git_output(&["describe", "--tags", "--abbrev=7", "--always"]) {
        let trimmed = desc.trim_start_matches(['v', 'V']);
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string())
}

fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=icons/icon-light.ico");
    println!("cargo:rerun-if-changed=icons/icon-light.png");
    println!("cargo:rerun-if-env-changed=ASTRISM_VERSION");
    println!("cargo:rerun-if-env-changed=GITHUB_REF");
    println!("cargo:rerun-if-env-changed=GITHUB_REF_NAME");
    if Path::new("../.git/HEAD").exists() {
        println!("cargo:rerun-if-changed=../.git/HEAD");
    }
    if Path::new("../.git/packed-refs").exists() {
        println!("cargo:rerun-if-changed=../.git/packed-refs");
    }

    let version = resolve_build_version();
    let commit_sha = git_output(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_default();
    let commit_ts = git_output(&["show", "-s", "--format=%ct", "HEAD"]).unwrap_or_else(|| "0".into());
    println!("cargo:rustc-env=ASTRISM_BUILD_VERSION={version}");
    println!("cargo:rustc-env=ASTRISM_BUILD_SHA={commit_sha}");
    println!("cargo:rustc-env=ASTRISM_BUILD_COMMIT_TS={commit_ts}");

    tauri_build::build()
}
