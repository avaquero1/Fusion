# Fusion

A desktop chat app for talking to multiple LLMs at once — Claude, Codex,
MiniMax, Kimi K2.6, and GLM-5.2 — through one chat window. Turn **Fuse** on
and a message goes to a panel of models in parallel, a judge compares their
drafts, and a synthesizer writes the final reply. Every fused reply has a
run details panel where you can open each model's draft and the judge's
comparison.

## Features

- **Panel → judge → synthesizer pipeline.** Every panelist gets the identical
  prompt, in parallel. The judge compares drafts (consensus, contradictions,
  coverage gaps, unique insights, blind spots). The synthesizer writes the
  final reply from the drafts and the judge's read.
- **Five workers, one interface.** Claude, Codex (ChatGPT), MiniMax M3, Kimi
  K2.6, and GLM-5.2 — mix any subset as your panel, pick any one (or two) as
  judge and synthesizer.
- **Fails loud.** If a worker in your cast isn't connected, Fusion won't run
  the message — it checks the whole cast before spending a token. If a
  panelist drops out mid-run, that shows up live and stays visible in that
  reply's history.
- **Projects.** Group conversations into folders in the sidebar, drag chats
  between them, rename anything inline, search across everything.
- **Live model lists.** The model dropdown for NVIDIA-hosted workers is
  pulled from your own API key, so you're picking from what your account can
  actually reach.
- **Secrets in the OS keystore.** API keys are encrypted via Windows
  Credential Manager, not stored in a config file or database.
- Markdown rendering, streaming replies, copy-to-clipboard, light/dark glass
  UI.

## Download

Grab the latest installer from [Releases](../../releases) —
`Fusion_x64-setup.exe`. Windows 10/11, x64.

## Connecting your models

Open **Settings** (⚙, top right of the chat) → **Connections**:

| Worker | What you need |
|---|---|
| **Claude** | Nothing, if [Claude Code](https://claude.com/claude-code) is installed and signed in — Fusion uses that session. Or paste a `claude setup-token` / Anthropic Console key for direct streaming. |
| **Codex** | Install the [Codex CLI](https://github.com/openai/codex) and run `codex login` once. Fusion detects the sign-in. |
| **MiniMax** | An API key from [platform.minimax.io](https://platform.minimax.io). |
| **Kimi K2.6 / GLM-5.2** | One API key from [build.nvidia.com](https://build.nvidia.com) — covers both models. |

Every connection has a **Test** button that makes one call and reports what
happened.

## Building from source

```
git clone <this-repo>
cd fusion
npm install
npm run tauri dev      # run it
npm run tauri build    # produce an installer under src-tauri/target/release/bundle/nsis
```

Requires Node 20+, Rust (stable, MSVC toolchain), and the Visual Studio Build
Tools "Desktop development with C++" workload on Windows.

## How it's built

- **Tauri 2** — the pipeline, provider integrations, auth, storage, and
  streaming live in the Rust core; the webview is a thin view layer.
- **React + TypeScript** — the UI.
- **SQLite** (`rusqlite`) — conversations, messages, fusion run records,
  settings.
- **Windows Credential Manager** — secret storage.

## License

[PolyForm Noncommercial 1.0.0](LICENSE) — free to use, run, and modify for
personal, research, or hobby use. Commercial use requires a separate license
from the author.
