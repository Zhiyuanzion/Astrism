use serde::{Serialize, Deserialize};
use std::path::{Path, PathBuf};
use crate::write_atomic;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TurnBlock {
    pub block_type: String,
    pub text: Option<String>,
    pub tool_use_id: Option<String>,
    pub tool_name: Option<String>,
    pub input_preview: Option<String>,
    pub output_preview: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Turn {
    pub id: String,
    pub role: String,
    pub timestamp: Option<String>,
    pub blocks: Vec<TurnBlock>,
}

pub fn text_block(text: &str) -> TurnBlock {
    TurnBlock { block_type: "text".into(), text: Some(text.into()), tool_use_id: None,
        tool_name: None, input_preview: None, output_preview: None, is_error: false }
}
pub fn tool_block(kind: &str, id: &str, name: &str, args: Option<String>, output: Option<String>, error: bool) -> TurnBlock {
    TurnBlock { block_type: kind.into(), text: None, tool_use_id: Some(id.into()),
        tool_name: Some(name.into()), input_preview: args, output_preview: output, is_error: error }
}
pub fn turn(role: &str, id: String, blocks: Vec<TurnBlock>) -> Turn {
    Turn { id, role: role.into(), timestamp: Some(chrono::Utc::now().to_rfc3339()), blocks }
}
pub fn path_for(config: &Path, id: &str) -> Result<PathBuf, String> {
    if !id.starts_with("chat-") || id.len() > 128 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("无效的原生会话编号".into());
    }
    Ok(config.parent().unwrap_or(Path::new(".")).join("native_sessions").join(format!("{id}.json")))
}
pub fn transcript_modified_ms(config: &Path, id: &str) -> Option<u64> {
    let modified = std::fs::metadata(path_for(config, id).ok()?).ok()?.modified().ok()?;
    modified.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
}
pub fn load(config: &Path, id: &str) -> Result<Vec<Turn>, String> {
    let path = path_for(config, id)?;
    match std::fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|e| format!("读取原生会话失败: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("读取原生会话失败: {e}")),
    }
}
pub fn load_turns(config: &Path, id: &str) -> Vec<Turn> {
    load(config, id).unwrap_or_default()
}
// Every writer (desktop worker and TUI included) commits only a suffix.
// An empty streaming placeholder has never been sent or committed.
pub fn transcript_lock(path: &Path) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(path.parent().ok_or("无效会话目录")?).map_err(|e|e.to_string())?;
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(path.with_extension("lock")).map_err(|e|e.to_string())?;
    lock.lock().map_err(|e|e.to_string())?;
    Ok(lock)
}

pub struct TranscriptWriter {
    original: usize,
    committed: usize,
}
impl TranscriptWriter {
    pub fn new(turns: &[Turn]) -> Self {
        Self {original:turns.len(), committed:turns.len()}
    }
    pub fn save(&mut self, config: &Path, id: &str, turns: &[Turn]) -> Result<(), String> {
        let path = path_for(config, id)?;
        let _guard = transcript_lock(&path)?;
        let old = load(config,id)?;
        let turns = match turns.split_last() {
            Some((draft, rest)) if draft.role=="assistant" && draft.blocks.is_empty() && turns.len()>self.original => rest,
            _ => turns,
        };
        let immutable = old.len().saturating_sub(1).max(self.original);
        if old.len()!=self.committed || turns.len()<old.len() || old[..immutable]!=turns[..immutable] {
            return Err("会话历史已变化，不能覆盖已保存的消息".into());
        }
        if let Some(previous)=old.get(immutable) {
            let current=&turns[immutable];
            if previous!=current && (previous.role!="assistant" || previous.role!=current.role
                || previous.id!=current.id || previous.timestamp!=current.timestamp
                || !current.blocks.starts_with(&previous.blocks)) {
                return Err("会话只能追加，不能修改已有消息或工具记录".into());
            }
        }
        if old==turns {return Ok(());}
        write_atomic(&path, &serde_json::to_vec(turns).map_err(|e| e.to_string())?)
            .map_err(|e| format!("保存原生会话失败: {e}"))?;
        self.committed=turns.len();
        Ok(())
    }
}
pub fn delete(config: &Path, id: &str) -> Result<(), String> {
    let path = path_for(config, id)?;
    let _guard = transcript_lock(&path)?;
    let _ = std::fs::remove_file(path.with_extension("usage"));
    let _ = std::fs::remove_file(path.with_extension("mirage"));
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除原生会话记录失败: {e}")),
    }
}

#[cfg(test)]
#[test]
fn committed_transcript_survives_replay_and_rejects_stale_or_mutated_writes() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("config.json");
    let id = "chat-append";
    let mut history=vec![];
    let mut writer=TranscriptWriter::new(&history);
    history.push(turn("user","q".into(), vec![text_block("first")]));
    history.push(turn("assistant","a".into(),vec![]));
    writer.save(&config,id,&history).unwrap();
    assert_eq!(load(&config,id).unwrap(),history[..1]);
    history[1].blocks.push(tool_block("tool_use","call","write_file",Some("original".into()),None,false));
    writer.save(&config,id,&history).unwrap();
    let mut changed=history.clone();
    changed[1].blocks[0].input_preview=Some("rewritten".into());
    assert!(writer.save(&config,id,&changed).is_err());
    history[1].blocks.push(tool_block("tool_result","call","write_file",None,Some("receipt".into()),false));
    writer.save(&config,id,&history).unwrap();
    let mut stale=TranscriptWriter::new(&history);
    let mut damaged=history.clone();
    damaged[0].blocks.clear();
    assert!(stale.save(&config,id,&damaged).is_err());
    assert_eq!(load(&config,id).unwrap(),history);
    delete(&config,id).unwrap();
    assert!(writer.save(&config,id,&history).is_err());
    assert!(load(&config,id).unwrap().is_empty());
}
