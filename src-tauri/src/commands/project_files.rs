//! Shared project file browser and explicit local-file preview actions.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

pub(crate) static WRITES: Mutex<()> = Mutex::new(());

pub(crate) fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

static PROJECTS: LazyLock<Mutex<HashMap<String, PathBuf>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn real_path(path: &Path) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|e| format!("无法访问 {}: {e}", path.display()))
}

pub(crate) fn project_path(token: &str, relative: &str) -> Result<PathBuf, String> {
    let root = PROJECTS
        .lock()
        .map_err(|_| "项目目录不可用")?
        .get(token)
        .cloned()
        .ok_or("项目授权已失效，请重新打开目录")?;
    let relative = Path::new(relative);
    if relative.is_absolute() {
        return Err("需要项目相对路径".into());
    }
    let target = real_path(&root.join(relative))?;
    if !target.starts_with(&root) {
        return Err("目标位于项目之外，请直接打开该文件路径".into());
    }
    Ok(target)
}

#[tauri::command]
pub async fn project_files_pick(project: String) -> Result<Option<Value>, String> {
    tokio::task::spawn_blocking(move || {
        let requested = Path::new(&project);
        if !requested.is_absolute() {
            return Err("请输入本地项目目录".into());
        }
        let root = real_path(requested)?;
        if !root.is_dir() {
            return Err("项目目录不存在".into());
        }
        let mut projects = PROJECTS.lock().map_err(|_| "项目目录不可用")?;
        let token = if let Some((token, _)) = projects.iter().find(|(_, dir)| **dir == root) {
            token.clone()
        } else {
            let mut bytes = [0u8; 24];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| "无法创建项目标识")?;
            let token = URL_SAFE_NO_PAD.encode(bytes);
            projects.insert(token.clone(), root);
            token
        };
        Ok(Some(json!({"token":token,"root":project})))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn project_files_list(token: String, relative: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let dir = project_path(&token, &relative)?;
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| format!("无法读取目录: {e}"))? {
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else { continue };
            let Ok(meta) = fs::metadata(entry.path()) else { continue };
            if meta.is_dir() || meta.is_file() { entries.push((!meta.is_dir(), name.to_lowercase(), name, meta.len())); }
        }
        entries.sort_unstable();
        let values: Vec<_> = entries.into_iter().map(|(file, _, name, size)| json!({"name":name,"dir":!file,"size":if file {size}else{0}})).collect();
        Ok(json!({"entries":values,"truncated":false}))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn project_files_preview(token: String, relative: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let path = project_path(&token, &relative)?;
        super::file_preview::preview_path(&path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn project_files_revoke(token: String) -> Result<(), String> {
    PROJECTS
        .lock()
        .map_err(|_| "项目目录不可用")?
        .remove(&token);
    Ok(())
}

// Trail uses its existing path-name policy independently of user file browsing.
#[cfg(windows)]
pub(crate) fn safe_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 1020 || name.starts_with('.') || name.ends_with([' ', '.'])
            || name.chars().any(|c| c.is_control() || matches!(c,
                '<'|'>'|':'|'"'|'/'|'\\'|'|'|'?'|'*'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            || name.as_bytes().windows(2).any(|p| p[0] == b'~' && p[1].is_ascii_digit())
        { return false; }

    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("").trim_end();
    if matches!(
        stem,
        "aux"
            | "prn"
            | "con"
            | "nul"
            | "clock$"
            | "conin$"
            | "conout$"
            | "id_rsa"
            | "id_dsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "auth"
            | "kubeconfig"
            | "netrc"
            | "ssh"
            | "authorized_keys"
            | "known_hosts"
            | "token"
            | "cookies"
            | "login data"
            | "client_secret"
            | "oauth"
            | "awscredentials"
            | "env"
    ) || ["com", "lpt"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|x| x.chars().count() == 1 && "0123456789¹²³".contains(x))
    }) {
        return false;
    }

    ![
        "credentials",
        "credential.",
        "secret",
        "password",
        "passwd",
        "access_token",
        "api_token",
        "api-token",
        "apitoken",
        "bearer_token",
        "access-token",
        "refresh-token",
        "apikey",
        "refresh_token",
        "api_key",
        "api-key",
        "private_key",
        "private-key",
        "service-account",
        "service_account",
        "serviceaccount",
        "keystore",
    ]
    .iter()
    .any(|p| lower.contains(p))
        && !matches!(
            lower.rsplit('.').next().unwrap_or(""),
            "key"
                | "pem"
                | "p12"
                | "pfx"
                | "ppk"
                | "jks"
                | "kdbx"
                | "p8"
                | "ovpn"
                | "env"
                | "lnk"
                | "url"
        )
}
