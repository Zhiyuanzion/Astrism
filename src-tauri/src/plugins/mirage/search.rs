use super::*;

pub fn tokenize_mixed(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii = String::new();
    let mut previous_cjk = None;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            ascii.push(ch.to_ascii_lowercase());
            previous_cjk = None;
            continue;
        }
        if !ascii.is_empty() {
            tokens.push(std::mem::take(&mut ascii));
        }
        if matches!(
            ch,
            '\u{3041}'..='\u{309f}' | '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}'
                | '\u{31f0}'..='\u{31ff}'
                | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
                | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}'
                | '\u{1b000}'..='\u{1b16f}'
                | '\u{20000}'..='\u{2ee5f}' | '\u{2f800}'..='\u{2fa1f}'
                | '\u{30000}'..='\u{3347f}'
        ) {
            if let Some(previous) = previous_cjk {
                tokens.push([previous, ch].into_iter().collect());
            }
            tokens.push(ch.to_string());
            previous_cjk = Some(ch);
        } else {
            previous_cjk = None;
        }
    }
    if !ascii.is_empty() {
        tokens.push(ascii);
    }
    tokens
}

#[derive(Default)]
pub struct SearchField {
    pub length: usize,
    pub frequencies: BTreeMap<String, usize>,
}

impl SearchField {
    pub fn new(text: &str) -> Self {
        let mut field = Self::default();
        for token in tokenize_mixed(text) {
            // CJK bigrams overlap their unigrams. Count each position once for length normalization.
            if token.is_ascii() || token.chars().count() == 1 {
                field.length += 1;
            }
            *field.frequencies.entry(token).or_default() += 1;
        }
        field
    }
}

pub fn search_boost(item: &MirageMemoryItem, now: u64) -> f64 {
    let pinned = if item.pinned { 0.35 } else { 0.0 };
    let confidence = f64::from(item.confidence.min(100)) / 100.0 * 0.2;
    let item_ts = item.updated_at_ms.max(item.created_at_ms);
    let age_days = now.saturating_sub(item_ts) as f64 / 86_400_000.0;
    pinned + confidence + 0.25 / (1.0 + age_days / 30.0)
}

pub fn search_memories<'a>(
    items: impl Iterator<Item = &'a MirageMemoryItem>,
    query: &str,
    limit: usize,
) -> Vec<MirageSearchHit> {
    const WEIGHTS: [f64; 4] = [1.0, 0.6, 0.4, 0.25];
    const K1: f64 = 1.2;
    const B: f64 = 0.75;

    let limit = if limit == 0 {
        DEFAULT_SEARCH_LIMIT
    } else {
        limit.min(MAX_SEARCH_LIMIT)
    };
    let now = now_ms();
    let mut ranked = Vec::new();
    if query.trim().is_empty() {
        ranked.extend(items.map(|item| (item, search_boost(item, now), Vec::new())));
    } else {
        let terms: std::collections::BTreeSet<_> = tokenize_mixed(query).into_iter().collect();
        if terms.is_empty() {
            return Vec::new();
        }
        let documents: Vec<_> = items
            .map(|item| {
                let category = normalize_category(&item.category);
                let fields = [
                    SearchField::new(&item.content),
                    SearchField::new(&format!("{category} {}", category_label(&category))),
                    SearchField::new(&normalize_scope(&item.scope)),
                    SearchField::new(&item.sources.join(" ")),
                ];
                (item, fields)
            })
            .collect();
        if documents.is_empty() {
            return Vec::new();
        }
        let n = documents.len() as f64;
        let average_lengths: [f64; 4] = std::array::from_fn(|i| {
            documents
                .iter()
                .map(|(_, fields)| fields[i].length)
                .sum::<usize>() as f64
                / n
        });
        let idfs: Vec<_> = terms
            .into_iter()
            .filter_map(|term| {
                let df = documents
                    .iter()
                    .filter(|(_, fields)| {
                        fields
                            .iter()
                            .any(|field| field.frequencies.contains_key(&term))
                    })
                    .count() as f64;
                (df > 0.0).then(|| {
                    let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.0);
                    (term, idf)
                })
            })
            .collect();

        for (item, fields) in documents {
            let length_norms: [f64; 4] = std::array::from_fn(|i| {
                // A field with mean length zero has no matches.
                let relative_length = if average_lengths[i] > 0.0 {
                    fields[i].length as f64 / average_lengths[i]
                } else {
                    0.0
                };
                K1 * (1.0 - B + B * relative_length)
            });
            let mut bm25_score = 0.0;
            let mut matched_terms = Vec::new();
            for (term, idf) in &idfs {
                let mut term_score = 0.0;
                for (i, field) in fields.iter().enumerate() {
                    if let Some(&frequency) = field.frequencies.get(term) {
                        let tf = frequency as f64;
                        term_score += WEIGHTS[i] * tf * (K1 + 1.0) / (tf + length_norms[i]);
                    }
                }
                if term_score > 0.0 {
                    bm25_score += idf * term_score;
                    matched_terms.push(term.clone());
                }
            }
            if bm25_score > 0.0 {
                ranked.push((item, bm25_score + search_boost(item, now), matched_terms));
            }
        }
    }

    ranked.sort_by(|(a, score_a, _), (b, score_b, _)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
    });
    ranked
        .into_iter()
        .take(limit)
        .map(|(item, score, matched_terms)| MirageSearchHit {
            item: item.clone(),
            score: (score * 10_000.0).round() / 10_000.0,
            matched_terms,
        })
        .collect()
}

pub fn specific_filter(filter: Option<&str>) -> Option<&str> {
    filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
}

/// Browse or search using exact scopes. The "scoped" filter selects all non-global entries.
pub fn search_items_filtered(
    state: &MirageState,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    temporal_state: Option<&str>,
    pinned_only: bool,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let scope = specific_filter(scope).map(normalize_scope);
    let category = specific_filter(category).map(normalize_category);
    let temporal = specific_filter(temporal_state).map(normalize_temporal);
    let items = state.items.iter().filter(|item| {
        (!pinned_only || item.pinned)
            && !item.is_merged()
            && scope.as_deref().is_none_or(|scope| {
                let item_scope = normalize_scope(&item.scope);
                if scope == "scoped" {
                    item_scope != "global"
                } else {
                    item_scope == scope
                }
            })
            && category
                .as_deref()
                .is_none_or(|category| item.category == category)
            && temporal
                .as_deref()
                .is_none_or(|temporal| item.temporal_state == temporal)
            && (temporal_state.is_some() || item.temporal_state != "expired")
    });
    search_memories(items, query, limit)
}

pub fn search_items(
    state: &MirageState,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    temporal_state: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    search_items_filtered(state, query, scope, category, temporal_state, false, limit)
}

pub fn search_from_disk(
    config_path: &Path,
    query: &str,
    scope: Option<&str>,
    category: Option<&str>,
    limit: usize,
) -> Vec<MirageSearchHit> {
    let state = load_persisted_state(&resolve_mirage_path(config_path), &[]);
    search_items(&state, query, scope, category, None, limit)
}

pub fn normalized_key(text: &str) -> String {
    text.trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        let mut shortened = collected;
        shortened.pop();
        shortened.push('…');
        shortened
    } else {
        collected
    }
}

