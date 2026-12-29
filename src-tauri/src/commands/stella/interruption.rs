use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

static ACTIVE: Mutex<Option<(String, Option<oneshot::Sender<()>>)>> = Mutex::new(None);

pub(super) struct BrainTurn {
    pub id: String,
    text: Mutex<String>,
    thinking: Mutex<String>,
    actual_effort: Mutex<Option<String>>,
}

impl BrainTurn {
    pub fn start(id: String) -> Result<(Arc<Self>, oneshot::Receiver<()>), String> {
        let mut active = ACTIVE.lock().unwrap();
        if active.is_some() {
            return Err("Stella 正在回答，请先打断当前回复".into());
        }
        let (tx, rx) = oneshot::channel();
        *active = Some((id.clone(), Some(tx)));
        Ok((
            Arc::new(Self {
                id,
                text: Mutex::default(),
                thinking: Mutex::default(),
                actual_effort: Mutex::default(),
            }),
            rx,
        ))
    }

    pub fn record(&self, accumulated: &str) {
        accumulated.clone_into(&mut self.text.lock().unwrap());
    }

    pub fn append_thinking(&self, delta: &str) -> String {
        let mut guard = self.thinking.lock().unwrap();
        guard.push_str(delta);
        guard.clone()
    }

    pub fn thinking_text(&self) -> Option<String> {
        let guard = self.thinking.lock().unwrap();
        let trimmed = guard.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    pub fn record_actual_effort(&self, effort: Option<String>) {
        *self.actual_effort.lock().unwrap() = effort;
    }

    pub fn actual_effort(&self) -> Option<String> {
        self.actual_effort.lock().unwrap().clone()
    }

    pub fn interrupted_text(&self) -> String {
        let text = self.text.lock().unwrap();
        if text.trim().is_empty() {
            "（已打断）".into()
        } else {
            format!("{}\n\n（已打断）", text.trim_end())
        }
    }

    pub async fn generate(
        &self,
        cancel: oneshot::Receiver<()>,
        generation: impl std::future::Future<Output = Result<String, String>>,
    ) -> Result<Option<String>, String> {
        tokio::select! {
            biased;
            _ = cancel => Ok(None),
            reply = generation => reply.map(Some),
        }
    }
}

impl Drop for BrainTurn {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        if active.as_ref().is_some_and(|(id, _)| id == &self.id) {
            *active = None;
        }
    }
}

#[tauri::command]
pub fn stella_interrupt_brain(turn_id: String) -> bool {
    let mut active = ACTIVE.lock().unwrap();
    if !active.as_ref().is_some_and(|(id, _)| id == &turn_id) {
        return false;
    }
    active
        .as_mut()
        .and_then(|(_, tx)| tx.take())
        .is_some_and(|tx| tx.send(()).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn interrupt_only_matching_turn_and_keep_partial_reply() {
        let (turn, rx) = BrainTurn::start("first".into()).unwrap();
        assert!(!stella_interrupt_brain("other".into()));
        turn.record("partial");
        assert!(stella_interrupt_brain("first".into()));
        assert!(turn
            .generate(rx, std::future::pending())
            .await
            .unwrap()
            .is_none());
        assert_eq!(turn.interrupted_text(), "partial\n\n（已打断）");
        drop(turn);
        let (next, rx) = BrainTurn::start("next".into()).unwrap();
        assert!(!stella_interrupt_brain("first".into()));
        assert_eq!(
            next.generate(rx, async { Ok("ok".into()) })
                .await
                .unwrap()
                .as_deref(),
            Some("ok")
        );
    }
}
