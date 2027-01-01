//! The host validates the source and ownership before changing a checkout.
use astrism_runtime::host;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct TaskTree {
    pub base: Value,
    pub branch: String,
    pub path: String,
}

pub async fn task_source(cwd: &str) -> Result<Value, String> {
    host("worktree.source", json!({"cwd":cwd})).await
}

impl TaskTree {
    pub fn candidate(base: &Value, token: &str) -> Option<Self> {
        if token.is_empty() || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        let parent = Path::new(base["path"].as_str()?).parent()?;
        let target = parent.join(format!("astrism-{token}"));
        let path = target.to_str()?.to_owned();
        #[cfg(windows)]
        let path = path.replace('\\', "/");
        Some(Self { base: base.clone(), branch: format!("astrism/{token}"), path })
    }

    pub async fn setup(&self, cwd: &str) -> Result<(), String> {
        host("worktree.setup", json!({"cwd":cwd,"tree":self})).await.map(drop)
    }

    pub async fn release(&self, cwd: &str) -> Result<(), String> {
        host("worktree.release", json!({"cwd":cwd,"tree":self})).await.map(drop)
    }
}
