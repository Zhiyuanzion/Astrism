//! Optional official CLI inference for text-only plugin synthesis. A selected
//! provider uses its own installed executable and login, never a proxy.
use serde_json::Value;
use std::{path::{Path, PathBuf}, process::Stdio, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const DEFAULT_PROVIDER: &str = "magpie";
const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;

pub fn normalize_provider(value: &Value) -> Result<String,String> {
    match value.as_str() {
        Some(s @ ("magpie" | "qoder" | "codebuddy")) => Ok(s.into()),
        _ => Err("请选择 Astrism 模型网关、Qoder CN CLI 或 CodeBuddy CLI".into()),
    }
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

fn args(model: &str, mcp: &Path) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut a: Vec<OsString> = [
        "--print", "--output-format", "json", "--tools", "",
        "--strict-mcp-config", "--mcp-config",
    ].into_iter().map(OsString::from).collect();
    a.push(mcp.as_os_str().to_owned());
    a.extend(["--no-session-persistence", "--permission-mode", "default",
        "--settings", r#"{"disableAllHooks":true}"#, "--setting-sources", "user"].into_iter().map(OsString::from));
    if !model.is_empty() {
        a.extend([OsString::from("--model"), OsString::from(model)]);
    }
    // No shell or prompt argument. The only request body is stdin.
    a
}
fn extract_result(bytes: &[u8]) -> Result<String,String> {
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
    Ok(reply.to_owned())
}

pub async fn synthesize(state: &crate::models::AppState, provider: &str, configured: &str, model: &str, messages: Vec<Value>) -> Result<String,String> {
    let program = resolve(provider, configured)?;
    let temp = tempfile::tempdir().map_err(|_| "无法创建 CLI 临时目录")?;
    let mcp = temp.path().join("mcp.json");
    std::fs::write(&mcp, br#"{"mcpServers":{}}"#).map_err(|_| "无法创建 CLI 空 MCP 配置")?;
    let prompt = messages.iter().map(|m| format!("[{}]\n{}",
        m["role"].as_str().unwrap_or("user"), m["content"].as_str().unwrap_or_default()))
        .collect::<Vec<_>>().join("\n\n");
    let settings_args = args(model, &mcp);
    let mut command = tokio::process::Command::new(program);
    command.args(settings_args).current_dir(temp.path()).kill_on_drop(true)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    if provider == "codebuddy" {
        // CodeBuddy's official function-hook opt-out, in addition to disabling
        // configured hooks. Keep the normal account environment untouched.
        command.env("CBC_ENABLE_FUNCTION_HOOKS", "0");
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command.spawn().map_err(|_| "无法启动官方 CLI，请检查安装")?;
    let usage = super::gateway::external_usage::ExternalTurn::start(state, provider, "", Some(model));
    let result = async {
    let mut stdin = child.stdin.take().ok_or("CLI 输入不可用")?;
    let mut stdout = child.stdout.take().ok_or("CLI 输出不可用")?.take((OUTPUT_LIMIT + 1) as u64);
    let exchange = async {
        let write = async { stdin.write_all(prompt.as_bytes()).await.map_err(|_| "CLI 未接收输入")?;
            stdin.shutdown().await.map_err(|_| "CLI 输入关闭失败")?; drop(stdin); Ok::<_, &str>(()) };
        let read = async { let mut output = Vec::new();
            stdout.read_to_end(&mut output).await.map_err(|_| "CLI 输出读取失败")?;
            if output.len() > OUTPUT_LIMIT { return Err("CLI 输出过大"); }
            Ok::<_, &str>(output) };
        let ((), output) = tokio::try_join!(write, read)?;
        let status = child.wait().await.map_err(|_| "CLI 进程异常退出")?;
        if !status.success() { return Err("CLI 执行失败，请在官方客户端检查登录和模型"); }
        Ok::<_, &str>(output)
    };
    let output = tokio::time::timeout(Duration::from_secs(180), exchange).await
        .map_err(|_| "CLI 合成超时")??;
    extract_result(&output)
    }.await;
    let empty = Value::Null;
    usage.finish(result.as_ref().map(|_| &empty).map_err(String::as_str));
    result
}
