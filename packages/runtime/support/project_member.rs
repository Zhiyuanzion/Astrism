use std::path::{Component, Path};
pub(crate) fn validate_project_path(cwd: &Path, raw: &str) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err("文件路径不能为空".into());
    }
    let path = Path::new(raw);
    // Reject traversal even when a later canonicalization could resolve it.
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("不允许路径跨出当前 Aureole 项目".into());
    }
    let root = std::fs::canonicalize(cwd).map_err(|_| "当前项目目录不可访问".to_string())?;
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    // For files not yet created, canonicalize the nearest existing parent;
    // use symlink_metadata to avoid accepting a dangling escaping symlink.
    let mut ancestor = path.as_path();
    loop {
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => {
                let resolved = std::fs::canonicalize(ancestor)
                    .map_err(|_| "无法安全解析文件路径".to_string())?;
                if !resolved.starts_with(&root) {
                    return Err("文件路径不在当前 Aureole 项目内".into());
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                ancestor = ancestor.parent().ok_or("无法确认文件路径属于当前项目")?;
            }
            Err(_) => return Err("无法检查文件路径".into()),
        }
    }
}
