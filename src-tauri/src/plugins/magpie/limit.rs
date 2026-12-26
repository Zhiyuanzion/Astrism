//! Display the configured Magpie key's quota using the existing quota UI.

use super::models::{MagpieQuotaItem, MagpieQuotasResponse, MagpieWindow};
use crate::models::now_ms;
use serde_json::{json, Value};

pub(super) struct KeyLimit {
    pub item: MagpieQuotaItem,
    pub capped: bool,
}

impl KeyLimit {
    pub(super) fn into_response(self) -> MagpieQuotasResponse {
        MagpieQuotasResponse {
            lowest_remaining_pct: self.item.min_remaining_pct,
            items: vec![self.item],
            usage: None,
            fetched_at_ms: now_ms(),
        }
    }
}

pub(super) fn parse_key_limit(payload: &Value) -> Result<KeyLimit, String> {
    const INVALID: &str = "Magpie 限额数据无法识别";
    let mut entries: Vec<&Value> = payload
        .get("limit")
        .filter(|value| !value.is_null())
        .into_iter()
        .collect();
    if let Some(extra) = payload.get("limits").and_then(Value::as_array) {
        entries.extend(extra);
    }
    let uncapped = entries.is_empty() && (payload["limited"] == false || payload["full"] == true);

    let mut windows = Vec::new();
    for entry in entries {
        let positive = |key: &str| entry[key].as_f64().filter(|number| *number > 0.0);
        let (cap, used_key, left_key, money) = if let Some(cap) = positive("costLimit") {
            (cap, "cost", "costLeft", true)
        } else if let Some(cap) = positive("tokenLimit") {
            (cap, "tokens", "tokensLeft", false)
        } else {
            continue;
        };
        // Magpie omits zero values, so a missing field is not an error.
        let number = |key: &str| match entry.get(key) {
            None => Ok(None),
            Some(value) => value
                .as_f64()
                .filter(|number| *number >= 0.0)
                .map(Some)
                .ok_or(INVALID),
        };
        let used = number(used_key)?.unwrap_or(0.0);
        let reported = number(left_key)?.unwrap_or(cap);
        let left = if entry["spent"] == true || used >= cap {
            0.0
        } else {
            (cap - used).min(reported)
        };
        let amount = |value: f64| {
            if money {
                format!("${value:.2}")
            } else {
                format!("{value:.0} tokens")
            }
        };
        let name = match entry["period"].as_str() {
            Some("total") => "累计限额",
            Some("day" | "daily") => "每日限额",
            Some("week" | "weekly") => "每周限额",
            Some("month" | "monthly") => "每月限额",
            _ => "密钥限额",
        };
        let remaining_pct = (left / cap * 100.0).clamp(0.0, 100.0);
        windows.push(MagpieWindow {
            name: name.to_string(),
            label: name.to_string(),
            remaining_pct: Some(remaining_pct),
            used_pct: Some(100.0 - remaining_pct),
            reset_at: entry["resetsAt"].as_str().map(str::to_string),
            display: Some(format!("{} / {}", amount(left), amount(cap))),
            aside: false,
            runs_out_at: None,
            raw: json!({ "remaining": amount(left) }),
        });
    }
    if windows.is_empty() && !uncapped {
        return Err(INVALID.to_string());
    }
    windows.sort_by(|a, b| {
        a.remaining_pct
            .partial_cmp(&b.remaining_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let capped = !windows.is_empty();
    let raw = windows
        .first()
        .map_or_else(|| json!({ "remaining": "不限额" }), |w| w.raw.clone());
    Ok(KeyLimit {
        capped,
        item: MagpieQuotaItem {
            id: "magpie-key-limit".to_string(),
            provider: "magpie".to_string(),
            display_name: "Magpie".to_string(),
            account: "当前密钥".to_string(),
            kind: Some("limit".to_string()),
            enabled: true,
            is_snapshot: false,
            plan: Some(if capped { "限额密钥" } else { "不限额" }.to_string()),
            status: "active".to_string(),
            error: None,
            read_at: None,
            min_remaining_pct: windows.first().and_then(|w| w.remaining_pct),
            windows,
            window_5h: None,
            window_weekly: None,
            raw,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_the_tightest_key_limit_and_omits_the_key_from_response() {
        let limit = parse_key_limit(&json!({
            "key": "example-private-key",
            "limit": { "period": "month", "costLimit": 20.0, "cost": 10.0 },
            "limits": [{ "period": "week", "tokenLimit": 1000, "tokensLeft": 100 }]
        }))
        .unwrap();
        assert!(limit.capped);
        assert_eq!(limit.item.windows.len(), 2);
        assert_eq!(
            limit.item.windows[0].display.as_deref(),
            Some("100 tokens / 1000 tokens")
        );
        assert_eq!(
            limit.item.windows[1].display.as_deref(),
            Some("$10.00 / $20.00")
        );
        let response = limit.into_response();
        assert_eq!(response.lowest_remaining_pct, Some(10.0));
        assert!(!serde_json::to_string(&response)
            .unwrap()
            .contains("example-private-key"));
    }

    #[test]
    fn recognizes_spent_and_uncapped_keys_and_rejects_invalid_responses() {
        let spent = parse_key_limit(&json!({
            "limit": { "tokenLimit": 5, "spent": true }
        }))
        .unwrap();
        assert_eq!(spent.item.min_remaining_pct, Some(0.0));
        assert!(!parse_key_limit(&json!({"limited": false})).unwrap().capped);
        assert!(parse_key_limit(&json!({"limit": {"tokenLimit": 10, "tokens": -5}})).is_err());
        assert!(parse_key_limit(&json!({})).is_err());
    }
}
