#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Checkpoint {
    pub scope: Option<Scope>,
    pub turn_id: String,
    pub phase: String,
    pub updated_at_ms: u64,
}

/// Frozen, rendered Lumen context. Runtime checkpoint and project/session
/// state continue to update independently of these two prompt blocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PromptSnapshot {
    pub(crate) grouped: bool,
    pub(crate) full: bool,
    pub(crate) memo_layout: bool,
    status: String,
    tasks: String,
    pub history_start: Option<String>,
    pub excerpts: std::collections::BTreeMap<String, usize>,
}

impl PromptSnapshot {
    pub(crate) fn current_layout(&self) -> bool {
        self.memo_layout
    }

    /// Keep the complete snapshot on disk; fit the two visible layers to the
    /// actual request budget without allowing a long memo to hide all tasks.
    pub(crate) fn layers(&self, limit: usize) -> [String; 2] {
        let n = self.status.chars().count();
        let m = self.tasks.chars().count();
        if n.saturating_add(m) <= limit {
            return [self.status.clone(), self.tasks.clone()];
        }
        let status_share = (limit as u128 * n as u128 / (n as u128 + m as u128)) as usize;
        [
            self.status.chars().take(status_share).collect(),
            self.tasks.chars().take(limit - status_share).collect(),
        ]
    }
}
