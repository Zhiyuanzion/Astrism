//! Worktree identity is shared by project-aware features, irrespective of installed packages.
pub mod features;
#[path="../../../packages/runtime/support/source_dirs.rs"] mod dirs;
pub(crate) use dirs::should_skip_dir;
