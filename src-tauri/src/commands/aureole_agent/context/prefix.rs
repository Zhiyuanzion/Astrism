//! Exact model history lives in memory only. The on-disk transcript deliberately
//! omits tool payloads, so it is a recovery source, not a hot-path replay format.
use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Updates {
    pub project: String,
    pub memory: String,
    pub goal: String,
    // Keep the original system layers in their original roles. Later
    // corrections travel with the new turn, even on protocols that hoist
    // all system messages to the front of the request.
    pub(super) base: Vec<Value>,
    #[serde(skip)]
    pub(super) base_at: usize,
}

impl Updates {
    pub(super) fn rebase(&mut self) {
        self.base = [&self.project, &self.memory]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| json!({"role":"system", "content":s}))
            .collect();
    }

    pub(super) fn append_changes(
        &self,
        prior: Option<&Self>,
        prompt: &str,
        trace: &TraceHandle,
    ) -> String {
        self.render(prior, prompt, Some(trace))
    }

    pub(super) fn current(&self, prompt: &str) -> String {
        self.render(None, prompt, None)
    }

    fn render(&self, prior: Option<&Self>, prompt: &str, trace: Option<&TraceHandle>) -> String {
        let mut tail = String::new();
        for (label, value, old) in [
            ("项目约定与技能", &self.project, prior.map(|p| &p.project)),
            ("Mirage", &self.memory, prior.map(|p| &p.memory)),
            ("置顶目标", &self.goal, prior.map(|p| &p.goal)),
        ] {
            let changed = old.map_or(!value.is_empty(), |s| s != value);
            if let Some(trace) = trace {
                let (action, status) = if changed {
                    ("追加", "injected")
                } else if value.is_empty() {
                    ("跳过", "skipped")
                } else {
                    ("沿用", "active")
                };
                trace.stage(
                    label,
                    action,
                    status,
                    if changed { value.chars().count() } else { 0 },
                    "仅统计新增长度",
                    None,
                );
            }
            if !changed || (old.is_none() && label != "置顶目标") {
                continue;
            }
            let note = if old.is_some() {
                "更新，取代此前同类上下文"
            } else {
                "上下文"
            };
            let body = if value.is_empty() { "已清空" } else { value };
            tail.push_str(&format!("[{label} · {note}，非新增授权]\n{body}\n"));
        }
        if !tail.is_empty() {
            tail.push_str("[本轮用户消息，以此为准]\n");
        }
        tail.push_str(prompt);
        tail
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Prefix {
    binding: [u8; 32],
    transcript: [u8; 32],
    system: [u8; 32],
    pub(super) updates: Updates,
    pub(super) history: Vec<Value>,
}

pub(crate) fn fingerprint(data: impl Serialize) -> [u8; 32] {
    Sha256::digest(serde_json::to_vec(&data).expect("serializable context")).into()
}

impl Prefix {
    pub(crate) fn accepts(&self, binding: [u8; 32]) -> bool {
        self.binding == binding
    }

    pub(super) fn matches(&self, turns: &[HerdrTurn], system: &[Value]) -> bool {
        !turns.is_empty()
            && self.transcript == fingerprint(turns)
            && self.system == fingerprint(system)
    }

    pub(crate) fn capture(
        binding: [u8; 32],
        turns: &[HerdrTurn],
        mut messages: Vec<Value>,
        updates: Updates,
        terminal: bool,
    ) -> Self {
        if terminal {
            messages.remove(1);
        }
        messages.drain(updates.base_at..updates.base_at + updates.base.len());
        let first = messages
            .iter()
            .take_while(|m| m["role"] == "system")
            .count();
        let system = fingerprint(&messages[..first]);
        messages.drain(..first);
        Self {
            binding,
            transcript: fingerprint(turns),
            system,
            updates,
            history: messages,
        }
    }
}

// Bound retained sessions and aggregate serialized bytes. Never save command
// output, file data or model arguments to the transcript or trace.
static CACHE: LazyLock<Mutex<VecDeque<(String, Prefix, usize)>>> = LazyLock::new(Default::default);
const LIMIT: usize = 16 * 1024 * 1024;

pub(crate) fn take(id: &str) -> Option<Prefix> {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let i = cache.iter().position(|(key, ..)| key == id)?;
    cache.remove(i).map(|(_, prefix, _)| prefix)
}

pub(crate) fn remember(id: &str, prefix: Prefix) {
    let size = serde_json::to_vec(&prefix).map_or(usize::MAX, |bytes| bytes.len());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|(key, ..)| key != id);
    if size > LIMIT {
        return;
    }
    while cache.len() >= 16 || cache.iter().map(|(_, _, n)| n).sum::<usize>() + size > LIMIT {
        cache.pop_front();
    }
    cache.push_back((id.to_owned(), prefix, size));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_is_attached_once_to_its_own_assistant_message() {
        let mut response = plugins::ChatCompletionTurn {
            content: "done".into(),
            ..Default::default()
        };
        assert_eq!(assistant_message(&response), json!({"role":"assistant","content":"done"}));
        response.reasoning_content = " 计划\n第二行 ".into();
        assert_eq!(assistant_message(&response), json!({
            "role":"assistant","content":"done","reasoning_content":" 计划\n第二行 "
        }));
        response.content.clear();
        response.tool_calls = ["one", "two"].into_iter().map(|id| plugins::gateway::ToolCallItem {
            id: id.into(), name: "read_file".into(), arguments: "{}".into()
        }).collect();
        let message = assistant_message(&response);
        assert_eq!(message["content"], Value::Null);
        assert_eq!(message["reasoning_content"], response.reasoning_content);
        assert_eq!(message["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(message["tool_calls"][1]["id"], "two");
        assert_eq!(message.to_string().matches("第二行").count(), 1);
    }

    #[test]
    fn lookup_does_not_mutate_declarations_or_grant_tools() {
        let def = json!({"type":"function","function":{"name":"example","parameters":{
            "type":"object","properties":{"path":{"type":"string","description":"field help"}}}}});
        let catalog = Catalog::new(vec![def.clone()], &Default::default());
        let before = serde_json::to_vec(&catalog.active).unwrap();
        assert!(catalog.available("example") && catalog.available("load_tools"));
        for _ in 0..2 {
            let result = catalog.describe(&json!({"names":["example"]})).unwrap();
            let value: Value = serde_json::from_str(&result).unwrap();
            assert_eq!(value["definitions"][0], def["function"]);
        }
        assert!(catalog.describe(&json!({"names":["not_enabled"]})).is_err());
        assert_eq!(before, serde_json::to_vec(&catalog.active).unwrap());
    }

    #[test]
    fn update_only_changed_layers_and_explicitly_retire_old_ones() {
        let mut initial = Updates {
            project: "rule-A".into(),
            memory: "memory-A".into(),
            goal: "goal-A".into(),
            ..Default::default()
        };
        initial.rebase();
        assert_eq!(initial.base.len(), 2);
        assert_eq!(initial.render(Some(&initial), "continue", None), "continue");
        let changed = Updates {
            project: "rule-A".into(),
            memory: "memory-B".into(),
            ..Default::default()
        };
        let message = changed.render(Some(&initial), "continue", None);
        assert!(!message.contains("rule-A") && !message.contains("memory-A"));
        assert!(
            message.contains("memory-B") && message.contains("取代") && message.contains("已清空")
        );
        assert!(message.ends_with("continue"));
    }

    #[test]
    fn exact_tool_history_survives_worker_transfer_until_compaction() {
        for terminal in [false, true] {
            let turns = vec![
                turn("user", "u".into(), vec![text_block("ask")]),
                turn("assistant", "a".into(), vec![text_block("done")]),
            ];
            let mut updates = Updates {
                project: "original".into(),
                base_at: 2,
                ..Default::default()
            };
            updates.rebase();
            let system = vec![
                json!({"role":"system","content":"system"}),
                json!({"role":"system","content":"mode"}),
            ];
            let mut messages = system.clone();
            messages.extend(updates.base.clone());
            if terminal {
                messages.insert(1, json!({"role":"system","content":"terminal"}));
            }
            let history = vec![
                json!({"role":"user","content":"ask"}),
                json!({"role":"assistant","reasoning_content":"call context","tool_calls":[{"id":"id"}]}),
                json!({"role":"tool","tool_call_id":"id","content":"private result"}),
                json!({"role":"assistant","reasoning_content":"reply context","content":"done"}),
            ];
            messages.extend(history.clone());
            let prefix = Prefix::capture([1; 32], &turns, messages.clone(), updates, terminal);
            let restored: Prefix =
                serde_json::from_slice(&serde_json::to_vec(&prefix).unwrap()).unwrap();
            assert!(restored.matches(&turns, &system));
            assert!(!restored.accepts([2; 32]));
            assert!(!restored.matches(&turns[..1], &system));
            assert!(!restored.matches(&turns, &system[..1]));
            assert_eq!(restored.history, history);
            let mut window = History {
                replay: Some(Replay {
                    turns: 0..2,
                    message_count: history.len(),
                }),
                ..Default::default()
            };
            let mut current = Updates {
                base_at: 2,
                base: restored.updates.base,
                memory: "updated".into(),
                ..Default::default()
            };
            messages.push(json!({"role":"user","content":"new prompt"}));
            messages.push(json!({"role":"assistant","reasoning_content":"new context","tool_calls":[{"id":"new"}]}));
            messages.push(json!({"role":"tool","tool_call_id":"new","content":"current result"}));
            let tail = messages[messages.len() - 3..].to_vec();
            window.reduce_replay(
                &mut messages,
                &turns,
                usize::MAX,
                &mut current,
                "new prompt",
                terminal,
            );
            assert_eq!(&messages[messages.len() - 3..], &tail);
            assert_eq!(window.ids, ["u", "a"]);
            assert_eq!(messages[2 + usize::from(terminal)]["content"], "updated");
            assert!(!serde_json::to_string(&messages)
                .unwrap()
                .contains("private result"));
        }
    }
}
