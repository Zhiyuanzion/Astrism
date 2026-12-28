//! Route Stella's available read-only capabilities before contacting a model.
//! This is a conservative capability gate, not a semantic intent classifier.
//! An ambiguous utterance gets a normal answer or a clarification, never a
//! broad discovery request. Native Agent's independent tool loop is unaffected.

const GUIDE: &[&str] = &["query_astrism_guide"];
const MEMORY: &[&str] = &["recall_memory"];
// Hub inspection can include recent messages and task results, not just status.
const STATUS: &[&str] = &["query_agent_status"];
const SESSIONS: &[&str] = &["list_sessions", "read_session"];
const PROJECT: &[&str] = &["list_projects", "list_directory", "read_file", "search_files", "git_inspect", "read_project_lumen"];
const PLAN: &[&str] = &["query_agent_status", "inspect_hub_state", "query_astrism_guide", "list_projects", "list_directory", "read_file", "search_files", "git_inspect", "read_project_lumen", "list_sessions"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TurnPolicy {
    Conversation,
    Guide,
    Recall,
    Status,
    Sessions,
    Project,
    Plan,
}

// Preserve mixed-language requests ("看看Codex") without treating
// "computer" as OMP, "report" as a repo or "digital" as Git.
pub(super) fn contains_term(message: &str, term: &str) -> bool {
    let word = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    let bytes = message.as_bytes();
    if term.is_empty() {
        return false;
    }
    if !term.is_ascii() {
        return message.contains(term);
    }
    let bounded_start = term.as_bytes().first().is_some_and(word);
    let bounded_end = term.as_bytes().last().is_some_and(word);
    message.match_indices(term).any(|(start, _)| {
        (!bounded_start || start == 0 || !word(&bytes[start - 1]))
            && (!bounded_end || !bytes.get(start + term.len()).is_some_and(word))
    })
}

fn contains_any(message: &str, terms: &[&str]) -> bool {
    terms.iter().any(|term| contains_term(message, term))
}

pub(super) fn subject_after_project_opt_out(message: &str) -> Option<&str> {
    // Only a separate, project-specific refusal can coexist with a
    // positive Agent status request. Never strip a general refusal or
    // use the remaining clause to grant file, history or plan access.
    let project_opt_out = |clause: &str| matches!(
        clause.trim().trim_start_matches('请'),
        "别查项目" | "不用查项目" | "不要查项目" | "无需查项目" | "不需要查项目"
            | "don't check the project" | "do not check the project"
    );
    message.split_once(['，', ',', '；', ';', '。', '\n']).and_then(|(first, second)| {
        if project_opt_out(first) {
            Some(second.trim())
        } else if project_opt_out(second) {
            Some(first.trim())
        } else {
            None
        }
    })
}

pub(super) fn is_read_continuation(message: &str) -> bool {
    matches!(message.trim().to_lowercase().as_str(), "继续查" | "再查一下" | "再看看" | "继续核实" | "再检查一下" | "check again" | "look again" | "continue checking")
}

// Secondary intents are read-only. Applying the original classifier to distinct
// clauses lets a composed request retain its first, narrow route; it never
// promotes an ordinary conversation into a plan or delegates authority to the
// model. A local explanation may require evidence if the user expressly requests
// inspection of a selected/named project, not merely "解释 Git 是什么".
pub(super) fn additional_read_purposes(message: &str, has_project: bool, named_project: bool) -> Vec<TurnPolicy> {
    let m = message.trim().to_lowercase();
    if subject_after_project_opt_out(&m).is_some()
        || contains_any(&m, &["不要查", "别查", "不用查", "无需查", "不需要查", "别看", "不要看", "不用看", "不要检索", "别检索", "不需要检索", "不要扫描", "别读", "不要读", "不要回忆", "别回忆", "别搜索", "不要搜索", "don't check", "do not check", "don't read", "do not read", "don't look", "do not look", "without", "no need"]) {
        return Vec::new();
    }
    let mut purposes = Vec::new();
    for clause in m.split(['，', ',', '；', ';', '。', '\n']) {
        let mut pieces = vec![clause];
        for separator in ["并且", "同时", "然后", "还要", "也要", "以及", " and ", " then ", " also "] {
            // Keep the leading verb on either side when necessary: the full
            // clause below is also evaluated and explicit project-read wording
            // is recognized even when "再查" connects two requests.
            pieces = pieces.into_iter().flat_map(|p| p.split(separator)).collect();
        }
        pieces.push(clause);
        for part in pieces {
            let p = TurnPolicy::classify(part, None, has_project, false);
            if !matches!(p, TurnPolicy::Conversation | TurnPolicy::Plan) && !purposes.contains(&p) {
                purposes.push(p);
            }
        }
    }

    // Read and target signals must co-occur in a clause. A mention of a
    // project in one conversational statement plus "看看你" in another is
    // not a request to inspect that project.
    for clause in m.split(['，', ',', '；', ';', '。', '\n']) {
        let local_evidence = contains_any(clause, &["源码", "代码", "文件", "目录", "仓库", "readme", "src/", "src-tauri", "source", "file", "files", "directory", "directories", "repo", "repository", "diff", "git", "分支", "提交"]);
        let explicit_read = contains_any(clause, &["查", "看", "核实", "检查", "读取", "搜索", "找", "inspect", "check", "read", "find", "look", "search", "show"]);
        let scoped_local = named_project || has_project && contains_any(clause, &["当前项目", "这个项目", "本项目", "项目代码", "项目源码", "当前仓库", "current project", "this project", "current repo", "this repo"]);
        if local_evidence && explicit_read && scoped_local && !purposes.contains(&TurnPolicy::Project) {
            purposes.push(TurnPolicy::Project);
        }
    }
    purposes
}

impl TurnPolicy {
    pub(super) fn classify(message: &str, previous_user: Option<&str>, has_project: bool, named_project: bool) -> Self {
        let m = message.trim().to_lowercase();
        // Explicit continuation of a prior lookup can inherit its *read* scope.
        // Bare acknowledgements never inherit an executable plan or tool set.
        if is_read_continuation(&m) {
            return match previous_user.map(|s| Self::classify(s, None, has_project, named_project)) {
                Some(Self::Guide) => Self::Guide,
                Some(Self::Recall) => Self::Recall,
                Some(Self::Status) => Self::Status,
                Some(Self::Sessions) => Self::Sessions,
                Some(Self::Project) => Self::Project,
                _ => Self::Conversation,
            };
        }
        let status_only = subject_after_project_opt_out(&m);
        let subject = status_only.unwrap_or(&m);
        let any = |terms: &[&str]| contains_any(subject, terms);
        let deny_lookup = any(&["不要查", "别查", "不用查", "无需查", "不需要查", "别看", "不要看", "不用看", "不要检索", "别检索", "不需要检索", "不要扫描", "别读", "不要读", "不要搜索", "别搜索", "不要回忆", "别回忆", "don't check", "do not check", "don't read", "do not read", "don't search", "do not search"]);
        if deny_lookup { return Self::Conversation; }
        let deny_changes = any(&["不要执行", "别执行", "不要修改", "别修改", "不要改", "别改", "只读", "don't run", "do not run", "do not modify", "read only", "read-only"]);
        let read = any(&["查", "看", "检查", "核实", "读取", "列", "找", "搜索", "有哪些", "多少", "在哪", "check", "look", "list", "read", "find", "search", "inspect", "show", "where"]);
        let explicit_mutation = any(&["帮我修", "帮我改", "帮我优化", "请优化", "请修", "请改", "请修改", "请重构", "并修复", "并修改", "然后修复", "之后修改", "修改一下", "改一下", "写入", "运行测试", "执行命令", "派发任务", "提交到", "推送到", "合并到", "please fix", "please edit", "and fix", "and edit", "run tests", "commit changes", "push to", "merge into"]);
        let explanation = any(&["是什么", "什么是", "什么意思", "原理", "怎么", "如何", "怎样", "为什么", "解释", "介绍", "对比", "区别", "what is", "how does", "how to use", "explain", "difference"]);
        let product = any(&["astrism", "aureole", "aster", "native", "stella", "mirage", "lumen", "galaxia", "dispersion", "swarm", "project hub", "herdr", "magpie", "iris", "spark", "群聊", "星图", "分光", "插件", "worktree", "worktrees"]);
        let agent = any(&["agent", "agents", "代理", "codex", "claude", "antigravity", "agy", "aureole", "aster", "native", "omp", "pi", "dsh", "herdr", "成员", "终端", "群聊", "工作区"]);
        let status = any(&["状态", "在干嘛", "在做什么", "忙不忙", "进度", "做到哪", "进行到哪", "做完了吗", "完成了吗", "结束了吗", "正在跑", "在跑", "工作中", "卡住", "等待审批", "在线", "离线", "运行中", "可用", "status", "progress", "running", "working", "idle", "connected", "available"]);
        let memory = any(&["之前说", "以前说", "上次说", "记得", "还记", "回忆", "查记忆", "我的偏好", "remember", "recall", "last time", "previously"]);
        let local = named_project || any(&["项目", "仓库", "代码", "源码", "文件", "目录", "分支", "提交", "diff", "git", "readme", "cargo.toml", "src/", "src-tauri", ":\\", "project", "projects", "repo", "repos", "repository", "repositories", "file", "files", "folder", "folders", "directory", "directories", "branch", "branches", "commit", "commits", "source"]);
        let action = any(&["改代码", "修代码", "改一下", "修改", "修复", "优化", "改造", "实现", "添加", "更新", "构建", "重构", "删除", "写入", "创建", "新增", "运行", "执行", "派发", "委派", "安排", "下载", "安装", "定时", "计划任务", "提交", "推送", "合并", "implement", "fix", "refactor", "edit", "write", "create", "delete", "run", "dispatch", "delegate", "download", "schedule", "push", "merge"]);
        let actionable = local || agent || any(&["安排实验", "提醒我", "下载", "安装", "定时", "派发", "委派", "分光", "跑命令", "执行命令", "command", "schedule", "download", "delegate", "dispatch"]);
        let live_status = agent && status && !any(&["状态是什么", "状态什么意思", "status means"]);
        if status_only.is_some() {
            return if live_status && !explanation { Self::Status } else { Self::Conversation };
        }
        if explanation && product && !(agent && status && any(&["现在", "当前", "实际", "本机", "right now", "current"])) {
            return Self::Guide;
        }
        if live_status {
            return Self::Status;
        }
        if action && actionable && !explanation && !deny_changes && (!read || explicit_mutation) {
            return Self::Plan;
        }
        if memory { return Self::Recall; }
        let session = any(&["会话记录", "聊天记录", "对话记录", "历史会话", "会话列表", "会话内容", "聊天内容", "读会话", "转录", "session history", "chat history", "session content", "read session", "sessions", "transcript"]);
        if session && !explanation { return Self::Sessions; }

        if (local && (read || status) || has_project && read && any(&["这里", "这个", "当前", "check this", "inspect this"])) && !explanation { return Self::Project; }
        if product && any(&["功能", "支持", "入口", "设置", "配置", "文档", "help", "feature", "support", "setup", "guide"]) {
            return Self::Guide;
        }
        Self::Conversation
    }

    pub(super) fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Conversation => &[],
            Self::Guide => GUIDE,
            Self::Recall => MEMORY,
            Self::Status => STATUS,
            Self::Sessions => SESSIONS,
            Self::Project => PROJECT,
            Self::Plan => PLAN,
        }
    }

    pub(super) fn allows(self, name: &str) -> bool { self.tools().contains(&name) }

    pub(super) fn permits_plan(self) -> bool { self == Self::Plan }
    pub(super) fn needs_workspace(self) -> bool {
        // Live Agent queries use the status registry directly, never Lumen
        // project notes or an ambient workspace snapshot.
        matches!(self, Self::Project | Self::Plan | Self::Sessions)
    }
}

#[cfg(test)]
mod tests {
    use super::TurnPolicy::*;
    use super::TurnPolicy;
    #[test]
    fn routes_each_turn_to_a_narrow_tool_subset() {
        for (message, expected) in [
            ("你好", Conversation), ("解释一下 BFS", Conversation),
            ("不用查项目，解释一下 BFS", Conversation), ("为什么 Stella 动不动检索所有项目", Guide),
            ("Astrism 群聊怎么创建", Guide), ("你还记得之前我说的偏好吗", Recall),
            ("看看 Codex 现在在干嘛", Status), ("查看历史会话列表", Sessions),
            ("列出所有项目", Project), ("查看 Git 提交记录", Project), ("检查项目运行状态", Project),
            ("不要修改，检查项目文件", Project), ("请改代码并运行测试", Plan), ("帮我优化 Astrism 项目", Plan), ("看看项目哪里能优化", Project), ("请安排实验", Plan),
            ("OK", Conversation),
        ] {
            assert_eq!(TurnPolicy::classify(message, None, false, false), expected, "{message}");
        }
        assert_eq!(TurnPolicy::classify("查找 Astrism", None, false, true), Project);
        assert_eq!(TurnPolicy::classify("你好", None, true, false), Conversation);
        assert_eq!(TurnPolicy::classify("继续查", Some("看看 Codex 现在在干嘛"), false, false), Status);
        assert_eq!(TurnPolicy::classify("嗯", Some("列出所有项目"), false, false), Conversation);
        assert_eq!(TurnPolicy::classify("继续查", Some("请修改文件"), false, false), Conversation);
        assert!(Conversation.tools().is_empty());
        assert!(!Status.allows("list_projects"));
        assert_eq!(Guide.tools(), &["query_astrism_guide"]);
        assert_eq!(Recall.tools(), &["recall_memory"]);
        assert!(!Project.permits_plan());
        assert!(Plan.permits_plan());
    }
    #[test]
    fn status_requests_remain_narrow_even_when_project_access_is_declined() {
        for message in [
            "Codex 做到哪了",
            "别查项目，看看 Codex 现在在干嘛",
            "请不要查项目, Claude 进行到哪一步了？",
            "看看 Codex 的进度；不用查项目",
            "Don't check the project, is Codex running?",
        ] {
            let policy = TurnPolicy::classify(message, None, true, true);
            assert_eq!(policy, Status, "{message}");
            assert_eq!(policy.tools(), &["query_agent_status"]);
            assert!(!policy.needs_workspace());
            assert!(!policy.permits_plan());
            assert_eq!(TurnPolicy::classify("继续查", Some(message), true, true), Status);
        }
        for message in [
            "别查 Codex 做到哪了", "别查项目和 Codex 的状态",
            "别查项目，也不用看 Codex 的进度", "别查项目，查一下历史会话",
            "不用查项目，解释一下 BFS", "别查项目，帮我修代码",
            "不要查，看看 Codex 的状态", "别查项目，解释 Codex 状态是什么意思",
        ] {
            assert!(TurnPolicy::classify(message, None, true, true).tools().is_empty(), "{message}");
        }
        assert_eq!(TurnPolicy::classify("Astrism 群聊怎么创建", None, true, true).tools(), &["query_astrism_guide"]);
    }
    #[test]
    fn english_words_do_not_authorize_unrelated_tools() {
        assert!(!super::contains_term("read the report", "repo"));
        assert!(!super::contains_term("read the report", ""));
        assert!(super::contains_term("查my-repo的目录", "my-repo"));
        assert!(super::contains_term("查src/main.rs", "src/"));
        for message in [
            "Is my computer running?", "Compare the progress of these ideas",
            "Check my profile", "Read the report", "Show me different ideas",
            "Create a digital painting", "What does an idle reagent do?",
            "How does online shopping work?", "Run a quick mental calculation",
            "看看 codexify 的进度", "检查 gitlabber 的外观",
        ] {
            assert_eq!(TurnPolicy::classify(message, None, false, false), Conversation, "{message}");
        }
        for (message, expected) in [
            ("看看Codex现在在干嘛", Status), ("Pi 做到哪了", Status),
            ("AGY 还在跑吗", Status), ("Which agents are working?", Status),
            ("list my projects", Project), ("check the repositories", Project),
            ("show changed files", Project), ("inspect branches", Project),
            ("read the README.md", Project), ("请查 src/main.rs", Project),
            ("check C:\\data", Project), ("list sessions", Sessions),
            ("please fix the project", Plan), ("check git diff", Project),
        ] {
            assert_eq!(TurnPolicy::classify(message, None, false, false), expected, "{message}");
        }
    }

    #[test]
    fn repeated_calls_keep_the_same_scope() {
        for _ in 0..32 {
            assert!(Status.allows("query_agent_status"));
            assert!(!Status.allows("list_projects"));
            assert!(!Conversation.allows("recall_memory"));
        }
    }
}
