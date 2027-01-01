mod library;
mod limit;
mod models;
mod quotas;
use astrism_runtime::{host, Reply};
use models::*;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::RwLock;
#[derive(Clone)]
struct Config {
    magpie_url: String,
    magpie_token: String,
    magpie_cli_path: String,
    magpie_config_dir: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            magpie_url: "http://127.0.0.1:3425".into(),
            magpie_token: "magpie".into(),
            magpie_cli_path: String::new(),
            magpie_config_dir: String::new(),
        }
    }
}
impl Config {
    fn apply(&mut self, p: &Value) -> Result<(), String> {
        if let Some(url) = p["url"].as_str() {
            let u = url.trim().trim_end_matches('/');
            let parsed = reqwest::Url::parse(u).map_err(|_| "无效的 Magpie 网关地址")?;
            if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                return Err("Magpie 地址需要 HTTP 或 HTTPS".into());
            }
            if u != self.magpie_url {
                self.magpie_token.clear();
            }
            self.magpie_url = u.into();
        }
        for (key, slot) in [
            ("token", &mut self.magpie_token),
            ("cliPath", &mut self.magpie_cli_path),
            ("configDir", &mut self.magpie_config_dir),
        ] {
            if let Some(value) = p[key].as_str() {
                *slot = value.to_owned();
            }
        }
        Ok(())
    }
    fn endpoint(&self) -> Value {
        json!({"url":format!("{}/v1",self.magpie_url.trim_end_matches('/')),"token":self.magpie_token,"id":"magpie","name":"Magpie","modelPrefix":"magpie:"})
    }
}
struct State {
    cfg: Config,
    http: reqwest::Client,
    desktop: bool,
}
static STATE: OnceLock<State> = OnceLock::new();
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut t = tempfile::NamedTempFile::new_in(parent)?;
    t.write_all(data)?;
    t.as_file().sync_all()?;
    t.persist(path)?;
    Ok(())
}
async fn get_magpie_json(http: &reqwest::Client, url: &str, token: Option<&str>) -> Reply {
    let mut req = http.get(url);
    if let Some(tok) = token.filter(|s| !s.is_empty()) {
        req = req.bearer_auth(tok);
    }
    req.send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|err| err.without_url().to_string())?
        .json()
        .await
        .map_err(|err| err.without_url().to_string())
}
async fn agent_catalog() -> Result<Vec<library::ManagedAgentInfo>, String> {
    let v = host("agent.list", json!({})).await?;
    Ok(v.as_array()
        .ok_or("无法读取 Agent 列表")?
        .iter()
        .filter_map(|a| {
            let panel_key = a["agent_type"].as_str()?;
            let id = a.pointer("/capabilities/magpie_id")?.as_str()?;
            if panel_key == "native" || a["transport"] == "builtin" {
                return None;
            }
            Some(library::ManagedAgentInfo {
                panel_key: panel_key.into(),
                magpie_id: id.into(),
                label: a["name"].as_str().unwrap_or(panel_key).into(),
                enabled: a["enabled"].as_bool().unwrap_or(false),
            })
        })
        .collect())
}
async fn agy_binary() -> String {
    host("agent.list", json!({}))
        .await
        .ok()
        .and_then(|v| {
            v.as_array()?.iter().find(|a| {
                a["agent_type"] == "agy"
                    || a.pointer("/capabilities/magpie_id").and_then(Value::as_str)
                        == Some("antigravity")
            })?["executable"]
                .as_str()
                .map(str::to_string)
        })
        .unwrap_or_else(|| "agy".into())
}
async fn sync_builtin_skills(cfg: &Config) -> Result<(), String> {
    let skills = host("skills.bundled", json!({})).await?;
    let agents = agent_catalog().await?;
    library::CATALOG
        .scope(agents, async {
            for s in skills.as_array().ok_or("无效的内置技能列表")? {
                let (Some(name), Some(md)) = (s["name"].as_str(), s["markdown"].as_str()) else {
                    continue;
                };
                library::register_builtin_skill(cfg, name, md).await?;
            }
            Ok(())
        })
        .await
}
#[tokio::main]
async fn main() {
    astrism_runtime::run(handle).await
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        let mut cfg = Config::default();
        cfg.apply(&r["settings"])?;
        STATE
            .set(State {
                cfg,
                http: reqwest::Client::new(),
                desktop: r["desktop"].as_bool().unwrap_or(false),
            })
            .map_err(|_| "重复初始化")?;
        return Ok(Value::Null);
    }
    let st = STATE.get().ok_or("Magpie 未初始化")?;
    let mut cfg = st.cfg.clone();
    let p = &r["params"];
    match method.as_str() {
        "activate" => {
            static ON: OnceLock<()> = OnceLock::new();
            if st.desktop && ON.set(()).is_ok() {
                tokio::spawn(async {
                    if let Err(e) = sync_builtin_skills(&st.cfg).await {
                        eprintln!("通过 Magpie 注册内置技能失败：{e}")
                    }
                });
                tokio::spawn(quotas::refresh_agy());
                tokio::spawn(async move {
                    loop {
                        let tip = match quotas::fetch_lowest_quota_pct(
                            &st.http,
                            &st.cfg.magpie_url,
                            Some(&st.cfg.magpie_token),
                        )
                        .await
                        {
                            Ok(Some(p)) => format!("Magpie 最低额度: {p:.0}%"),
                            Ok(None) => "Magpie: 无数据".into(),
                            Err(_) => "Magpie: 离线".into(),
                        };
                        let _ = host("ui.tooltip", json!({"text":tip})).await;
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    }
                });
            }
            Ok(Value::Null)
        }
        "gateway.endpoint" => Ok(cfg.endpoint()),
        "service" if r["service"] == "library.registerSkill" => {
            let n = p["name"].as_str().ok_or("缺少技能名")?;
            let md = p["markdown"].as_str().ok_or("缺少技能内容")?;
            library::CATALOG
                .scope(agent_catalog().await?, async {
                    Ok(json!(library::register_builtin_skill(&cfg, n, md).await?))
                })
                .await
        }
        "command" => {
            let cmd = r["command"].as_str().unwrap_or("");
            if cmd == "test" {
                cfg.apply(p)?
            }
            let token = (!cfg.magpie_token.is_empty()).then_some(cfg.magpie_token.clone());
            match cmd {
                "quotas" => {
                    if let Some(v) =
                        quotas::fetch_capped_key_quota(&st.http, &cfg.magpie_url, token.as_deref())
                            .await
                    {
                        Ok(json!(v))
                    } else {
                        Ok(json!(
                            quotas::magpie_get_quotas(&st.http, cfg.magpie_url, token).await?
                        ))
                    }
                }
                "history" => Ok(json!(
                    quotas::magpie_get_history(&st.http, cfg.magpie_url, token).await?
                )),
                "models" | "test" => host("gateway.models", cfg.endpoint()).await,
                "libraryOverview" | "libraryAction" => {
                    library::CATALOG
                        .scope(agent_catalog().await?, async {
                            if cmd == "libraryOverview" {
                                Ok(json!(library::get_overview(&cfg).await?))
                            } else {
                                library::run_action(&cfg, p.clone()).await
                            }
                        })
                        .await
                }
                _ => Err(format!("未知 Magpie 命令：{cmd}")),
            }
        }
        _ => Err(format!("未知 Magpie 请求：{method}")),
    }
}
