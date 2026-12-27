//! Static, source-linked interactions. Importing a file alone never adds a call.
use super::*;
use tree_sitter::{Node, Parser};
pub(super) const VERSION: u64 = 2;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Flow {
    version: u64,
    points: Vec<Point>,
    links: Vec<Link>,
    partial: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Point {
    name: String,
    file: String,
    line: usize,
    kind: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Link {
    from: usize,
    to: usize,
    line: usize,
    kind: String,
}
struct Call {
    owner: usize,
    path: String,
    line: usize,
    literal: Option<String>,
}
#[derive(Default)]
struct Index {
    flow: Flow,
    names: HashMap<String, Vec<usize>>,
    calls: Vec<Call>,
    listeners: HashMap<String, Vec<usize>>,
    imports: HashMap<String, HashSet<String>>,
    aliases: HashMap<(String, String), String>,
}
fn text<'a>(n: Node, s: &'a str) -> &'a str {
    s.get(n.byte_range()).unwrap_or_default()
}
fn field<'a>(n: Node, k: &str, s: &'a str) -> &'a str {
    n.child_by_field_name(k).map(|c| text(c, s)).unwrap_or("")
}
fn literal(n: Node, src: &str) -> Option<String> {
    let s = text(n, src);
    let q = s.chars().next()?;
    if !matches!(q, '\'' | '"' | '\x60') || s.len() > 130 || s.contains('$') {
        return None;
    }
    let v = s.strip_prefix(q)?.strip_suffix(q)?;
    (!v.is_empty() && !v.contains(['\n', '\\', q])).then(|| v.into())
}
fn arg(n: Node, s: &str) -> Option<String> {
    literal(n.child_by_field_name("arguments")?.named_child(0)?, s)
}
fn short(path: &str) -> &str {
    path.rsplit(['.', ':']).next().unwrap_or(path)
}
fn function(n: Node, s: &str) -> Option<(String, &'static str)> {
    match n.kind() {
        "function_item"
        | "function_declaration"
        | "generator_function_declaration"
        | "method_definition"
        | "function_definition"
        | "method_declaration" => {
            let cmd = n.prev_named_sibling().is_some_and(|a| {
                a.kind() == "attribute_item" && text(a, s).contains("tauri::command")
            });
            Some((
                field(n, "name", s).into(),
                if cmd { "command" } else { "fn" },
            ))
        }
        "arrow_function"
        | "function_expression"
        | "lambda"
        | "closure_expression"
        | "func_literal" => {
            let p = n.parent()?;
            let name = match p.kind() {
                "variable_declarator" => field(p, "name", s),
                "assignment_expression" => field(p, "left", s),
                "pair" => field(p, "key", s),
                "arguments" | "argument_list" => {
                    let call = p.parent()?;
                    if !matches!(
                        short(field(call, "function", s)),
                        "listen" | "on" | "addEventListener" | "once" | "subscribe"
                    ) {
                        return None;
                    }
                    return Some((arg(call, s)?, "listener"));
                }
                _ => return None,
            };
            Some((
                name.trim_matches(['\'', '"']).into(),
                if name.contains(".on") {
                    "handler"
                } else {
                    "fn"
                },
            ))
        }
        _ => None,
    }
}
impl Index {
    fn point(&mut self, file: &str, line: usize, name: &str, kind: &str) -> usize {
        let id = self.flow.points.len();
        self.flow.points.push(Point {
            file: file.into(),
            name: name.into(),
            line,
            kind: kind.into(),
        });
        id
    }
    fn parse(&mut self, file: &ScannedFile, files: &HashSet<String>, parser: &mut Parser) {
        let path = &file.rel_path;
        let src = &file.content;
        let mut imports = HashSet::new();
        let lang = match file.ext.as_str() {
            "rs" => {
                for m in parse_rust_deps(src).1 {
                    if let Some(t) = resolve_rust_use(path, &m, files) {
                        imports.insert(t);
                    }
                }
                tree_sitter_rust::LANGUAGE
            }
            "py" => {
                for m in parse_python_imports(src) {
                    if let Some(t) = resolve_python_target(path, &m, files) {
                        imports.insert(t);
                    }
                }
                tree_sitter_python::LANGUAGE
            }
            "go" => {
                let specs = parse_go_imports(src);
                for other in files.iter().filter(|p| p.ends_with(".go")) {
                    let d = parent_rel(other);
                    if d == parent_rel(path)
                        || specs
                            .iter()
                            .any(|s| s == &d || s.ends_with(&format!("/{d}")))
                    {
                        imports.insert(other.clone());
                    }
                }
                tree_sitter_go::LANGUAGE
            }
            "ts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            "tsx" => tree_sitter_typescript::LANGUAGE_TSX,
            _ => tree_sitter_javascript::LANGUAGE,
        };
        if parser.set_language(&lang.into()).is_err() {
            self.flow.partial = true;
            return;
        }
        let Some(tree) = parser.parse(src, None) else {
            self.flow.partial = true;
            return;
        };
        let mut stack = vec![(tree.root_node(), None)];
        let mut top = None;
        while let Some((n, mut owner)) = stack.pop() {
            if self.flow.points.len() >= 20000 || self.calls.len() >= 160000 {
                self.flow.partial = true;
                break;
            }
            let line = n.start_position().row + 1;
            if n.kind() == "mod_item" && field(n, "name", src) == "tests" {
                continue;
            }
            if n.kind() == "import_statement" {
                if let Some(spec) = n
                    .child_by_field_name("source")
                    .and_then(|v| literal(v, src))
                {
                    if let Some(t) = resolve_js_target(path, &spec, files) {
                        imports.insert(t);
                    }
                }
            }
            if matches!(n.kind(), "import_specifier" | "aliased_import") {
                let alias = field(n, "alias", src);
                if !alias.is_empty() {
                    self.aliases
                        .insert((path.clone(), alias.into()), field(n, "name", src).into());
                }
            }
            if let Some((name, kind)) =
                function(n, src).filter(|(v, _)| !v.is_empty() && v.len() < 150)
            {
                let id = self.point(path, line, &name, kind);
                if kind == "listener" {
                    self.listeners.entry(name).or_default().push(id);
                } else {
                    self.names.entry(name).or_default().push(id);
                }
                owner = Some(id);
            }
            if matches!(n.kind(), "call_expression" | "call") {
                let target = field(n, "function", src).trim();
                if !target.is_empty()
                    && target.len() < 160
                    && !target.contains(['(', ')', '[', ' ', '\n'])
                {
                    let id = owner.unwrap_or_else(|| {
                        *top.get_or_insert_with(|| self.point(path, 1, "模块初始化", "entry"))
                    });
                    if matches!(
                        short(target),
                        "listen" | "on" | "once" | "addEventListener" | "subscribe"
                    ) {
                        if let (Some(channel), Some(handler)) = (
                            arg(n, src),
                            n.child_by_field_name("arguments")
                                .and_then(|a| a.named_child(1)),
                        ) {
                            if handler.kind() == "identifier" {
                                self.calls.push(Call {
                                    owner: id,
                                    path: format!("@listen:{channel}"),
                                    line,
                                    literal: Some(text(handler, src).into()),
                                });
                            }
                        }
                    }
                    self.calls.push(Call {
                        owner: id,
                        path: target.replace("?.", "."),
                        line,
                        literal: arg(n, src),
                    });
                }
            }
            let mut cursor = n.walk();
            let children: Vec<_> = n.named_children(&mut cursor).collect();
            stack.extend(children.into_iter().rev().map(|c| (c, owner)));
        }
        self.imports.insert(path.clone(), imports);
    }
    fn resolve(&self, c: &Call) -> Option<usize> {
        let source = &self.flow.points[c.owner].file;
        let key = short(&c.path);
        if matches!(key, "invoke" | "invokeCmd" | "invoke_cmd") {
            let candidates = self.names.get(c.literal.as_ref()?)?;
            let mut cmds = candidates
                .iter()
                .copied()
                .filter(|&i| self.flow.points[i].kind == "command");
            let first = cmds.next()?;
            return cmds.next().is_none().then_some(first);
        }
        let key = self
            .aliases
            .get(&(source.clone(), key.into()))
            .map(String::as_str)
            .unwrap_or(key);
        let candidates = self.names.get(key)?;
        let prefix = c.path.rsplit_once("::").map(|(p, _)| p);
        let receiver = c.path.rsplit_once('.').map(|(p, _)| p);
        let mut best = None;
        let mut rank = 0;
        for &i in candidates {
            let target = &self.flow.points[i].file;
            let stem = Path::new(target).file_stem()?.to_str()?;
            let module = if matches!(stem, "mod" | "index" | "__init__") {
                target.rsplit('/').nth(1).unwrap_or(stem)
            } else {
                stem
            };
            let score = if let Some(p) = prefix {
                if !target.ends_with(".rs")
                    || find_rust_src_root(target) != find_rust_src_root(source)
                {
                    continue;
                }
                let tail = p
                    .trim_start_matches("crate::")
                    .trim_start_matches("self::")
                    .trim_start_matches("super::")
                    .replace("::", "/");
                let base = target
                    .strip_suffix("/mod.rs")
                    .or_else(|| target.strip_suffix(".rs"))
                    .unwrap_or(target);
                if (p == "self" && source == target)
                    || base == tail
                    || base.ends_with(&format!("/{tail}"))
                {
                    4
                } else {
                    0
                }
            } else if let Some(obj) = receiver {
                if source.ends_with(".rs") {
                    continue;
                }
                if self.imports[source].contains(target)
                    && (module == short(obj)
                        || (target.ends_with(".go")
                            && parent_rel(target).rsplit('/').next() == Some(obj)))
                {
                    3
                } else if source == target && matches!(obj, "self" | "this" | "api") {
                    2
                } else {
                    0
                }
            } else if source == target {
                3
            } else if self.imports[source].contains(target) {
                2
            } else {
                0
            };
            if score > rank {
                rank = score;
                best = Some(i)
            } else if score == rank {
                best = None
            }
        }
        best
    }
}
fn effect(path: &str) -> Option<(&'static str, &'static str)> {
    match path {
        "fs::write" | "std::fs::write" | "tokio::fs::write" | "os.WriteFile" | "fs.writeFile"
        | "fs.writeFileSync" => Some(("write", "写入文件")),
        "fs::read"
        | "fs::read_to_string"
        | "std::fs::read"
        | "std::fs::read_to_string"
        | "tokio::fs::read"
        | "os.ReadFile"
        | "fs.readFile"
        | "fs.readFileSync" => Some(("read", "读取文件")),
        "localStorage.setItem" | "sessionStorage.setItem" => Some(("write", "保存本地状态")),
        "localStorage.getItem" | "sessionStorage.getItem" => Some(("read", "读取本地状态")),
        "fetch" | "window.fetch" | "requests.get" | "requests.post" | "http.Get" | "http.Post"
        | "axios.get" | "axios.post" => Some(("network", "网络请求")),
        _ => None,
    }
}
pub(super) fn analyze(scanned: &[ScannedFile], files: &HashSet<String>) -> Flow {
    let mut index = Index::default();
    index.flow.version = VERSION;
    let mut parser = Parser::new();
    for file in scanned {
        if file
            .rel_path
            .split('/')
            .any(|p| matches!(p, "tests" | "__tests__" | ".probe" | "fixtures"))
            || file.rel_path.ends_with("_test.go")
        {
            continue;
        }
        index.parse(file, files, &mut parser);
    }
    let mut seen = HashSet::new();
    // A named callback is not called when it is registered. Treat it as
    // a listener so a later matching emit can point at its real definition.
    let mut reads: HashMap<String, Vec<usize>> = HashMap::new();
    for c in &index.calls {
        if let Some(channel) = c.path.strip_prefix("@listen:") {
            if let Some(handler) = &c.literal {
                let probe = Call {
                    owner: c.owner,
                    line: c.line,
                    path: handler.clone(),
                    literal: None,
                };
                if let Some(id) = index.resolve(&probe) {
                    index
                        .listeners
                        .entry(channel.to_owned())
                        .or_default()
                        .push(id);
                }
            }
        }
        if matches!(
            c.path.as_str(),
            "localStorage.getItem" | "sessionStorage.getItem"
        ) {
            if let Some(key) = &c.literal {
                reads
                    .entry(format!("{}:{}", c.path.split('.').next().unwrap(), key))
                    .or_default()
                    .push(c.owner);
            }
        }
    }
    for c in std::mem::take(&mut index.calls) {
        if index.flow.links.len() >= 40000 || index.flow.points.len() >= 22000 {
            index.flow.partial = true;
            break;
        }
        if c.path.starts_with("@listen:") {
            continue;
        }
        let key = short(&c.path);
        let from = c.owner;
        let line = c.line;
        let mut targets = vec![];
        if matches!(key, "emit" | "emit_all" | "dispatchEvent" | "publish") && c.literal.is_some() {
            if let Some(ids) = index.listeners.get(c.literal.as_ref().unwrap()) {
                targets.extend(ids.iter().take(32).map(|&i| (i, "event")));
            }
        } else if let Some(to) = index.resolve(&c) {
            targets.push((
                to,
                if index.flow.points[to].kind == "command"
                    && matches!(key, "invoke" | "invokeCmd" | "invoke_cmd")
                {
                    "ipc"
                } else {
                    "call"
                },
            ));
        } else if let Some((kind, label)) = effect(&c.path) {
            let file = index.flow.points[from].file.clone();
            let to = index.point(&file, line, label, kind);
            targets.push((to, kind));
            if matches!(
                c.path.as_str(),
                "localStorage.setItem" | "sessionStorage.setItem"
            ) {
                if let Some(key) = &c.literal {
                    if let Some(consumers) =
                        reads.get(&format!("{}:{}", c.path.split('.').next().unwrap(), key))
                    {
                        targets.extend(consumers.iter().take(24).map(|&id| (id, "state")));
                    }
                }
            }
        }
        for (to, kind) in targets {
            if from != to && seen.insert((from, to, line)) {
                index.flow.links.push(Link {
                    from,
                    to,
                    line,
                    kind: kind.into(),
                });
            }
        }
    }
    let mut used = vec![false; index.flow.points.len()];
    for e in &index.flow.links {
        used[e.from] = true;
        used[e.to] = true;
    }
    let mut ids = vec![0; used.len()];
    let mut n = 0;
    for (i, present) in used.iter().enumerate() {
        if *present {
            ids[i] = n;
            n += 1
        }
    }
    let mut i = 0;
    index.flow.points.retain(|_| {
        i += 1;
        used[i - 1]
    });
    for e in &mut index.flow.links {
        e.from = ids[e.from];
        e.to = ids[e.to];
    }
    index.flow
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cross_boundary_and_effects() {
        let root = tempfile::tempdir().unwrap();
        for (path, source) in [
            (
                "view.ts",
                r#"import {api} from "./api";
function submit(){api.save()}
api.listen("changed",()=>render())
function render(){localStorage.setItem("done","1")}"#,
            ),
            (
                "api.ts",
                r#"export const api={save:()=>invokeCmd("save_doc")}"#,
            ),
            (
                "lib.rs",
                r#"#[tauri::command]
fn save_doc(){persist();app.emit("changed",());}
fn persist(){std::fs::write("tmp","a");}
fn unused(){}"#,
            ),
            (
                "foo.py",
                "from bar import load as read\ndef go():\n    read()",
            ),
            ("bar.py", "def load():\n    pass"),
            (
                "main.go",
                "package main\nfunc main(){worker()}\nfunc worker(){}",
            ),
        ] {
            fs::write(root.path().join(path), source).unwrap();
        }
        let g = scan_project_architecture(root.path()).unwrap().flow;
        let pairs: Vec<_> = g
            .links
            .iter()
            .map(|e| {
                (
                    g.points[e.from].name.as_str(),
                    g.points[e.to].name.as_str(),
                    e.kind.as_str(),
                    e.line,
                )
            })
            .collect();
        for edge in [
            ("submit", "save", "call", 2),
            ("save", "save_doc", "ipc", 1),
            ("save_doc", "persist", "call", 2),
            ("save_doc", "changed", "event", 2),
            ("changed", "render", "call", 3),
            ("persist", "写入文件", "write", 3),
            ("render", "保存本地状态", "write", 4),
            ("go", "load", "call", 3),
            ("main", "worker", "call", 2),
        ] {
            assert!(pairs.contains(&edge), "{edge:?} missing in {pairs:?}");
        }
        assert!(!g.points.iter().any(|p| p.name == "unused"));
    }
    #[test]
    fn connects_named_listeners_and_storage_only_by_matching_key() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("events.js"),
            r#"
function submit(){bus.emit("saved",1)}
function save(){localStorage.setItem("status","ready")}
bus.on("saved", save)
function paint(){localStorage.getItem("status")}
function unrelated(){localStorage.getItem("other")}
"#,
        )
        .unwrap();
        let f = scan_project_architecture(temp.path()).unwrap().flow;
        for (from, to, kind) in [("submit", "save", "event"), ("save", "paint", "state")] {
            assert!(f.links.iter().any(|e| f.points[e.from].name == from
                && f.points[e.to].name == to
                && e.kind == kind));
        }
        assert!(!f.links.iter().any(|e| f.points[e.to].name == "unrelated"));
    }
    #[test]
    #[ignore = "manual scan of the current repository"]
    fn scan_checkout() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let g = scan_project_architecture(root).unwrap();
        println!(
            "project {} files {} points {} links",
            g.total_files,
            g.flow.points.len(),
            g.flow.links.len()
        );
        if let Some(out) = std::env::var_os("IRIS_FLOW_FIXTURE") {
            fs::write(out, serde_json::to_vec(&g).unwrap()).unwrap();
        }
    }
}
