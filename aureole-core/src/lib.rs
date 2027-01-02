//! Reusable Aureole runtime primitives. No desktop framework dependency.
use std::sync::atomic::{AtomicU64, Ordering};
pub mod transcript;
pub mod command;
pub mod hashline;
pub mod path;
pub mod project_member;
// Keep the previous complete file if the new data cannot be written.
pub fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::write(&tmp, contents).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}


pub static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

pub mod lsp;
pub mod process_tree;
pub mod source_dirs;

pub mod model;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod state;
pub mod questions;

pub fn now_ms()->u64{
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

pub mod workspace_path;

pub mod conversation;
pub mod source_tools;
pub mod tools;

pub mod skills;

pub mod runtime;
