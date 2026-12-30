//! Detect project commands from conventional manifests without running code.
//! Only fixed script names and validated file names are interpolated.
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Default, Serialize)]
pub struct ProjectCommands {
    run: Option<String>,
    build: Option<String>,
    test: Option<String>,
    debug: Option<String>,
    debug_hint: String,
}

fn manifest(path: &Path) -> Option<String> {
    use std::io::Read;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(2 * 1024 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

impl ProjectCommands {
    fn add(&mut self, run: &str, build: &str, test: &str) {
        for (slot, value) in [
            (&mut self.run, run),
            (&mut self.build, build),
            (&mut self.test, test),
        ] {
            if !value.is_empty() && slot.is_none() {
                *slot = Some(value.into())
            }
        }
    }
    fn debugger(&mut self, cmd: Option<String>, hint: &str) {
        if self.debug.is_none() && (cmd.is_some() || self.debug_hint.is_empty()) {
            self.debug = cmd;
            self.debug_hint = hint.into();
        }
    }
}

pub(super) fn detect(cwd: &Path) -> ProjectCommands {
    discover(cwd, |program| {
        crate::commands::aureole_agent::lsp::in_path(program).is_some()
    })
}
fn discover(cwd: &Path, installed: impl Fn(&str) -> bool) -> ProjectCommands {
    let mut out = ProjectCommands::default();
    let file = |name: &str| cwd.join(name).is_file();
    let then = if cfg!(windows) {
        "; if (!$?) { exit 1 }; "
    } else {
        " && "
    };
    if let Some(pkg) = manifest(&cwd.join("package.json"))
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
    {
        let declared = pkg["packageManager"]
            .as_str()
            .unwrap_or("")
            .split('@')
            .next()
            .unwrap_or("");
        let manager = match declared {
            "pnpm" | "npm" | "yarn" | "bun" => declared,
            _ if file("pnpm-lock.yaml") => "pnpm",
            _ if file("yarn.lock") => "yarn",
            _ if file("bun.lockb") || file("bun.lock") => "bun",
            _ => "npm",
        };
        let shim = if cfg!(windows) && manager != "bun" {
            ".cmd"
        } else {
            ""
        };
        let script = |names: &[&str]| {
            names
                .iter()
                .find(|&&name| {
                    pkg["scripts"][name]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
                })
                .map(|name| format!("{manager}{shim} run {name}"))
        };
        out.run = script(&["dev", "start", "serve"]);
        out.build = script(&["build"]);
        out.test = script(&["test"]);
        if let Some(debug) = script(&["debug"]) {
            out.debugger(
                Some(debug),
                "使用 package.json 的 debug 脚本，调试器由项目决定。",
            );
        } else {
            let entry = pkg["main"]
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b))
                        && !s.starts_with(['/', '-'])
                        && !s.split('/').any(|p| p == "..")
                        && file(s)
                })
                .or_else(|| {
                    [
                        "index.js",
                        "server.js",
                        "src/index.js",
                        "app.js",
                        "index.mjs",
                    ]
                    .into_iter()
                    .find(|s| file(s))
                });
            if let Some(entry) = entry {
                out.run.get_or_insert_with(|| format!("node {entry}"));
                out.debugger(installed("node").then(||format!("node inspect {entry}")),"使用 Node.js 内置调试器。输入 cont、next、repl，未安装时请将 Node.js 加入 PATH。");
            } else {
                out.debugger(
                    None,
                    "可在 package.json 添加 debug 脚本，或指定 node inspect 入口文件。",
                );
            }
        }
    }
    for (name, suffix, bin_dir) in [
        ("Cargo.toml", "", "target/debug"),
        (
            "src-tauri/Cargo.toml",
            " --manifest-path src-tauri/Cargo.toml",
            "src-tauri/target/debug",
        ),
    ] {
        if !file(name) {
            continue;
        }
        out.add(
            &format!("cargo run{suffix}"),
            &format!("cargo build{suffix}"),
            &format!("cargo test{suffix}"),
        );
        let package =
            manifest(&cwd.join(name)).and_then(|raw| raw.parse::<toml_edit::DocumentMut>().ok());
        let binary = package
            .as_ref()
            .and_then(|doc| doc.get("package"))
            .and_then(|pkg| pkg.get("default-run").or_else(|| pkg.get("name")))
            .and_then(|s| s.as_str())
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            });
        let command = binary.and_then(|bin| {
            let debug = ["lldb", "gdb"].into_iter().find(|p| installed(p))?;
            let exe = std::env::consts::EXE_SUFFIX;
            Some(format!(
                "cargo build{suffix} --bin {bin}{then}{debug} ./{bin_dir}/{bin}{exe}"
            ))
        });
        out.debugger(
            command,
            "需要 LLDB 或 GDB 和可执行目标。多目标包或自定义 target-dir 请指定命令。",
        );
        break;
    }
    if file("go.mod") {
        out.add("go run .", "go build ./...", "go test ./...");
        out.debugger(
            installed("dlv").then(|| "dlv debug .".into()),
            "使用 Delve。运行 go install github.com/go-delve/delve/cmd/dlv@latest 并加入 PATH。",
        );
    }
    let entry = ["main.py", "app.py", "src/main.py", "__main__.py"]
        .into_iter()
        .find(|p| file(p));
    if entry.is_some()
        || [
            "pyproject.toml",
            "pytest.ini",
            "requirements.txt",
            "setup.py",
        ]
        .iter()
        .any(|p| file(p))
    {
        let local = if cfg!(windows) {
            r".\.venv\Scripts\python.exe"
        } else {
            "./.venv/bin/python"
        };
        let found = file(local).then_some(local).or_else(|| {
            ["python", "python3", "py"]
                .into_iter()
                .find(|p| installed(p))
        });
        let python = found.unwrap_or("python");
        let run = entry.map(|p| format!("{python} {p}")).unwrap_or_default();
        let build = if file("pyproject.toml") {
            format!("{python} -m build")
        } else {
            String::new()
        };
        out.add(&run, &build, &format!("{python} -m pytest"));
        out.debugger(
            found.zip(entry).map(|(py, p)| format!("{py} -m pdb {p}")),
            "需要 Python 和脚本入口，如 python -m pdb main.py。输入 b 行号、n、c 或 q。",
        );
    }
    let gradle = if cfg!(windows) {
        r".\gradlew.bat"
    } else {
        "./gradlew"
    };
    if file(gradle) || file("build.gradle") || file("build.gradle.kts") {
        let gradle = if file(gradle) { gradle } else { "gradle" };
        out.add(
            &format!("{gradle} run"),
            &format!("{gradle} build"),
            &format!("{gradle} test"),
        );
    }
    if file("pom.xml") {
        let mvn = if cfg!(windows) {
            r".\mvnw.cmd"
        } else {
            "./mvnw"
        };
        let mvn = if file(mvn) { mvn } else { "mvn" };
        out.add("", &format!("{mvn} compile"), &format!("{mvn} test"));
    }
    if file("CMakeLists.txt") {
        let configure = if file("build/CMakeCache.txt") {
            String::new()
        } else {
            format!("cmake -S . -B build{then}")
        };
        out.add(
            "",
            &format!("{configure}cmake --build build"),
            "ctest --test-dir build --output-on-failure",
        );
    } else if file("Makefile") || file("makefile") {
        out.add("", "make", "make test");
    }
    if fs::read_dir(cwd).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            matches!(
                e.path().extension().and_then(|s| s.to_str()),
                Some("csproj" | "fsproj" | "sln" | "slnx")
            )
        })
    }) {
        out.add("dotnet run", "dotnet build", "dotnet test");
    }
    out.debugger(
        None,
        "请填写实际调试器命令，如 python -m pdb main.py、node inspect index.js 或 gdb 可执行文件。",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_manifests_without_interpolating_script_contents() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("package.json"),r#"{"packageManager":"pnpm@10","scripts":{"dev":"echo copied","test":"custom-test"},"main":"a;bad.js"}"#).unwrap();
        fs::write(root.join("go.mod"), "module fixture").unwrap();
        let tasks = discover(root, |p| p == "dlv" || p == "node");
        let shim = if cfg!(windows) { ".cmd" } else { "" };
        assert_eq!(tasks.run.unwrap(), format!("pnpm{shim} run dev"));
        assert_eq!(tasks.test.unwrap(), format!("pnpm{shim} run test"));
        assert_eq!(tasks.build.unwrap(), "go build ./...");
        assert_eq!(tasks.debug.unwrap(), "dlv debug .");
    }
}
