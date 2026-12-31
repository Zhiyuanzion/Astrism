use super::*;

pub(super) fn parse(text: &str) -> Parsed { pi_transcript::parse(text) }

fn root() -> Option<PathBuf> { home_dir().map(|home| home.join(".omp/agent/sessions")) }
fn peek(path: &Path, mtime: u128) -> Option<HistorySession> {
    let row = peek_json_history(path, "omp", mtime, true, shared_history_record)?;
    Some(row)
}
fn collect_provider(root: &Path, _: usize, out: &mut Vec<PathBuf>) { collect_jsonl(root, 0, 8, out); }
fn accepts(path: &Path) -> bool { path.file_name().is_none_or(|v| v != "changes.jsonl") }
pub const SPEC: TranscriptSpec = TranscriptSpec {
    root, parse, peek, collect: collect_provider, accepts: accepts, titles: no_titles, find: None,
};
