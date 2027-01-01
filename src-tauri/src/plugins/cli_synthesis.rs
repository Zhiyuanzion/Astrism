//! Optional official CLI inference for text-only plugin synthesis. A selected
//! provider uses its own installed executable and login, never a proxy.
use serde_json::Value;
use std::{path::{Path, PathBuf}, process::Stdio};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DEFAULT_PROVIDER: &str = "magpie";
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::Mutex as AsyncMutex;

static SESSION_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn scope_dir(config: &Path, provider: &str, configured: &str, scope: &str) -> PathBuf {
    let key: String = Sha256::digest(serde_json::to_vec(&(provider, configured, scope)).unwrap_or_default())
        .iter().map(|b| format!("{b:02x}")).collect();
    config.parent().unwrap_or_else(|| Path::new(".")).join("synthesis_sessions").join(key)
}

pub fn normalize_provider(value: &Value) -> Result<String,String> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
        .map(str::to_owned).ok_or_else(|| "请选择模型网关或已配置的 Agent".into())
}
pub fn parse_text(value: &Value, max: usize) -> Result<String,String> {
    let s = value.as_str().ok_or("CLI 配置必须是文本")?.trim();
    if s.len() > max || s.chars().any(char::is_control) {
        return Err("CLI 配置无效或过长".into());
    }
    Ok(s.into())
}

pub fn model_label(provider: &str, model: &str) -> String {
    let label = match provider { "qoder" => "Qoder CN CLI", "codebuddy" => "CodeBuddy CLI", _ => provider };
    format!("{label} · {}", if model.trim().is_empty() {"CLI 默认模型"} else {model})
}

fn executable(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() || !path.is_file() { return None; }
    let path = path.canonicalize().ok()?;
    // Native executable on Windows; never route arbitrary arguments through a
    // batch shim/cmd. Both official clients offer standalone binaries.
    #[cfg(windows)]
    if !path.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata().ok()?.permissions().mode() & 0o111 == 0 { return None; }
    }
    Some(path)
}
fn resolve(provider: &str, configured: &str) -> Result<PathBuf,String> {
    let (label, names): (&str, &[&str]) = match provider {
        // The CN runtime and its documented command alias. Do not silently
        // launch the international client with a different account.
        "qoder" => ("Qoder CN CLI", &["qoderclicn", "qodercn"]),
        "codebuddy" => ("CodeBuddy CLI", &["codebuddy"]),
        _ => return Err("不支持的 CLI 提供方".into()),
    };
    let missing = || format!("未找到 {label}，请安装并登录，或配置其可执行文件的绝对路径");
    if !configured.is_empty() { return executable(Path::new(configured)).ok_or_else(missing); }
    if provider == "qoder" {
        if let Some(path) = std::env::var_os("QODERCN_PATH") {
            if !path.is_empty() { return executable(Path::new(&path)).ok_or_else(missing); }
        }
    }
    let dirs = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>());
    dirs.flat_map(|dir| names.iter().map(move |name| {
        let name = if cfg!(windows) { format!("{name}.exe") } else { (*name).to_owned() };
        dir.join(name)
    })).find_map(|path| executable(&path)).ok_or_else(missing)
}

fn args(model: &str, mcp: &Path, session: Option<&str>) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut a: Vec<OsString> = [
        "--print", "--output-format", "json", "--tools", "",
        "--strict-mcp-config", "--mcp-config",
    ].into_iter().map(OsString::from).collect();
    a.push(mcp.as_os_str().to_owned());
    a.extend(["--permission-mode", "default",
        "--settings", r#"{"disableAllHooks":true}"#, "--setting-sources", "user"].into_iter().map(OsString::from));
    if !model.is_empty() {
        a.extend([OsString::from("--model"), OsString::from(model)]);
    }
    if let Some(session) = session {
        a.extend([OsString::from("--resume"), OsString::from(session)]);
    }
    // No shell or prompt argument. The only request body is stdin.
    a
}
fn extract_result(bytes: &[u8]) -> Result<(String, Option<String>),String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| "CLI 未返回有效 JSON 结果".to_owned())?;
    // Do not echo stdout/stderr or parsing diagnostics, as those can contain
    // the prompt, original memory records, provider tokens or secrets.
    if v["is_error"].as_bool() == Some(true)
        || v.get("error").is_some_and(|e| !e.is_null() && e.as_bool() != Some(false))
        || v["subtype"].as_str().is_some_and(|s| s.starts_with("error"))
        || v["type"].as_str().is_some_and(|s| s != "result") {
        return Err("CLI 报告执行失败，请在官方客户端检查登录、模型与权限".into());
    }
    let reply = v["result"].as_str().filter(|s| !s.trim().is_empty()).ok_or("CLI 未返回文本结果")?;
    Ok((reply.to_owned(), v["session_id"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)))
}

pub async fn synthesize(state: &crate::models::AppState, provider: &str, configured: &str, model: &str, scope: &str, messages: Vec<Value>) -> Result<String,String> {
    let dir = scope_dir(&state.config_path, provider, configured, scope);
    let lock = SESSION_LOCKS.lock().map_err(|e| e.to_string())?
        .entry(dir.clone()).or_insert_with(|| Arc::new(AsyncMutex::new(()))).clone();
    let _guard = lock.lock().await;
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建合成会话目录: {e}"))?;
    let id_path = dir.join("session-id");
    let session = std::fs::read_to_string(&id_path).ok().filter(|s| !s.trim().is_empty());
    let work_dir = dir.to_string_lossy();
    let mcp = dir.join("mcp.json");
    std::fs::write(&mcp, br#"{"mcpServers":{}}"#).map_err(|_| "无法创建 CLI 空 MCP 配置")?;
    let prompt = messages.iter().map(|m| format!("[{}]\n{}",
        m["role"].as_str().unwrap_or("user"), m["content"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>().join("\n\n");
    if !matches!(provider, "qoder" | "codebuddy") && configured.trim().is_empty() {
        // Existing installed/custom adapter handles its actual protocol and session continuation.
        let turn = Box::pin(crate::commands::agent_engine::invoke_headless(
            state, crate::commands::agent_engine::HeadlessInvokeRequest {
                caller: "background", agent: provider, cwd: Some(&work_dir),
                agent_session_id: session.as_deref(), model: (!model.trim().is_empty()).then_some(model),
                thinking: None, permission_mode: None, ephemeral: false, prompt: &prompt,
                limit: crate::commands::herdr::TurnLimit::Collaboration, subagent_ext_path: None,
            },
        )).await?;
        if let Some(id) = turn.agent_session_id {
            std::fs::write(&id_path, id).map_err(|e| e.to_string())?;
        }
        return Ok(turn.reply);
    }
    let mut prompt=prompt;
    let transform=super::request_filter::external(state,&mut prompt,&mut None,&mut None,None).await?;
    let program = if matches!(provider, "qoder" | "codebuddy") {
        resolve(provider, configured)?
    } else {
        // Explicit executable must support the print/JSON protocol; arbitrary
        // other protocols should use an existing Astrism custom Agent adapter.
        executable(Path::new(configured)).ok_or("无法找到配置的 CLI 可执行文件")?
    };
    let settings_args = args(model, &mcp, session.as_deref());
    let mut command = tokio::process::Command::new(program);
    command.args(settings_args).current_dir(&dir).kill_on_drop(true)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if provider == "codebuddy" {
        // CodeBuddy's official function-hook opt-out, in addition to disabling
        // configured hooks. Keep the normal account environment untouched.
        command.env("CBC_ENABLE_FUNCTION_HOOKS", "0");
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command.spawn().map_err(|_| "无法启动官方 CLI，请检查安装")?;
    let usage = super::gateway::external_usage::ExternalTurn::start(state, provider, session.as_deref().unwrap_or(""), Some(model));
    let result = async {
    let mut stdin = child.stdin.take().ok_or("CLI 输入不可用")?;
    let mut stdout = child.stdout.take().ok_or("CLI 输出不可用")?;
    let exchange = async {
        let write = async { stdin.write_all(prompt.as_bytes()).await.map_err(|_| "CLI 未接收输入")?;
            stdin.shutdown().await.map_err(|_| "CLI 输入关闭失败")?; drop(stdin); Ok::<_, &str>(()) };
        let read = async { let mut output = Vec::new();
            stdout.read_to_end(&mut output).await.map_err(|_| "CLI 输出读取失败")?;
            Ok::<_, &str>(output) };
        let ((), output) = tokio::try_join!(write, read)?;
        let status = child.wait().await.map_err(|_| "CLI 进程异常退出")?;
        if !status.success() { return Err("CLI 执行失败，请在官方客户端检查登录和模型"); }
        Ok::<_, &str>(output)
    };
    let output = exchange.await?;
    let (reply, id) = extract_result(&output)?;
    if let Some(id) = id { std::fs::write(&id_path, id).map_err(|e| e.to_string())?; }
    if let Some(t)=transform {t.restore(&reply).await} else {Ok::<_, String>(reply)}
    }.await;
    let empty = Value::Null;
    usage.finish(result.as_ref().map(|_| &empty).map_err(String::as_str));
    result
}
