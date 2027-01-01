//! The original nexus_state.json stays in place. A stable sibling lock protects
//! read/modify/replace across processes. No callback or await runs under it.
use super::StellaState;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Store {
    pub path: PathBuf,
    pub desktop: bool,
}

pub struct Transaction<'a> {
    store: &'a Store,
    _file: File,
    raw: Value,
    pub current: StellaState,
}

fn load(path: &Path) -> Result<Value, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| format!("读取协作数据失败，保留原文件：{e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(e) => Err(format!("读取协作数据失败：{e}")),
    }
}

impl Store {
    pub fn new(config: &str, desktop: bool) -> Result<Self, String> {
        let path = Path::new(config).with_file_name("nexus_state.json");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let store = Self { path, desktop };
        store.read()?;
        Ok(store)
    }

    pub fn read(&self) -> Result<StellaState, String> {
        serde_json::from_value(load(&self.path)?)
            .map_err(|e| format!("协作数据格式不正确，保留原文件：{e}"))
    }

    /// When a consumer only wants the selected model, don't turn every room
    /// transcript into typed state and then serialize it again just to discard it.
    pub fn project_fields(&self, fields:&[Value]) -> Result<Value,String> {
        let mut source=load(&self.path)?;
        let doc=source.as_object_mut().ok_or("协作数据必须是对象")?;
        let mut defaults=super::reply(StellaState::default())?;
        let defaults=defaults.as_object_mut().unwrap();
        let mut result=serde_json::Map::new();
        for key in fields.iter().filter_map(Value::as_str){
            if let Some(default)=defaults.remove(key){
                result.insert(key.to_owned(),doc.remove(key).unwrap_or(default));
            }
        }
        Ok(Value::Object(result))
    }

    pub fn transaction(&self) -> Result<Transaction<'_>, String> {
        let file = File::options().read(true).write(true).create(true).truncate(false)
            .open(self.path.with_extension("lock")).map_err(|e| e.to_string())?;
        file.lock().map_err(|e| format!("无法锁定协作状态：{e}"))?;
        let raw = load(&self.path)?;
        let current = serde_json::from_value(raw.clone())
            .map_err(|e| format!("协作数据格式不正确，保留原文件：{e}"))?;
        Ok(Transaction { store: self, _file: file, raw, current })
    }

    pub fn emit_update(&self) -> Result<StellaState, String> {
        let snapshot = self.read()?;
        if self.desktop {
            let _ = astrism_runtime::emit("hub-stella-updated", super::reply(&snapshot)?);
        }
        Ok(snapshot)
    }
}

impl Transaction<'_> {
    pub fn commit(&mut self, next: &StellaState) -> Result<(), String> {
        let before = super::reply(&self.current)?;
        let after = super::reply(next)?;
        if before == after {
            return Ok(());
        }
        merge_changes(&mut self.raw, &before, after);
        let bytes = serde_json::to_vec_pretty(&self.raw).map_err(|e| e.to_string())?;
        write_atomic(&self.store.path, &bytes)
            .map_err(|e| format!("保存协作数据失败：{e}"))
    }
}

// Apply typed edits to the raw snapshot, including inserts and deletions.
// Preserve fields written by a newer sibling plugin, even inside records.
fn merge_changes(raw: &mut Value, before: &Value, after: Value) {
    if before == &after {
        return;
    }
    match (raw, before, after) {
        (Value::Object(doc), Value::Object(old), Value::Object(new)) => {
            for key in old.keys().filter(|key| !new.contains_key(*key)) {
                doc.remove(key);
            }
            for (key, value) in new {
                match (doc.get_mut(&key), old.get(&key)) {
                    (Some(target), Some(previous)) => merge_changes(target, previous, value),
                    _ => { doc.insert(key, value); }
                }
            }
        }
        (Value::Array(doc), Value::Array(old), Value::Array(new)) => {
            let existing: std::collections::HashMap<_, _> = old.iter().enumerate()
                .filter_map(|(i, entry)| entry["id"].as_str().filter(|id| !id.is_empty()).map(|id| (id, i)))
                .collect();
            *doc = new.into_iter().enumerate().map(|(i, value)| {
                let index = match value["id"].as_str().filter(|id| !id.is_empty()) {
                    Some(id) => existing.get(id).copied(),
                    None => Some(i),
                };
                if let Some(idx) = index.filter(|idx| *idx < doc.len() && *idx < old.len()) {
                    let mut target = doc[idx].take();
                    merge_changes(&mut target, &old[idx], value);
                    target
                } else {
                    value
                }
            }).collect();
        }
        (target, _, value) => *target = value,
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

pub async fn update_state<T>(
    state: &Store,
    edit: impl FnOnce(&mut StellaState) -> Result<T, String>,
) -> Result<(StellaState, T), String> {
    let mut tx = state.transaction()?;
    let mut next = tx.current.clone();
    let result = edit(&mut next)?;
    tx.commit(&next)?;
    Ok((next, result))
}

pub async fn edit_state(
    state: &Store,
    edit: impl FnOnce(&mut StellaState) -> Result<(), String>,
) -> Result<StellaState, String> {
    update_state(state, edit).await.map(|(snapshot, ())| snapshot)
}
