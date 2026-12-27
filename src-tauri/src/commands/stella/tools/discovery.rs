//! Pure project discovery policy; no filesystem, history reads or Git calls.
use serde_json::Value;

#[derive(Debug, serde::Deserialize)]
pub(crate) struct KnownProject {
    pub path: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Default)]
pub(crate) struct ToolContext<'a> {
    pub cwd: Option<&'a str>,
    pub known_projects: &'a [KnownProject],
    pub allow_inventory: bool,
}

pub(super) fn normalize_path_key(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(['\\', '/']);
    #[cfg(target_os = "windows")]
    {
        let stripped = trimmed
            .strip_prefix(r"\\?\")
            .unwrap_or(trimmed)
            .replace('/', "\\");
        stripped.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        trimmed.to_string()
    }
}

/// The only extra authorization gate is a full inventory; ordinary targeted
/// lookups never rely on brittle natural-language classification. A vague or
/// negated request must not widen the scope selected by the tool call.
pub(crate) fn explicit_inventory_request(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    if [
        "不要",
        "不想",
        "不需要",
        "不用",
        "无需",
        "不必",
        "禁止",
        "停止",
        "别检索",
        "别扫描",
        "别查",
        "别列",
        "别看",
        "别搜索",
        "别遍历",
        "为什么",
        "动不动",
        "not ",
        "don't ",
        "don’t ",
        "without ",
        "no need",
        "why ",
    ]
    .iter()
    .any(|w| m.contains(w))
    {
        return false;
    }

    // The quantifier must refer to the projects themselves. In particular,
    // "项目有哪些文件" and "list all files in my project" stay targeted.
    static INVENTORY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?x)
            (?:
                (?:所有|全部|全量|各个?|有哪些|都有什么|有多少个?)的? \s* (?:项目|仓库|工作区)
                    (?:列表|清单)? \s* (?:$|[，。？！、,.;!?；的中里下和及并])
              | (?:列出|列一下)(?:我|本机|当前)?的? \s* (?:项目|仓库|工作区)
                    \s* (?:$|[，。？！、,.;!?；])
              | (?:项目|仓库|工作区) (?:列表|清单|都?有哪些|有多少个?) \s* (?:$|[，。？！、,.;!?；])
              | \b(?:all|which|what|list|how\s+many)\s+(?:(?:my|our|the)\s+)?(?:projects|repos|repositories|workspaces)\b
              | \b(?:project|repository|repo|workspace)\s+list\b
            )").expect("valid project inventory pattern")
    });
    INVENTORY.is_match(&m)
}

#[derive(Debug, PartialEq, Eq)]
enum DiscoveryScope {
    Current(String),
    Search(String),
    All,
}

#[derive(Debug)]
pub(super) struct Discovery {
    scope: DiscoveryScope,
    pub(super) include_history: bool,
    pub(super) include_git: bool,
}

impl Discovery {
    pub(super) fn parse(args: &Value, context: &ToolContext<'_>) -> Result<Self, String> {
        let query = args["query"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let scope =
            args["scope"]
                .as_str()
                .unwrap_or(if query.is_some() { "search" } else { "current" });
        let scope = match scope {
            "current" => {
                let cwd = context.cwd.ok_or("当前没有绑定项目。请提供明确的项目名称/路径，或在用户要求查看全部项目时选择 all")?;
                DiscoveryScope::Current(normalize_path_key(cwd))
            }
            "search" => {
                let q = query.ok_or("search 需要具体项目名称或路径")?;
                if q.chars().count() > 256 {
                    return Err("项目查询过长".into());
                }
                let q = normalize_path_key(q);
                if !q.chars().any(char::is_alphanumeric) {
                    return Err("请提供具体的项目名或路径关键词".into());
                }
                DiscoveryScope::Search(q)
            }
            "all" if context.allow_inventory => DiscoveryScope::All,
            "all" => {
                return Err(
                    "只有用户明确要求查看所有项目时才可使用 all；针对具体项目请选择 search".into(),
                )
            }
            _ => return Err("未知项目查找范围".into()),
        };
        Ok(Self {
            scope,
            include_history: args["include_history"].as_bool().unwrap_or(false),
            include_git: args["include_git_branch"].as_bool().unwrap_or(false),
        })
    }
    pub(super) fn matches(&self, raw: &str) -> bool {
        match &self.scope {
            DiscoveryScope::Current(cwd) => normalize_path_key(raw) == *cwd,
            DiscoveryScope::Search(query) => normalize_path_key(raw).contains(query),
            DiscoveryScope::All => true,
        }
    }
    pub(super) fn matches_label(&self, label: &str) -> bool {
        match &self.scope {
            DiscoveryScope::Search(query) => {
                !label.is_empty() && normalize_path_key(label).contains(query)
            }
            _ => false,
        }
    }
    pub(super) fn scan_history(&self) -> bool {
        self.include_history && self.scope == DiscoveryScope::All
    }
    pub(super) fn name(&self) -> &'static str {
        match self.scope {
            DiscoveryScope::Current(_) => "current",
            DiscoveryScope::Search(_) => "search",
            DiscoveryScope::All => "all",
        }
    }
    pub(super) fn limit(&self) -> usize {
        if self.scope == DiscoveryScope::All {
            50
        } else {
            8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unqualified_request_has_no_discovery_and_never_scans_or_probes_git() {
        assert!(Discovery::parse(&json!({}), &ToolContext::default()).is_err());
        assert!(Discovery::parse(
            &json!({"include_history":true,"include_git_branch":true}),
            &ToolContext::default()
        )
        .is_err());
        let context = ToolContext {
            cwd: Some("/projects/Astrism"),
            ..Default::default()
        };
        let current = Discovery::parse(&json!({}), &context).unwrap();
        assert!(current.matches("/projects/Astrism"));
        assert!(!current.matches("/projects/other"));
        assert!(!current.include_history && !current.scan_history() && !current.include_git);
    }

    #[test]
    fn specific_search_matches_path_or_display_name_before_inspection() {
        let context = ToolContext::default();
        let direct =
            Discovery::parse(&json!({"scope":"search","query":"Astrism"}), &context).unwrap();
        assert!(direct.matches("/projects/Astrism"));
        assert!(direct.matches_label("Astrism 開発"));
        assert!(!direct.matches("/projects/other"));
        assert!(!direct.scan_history() && !direct.include_git);
        let cached = Discovery::parse(
            &json!({"scope":"search","query":"Astrism","include_history":true}),
            &context,
        )
        .unwrap();
        assert!(cached.include_history && !cached.scan_history());
        assert!(Discovery::parse(&json!({"scope":"search","query":"/"}), &context).is_err());
        assert!(Discovery::parse(&json!({"scope":"search"}), &context).is_err());
    }

    #[test]
    fn an_inventory_must_quantify_projects_not_files_or_branches() {
        let all = json!({"scope":"all", "include_history":true, "include_git_branch":true});
        for message in [
            "看看这个项目有哪些文件",
            "列出项目的所有分支",
            "查看仓库里有多少个目录",
            "列出项目文件",
            "列出项目 目录",
            "找一下 Astrism 项目里的全部测试",
            "不用列出所有项目，只看 Astrism",
            "别列出全部仓库",
            "别遍历所有项目",
            "项目列表组件在哪里",
            "list all files in this project",
            "list project files",
            "check all project branches",
            "without listing all projects, check the current repo",
            "don't scan all repositories",
        ] {
            let context = ToolContext {
                allow_inventory: explicit_inventory_request(message),
                ..Default::default()
            };
            assert!(Discovery::parse(&all, &context).is_err(), "{message}");
        }
        for message in [
            "列出项目",
            "列出我的项目",
            "我有哪些项目？",
            "列出本机所有的项目",
            "查看仓库列表",
            "看看我有多少个工作区",
            "盘点当前各项目的目录和 Git 分支",
            "list my projects",
            "show all repositories",
            "which workspaces do I have?",
        ] {
            assert!(explicit_inventory_request(message), "{message}");
        }
    }

    #[test]
    fn all_requires_explicit_user_inventory_and_optional_history_git_flags() {
        assert!(!explicit_inventory_request("你好"));
        assert!(!explicit_inventory_request("为什么动不动检索所有项目"));
        assert!(!explicit_inventory_request("不要列出所有项目"));
        assert!(explicit_inventory_request("列出所有项目"));
        assert!(explicit_inventory_request("我有哪些项目"));
        assert!(explicit_inventory_request("list my projects"));
        assert!(Discovery::parse(&json!({"scope":"all"}), &ToolContext::default()).is_err());
        let inventory = ToolContext {
            allow_inventory: true,
            ..Default::default()
        };
        let all = Discovery::parse(&json!({"scope":"all"}), &inventory).unwrap();
        assert!(all.matches("/projects/other") && !all.scan_history() && !all.include_git);
        let expanded = Discovery::parse(
            &json!({"scope":"all","include_history":true,"include_git_branch":true}),
            &inventory,
        )
        .unwrap();
        assert!(expanded.scan_history() && expanded.include_git);
    }
}
