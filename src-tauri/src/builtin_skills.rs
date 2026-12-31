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
            &plugins_cfg.magpie(),
            skill.id,
            skill.content,
        )
        .await
        {
            eprintln!("通过 Magpie 注册内置 Skill（{}）失败：{err}", skill.id);
        }
    }
}
