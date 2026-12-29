use astrism_lib::{
    builtin_skills,
    commands::stella::{extract_stella_plan, parse_galaxia_mentions},
    models::GalaxiaMember,
};
use std::collections::HashSet;

fn member(id: &str, display_name: &str) -> GalaxiaMember {
    GalaxiaMember {
        id: id.to_string(),
        agent_type: "codex".to_string(),
        display_name: display_name.to_string(),
        role: String::new(),
        avatar: None,
        model: None,
        reasoning_effort: None,
        agent_session_id: None,
        status: "idle".to_string(),
    }
}

#[test]
fn galaxia_mentions_resolve_id_and_display_name_without_duplicates() {
    let members = vec![
        member("codex", "后端架构师"),
        member("codex-2", "测试专家"),
    ];

    assert_eq!(
        parse_galaxia_mentions("@后端架构师 请看接口", &members),
        vec!["codex"]
    );
    assert_eq!(
        parse_galaxia_mentions("@codex-2 补回归测试", &members),
        vec!["codex-2"]
    );
    // @codex matches all codex-type members without duplicates
    assert_eq!(
        parse_galaxia_mentions("@后端架构师 @codex 再确认一遍 @后端架构师", &members),
        vec!["codex", "codex-2"]
    );
    // Repeated mention of the same display name deduplicates
    assert_eq!(
        parse_galaxia_mentions("@后端架构师 再确认一遍 @后端架构师", &members),
        vec!["codex"]
    );
}

#[test]
fn stella_plan_extraction_handles_fenced_plan_and_plain_replies() {
    let plain = "直接回复，无需执行计划。";
    let (clean_plain, none_plan) = extract_stella_plan(plain);
    assert_eq!(clean_plain, plain);
    assert!(none_plan.is_none());

    let with_plan = r#"已整理步骤。

```stella-plan
{"summary":"检查构建","steps":[{"title":"运行单测","kind":"agent","target":"codex","cwd":"D:\\code\\panel","payload":"cargo test"}]}
```"#;
    let (_, parsed) = extract_stella_plan(with_plan);
    let plan = parsed.expect("should parse stella-plan");
    assert_eq!(plan.summary, "检查构建");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].title, "运行单测");
}

#[test]
fn builtin_skills_have_unique_ids_and_non_empty_content() {
    let skills = builtin_skills::ALL_BUILTIN_SKILLS;
    assert!(!skills.is_empty());
    let mut seen = HashSet::new();
    for s in skills {
        assert!(seen.insert(s.id), "duplicate builtin skill id: {}", s.id);
        assert!(!s.content.trim().is_empty(), "empty builtin skill: {}", s.id);
    }
}
