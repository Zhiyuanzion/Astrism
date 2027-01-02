//! Worktree identity is shared by project-aware features, irrespective of installed packages.
pub mod features;
use aureole_core::source_dirs as dirs;
pub(crate) use dirs::should_skip_dir;
