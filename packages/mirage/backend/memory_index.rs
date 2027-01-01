impl MirageState {
    pub fn refresh_summary(&mut self) {
        if !self.manual_summary {
            self.summary_md = build_local_summary(&self.items);
        }
    }

    pub fn forget(&mut self, id: &str, legacy: bool) {
        let before = self.items.len();
        self.items.retain(|it| {
            if it.id != id && !(legacy && it.legacy_id.as_deref() == Some(id)) {
                return true;
            }
            if let Some(key) = &it.legacy_id {
                self.deleted_legacy_ids.insert(key.clone());
            }
            self.deleted_content.insert(content_digest(&it.content));
            false
        });
        if self.items.len() == before {
            return;
        }
        self.refresh_summary();
        self.cross_agent_brief.clear();
        self.agent_signals.clear();
    }
}
