mod arch;
#[path = "../../runtime/support/project_identity.rs"]
mod identity;
mod path;
#[path = "../../runtime/support/project_member.rs"]
mod project_member;
mod widgets;
use astrism_runtime::{host, Reply};
use identity::normalize_cwd;
use path::project_hash;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
static CONFIG: OnceLock<PathBuf> = OnceLock::new();
static TIER: OnceLock<String> = OnceLock::new();
fn config_path() -> Result<&'static Path, String> {
    CONFIG
        .get()
        .map(PathBuf::as_path)
        .ok_or("IRIS not initialized".into())
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn write_atomic(p: &Path, b: &[u8]) -> io::Result<()> {
    let d = p.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(d)?;
    let mut f = tempfile::NamedTempFile::new_in(d)?;
    f.write_all(b)?;
    f.persist(p)?;
    Ok(())
}
#[path = "../../runtime/support/source_path.rs"]
mod source_path;
use source_path::validate_safe_path;
async fn service(id: &str, service: &str, p: Value) -> Reply {
    host(
        "plugin.service",
        json!({"id":id,"service":service,"params":p}),
    )
    .await
}
async fn selected_model() -> Result<String, String> {
    let v = service("stella", "collaboration.snapshot", json!({"fields":["brain_model"]})).await?;
    v["brain_model"]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .ok_or("请先选择 Stella 模型".into())
}
async fn model_chat(model: &str, messages: Vec<Value>) -> Result<String, String> {
    let v = host("model.chat", json!({"model":model,"messages":messages})).await?;
    v["content"]
        .as_str()
        .map(str::to_owned)
        .ok_or("模型未返回文本".into())
}
#[tokio::main]
async fn main() {
    astrism_runtime::run(handle).await
}
async fn handle(method: String, r: Value) -> Reply {
    if method == "initialize" {
        CONFIG
            .set(r["configPath"].as_str().ok_or("missing configPath")?.into())
            .map_err(|_| "Already initialized")?;
        let _ = TIER.set(r["settings"]["tier"].as_str().unwrap_or("standard").into());
        return Ok(Value::Null);
    }
    let cfg = config_path()?;
    let p = &r["params"];
    let n = if method == "tool" {
        r["name"].as_str()
    } else {
        r[method.as_str()].as_str()
    }
    .ok_or("Missing operation")?;
    let ctx = &r["context"];
    let mut a = r["arguments"].clone();
    let cwd = ctx["cwd"]
        .as_str()
        .or_else(|| a["cwd"].as_str())
        .or_else(|| p["cwd"].as_str())
        .unwrap_or("")
        .to_string();
    let sid = ctx["sessionId"]
        .as_str()
        .or_else(|| a["session_id"].as_str())
        .or_else(|| p["session_id"].as_str())
        .unwrap_or("")
        .to_string();
    match (method.as_str(), n) {
        ("tool", "iris_render") => widgets::render(cfg, &sid, &a).await,
        ("tool", "iris_edit_intent") => {
            let path = a["path"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or("缺少 path")?;
            if ctx["native"] == true {
                project_member::validate_project_path(Path::new(&cwd), path)?;
            }
            let agent = ctx["agent"]
                .as_str()
                .or_else(|| a["agent"].as_str())
                .unwrap_or("agent");
            let p = json!({"path":path,"line_start":a["line_start"].as_u64(),"line_end":a["line_end"].as_u64(),"cwd":cwd,"reason":a["reason"].as_str().unwrap_or(""),"agent":agent,"session_id":sid,"at_ms":now_ms()});
            host("emit", json!({"event":"iris-edit-intent","payload":p})).await?;
            if !cwd.is_empty() {
                let _=service("lumen","recordTrail",json!({"cwd":cwd,"kind":"edit","actor":agent,"title":format!("准备修改 {path}"),"detail":p["reason"],"files":[path]})).await;
            }
            Ok(json!({"ok":true,"event":p}))
        }
        ("tool", "iris_project_features") => {
            let state = if a["reference"].is_object() {
                service("lumen", "project.state", json!({"cwd":cwd}))
                    .await
                    .unwrap_or_default()
            } else {
                Value::Null
            };
            a["session_id"] = json!(sid);
            tokio::task::spawn_blocking(move || arch::features::native_query(cfg, &cwd, &a, state))
                .await
                .map_err(|e| e.to_string())?
        }
        ("service", "widgets.list") => widgets::list(cfg, &sid),
        ("service", "widgets.delete") => widgets::delete(cfg, &sid),
        ("service", "session.featureLinks") => {
            let s = serde_json::from_value(p["scope"].clone()).map_err(|e| e.to_string())?;
            Ok(json!(arch::features::session_feature_links(cfg, &s, &sid)?))
        }
        ("service", "feature.context") => {
            arch::features::resolve_context(&cwd, p["reference"].clone()).await
        }
        ("command", "iris_feature_catalog") => {
            arch::features::iris_feature_catalog(
                cwd,
                p["operation"].as_str().unwrap_or("list").into(),
                p["request"].clone(),
            )
            .await
        }
        ("command", "iris_scan_project_arch") => {
            arch::iris_scan_project_arch(cwd, p["forceRefresh"].as_bool(), p["useAi"].as_bool())
                .await
        }
        _ => Err(format!("Unknown IRIS {method}/{n}")),
    }
}
