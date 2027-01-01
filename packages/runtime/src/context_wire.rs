#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Checkpoint {
    pub scope: Option<Scope>,
    pub turn_id: String,
    pub phase: String,
    pub in_flight: Option<ObservedTool>,
    pub last_failure: Option<ObservedTool>,
    pub recent: Vec<ObservedTool>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ObservedTool {
    pub turn_id: String,
    pub call_id: String,
    pub name: String,
    pub phase: String,
    pub path: Option<String>,
    pub exit_code: Option<i64>,
    pub output_id: Option<String>,
}

/// Frozen, rendered Lumen context. Runtime checkpoint and project/session
/// state continue to update independently of these three prompt blocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PromptSnapshot {
    pub(crate) grouped: bool,
    pub(crate) full: bool,
    /// Legacy snapshots may contain an inferred Goal or replayed execution plan.
    task_state_only: bool,
    status: String,
    tasks: String,
    trail: String,
    pub history_start: Option<String>,
    pub excerpts: std::collections::BTreeMap<String, usize>,
}

impl PromptSnapshot {
    pub(crate) fn current_layout(&self) -> bool {
        self.task_state_only
    }

    pub(crate) fn includes_summary(&self) -> bool {
        self.status.contains("会话摘要：")
    }

    /// Keep the complete snapshot on disk, and fit whole lines in the actual
    /// model budget. Prioritize current goals and requirements over old trail.
    pub(crate) fn layers(&self, limit: usize) -> [String; 3] {
        let mut layers = [String::new(), String::new(), String::new()];
        let mut remaining = limit;
        let mut omitted = false;
        for (i, source) in [(1, &self.tasks), (0, &self.status), (2, &self.trail)] {
            for line in source.split_inclusive('\n') {
                let n = line.chars().count();
                if n > remaining {
                    omitted = true;
                    continue;
                }
                remaining -= n;
                layers[i].push_str(line);
            }
        }
        if omitted {
            let note = "\nLumen 部分条目未装入模型窗口，按需调用 lumen_get_state 查看完整记录。";
            // Reserve space for the readback affordance, not partial entries.
            while remaining < note.chars().count() && !layers[2].is_empty() {
                let end = layers[2].trim_end_matches('\n').rfind('\n').map_or(0, |i| i+1);
                remaining += layers[2][end..].chars().count();
                layers[2].truncate(end);
            }
            if remaining >= note.chars().count() { layers[2].push_str(note); }
        }
        layers
    }

    pub(crate) fn legacy_layers(&self, limit: usize) -> [String; 3] {
        let mut layers = [self.status.clone(), self.tasks.clone(), self.trail.clone()];
        let total: usize = layers.iter().map(|s| s.chars().count()).sum();
        if total > limit {
            for layer in &mut layers {
                let share = limit.saturating_mul(layer.chars().count()) / total;
                *layer = truncate_chars(layer, share);
            }
        }
        layers
    }
}
