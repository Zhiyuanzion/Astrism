//! Opt-in, local Agent lifecycle notifications. No prompt, tool arguments or credentials.
use crate::{commands::herdr::AgentChatSession, models::now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use tokio::sync::mpsc;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    enabled: bool,
    program: String,
    #[serde(default)]
    args: Vec<String>,
}
type Rules = BTreeMap<String, Rule>;
const EVENTS: [&str; 5] = [
    "SessionStart",
    "TurnStart",
    "ToolCall",
    "TurnEnd",
    "SessionEnd",
];
fn validate(rules: &Rules) -> Result<(), String> {
    for (event, rule) in rules {
        if !EVENTS.contains(&event.as_str()) {
            return Err("未知 Hook 事件".into());
        }
        if rule.enabled {
            let path = Path::new(&rule.program);
            if !path.is_absolute() || !path.is_file() {
                return Err(format!("{event} 需要可执行程序的完整路径"));
            }
            #[cfg(windows)]
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Err(format!("{event} 请选择 .exe 程序，脚本请使用解释器执行"));
            }
        }
    }
    Ok(())
}

struct Job {
    rule: Rule,
    payload: Value,
}
#[derive(Default)]
struct Registry {
    rules: Rules,
    recent: VecDeque<Value>,
    dropped: u64,
    error: Option<String>,
}
pub struct Hooks {
    path: PathBuf,
    registry: Arc<Mutex<Registry>>,
    tx: mpsc::Sender<Job>,
}
async fn execute(job: &Job) -> String {
    let mut cmd = tokio::process::Command::new(&job.rule.program);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    // Never interpolate event data into a command or run in the agent's checkout.
    cmd.args(&job.rule.args)
        .env("ASTRISM_HOOK_EVENT", job.payload.to_string())
        .env_remove("ASTRISM_MCP_TOKEN")
        .env_remove("ASTRISM_MCP_URL")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(parent) = Path::new(&job.rule.program).parent() {
        cmd.current_dir(parent);
    }
    match tokio::time::timeout(Duration::from_secs(10), cmd.status()).await {
        Ok(Ok(status)) if status.success() => "成功".into(),
        Ok(Ok(status)) => format!("退出码 {}", status.code().unwrap_or(-1)),
        Ok(Err(_)) => "启动失败".into(),
        Err(_) => "超时".into(),
    }
}
impl Hooks {
    pub fn new(path: PathBuf) -> Self {
        let mut data = Registry::default();
        if path.exists() {
            match std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
                Some(rules) => {
                    data.error = validate(&rules).err();
                    data.rules = rules;
                }
                None => data.error = Some("无法读取本地 Hook 配置".into()),
            }
        }
        let registry = Arc::new(Mutex::new(data));
        let shared = registry.clone();
        let (tx, mut rx) = mpsc::channel::<Job>(64);
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                let event = job.payload["event"].as_str().unwrap_or_default();
                if shared.lock().unwrap().rules.get(event) != Some(&job.rule) {
                    continue;
                }
                let status = execute(&job).await;
                let mut reg = shared.lock().unwrap();
                reg.recent
                    .push_front(json!({"event":event,"time":now_ms(),"status":status}));
                reg.recent.truncate(20);
            }
        });
        Self { path, registry, tx }
    }
    fn fire(&self, event: &str, sid: &str, agent: &str, cwd: &str, tool: &str, result: &str) {
        let mut reg = self.registry.lock().unwrap();
        if reg.error.is_some() {
            return;
        }
        let Some(rule) = reg.rules.get(event).filter(|r| r.enabled).cloned() else {
            return;
        };
        let payload = json!({"event":event,"session_id":sid,"agent":agent,"cwd":cwd,"tool":tool,"result":result,"timestamp_ms":now_ms()});
        if self.tx.try_send(Job { rule, payload }).is_err() {
            reg.dropped += 1
        }
    }
}
#[tauri::command]
pub fn hub_agent_hooks(hooks: State<'_, Hooks>, rules: Option<Rules>) -> Result<Value, String> {
    let mut reg = hooks.registry.lock().unwrap();
    if let Some(rules) = rules {
        validate(&rules)?;
        let bytes = serde_json::to_vec_pretty(&rules).map_err(|e| e.to_string())?;
        crate::commands::write_atomic(&hooks.path, &bytes).map_err(|e| e.to_string())?;
        reg.rules = rules;
        reg.error = None;
    }
    Ok(json!({"rules":reg.rules,"recent":reg.recent,"dropped":reg.dropped,"error":reg.error}))
}

pub fn session_event(app: &AppHandle, s: &AgentChatSession, created: bool) {
    app.state::<Hooks>().fire(
        if created {
            "SessionStart"
        } else {
            "SessionEnd"
        },
        &s.id,
        &s.agent,
        &s.cwd,
        "",
        "",
    );
}

pub fn tool(app: &AppHandle, session: &AgentChatSession, name: &str) {
    // Native clients may also report a Bridge invocation. The server emits it once.
    if name.starts_with("mcp__astrism__") || crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        return;
    }
    app.state::<Hooks>().fire(
        "ToolCall",
        &session.id,
        &session.agent,
        &session.cwd,
        name,
        "",
    );
}
pub fn bridge_tool(app: &AppHandle, sid: &str, name: &str) {
    if crate::mcp_bridge::TOOL_NAMES.contains(&name) {
        app.state::<Hooks>()
            .fire("ToolCall", sid, "mcp", "", name, "");
    }
}
pub struct Run<'a> {
    app: &'a AppHandle,
    session: &'a AgentChatSession,
    pub outcome: &'static str,
}
impl<'a> Run<'a> {
    pub fn begin(app: &'a AppHandle, session: &'a AgentChatSession) -> Self {
        app.state::<Hooks>().fire(
            "TurnStart",
            &session.id,
            &session.agent,
            &session.cwd,
            "",
            "",
        );
        Self {
            app,
            session,
            outcome: "cancelled",
        }
    }
}
impl Drop for Run<'_> {
    fn drop(&mut self) {
        let s = self.session;
        self.app
            .state::<Hooks>()
            .fire("TurnEnd", &s.id, &s.agent, &s.cwd, "", self.outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn runs_only_enabled_events_in_order() {
        let path = std::env::temp_dir().join(format!(
            "astrism-hooks-{}-{}.json",
            std::process::id(),
            now_ms()
        ));
        let hooks = Hooks::new(path);
        #[cfg(windows)]
        let (program, args) = (
            format!(
                r"{}\System32\WindowsPowerShell\v1.0\powershell.exe",
                std::env::var("SystemRoot").unwrap()
            ),
            vec![
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "if (($env:ASTRISM_HOOK_EVENT | ConvertFrom-Json).agent -ne 'fixture') {exit 2}",
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "/bin/sh".to_string(),
            vec!["-c", "test -n \"$ASTRISM_HOOK_EVENT\""],
        );
        let rule = Rule {
            enabled: true,
            program,
            args: args.into_iter().map(str::to_owned).collect(),
        };
        for key in ["SessionStart", "ToolCall", "SessionEnd"] {
            hooks
                .registry
                .lock()
                .unwrap()
                .rules
                .insert(key.into(), rule.clone());
        }
        validate(&hooks.registry.lock().unwrap().rules).unwrap();
        for event in EVENTS {
            hooks.fire(event, "test", "fixture", "", "", "");
        }
        tokio::time::timeout(Duration::from_secs(23), async {
            while hooks.registry.lock().unwrap().recent.len() < 3 {
                tokio::time::sleep(Duration::from_millis(40)).await
            }
        })
        .await
        .unwrap();
        let reg = hooks.registry.lock().unwrap();
        assert_eq!(reg.recent[0]["event"], "SessionEnd");
        assert_eq!(reg.recent[1]["event"], "ToolCall");
        assert_eq!(reg.recent[2]["event"], "SessionStart");
        assert!(reg.recent.iter().all(|r| r["status"] == "成功"));
    }
}
