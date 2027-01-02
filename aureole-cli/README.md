# Aureole CLI

The terminal session controller for Aureole. This crate owns terminal arguments, session metadata, history, slash commands, interactive model and session selection, permission mode and session grants, questions, and environment/PATH commands. Model requests, tool execution, traces and hooks remain the responsibility of `TerminalRuntime`.

A host implements `TerminalRuntime` and calls `aureole_cli::run::<Runtime>(icon)`; command arguments can also be supplied via `run_args`. The runtime receives the actual session, prompt, model effort, permission and goal/plan state in `TurnRequest`, together with an interrupt future. It must stop the active execution before returning `TurnOutcome::Interrupted`. Stream deltas through `write_output`, tool summaries through `tool_result`, and plan steps through `show_plan`; the existing `ask` and `confirm` APIs provide terminal interaction. The CLI maintains the ordinary plan proposal using the shared `aureole-core::state` implementation.

`Session` preserves the existing `tui_sessions/*.json` metadata schema, and `aureole-core::transcript` provides the original append-only conversation format. The default configuration resides under the platform's user config root at `aureole/config.json`; a host can override `default_config` while sharing the same CLI.

The `terminal-ui` feature enables the independent OpenTUI frontend. Disable default features for a plain/headless runtime without OpenTUI native libraries:

```sh
cargo check --manifest-path aureole-cli/Cargo.toml --no-default-features --locked
```

See [Aureole TUI](../aureole-tui/README.md) for the exact native dependency and packaging instructions when building the visual CLI.
