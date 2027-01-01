//! Polarizer request pseudonymisation. Stored memory contains keyed fingerprints,
//! never the original values. Cleartext mappings exist only for this request.
use regex::Regex;
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use siphasher::sip::SipHasher24;
use std::hash::Hasher;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex as StdMutex},
};

const MARKER: &str = "[ASTRISM_";
const PREFIX_BYTES: usize = 8;
// Fast negative lookup before touching the full prefix map. Like Magpie's
// gram table, but the indexed bits come from a keyed digest, not cleartext.
const PREFIX_BITS: usize = 1 << 20;

struct Keys {
    full: hmac::Key,
    prefix: [u64; 2],
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    fingerprint: [u8; 32],
    sip_prefix: u64,
    bytes: usize,
    kind: String,
}

type Memory = Vec<Entry>;
struct Index<'a> {
    by_hash: HashMap<(usize, u64), Vec<&'a Entry>>,
    bits: Vec<u64>,
}

impl<'a> Index<'a> {
    fn new(memory: &'a Memory) -> Self {
        let mut index = Self {
            by_hash: HashMap::new(),
            bits: vec![0; PREFIX_BITS / 64],
        };
        for entry in memory {
            index
                .by_hash
                .entry((entry.bytes.min(PREFIX_BYTES), entry.sip_prefix))
                .or_default()
                .push(entry);
            let bit = entry.sip_prefix as usize & (PREFIX_BITS - 1);
            index.bits[bit / 64] |= 1 << (bit % 64);
        }
        index
    }

    fn candidates(&self, size: usize, hash: u64) -> Option<&Vec<&'a Entry>> {
        let bit = hash as usize & (PREFIX_BITS - 1);
        if self.bits[bit / 64] & (1 << (bit % 64)) == 0 {
            return None;
        }
        self.by_hash.get(&(size, hash))
    }
}

fn directory(config: &Path) -> Result<PathBuf, String> {
    Ok(config.parent().ok_or("无效的配置目录")?.join("masking"))
}

fn locked(config: &Path) -> Result<(PathBuf, fs::File), String> {
    let dir = directory(config)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".io.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    Ok((dir, lock))
}

fn key(dir: &Path) -> Result<Keys, String> {
    let path = dir.join("fingerprint.key");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !read_memory(dir)?.is_empty() {
                return Err("脱敏记忆密钥丢失，请恢复密钥或清除记忆".into());
            }
            let mut bytes = vec![0u8; 32];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| "无法生成脱敏密钥")?;
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(path).map_err(|e| e.to_string())?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
            bytes
        }
        Err(e) => return Err(e.to_string()),
    };
    if bytes.len() != 32 {
        return Err("脱敏密钥损坏".into());
    }
    let full = hmac::Key::new(hmac::HMAC_SHA256, &bytes);
    let seed = digest(&full, b"prefix-index-siphash24\0", b"");
    Ok(Keys {
        full,
        prefix: [
            u64::from_le_bytes(seed[..8].try_into().expect("SipHash key")),
            u64::from_le_bytes(seed[8..16].try_into().expect("SipHash key")),
        ],
    })
}

fn read_memory(dir: &Path) -> Result<Memory, String> {
    match fs::read(dir.join("fingerprints.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn save_memory(dir: &Path, memory: &Memory) -> Result<(), String> {
    let mut out = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    serde_json::to_writer(out.as_file_mut(), memory).map_err(|e| e.to_string())?;
    out.as_file().sync_all().map_err(|e| e.to_string())?;
    out.persist(dir.join("fingerprints.json"))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn count(config: &Path) -> Result<usize, String> {
    read_memory(&directory(config)?).map(|m| m.len())
}

pub(super) fn remember(config: &Path, value: &str) -> Result<usize, String> {
    if value.is_empty() {
        return Err("请输入要记住的敏感内容".into());
    }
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

#[inline]
fn prefix(key: &Keys, bytes: &[u8]) -> u64 {
    let mut sip = SipHasher24::new_with_keys(key.prefix[0], key.prefix[1]);
    sip.write(bytes);
    sip.finish()
}

fn entry(key: &Keys, value: &str, kind: &str) -> Entry {
    let bytes = value.as_bytes();
    Entry {
        fingerprint: digest(&key.full, b"value\0", bytes),
        sip_prefix: prefix(key, &bytes[..bytes.len().min(PREFIX_BYTES)]),
        bytes: bytes.len(),
        kind: kind.into(),
    }
}

fn marker(entry: &Entry) -> String {
    let hex: String = entry.fingerprint[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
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

static SECRET_FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)^(?:[A-Z0-9_]*(?:API[_-]?KEY|ACCESS[_-]?TOKEN|AUTH[_-]?TOKEN|CLIENT[_-]?SECRET|PASSWORD|SECRET[_-]?KEY)|TOKEN|SECRET|PASSWD)$"
).expect("secret field pattern")
});

fn remember_detected(
    key: &Keys,
    value: &str,
    kind: &str,
    memory: &mut Memory,
    digests: &mut HashSet<[u8; 32]>,
) {
    if value.is_empty()
        || value.starts_with('$')
        || value.starts_with(MARKER)
        || value.starts_with("process.env.")
    {
        return;
    }
    let entry = entry(key, value, kind);
    if digests.insert(entry.fingerprint) {
        memory.push(entry);
    }
}

fn detected(key: &Keys, text: &str, secret_field: bool) -> Memory {
    let mut memory = Vec::new();
    let mut digests = HashSet::new();
    if secret_field {
        remember_detected(key, text, "SECRET", &mut memory, &mut digests);
    }
    for (kind, rule) in RULES.iter() {
        for capture in rule.captures_iter(text) {
            let value = capture.get(1).or_else(|| capture.get(0)).unwrap().as_str();
            remember_detected(key, value, kind, &mut memory, &mut digests);
        }
    }
    memory
}

// Only the previous request's fingerprints, recognized types and verified
// byte offsets are cached. Never keep the text or restoration values here.
struct MatchSpan {
    start: usize,
    end: usize,
    tag: String,
}

#[derive(Default)]
struct CachedText {
    detected: Memory,
    spans: Option<Vec<MatchSpan>>,
}

#[derive(Default)]
struct Memo {
    generation: [u8; 32],
    texts: HashMap<[u8; 32], CachedText>,
}

static LAST_REQUEST: StdMutex<Option<Memo>> = StdMutex::new(None);

fn text_key(key: &Keys, text: &str, field: Option<&str>) -> ([u8; 32], bool) {
    let secret_field = field.is_some_and(|f| SECRET_FIELD.is_match(f));
    let domain: &[u8] = if secret_field {
        b"memo-secret\0"
    } else {
        b"memo-text\0"
    };
    (digest(&key.full, domain, text.as_bytes()), secret_field)
}

// Text only: never modify routing IDs, tool names, protocol metadata, or
// binary attachment data. Tool arguments are JSON strings; preserve escaping.
fn json_strings(
    value: &mut Value,
    field: Option<&str>,
    visit: &mut impl FnMut(&str, Option<&str>) -> Option<String>,
) -> bool {
    match value {
        Value::String(s) => {
            if let Some(next) = visit(s, field) {
                *s = next;
                true
            } else {
                false
            }
        }
        Value::Array(items) => items.iter_mut().fold(false, |changed, item| {
            json_strings(item, field, visit) || changed
        }),
        Value::Object(items) => items.iter_mut().fold(false, |changed, (name, item)| {
            json_strings(item, Some(name), visit) || changed
        }),
        _ => false,
    }
}

fn structured_text(
    value: &mut Value,
    visit: &mut impl FnMut(&str, Option<&str>) -> Option<String>,
) {
    if let Some(s) = value.as_str() {
        if let Ok(mut parsed) = serde_json::from_str::<Value>(s) {
            if parsed.is_object() || parsed.is_array() {
                if json_strings(&mut parsed, None, visit) {
                    *value = Value::String(parsed.to_string());
                }
                return;
            }
        }
        if let Some(next) = visit(s, None) {
            *value = Value::String(next);
        }
    }
}

fn visit_messages(
    messages: &mut [Value],
    mut visit: impl FnMut(&str, Option<&str>) -> Option<String>,
) {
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
            if let Some(text) = message.get_mut(field) {
                structured_text(text, &mut visit);
            }
        }
        if let Some(calls) = message.get_mut("tool_calls").and_then(Value::as_array_mut) {
            for call in calls {
                if let Some(args) = call
                    .get_mut("function")
                    .and_then(|f| f.get_mut("arguments"))
                {
                    structured_text(args, &mut visit);
                }
            }
        }
    }
}

// Only provider-facing natural-language schema annotations and example values;
// never rewrite function names, keys, enums, or JSON Schema operators.
fn visit_schema(v: &mut Value, visit: &mut impl FnMut(&str, Option<&str>) -> Option<String>) {
    match v {
        Value::Object(obj) => {
            for (key, v) in obj.iter_mut() {
                match key.as_str() {
                    "description" | "title" => {
                        if let Some(s) = v.as_str() {
                            if let Some(s) = visit(s, None) {
                                *v = Value::String(s);
                            }
                        }
                    }
                    "default" | "examples" => {
                        json_strings(v, None, visit);
                    }
                    "properties" | "$defs" | "definitions" | "patternProperties" => {
                        if let Some(props) = v.as_object_mut() {
                            for child in props.values_mut() {
                                visit_schema(child, visit);
                            }
                        }
                    }
                    _ => visit_schema(v, visit),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                visit_schema(item, visit);
            }
        }
        _ => (),
    }
}
fn visit_fields(
    messages: &mut [Value],
    tools: &mut Value,
    mut visit: impl FnMut(&str, Option<&str>) -> Option<String>,
) {
    visit_messages(messages, &mut visit);
    visit_schema(tools, &mut visit);
}

#[derive(Default)]
pub(super) struct Masked {
    originals: HashMap<String, String>,
    pub(super) hits: usize,
}

impl Masked {
    fn match_spans(key: &Keys, index: &Index<'_>, sizes: &[usize], text: &str) -> Vec<MatchSpan> {
        if index.by_hash.is_empty() || text.is_empty() {
            return Vec::new();
        }
        let bytes = text.as_bytes();
        let mut spans: Vec<(usize, usize, &Entry)> = Vec::new();
        // Small keyed prefix index avoids hashing every full known length at
        // every byte. Exact full HMAC must still match before replacement.
        for (start, _) in text.char_indices() {
            for &size in sizes {
                if let Some(p) = bytes.get(start..start + size) {
                    if let Some(entries) = index.candidates(size, prefix(key, p)) {
                        for e in entries {
                            let end = start + e.bytes;
                            if let Some(value) = text.get(start..end) {
                                if digest(&key.full, b"value\0", value.as_bytes()) == e.fingerprint
                                {
                                    spans.push((start, end, *e));
                                }
                            }
                        }
                    }
                }
            }
        }
        spans.sort_unstable_by_key(|(start, end, _)| (*start, std::cmp::Reverse(*end)));
        let mut matches = Vec::new();
        let mut cursor = 0;
        let mut spans = spans.into_iter().peekable();
        while let Some((start, mut end, selected)) = spans.next() {
            if start < cursor {
                continue;
            }
            // Overlapping recognized credentials must not leave part of a
            // longer value exposed. Give the combined exact span its own tag.
            while let Some(&(next, next_end, _)) = spans.peek() {
                if next >= end {
                    break;
                }
                end = end.max(next_end);
                spans.next();
            }
            let value = &text[start..end];
            let tag = if end - start == selected.bytes {
                marker(selected)
            } else {
                marker(&entry(key, value, "SECRET"))
            };
            matches.push(MatchSpan { start, end, tag });
            cursor = end;
        }
        matches
    }

    fn replace(&mut self, text: &str, spans: &[MatchSpan]) -> Option<String> {
        if spans.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut cursor = 0;
        for span in spans {
            out.push_str(&text[cursor..span.start]);
            out.push_str(&span.tag);
            self.originals
                .insert(span.tag.clone(), text[span.start..span.end].into());
            self.hits += 1;
            cursor = span.end;
        }
        out.push_str(&text[cursor..]);
        Some(out)
    }

    fn restore(&self, text: &str) -> String {
        let mut result = String::new();
        let mut rest = text;
        while let Some(start) = rest.find(MARKER) {
            result.push_str(&rest[..start]);
            rest = &rest[start..];
            let Some(end) = rest.find(']') else {
                break;
            };
            let tag = &rest[..=end];
            result.push_str(self.originals.get(tag).map(String::as_str).unwrap_or(tag));
            rest = &rest[end + 1..];
        }
        result.push_str(rest);
        result
    }

    pub(super) fn restore_value(&self, value: &mut Value) {
        // The host selects only text, reasoning and encoded tool arguments, never routing metadata.
        match value {
            Value::String(_) => structured_text(value, &mut |s, _| {
                let restored = self.restore(s);
                (restored != s).then_some(restored)
            }),
            Value::Array(items) => items.iter_mut().for_each(|v| self.restore_value(v)),
            _ => {}
        }
    }
}

#[cfg(test)]
pub(super) fn prepare(config: &Path, messages: &mut [Value]) -> Result<Masked, String> {
    prepare_all(config, messages, &mut Value::Null)
}
pub(super) fn prepare_all(
    config: &Path,
    messages: &mut [Value],
    tools: &mut Value,
) -> Result<Masked, String> {
    let (dir, _lock) = locked(config)?;
    let key = key(&dir)?;
    let mut memory = read_memory(&dir)?;
    let before = memory.len();
    let mut digests = memory.iter().map(|e| e.fingerprint).collect::<HashSet<_>>();
    let mut previous = LAST_REQUEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .unwrap_or_default();
    let mut memo = Memo::default();
    visit_fields(messages, tools, |s, field| {
        let (hash, secret_field) = text_key(&key, s, field);
        let cached = memo.texts.entry(hash).or_insert_with(|| {
            previous.texts.remove(&hash).unwrap_or_else(|| CachedText {
                detected: detected(&key, s, secret_field),
                spans: None,
            })
        });
        for e in &cached.detected {
            if digests.insert(e.fingerprint) {
                memory.push(e.clone());
            }
        }
        None
    });
    let serialized = serde_json::to_vec(&memory).map_err(|e| e.to_string())?;
    if memory.len() != before {
        save_memory(&dir, &memory)?;
    }
    drop(_lock);
    memo.generation = digest(&key.full, b"memo-generation\0", &serialized);
    if memo.generation != previous.generation {
        for cached in memo.texts.values_mut() {
            cached.spans = None;
        }
    }
    let mut masked = Masked::default();
    if !memory.is_empty() {
        let index = Index::new(&memory);
        let sizes = index
            .by_hash
            .keys()
            .map(|(size, _)| *size)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        visit_fields(messages, tools, |s, field| {
            let (hash, _) = text_key(&key, s, field);
            let cached = memo.texts.entry(hash).or_default();
            let spans = cached
                .spans
                .get_or_insert_with(|| Masked::match_spans(&key, &index, &sizes, s));
            masked.replace(s, spans)
        });
    }
    *LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(memo);
    Ok(masked)
}

#[derive(Default)]
pub(super) struct Stream {
    pending: String,
}

impl Stream {
    pub(super) fn push(&mut self, masked: &Masked, delta: &str, flush: bool) -> String {
        self.pending.push_str(delta);
        let mut end = self.pending.len();
        if !flush {
            // Keep only an unfinished known marker, not whole response chunks.
            for tag in masked.originals.keys() {
                for size in 1..tag.len() {
                    if self.pending.ends_with(&tag[..size]) {
                        end = end.min(self.pending.len() - size);
                    }
                }
            }
        }
        let rest = self.pending.split_off(end);
        let clear = masked.restore(&self.pending);
        self.pending = rest;
        clear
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
        assert!(
            !fs::read_to_string(directory(&path).unwrap().join("fingerprints.json"))
                .unwrap()
                .contains(secret)
        );
        // A later message with no contextual clue, even within a larger word.
        let mut next = vec![
            json!({"role":"user","content":format!("prefix{secret}suffix")}),
            json!({"role":"assistant","tool_calls":[{"id":"id","function":{"name":"shell","arguments":json!({"value":secret}).to_string()}}]}),
        ];
        let mut repeated = next.clone();
        let two = prepare(&path, &mut next).unwrap();
        let cached = prepare(&path, &mut repeated).unwrap();
        assert_eq!(cached.hits, 2);
        assert_eq!(repeated, next);
        assert_eq!(cached.originals, two.originals);
        assert_eq!(two.hits, 2);
        assert!(next[0]["content"].as_str().unwrap().contains(&placeholder));
        let mut stream = Stream::default();
        let cut = placeholder.len() / 2;
        assert_eq!(
            stream.push(&two, &format!("hello {}", &placeholder[..cut]), false),
            "hello "
        );
        assert_eq!(stream.push(&two, &placeholder[cut..], false), secret);
        let mut values = json!([placeholder, json!({"value":placeholder}).to_string()]);
        two.restore_value(&mut values);
        assert_eq!(values[0], secret);
        assert_eq!(
            serde_json::from_str::<Value>(values[1].as_str().unwrap()).unwrap()["value"],
            secret
        );
        // Changing the fingerprint set invalidates cached match positions.
        let custom = "a custom confidential phrase";
        let original = || [json!({"role":"user","content":custom})];
        assert_eq!(prepare(&path, &mut original()).unwrap().hits, 0);
        remember(&path, custom).unwrap();
        assert_eq!(prepare(&path, &mut original()).unwrap().hits, 1);
        clear(&path).unwrap();
        assert_eq!(prepare(&path, &mut original()).unwrap().hits, 0);
        assert_eq!(
            prepare(&path, &mut [json!({"role":"user","content":secret})])
                .unwrap()
                .hits,
            0
        );
    }
}
