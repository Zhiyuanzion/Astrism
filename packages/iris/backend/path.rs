use crate::normalize_cwd;
use sha2::{Digest, Sha256};
pub fn project_hash(cwd: &str) -> String {
    let normalized = normalize_cwd(cwd);
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}
