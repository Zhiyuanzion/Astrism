//! Read-only bundled product documentation. Deliberately separate from user,
//! persona, project state and memory; no filesystem/network lookup at runtime.

use serde_json::{json, Value};

const DOCUMENT: &str = include_str!("../../../../builtin_docs/astrism-guide.md");
const MAX_SECTION_CHARS: usize = 1_200;
const MAX_SEARCH_RESULTS: usize = 2;
const MAX_QUERY_CHARS: usize = 128;

#[derive(Debug)]
struct Section<'a> {
    id: &'a str,
    title: &'a str,
    keywords: &'a str,
    body: &'a str,
}

fn sections() -> Vec<Section<'static>> {
    DOCUMENT
        .split("\n## ")
        .skip(1)
        .filter_map(|section| {
            let (header, rest) = section.split_once('\n')?;
            let (id, title) = header.split_once(" | ")?;
            let (tags, body) = rest.split_once('\n')?;
            let keywords = tags.strip_prefix("关键词：")?;
            Some(Section {
                id,
                title,
                keywords,
                body: body.trim(),
            })
        })
        .collect()
}

fn catalog(sections: &[Section<'_>]) -> Vec<Value> {
    sections
        .iter()
        .map(|s| json!({"topic":s.id,"title":s.title}))
        .collect()
}

fn item(section: &Section<'_>) -> Value {
    let bounded: String = section.body.chars().take(MAX_SECTION_CHARS).collect();
    json!({"topic":section.id,"title":section.title,"content":bounded,
        "truncated":section.body.chars().count() > MAX_SECTION_CHARS})
}

fn score(section: &Section<'_>, query: &str) -> usize {
    let mut score = 0;
    let id = section.id.to_lowercase();
    let title = section.title.to_lowercase();
    let body = section.body.to_lowercase();
    if id == query || title == query {
        score += 100;
    }
    if title.contains(query) || id.contains(query) {
        score += 25;
    }
    if body.contains(query) {
        score += 8;
    }
    // Chinese natural-language questions often omit whitespace; match known
    // bilingual aliases anywhere in the input, weighting more specific ones.
    for keyword in section.keywords.split('|').map(str::to_lowercase) {
        let n = keyword.chars().count();
        if n < 2 {
            continue;
        }
        if query.contains(&keyword) {
            score += 3 * n.min(16);
        } else if query.chars().count() >= 2 && keyword.contains(query) {
            score += 5;
        }
    }
    score
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    let value = args[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("需要非空字符串参数 {key}"))?;
    if value.chars().count() > MAX_QUERY_CHARS {
        return Err(format!("{key} 过长，最多 {MAX_QUERY_CHARS} 字符"));
    }
    Ok(value)
}

pub(super) fn query(args: &Value) -> Result<(String, String), String> {
    if !args.is_object() {
        return Err("指南查询参数必须为对象".into());
    }
    let sections = sections();
    let action = required(args, "action")?;
    let (result, detail) = match action {
        "list" => (
            json!({"topics":catalog(&sections)}),
            "列出 Astrism 指南主题".into(),
        ),
        "read" => {
            let topic = required(args, "topic")?;
            let section = sections
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(topic))
                .ok_or_else(|| {
                    "没有此指南主题；请用 list 查看有效编号，或用 search 查关键词".to_string()
                })?;
            (
                json!({"section":item(section)}),
                format!("查看指南：{}", section.title),
            )
        }
        "search" => {
            let query = required(args, "query")?.to_lowercase();
            let mut matches: Vec<_> = sections
                .iter()
                .filter_map(|s| {
                    let score = score(s, &query);
                    (score > 0).then_some((s, score))
                })
                .collect();
            matches.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(b.0.id)));
            if matches.is_empty() {
                (
                    json!({"matches":[],"topics":catalog(&sections),"hint":"无匹配；可尝试更短的关键词或按主题 read"}),
                    "没有匹配的指南主题".into(),
                )
            } else {
                let matching = matches.len();
                let results = matches
                    .iter()
                    .take(MAX_SEARCH_RESULTS)
                    .map(|(s, _)| item(s))
                    .collect::<Vec<_>>();
                (
                    json!({"matches":results,"total_matches":matching,
                    "more_topics":matches.iter().skip(MAX_SEARCH_RESULTS).map(|(s,_)|json!({"topic":s.id,"title":s.title})).collect::<Vec<_>>() }),
                    format!(
                        "找到 {matching} 个指南主题，返回最相关的 {}",
                        matching.min(MAX_SEARCH_RESULTS)
                    ),
                )
            }
        }
        _ => return Err("action 必须是 list、read 或 search".into()),
    };
    Ok((
        json!({"source":"Astrism 内置产品指南（随当前构建发布；并非实时状态）","result":result})
            .to_string(),
        detail,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(args: Value) -> Value {
        serde_json::from_str(&query(&args).unwrap().0).unwrap()
    }

    #[test]
    fn current_guide_is_well_formed_and_bounded() {
        let sections = sections();
        assert_eq!(sections.len(), DOCUMENT.matches("\n## ").count());
        assert!(sections.len() >= 10);
        let mut ids = std::collections::HashSet::new();
        for s in &sections {
            assert!(ids.insert(s.id) && !s.body.is_empty() && !s.keywords.is_empty());
            assert!(s.body.chars().count() <= MAX_SECTION_CHARS, "{}", s.id);
        }
        let listing = result(json!({"action":"list"}));
        assert_eq!(
            listing["result"]["topics"].as_array().unwrap().len(),
            sections.len()
        );
        assert!(listing["result"]["topics"][0].get("content").is_none());
    }

    #[test]
    fn natural_chinese_search_and_exact_topic() {
        let group =
            result(json!({"action":"search","query":"最近看不到项目文件夹，怎么新建群聊？"}));
        let matches = group["result"]["matches"].as_array().unwrap();
        assert_eq!(matches[0]["topic"], "project-chat");
        assert!(matches[0]["content"].as_str().unwrap().contains("不会自动"));
        assert!(matches.len() <= MAX_SEARCH_RESULTS);
        let timeout = result(json!({"action":"read","topic":"execution-timeout"}));
        let text = timeout["result"]["section"]["content"].as_str().unwrap();
        assert!(text.contains("20 分钟") && text.contains("不会回滚"));
        assert!(!text.contains("C:\\"));
        let intro = result(json!({"action":"search","query":"Astrism 是什么产品"}));
        assert_eq!(intro["result"]["matches"][0]["topic"], "overview");
    }

    #[test]
    fn missing_topics_and_invalid_input_do_not_read_other_files() {
        let empty = result(json!({"action":"search","query":"zzzz-nonexistent-feature-54321"}));
        assert_eq!(empty["result"]["matches"], json!([]));
        assert!(empty["result"]["topics"].is_array());
        assert!(query(&json!({"action":"read","topic":"../../private.txt"})).is_err());
        assert!(query(&json!({"action":"read","topic":"missing"})).is_err());
        assert!(query(&json!({"action":"search","query":"x".repeat(129)})).is_err());
        assert!(query(&json!({"action":"unknown"})).is_err());
    }
}
