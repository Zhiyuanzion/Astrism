//! Local, read-only project viewer. Project paths in chat history and browser
//! storage are untrusted. A native folder confirmation is the only source of
//! an access grant; read commands accept that opaque grant and a relative path.
use serde_json::Value;

#[tauri::command]
pub async fn project_files_pick(project: String) -> Result<Option<Value>, String> {
    tokio::task::spawn_blocking(move || local::pick(project))
        .await
        .map_err(|_| "项目目录确认失败")?
}

#[tauri::command]
pub async fn project_files_list(token: String, relative: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || local::list(&token, &relative))
        .await
        .map_err(|_| "项目目录读取失败")?
}

#[tauri::command]
pub async fn project_files_preview(token: String, relative: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || local::preview(&token, &relative))
        .await
        .map_err(|_| "项目文件读取失败")?
}

#[tauri::command]
pub fn project_files_revoke(token: String) -> Result<(), String> {
    local::revoke(&token)
}

#[cfg(not(target_os = "windows"))]
mod local {
    use super::Value;
    const UNSUPPORTED: &str = "当前平台不支持本地项目文件浏览";
    pub fn pick(_: String) -> Result<Option<Value>, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn list(_: &str, _: &str) -> Result<Value, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn preview(_: &str, _: &str) -> Result<Value, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn revoke(_: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) use local::safe_name;

#[cfg(target_os = "windows")]
mod local {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};
    use std::{
        collections::VecDeque,
        fs::{self, File, Metadata, OpenOptions},
        io::Read,
        os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        path::{Path, PathBuf},
        sync::Mutex,
    };
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{
                GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
                FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT,
                FILE_ATTRIBUTE_SYSTEM, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
                FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            },
            System::Com::CoCreateGuid,
        },
    };

    const DENIED: &str = "仅支持本机项目内的普通文件和目录，不可浏览隐藏项、敏感文件或链接";
    const EXPIRED: &str = "项目授权已失效，请重新确认目录";
    const UNAVAILABLE: &str = "项目文件不存在、正被占用或无法读取";
    const MAX_TEXT: u64 = 256 * 1024;
    const MAX_IMAGE: u64 = 4 * 1024 * 1024;
    const MAX_ITEMS: usize = 512;
    const MAX_INSPECTED: usize = 4096;
    type FileId = (u32, u32, u32);

    #[derive(Clone)]
    struct Scope {
        root: String,
        canonical: PathBuf,
        id: FileId,
    }
    static GRANTS: Mutex<VecDeque<(String, Scope)>> = Mutex::new(VecDeque::new());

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

    fn relative_parts(relative: &str) -> Result<Vec<&str>, String> {
        if relative.is_empty() {
            return Ok(vec![]);
        }
        if relative.len() > 4096 {
            return Err(DENIED.into());
        }
        let parts: Vec<_> = relative.split('/').collect();
        if parts.len() > 64 || !parts.iter().all(|s| safe_name(s)) {
            return Err(DENIED.into());
        }
        Ok(parts)
    }

    fn root_path(raw: &str) -> Result<String, String> {
        let path = raw.trim_end_matches(['\\', '/']).replace('/', "\\");
        let b = path.as_bytes();
        if b.len() <= 3
            || b.len() > 4096
            || !b[0].is_ascii_alphabetic()
            || &b[1..3] != b":\\"
            || !path[3..].split('\\').all(safe_name)
        {
            return Err(DENIED.into());
        }
        let drive = [b[0] as u16, b':' as u16, b'\\' as u16, 0];
        // DRIVE_REMOVABLE and DRIVE_FIXED only. Also reject mapped network drives.
        if !matches!(unsafe { GetDriveTypeW(PCWSTR(drive.as_ptr())) }, 2 | 3) {
            return Err(DENIED.into());
        }
        Ok(path)
    }

    fn allowed(meta: &Metadata) -> bool {
        meta.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT.0
                | FILE_ATTRIBUTE_HIDDEN.0
                | FILE_ATTRIBUTE_SYSTEM.0
                | FILE_ATTRIBUTE_OFFLINE.0)
            == 0
    }

    fn file_info(file: &File) -> Result<(FileId, u32), String> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The live File owns the handle until this call completes.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(|_| UNAVAILABLE)?;
        Ok((
            (
                info.dwVolumeSerialNumber,
                info.nFileIndexHigh,
                info.nFileIndexLow,
            ),
            info.nNumberOfLinks,
        ))
    }

    // Keep every directory handle open without FILE_SHARE_DELETE for the length
    // of a read. Open the reparse point itself, never its target. The final file
    // is read through the same handle whose metadata was checked.
    fn checked_open(path: &Path, dir: bool) -> Result<File, String> {
        let mut opts = OpenOptions::new();
        opts.read(true)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);
        if dir {
            opts.access_mode(FILE_READ_ATTRIBUTES.0);
        }
        let file = opts.open(path).map_err(|_| UNAVAILABLE)?;
        let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
        if !allowed(&meta)
            || (dir && !meta.is_dir())
            || (!dir && (!meta.is_file() || file_info(&file)?.1 != 1))
        {
            return Err(DENIED.into());
        }
        Ok(file)
    }

    struct Pinned {
        path: PathBuf,
        handles: Vec<File>,
    }
    impl Pinned {
        fn root(raw: &str) -> Result<(Self, Scope), String> {
            let root = root_path(raw)?;
            let mut pin = Self {
                path: PathBuf::from(&root[..3]),
                handles: vec![],
            };
            for part in root[3..].split('\\') {
                pin.path.push(part);
                pin.handles.push(checked_open(&pin.path, true)?);
            }
            let canonical = fs::canonicalize(&pin.path).map_err(|_| UNAVAILABLE)?;
            let canonical_str = canonical.to_str().ok_or(DENIED)?;
            let normalized = canonical_str.strip_prefix(r"\\?\").unwrap_or(canonical_str);
            if !root.eq_ignore_ascii_case(normalized) {
                return Err(DENIED.into());
            }
            let id = file_info(pin.handles.last().ok_or(DENIED)?)?.0;
            Ok((
                pin,
                Scope {
                    root,
                    canonical,
                    id,
                },
            ))
        }

        fn resolve(token: &str, relative: &str, directory: bool) -> Result<Self, String> {
            let scope = GRANTS
                .lock()
                .map_err(|_| EXPIRED)?
                .iter()
                .find(|(id, _)| id == token)
                .map(|(_, s)| s.clone())
                .ok_or(EXPIRED)?;
            let parts = relative_parts(relative)?;
            if !directory && parts.is_empty() {
                return Err(DENIED.into());
            }
            let (mut pin, now) = Self::root(&scope.root).map_err(|_| EXPIRED)?;
            if now.id != scope.id || now.canonical != scope.canonical {
                return Err(EXPIRED.into());
            }
            for (i, part) in parts.iter().enumerate() {
                pin.path.push(part);
                pin.handles
                    .push(checked_open(&pin.path, directory || i + 1 != parts.len())?);
            }
            let target = fs::canonicalize(&pin.path).map_err(|_| UNAVAILABLE)?;
            if !target.starts_with(&scope.canonical) {
                return Err(DENIED.into());
            }
            Ok(pin)
        }
    }

    fn register(expected: &str, selected: &str) -> Result<Value, String> {
        let root = root_path(selected)?;
        if !root.eq_ignore_ascii_case(expected) {
            return Err("所选目录与当前项目不一致".into());
        }
        let (_, scope) = Pinned::root(&root)?;
        let token = format!(
            "{:?}",
            unsafe { CoCreateGuid() }.map_err(|_| "无法创建项目授权")?
        );
        let mut grants = GRANTS.lock().map_err(|_| EXPIRED)?;
        grants.retain(|(_, s)| s.id != scope.id);
        if grants.len() >= 16 {
            grants.pop_front();
        }
        grants.push_back((token.clone(), scope));
        Ok(json!({"token":token,"root":root}))
    }

    pub fn pick(project: String) -> Result<Option<Value>, String> {
        let expected = root_path(&project)?;
        let (pin, _) = Pinned::root(&expected)?;
        let grant = register(&expected, &expected)?;
        drop(pin);
        Ok(Some(grant))
    }

    pub fn revoke(token: &str) -> Result<(), String> {
        GRANTS
            .lock()
            .map_err(|_| EXPIRED)?
            .retain(|(id, _)| id != token);
        Ok(())
    }

    pub fn list(token: &str, relative: &str) -> Result<Value, String> {
        let pin = Pinned::resolve(token, relative, true)?;
        let mut entries = vec![];
        let mut truncated = false;
        for (i, result) in fs::read_dir(&pin.path)
            .map_err(|_| UNAVAILABLE)?
            .enumerate()
        {
            if i >= MAX_INSPECTED || entries.len() >= MAX_ITEMS {
                truncated = true;
                break;
            }
            let Ok(entry) = result else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !safe_name(&name) {
                continue;
            }
            // DirEntry::metadata does not follow symlinks.
            let Ok(meta) = entry.metadata() else { continue };
            if !allowed(&meta) || (!meta.is_file() && !meta.is_dir()) {
                continue;
            }
            entries.push((!meta.is_dir(), name.to_lowercase(), name, meta.len()));
        }
        entries.sort_unstable();
        let entries: Vec<_> = entries.into_iter().map(|(file, _, name, size)| {
            json!({"name":name, "dir":!file, "size":if file {size} else {0}})
        }).collect();
        Ok(json!({"entries":entries,"truncated":truncated}))
    }

    // Bound decoded image size as well as bytes. SVG and HTML are plain text
    // only; no external URL, document viewer, shell, or webview is involved.
    fn image_size(bytes: &[u8], mime: &str) -> Option<(u32, u32)> {
        match mime {
            "image/png"
                if bytes.get(12..16)? == b"IHDR" && !bytes.windows(4).any(|w| w == b"acTL") =>
            {
                Some((
                    u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
                    u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
                ))
            }
            "image/jpeg" => {
                let mut p = 2;
                while bytes.get(p) == Some(&0xff) {
                    p += 1;
                    while bytes.get(p) == Some(&0xff) {
                        p += 1;
                    }
                    let marker = *bytes.get(p)?;
                    p += 1;
                    let n = u16::from_be_bytes(bytes.get(p..p + 2)?.try_into().ok()?) as usize;
                    if n < 2 || p + n > bytes.len() {
                        return None;
                    }
                    if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
                        && n >= 8
                    {
                        let h = u16::from_be_bytes([bytes[p + 3], bytes[p + 4]]);
                        let w = u16::from_be_bytes([bytes[p + 5], bytes[p + 6]]);
                        return Some((w as u32, h as u32));
                    }
                    if matches!(marker, 0xda | 0xd9) {
                        return None;
                    }
                    p += n;
                }
                None
            }
            _ => None,
        }
    }

    pub fn preview(token: &str, relative: &str) -> Result<Value, String> {
        let pin = Pinned::resolve(token, relative, false)?;
        let file = pin.handles.last().ok_or(DENIED)?;
        let size = file.metadata().map_err(|_| UNAVAILABLE)?.len();
        let meta = |reason: &str| Ok(json!({"size": size, "kind":"metadata", "reason":reason}));
        let ext = relative
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let image = matches!(ext.as_str(), "png" | "jpg" | "jpeg");
        let limit = if image { MAX_IMAGE } else { MAX_TEXT };
        if size > limit {
            return meta(if image {
                "图片超过 4 MB，仅显示基本信息"
            } else {
                "超过 256 KB，仅显示基本信息"
            });
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| UNAVAILABLE)?;
        if bytes.len() as u64 != size {
            return Err("文件已变化，请刷新重试".into());
        }
        let mime = super::super::attachments::file_mime(&bytes);
        if image
            && image_size(&bytes, mime).is_some_and(|(w, h)| {
                (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 16_000_000
            })
        {
            return Ok(
                json!({"kind":"image","size":size,"mime":mime,"data":STANDARD.encode(bytes)}),
            );
        }
        if size <= MAX_TEXT && mime == "text/plain" {
            let text = std::str::from_utf8(&bytes).map_err(|_| UNAVAILABLE)?;
            // A private key can be saved under an innocuous extension.
            if text.lines().any(|line| {
                let line = line.trim_start_matches(['\u{feff}', ' ', '\t']);
                line.starts_with("-----BEGIN ") && line.contains("PRIVATE KEY")
            }) {
                return meta("检测到密钥内容，已阻止预览");
            }
            if !text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c'))
            {
                return Ok(json!({"kind":"text","size":size,"text":text}));
            }
        }
        meta("仅预览 UTF-8 文本与常规 PNG、JPEG 图片")
    }
}
