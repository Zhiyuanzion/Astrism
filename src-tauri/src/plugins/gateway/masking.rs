//! Native gateway pseudonymisation. Stored memory contains keyed fingerprints,
//! never the original values. Cleartext mappings exist only for this request.
use super::super::DeltaSink;
use super::ChatCompletionTurn;
use futures_util::future::BoxFuture;
use regex::Regex;
use ring::{hmac, rand::{SecureRandom, SystemRandom}};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{HashMap, HashSet}, fs, io::{self, Write}, path::{Path, PathBuf}, sync::LazyLock};

use tokio::sync::Mutex;

const MARKER: &str = "[ASTRISM_";
const PREFIX_BYTES: usize = 8;

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    fingerprint: [u8; 32],
    prefix: [u8; 8],
    bytes: usize,
    kind: String,
}

type Memory = Vec<Entry>;
type Index<'a> = HashMap<(usize, [u8; 8]), Vec<&'a Entry>>;

fn directory(config: &Path) -> Result<PathBuf, String> {
    Ok(config.parent().ok_or("无效的网关配置路径")?.join("masking"))
}

fn locked(config: &Path) -> Result<(PathBuf, fs::File), String> {
    let dir = directory(config)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(dir.join(".io.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok((dir, lock))
}

fn key(dir: &Path) -> Result<hmac::Key, String> {
    let path = dir.join("fingerprint.key");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !read_memory(dir)?.is_empty() { return Err("脱敏记忆密钥丢失，请恢复密钥或清除记忆".into()); }
            let mut bytes = vec![0u8; 32];
            SystemRandom::new().fill(&mut bytes).map_err(|_| "无法生成脱敏密钥")?;
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(path).map_err(|e| e.to_string())?;
            file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
            bytes
        }
        Err(e) => return Err(e.to_string()),
    };
    if bytes.len() != 32 { return Err("脱敏密钥损坏".into()); }
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &bytes))
}

fn read_memory(dir: &Path) -> Result<Memory, String> {
    match fs::read(dir.join("fingerprints.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn save_memory(dir: &Path, memory: &Memory) -> Result<(), String> {
    crate::commands::write_atomic(&dir.join("fingerprints.json"), &serde_json::to_vec(memory).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

pub(super) fn count(config: &Path) -> Result<usize, String> {
    read_memory(&directory(config)?).map(|m| m.len())
}

pub(super) fn remember(config: &Path, value: &str) -> Result<usize, String> {
    if value.is_empty() { return Err("请输入要记住的敏感内容".into()); }
    let (dir, _lock) = locked(config)?;
    let key = key(&dir)?;
    let mut memory = read_memory(&dir)?;
    let entry = entry(&key, value, "CUSTOM");
    if !memory.iter().any(|e| e.fingerprint == entry.fingerprint) {
        memory.push(entry);
        save_memory(&dir, &memory)?;
    }
    Ok(memory.len())
}

pub(super) fn clear(config: &Path) -> Result<(), String> {
    let (dir, _lock) = locked(config)?;
    save_memory(&dir, &Vec::new())
}

fn digest(key: &hmac::Key, domain: &[u8], value: &[u8]) -> [u8; 32] {
    let mut ctx = hmac::Context::with_key(key);
    ctx.update(domain);
    ctx.update(value);
    ctx.sign().as_ref().try_into().expect("SHA256 output")
}

fn prefix(key: &hmac::Key, bytes: &[u8]) -> [u8; 8] {
    digest(key, b"prefix\0", bytes)[..8].try_into().expect("prefix")
}

fn entry(key: &hmac::Key, value: &str, kind: &str) -> Entry {
    let bytes = value.as_bytes();
    Entry {
        fingerprint: digest(key, b"value\0", bytes),
        prefix: prefix(key, &bytes[..bytes.len().min(PREFIX_BYTES)]),
        bytes: bytes.len(),
        kind: kind.into(),
    }
}

fn marker(entry: &Entry) -> String {
    let hex: String = entry.fingerprint[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{MARKER}{}_{hex}]", entry.kind)
}

// Rules run locally without a model. Patterns identify structured credentials
// and email addresses, not arbitrary names, addresses or text in images.
static RULES: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("KEY", r"(?i)\b(?:sk-(?:proj-)?[a-z0-9_-]{16,}|sk_(?:live|test)_[a-z0-9]{12,}|gh[pousr]_[a-z0-9]{20,}|github_pat_[a-z0-9_]{20,}|xox[baprs]-[a-z0-9-]{12,}|AIza[a-z0-9_-]{25,}|(?:AKIA|ASIA)[A-Z0-9]{16})\b"),
        ("JWT", r"\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b"),
        ("PRIVATE_KEY", r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----"),
        ("EMAIL", r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b"),
        ("SECRET", r#"(?im)\b(?:[A-Z0-9_]*(?:API[_-]?KEY|ACCESS[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|PASSWORD|SECRET[_-]?KEY)|TOKEN|SECRET|PASSWD)["']?\s*[:=]\s*"([^"\r\n]+)""#),
        ("SECRET", r#"(?im)\b(?:[A-Z0-9_]*(?:API[_-]?KEY|ACCESS[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|PASSWORD|SECRET[_-]?KEY)|TOKEN|SECRET|PASSWD)['"]?\s*[:=]\s*'([^'\r\n]+)'"#),
        ("SECRET", r#"(?im)\b(?:[A-Z0-9_]*(?:API[_-]?KEY|ACCESS[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|PASSWORD|SECRET[_-]?KEY)|TOKEN|SECRET|PASSWD)["']?\s*[:=]\s*([^\s"'#,;}{\[\]<>]+)"#),
        ("BEARER", r"(?i)\bBearer\s+([A-Za-z0-9_./+=-]{8,})"),
    ].into_iter().map(|(kind, raw)| (kind, Regex::new(raw).expect("masking pattern"))).collect()
});

static SECRET_FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(?i)^(?:[A-Z0-9_]*(?:API[_-]?KEY|ACCESS[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|PASSWORD|SECRET[_-]?KEY)|TOKEN|SECRET|PASSWD)$"
).expect("secret field pattern"));

fn remember_detected(key: &hmac::Key, value: &str, kind: &str, memory: &mut Memory,
    digests: &mut HashSet<[u8; 32]>) {
    if value.is_empty() || value.starts_with('$') || value.starts_with(MARKER) || value.starts_with("process.env.") { return; }
    let entry = entry(key, value, kind);
    if digests.insert(entry.fingerprint) { memory.push(entry); }
}

fn learn(key: &hmac::Key, text: &str, field: Option<&str>, memory: &mut Memory, digests: &mut HashSet<[u8; 32]>) {
    if field.is_some_and(|f| SECRET_FIELD.is_match(f)) {
        remember_detected(key, text, "SECRET", memory, digests);
    }
    for (kind, rule) in RULES.iter() {
        for capture in rule.captures_iter(text) {
            let value = capture.get(1).or_else(|| capture.get(0)).unwrap().as_str();
            remember_detected(key, value, kind, memory, digests);
        }
    }
}

// Text only: never modify routing IDs, tool names, protocol metadata, or
// binary attachment data. Tool arguments are JSON strings; preserve escaping.
fn json_strings(value: &mut Value, field: Option<&str>, visit: &mut impl FnMut(&str, Option<&str>) -> String) {
    match value {
        Value::String(s) => *s = visit(s, field),
        Value::Array(items) => items.iter_mut().for_each(|item| json_strings(item, field, visit)),
        Value::Object(items) => items.iter_mut().for_each(|(name, item)| json_strings(item, Some(name), visit)),
        _ => {}
    }
}

fn structured_text(value: &mut Value, visit: &mut impl FnMut(&str, Option<&str>) -> String) {
    if let Some(s) = value.as_str() {
        if let Ok(mut parsed) = serde_json::from_str::<Value>(s) {
            if parsed.is_object() || parsed.is_array() {
                let original = parsed.clone();
                json_strings(&mut parsed, None, visit);
                if parsed != original { *value = Value::String(parsed.to_string()); }
                return;
            }
        }
        *value = Value::String(visit(s, None));
    }
}

fn visit_messages(messages: &mut [Value], mut visit: impl FnMut(&str, Option<&str>) -> String) {
    for message in messages {
        if let Some(content) = message.get_mut("content") {
            if content.is_string() {
                structured_text(content, &mut visit);
            } else if let Some(parts) = content.as_array_mut() {
                for part in parts {
                    if let Some(text) = part.get_mut("text").filter(|v| v.is_string()) {
                        structured_text(text, &mut visit);
                    }
                }
            }
        }
        for field in ["reasoning_content", "reasoning"] {
            if let Some(text) = message.get_mut(field) { structured_text(text, &mut visit); }
        }
        if let Some(calls) = message.get_mut("tool_calls").and_then(Value::as_array_mut) {
            for call in calls {
                if let Some(args) = call.get_mut("function").and_then(|f| f.get_mut("arguments")) {
                    structured_text(args, &mut visit);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Masked {
    originals: HashMap<String, String>,
    pub(super) hits: usize,
}

impl Masked {
    fn replace(&mut self, key: &hmac::Key, index: &Index<'_>, sizes: &[usize], text: &str) -> String {
        if index.is_empty() || text.is_empty() { return text.into(); }
        let bytes = text.as_bytes();
        let mut spans: Vec<(usize, usize, &Entry)> = Vec::new();
        // Small keyed prefix index avoids hashing every full known length at
        // every byte. Exact full HMAC must still match before replacement.
        for (start, _) in text.char_indices() {
            for &size in sizes {
                if let Some(p) = bytes.get(start..start + size) {
                    if let Some(entries) = index.get(&(size, prefix(key, p))) {
                        for e in entries {
                            let end = start + e.bytes;
                            if let Some(value) = text.get(start..end) {
                                if digest(key, b"value\0", value.as_bytes()) == e.fingerprint {
                                    spans.push((start, end, *e));
                                }
                            }
                        }
                    }
                }
            }
        }
        spans.sort_unstable_by_key(|(start, end, _)| (*start, std::cmp::Reverse(*end)));
        let mut out = String::new();
        let mut cursor = 0;
        let mut spans = spans.into_iter().peekable();
        while let Some((start, mut end, selected)) = spans.next() {
            if start < cursor { continue; }
            // Overlapping recognized credentials must not leave part of a
            // longer value exposed. Give the combined exact span its own tag.
            while let Some(&(next, next_end, _)) = spans.peek() {
                if next >= end { break; }
                end = end.max(next_end);
                spans.next();
            }
            let value = &text[start..end];
            let tag = if end - start == selected.bytes { marker(selected) }
                else { marker(&entry(key, value, "SECRET")) };
            out.push_str(&text[cursor..start]);
            out.push_str(&tag);
            self.originals.insert(tag, value.into());
            self.hits += 1;
            cursor = end;
        }
        out.push_str(&text[cursor..]);
        out
    }

    fn restore(&self, text: &str) -> String {
        let mut result = String::new();
        let mut rest = text;
        while let Some(start) = rest.find(MARKER) {
            result.push_str(&rest[..start]);
            rest = &rest[start..];
            let Some(end) = rest.find(']') else { break; };
            let tag = &rest[..=end];
            result.push_str(self.originals.get(tag).map(String::as_str).unwrap_or(tag));
            rest = &rest[end + 1..];
        }
        result.push_str(rest);
        result
    }

    pub(super) fn restore_turn(&self, turn: &mut ChatCompletionTurn) {
        turn.content = self.restore(&turn.content);
        for call in &mut turn.tool_calls {
            let mut value = Value::String(std::mem::take(&mut call.arguments));
            structured_text(&mut value, &mut |s, _| self.restore(s));
            call.arguments = value.as_str().unwrap_or_default().into();
        }
    }
}

pub(super) fn prepare(config: &Path, messages: &mut [Value]) -> Result<Masked, String> {
    let (dir, _lock) = locked(config)?;
    let key = key(&dir)?;
    let mut memory = read_memory(&dir)?;
    let before = memory.len();
    let mut digests = memory.iter().map(|e| e.fingerprint).collect();
    visit_messages(messages, |s, field| {
        learn(&key, s, field, &mut memory, &mut digests);
        s.to_owned()
    });
    if memory.len() != before { save_memory(&dir, &memory)?; }
    drop(_lock);
    let mut index: Index = HashMap::new();
    for entry in &memory {
        index.entry((entry.bytes.min(PREFIX_BYTES), entry.prefix)).or_default().push(entry);
    }
    let sizes = index.keys().map(|(size, _)| *size).collect::<HashSet<_>>().into_iter().collect::<Vec<_>>();
    let mut masked = Masked::default();
    visit_messages(messages, |s, _| masked.replace(&key, &index, &sizes, s));
    Ok(masked)
}

#[derive(Default)]
struct Stream {
    pending: String,
    accumulated: String,
}

impl Stream {
    fn push(&mut self, masked: &Masked, delta: &str, flush: bool) -> String {
        self.pending.push_str(delta);
        let mut end = self.pending.len();
        if !flush {
            // Keep only an unfinished known marker, not whole response chunks.
            for tag in masked.originals.keys() {
                for size in 1..tag.len() {
                    if self.pending.ends_with(&tag[..size]) { end = end.min(self.pending.len() - size); }
                }
            }
        }
        let rest = self.pending.split_off(end);
        let clear = masked.restore(&self.pending);
        self.pending = rest;
        self.accumulated.push_str(&clear);
        clear
    }
}

pub(super) struct RestoringSink<'a> {
    original: &'a dyn DeltaSink,
    mapped: &'a Masked,
    text: Mutex<Stream>,
    thinking: Mutex<Stream>,
}

impl<'a> RestoringSink<'a> {
    pub(super) fn new(original: &'a dyn DeltaSink, mapped: &'a Masked) -> Self {
        Self { original, mapped, text: Mutex::default(), thinking: Mutex::default() }
    }

    pub(super) async fn flush(&self) {
        {
            let mut s = self.text.lock().await;
            let delta = s.push(self.mapped, "", true);
            if !delta.is_empty() { self.original.emit(&delta, &s.accumulated).await; }
        }
        let delta = self.thinking.lock().await.push(self.mapped, "", true);
        if !delta.is_empty() { self.original.emit_thinking(&delta).await; }
    }
}

impl DeltaSink for RestoringSink<'_> {
    fn trace(&self) -> Option<&crate::commands::agent_engine::TraceHandle> { self.original.trace() }
    fn request(&self, payload: &serde_json::Map<String, Value>) { self.original.request(payload); }
    fn require_complete(&self) -> bool { self.original.require_complete() }
    fn source(&self) -> (&'static str, Option<&str>) { self.original.source() }
    fn emit<'b>(&'b self, delta: &'b str, _: &'b str) -> BoxFuture<'b, ()> {
        Box::pin(async move {
            let mut s = self.text.lock().await;
            let delta = s.push(self.mapped, delta, false);
            if !delta.is_empty() { self.original.emit(&delta, &s.accumulated).await; }
        })
    }
    fn emit_thinking<'b>(&'b self, delta: &'b str) -> BoxFuture<'b, ()> {
        Box::pin(async move {
            let delta = self.thinking.lock().await.push(self.mapped, delta, false);
            if !delta.is_empty() { self.original.emit_thinking(&delta).await; }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fingerprint_memory_and_stream_restore_without_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let secret = "example-private-value-42";
        let mut first = vec![json!({"role":"user","content":format!("API_KEY={secret}")})];
        let one = prepare(&path, &mut first).unwrap();
        assert_eq!(one.hits, 1);
        let placeholder = one.originals.keys().next().unwrap().clone();
        assert!(!first[0].to_string().contains(secret));
        assert!(!fs::read_to_string(directory(&path).unwrap().join("fingerprints.json")).unwrap().contains(secret));
        // A later message with no contextual clue, even within a larger word.
        let mut next = vec![json!({"role":"user","content":format!("prefix{secret}suffix")}),
            json!({"role":"assistant","tool_calls":[{"id":"id","function":{"name":"shell","arguments":json!({"value":secret}).to_string()}}]})];
        let two = prepare(&path, &mut next).unwrap();
        assert_eq!(two.hits, 2);
        assert!(next[0]["content"].as_str().unwrap().contains(&placeholder));
        let mut stream = Stream::default();
        let cut = placeholder.len() / 2;
        assert_eq!(stream.push(&two, &format!("hello {}", &placeholder[..cut]), false), "hello ");
        assert_eq!(stream.push(&two, &placeholder[cut..], false), secret);
        let mut turn = ChatCompletionTurn { content: placeholder.clone(), tool_calls: vec![super::super::ToolCallItem{
            name:"shell".into(), id:"id".into(), arguments:json!({"value":placeholder}).to_string()}], ..Default::default() };
        two.restore_turn(&mut turn);
        assert_eq!(turn.content, secret);
        assert_eq!(serde_json::from_str::<Value>(&turn.tool_calls[0].arguments).unwrap()["value"],secret);
        clear(&path).unwrap();
        assert_eq!(prepare(&path, &mut [json!({"role":"user","content":secret})]).unwrap().hits,0);
    }
}
