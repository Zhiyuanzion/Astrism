//! Iris project component architecture scanner.
//!
//! Performs syntax-based interaction analysis plus static scanning of files and
//! import/dependency edges (`js/ts/jsx/tsx`, `rs`, `py`, `go`), groups files
//! into logical architectural components, classifies layers, optionally enriches
//! Chinese summaries/relations via Magpie, and caches results in Lumen.

#[path = "features.rs"]
pub mod features;
#[path = "flow.rs"]
mod flow;
use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectArchNode {
    pub id: String,
    pub name: String,
    pub layer: String,
    pub dir: String,
    pub files: Vec<String>,
    pub file_count: usize,
    pub loc: usize,
    pub summary: String,
    pub key_exports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectArchEdge {
    pub from: String,
    pub to: String,
    pub count: usize,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectArchGraph {
    pub flow: flow::Flow,
    pub cwd: String,
    pub nodes: Vec<ProjectArchNode>,
    pub edges: Vec<ProjectArchEdge>,
    pub total_files: usize,
    pub total_loc: usize,
    pub scanned_at_ms: u64,
    pub ai_annotated: bool,
    pub dirty: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
struct ScannedFile {
    rel_path: String,
    ext: String,
    abs_path: PathBuf,
    loc: usize,
    component_id: String,
}

#[path = "../../../aureole-core/src/source_dirs.rs"]
mod dirs;
use dirs::should_skip_dir;

fn is_source_ext(ext: &str) -> bool {
    matches!(
        ext,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "rs" | "py" | "go"
    )
}

fn normalize_slashes(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

fn normalize_rel_path(path: &Path) -> String {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir => {}
            _ => {}
        }
    }
    parts.join("/")
}

fn join_rel(base_dir: &str, relative: &str) -> String {
    let combined = if base_dir.is_empty() {
        relative.to_string()
    } else {
        format!("{base_dir}/{relative}")
    };
    normalize_rel_path(Path::new(&combined))
}

fn parent_rel(rel_path: &str) -> String {
    match rel_path.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

fn walk_source_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>, truncated: &mut bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        *truncated = true;
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !name.is_empty() && !should_skip_dir(name) {
                walk_source_files(root, &path, out, truncated);
            }
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if is_source_ext(&ext) {
            out.push(path);
        }
    }
}

fn component_dir_for(rel_path: &str) -> String {
    let dir = parent_rel(rel_path);
    if dir.is_empty() {
        return "(root)".to_string();
    }
    let segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    match segs.as_slice() {
        [] => "(root)".to_string(),
        [a] => (*a).to_string(),
        [a, b] => format!("{a}/{b}"),
        [a, b, c, ..] => {
            // Keep feature/module folders grouped cleanly at 3 segments
            // (e.g. src/plugins/iris, src/scripts/views, src-tauri/src/commands).
            if matches!(*a, "src" | "src-tauri" | "app" | "packages" | "crates") {
                format!("{a}/{b}/{c}")
            } else {
                format!("{a}/{b}")
            }
        }
    }
}

fn component_display_name(dir: &str) -> String {
    if dir == "(root)" {
        return "项目根目录".to_string();
    }
    let segs: Vec<&str> = dir.split('/').collect();
    if segs.len() >= 2 && segs[segs.len() - 1] == "src" {
        return format!("{}/src", segs[segs.len() - 2]);
    }
    if segs.len() >= 3 && matches!(segs[segs.len() - 2], "plugins" | "views" | "commands") {
        return format!("{}/{}", segs[segs.len() - 2], segs[segs.len() - 1]);
    }
    segs.last().copied().unwrap_or(dir).to_string()
}

pub fn classify_layer(dir: &str, files: &[String]) -> String {
    let lower = dir.to_ascii_lowercase();
    let segs: Vec<&str> = lower.split(['/', '\\', '_', '-']).collect();

    if segs
        .iter()
        .any(|s| matches!(*s, "plugin" | "plugins" | "extension" | "extensions"))
    {
        return "plugin".to_string();
    }
    if segs.iter().any(|s| {
        matches!(
            *s,
            "view"
                | "views"
                | "ui"
                | "component"
                | "components"
                | "page"
                | "pages"
                | "screen"
                | "screens"
                | "widget"
                | "widgets"
                | "layout"
                | "layouts"
                | "frontend"
        )
    }) {
        return "ui".to_string();
    }
    if segs.iter().any(|s| {
        matches!(
            *s,
            "model"
                | "models"
                | "store"
                | "state"
                | "data"
                | "db"
                | "database"
                | "schema"
                | "migration"
                | "migrations"
                | "storage"
                | "cache"
                | "types"
                | "lumen"
                | "mirage"
        )
    }) {
        return "data".to_string();
    }
    if segs.iter().any(|s| {
        matches!(
            *s,
            "command"
                | "commands"
                | "backend"
                | "server"
                | "route"
                | "routes"
                | "handler"
                | "handlers"
                | "controller"
                | "controllers"
                | "tauri"
        )
    }) {
        return "backend".to_string();
    }
    if segs.iter().any(|s| {
        matches!(
            *s,
            "service"
                | "services"
                | "script"
                | "scripts"
                | "lib"
                | "util"
                | "utils"
                | "helper"
                | "helpers"
                | "bridge"
                | "hook"
                | "hooks"
                | "core"
                | "mcp"
                | "client"
                | "api"
        )
    }) {
        return "service".to_string();
    }

    let mut backend_votes = 0usize;
    let mut ui_votes = 0usize;
    for f in files {
        let ext = f.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "rs" | "go" | "py" => backend_votes += 1,
            "jsx" | "tsx" | "vue" | "svelte" => ui_votes += 1,
            _ => {}
        }
    }
    if backend_votes > ui_votes && backend_votes > 0 {
        "backend".to_string()
    } else if ui_votes > 0 {
        "ui".to_string()
    } else {
        "other".to_string()
    }
}

fn default_layer_label(layer: &str) -> &'static str {
    match layer {
        "ui" => "界面视图",
        "plugin" => "插件模块",
        "service" => "服务与桥接",
        "backend" => "后端逻辑",
        "data" => "数据与状态",
        _ => "通用模块",
    }
}

fn default_edge_relation(from_layer: &str, to_layer: &str) -> String {
    match (from_layer, to_layer) {
        ("ui", "service") => "调用服务".to_string(),
        ("ui", "plugin") => "交互插件".to_string(),
        ("ui", "backend") => "调用命令".to_string(),
        ("ui", "data") => "读取状态".to_string(),
        ("plugin", "data") => "持久化状态".to_string(),
        ("plugin", "service") => "调用桥接".to_string(),
        ("plugin", "backend") => "协同命令".to_string(),
        ("backend", "plugin") => "驱动插件".to_string(),
        ("backend", "data") => "读写数据".to_string(),
        ("backend", "service") => "调用服务".to_string(),
        ("service", "data") => "访问状态".to_string(),
        ("service", "backend") => "转发请求".to_string(),
        ("service", "plugin") => "调度插件".to_string(),
        _ => "依赖引用".to_string(),
    }
}

fn build_auto_summary(name: &str, layer: &str, file_count: usize, exports: &[String]) -> String {
    let layer_zh = default_layer_label(layer);
    if exports.is_empty() {
        format!("{layer_zh}「{name}」，包含 {file_count} 个源码文件。")
    } else {
        let preview: Vec<&str> = exports.iter().take(3).map(String::as_str).collect();
        format!(
            "{layer_zh}「{name}」（{file_count} 个文件），导出 {}。",
            preview.join("、")
        )
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn read_ident(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || !is_ident_start(bytes[0]) {
        return None;
    }
    let mut end = 1;
    while end < bytes.len() && is_ident_char(bytes[end]) {
        end += 1;
    }
    Some(&s[..end])
}

fn extract_quoted_specifier(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let q = bytes[i];
        if q == b'"' || q == b'\'' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == q {
                    let val = s[start..j].trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                    break;
                }
                j += 1;
            }
            i = j;
        }
        i += 1;
    }
    None
}

fn strip_line_comment(line: &str, hash_comment: bool) -> &str {
    let bytes = line.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && (in_single || in_double) {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            if hash_comment && b == b'#' {
                return &line[..i];
            }
            if !hash_comment && b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                return &line[..i];
            }
        }
        i += 1;
    }
    line
}

fn parse_js_imports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = strip_line_comment(raw, false).trim();
        if line.is_empty() {
            continue;
        }
        // import ... from "..." or export ... from "..."
        if (line.starts_with("import ") || line.starts_with("export ")) && line.contains(" from ") {
            if let Some((_, after)) = line.rsplit_once(" from ") {
                if let Some(spec) = extract_quoted_specifier(after) {
                    out.push(spec);
                }
            }
            continue;
        }
        // side-effect import: import "./foo.js"
        if let Some(rest) = line.strip_prefix("import ") {
            let trimmed = rest.trim();
            if trimmed.starts_with('"') || trimmed.starts_with('\'') {
                if let Some(spec) = extract_quoted_specifier(trimmed) {
                    out.push(spec);
                }
            }
        }
        // require("...")
        let mut search = line;
        while let Some(idx) = search.find("require(") {
            let after = &search[idx + "require(".len()..];
            if let Some(end) = after.find(')') {
                if let Some(spec) = extract_quoted_specifier(&after[..end]) {
                    out.push(spec);
                }
                search = &after[end + 1..];
            } else {
                break;
            }
        }
        // dynamic import("...")
        let mut search = line;
        while let Some(idx) = search.find("import(") {
            let after = &search[idx + "import(".len()..];
            if let Some(end) = after.find(')') {
                if let Some(spec) = extract_quoted_specifier(&after[..end]) {
                    out.push(spec);
                }
                search = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    out
}

fn parse_js_exports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = strip_line_comment(raw, false).trim();
        let Some(rest) = line.strip_prefix("export ") else {
            continue;
        };
        let mut rest = rest.trim();
        for prefix in ["default ", "async "] {
            if let Some(next) = rest.strip_prefix(prefix) {
                rest = next.trim();
            }
        }
        for kw in [
            "function ",
            "class ",
            "const ",
            "let ",
            "var ",
            "interface ",
            "type ",
        ] {
            if let Some(after) = rest.strip_prefix(kw) {
                if let Some(name) = read_ident(after.trim()) {
                    out.push(name.to_string());
                }
                break;
            }
        }
    }
    out
}

fn expand_rust_use_items(prefix: &str, body: &str, out: &mut Vec<String>) {
    let body = body.trim();
    if let Some(start) = body.find('{') {
        if let Some(end) = body.rfind('}') {
            let head = body[..start].trim().trim_end_matches("::");
            let new_prefix = if prefix.is_empty() {
                head.to_string()
            } else if head.is_empty() {
                prefix.to_string()
            } else {
                format!("{prefix}::{head}")
            };
            let inner = &body[start + 1..end];
            let mut depth = 0usize;
            let mut chunk_start = 0usize;
            for (i, ch) in inner.char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    ',' if depth == 0 => {
                        let part = inner[chunk_start..i].trim();
                        if !part.is_empty() {
                            expand_rust_use_items(&new_prefix, part, out);
                        }
                        chunk_start = i + 1;
                    }
                    _ => {}
                }
            }
            let tail = inner[chunk_start..].trim();
            if !tail.is_empty() {
                expand_rust_use_items(&new_prefix, tail, out);
            }
            return;
        }
    }
    let cleaned = body
        .split(" as ")
        .next()
        .unwrap_or(body)
        .trim()
        .trim_end_matches(';');
    if cleaned.is_empty() || cleaned == "*" || cleaned == "self" {
        if !prefix.is_empty() {
            out.push(prefix.to_string());
        }
        return;
    }
    if prefix.is_empty() {
        out.push(cleaned.to_string());
    } else {
        out.push(format!("{prefix}::{cleaned}"));
    }
}

fn parse_rust_deps(content: &str) -> (Vec<String>, Vec<String>) {
    let mut mods = Vec::new();
    let mut uses = Vec::new();
    let mut in_use_stmt = String::new();

    for raw in content.lines() {
        let line = strip_line_comment(raw, false).trim();
        if line.is_empty() {
            continue;
        }

        if !in_use_stmt.is_empty() {
            in_use_stmt.push(' ');
            in_use_stmt.push_str(line);
            if line.contains(';') {
                let stmt = std::mem::take(&mut in_use_stmt);
                let stmt = stmt.trim_end_matches(';').trim();
                expand_rust_use_items("", stmt, &mut uses);
            }
            continue;
        }

        let stripped = line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub(super) "))
            .or_else(|| line.strip_prefix("pub "))
            .unwrap_or(line)
            .trim();

        if let Some(after_mod) = stripped.strip_prefix("mod ") {
            let after_mod = after_mod.trim();
            if after_mod.ends_with(';') {
                if let Some(name) = read_ident(after_mod) {
                    mods.push(name.to_string());
                }
            }
            continue;
        }

        if let Some(after_use) = stripped.strip_prefix("use ") {
            let after_use = after_use.trim();
            if after_use.starts_with("crate::")
                || after_use.starts_with("super::")
                || after_use.starts_with("self::")
            {
                if after_use.contains(';') {
                    expand_rust_use_items("", after_use.trim_end_matches(';'), &mut uses);
                } else {
                    in_use_stmt = after_use.to_string();
                }
            }
        }
    }
    (mods, uses)
}

fn parse_rust_exports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = strip_line_comment(raw, false).trim();
        if !line.starts_with("pub ") && !line.starts_with("pub(crate) ") {
            continue;
        }
        let mut rest = line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub "))
            .unwrap_or(line)
            .trim();
        if let Some(next) = rest.strip_prefix("async ") {
            rest = next.trim();
        }
        for kw in ["fn ", "struct ", "enum ", "trait ", "mod "] {
            if let Some(after) = rest.strip_prefix(kw) {
                if let Some(name) = read_ident(after.trim()) {
                    out.push(name.to_string());
                }
                break;
            }
        }
    }
    out
}

fn parse_python_imports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let line = strip_line_comment(raw, true).trim();
        if let Some(rest) = line.strip_prefix("from ") {
            if let Some((module, names)) = rest.split_once(" import ") {
                let m = module.trim();
                if !m.is_empty() {
                    out.push(m.to_string());
                    for part in names.split(',') {
                        let name = part
                            .split(" as ")
                            .next()
                            .unwrap_or(part)
                            .trim()
                            .trim_matches(|c| c == '(' || c == ')');
                        if !name.is_empty() && name != "*" {
                            let combined = if m.ends_with('.') {
                                format!("{m}{name}")
                            } else {
                                format!("{m}.{name}")
                            };
                            out.push(combined);
                        }
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("import ") {
            for part in rest.split(',') {
                let m = part.split(" as ").next().unwrap_or(part).trim();
                if !m.is_empty() {
                    out.push(m.to_string());
                }
            }
        }
    }
    out
}

fn parse_python_exports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        if raw.starts_with(' ') || raw.starts_with('\t') {
            continue;
        }
        let line = strip_line_comment(raw, true).trim();
        for kw in ["def ", "async def ", "class "] {
            if let Some(after) = line.strip_prefix(kw) {
                if let Some(name) = read_ident(after.trim()) {
                    if !name.starts_with('_') {
                        out.push(name.to_string());
                    }
                }
                break;
            }
        }
    }
    out
}

fn parse_go_imports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for raw in content.lines() {
        let line = strip_line_comment(raw, false).trim();
        if line.is_empty() {
            continue;
        }
        if in_block {
            if line.starts_with(')') {
                in_block = false;
                continue;
            }
            if let Some(spec) = extract_quoted_specifier(line) {
                out.push(spec);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("import ") {
            let rest = rest.trim();
            if rest.starts_with('(') {
                if rest.contains(')') {
                    if let Some(spec) = extract_quoted_specifier(rest) {
                        out.push(spec);
                    }
                } else {
                    in_block = true;
                }
            } else if let Some(spec) = extract_quoted_specifier(rest) {
                out.push(spec);
            }
        }
    }
    out
}

fn parse_go_exports(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        if raw.starts_with(' ') || raw.starts_with('\t') {
            continue;
        }
        let line = strip_line_comment(raw, false).trim();
        for kw in ["func ", "type "] {
            if let Some(after) = line.strip_prefix(kw) {
                if let Some(name) = read_ident(after.trim()) {
                    if name.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) {
                        out.push(name.to_string());
                    }
                }
                break;
            }
        }
    }
    out
}

fn resolve_js_target(from_rel: &str, spec: &str, file_set: &HashSet<String>) -> Option<String> {
    if !spec.starts_with("./") && !spec.starts_with("../") {
        return None;
    }
    let clean_spec = spec.split(['?', '#']).next().unwrap_or(spec);
    let base_dir = parent_rel(from_rel);
    let resolved = join_rel(&base_dir, clean_spec);
    if file_set.contains(&resolved) {
        return Some(resolved);
    }
    for ext in ["js", "mjs", "cjs", "ts", "tsx", "jsx"] {
        let candidate = format!("{resolved}.{ext}");
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
        let index_candidate = format!("{resolved}/index.{ext}");
        if file_set.contains(&index_candidate) {
            return Some(index_candidate);
        }
    }
    None
}

fn find_rust_src_root(rel_path: &str) -> String {
    let parts: Vec<&str> = rel_path.split('/').collect();
    for i in (0..parts.len()).rev() {
        if parts[i] == "src" {
            return parts[..=i].join("/");
        }
    }
    parent_rel(rel_path)
}

fn resolve_rust_mod(from_rel: &str, mod_name: &str, file_set: &HashSet<String>) -> Option<String> {
    let file_name = from_rel.rsplit('/').next().unwrap_or(from_rel);
    let base_dir = if matches!(file_name, "mod.rs" | "lib.rs" | "main.rs") {
        parent_rel(from_rel)
    } else if let Some(stem) = file_name.strip_suffix(".rs") {
        join_rel(&parent_rel(from_rel), stem)
    } else {
        parent_rel(from_rel)
    };
    for candidate in [
        join_rel(&base_dir, &format!("{mod_name}.rs")),
        join_rel(&base_dir, &format!("{mod_name}/mod.rs")),
    ] {
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn resolve_rust_use(from_rel: &str, use_path: &str, file_set: &HashSet<String>) -> Option<String> {
    let (base_dir, tail) = if let Some(rest) = use_path.strip_prefix("crate::") {
        (find_rust_src_root(from_rel), rest)
    } else if let Some(rest) = use_path.strip_prefix("super::") {
        let p = parent_rel(from_rel);
        (parent_rel(&p), rest)
    } else if let Some(rest) = use_path.strip_prefix("self::") {
        (parent_rel(from_rel), rest)
    } else {
        return None;
    };
    let segs: Vec<&str> = tail
        .split("::")
        .filter(|s| !s.is_empty() && *s != "*" && *s != "self")
        .collect();
    if segs.is_empty() {
        return None;
    }
    for len in (1..=segs.len()).rev() {
        let sub = segs[..len].join("/");
        for candidate in [
            join_rel(&base_dir, &format!("{sub}.rs")),
            join_rel(&base_dir, &format!("{sub}/mod.rs")),
        ] {
            if file_set.contains(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn resolve_python_target(
    from_rel: &str,
    module: &str,
    file_set: &HashSet<String>,
) -> Option<String> {
    let dots = module.chars().take_while(|c| *c == '.').count();
    let rest = &module[dots..];
    let sub = rest.replace('.', "/");
    if dots > 0 {
        let mut base = parent_rel(from_rel);
        for _ in 1..dots {
            base = parent_rel(&base);
        }
        let candidates = if sub.is_empty() {
            vec![join_rel(&base, "__init__.py")]
        } else {
            vec![
                join_rel(&base, &format!("{sub}.py")),
                join_rel(&base, &format!("{sub}/__init__.py")),
            ]
        };
        for c in candidates {
            if file_set.contains(&c) {
                return Some(c);
            }
        }
        return None;
    }
    if sub.is_empty() {
        return None;
    }
    for candidate in [format!("{sub}.py"), format!("{sub}/__init__.py")] {
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }
    let suffix_py = format!("/{sub}.py");
    let suffix_init = format!("/{sub}/__init__.py");
    file_set
        .iter()
        .find(|p| p.ends_with(&suffix_py) || p.ends_with(&suffix_init))
        .cloned()
}

fn resolve_go_target(spec: &str, go_dirs: &BTreeMap<String, String>) -> Option<String> {
    let clean = spec.trim().trim_end_matches('/');
    if clean.is_empty() {
        return None;
    }
    if let Some(comp) = go_dirs.get(clean) {
        return Some(comp.clone());
    }
    for (dir, comp) in go_dirs {
        if !dir.is_empty() && clean.ends_with(&format!("/{dir}")) {
            return Some(comp.clone());
        }
    }
    None
}

/// Statically scan `cwd` and produce a component-level architecture graph.
pub fn scan_project_architecture(cwd: &Path) -> Result<ProjectArchGraph, String> {
    if !cwd.is_dir() {
        return Err(format!("项目目录不存在: {}", cwd.display()));
    }
    let mut raw_paths = Vec::new();
    let mut truncated = false;
    walk_source_files(cwd, cwd, &mut raw_paths, &mut truncated);

    let mut scanned = Vec::with_capacity(raw_paths.len());
    let mut file_to_comp: HashMap<String, String> = HashMap::new();
    let mut file_set: HashSet<String> = HashSet::new();
    let mut go_dirs: BTreeMap<String, String> = BTreeMap::new();
    let mut total_loc = 0usize;

    for abs_path in raw_paths {
        let Ok(rel) = abs_path.strip_prefix(cwd) else {
            continue;
        };
        let rel_path = normalize_slashes(&rel.to_string_lossy());
        let Ok(content) = fs::read_to_string(&abs_path) else {
            truncated = true;
            continue;
        };
        if content.contains('\0') {
            truncated = true;
            continue;
        }
        let ext = abs_path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let loc = content.lines().filter(|l| !l.trim().is_empty()).count();
        let comp_id = component_dir_for(&rel_path);
        total_loc += loc;
        file_to_comp.insert(rel_path.clone(), comp_id.clone());
        file_set.insert(rel_path.clone());
        if ext == "go" {
            go_dirs
                .entry(parent_rel(&rel_path))
                .or_insert_with(|| comp_id.clone());
        }
        scanned.push(ScannedFile {
            rel_path,
            ext,
            abs_path,
            loc,
            component_id: comp_id,
        });
    }

    struct CompAcc {
        files: Vec<String>,
        loc: usize,
        exports: BTreeSet<String>,
    }
    let mut comps: BTreeMap<String, CompAcc> = BTreeMap::new();
    let mut edge_counts: BTreeMap<(String, String), usize> = BTreeMap::new();

    for file in &scanned {
        let acc = comps
            .entry(file.component_id.clone())
            .or_insert_with(|| CompAcc {
                files: Vec::new(),
                loc: 0,
                exports: BTreeSet::new(),
            });
        acc.files.push(file.rel_path.clone());
        acc.loc += file.loc;

        // Keep only one source file in memory at a time.
        let Ok(content) = fs::read_to_string(&file.abs_path) else {
            truncated = true;
            continue;
        };
        let mut target_comps = Vec::new();
        match file.ext.as_str() {
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => {
                for exp in parse_js_exports(&content) {
                    acc.exports.insert(exp);
                }
                for spec in parse_js_imports(&content) {
                    if let Some(target_file) = resolve_js_target(&file.rel_path, &spec, &file_set) {
                        if let Some(tc) = file_to_comp.get(&target_file) {
                            target_comps.push(tc.clone());
                        }
                    }
                }
            }
            "rs" => {
                for exp in parse_rust_exports(&content) {
                    acc.exports.insert(exp);
                }
                let (mods, uses) = parse_rust_deps(&content);
                for m in mods {
                    if let Some(target_file) = resolve_rust_mod(&file.rel_path, &m, &file_set) {
                        if let Some(tc) = file_to_comp.get(&target_file) {
                            target_comps.push(tc.clone());
                        }
                    }
                }
                for u in uses {
                    if let Some(target_file) = resolve_rust_use(&file.rel_path, &u, &file_set) {
                        if let Some(tc) = file_to_comp.get(&target_file) {
                            target_comps.push(tc.clone());
                        }
                    }
                }
            }
            "py" => {
                for exp in parse_python_exports(&content) {
                    acc.exports.insert(exp);
                }
                for m in parse_python_imports(&content) {
                    if let Some(target_file) = resolve_python_target(&file.rel_path, &m, &file_set)
                    {
                        if let Some(tc) = file_to_comp.get(&target_file) {
                            target_comps.push(tc.clone());
                        }
                    }
                }
            }
            "go" => {
                for exp in parse_go_exports(&content) {
                    acc.exports.insert(exp);
                }
                for spec in parse_go_imports(&content) {
                    if let Some(tc) = resolve_go_target(&spec, &go_dirs) {
                        target_comps.push(tc);
                    }
                }
            }
            _ => {}
        }

        for to_comp in target_comps {
            if to_comp != file.component_id {
                *edge_counts
                    .entry((file.component_id.clone(), to_comp))
                    .or_insert(0) += 1;
            }
        }
    }

    let mut layer_map: HashMap<String, String> = HashMap::new();
    let mut nodes = Vec::with_capacity(comps.len());
    for (dir, mut acc) in comps {
        acc.files.sort();
        let file_count = acc.files.len();
        let layer = classify_layer(&dir, &acc.files);
        let name = component_display_name(&dir);
        let key_exports: Vec<String> = acc.exports.into_iter().collect();
        let summary = build_auto_summary(&name, &layer, file_count, &key_exports);
        layer_map.insert(dir.clone(), layer.clone());
        nodes.push(ProjectArchNode {
            id: dir.clone(),
            name,
            layer,
            dir,
            files: acc.files,
            file_count,
            loc: acc.loc,
            summary,
            key_exports,
        });
    }

    let layer_rank = |layer: &str| match layer {
        "ui" => 0,
        "plugin" => 1,
        "service" => 2,
        "backend" => 3,
        "data" => 4,
        _ => 5,
    };
    nodes.sort_by(|a, b| {
        layer_rank(&a.layer)
            .cmp(&layer_rank(&b.layer))
            .then_with(|| b.file_count.cmp(&a.file_count))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut edges = Vec::with_capacity(edge_counts.len());
    for ((from, to), count) in edge_counts {
        let from_layer = layer_map.get(&from).map(String::as_str).unwrap_or("other");
        let to_layer = layer_map.get(&to).map(String::as_str).unwrap_or("other");
        edges.push(ProjectArchEdge {
            from,
            to,
            count,
            relation: default_edge_relation(from_layer, to_layer),
        });
    }
    edges.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.from.cmp(&b.from)));

    let flow = flow::analyze(&scanned, &file_set);
    Ok(ProjectArchGraph {
        flow,
        cwd: cwd.to_string_lossy().into_owned(),
        total_files: scanned.len(),
        total_loc,
        nodes,
        edges,
        scanned_at_ms: now_ms(),
        ai_annotated: false,
        dirty: false,
        truncated,
    })
}

fn extract_json_object(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() {
            return Some(v);
        }
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end]).ok()
}

async fn annotate_with_ai(graph: &mut ProjectArchGraph) {
    if graph.nodes.is_empty() {
        return;
    }
    let node_lines: Vec<Value> = graph
        .nodes
        .iter()
        .map(|n| {
            json!({
                "id": n.id,
                "name": n.name,
                "layer": n.layer,
                "file_count": n.file_count,
                "exports": n.key_exports,
            })
        })
        .collect();
    let edge_lines: Vec<Value> = graph
        .edges
        .iter()
        .map(|e| json!({ "from": e.from, "to": e.to, "count": e.count }))
        .collect();

    let system_prompt = "你是软件架构分析师。请基于静态扫描出的组件列表和依赖边，为每个组件给出简洁准确的中文职责说明（15-36字），并为每条边给出2-6字的中文关系标签。只输出严格 JSON，格式：{\"nodes\":{\"<id>\":\"<中文职责>\"},\"edges\":[{\"from\":\"<id>\",\"to\":\"<id>\",\"relation\":\"<关系>\"}]}。不要输出 markdown 解释。";
    let Ok(model) = selected_model().await else {
        return;
    };
    if model.trim().is_empty() {
        return;
    }
    let info = host("model.info", json!({"model":model}))
        .await
        .unwrap_or_default();
    // Preserve the same per-page tool budget used by the original scanner.
    let budget = info["contextWindow"]
        .as_u64()
        .map(|n| n as usize)
        .unwrap_or(96_000)
        / 2;
    let mut nodes = node_lines.into_iter().peekable();
    let mut edges = edge_lines.into_iter().peekable();
    while nodes.peek().is_some() || edges.peek().is_some() {
        let mut page_nodes = Vec::new();
        let mut page_edges = Vec::new();
        let mut size = system_prompt.len();
        for (source, page) in [(&mut nodes, &mut page_nodes), (&mut edges, &mut page_edges)] {
            while let Some(item) = source.peek() {
                let len = item.to_string().len();
                if size.saturating_add(len) > budget && size > system_prompt.len() {
                    break;
                }
                size = size.saturating_add(len);
                page.push(source.next().expect("peeked item"));
            }
        }
        let messages = vec![
            json!({ "role": "system", "content": system_prompt }),
            json!({ "role": "user", "content": json!({
                "nodes": page_nodes, "edges": page_edges,
            }).to_string() }),
        ];
        let reply = match model_chat(&model, messages).await {
            Ok(text) => text,
            Err(_) => break,
        };
        let Some(parsed) = extract_json_object(&reply) else {
            break;
        };
        apply_ai_annotation(graph, &parsed);
    }
}

fn apply_ai_annotation(graph: &mut ProjectArchGraph, parsed: &Value) {
    let mut applied = false;
    if let Some(node_map) = parsed.get("nodes").and_then(Value::as_object) {
        for node in &mut graph.nodes {
            if let Some(desc) = node_map
                .get(&node.id)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                node.summary = desc.to_owned();
                applied = true;
            }
        }
    }
    if let Some(edge_arr) = parsed.get("edges").and_then(Value::as_array) {
        let mut labels: HashMap<(String, String), String> = HashMap::new();
        for item in edge_arr {
            let Some(from) = item.get("from").and_then(Value::as_str) else {
                continue;
            };
            let Some(to) = item.get("to").and_then(Value::as_str) else {
                continue;
            };
            let Some(rel) = item
                .get("relation")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            labels.insert((from.to_string(), to.to_string()), rel.to_owned());
        }
        for edge in &mut graph.edges {
            if let Some(rel) = labels.get(&(edge.from.clone(), edge.to.clone())) {
                edge.relation = rel.clone();
                applied = true;
            }
        }
    }
    if applied {
        graph.ai_annotated = true;
    }
}

// Keep the function graph out of the Lumen state that is read and rewritten
// on ordinary workspace updates. A missing, stale or incompatible sidecar is
// simply a cache miss.
fn flow_path(config: &Path, cwd: &str) -> Option<PathBuf> {
    Some(
        config
            .parent()?
            .join("lumen")
            .join("flows")
            .join(format!("{}.json", project_hash(cwd))),
    )
}
async fn cached_graph(config: &Path, cwd: &str) -> Option<Value> {
    let mut cached = service("lumen", "project.state", json!({"cwd":cwd}))
        .await
        .ok()?["arch_cache"]
        .clone();
    if cached["dirty"] == true || !cached["nodes"].is_array() {
        return None;
    }
    let bytes = fs::read(flow_path(config, cwd)?).ok()?;
    let mut data: Value = serde_json::from_slice(&bytes).ok()?;
    if data["scanned_at_ms"] != cached["scanned_at_ms"]
        || data["flow"]["version"].as_u64() != Some(flow::VERSION)
        || !data["flow"]["points"].is_array()
        || !data["flow"]["links"].is_array()
    {
        return None;
    }
    cached["flow"] = data["flow"].take();
    Some(cached)
}
async fn cache_graph(config: &Path, cwd: &str, graph: &ProjectArchGraph) {
    let Some(path) = flow_path(config, cwd) else {
        return;
    };
    if fs::create_dir_all(path.parent().unwrap()).is_err() {
        return;
    }
    let Ok(bytes) =
        serde_json::to_vec(&json!({"scanned_at_ms":graph.scanned_at_ms,"flow":graph.flow}))
    else {
        return;
    };
    if crate::write_atomic(&path, &bytes).is_err() {
        return;
    }
    let mut meta = serde_json::to_value(graph).unwrap_or_default();
    if let Some(obj) = meta.as_object_mut() {
        obj.remove("flow");
    }
    let _ = service("lumen", "archiveGraph", json!({"cwd":cwd,"graph":meta})).await;
}

pub async fn iris_scan_project_arch(
    cwd: String,
    force_refresh: Option<bool>,
    use_ai: Option<bool>,
) -> Result<Value, String> {
    let trimmed = cwd.trim().to_string();
    if trimmed.is_empty() {
        return Err("项目路径不能为空".to_string());
    }
    let force = force_refresh.unwrap_or(false);
    let ai = use_ai.unwrap_or(false);

    let config = config_path()?.to_owned();
    if !force && !ai {
        let (cfg, dir) = (config.clone(), trimmed.clone());
        if let Some(graph) = cached_graph(&cfg, &dir).await {
            return Ok(graph);
        }
    }

    let scan_path = PathBuf::from(&trimmed);
    let mut graph = tokio::task::spawn_blocking(move || scan_project_architecture(&scan_path))
        .await
        .map_err(|e| format!("扫描项目架构失败: {e}"))??;

    if ai {
        annotate_with_ai(&mut graph).await;
    }

    cache_graph(&config, &trimmed, &graph).await;
    serde_json::to_value(graph).map_err(|e| e.to_string())
}
