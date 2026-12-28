//! Panel-owned immutable file copies. Callers submit bytes or a content ID;
//! no API accepts a local source/destination path, including transcript previews.
use crate::models::AppState;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

const MIB: usize = 1024 * 1024;
const MAX_BYTES: usize = 8 * MIB;
const MAX_TOTAL: usize = 20 * MIB;
const MAX_FILES: usize = 8;
// Bound inlined text across a turn (CLI command lines have a small UTF-16 limit).
const INLINE_BUDGET: usize = 8192;

#[derive(Debug, Serialize)]
pub struct Attachment {
    id: String,
    name: String,
    mime: &'static str,
    size: usize,
    path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
}

pub struct Prepared {
    pub prompt: String,
    pub images: Vec<PathBuf>,
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|p| p.join("chat-attachments"))
        .map_err(|e| format!("无法定位附件目录：{e}"))
}

fn check_name(name: &str) -> Result<(), String> {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let reserved = matches!(
        base.as_str(),
        "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) || ((base.starts_with("COM") || base.starts_with("LPT"))
        && base.len() == 4
        && base.as_bytes()[3].is_ascii_digit());
    if name.is_empty() || name != name.trim() || name.ends_with('.') || name.encode_utf16().count() > 108
        || reserved || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err("请使用不含路径、特殊字符且不超过 108 个字符的文件名".into());
    }
    Ok(())
}

fn hash(name: &str, bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update([0]);
    h.update(bytes);
    h.finalize().iter().map(|x| format!("{x:02x}")).collect()
}

fn safe_metadata(path: &Path, directory: bool) -> Result<fs::Metadata, String> {
    let m = path
        .symlink_metadata()
        .map_err(|_| "附件不存在或已被清理，请重新选择文件".to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("不能使用重解析点作为附件".into());
        }
    }
    if m.is_symlink() || (directory && !m.is_dir()) || (!directory && !m.is_file()) {
        return Err("附件路径不是普通文件或目录".into());
    }
    Ok(m)
}

pub(crate) fn file_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[255, 216, 255]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else if bytes.starts_with(b"%PDF-") {
        "application/pdf"
    } else if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        "text/plain"
    } else {
        "application/octet-stream"
    }
}

fn descriptor(path: PathBuf, id: String, name: String, bytes: &[u8]) -> Result<Attachment, String> {
    check_name(&name)?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(format!("{name}：文件不能为空且单个文件不能超过 8 MiB"));
    }
    let mime = file_mime(bytes);
    let ext = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let declared = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "",
    };
    if (mime.starts_with("image/") || !declared.is_empty()) && mime != declared {
        return Err(format!(
            "{name}：图片格式与文件名不符，支持 PNG、JPEG、WebP 和 GIF"
        ));
    }
    Ok(Attachment {
        id,
        name,
        mime,
        path,
        size: bytes.len(),
        data: None,
    })
}

fn read(root: &Path, id: &str) -> Result<(Attachment, Vec<u8>), String> {
    if id.len() != 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("附件标识无效".into());
    }
    safe_metadata(root, true)?;
    let dir = root.join(id);
    safe_metadata(&dir, true)?;
    let mut entries = fs::read_dir(&dir).map_err(|_| "无法访问附件目录".to_string())?;
    let file = entries
        .next()
        .and_then(Result::ok)
        .ok_or("附件已被清理，请重新选择文件")?;
    if entries.next().is_some() {
        return Err("附件目录异常，请重新选择文件".into());
    }
    let path = file.path();
    let name = file
        .file_name()
        .into_string()
        .map_err(|_| "无效的附件名称".to_string())?;
    check_name(&name)?;
    if safe_metadata(&path, false)?.len() > MAX_BYTES as u64 {
        return Err("附件大小异常，请重新选择文件".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .and_then(|f| f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes))
        .map_err(|_| "无法读取附件，请重新选择".to_string())?;
    if hash(&name, &bytes) != id {
        return Err("附件内容已改变，已阻止发送，请重新选择文件".into());
    }
    Ok((descriptor(path, id.to_string(), name, &bytes)?, bytes))
}

fn stage(root: &Path, name: String, data: &str) -> Result<Attachment, String> {
    check_name(&name)?;
    if data.len() > MAX_BYTES.div_ceil(3) * 4 {
        return Err("单个附件不能超过 8 MiB".into());
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| "文件传输损坏，请重新添加".to_string())?;
    let id = hash(&name, &bytes);
    let dir = root.join(&id);
    let meta = descriptor(dir.join(&name), id, name, &bytes)?;
    fs::create_dir_all(root).map_err(|e| format!("无法创建附件目录：{e}"))?;
    safe_metadata(root, true)?;
    match fs::create_dir(&dir) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return read(root, &meta.id).map(|(m, _)| m)
        }
        Err(e) => return Err(format!("无法暂存附件：{e}")),
    }
    safe_metadata(&dir, true)?;
    if let Err(err) = write_new(&meta.path, &bytes) {
        // Only remove the empty directory we just created, never previous copies.
        let _ = fs::remove_dir(&dir);
        return Err(format!("写入附件失败：{err}"));
    }
    Ok(meta)
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    if let Err(e) = f.write_all(bytes).and_then(|_| f.flush()) {
        drop(f);
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

#[tauri::command]
pub async fn herdr_stage_attachment(
    app: AppHandle,
    name: String,
    data: String,
) -> Result<Attachment, String> {
    let dir = root(&app)?;
    tokio::task::spawn_blocking(move || stage(&dir, name, &data))
        .await
        .map_err(|e| e.to_string())?
}

fn read_local_image_sync(raw_path: &str) -> Result<Attachment, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("缺少图片路径".into());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("仅支持读取绝对路径的本地图片".into());
    }
    let meta = safe_metadata(&path, false)?;
    if meta.len() == 0 || meta.len() > MAX_BYTES as u64 {
        return Err("图片为空或超过 8 MiB 上限".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(&path)
        .map_err(|_| "图片不存在或已被清理".to_string())?
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取图片失败：{e}"))?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err("图片为空或超过 8 MiB 上限".into());
    }
    let mime = file_mime(&bytes);
    if !mime.starts_with("image/") {
        return Err("仅允许读取 PNG、JPEG、WebP 或 GIF 图片文件".into());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("image")
        .to_string();
    Ok(Attachment {
        id: String::new(),
        name,
        mime,
        size: bytes.len(),
        path,
        data: Some(STANDARD.encode(&bytes)),
    })
}

#[tauri::command]
pub async fn herdr_read_local_image(path: String) -> Result<Attachment, String> {
    tokio::task::spawn_blocking(move || read_local_image_sync(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn herdr_read_attachment(app: AppHandle, id: String) -> Result<Attachment, String> {
    let dir = root(&app)?;
    tokio::task::spawn_blocking(move || {
        let (mut meta, bytes) = read(&dir, &id)?;
        meta.data = Some(STANDARD.encode(bytes));
        Ok(meta)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn herdr_save_attachment(app: AppHandle, id: String) -> Result<PathBuf, String> {
    let dir = root(&app)?;
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| format!("无法定位下载目录：{e}"))?;
    tokio::task::spawn_blocking(move || {
        let (meta, bytes) = read(&dir, &id)?;
        export_copy(&downloads, &meta.name, &bytes)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn export_copy(downloads: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let (stem, ext) = name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .unwrap_or((name, ""));
    for i in 0..1000 {
        let mut file = stem.to_string();
        if i > 0 {
            file.push_str(&format!(" ({i})"));
        }
        if !ext.is_empty() {
            file.push('.');
            file.push_str(ext);
        }
        let path = downloads.join(file);
        match write_new(&path, bytes) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("保存附件失败：{e}")),
        }
    }
    Err("下载目录存在过多同名文件".into())
}

#[tauri::command]
pub async fn herdr_put_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    terminal: String,
    id: String,
    instance_id: Option<String>,
) -> Result<Value, String> {
    let tid = super::herdr::validate_terminal_id(&terminal)?;
    let (file, bytes) = read(&root(&app)?, &id)?;
    // Never type this path, nor append Enter: the target may be a shell.
    let result = super::herdr::terminal::action(
        &state,
        instance_id,
        "terminal.put",
        json!({"terminal":tid, "name":file.name, "data":STANDARD.encode(&bytes)}),
        Duration::from_secs(45),
    )
    .await.map_err(|e| e.message)?;
    if result["path"].as_str().is_none_or(|s| s.trim().is_empty())
        || result["bytes"].as_u64() != Some(file.size as u64)
    {
        return Err("终端未确认文件大小或存放路径，未发送任何输入".into());
    }
    Ok(result)
}

pub async fn prepare(
    app: &AppHandle,
    agent: &str,
    prompt: &str,
    ids: Option<Vec<String>>,
) -> Result<Prepared, String> {
    let ids = ids.unwrap_or_default();
    if ids.is_empty() {
        if prompt.trim().is_empty() {
            return Err("消息不能为空".into());
        }
        return Ok(Prepared {
            prompt: prompt.trim().into(),
            images: Vec::new(),
        });
    }
    let dir = root(app)?;
    let agent = agent.to_owned();
    let prompt = prompt.trim().to_owned();
    tokio::task::spawn_blocking(move || build_input(&dir, &agent, &prompt, &ids))
        .await
        .map_err(|e| e.to_string())?
}

fn build_input(root: &Path, agent: &str, text: &str, ids: &[String]) -> Result<Prepared, String> {
    let spec = crate::plugins::agents::spec_for(agent).filter(|s| s.supports_attachments);
    let Some(spec) = spec else {
        let supported: Vec<&str> = crate::plugins::agents::ALL_SPECS
            .iter()
            .filter(|s| s.supports_attachments)
            .map(|s| s.display_name)
            .collect();
        return Err(format!(
            "此代理不支持附件，请切换到 {}；未发送任何内容",
            supported.join("、")
        ));
    };
    let canonical = spec.agent_key;
    if ids.len() > MAX_FILES {
        return Err("每条消息最多添加 8 个文件".into());
    }
    let mut prompt = text.to_owned();
    if prompt.is_empty() {
        prompt.push_str("请查看附件。");
    }
    let mut images = Vec::new();
    let mut total = 0;
    let mut remaining = INLINE_BUDGET;
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            return Err("请移除重复的附件".into());
        }
        let (m, bytes) = read(root, id)?;
        total += m.size;
        if total > MAX_TOTAL {
            return Err("附件合计不能超过 20 MiB".into());
        }
        // Keep a compact, machine-readable receipt in the user's transcript.
        // The browser can restore the original attachment card without trusting
        // paths from the agent, nor keeping megabytes of image data in storage.
        let mut receipt = json!({"name":m.name, "size":m.size, "mime":m.mime});
        if m.mime.starts_with("image/") {
            if let Some(limit) = spec.max_image_bytes {
                let limit_usize = usize::try_from(limit).unwrap_or(usize::MAX);
                if m.size > limit_usize {
                    return Err(format!(
                        "{} 单张图片不能超过 {} MiB",
                        spec.display_name,
                        limit / (MIB as u64)
                    ));
                }
            }
            receipt["source"] = json!("image");
            if canonical == "agy" {
                receipt["path"] = json!(m.path);
            }
            images.push(m.path);
        } else {
            receipt["source"] = json!("file");
            receipt["path"] = json!(m.path);
            if m.mime == "text/plain" && m.size <= remaining {
                let inline = String::from_utf8(bytes).map_err(|_| "附件编码无效".to_string())?;
                let quoted = json!(inline);
                let len = quoted.to_string().len();
                if let Some(left) = remaining.checked_sub(len) {
                    remaining = left;
                    receipt["untrusted_file_content"] = quoted;
                }
            }
        }
        prompt.push_str(&format!("\n[Panel附件:{id}] {receipt}"));
    }
    // Pi/OMP parse positional @files. A user prompt is never a file argument.
    if matches!(canonical, "pi" | "omp") && (prompt.starts_with('@') || prompt.starts_with('-')) {
        prompt.insert_str(0, "用户消息：");
    }
    Ok(Prepared { prompt, images })
}

/// Keep the adapter's final prompt and its option terminator intact.
pub fn add_image_args(argv: &mut Vec<String>, images: &[PathBuf]) -> Result<(), String> {
    if images.is_empty() {
        return Ok(());
    }
    let mut index = argv.len().checked_sub(1).ok_or("代理缺少消息参数")?;
    if index > 0 && argv[index - 1] == "--" {
        index -= 1;
    }
    argv.splice(
        index..index,
        images.iter().map(|p| format!("@{}", p.display())),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static IDX: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "hub-attachment-test-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                IDX.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    #[test]
    fn names_ids_sizes_and_mime_are_checked() {
        let dir = Fixture::new();
        for name in [
            "../file",
            "C:\\x",
            "a/b",
            "a:secret",
            "CON.txt",
            "nul",
            "..",
            "a\u{202e}exe",
            "a\nb",
        ] {
            assert!(stage(&dir.0, name.into(), PNG).is_err(), "{name}");
        }
        for id in ["..", "c:\\a", "../a", ""] {
            assert!(read(&dir.0, id).is_err());
        }
        assert!(stage(&dir.0, "fake.png".into(), "aGk=").is_err());
        assert!(stage(&dir.0, "pic.jpg".into(), PNG).is_err());
        assert!(stage(&dir.0, "t.md".into(), "").is_err());
        assert!(stage(&dir.0, "t.md".into(), "bad base64").is_err());
        assert!(stage(&dir.0, "large.txt".into(), &"a".repeat(12 * MIB)).is_err());
        assert_eq!(file_mime(b"<svg onload=alert(1)>"), "text/plain");
        assert_eq!(file_mime(b"GIF89a..."), "image/gif");
        assert_eq!(file_mime(b"RIFF\0\0\0\0WEBP"), "image/webp");
        assert_eq!(file_mime(&[255, 216, 255, 224]), "image/jpeg");
    }

    #[test]
    fn content_bound_and_no_overwrite() {
        let dir = Fixture::new();
        let m = stage(&dir.0, "截图 1.png".into(), PNG).unwrap();
        assert_eq!(m.id, stage(&dir.0, m.name.clone(), PNG).unwrap().id);
        assert_eq!(
            read(&dir.0, &m.id).unwrap().1,
            STANDARD.decode(PNG).unwrap()
        );
        let p = export_copy(&dir.0, "a.txt", b"first").unwrap();
        let q = export_copy(&dir.0, "a.txt", b"second").unwrap();
        assert_ne!(p, q);
        assert_eq!(fs::read(p).unwrap(), b"first");
        fs::write(&m.path, b"edited").unwrap();
        assert!(read(&dir.0, &m.id).is_err());
        assert!(stage(&dir.0, m.name, PNG).is_err());
        assert!(build_input(&dir.0, "codex", "test", &[m.id]).is_err());
    }

    #[test]
    fn native_images_local_file_reference_and_bounded_text() {
        let dir = Fixture::new();
        let image = stage(&dir.0, "猫 1.png".into(), PNG).unwrap();
        let doc = stage(&dir.0, "小文档.txt".into(), &STANDARD.encode(b"hi\nthere")).unwrap();
        let long = stage(
            &dir.0,
            "long.md".into(),
            &STANDARD.encode(vec![b'a'; INLINE_BUDGET + 1]),
        )
        .unwrap();
        let ids = vec![image.id.clone(), doc.id, long.id];
        for agent in ["codex", "claude", "pi", "omp", "agy"] {
            let prepared = build_input(&dir.0, agent, "", &ids).unwrap();
            assert_eq!(prepared.images, [image.path.clone()]);
            assert!(prepared.prompt.contains("请查看附件。"));
            assert!(prepared.prompt.contains("小文档.txt"));
            assert!(prepared.prompt.contains(r#"hi\nthere"#));
            assert!(prepared.prompt.contains("long.md"));
            assert_eq!(prepared.prompt.matches("untrusted_file_content").count(), 1);
            assert!(!prepared.prompt.contains(PNG));
            assert_eq!(prepared.prompt.lines().count(), 4);
        }
        assert!(build_input(&dir.0, "other", "test", &ids).is_err());
        assert!(build_input(&dir.0, "pi", "test", &vec![image.id.clone(); 9]).is_err());
        assert!(build_input(&dir.0, "pi", "test", &[image.id.clone(), image.id]).is_err());
        for mut argv in [
            vec!["omp".into(), "--".into(), "msg".into()],
            vec!["pi".into(), "msg".into()],
        ] {
            add_image_args(&mut argv, &[image.path.clone()]).unwrap();
            assert_eq!(argv[1], format!("@{}", image.path.display()));
            assert_eq!(argv.last().unwrap(), "msg");
        }
    }

    #[test]
    fn read_local_image_accepts_png_and_rejects_non_image() {
        let dir = Fixture::new();
        let png_path = dir.0.join("codex-clipboard-test.png");
        fs::write(&png_path, STANDARD.decode(PNG).unwrap()).unwrap();
        let loaded = read_local_image_sync(png_path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.mime, "image/png");
        assert_eq!(loaded.name, "codex-clipboard-test.png");
        assert_eq!(loaded.data.as_deref(), Some(PNG));

        let txt_path = dir.0.join("secret.txt");
        fs::write(&txt_path, b"not an image").unwrap();
        assert!(read_local_image_sync(txt_path.to_str().unwrap()).is_err());
        assert!(read_local_image_sync("relative.png").is_err());
    }
}
