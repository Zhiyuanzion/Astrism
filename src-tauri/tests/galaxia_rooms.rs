use astrism_lib::builtin_skills;
use std::collections::HashSet;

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
