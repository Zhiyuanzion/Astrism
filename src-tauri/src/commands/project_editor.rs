//! Save only complete, losslessly decoded project files. Reuse Aureole's
//! write lock and revisions so a concurrent Agent edit invalidates a draft.
use super::{
    file_preview::{display_path, text_page, TEXT_PAGE},
    project_files::{project_path, sha256, WRITES},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

static UNSAVED: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn project_editor_dirty(dirty: bool) {
    UNSAVED.store(dirty, Ordering::Release);
}

pub(crate) fn allow_quit() -> bool {
    #[cfg(windows)]
    if UNSAVED.load(Ordering::Acquire) {
        use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
        return unsafe {
            MessageBoxW(
                None,
                w!("源码编辑器中仍有未保存的更改。确定丢弃更改并退出 Astrism 吗？"),
                w!("Astrism · 未保存的更改"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND | MB_TASKMODAL,
            ) == IDYES
        };
    }
    true
}

fn encode(original: &[u8], text: &str) -> Vec<u8> {
    if original.starts_with(&[0xff, 0xfe]) || original.starts_with(&[0xfe, 0xff]) {
        let mut bytes = original[..2].to_vec();
        if original[0] == 0xff {
            bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        } else {
            bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        }
        bytes
    } else {
        let mut bytes = Vec::new();
        if original.starts_with(b"\xef\xbb\xbf") {
            bytes.extend_from_slice(b"\xef\xbb\xbf");
        }
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }
}

// CodeMirror represents every line break as LF. Mixed endings and lossy
// previews cannot safely be round-tripped without changing unrelated lines.
fn eol(text: &str) -> Option<&'static str> {
    if text.contains("\r\n") {
        (!text.replace("\r\n", "").contains(['\n', '\r'])).then_some("\r\n")
    } else if text.contains('\r') {
        (!text.contains('\n')).then_some("\r")
    } else {
        Some("\n")
    }
}

pub(super) fn revision(bytes: &[u8], text: &str) -> Option<String> {
    eol(text)?;
    (!text.contains('\0') && encode(bytes, text) == bytes).then(|| sha256(bytes))
}

fn read_file(path: &Path) -> Result<(fs::Permissions, Vec<u8>), String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err("仅支持保存可写的普通文件".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take((TEXT_PAGE + 1) as u64).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > TEXT_PAGE {
        return Err("当前只预览了部分内容，未覆盖文件".into());
    }
    Ok((meta.permissions(), bytes))
}

#[tauri::command]
pub async fn project_files_save(
    token: String,
    relative: String,
    expected_path: String,
    revision: String,
    text: String,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let _lock = WRITES.lock().map_err(|_| "写入锁异常")?;
        let path = project_path(&token, &relative)?;
        let changed = "文件路径或磁盘内容已变化，未覆盖。请对比磁盘内容后再保存。";
        if display_path(&path) != expected_path {
            return Err(changed.into());
        }
        let (permissions, bytes) = read_file(&path)?;
        let before = text_page(&bytes, false).ok_or("无法保存非文本文件")?;
        if self::revision(&bytes, &before).as_deref() != Some(&revision) {
            return Err(changed.into());
        }
        let eol = eol(&before).ok_or("文件混用多种换行符")?;
        let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', eol);
        let after = encode(&bytes, &text);
        if after.len() > TEXT_PAGE {
            return Err("保存后将超过完整预览范围，未覆盖文件".into());
        }
        if text.contains('\0') || text_page(&after, false).as_ref() != Some(&text) {
            return Err("无法无损保存当前编码的文本".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("无效文件目录")?)
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        tmp.write_all(&after)
            .and_then(|_| tmp.as_file().set_permissions(permissions.clone()))
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        if project_path(&token, &relative)? != path || read_file(&path)? != (permissions, bytes) {
            return Err(changed.into());
        }
        tmp.persist(path).map_err(|e| format!("保存失败: {}", e.error))?;
        Ok(json!({"size":after.len(),"text":text,"revision":sha256(&after)}))
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::project_files::{project_files_pick, project_files_preview};

    #[tokio::test]
    async fn editor_round_trip_rejects_stale_revisions_and_lossy_previews() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        let grant = project_files_pick(dir.path().to_string_lossy().into_owned()).await.unwrap().unwrap();
        let token = grant["token"].as_str().unwrap().to_owned();
        for bom in [&b""[..], b"\xef\xbb\xbf", b"\xff\xfe", b"\xfe\xff"] {
            fs::write(&path, encode(bom, "旧\r\n行\r\n")).unwrap();
            let preview = project_files_preview(token.clone(), "notes.txt".into()).await.unwrap();
            let save = || project_files_save(token.clone(), "notes.txt".into(),
                preview["path"].as_str().unwrap().to_owned(),preview["revision"].as_str().unwrap().to_owned(),
                "中文 🌟\nnew\n".into());
            save().await.unwrap();
            assert_eq!(fs::read(&path).unwrap(),encode(bom,"中文 🌟\r\nnew\r\n"));
            fs::write(&path,"Agent").unwrap();
            assert!(save().await.unwrap_err().contains("未覆盖"));
            assert_eq!(fs::read(&path).unwrap(),b"Agent");
        }
        assert!(revision(b"a\r\nb\n","a\r\nb\n").is_none());
        assert!(revision(b"\xff\xfe\x00\xd8","\u{fffd}").is_none());
    }
}
