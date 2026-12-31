//! Create a stored, independent Codex conversation without starting a turn.
//! Do not reuse the regular approval protocol: it intentionally sends a prompt
//! as soon as its thread starts, while a fork only needs two RPC responses.
use super::*;

async fn exchange(
    parent: &str,
    output: impl AsyncRead + Unpin,
    mut input: impl AsyncWrite + Unpin,
) -> Result<String, String> {
    let mut output = BufReader::new(output).lines();
    send(&mut input, &codex::initialize()).await?;
    let mut expected = 1;
    while let Some(line) = output.next_line().await.map_err(|e| e.to_string())? {
        let packet: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if packet.get("method").is_some() {
            if packet.get("id").is_some() {
                return Err("创建分支时收到意外的交互请求，已停止。".into());
            }
            continue;
        }
        if packet["id"] != expected {
            return Err("Codex 分支响应编号不匹配".into());
        }
        if !packet["error"].is_null() {
            return Err(format!(
                "Codex：{}",
                packet["error"]["message"]
                    .as_str()
                    .unwrap_or("无法创建分支")
            ));
        }
        if expected == 1 {
            if !packet["result"].is_object() {
                return Err("Codex 初始化失败".into());
            }
            send(&mut input, &json!({"method":"initialized","params":{}})).await?;
            send(
                &mut input,
                &json!({"id":2,"method":"thread/fork","params":{
                    "threadId":parent, "excludeTurns":true
                }}),
            )
            .await?;
            expected = 2;
            continue;
        }
        let thread = &packet["result"]["thread"];
        let id = thread["id"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && *s != parent)
            .ok_or("Codex 没有返回独立的分支编号")?;
        if thread["forkedFromId"].as_str().is_some_and(|p| p != parent) {
            return Err("Codex 返回了另一会话的分支".into());
        }
        return Ok(id.into());
    }
    Err("创建分支时 Codex 连接中断".into())
}

pub(super) async fn run(command: &mut Command, parent: &str) -> Result<String, String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("无法启动 Codex：{e}"))?;
    let output = child.stdout.take().ok_or("无法读取 Codex 输出")?;
    let input = child.stdin.take().ok_or("无法写入 Codex 输入")?;
    let result =
        tokio::time::timeout(Duration::from_secs(30), exchange(parent, output, input)).await;
    if tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    result.map_err(|_| "等待 Codex 创建分支超时，请先刷新列表查看结果".to_string())?
}

pub(in crate::commands) async fn from_session(source: &AgentChatSession) -> Result<String, String> {
    if !crate::commands::agents::adapter_for(&source.agent).supports_native_fork() {
        return Err("此代理不支持原生分支".into());
    }
    let parent = resume_id(source).ok_or("此对话还没有 Codex 线程编号")?;
    let mut command = local_command(source)?;
    command.args(["app-server", "--stdio"]);
    run(&mut command, parent).await
}
