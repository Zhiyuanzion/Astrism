# Aureole

Independent local coding agent. The standalone binary depends on Aureole Core,
CLI and OpenTUI, not Tauri or the Astrism desktop library.

Build with the native OpenTUI library described in [aureole-tui](../aureole-tui/README.md).

```sh
cargo build --release --locked --manifest-path aureole-app/Cargo.toml
```

The standalone configuration lives in the OS config directory under
`aureole/config.json`. You can also pass `--config FILE`. Configure the
actual provider and model yourself; there is no preset default model.

```json
{
  "base_url": "https://your-provider.example/v1",
  "protocol": "openai",
  "model": "your-model",
  "permission": "confirm"
}
```

Set `AUREOLE_API_KEY` in the environment, or use the `api_key` field in
your local configuration. Set the optional `system_prompt` field to your own system prompt; the Astrism prompt is not copied into this executable. `AUREOLE_BASE_URL`, `AUREOLE_MODEL`, and
`AUREOLE_PROTOCOL` override the corresponding file fields.

```sh
aureole --model your-model -C path/to/project
aureole --sessions
aureole --resume chat-tui-...
aureole --plain
```

Supports actual file inspection and Hashline edits, command execution, Git
inspection, LSP, skills, session history, user questions, goal and plan.
The existing Astrism desktop worker still owns its integrations with Mirage,
Lumen, Galaxia, Iris, Polarizer, Trail, and scheduled Hypernova work. Those
host callbacks are not silently replaced by this standalone executable.
