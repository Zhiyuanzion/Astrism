# Aureole TUI

Rust terminal frontend built with [OpenTUI](https://opentui.com/docs/bindings/rust/), independent of the desktop application and its model/tool runtime. The Agent submits `Message`s; this crate displays them and returns user input through one-shot channels. It does not own model access, context policy, tools or conversation storage.

## Use

```rust,ignore
use aureole_tui as screen;

// `session()` is the Agent's existing, lazy async loop.
screen::run(session(), None).await?;
```

For Windows, the second argument can be `Some(include_bytes!("path/to/aureole.ico"))` to use the application icon. The same public `Message`, `ContextInfo`, `ConfirmDecision`, `send`, `choose`, `confirm_dialog`, `interrupted` and `CHAT` contracts can be used by a desktop-hosted or standalone CLI.

## Build

The Rust crate pins OpenTUI 0.9.19. It uses dynamic native linking (not Node or Bun). Download the matching archive for the target from [OpenTUI v0.9.19](https://github.com/anomalyco/opentui/releases/tag/v0.9.19) and extract it. `OPENTUI_LIB_DIR` must point to that extracted directory; the build checks the native ABI against the included header.

Linux x64:

```sh
export OPENTUI_LIB_DIR=/path/to/opentui-native
export LD_LIBRARY_PATH="$OPENTUI_LIB_DIR${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
cargo test --manifest-path aureole-tui/Cargo.toml --locked
```

Windows x64 (MSVC, PowerShell):

```powershell
$env:OPENTUI_LIB_DIR = (Resolve-Path .\opentui-native).Path
$env:Path = "$env:OPENTUI_LIB_DIR;$env:Path"
cargo test --manifest-path aureole-tui/Cargo.toml --locked
```

On a Windows CI runner, provision the native dependency before building any crate depending on this one:

```yaml
- name: Prepare OpenTUI native library
  shell: pwsh
  run: |
    $native = Join-Path $env:RUNNER_TEMP 'opentui-0.9.19'
    $archive = "$native.zip"
    Invoke-WebRequest 'https://github.com/anomalyco/opentui/releases/download/v0.9.19/opentui-native-v0.9.19-windows-x64.zip' -OutFile $archive
    Expand-Archive $archive -DestinationPath $native -Force
    "OPENTUI_LIB_DIR=$native" | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append
    $native | Out-File -FilePath $env:GITHUB_PATH -Encoding utf8 -Append
```

Include `opentui.dll` next to the Windows executable (or the platform's equivalent shared library and appropriate loader location on Linux/macOS). Distribute the upstream library's notices (`LICENSE*`, `PATENTS*`, `AUTHORS*`, `FFMPEG-SOURCE.md`) together with it; OpenTUI's native video implementation includes LGPL FFmpeg and its shared library must remain replaceable. Preserve the upstream source and rebuild information. The official archive is the source of these notices. Do not publish a standalone Windows EXE artifact that omits its required DLL.

## Verification

The native TestApp tests exercise keyboard input, multiline/CJK input, history, slash commands, model selection, retained drafts, incremental Markdown, scrolling, and the three confirmation choices. Neither these tests nor the terminal frontend require model calls.
