//! Built-in agent skills bundled with Astrism and registered through Magpie's
//! shared skill library (`library/skills/<id>/SKILL.md` + `library.json` +
//! `magpie library sync`).

use crate::plugins::PluginConfig;

pub struct BuiltinSkill {
    pub id: &'static str,
    pub content: &'static str,
}

pub const ASTRISM_GALAXIA_MCP_SKILL: BuiltinSkill = BuiltinSkill {
    id: "astrism-galaxia-mcp",
    content: include_str!("../builtin_skills/astrism-galaxia-mcp/SKILL.md"),
};

pub const AGENT_ADAPTER: BuiltinSkill = BuiltinSkill {
    id: "astrism-agent-adapter",
    content: include_str!("../builtin_skills/astrism-agent-adapter/SKILL.md"),
};

pub const GRILL_ME_SKILL: BuiltinSkill = BuiltinSkill {
    id: "grill-me",
    content: include_str!("../builtin_skills/grill-me/SKILL.md"),
};

pub const DIAGNOSING_BUGS_SKILL: BuiltinSkill = BuiltinSkill {
    id: "diagnosing-bugs",
    content: include_str!("../builtin_skills/diagnosing-bugs/SKILL.md"),
};

pub const CODE_REVIEW_SKILL: BuiltinSkill = BuiltinSkill {
    id: "code-review",
    content: include_str!("../builtin_skills/code-review/SKILL.md"),
};

pub const IMPROVE_CODEBASE_ARCHITECTURE_SKILL: BuiltinSkill = BuiltinSkill {
    id: "improve-codebase-architecture",
    content: include_str!("../builtin_skills/improve-codebase-architecture/SKILL.md"),
};

pub const HANDOFF_SKILL: BuiltinSkill = BuiltinSkill {
    id: "handoff",
    content: include_str!("../builtin_skills/handoff/SKILL.md"),
};

pub const GRILL_WITH_DOCS_SKILL: BuiltinSkill = BuiltinSkill {
    id: "grill-with-docs",
    content: include_str!("../builtin_skills/grill-with-docs/SKILL.md"),
};

pub const GALAXIA_COLLABORATION_SKILL: BuiltinSkill = BuiltinSkill {
    id: "galaxia-collaboration",
    content: include_str!("../builtin_skills/galaxia-collaboration/SKILL.md"),
};

pub const IRIS_VISUALIZATION_SKILL: BuiltinSkill = BuiltinSkill {
    id: "iris-visualization",
    content: include_str!("../builtin_skills/iris-visualization/SKILL.md"),
};

/// Optional, self-contained skills exposed in Aureole’s native tool catalog.
pub const AUREOLE_SKILLS: &[BuiltinSkill] = &[
    GRILL_ME_SKILL,
    DIAGNOSING_BUGS_SKILL,
    CODE_REVIEW_SKILL,
    IMPROVE_CODEBASE_ARCHITECTURE_SKILL,
    HANDOFF_SKILL,
    GRILL_WITH_DOCS_SKILL,
    GALAXIA_COLLABORATION_SKILL,
    IRIS_VISUALIZATION_SKILL,
];

impl BuiltinSkill {
    pub fn description(&self) -> &str {
        self.content.lines().find_map(|line| line.strip_prefix("description: ").map(str::trim)).unwrap_or("")
    }
}

pub fn aureole_skill(id: &str) -> Option<&'static BuiltinSkill> {
    AUREOLE_SKILLS.iter().find(|skill| skill.id == id)
}

pub const ALL_BUILTIN_SKILLS: &[BuiltinSkill] = &[
    ASTRISM_GALAXIA_MCP_SKILL,
    AGENT_ADAPTER,
    GRILL_ME_SKILL,
    DIAGNOSING_BUGS_SKILL,
    CODE_REVIEW_SKILL,
    IMPROVE_CODEBASE_ARCHITECTURE_SKILL,
    HANDOFF_SKILL,
    GRILL_WITH_DOCS_SKILL,
    GALAXIA_COLLABORATION_SKILL,
    IRIS_VISUALIZATION_SKILL,
];

/// Register all bundled built-in skills into Magpie's resource library and
/// trigger `magpie library sync` when newly registered or updated.
pub async fn sync_builtin_skills(plugins_cfg: &PluginConfig) {
    if plugins_cfg.is_plugin_disabled("magpie") {
        return;
    }
    for skill in ALL_BUILTIN_SKILLS {
        if let Err(err) = crate::plugins::magpie::library::register_builtin_skill(
            plugins_cfg,
            &plugins_cfg.magpie,
            skill.id,
            skill.content,
        )
        .await
        {
            eprintln!("通过 Magpie 注册内置 Skill（{}）失败：{err}", skill.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "astrism-builtin-skills-magpie-test-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn galaxia_mcp_skill_documents_all_bridge_tools() {
        let content = ASTRISM_GALAXIA_MCP_SKILL.content;
        assert!(content.starts_with("---\nname: astrism-galaxia-mcp\n"));
        assert!(content.contains("description:"));
        for tool_name in crate::mcp_bridge::TOOL_NAMES {
            assert!(
                content.contains(tool_name),
                "built-in skill missing MCP tool {tool_name}"
            );
        }
    }

    #[test]
    fn grill_me_skill_has_valid_frontmatter_and_body() {
        let content = GRILL_ME_SKILL.content;
        assert!(content.starts_with("---\nname: grill-me\n"));
        assert!(content.contains("description:"));
        assert!(content.contains("design tree"));
        assert!(ALL_BUILTIN_SKILLS.iter().any(|s| s.id == "grill-me"));
    }

    #[test]
    fn registers_into_magpie_library_and_preserves_user_agent_edits() {
        let root = temp_root();
        let lib_path = root.join("library.json");
        std::fs::write(
            &lib_path,
            serde_json::to_string_pretty(&json!({
                "mcpHub": true,
                "skillRouter": false,
                "skills": []
            }))
            .unwrap(),
        )
        .unwrap();

        let plugins_cfg = PluginConfig::default();
        let changed = crate::plugins::magpie::library::register_builtin_skill_in_dir(
            &root,
            &plugins_cfg,
            ASTRISM_GALAXIA_MCP_SKILL.id,
            ASTRISM_GALAXIA_MCP_SKILL.content,
        )
        .unwrap();
        assert!(changed);

        let skill_file = root
            .join("library")
            .join("skills")
            .join("astrism-galaxia-mcp")
            .join("SKILL.md");
        assert_eq!(
            std::fs::read_to_string(&skill_file).unwrap(),
            ASTRISM_GALAXIA_MCP_SKILL.content
        );

        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&lib_path).unwrap()).unwrap();
        let (_, _, skills, _, _) =
            crate::plugins::magpie::library::parse_library_json_value(&raw, Some(&root));
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "astrism-galaxia-mcp");
        assert_eq!(skills[0].source, "astrism-builtin");
        assert!(skills[0].own);
        assert!(!skills[0].description.is_empty());
        assert!(skills[0].agents.contains(&"claude".to_string()));
        assert!(skills[0].agents.contains(&"codex".to_string()));

        // Re-running with identical content is a no-op.
        let changed_again = crate::plugins::magpie::library::register_builtin_skill_in_dir(
            &root,
            &plugins_cfg,
            ASTRISM_GALAXIA_MCP_SKILL.id,
            ASTRISM_GALAXIA_MCP_SKILL.content,
        )
        .unwrap();
        assert!(!changed_again);

        // User customizes agents in library.json -> subsequent sync preserves it.
        let mut edited = raw;
        edited["skills"][0]["agents"] = json!(["claude"]);
        std::fs::write(&lib_path, serde_json::to_string_pretty(&edited).unwrap()).unwrap();

        let _ = crate::plugins::magpie::library::register_builtin_skill_in_dir(
            &root,
            &plugins_cfg,
            ASTRISM_GALAXIA_MCP_SKILL.id,
            ASTRISM_GALAXIA_MCP_SKILL.content,
        )
        .unwrap();
        let after: Value =
            serde_json::from_str(&std::fs::read_to_string(&lib_path).unwrap()).unwrap();
        assert_eq!(after["skills"][0]["agents"], json!(["claude"]));

        let _ = std::fs::remove_dir_all(&root);
    }
}
