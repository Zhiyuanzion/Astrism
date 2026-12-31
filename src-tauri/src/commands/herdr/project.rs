use super::*;

pub fn validate_native_cli_token<'a>(value: &'a str, label: &str) -> Result<&'a str, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(format!("{label} 无效"));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@'))
    {
        return Err(format!("{label} 包含非法字符"));
    }
    Ok(trimmed)
}

pub fn validate_native_cwd(cwd: &str) -> Result<PathBuf, String> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err("工作目录无效".to_string());
    }
    let path = PathBuf::from(trimmed);
    if !path.is_dir() {
        return Err(format!("工作目录不存在: {trimmed}"));
    }
    Ok(path)
}

pub fn build_native_agent_argv(session: &AgentChatSession) -> Result<Vec<String>, String> {
    if crate::commands::aureole_agent::is_native(&session.agent) {
        return Err("Aureole 在 Astrism 内运行，没有外部 CLI".into());
    }
    let key = normalize_agent_key(&session.agent);
    let agent = validate_native_cli_token(&key, "代理名称")?;
    let argv = match agent {
        "pi" => {
            let mut v = vec!["pi".to_string()];
            if let Some(sid) = session.agent_session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                v.push("--session-id".to_string());
                v.push(validate_native_cli_token(sid, "会话 ID")?.to_string());
            }
            if let Some(m) = session.model.as_deref().filter(|s| !s.trim().is_empty()) {
                v.push("--model".to_string());
                v.push(validate_native_cli_token(m, "模型名称")?.to_string());
            }
            v
        }
        other => vec![other.to_string()],
    };
    Ok(argv)
}

/// Open the chat session's agent in a real console (pi resumes the same session).
#[tauri::command]
pub fn herdr_open_agent_native(
    state: State<'_, AppState>,
    session: AgentChatSession,
    _hc_path: Option<String>,
) -> Result<(), String> {
    let acp_bound = state.agent_sessions.try_read()
        .map_err(|_| "会话状态正在更新，请稍后重试")?
        .iter().any(|row| row.id == session.id
            && row.transport.as_deref() == Some(crate::commands::approvals::acp::TRANSPORT));
    if acp_bound || session.transport.as_deref() == Some(crate::commands::approvals::acp::TRANSPORT) {
        return Err("此对话由 Herdr + ACP 持有，不能再启动另一个 CLI 接管。".into());
    }
    let cwd = validate_native_cwd(&session.cwd)?;
    let argv = build_native_agent_argv(&session)?;
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("cmd");
        cmd.current_dir(&cwd);
        cmd.args(["/c", "start", "herdr chat", "cmd", "/k"]);
        cmd.args(&argv);
        cmd.spawn()
            .map_err(|e| format!("无法打开终端窗口: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (cwd, argv);
        Err("当前平台暂不支持".to_string())
    }
}

#[tauri::command]
pub async fn herdr_create_project(
    parent_dir: String,
    name: String,
    init_git: Option<bool>,
    create_readme: Option<bool>,
) -> Result<Value, String> {
    // git init + fs work must not block the UI thread.
    tokio::task::spawn_blocking(move || {
        create_project_dir(
            &parent_dir,
            &name,
            init_git.unwrap_or(true),
            create_readme.unwrap_or(true),
        )
    })
    .await
    .map_err(|e| format!("创建项目任务失败: {e}"))?
}

#[tauri::command]
pub fn herdr_ensure_temp_chat_dir(app: AppHandle) -> Result<String, String> {
    let base = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("astrism"));
    let dir = base.join("chat-sessions");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时聊天目录失败: {e}"))?;
    Ok(dir.to_string_lossy().to_string())
}

pub fn validate_project_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("项目名称不能为空".to_string());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("项目名称不能为 . 或 ..".to_string());
    }
    if trimmed.ends_with('.') || trimmed.ends_with(' ') {
        return Err("项目名称不能以点或空格结尾".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err("项目名称包含非法路径字符".to_string());
    }
    Ok(trimmed)
}

pub fn create_project_dir(
    parent_dir: &str,
    name: &str,
    init_git: bool,
    create_readme: bool,
) -> Result<Value, String> {
    let clean_parent = parent_dir.trim();
    if clean_parent.is_empty() {
        return Err("父目录路径不能为空".to_string());
    }
    if !Path::new(clean_parent).is_absolute() {
        return Err("父目录路径必须为绝对路径".to_string());
    }
    let clean_name = validate_project_name(name)?;
    let target = PathBuf::from(clean_parent).join(clean_name);
    if target.exists() {
        return Err(format!("目标目录已存在: {}", target.display()));
    }
    std::fs::create_dir_all(&target).map_err(|e| format!("创建项目目录失败: {e}"))?;

    if create_readme {
        let readme_path = target.join("README.md");
        if let Err(e) = std::fs::write(&readme_path, format!("# {clean_name}\n")) {
            let _ = std::fs::remove_dir_all(&target);
            return Err(format!("写入 README.md 失败: {e}"));
        }
    }

    let mut git_initialized = false;
    let mut git_branch: Option<String> = None;
    if init_git {
        let mut cmd = std::process::Command::new("git");
        cmd.args(["init"]).current_dir(&target);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x08000000);
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                git_initialized = true;
                let mut branch_cmd = std::process::Command::new("git");
                branch_cmd
                    .args(["symbolic-ref", "--short", "HEAD"])
                    .current_dir(&target);
                #[cfg(target_os = "windows")]
                branch_cmd.creation_flags(0x08000000);
                git_branch = branch_cmd
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| Some("main".to_string()));
            }
        }
    }

    Ok(json!({
        "path": target.to_string_lossy(),
        "name": clean_name,
        "git_initialized": git_initialized,
        "git_branch": git_branch,
    }))
}

#[cfg(target_os = "windows")]
pub fn pick_folder_windows(default_dir: Option<String>, title: &'static str) -> Result<Option<String>, String> {
    pick_path_windows(default_dir, title, true)
}

#[tauri::command]
pub async fn agent_adapter_pick() -> Result<Option<String>, String> {
    #[cfg(windows)]
    {
        let path = tokio::task::spawn_blocking(|| pick_path_windows(None, "选择本机 ACP 服务", false))
            .await.map_err(|e| e.to_string())??;
        if path.as_ref().is_some_and(|p| !Path::new(p).extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))) {
            return Err("请选择 ACP 服务的 .exe 程序。需要脚本或参数时，请让目标 Agent 编写插件。".into());
        }
        Ok(path)
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[cfg(windows)]
pub fn pick_path_windows(default_dir: Option<String>, title: &'static str, folder: bool) -> Result<Option<String>, String> {
    use windows::{
        core::{HSTRING, PWSTR},
        Win32::{
            Foundation::ERROR_CANCELLED,
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            },
            UI::Shell::{
                FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FOS_FILEMUSTEXIST, SIGDN_FILESYSPATH,
            },
        },
    };

    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(|e| format!("初始化系统文件选择器失败: {e}"))?;

        let result = (|| -> Result<Option<String>, String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("打开系统文件夹对话框失败: {e}"))?;

            let opts = dialog
                .GetOptions()
                .map_err(|e| format!("读取对话框选项失败: {e}"))?;
            dialog
                .SetOptions(opts | (if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST }) | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
                .map_err(|e| format!("设置文件夹选择模式失败: {e}"))?;
            dialog
                .SetTitle(&HSTRING::from(title))
                .ok();

            if let Some(dir) = default_dir.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if Path::new(dir).exists() {
                    if let Ok(item) =
                        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
                    {
                        let _ = dialog.SetFolder(&item);
                    }
                }
            }

            match dialog.Show(None) {
                Ok(()) => {}
                Err(err) if err.code() == ERROR_CANCELLED.into() => return Ok(None),
                Err(err) => return Err(format!("文件夹选择失败: {err}")),
            }

            let item = dialog
                .GetResult()
                .map_err(|e| format!("获取选中目录失败: {e}"))?;
            let pwstr: PWSTR = item
                .GetDisplayName(SIGDN_FILESYSPATH)
                .map_err(|e| format!("读取目录路径失败: {e}"))?;
            let path = pwstr
                .to_string()
                .map_err(|e| format!("解析目录路径失败: {e}"))?;
            CoTaskMemFree(Some(pwstr.0 as *const _));
            Ok(Some(path))
        })();

        CoUninitialize();
        result
    })
    .join()
    .map_err(|_| "文件选择器线程异常退出".to_string())?
}

#[tauri::command]
pub async fn hub_pick_folder(default_dir: Option<String>) -> Result<Option<String>, String> {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(move || pick_folder_windows(default_dir, "选择项目父目录"))
            .await
            .map_err(|e| format!("执行文件选择器失败: {e}"))?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = default_dir;
        Ok(None)
    }
}

