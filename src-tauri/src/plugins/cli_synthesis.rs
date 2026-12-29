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
        _ => Err("请选择 Magpie、Qoder CLI 或 CodeBuddy CLI".into()),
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
    format!("{provider} · {}", if model.trim().is_empty() {"CLI 默认模型"} else {model})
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
    if !matches!(provider, "qoder" | "codebuddy") { return Err("不支持的 CLI 提供方".into()); }
    let missing = || format!("未找到 {provider} 原生 CLI，请安装并登录，或配置其可执行文件的绝对路径");
    if !configured.is_empty() { return executable(Path::new(configured)).ok_or_else(missing); }
    let name = if cfg!(windows) { format!("{provider}.exe") } else { provider.into() };
    std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .find_map(|dir| executable(&dir.join(&name))).ok_or_else(missing)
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

pub async fn synthesize(provider: &str, configured: &str, model: &str, messages: Vec<Value>) -> Result<String,String> {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_and_cli_args_keep_task_text_out_of_argv() {
        {
            let a = args("", Path::new("empty.json"));
            assert!(a.windows(2).any(|w| w[0] == "--tools" && w[1].is_empty()));
            assert!(a.iter().any(|x| x == "--strict-mcp-config"));
            assert!(a.iter().any(|x| x == "--no-session-persistence"));
            assert!(!a.iter().any(|x| x == "--model" || x == "--dangerously-skip-permissions"));
        }
        assert_eq!(extract_result(br#"{"type":"result","subtype":"success","result":"{}","is_error":false}"#).unwrap(), "{}");
        assert!(extract_result(br#"{"type":"result","is_error":true,"result":"sensitive"}"#).is_err());
        assert!(extract_result(b"not JSON").is_err());
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_receives_stdin_in_empty_working_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("fake-cli");
        std::fs::write(&cli, r#"#!/bin/sh
[ -f mcp.json ] && [ ! -e .git ] || exit 1
[ "$1" = "--print" ] || exit 2
[ "$4" = "--tools" ] && [ -z "$5" ] || exit 3
[ "$6" = "--strict-mcp-config" ] || exit 4
body=$(cat)
[ "$body" = '[user]
fixture' ] || exit 5
printf '%s' '{"type":"result","result":"{}","is_error":false}'
"#).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let reply = synthesize("qoder", cli.to_str().unwrap(), "", vec![serde_json::json!({"role":"user","content":"fixture"})]).await.unwrap();
        assert_eq!(reply, "{}");
    }
}
