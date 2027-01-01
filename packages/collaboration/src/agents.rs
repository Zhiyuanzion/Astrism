//! Labels and selection use live adapter metadata. The host resolves the
//! active adapter again at execution and owns the session and permissions.
use astrism_runtime::host;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock, RwLock};

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Agent {
    pub agent_type: String,
    pub plugin_id: Option<String>,
    pub name: String,
    pub enabled: bool,
    pub available: bool,
    pub custom: bool,
    pub capabilities: Value,
    pub transport: Option<String>,
}

fn normalized(raw: &str) -> String {
    raw.trim().trim_start_matches("custom:").trim().to_lowercase()
}

impl Agent {
    pub fn key(&self) -> &str {
        self.capabilities["agent_key"].as_str().unwrap_or(&self.agent_type)
    }

    pub fn label(&self) -> &str {
        self.capabilities["display_name"].as_str().unwrap_or(&self.name)
    }

    fn matches(&self, key: &str) -> bool {
        let c = &self.capabilities;
        [self.key(), &self.agent_type, &self.name, self.label()].iter().any(|s| normalized(s) == key)
            || ["galaxia_agent_type", "dispatch_key", "magpie_id", "full_name"]
                .iter().filter_map(|field| c[*field].as_str()).any(|s| normalized(s) == key)
            || c["aliases"].as_array().into_iter().flatten().filter_map(Value::as_str)
                .any(|s| normalized(s) == key)
    }
}

#[derive(Clone, Default)]
pub struct Catalog(pub Vec<Agent>);

static CURRENT: LazyLock<RwLock<Arc<Catalog>>> = LazyLock::new(Default::default);

impl Catalog {
    pub async fn load() -> Result<Arc<Self>, String> {
        let rows = host("agent.list", json!({})).await?;
        let agents: Vec<Agent> = serde_json::from_value(rows).map_err(|e| e.to_string())?;
        let catalog = Arc::new(Self(agents));
        *CURRENT.write().unwrap() = catalog.clone();
        Ok(catalog)
    }

    pub fn find(&self, raw: &str) -> Option<&Agent> {
        let key = normalized(raw);
        if key.is_empty() { return None; }
        if let Some(exact) = self.0.iter().find(|a| normalized(a.key()) == key) {
            return Some(exact);
        }
        if let Some(alias) = self.0.iter().find(|a| a.matches(&key)) { return Some(alias); }
        let mut matches = self.0.iter().filter(|a| a.custom && a.name.to_lowercase().contains(&key));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub fn enabled(&self) -> impl Iterator<Item=&Agent> {
        self.0.iter().filter(|a| a.enabled)
    }

    pub fn checked(&self, raw: &str) -> Result<&Agent, String> {
        let a = self.find(raw).ok_or_else(|| format!("未知或不支持的 Agent：{raw}"))?;
        if !a.enabled {
            return Err(format!("插件 {} 已停用，请在插件面板启用", a.plugin_id.as_deref().unwrap_or(a.key())));
        }
        if a.transport.as_deref() == Some("builtin") && !a.available {
            return Err(format!("{} 需要配置模型网关", a.label()));
        }
        Ok(a)
    }
}

// A snapshot for synchronous mention and display-name formatting only.
pub fn current() -> Arc<Catalog> {
    CURRENT.read().unwrap().clone()
}

pub fn canonical_agent(raw: &str) -> String {
    current().find(raw).map(|a| a.key().to_string()).unwrap_or_else(|| normalized(raw))
}

pub fn agent_name(raw: &str) -> String {
    current().find(raw).map(|a| a.capabilities["galaxia_agent_type"].as_str()
        .unwrap_or(&a.agent_type).to_string()).unwrap_or_else(|| raw.trim().to_string())
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AgentTurn {
    pub reply: String,
    pub actual_model: Option<String>,
    pub actual_thinking: Option<String>,
    pub agent_session_id: Option<String>,
}

pub async fn invoke(params: Value) -> Result<AgentTurn, String> {
    serde_json::from_value(host("agent.turn", params).await?).map_err(|e| e.to_string())
}

/// The synthetic key coordinates concurrent work. Only adapters that accept a
/// caller-chosen session ID should receive it as a resume token.
pub async fn turn(caller:&str, agent:&str, cwd:Option<&str>, key:&str,
    model:Option<&str>, thinking:Option<&str>, prompt:&str) -> Result<AgentTurn,String> {
    turn_with_events(caller, agent, cwd, key, model, thinking, prompt, |_| {}).await
}

pub async fn turn_with_events(caller:&str, agent:&str, cwd:Option<&str>, key:&str,
    model:Option<&str>, thinking:Option<&str>, prompt:&str, on_event: impl FnMut(Value)) -> Result<AgentTurn,String> {
    use std::collections::HashMap;
    use tokio::sync::Mutex;
    use std::sync::Weak;
    static LOCKS: LazyLock<Mutex<HashMap<String, Weak<Mutex<()>>>>> = LazyLock::new(Default::default);
    if prompt.trim().is_empty() { return Err("Agent 指令不能为空".into()); }
    let _guard=super::keyed_lock(&LOCKS, key.into()).await.lock_owned().await;
    let catalog=Catalog::load().await?;
    let row=catalog.checked(agent)?;
    let synthetic=["swarm-", "nexus-", "sched-", "hub-"].iter().any(|p| key.starts_with(p));
    let resume=(!key.trim().is_empty() && (!synthetic || row.capabilities["accepts_session_id"] == true)).then_some(key);
    let limit=if caller=="swarm" {"collaboration"} else {"background"};
    let value = astrism_runtime::host_stream("agent.turn",json!({
        "agent":agent,"caller":caller,"cwd":cwd,"agentSessionId":resume,
        "model":model,"thinking":thinking,"prompt":prompt,"ephemeral":false,
        "limit":limit,"subagentExtension":true,
    }),on_event).await?;
    serde_json::from_value(value).map_err(|e|e.to_string())
}
