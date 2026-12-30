//! Project discovery only enumerates filenames and launchers. It never executes
//! a repository program. Local launchers require an explicit scoped opt-in.
use super::{command_cwd, configured_for, executable, in_path, program_for, servers, Server};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::{Path, PathBuf}};

struct Builtin {
    language: &'static str,
    extensions: &'static [&'static str],
    program: &'static str,
    args: &'static [&'static str],
    install: &'static str,
}

impl Builtin {
    fn server(&self, extensions: Vec<String>) -> Server {
        Server {
            language: self.language.into(),
            extensions,
            program: self.program.into(),
            workspace: String::new(),
            args: self.args.iter().map(|s| (*s).into()).collect(),
        }
    }
}

const TS: &str = "npm install -g typescript@6 typescript-language-server";
const CLANG: &str = "安装 LLVM 的 clangd，确保 clangd 在 PATH 中";
const STDIO: &[&str] = &["--stdio"];
const BUILTINS: &[Builtin] = &[
    Builtin { language: "rust", extensions: &["rs"], program: "rust-analyzer", args: &[], install: "rustup component add rust-analyzer" },
    Builtin { language: "python", extensions: &["py","pyi"], program: "pyright-langserver", args: STDIO, install: "npm install -g pyright" },
    Builtin { language: "go", extensions: &["go"], program: "gopls", args: &[], install: "go install golang.org/x/tools/gopls@latest" },
    Builtin { language: "typescript", extensions: &["ts","mts","cts"], program: "typescript-language-server", args: STDIO, install: TS },
    Builtin { language: "typescriptreact", extensions: &["tsx"], program: "typescript-language-server", args: STDIO, install: TS },
    Builtin { language: "javascript", extensions: &["js","mjs","cjs"], program: "typescript-language-server", args: STDIO, install: TS },
    Builtin { language: "javascriptreact", extensions: &["jsx"], program: "typescript-language-server", args: STDIO, install: TS },
    Builtin { language: "c", extensions: &["c"], program: "clangd", args: &[], install: CLANG },
    Builtin { language: "cpp", extensions: &["h","cc","cpp","cxx","hpp","hh","hxx"], program: "clangd", args: &[], install: CLANG },
    Builtin { language: "lua", extensions: &["lua"], program: "lua-language-server", args: &[], install: "安装 Lua Language Server 并把 lua-language-server 加入 PATH" },
    Builtin { language: "shellscript", extensions: &["sh","bash"], program: "bash-language-server", args: &["start"], install: "npm install -g bash-language-server" },
    Builtin { language: "json", extensions: &["json"], program: "vscode-json-language-server", args: STDIO, install: "npm install -g vscode-langservers-extracted" },
    Builtin { language: "yaml", extensions: &["yaml","yml"], program: "yaml-language-server", args: STDIO, install: "npm install -g yaml-language-server" },
];

pub(super) fn installed_server(ext: &str) -> Option<Server> {
    let spec = BUILTINS.iter().find(|s| s.extensions.contains(&ext))?;
    in_path(spec.program)?;
    Some(spec.server(vec![ext.into()]))
}

fn local_launcher(root: &Path, name: &str) -> Option<PathBuf> {
    let suffixes: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat", ".com"] } else { &[""] };
    for dir in ["node_modules/.bin", ".venv/Scripts", ".venv/bin", "venv/Scripts", "venv/bin"] {
        for suffix in suffixes {
            let path = Path::new(dir).join(format!("{name}{suffix}"));
            if executable(&root.join(&path)) { return Some(path); }
        }
    }
    None
}

fn project_extensions(root: &Path) -> (BTreeSet<String>, bool) {
    let mut dirs = vec![root.to_owned()];
    let mut extensions = BTreeSet::new();
    let mut partial = false;
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else { partial = true; continue };
        for entry in entries {
            let Ok(entry) = entry else { partial = true; continue };
            let Ok(kind) = entry.file_type() else { partial = true; continue };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                if !crate::commands::project_arch::should_skip_dir(&name)
                    && !matches!(&*name,"vendor"|".hg"|".svn"|".yarn"|".pnpm-store") {
                    dirs.push(entry.path());
                }
            } else if kind.is_file() {
                if let Some(ext) = Path::new(&*name).extension().and_then(|s| s.to_str()) {
                    extensions.insert(ext.to_ascii_lowercase());
                }
                match &*name {
                    "Cargo.toml" => extensions.insert("rs".into()),
                    "pyproject.toml" | "requirements.txt" => extensions.insert("py".into()),
                    "go.mod" => extensions.insert("go".into()),
                    "tsconfig.json" => extensions.insert("ts".into()),
                    "jsconfig.json" => extensions.insert("js".into()),
                    _ => false,
                };
            }
        }
    }
    (extensions, partial)
}

pub(super) fn report(root: &Path, raw: &str) -> Result<Value, String> {
    let (mut extensions, partial) = project_extensions(root);
    let entries = servers(raw)?;
    let mut rows = Vec::new();
    let mut suggested = Vec::new();
    let mut others = BTreeSet::new();
    let mut relevant = BTreeSet::new();
    // Resolve each extension with the same precedence used by the Agent tool.
    for server in &entries {
        let matched: Vec<_> = extensions.iter().filter(|ext|
            configured_for(&entries, root, ext).is_some_and(|s| std::ptr::eq(s, server))
        ).cloned().collect();
        if matched.is_empty() { continue; }
        for ext in &matched { extensions.remove(ext); }
        let path = program_for(server,root);
        let source = if path.is_absolute() && executable(&path) { "configured" } else { "broken" };
        let spec = BUILTINS.iter().find(|s| s.language == server.language);
        if let Some(spec) = spec { relevant.insert(spec.program); }
        rows.push(json!({"language":server.language,"extensions":matched,"path":command_cwd(&path.to_string_lossy()),
            "source":source,"workspace":server.workspace,"install":spec.map(|s|s.install)}));
    }
    for spec in BUILTINS {
        let matched: Vec<_> = spec.extensions.iter().filter(|e| extensions.contains(**e)).map(|s| (*s).to_owned()).collect();
        let path = in_path(spec.program);
        if matched.is_empty() {
            if path.is_some() { others.insert(spec.program); }
            continue;
        }
        relevant.insert(spec.program);
        let mut server = spec.server(matched);
        let (source, path) = if let Some(path) = path {
            ("path", path)
        } else if let Some(relative) = local_launcher(root, spec.program) {
            server.workspace = command_cwd(&root.to_string_lossy()).to_string_lossy().into_owned();
            server.program = relative.to_string_lossy().into_owned();
            ("project", root.join(relative))
        } else { ("missing", PathBuf::from(spec.program)) };
        let suggestion = (source != "missing").then_some(suggested.len());
        rows.push(json!({"language":spec.language,"extensions":server.extensions,
            "path":command_cwd(&path.to_string_lossy()),"source":source,"install":spec.install,
            "workspace":server.workspace,"suggestion":suggestion}));
        if suggestion.is_some() { suggested.push(server); }
    }
    others.retain(|p| !relevant.contains(p));
    Ok(json!({"rows":rows,"suggested":suggested,"other":others,"raw":raw,"partial":partial}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_reuses_scoped_launchers_when_opening_a_subdirectory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let child = root.join("child");
        fs::create_dir_all(child.join("node_modules")).unwrap();
        fs::write(child.join("main.ts"), "").unwrap();
        fs::write(child.join("dep.mts"), "").unwrap();
        fs::write(child.join("node_modules/ignored.jsx"), "").unwrap();
        fs::create_dir(root.join("bin")).unwrap();
        let launcher = root.join("bin/launcher.exe");
        fs::write(&launcher, "").unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let raw=json!([
            {"language":"typescript","extensions":["ts"],"program":"unavailable"},
            {"language":"typescript","extensions":["ts","mts"],"workspace":root,"program":"bin/launcher.exe"}
        ]).to_string();
        let report=report(&child,&raw).unwrap();
        assert_eq!(report["rows"].as_array().unwrap().len(),1);
        assert_eq!(report["rows"][0]["source"],"configured");
        assert_eq!(report["rows"][0]["extensions"],json!(["mts","ts"]));
        assert_eq!(report["suggested"],json!([]));
    }
}
