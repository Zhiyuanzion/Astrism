use std::{
    fs,
    path::{Component, Path, PathBuf},
};
pub(crate) const BLOCKED_PATH_SEGMENTS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".docker",
    "windows",
    "system32",
    "syswow64",
    "programdata",
    "keychain",
    "keychains",
    "vault",
];

const BLOCKED_EXACT_NAMES: &[&str] = &[
    ".env",
    ".npmrc",
    ".netrc",
    ".pypirc",
    ".git-credentials",
    "id_rsa",
    "id_dsa",
    "id_ed25519",
    "id_ecdsa",
    "authorized_keys",
    "known_hosts",
    "kubeconfig",
    "cookies",
    "login data",
    "web data",
    "shadow",
    "passwd",
];

const BLOCKED_EXTENSIONS: &[&str] = &[
    "env", "pem", "key", "p12", "pfx", "ppk", "jks", "kdbx", "p8", "ovpn", "lnk",
];

const CODE_EXTENSIONS: &[&str] = &[
    "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "go", "java", "kt", "c", "cc", "cpp", "h",
    "hpp", "cs", "rb", "php", "swift", "scala", "vue", "svelte", "html", "css", "scss", "less",
    "md", "mdx", "sql", "sh", "ps1", "bat", "cmd", "gd", "lua", "zig", "ex", "exs",
];

const SENSITIVE_NAME_SUBSTRINGS: &[&str] = &[
    "credential",
    "secret",
    "passwd",
    "password",
    "private_key",
    "private-key",
    "service_account",
    "service-account",
    "serviceaccount",
    "api_key",
    "api-key",
    "apikey",
    "access_token",
    "access-token",
    "refresh_token",
    "refresh-token",
    "bearer_token",
    "keystore",
];

pub(crate) fn is_drive_or_fs_root(path: &Path) -> bool {
    let mut normal_count = 0usize;
    for comp in path.components() {
        if matches!(comp, Component::Normal(_)) {
            normal_count += 1;
        }
    }
    normal_count == 0
}

pub(crate) fn is_sensitive_filename(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    if BLOCKED_EXACT_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if lower.starts_with(".env.") || lower.starts_with("id_rsa") || lower.starts_with("id_ed25519")
    {
        return true;
    }
    if let Some((_, ext)) = lower.rsplit_once('.') {
        if BLOCKED_EXTENSIONS.contains(&ext) {
            return true;
        }
        // Allow normal source code files even if named e.g. `token_parser.rs` or `secret_box.ts`.
        if CODE_EXTENSIONS.contains(&ext) {
            return false;
        }
    }
    SENSITIVE_NAME_SUBSTRINGS
        .iter()
        .any(|needle| lower.contains(needle))
}

pub(crate) fn validate_safe_path(
    raw: &str,
    allow_file: bool,
    allow_dir: bool,
) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("请提供本地绝对路径".to_string());
    }
    let canonical =
        fs::canonicalize(&path).map_err(|_| format!("路径不存在或无法访问: {trimmed}"))?;

    if is_drive_or_fs_root(&canonical) {
        return Err("出于安全与性能限制，不允许直接操作磁盘根目录".to_string());
    }

    for comp in canonical.components() {
        if let Component::Normal(seg) = comp {
            let lower = seg.to_string_lossy().to_ascii_lowercase();
            if BLOCKED_PATH_SEGMENTS.contains(&lower.as_str()) {
                return Err(format!(
                    "出于安全策略，禁止访问敏感或系统路径: {}",
                    seg.to_string_lossy()
                ));
            }
        }
    }

    let meta = fs::metadata(&canonical).map_err(|_| format!("无法读取路径属性: {trimmed}"))?;
    if meta.is_file() {
        if !allow_file {
            return Err("目标路径是文件，需要目录路径".to_string());
        }
        let fname = canonical.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_sensitive_filename(fname) {
            return Err(format!("出于安全策略，禁止读取敏感文件: {fname}"));
        }
    } else if meta.is_dir() {
        if !allow_dir {
            return Err("目标路径是目录，需要文件路径".to_string());
        }
    } else {
        return Err("不支持的文件类型".to_string());
    }

    Ok(canonical)
}
