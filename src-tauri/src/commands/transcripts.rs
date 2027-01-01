//! Structured agent transcripts for herdr panes.
//!
//! Alma-style integration: a pane is shown as the conversation its agent wrote
//! to disk, not as a screen scrape. Three formats are understood:
//!
//! - pi / omp: `~/.pi/agent/sessions/<cwd-slug>/<start>_<id>.jsonl`
//! - Codex:    `~/.codex/sessions/<Y>/<M>/<D>/rollout-*.jsonl`
//! - Claude:   `~/.claude/projects/<cwd-slug>/<session-id>.jsonl`
//!
//! Only a verified native session in the same project can supply pane history.
//! Other terminals render their own Herdr screen.

mod identity;
pub(super) mod panes;
pub mod message_pages;
pub(super) use identity::link_managed;
use super::herdr::AgentChatSession;

use crate::models::{HerdrConversationDetail, HerdrTurn};
use astrism_plugin_host::{Registry, Registration};
use serde_json::{Value,json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak, LazyLock, Mutex, RwLock};
use std::time::UNIX_EPOCH;

pub(crate) const MAX_DETAIL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ACTIVITY_BYTES: u64 = 256 * 1024;
const MAX_TURNS: usize = 400;
#[derive(Debug, Clone)]
pub struct PaneTranscript {
    pub source: String,
    pub session_id: Option<String>,
    pub path: PathBuf,
    pub detail: HerdrConversationDetail,
    pub activity: String,
}

#[derive(Default, serde::Deserialize)]
pub(crate) struct Parsed {
    turns: Vec<HerdrTurn>,
    session_id: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupingKind {
    Directory,
    ThreadId,
    Sidechain,
}


// The host only knows generic transcript contributions. Provider format parsing
// and session-store discovery run in the installed Agent executable.
static REGISTRY: LazyLock<RwLock<Weak<Registry>>> = LazyLock::new(Default::default);
pub(crate) fn bind_package_registry(registry:&Arc<Registry>) {
    if let Ok(mut slot)=REGISTRY.write(){*slot=Arc::downgrade(registry);}
}
fn registry()->Option<Arc<Registry>> { REGISTRY.read().ok()?.upgrade() }
fn providers()->Vec<Arc<Registration>> {
    registry().map(|r|r.all().into_iter().filter(|p| p.manifest["agent"]["transcript"].is_object()).collect()).unwrap_or_default()
}
fn transcript_spec(agent:&str)->Option<Arc<Registration>> {
    let registry=registry()?;
    crate::plugins::packages::adapters::from_registry(&registry,agent)
      .filter(|reg| reg.manifest["agent"]["transcript"].is_object())
}
fn call<T:serde::de::DeserializeOwned>(reg:&Arc<Registration>,method:&str,p:Value)->Option<T>{
    let value=reg.call_sync(&format!("agent.transcript.{method}"),p).ok()?;
    serde_json::from_value(value).ok()
}
fn grouping(spec:&Arc<Registration>)->GroupingKind {
    match spec.manifest["agent"]["transcript"]["grouping"].as_str(){
        Some("ThreadId")=>GroupingKind::ThreadId,
        Some("Sidechain")=>GroupingKind::Sidechain,
        _=>GroupingKind::Directory,
    }
}
fn format_for_owner(owner:&str)->String {
    custom_roots().iter().find(|s|s.agent.eq_ignore_ascii_case(owner)).map(|s|s.format.to_string()).unwrap_or_else(||owner.to_owned())
}
fn candidates(agent:&str,cwd:&str,sid:&str)->Vec<PathBuf>{
    let Some(reg)=transcript_spec(&format_for_owner(agent)) else{return Vec::new()};
    let custom=custom_roots().into_iter().find(|s|s.agent.eq_ignore_ascii_case(agent));
    call(&reg,"candidates",json!({"session":sid,"cwd":cwd,"root":custom.map(|s|s.root)})).unwrap_or_default()
}
pub(crate) fn usage_events(agent:&str,cwd:&str,sid:&str,historic:bool)->Option<Vec<Value>> {
    let reg=transcript_spec(agent)?;
    let paths=candidates(agent,cwd,sid);
    let [path]=paths.as_slice() else{return None};
    call(&reg,"usage",json!({"path":path,"session":sid,"cwd":cwd,"agent":agent,"historic":historic}))
}
pub(crate) fn runtime_flag(agent:&str,flag:&str)->bool {
    transcript_spec(agent).is_some_and(|reg|reg.manifest["agent"]["runtime"][flag]==true)
}
pub(crate) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn mtime_ms(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Old codeg chat workspaces were per-conversation hash directories, not
/// projects; keep them out of the folder-grouped history list.
fn is_internal_session_cwd(cwd: &str) -> bool {
    let l = cwd.replace('/', "\\").to_lowercase();
    l.contains("\\app.codeg\\chat-sessions\\")
        || l.ends_with("\\app.codeg\\chat-sessions")
        || l.contains("\\.codex\\visualizations\\")
        || l.split('\\').collect::<Vec<_>>().windows(2).any(|parts| {
            parts[0] == "synthesis_sessions" && parts[1].len() == 64
                && parts[1].bytes().all(|b| b.is_ascii_hexdigit())
        })
}

/// Map a herdr terminal fact to the agent whose transcript we can read.
pub fn agent_key_for_terminal(term: &Value) -> String {
    if let Some(label) = term["labels"]["agent"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return crate::commands::agents::normalize_agent_key(label);
    }

    let mut probes: Vec<String> = Vec::new();
    for key in ["argv", "agent"] {
        if let Some(argv) = term[key].as_array() {
            for item in argv {
                if let Some(s) = item.as_str() {
                    probes.push(s.to_lowercase());
                }
            }
        }
    }
    for key in ["foreground", "status"] {
        if let Some(argv) = term[key]["argv"].as_array() {
            for item in argv {
                if let Some(s) = item.as_str() {
                    probes.push(s.to_lowercase());
                }
            }
        }
    }
    if let Some(name) = term["foreground"]["name"].as_str() {
        probes.push(name.to_lowercase());
    }

    let joined = probes.join(" ");

    let rows=providers();
    for reg in &rows {
        let t=&reg.manifest["agent"]["transcript"];
        if t["terminalMarkers"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|m| joined.contains(m)) {
            return reg.manifest["agent"]["key"].as_str().unwrap_or_default().to_owned();
        }
    }
    for probe in &probes {
        let stem=Path::new(probe).file_stem().and_then(|s|s.to_str()).unwrap_or("");
        for reg in &rows {
            if reg.manifest["agent"]["transcript"]["terminalStems"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|m|m==stem) {
                return reg.manifest["agent"]["key"].as_str().unwrap_or_default().to_owned();
            }
        }
    }
    String::new()
}

fn strip_injected_context_from_turns(turns: &mut [HerdrTurn]) {
    for turn in turns.iter_mut() {
        if turn.role != "user" {
            continue;
        }
        for block in &mut turn.blocks {
            if block.block_type != "text" {
                continue;
            }
            if let Some(raw) = block.text.as_deref() {
                if raw.contains("<mirage_memory")
                    || raw.contains("<lumen_state")
                    || raw.contains("<rolllog_dreaming_memory")
                    || raw.contains("<astrism_context")
                {
                    let cleaned = crate::plugins::context_envelope::strip_injected_memory_blocks(raw);
                    block.text = Some(cleaned);
                }
            }
        }
        turn.blocks.retain(|b| {
            b.block_type != "text" || b.text.as_deref().is_some_and(|t| !t.trim().is_empty())
        });
    }
}


fn activity_of(turns: &[HerdrTurn], herdr_state: Option<&str>) -> String {
    match herdr_state {
        Some("blocked") => return "needs_input".to_string(),
        Some("working") => return "working".to_string(),
        _ => {}
    }
    let Some(last) = turns.last() else {
        return String::new();
    };
    if last.role == "user" {
        return "working".to_string();
    }
    match last.blocks.last().map(|b| b.block_type.as_str()) {
        Some("tool_use") | Some("tool_result") => "working".to_string(),
        _ => "done".to_string(),
    }
}

// ------------------------------------------------------- session history --

/// One past conversation found in an agent's own session store.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistorySession {
    #[serde(skip_serializing)]
    parent_thread: Option<String>,
    #[serde(skip_serializing)]
    origin: identity::Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    managed_id: Option<String>,
    #[serde(skip_serializing)]
    forked_from: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    previous: Vec<HistorySpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    member_name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<HistorySession>,
    pub id: String,
    pub agent: String,
    pub session_id: String,
    pub title: String,
    pub cwd: String,
    pub updated_at: u64,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_base: Option<HistoryBase>,
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message: Option<String>,
    pub status: String,
    pub path: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HistoryBase {
    pub thread_id: String,
    pub end_byte_offset: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct HistorySpan {
    id: String,
    before: u64,
}

// A physical segment has its own UUID after the underscore. The logical
// conversation ID in its outer session_meta stays constant across segments.
fn segment_id(row: &HistorySession) -> Option<&str> {
    if row_grouping(row) != GroupingKind::ThreadId || row.parent_thread.is_some() || row.session_id.is_empty() {
        return None;
    }
    let stem = Path::new(&row.path).file_stem()?.to_str()?;
    if let Some((prefix, suffix)) = stem.rsplit_once('_') {
        if prefix.ends_with(&row.session_id) && !suffix.is_empty() {
            return Some(suffix);
        }
    }
    stem.ends_with(&row.session_id).then_some(row.session_id.as_str())
}

fn link_segments(rows: &mut [HistorySession]) {
    let index: HashMap<String, usize> = rows.iter().enumerate()
        .filter_map(|(i,row)| Some((segment_id(row)?.to_owned(),i))).collect();
    for i in 0..rows.len() {
        let mut at = i;
        let mut seen = std::collections::HashSet::from([i]);
        let mut spans = Vec::new();
        while let Some(base) = &rows[at].history_base {
            let Some(&prev) = index.get(&base.thread_id) else { break };
            if !seen.insert(prev) || base.end_byte_offset == 0 || rows[at].parent_thread.is_some() { break; }
            if rows[at].session_id != rows[prev].session_id &&
                rows[at].forked_from.as_deref() != Some(&rows[prev].session_id) { break; }
            spans.push(HistorySpan { id: rows[prev].id.clone(), before: base.end_byte_offset });
            at = prev;
        }
        rows[i].previous = spans;
    }
}

static META_CACHE: LazyLock<Mutex<HashMap<PathBuf, (u128, HistorySession)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Clone)]
pub struct CustomTranscriptRoot {
    pub agent: String,
    pub format: &'static str,
    pub root: PathBuf,
}

static CUSTOM_ROOTS: LazyLock<RwLock<Vec<CustomTranscriptRoot>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

fn resolve_custom_root(spec: &crate::models::TranscriptStoreSpec) -> Result<PathBuf, String> {
    if spec.format != "claude" {
        return Err(format!("暂不支持的转录格式: {}", spec.format));
    }
    let raw = spec.root.trim();
    if raw.is_empty() {
        return Err("会话目录 root 不能为空".into());
    }
    let path = if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home_dir().ok_or("无法解析用户目录")?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !path.is_absolute() {
        return Err(format!("会话目录须为绝对路径或以 ~/ 开头: {raw}"));
    }
    Ok(path)
}

pub(crate) fn update_custom_transcript_roots(cfg: &crate::models::HubConfig) {
    if let Some(registry)=cfg.plugins.package_registry(){bind_package_registry(&registry);}
    let mut roots: Vec<CustomTranscriptRoot> = Vec::new();
    for custom in &cfg.custom_agents {
        match crate::commands::herdr::onboarding::custom_transcript_spec(custom) {
            Ok(Some(spec)) => match resolve_custom_root(&spec) {
                Ok(root) => {
                    if !roots.iter().any(|r| r.agent == custom.id) {
                        roots.push(CustomTranscriptRoot { agent: custom.id.clone(), format: "claude", root });
                    }
                }
                Err(err) => eprintln!("[transcripts] 自定义插件 {} 的会话目录无效: {err}", custom.id),
            },
            Ok(None) => {}
            Err(err) => eprintln!("[transcripts] 自定义插件 {} 的 transcripts 声明无效: {err}", custom.id),
        }
    }
    if let Ok(mut guard) = CUSTOM_ROOTS.write() {
        *guard = roots;
    }
}

fn custom_roots() -> Vec<CustomTranscriptRoot> {
    CUSTOM_ROOTS.read().map(|r| r.clone()).unwrap_or_default()
}


fn custom_owner_for_path(path: &Path, custom: &[CustomTranscriptRoot]) -> Option<(String, String)> {
    let candidate = normalize_fs_path(path);
    for store in custom {
        let root_norm = normalize_fs_path(&store.root);
        if candidate.starts_with(&format!("{root_norm}/")) {
            return Some((store.agent.clone(), store.format.to_string()));
        }
    }
    None
}


fn peek_custom_history(path:&Path,owner:&str,format:&str,mtime:u128)->Option<HistorySession>{
    let reg=transcript_spec(format)?;
    let root=custom_roots().into_iter().find(|s|s.agent==owner)?.root;
    let mut row:HistorySession=call(&reg,"peek",json!({"path":path,"root":root,"mtime":mtime}))?;
    row.agent=owner.to_owned();
    row.id=format!("{owner}:{}",path.to_string_lossy());
    Some(row)
}
fn custom_session_candidates(custom:&[CustomTranscriptRoot],agent:&str,sid:&str)->Option<Vec<PathBuf>>{
    let store=custom.iter().find(|s|s.agent.eq_ignore_ascii_case(agent))?;
    let reg=transcript_spec(store.format)?;
    call(&reg,"candidates",json!({"root":store.root,"session":sid,"cwd":""}))
}
pub(crate) fn session_roots()->Vec<(PathBuf,String)>{
    static ROOTS:LazyLock<Mutex<HashMap<(String,u64),PathBuf>>>=LazyLock::new(Default::default);
    providers().into_iter().filter_map(|reg|{
        let agent=reg.manifest["agent"]["key"].as_str()?.to_owned();
        let key=(agent.clone(),reg.generation);
        if let Some(root)=ROOTS.lock().ok().and_then(|roots|roots.get(&key).cloned()){return Some((root,agent))}
        let root:PathBuf=call(&reg,"root",json!({}))?;
        if let Ok(mut roots)=ROOTS.lock(){roots.retain(|(owner,_),_|owner!=&agent);roots.insert(key,root.clone());}
        Some((root,agent))
    }).collect()
}
fn peek_history(path:&Path,agent:&str,mtime:u128)->Option<HistorySession>{
    call(&transcript_spec(agent)?,"peek",json!({"path":path,"mtime":mtime}))
}
// Claude sidechains share the parent's sessionId. Pi and OMP store
// child transcripts below a directory named after the parent file.
fn row_grouping(row: &HistorySession) -> GroupingKind {
    transcript_spec(&format_for_owner(&row.agent)).map(|reg|grouping(&reg)).unwrap_or(GroupingKind::Directory)
}

fn group_members(rows: Vec<HistorySession>) -> Vec<HistorySession> {
    let mut ids = HashMap::new();
    let mut files = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if row_grouping(row) == GroupingKind::ThreadId {
            // The scan is newest first. Only the newest segment owns the
            // children, even when older segments carry the same thread ID.
            ids.entry(row.session_id.clone()).or_insert(i);
        } else {
            files.insert(PathBuf::from(&row.path).with_extension(""), i);
        }
    }
    let claude = identity::ClaudeParents::index(&rows);
    let parents: Vec<_> = rows.iter().map(|row| {
        if row_grouping(row) == GroupingKind::ThreadId {
            return row.parent_thread.as_ref().and_then(|id| ids.get(id)).copied();
        }
        Path::new(&row.path).ancestors().skip(1).find_map(|dir| files.get(dir).copied())
            .or_else(|| claude.parent(row))
    }).collect();
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    let mut links = Vec::new();
    for (index, parent) in parents.iter().enumerate() {
        let Some(parent) = *parent else { continue };
        let mut depth = 1;
        let mut cursor = parent;
        while let Some(next) = parents[cursor] {
            depth += 1;
            if depth > 32 { break; }
            cursor = next;
        }
        if depth <= 32 { links.push((depth, index, parent)); }
    }
    links.sort_by_key(|&(depth, _, _)| std::cmp::Reverse(depth));
    for (_, index, parent) in links {
        let mut child = rows[index].take().unwrap();
        if child.member_name.is_none() && transcript_spec(&format_for_owner(&child.agent)).is_some_and(|t| t.manifest["agent"]["transcript"]["stemMemberName"]==true) {
            child.member_name = Path::new(&child.path).file_stem().and_then(|v| v.to_str()).map(str::to_owned);
        }
        rows[parent].as_mut().unwrap().children.push(child);
    }
    rows.into_iter().flatten().collect()
}


pub(crate) fn find_transcript_path_for_session(agent:&str,agent_session_id:&str)->Option<PathBuf>{
    let reg=transcript_spec(agent)?;
    if let Ok(cache)=META_CACHE.lock(){
        if let Some(path)=cache.iter().find(|(_,(_,entry))|entry.agent==agent&&entry.session_id==agent_session_id).map(|(p,_)|p.clone()){
            return Some(path);
        }
    }
    call(&reg,"find",json!({"session":agent_session_id}))
}
/// Read the agent-generated title for a single native session ID (e.g. Codex `session_index.jsonl`,
/// Claude `custom-title`/`ai-title`/`summary`, Pi/OMP `title`/`session_info`).
pub fn lookup_native_session_title(agent: &str, agent_session_id: &str) -> Option<String> {
    let sid = agent_session_id.trim();
    if sid.is_empty() {
        return None;
    }
    lookup_native_session_titles(&[(agent.to_string(), sid.to_string())]).get(sid).cloned()
}

/// Batch version of `lookup_native_session_title` that delegates batch reads to each transcript plugin.
pub fn lookup_native_session_titles(pairs: &[(String, String)]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if pairs.is_empty() {
        return out;
    }

    let mut groups:HashMap<String,Vec<String>>=HashMap::new();
    for (agent, sid) in pairs {
        let sid=sid.trim();
        if sid.is_empty(){continue}
        groups.entry(agent.clone()).or_default().push(sid.to_owned());
    }
    for (agent,sids) in groups {
        let Some(reg)=transcript_spec(&agent)else{continue};
        let titles:HashMap<String,String>=call(&reg,"titles",json!({"agent":agent,"sessions":sids})).unwrap_or_default();
        out.extend(titles);
    }
    out
}

/// Use existing transcript metadata only; no directory traversal, transcript
/// reads, or refresh. Scope the predicate before cloning. Callers must label
/// this as a cache, not an exhaustive or live inventory.
pub(super) fn cached_history_sessions(
    matches: impl Fn(&HistorySession) -> bool,
    limit: usize,
) -> Vec<HistorySession> {
    let Ok(cache) = META_CACHE.lock() else { return Vec::new(); };
    let mut rows: Vec<_> = cache.values()
        .map(|(_, entry)| entry)
        .filter(|entry| transcript_spec(&format_for_owner(&entry.agent)).is_some() && !is_internal_session_cwd(&entry.cwd) && matches(entry))
        .collect();
    rows.sort_by(|a,b| b.updated_at.cmp(&a.updated_at));
    rows.into_iter().take(limit).cloned().collect()
}

/// List past conversations from every installed agent's session store.
pub fn list_history_sessions(agent_filter: Option<&str>, limit: usize) -> Vec<HistorySession> {
    list_managed_history(agent_filter, limit, |_| {})
}

pub(super) fn list_managed_history(
    agent_filter: Option<&str>,
    limit: usize,
    associate: impl FnOnce(&mut [HistorySession]),
) -> Vec<HistorySession> {
    let filter = agent_filter.map(|s| {
        let trimmed = s.trim();
        crate::plugins::agents::canonical_key(trimmed)
            .map(str::to_string)
            .unwrap_or_else(|| trimmed.to_lowercase())
    });
    let mut found: Vec<HistorySession> = Vec::new();

    for reg in providers(){
        let Some(agent)=reg.manifest["agent"]["key"].as_str()else{continue};
        if filter.as_deref().is_some_and(|f|!f.is_empty()&&f!=agent){continue}
        let rows:Vec<HistorySession>=call(&reg,"list",json!({"limit":limit})).unwrap_or_default();
        for row in rows{
            if !is_internal_session_cwd(&row.cwd){found.push(row);}
        }
    }
    for store in custom_roots(){
        if filter.as_deref().is_some_and(|f|!f.is_empty()&&!store.agent.eq_ignore_ascii_case(f)){continue}
        let Some(reg)=transcript_spec(store.format)else{continue};
        let rows:Vec<HistorySession>=call(&reg,"list",json!({"root":store.root,"limit":limit})).unwrap_or_default();
        for mut row in rows{
            if is_internal_session_cwd(&row.path)||is_internal_session_cwd(&row.cwd){continue}
            row.agent=store.agent.clone();row.id=format!("{}:{}",row.agent,row.path);
            found.push(row);
        }
    }
    if let Ok(mut cache)=META_CACHE.lock(){
        for row in &found{
            cache.insert(PathBuf::from(&row.path),(row.updated_at as u128,row.clone()));
        }
    }
    found.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    // Use a current registry snapshot even when the walk started before
    // the first native ID arrived. Keep these links out of the file cache.
    associate(&mut found);
    let mut found = group_members(found);
    link_segments(&mut found);
    if filter.as_deref().unwrap_or("").is_empty() {
        message_pages::index(&found);
    }
    if limit > 0 && found.len() > limit {
        found.truncate(limit);
    }
    found
}

fn normalize_fs_path(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolved
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase()
}

/// Agent/plugin that owns a session file, refusing paths outside the session roots.
/// Built-in files return the canonical agent key; custom plugin stores return the plugin id.
pub fn session_agent_for_path(path: &Path) -> Option<String> {
    session_owner_and_format_for_path(path).map(|(owner, _)| owner)
}

pub fn session_format_for_path(path: &Path) -> Option<String> {
    session_owner_and_format_for_path(path).map(|(_, format)| format)
}

fn session_owner_and_format_for_path(path: &Path) -> Option<(String, String)> {
    let candidate = normalize_fs_path(path);
    for (root, agent) in session_roots() {
        let root_norm = normalize_fs_path(&root);
        if candidate.starts_with(&format!("{root_norm}/")) {
            if let Some(t) = transcript_spec(&agent) {
                if !call(&t,"owns",json!({"path":path})).unwrap_or(false) {
                    return None;
                }
            }
            return Some((agent.clone(), agent));
        }
    }
    let custom=custom_roots();
    let (owner,format)=custom_owner_for_path(path,&custom)?;
    let root=&custom.iter().find(|s|s.agent==owner)?.root;
    let reg=transcript_spec(&format)?;
    call(&reg,"owns",json!({"path":path,"root":root})).unwrap_or(false).then_some((owner,format))
}

/// Delete a stored history transcript file, refusing paths outside the session roots.
pub fn delete_history_session(path: &Path) -> Result<(), String> {
    match session_agent_for_path(path).as_deref() {
        None => return Err("只能删除 agent 会话目录下的转录文件".to_string()),
        // Kimi's authoritative session includes state, tasks and a derived
        // session index. Removing only its wire log would corrupt the store.

        Some(owner) => {
            let reg=transcript_spec(&format_for_owner(owner)).ok_or("Transcript plugin unavailable")?;
            let root=custom_roots().into_iter().find(|s|s.agent==owner).map(|s|s.root);
            reg.call_sync("agent.transcript.delete",json!({"path":path,"root":root}))?;
        }
    }
    if let Ok(mut guard) = META_CACHE.lock() {
        guard.remove(path);
    }
    Ok(())
}

/// Identity needed to continue a stored session from its transcript file.
#[derive(Debug, Clone)]
pub struct SessionTarget {
    pub agent: String,
    pub session_id: String,
    pub cwd: String,
    pub model: Option<String>,
    pub title: String,
}

pub fn session_target(path: &Path) -> Option<SessionTarget> {
    let (owner, format) = session_owner_and_format_for_path(path)?;
    let mtime = mtime_ms(&std::fs::metadata(path).ok()?);
    let custom = custom_roots().iter().any(|s| s.agent == owner);
    let meta = if custom {
        peek_custom_history(path, &owner, &format, mtime)?
    } else {
        peek_history(path, &owner, mtime)?
    };
    Some(SessionTarget {
        agent: meta.agent,
        session_id: meta.session_id,
        cwd: meta.cwd,
        model: meta.model,
        title: meta.title,
    })
}


/// The first read fixes a byte boundary. Loading an older slice must not pull
/// in new turns already rendered from this window's in-memory send log.
#[derive(serde::Serialize)]
pub struct HistoryPage {
    pub snapshot_end: u64,
    pub byte_clipped: bool,
    pub next_limit: Option<usize>,
}

const MAX_PAGE_TURNS: usize = MAX_TURNS * 3;

pub fn load_session_path(
    path: &Path,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Option<(PaneTranscript, HistoryPage)> {
    let (owner, format) = session_owner_and_format_for_path(path)?;
    let is_custom = owner != format;
    if path.extension()?.to_str()? != "jsonl" { return None; }
    let meta = if is_custom { peek_custom_history(path, &owner, &format, mtime_ms(&std::fs::metadata(path).ok()?))? } else { peek_history(path, &owner, mtime_ms(&std::fs::metadata(path).ok()?))? };
    // When `limit` is None (default initial open), load the full conversation without
    // truncating to 400 turns; explicit `limit: Some(n)` keeps bounded paging.
    let effective_limit = limit.map(|n| n.clamp(MAX_TURNS, MAX_PAGE_TURNS));
    let max_bytes = effective_limit
        .map(|n| MAX_DETAIL_BYTES.min(4 * 1024 * 1024 * n.div_ceil(MAX_TURNS) as u64))
        .unwrap_or(u64::MAX);
    let thread_grouped = transcript_spec(&owner).is_some_and(|t| grouping(&t) == GroupingKind::ThreadId);
    let previous = if !is_custom && thread_grouped && meta.history_base.is_some() && meta.parent_thread.is_none() {
        list_history_sessions(Some(&owner),0).into_iter()
            .find(|r| r.id == meta.id).map(|r| r.previous).unwrap_or_default()
    } else { Vec::new() };
    let reg=transcript_spec(&format)?;
    let root=custom_roots().into_iter().find(|s|s.agent==owner).map(|s|s.root);
    #[derive(serde::Deserialize)]
    struct Loaded {parsed:Parsed,end:u64,clipped:bool}
    let Loaded {mut parsed,end,clipped:byte_clipped}=call(&reg,"load",json!({
        "path":path,"root":root,"previous":previous,"owner":owner,"snapshotEnd":snapshot_end,"maxBytes":max_bytes,
    }))?;
    strip_injected_context_from_turns(&mut parsed.turns);
    let total = parsed.turns.len();
    if total == 0 { return None; }
    if let Some(cap) = effective_limit {
        if total > cap {
            parsed.turns.drain(0..total - cap);
        }
    }
    let activity = activity_of(&parsed.turns, None);
    let more = effective_limit
        .is_some_and(|cap| (byte_clipped || total > cap) && cap < MAX_PAGE_TURNS);
    let transcript = PaneTranscript {
        source: format.clone(),
        session_id: Some(meta.session_id),
        path: path.to_path_buf(),
        detail: HerdrConversationDetail {
            id: String::new(),
            title: meta.title,
            agent_type: owner,
            model: parsed.model.or(meta.model),
            total_turns: total,
            turns: parsed.turns,
        },
        activity,
    };
    let page = HistoryPage {
        snapshot_end: end,
        byte_clipped,
        next_limit: more
            .then(|| effective_limit.map(|cap| (cap + MAX_TURNS).min(MAX_PAGE_TURNS)))
            .flatten(),
    };
    Some((transcript, page))
}

/// Panel-owned conversations require a verified identifier. Never borrow the
/// newest conversation in the same folder, even when a legacy row has no id.
pub fn load_chat_session_history(
    agent: &str,
    cwd: &str,
    agent_session_id: Option<&str>,
    _created_ms: u64,
    limit: Option<usize>,
    snapshot_end: Option<u64>,
) -> Option<(PaneTranscript, HistoryPage)> {
    let sid = agent_session_id.map(str::trim).filter(|s| !s.is_empty())?;
    let load_matching = |path: &Path| {
        let (transcript, page) = load_session_path(path, limit, snapshot_end)?;
        (transcript.session_id.as_deref() == Some(sid)).then_some((transcript, page))
    };
    if let Some(candidates) = custom_session_candidates(&custom_roots(), agent, sid) {
        return candidates.into_iter().find_map(|path| load_matching(&path));
    }

    candidates(agent,cwd,sid).into_iter().find_map(|path|load_matching(&path))
}
#[cfg(test)]
mod custom_transcript_tests {
    use super::*;

    #[test]
    fn custom_store_owner_matches_and_links_managed_session(){
        let dir=tempfile::tempdir().unwrap();
        let sid="fixture-session";
        let path=dir.path().join("fixture-session.jsonl");
        std::fs::write(&path, b"{\"sessionId\":\"fixture-session\",\"type\":\"user\"}\n").unwrap();
        let custom=vec![CustomTranscriptRoot{agent:"ext-test-qoder".into(),format:"claude",root:dir.path().to_owned()}];
        assert_eq!(custom_owner_for_path(&path,&custom),Some(("ext-test-qoder".into(),"claude".into())));
        assert_eq!(custom_owner_for_path(&path,&[]),None);
        let mut row=HistorySession{agent:"ext-test-qoder".into(),session_id:sid.into(),cwd:"D:/proj".into(),path:path.to_string_lossy().into_owned(),..Default::default()};
        let mut chats=vec![AgentChatSession{id:"chat-qoder-1".into(),agent:row.agent.clone(),cwd:row.cwd.clone(),agent_session_id:Some(sid.into()),..Default::default()}];
        link_managed(std::slice::from_mut(&mut row),&mut chats);
        assert_eq!(row.managed_id.as_deref(),Some("chat-qoder-1"));
    }

    #[test]
    fn custom_store_root_rejects_non_claude_or_relative_paths() {
        let abs = if cfg!(windows) { "C:/qoder/projects" } else { "/tmp/qoder/projects" };
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "pi".into(), root: abs.into(),
        }).is_err());
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "claude".into(), root: "relative/projects".into(),
        }).is_err());
        assert!(resolve_custom_root(&crate::models::TranscriptStoreSpec {
            format: "claude".into(), root: "~/custom-projects".into(),
        }).unwrap().is_absolute());
    }
}
