//! Project discovery policy for Stella's `list_projects` tool.
use serde_json::Value;

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub(crate) struct KnownProject {
    pub path: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Default)]
pub(crate) struct ToolContext<'a> {
    pub cwd: Option<&'a str>,
    pub known_projects: &'a [KnownProject],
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
        let scope = args["scope"].as_str().unwrap_or(if query.is_some() {
            "search"
        } else if context.cwd.is_some() {
            "current"
        } else {
            "all"
        });
        let scope = match scope {
            "current" => match context.cwd {
                Some(cwd) => DiscoveryScope::Current(normalize_path_key(cwd)),
                None => DiscoveryScope::All,
            },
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
            "all" => DiscoveryScope::All,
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
    fn defaults_to_all_when_no_cwd_and_current_when_cwd_is_present() {
        let fallback = Discovery::parse(&json!({}), &ToolContext::default()).unwrap();
        assert_eq!(fallback.name(), "all");
        assert!(fallback.matches("/projects/any"));
        assert!(!fallback.include_history && !fallback.scan_history() && !fallback.include_git);

        let context = ToolContext {
            cwd: Some("/projects/Astrism"),
            ..Default::default()
        };
        let current = Discovery::parse(&json!({}), &context).unwrap();
        assert_eq!(current.name(), "current");
        assert!(current.matches("/projects/Astrism"));
        assert!(!current.matches("/projects/other"));
        assert!(!current.include_history && !current.scan_history() && !current.include_git);
    }

    #[test]
    fn specific_search_matches_path_or_display_name() {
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
    fn all_scope_is_always_allowed() {
        let all = Discovery::parse(&json!({"scope":"all"}), &ToolContext::default()).unwrap();
        assert!(all.matches("/projects/other") && !all.scan_history() && !all.include_git);
        let expanded = Discovery::parse(
            &json!({"scope":"all","include_history":true,"include_git_branch":true}),
            &ToolContext::default(),
        )
        .unwrap();
        assert!(expanded.scan_history() && expanded.include_git);
    }
}
