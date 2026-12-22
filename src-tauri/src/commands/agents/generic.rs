//! Generic adapter: unknown agent keys run themselves as the executable and
//! return stdout as the reply.

use super::{TurnSpec};
use crate::commands::herdr::AgentTurnResult;
use std::path::Path;

pub struct Generic;

impl super::AgentAdapter for Generic {
    fn key(&self) -> &'static str {
        // Set per call through the registry; the trait object carries the key
        // it was looked up with, so respond generically.
        ""
    }

    fn matches_program(&self, _program: &str) -> bool {
        false
    }

    fn terminal_launch(&self, _model: Option<&str>) -> Vec<String> {
        // Unknown agents have no known model flag; the registry handles the
        // executable name at the call site.
        Vec::new()
    }

    fn turn_argv(&self, spec: &TurnSpec, _pi_entry: Option<&str>, _pi_ext: Option<&Path>) -> Vec<String> {
        vec![spec.prompt.to_string()]
    }

    fn parse_turn_output(
        &self,
        stdout: &str,
        _fallback_session: Option<&str>,
        fallback: &AgentTurnResult,
    ) -> AgentTurnResult {
        AgentTurnResult {
            reply: stdout.trim().to_string(),
            mode: "text".to_string(),
            ..fallback.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::spec;
    use super::super::adapter_for;

    #[test]
    fn generic_turn_is_prompt_only() {
        let argv = adapter_for("mystery-cli").turn_argv(&spec(None, None, None, "hello"), None, None);
        assert_eq!(argv, ["hello"]);
    }
}
