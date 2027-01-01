pub(crate) fn should_skip_dir(name: &str) -> bool {
    if matches!(
        name,
        ".git"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | ".next"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".turbo"
            | ".cache"
            | "coverage"
            | ".idea"
            | ".vscode"
    ) {
        return true;
    }
    name.starts_with("target-")
}
