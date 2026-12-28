//! Turn-local acquisition of explicitly scoped **read** abilities.
//! The model can ask for one of the capabilities permitted by the user's own
//! request. It cannot amend the policy, select a new project, grant a plan,
//! or use text from another tool as authorization.
use super::{tools, turn_policy::{self, TurnPolicy}};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

pub(super) const REQUEST: &str = "request_read_capability";
const FEATURE_READS: &[&str] = &[
    "read_file", "query_agent_status", "read_project_lumen", "query_astrism_guide",
];
const PROJECT_READS: &[&str] = &[
    "list_directory", "read_file", "search_files", "git_inspect", "read_project_lumen",
];

fn mentioned(message: &str, value: &str) -> bool {
    let value = value.trim().to_lowercase();
    value.chars().nth(1).is_some() && turn_policy::contains_term(message, &value)
}

fn named_roots(message: &str, known: &[tools::KnownProject]) -> BTreeSet<String> {
    known.iter().filter(|p| mentioned(message, &p.name) || mentioned(message, &p.path))
        .map(|p| p.path.trim().to_owned()).filter(|p| !p.is_empty()).collect()
}

// An explicitly named but unknown project must not be interpreted as the
// selected project. Common unqualified/current-project phrasing remains valid.
fn unresolved_project_name(text: &str) -> bool {
    static NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?x)(?:查找|查看|检查|核实|查一下|看一下|看看|查|帮我看)\s*([\p{Han}a-z0-9_.-]+?)\s*(?:项目|仓库)|(?:项目|仓库)\s*[“「"']([^”」"']+)[”」"']|\b(?:project|repo|repository)\s+([a-z0-9_.-]+)"#).expect("valid project reference pattern")
    });
    NAME.captures_iter(text).any(|c| {
        let candidate = (1..=3).find_map(|i| c.get(i)).map(|m| m.as_str()).unwrap_or_default();
        let generic = ["当前", "这个", "本", "该", "我的", "所有", "全部", "我", "the", "this", "current", "status", "files", "file", "source", "directory", "details", "readme", "code", "history", "branches", "branch", "list", "progress", "state", "with", "is", "are", "in", "how"];
        !candidate.is_empty() && !generic.iter().any(|g| candidate == *g)
    })
}

fn value_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str().map(str::trim).filter(|s| !s.is_empty())
}

pub(super) struct CapabilityGate {
    policy: TurnPolicy,
    text: String,
    scope: Option<String>,
    inventory: bool,
    scope_labels: BTreeSet<String>,
    reads_history: bool,
    session_purpose: bool,
    session_content: bool,
    eligible: BTreeSet<&'static str>,
    granted: BTreeSet<&'static str>,
    session_refs: BTreeSet<String>,
    status_refs: BTreeSet<(String, String)>,
    status_needs_project: bool,
    feature_bound: bool,
}

impl CapabilityGate {
    pub(super) fn new(message: &str, previous: Option<&str>, cwd: Option<&str>, known: &[tools::KnownProject]) -> Self {
        let continued = turn_policy::is_read_continuation(message);
        let text = if continued { previous.unwrap_or_default() } else { message }.trim().to_lowercase();
        let roots = named_roots(&text, known);
        let named = !roots.is_empty();
        let named_for_lookup = text.split(['，', ',', '；', ';', '。', '\n']).any(|clause| {
            !named_roots(clause, known).is_empty()
                && matches!(TurnPolicy::classify(clause, None, false, true), TurnPolicy::Project | TurnPolicy::Plan)
        });
        // If an explicitly named project cannot be uniquely resolved, never
        // silently fall back to the currently selected directory. A bare
        // continuation cannot resurrect an implicitly bound old workspace.
        let scope = if roots.len() == 1 {
            roots.into_iter().next()
        } else if !named && !continued && !unresolved_project_name(&text) {
            cwd.map(str::to_owned)
        } else { None };
        let mut scope_labels = BTreeSet::new();
        if let Some(root) = scope.as_deref() {
            scope_labels.insert(root.to_lowercase());
            if let Some(name) = root.rsplit(['/', '\\']).next() {
                scope_labels.insert(name.to_lowercase());
            }
            for p in known.iter().filter(|p| p.path.eq_ignore_ascii_case(root)) {
                scope_labels.insert(p.name.trim().to_lowercase());
            }
        }
        let mut policy = TurnPolicy::classify(message, previous, scope.is_some(), named_for_lookup);
        let purposes = turn_policy::additional_read_purposes(&text, scope.is_some(), named_for_lookup);
        // Avoid combining a project word in one conversational clause with a
        // generic "look" in a separate clause. Live project lookup needs a
        // positive read request on a relevant subject, or an explicit name.
        if !continued && policy == TurnPolicy::Project && !named_for_lookup
            && !purposes.contains(&TurnPolicy::Project) {
            policy = TurnPolicy::Conversation;
        }
        let session_content = ["会话记录", "聊天记录", "对话记录", "会话内容", "聊天内容", "读会话", "转录", "transcript", "read session", "session content", "chat content"].iter()
            .any(|s| turn_policy::contains_term(&text, s));
        let mut eligible = BTreeSet::new();
        // Continue only the prior read route, not unrelated secondary intent,
        // and never broaden a rejected lookup into a fresh tool set.
        if !continued {
            for p in &purposes {
                for &tool in p.tools() {
                    if policy.allows(tool) { continue; }
                    let scoped = match tool {
                        "list_projects" | "inspect_hub_state" => false,
                        "list_sessions" => scope.is_some(),
                        "read_session" => scope.is_some() && session_content,
                        "git_inspect" => scope.is_some() && ["git", "diff", "分支", "提交", "branch", "commit", "变更", "changed"].iter().any(|w| turn_policy::contains_term(&text, w)),
                        "read_project_lumen" => scope.is_some() && ["lumen", "项目进度", "项目需求", "项目状态", "project status", "project progress", "project requirements"].iter().any(|w| turn_policy::contains_term(&text, w)),
                        t if PROJECT_READS.contains(&t) => scope.is_some(),
                        "query_agent_status" | "query_astrism_guide" | "recall_memory" => true,
                        _ => false,
                    };
                    if scoped { eligible.insert(tool); }
                }
            }
        }
        let session_purpose = policy == TurnPolicy::Sessions || purposes.contains(&TurnPolicy::Sessions);
        let status_needs_project = text.split(['，', ',', '；', ';', '。', '\n']).any(|clause| {
            TurnPolicy::classify(clause, None, scope.is_some(), !named_roots(clause, known).is_empty()) == TurnPolicy::Status
                && (!named_roots(clause, known).is_empty()
                    || ["当前项目", "这个项目", "本项目", "当前仓库", "current project", "this project", "current repo", "this repo"].iter().any(|s| turn_policy::contains_term(clause, s)))
        });
        let reads_history = ["历史", "会话记录", "聊天记录", "对话记录", "转录", "history", "transcript"].iter()
            .any(|s| turn_policy::contains_term(&text, s));
        Self {
            policy,
            scope,
            inventory: !continued && policy.allows("list_projects") && tools::explicit_inventory_request(message),
            scope_labels,
            text,
            reads_history,
            session_purpose,
            session_content,
            eligible,
            granted: BTreeSet::new(),
            session_refs: BTreeSet::new(),
            status_refs: BTreeSet::new(),
            status_needs_project,
            feature_bound: false,
        }
    }

    /// Pin a server-verified feature context, without allowing it to grant
    /// capabilities not authorized by the user's original turn. Its linked
    /// IDs are verified by Iris before this method is called.
    pub(super) fn restrict_to_feature(&mut self, feature: &Value) -> Result<(), String> {
        let cwd = value_str(feature, "cwd").ok_or("功能未绑定项目")?;
        self.feature_bound = true;
        self.inventory = false;
        // A scoped feature history can continue in its exact worktree; an
        // unresolved, separately named target is not silently interpreted as
        // the selected feature's project.
        if self.scope.is_some() || !unresolved_project_name(&self.text) {
            self.scope = Some(cwd.to_owned());
        }
        self.eligible.retain(|name| FEATURE_READS.contains(name)
            && (self.scope.is_some() || *name == "query_astrism_guide"));
        self.granted.retain(|name| self.eligible.contains(name));
        for (key, filter) in [("rooms", "room_id"), ("sessions", "session_id")] {
            for reference in feature["links"][key].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if !reference.is_empty() {
                    self.status_refs.insert((filter.into(), reference.into()));
                }
            }
        }
        Ok(())
    }

    pub(super) fn policy(&self) -> TurnPolicy { self.policy }
    pub(super) fn scope(&self) -> Option<&str> { self.scope.as_deref() }
    pub(super) fn inventory(&self) -> bool { self.inventory }

    /// Frontend's live context belongs to the selected workspace, not to an
    /// independently named, unresolved or unbound project. Only retain it
    /// after exact path equivalence is established.
    pub(super) fn live_context(&self, selected_cwd: Option<&str>, ambient: &str) -> String {
        let same = self.scope().zip(selected_cwd).is_some_and(|(authorized, selected)| {
            authorized == selected || tools::validate_safe_path(authorized, false, true).ok()
                .zip(tools::validate_safe_path(selected, false, true).ok())
                .is_some_and(|(a,b)| a == b)
        });
        let label = format!("当前项目: {}", self.scope().unwrap_or("未绑定（不要猜测）"));
        if same && !ambient.is_empty() { format!("{label}\n{ambient}") } else { label }
    }

    pub(super) fn has_request(&self) -> bool {
        self.eligible.iter().any(|t| !self.granted.contains(t))
    }
    pub(super) fn needs_workspace(&self) -> bool {
        self.policy.needs_workspace() || self.eligible.iter().any(|t| PROJECT_READS.contains(t) || matches!(*t, "list_sessions" | "read_session"))
    }
    pub(super) fn allows(&self, name: &str) -> bool {
        (!self.feature_bound || FEATURE_READS.contains(&name)
            && (self.scope.is_some() || name == "query_astrism_guide"))
            && (self.policy.allows(name) || self.granted.contains(name))
    }

    /// Build provider function definitions afresh on each model turn. The
    /// request tool's enum is a server-selected set of exactly the ungranted,
    /// authorized reads; no reason string or path supplied by the model can
    /// broaden it.
    pub(super) fn definitions(&self, all: &[Value]) -> Vec<Value> {
        let mut defs: Vec<_> = all.iter().filter(|d| d["function"]["name"].as_str().is_some_and(|n| self.allows(n))).cloned().collect();
        let remaining: Vec<_> = self.eligible.difference(&self.granted).copied().collect();
        if !remaining.is_empty() {
            defs.push(json!({
                "type":"function",
                "function":{
                    "name":REQUEST,
                    "description":"用户本轮另有明确查证需求，已列出的工具不足时，申请指定的额外只读能力。成功后下一轮提供该工具，仍限用户明确项目/会话范围。不要为无关查询申请；范围不清则询问用户。不可申请变更、全量盘点或派发。",
                    "parameters":{"type":"object","properties":{"capability":{"type":"string","enum":remaining}},"required":["capability"],"additionalProperties":false}
                }
            }));
        }
        defs
    }

    pub(super) fn offered(defs: &[Value]) -> HashSet<String> {
        defs.iter().filter_map(|d| d["function"]["name"].as_str().map(str::to_owned)).collect()
    }

    // Checks use the snapshot from the provider response, not the possibly
    // enlarged set after a request earlier in the same batch.
    pub(super) fn can_call(&self, offered: &HashSet<String>, synthesized: bool, name: &str) -> bool {
        (offered.contains(name) || synthesized && name == "query_agent_status")
            && (name == REQUEST || self.allows(name))
    }

    pub(super) async fn dispatch(
        &mut self, state: &crate::models::AppState, context: &tools::ToolContext<'_>,
        offered: &HashSet<String>, synthesized: bool, name: &str, args: &str,
    ) -> Result<(String, String), String> {
        if !self.can_call(offered, synthesized, name) {
            return Err("此工具超出本轮授权范围，未执行".into());
        }
        let result = if name == REQUEST {
            self.request(args)
        } else {
            let args = self.authorize(name, args)?;
            tools::execute_scoped(state, name, &args, context).await
        };
        if let Ok((output, _)) = &result {
            self.observe(name, output);
        }
        result
    }

    fn request(&mut self, args_json: &str) -> Result<(String, String), String> {
        let args: Value = serde_json::from_str(args_json).map_err(|_| "能力申请参数无效".to_string())?;
        if args.as_object().is_none_or(|o| o.len() != 1) { return Err("请单独申请一项只读能力".into()); }
        let name = value_str(&args, "capability").ok_or("请指定一项只读能力")?;
        if self.allows(name) {
            return Ok((json!({"status":"already_granted","capability":name}).to_string(), "能力已可用".into()));
        }
        let candidate = self.eligible.get(name).copied().ok_or("本轮用户请求未授权该能力。请说明缺少的范围并询问用户，勿继续扩大检索。")?;
        self.granted.insert(candidate);
        Ok((json!({"status":"granted","capability":candidate,"next_turn":true}).to_string(), format!("按需开放 {candidate}")))
    }

    fn same_project_path(&self, raw: &str, file: bool, exact: bool) -> Result<(), String> {
        // Check lexical scope first, so a guessed arbitrary path is not even
        // canonicalized. Then validate canonical paths to prevent symlink escape.
        let path = Path::new(raw);
        let root = self.scope.as_deref();
        let lexical = root.is_some_and(|r| {
            let r = Path::new(r);
            path == r || !exact && path.starts_with(r)
        });
        let explicit = mentioned(&self.text, raw);
        // On Windows separators/canonical drive prefixes may differ. Accept
        // an equivalent absolute spelling only if its canonical path stays
        // inside the already selected root; no fallback to other projects.
        #[cfg(windows)]
        let lexical = lexical || root.is_some_and(|r| {
            let normalize = |x: &str| x.trim_start_matches(r"\\?\").replace('/', "\\").to_ascii_lowercase();
            let p = normalize(raw);
            let r = normalize(r);
            p == r || !exact && p.strip_prefix(r.trim_end_matches('\\')).is_some_and(|tail| tail.starts_with('\\'))
        });
        if !lexical && !explicit {
            return Err("目标未在用户明确项目/路径范围内，请先确认目标".into());
        }
        let target = tools::validate_safe_path(raw, file, !file)?;
        if lexical {
            let Some(root) = root else { return Err("请先绑定项目".into()) };
            let base = tools::validate_safe_path(root, false, true)?;
            if target != base && (exact || !target.starts_with(base)) {
                return Err("实际路径超出用户项目（可能为符号链接）".into());
            }
        }
        Ok(())
    }

    /// Validate arguments *before* passing to the existing scoped dispatcher.
    /// In particular, a dynamically granted read is not permission to inspect a
    /// model-invented project or discover more sessions/long-term memory.
    pub(super) fn authorize(&self, name: &str, args_json: &str) -> Result<String, String> {
        let mut args: Value = if args_json.trim().is_empty() { json!({}) } else {
            serde_json::from_str(args_json).map_err(|_| "工具参数 JSON 解析失败".to_string())?
        };
        if !args.is_object() { return Err("工具参数必须为对象".into()); }
        match name {
            "list_projects" => {
                let scope = value_str(&args, "scope").unwrap_or(if value_str(&args, "query").is_some() { "search" } else { "current" });
                match scope {
                    "all" if !self.inventory => return Err("只有用户本轮明确要求全部项目才允许盘点".into()),
                    "current" if self.scope.is_none() => return Err("请明确项目名称/路径；不猜测当前项目".into()),
                    "search" => {
                        let query = value_str(&args, "query").ok_or("请明确项目名称或路径")?;
                        let generic = ["项目","仓库","工作区","project","projects","repo","repos","repository","repositories","workspace","workspaces","所有","全部","all"];
                        if !mentioned(&self.text, query) || generic.iter().any(|g| query.eq_ignore_ascii_case(g)) {
                            return Err("只能查找用户原话中明确指定的项目名称或路径".into());
                        }
                        if let Some(root) = self.scope.as_deref() {
                            if !self.scope_labels.contains(&query.to_lowercase()) {
                                return Err("查找名称与当前已确认项目不同，请先确认目标".into());
                            }
                            // If a project is already bound, do not expand it
                            // with a fuzzy search. A separately named, known
                            // project is selected when constructing the gate.
                            args["scope"] = json!("current");
                            args.as_object_mut().unwrap().remove("query");
                            self.same_project_path(root, false, true)?;
                        }
                    }
                    "all" | "current" => {}
                    _ => return Err("未知项目查找范围".into()),
                }
                if args["include_history"] == true && !self.reads_history {
                    return Err("用户没有请求历史会话".into());
                }
            }
            t if PROJECT_READS.contains(&t) => {
                let raw = value_str(&args, "path").or(if t == "read_project_lumen" { self.scope() } else { None })
                    .ok_or("请先明确目标项目或路径")?;
                self.same_project_path(raw, t == "read_file", t == "read_project_lumen")?;
                if args["path"].is_null() { args["path"] = json!(raw); }
            }
            "list_sessions" => {
                if args["include_history"] == true && !self.reads_history {
                    return Err("用户没有请求历史会话".into());
                }
                if let Some(project) = value_str(&args, "project") {
                    if self.scope.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(project)) {
                        // Omit substring filter; dispatcher defaults to exact
                        // current directory. This prevents sibling-name bleed.
                        args.as_object_mut().unwrap().remove("project");
                    } else {
                        return Err("只能查看明确绑定项目的会话；请先确认目标".into());
                    }
                } else if self.scope.is_none() && !self.session_purpose {
                    return Err("请明确要检查的会话或项目".into());
                }
            }
            "read_session" => {
                if !self.session_content { return Err("用户没有请求会话内容".into()); }
                let refs: Vec<_> = ["path", "session_id"].into_iter().filter_map(|k| value_str(&args, k)).collect();
                if refs.is_empty() || refs.iter().any(|r| !mentioned(&self.text, r) && !self.session_refs.contains(*r)) {
                    return Err("只能读取用户明确指定或本轮已定位的会话".into());
                }
            }
            "recall_memory" if self.granted.contains("recall_memory") => {
                let query = value_str(&args, "query").ok_or("请提供用户原话中的回忆关键词")?;
                if !mentioned(&self.text, query) {
                    return Err("额外回忆能力仅用于用户本轮明确提到的关键词；请按原话查询或确认范围".into());
                }
            }
            "query_agent_status" => {
                for field in ["session_id", "room_id", "member_id"] {
                    if let Some(target) = value_str(&args, field) {
                        if !(self.status_refs.contains(&(field.into(), target.into()))
                            || !self.feature_bound && (mentioned(&self.text, target)
                                || field == "session_id" && self.session_refs.contains(target))) {
                            return Err(format!("未确认 {field} 对应的目标；请先按用户明确范围查询状态"));
                        }
                    }
                }
                let project = value_str(&args, "project");
                if project.is_some() || self.status_needs_project {
                    let target = project.or(self.scope()).ok_or("该状态请求需要明确项目")?;
                    // Runtime status refers to a recorded *exact directory*
                    // and can report missing/deleted worktrees. No filesystem
                    // lookup is required merely to inspect the status.
                    let normalized = |p: &str| {
                        #[cfg(windows)]
                        { p.trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase() }
                        #[cfg(not(windows))]
                        { p.trim_end_matches('/').to_owned() }
                    };
                    if !self.scope().is_some_and(|s| normalized(s) == normalized(target)) && !mentioned(&self.text, target) {
                        return Err("状态查询仅可指定用户明确的项目工作目录".into());
                    }
                    if project.is_none() { args["project"] = json!(target); }
                }
            }
            "inspect_hub_state" => {
                // A planning turn may need counts and pending work, but a
                // generic plan request does not authorize global memories or
                // every room's transcript.
                let explicit: &[&str] = match value_str(&args, "section") {
                    Some("all") => &["面板全部状态", "面板所有详情", "all hub details"],
                    Some("memories") => &["记忆", "memories", "memory"],
                    Some("swarms") => &["群聊", "蜂巢", "swarm", "swarms"],
                    Some("missions") => &["任务", "mission", "missions"],
                    Some("schedules") => &["定时", "计划任务", "schedule", "schedules"],
                    _ => &[],
                };
                if !explicit.is_empty() && !explicit.iter().any(|s| turn_policy::contains_term(&self.text, s)) {
                    return Err("本轮未授权面板该分区，仅开放计数摘要".into());
                }
            }
            _ => {}
        }
        Ok(args.to_string())
    }

    pub(super) fn observe(&mut self, name: &str, output: &str) {
        if !matches!(name, "list_sessions" | "query_agent_status") { return; }
        let Ok(value) = serde_json::from_str::<Value>(output) else { return; };
        if name == "list_sessions" {
            if let Some(rows) = value["sessions"].as_array() {
                for row in rows {
                    for field in ["path", "session_id", "panel_managed_id"] {
                        if let Some(reference) = value_str(row, field) {
                            self.session_refs.insert(reference.into());
                        }
                    }
                }
            }
        } else if let Some(rows) = value["agents"].as_array() {
            for row in rows {
                for (key, filter) in [
                    ("id", "session_id"), ("native_session_id", "session_id"),
                    ("source_session_id", "session_id"), ("room_id", "room_id"),
                    ("member_id", "member_id"),
                ] {
                    if let Some(reference) = value_str(row, key) {
                        self.status_refs.insert((filter.into(), reference.into()));
                    }
                }
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(gate: &CapabilityGate) -> HashSet<String> {
        CapabilityGate::offered(&gate.definitions(&tools::definitions()))
    }

    #[test]
    fn plain_chat_and_status_do_not_offer_extra_tools() {
        for text in [
            "你好", "解释 Git 是什么", "别查项目，解释一下 BFS",
            "嗯", "What is Git?", "不要检索所有项目",
        ] {
            let g = CapabilityGate::new(text, Some("列出所有项目"), Some("/project"), &[]);
            assert!(names(&g).is_empty(), "{text}");
            assert!(!g.inventory());
        }
        let known = [tools::KnownProject { path:"/project".into(), name:"Alpha".into() }];
        let g = CapabilityGate::new("Alpha 代码挺好，看看你", None, Some("/project"), &known);
        assert!(names(&g).is_empty());

        for text in [
            "看看Codex现在在干嘛",
            "别查项目，看看 Codex 现在在干嘛",
            "Don't check the project, is Codex running?",
        ] {
            let g = CapabilityGate::new(text, None, Some("/project"), &[]);
            assert_eq!(names(&g), HashSet::from(["query_agent_status".to_string()]), "{text}");
            assert!(!g.needs_workspace());
        }
    }

    #[test]
    fn mixed_reads_offer_only_explicit_secondary_capabilities() {
        let mut g = CapabilityGate::new(
            "看看Codex现在在干嘛，再看看当前项目源码",
            None, Some("/project"), &[],
        );
        assert_eq!(g.policy(), TurnPolicy::Status);
        assert_eq!(names(&g), HashSet::from(["query_agent_status".into(), REQUEST.into()]));
        assert!(g.request(r#"{"capability":"list_projects"}"#).is_err());
        assert!(g.request(r#"{"capability":"read_session"}"#).is_err());
        assert!(g.request(r#"{"capability":"recall_memory"}"#).is_err());
        assert!(g.request(r#"{"capability":"git_inspect"}"#).is_err());
        assert!(!g.policy().permits_plan());
        let out = g.request(r#"{"capability":"read_file"}"#).unwrap().0;
        assert!(out.contains("\"status\":\"granted\""));
        assert!(g.request(r#"{"capability":"read_file"}"#).unwrap().0.contains("already_granted"));
        assert!(names(&g).contains("read_file"));
        assert!(!names(&g).contains("list_directory"));

        let mut g = CapabilityGate::new("按上次说的方案，查当前项目源码", None, Some("/project"), &[]);
        assert_eq!(g.policy(), TurnPolicy::Recall);
        assert!(names(&g).contains("recall_memory"));
        assert!(g.request(r#"{"capability":"search_files"}"#).is_ok());
        assert!(!g.policy().permits_plan());

        let mut g = CapabilityGate::new("看看当前项目源码为什么报错", None, Some("/project"), &[]);
        assert!(g.has_request());
        assert!(g.request(r#"{"capability":"read_file"}"#).is_ok());
        assert!(!g.policy().permits_plan());
    }

    #[test]
    fn scopes_are_explicit_and_read_continuation_does_not_widen() {
        let known = [
            tools::KnownProject { path:"/first".into(), name:"Alpha".into() },
            tools::KnownProject { path:"/second".into(), name:"Beta".into() },
        ];
        let g = CapabilityGate::new("查找 Alpha", None, Some("/second"), &known);
        assert_eq!(g.scope(), Some("/first"));
        let g = CapabilityGate::new("检查 Pluto 项目源码", None, Some("/second"), &known);
        assert!(g.scope().is_none(), "unknown project must not become active project");
        assert!(g.authorize("list_projects", r#"{"scope":"search","query":"Pluto"}"#).is_ok());
        assert!(g.authorize("list_projects", r#"{"scope":"search","query":"Beta"}"#).is_err());
        assert!(g.authorize("read_file", r#"{"path":"/second/file.rs"}"#).is_err());
        let g = CapabilityGate::new("检查 Alpha 和 Beta 的项目源码", None, Some("/second"), &known);
        assert!(g.scope().is_none(), "multiple named targets require disambiguation");

        let g = CapabilityGate::new("继续查", Some("看看 Codex 现在在干嘛，再看看当前项目源码"), Some("/second"), &known);
        assert_eq!(g.policy(), TurnPolicy::Status);
        assert!(!g.has_request());
        assert!(g.scope().is_none());
        let g = CapabilityGate::new("继续查", Some("查看 Alpha 的文件"), Some("/second"), &known);
        assert_eq!(g.scope(), Some("/first"));
        assert_eq!(g.policy(), TurnPolicy::Project);
        let g = CapabilityGate::new("继续查", Some("列出所有项目"), Some("/second"), &known);
        assert!(!g.inventory());
        assert!(g.authorize("list_projects", r#"{"scope":"all"}"#).is_err());
        let g = CapabilityGate::new("列出所有项目", None, Some("/second"), &known);
        assert!(g.inventory());
        assert!(g.authorize("list_projects", r#"{"scope":"all"}"#).is_ok());
        assert!(g.authorize("list_projects", r#"{"scope":"all","include_history":true}"#).is_err());
    }

    #[test]
    fn named_project_never_inherits_other_live_context_and_status_ids_are_verified() {
        let known = [
            tools::KnownProject { path:"/first".into(), name:"Alpha".into() },
            tools::KnownProject { path:"/second".into(), name:"Beta".into() },
        ];
        let mut g = CapabilityGate::new("查看 Alpha 项目里 Codex 的状态", None, Some("/second"), &known);
        assert_eq!(g.scope(), Some("/first"));
        assert!(!g.live_context(Some("/second"), "UNRELATED").contains("UNRELATED"));
        assert!(g.live_context(Some("/first"), "RELATED").contains("RELATED"));
        assert_eq!(serde_json::from_str::<Value>(&g.authorize("query_agent_status", r#"{"agent":"codex"}"#).unwrap()).unwrap()["project"], "/first");
        assert!(g.authorize("query_agent_status", r#"{"session_id":"made-up"}"#).is_err());
        assert!(g.authorize("query_agent_status", r#"{"room_id":"unrelated-room"}"#).is_err());
        assert!(g.authorize("query_agent_status", r#"{"project":"/second"}"#).is_err());
        g.observe("query_agent_status", r#"{"agents":[{"id":"observed-session","room_id":"observed-room","member_id":"observed-member","cwd":"/first"}]}"#);
        assert!(g.authorize("query_agent_status", r#"{"session_id":"observed-session","room_id":"observed-room","member_id":"observed-member"}"#).is_ok());
        assert!(g.authorize("query_agent_status", r#"{"session_id":"observed-room"}"#).is_err());
        let g = CapabilityGate::new("看看Codex现在在干嘛", None, Some("/first"), &known);
        assert!(serde_json::from_str::<Value>(&g.authorize("query_agent_status", r#"{"agent":"codex"}"#).unwrap()).unwrap()["project"].is_null());
    }

    #[test]
    fn history_is_not_self_authorizing_and_negation_cannot_escalate() {
        let g = CapabilityGate::new("查当前项目源码", None, Some("/project"), &[]);
        assert!(g.authorize("list_sessions", r#"{"include_history":true}"#).is_err());
        assert!(g.authorize("read_session", r#"{"session_id":"made-up"}"#).is_err());
        let mut g = CapabilityGate::new("查看当前项目的历史会话记录", None, Some("/project"), &[]);
        assert!(g.authorize("read_session", r#"{"session_id":"made-up"}"#).is_err());
        g.observe("list_sessions", r#"{"sessions":[{"session_id":"real-id","cwd":"/project"}]}"#);
        assert!(g.authorize("read_session", r#"{"session_id":"real-id"}"#).is_ok());
        assert!(g.authorize("read_session", r#"{"session_id":"real-id","path":"arbitrary.jsonl"}"#).is_err());

        for text in [
            "别查项目，看看 Codex 现在在干嘛",
            "不要查，回忆上次的方案",
            "不要读文件，看看项目源码",
            "不要回忆，查当前项目源码",
        ] {
            let g = CapabilityGate::new(text, None, Some("/project"), &[]);
            assert!(!g.has_request(), "{text}");
            assert!(!g.allows("read_file"), "{text}");
            assert!(!g.allows("recall_memory"), "{text}");
        }
    }

    #[test]
    fn verified_feature_intersects_schema_and_runtime_scope() {
        use crate::commands::project_arch::features;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("selected");
        let other = temp.path().join("foreign");
        std::fs::create_dir_all(root.join(".astrism")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(root.join("proof.rs"), "fn evidence() {}\n").unwrap();
        std::fs::write(root.join("unlinked.rs"), "fn unlinked() {}\n").unwrap();
        std::fs::write(other.join("proof.rs"), "fn foreign() {}\n").unwrap();
        std::fs::write(root.join(".astrism/features.json"), json!({
            "version":1,"features":[{"id":"proof","title":"Proof","purpose":"Verified fixture",
              "evidence":[{"path":"proof.rs","anchor":"fn evidence()","note":"entry"}]}]
        }).to_string()).unwrap();
        let config = temp.path().join("config.json");
        let cwd = root.to_string_lossy();
        let catalog = features::native_query(&config, &cwd, &json!({}), false).unwrap();
        let feature = features::native_query(&config, &cwd, &json!({"reference":catalog["features"][0]["reference"]}), false).unwrap();
        let mut gate = CapabilityGate::new("看看 Codex 状态，再查看当前项目功能实现源码", None, Some(&cwd), &[]);
        gate.restrict_to_feature(&feature).unwrap();
        assert!(!gate.inventory());
        let defs = gate.definitions(&tools::definitions());
        let offered = CapabilityGate::offered(&defs);
        assert_eq!(offered, HashSet::from(["query_agent_status".into(),REQUEST.into()]));
        let request = defs.iter().find(|d|d["function"]["name"] == REQUEST).unwrap();
        assert_eq!(request["function"]["parameters"]["properties"]["capability"]["enum"], json!(["read_file"]));
        assert!(gate.request(r#"{"capability":"list_directory"}"#).is_err());
        assert!(gate.request(r#"{"capability":"search_files"}"#).is_err());
        assert!(gate.request(r#"{"capability":"read_file"}"#).is_ok());
        assert!(!gate.can_call(&offered,false,"read_file"));
        assert_eq!(names(&gate), HashSet::from(["query_agent_status".into(),"read_file".into()]));
        let read = features::scope_tool(&feature,"read_file",r#"{"path":"proof.rs"}"#).unwrap();
        assert!(gate.authorize("read_file",&read).is_ok());
        assert!(features::scope_tool(&feature,"read_file",r#"{"path":"unlinked.rs"}"#).is_err());
        assert!(features::scope_tool(&feature,"read_file",&json!({"path":other.join("proof.rs")}).to_string()).is_err());
        assert!(features::scope_tool(&feature,"query_agent_status",&json!({"project":other}).to_string()).is_err());
        let args = features::scope_tool(&feature,"query_agent_status",r#"{"room_id":"foreign-room"}"#).unwrap();
        assert!(gate.authorize("query_agent_status",&args).is_err());
        gate.observe("query_agent_status", r#"{"agents":[{"room_id":"observed-room","id":"observed-session"}]}"#);
        let args = features::scope_tool(&feature,"query_agent_status",r#"{"room_id":"observed-room"}"#).unwrap();
        assert!(gate.authorize("query_agent_status",&args).is_ok());
        let selected = [tools::KnownProject { path:feature["cwd"].as_str().unwrap().into(), name:"selected".into() }];
        let mut named = CapabilityGate::new("查看 selected 项目源码",None,Some(&cwd),&selected);
        named.restrict_to_feature(&feature).unwrap();
        assert!(names(&named).contains("read_file"));
        let mut foreign = CapabilityGate::new("查看 foreign 项目源码",None,Some(&cwd),&selected);
        foreign.restrict_to_feature(&feature).unwrap();
        assert!(!names(&foreign).contains("read_file"));
        let unrelated = CapabilityGate::new("解释一下 BFS",None,Some(&cwd),&[]);
        assert!(names(&unrelated).is_empty());
        let mut inventory = CapabilityGate::new("列出所有项目",None,Some(&cwd),&[]);
        inventory.restrict_to_feature(&feature).unwrap();
        assert!(!inventory.inventory() && !names(&inventory).contains("list_projects"));
    }

    #[tokio::test]
    async fn provider_rounds_gate_then_execute_real_read_without_new_scope() {
        use crate::models::{AppState, HubConfig, StellaState};
        use crate::commands::herdr::HerdClient;
        use tokio::sync::RwLock;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("selected");
        let other = temp.path().join("other");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let file = root.join("proof.rs");
        let unrelated = other.join("proof.rs");
        std::fs::write(&file, "let selected_evidence = true;\n").unwrap();
        std::fs::write(&unrelated, "let unrelated_data = true;\n").unwrap();
        let state = AppState {
            http:reqwest::Client::new(), config:RwLock::new(HubConfig::default()),
            config_path:temp.path().join("config.json"), plugin_events:Default::default(),
            window_state_path:temp.path().join("window.json"), last_maximized:Default::default(),
            herdr:HerdClient::default(), agent_sessions_path:temp.path().join("sessions.json"),
            agent_sessions:Default::default(), subagent_ext_path:temp.path().join("ext.ts"),
            stella_state_path:temp.path().join("nexus.json"), stella_state:RwLock::new(StellaState::default()),
            mirage_state_path:temp.path().join("mirage.json"), mirage_state:Default::default(), mcp:None,
        };
        let root = root.to_string_lossy().into_owned();
        let mut gate = CapabilityGate::new("看看Codex现在在干嘛，再查当前项目源码", None, Some(&root), &[]);
        let context = tools::ToolContext { cwd: Some(&root), ..Default::default() };
        let read = json!({"path":file.to_string_lossy()}).to_string();
        let cross_project = json!({"path":unrelated.to_string_lossy()}).to_string();
        let definitions = gate.definitions(&tools::definitions());
        let request_schema = definitions.iter().find(|d| d["function"]["name"] == REQUEST).unwrap();
        assert_eq!(request_schema["function"]["parameters"]["properties"]["capability"]["enum"],
            json!(["list_directory","read_file","search_files"]));
        let offered = CapabilityGate::offered(&definitions);
        assert!(!offered.contains("read_file"));
        assert!(gate.dispatch(&state,&context,&offered,false,"read_file",&read).await.is_err());
        let grant = gate.dispatch(&state,&context,&offered,false,REQUEST,r#"{"capability":"read_file"}"#).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&grant.0).unwrap()["status"], "granted");
        // This is the same provider response/batch: even a valid argument may
        // not use a definition that has not been advertised.
        assert!(gate.dispatch(&state,&context,&offered,false,"read_file",&read).await.is_err());

        let offered = names(&gate);
        let output = gate.dispatch(&state,&context,&offered,false,"read_file",&read).await.unwrap().0;
        assert!(output.contains("selected_evidence"));
        assert!(gate.dispatch(&state,&context,&offered,false,"read_file",&cross_project).await.is_err());
        assert!(gate.dispatch(&state,&context,&offered,false,"list_projects",r#"{"scope":"all"}"#).await.is_err());
        assert!(gate.dispatch(&state,&context,&offered,false,REQUEST,r#"{"capability":"run_command"}"#).await.is_err());
        assert!(!gate.policy().permits_plan());

        // Even if the user explicitly refers back to the just-completed status
        // turn, neither the provider's grants nor a tool result are persisted
        // as authorization. A new mixed request must request the read anew.
        let unrelated_turn = CapabilityGate::new("解释一下 BFS", Some("看看Codex现在在干嘛，再查当前项目源码"), Some(&root), &[]);
        assert!(names(&unrelated_turn).is_empty());
        let continuation = CapabilityGate::new("继续查", Some("看看Codex现在在干嘛，再查当前项目源码"), Some(&root), &[]);
        assert_eq!(names(&continuation), HashSet::from(["query_agent_status".into()]));
        let fresh_mixed = CapabilityGate::new("看看 Codex 状态，再查看当前项目功能实现源码", None, Some(&root), &[]);
        assert_eq!(names(&fresh_mixed), HashSet::from(["query_agent_status".into(),REQUEST.into()]));
        assert!(!fresh_mixed.allows("read_file"));
    }
}
