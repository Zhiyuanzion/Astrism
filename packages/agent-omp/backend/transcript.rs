use astrism_adapter_runtime::transcript::*;
use serde_json::Value;
use std::path::{Path,PathBuf};

pub(super) fn parse(text: &str) -> Parsed { crate::pi_transcript::parse(text) }

fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".omp/agent/sessions")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "omp", mtime, true, shared_history_record, parse)?;
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 8, out); }
fn accepts(path: &Path) -> bool { path.file_name().is_none_or(|v| v != "changes.jsonl") }
fn find_chat_session(sid: &str, cwd: &str) -> Vec<PathBuf> {
    pi_session_paths("omp", cwd, sid)
}
pub const SPEC: TranscriptSpec = TranscriptSpec { root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None, terminal_markers: &["@oh-my-pi", "oh-my-pi"], terminal_stems: &["omp"], owns_path: default_owns_path, delete_file: default_delete_file, native_titles: None, find_chat_session: find_chat_session, prose_line: crate::pi_transcript::prose_pi_line, grouping: GroupingKind::Directory, stem_member_name: true, preferred_read_path: default_read_path };
