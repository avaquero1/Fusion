# Fusion

A desktop chat app for Windows that talks to several LLMs at once — Claude,
Codex, MiniMax, and two NVIDIA-hosted slots that run whatever build.nvidia.com
serves (Kimi K3, DeepSeek V4, GLM, Nemotron, …) — through one chat window.
Turn **Fuse** on and every reply becomes a **fused** answer: a panel of models
drafts in parallel, a judge compares the drafts (never merges them), and a
synthesizer writes the single best reply in one voice. You see one answer;
the drafts and the judge's analysis are one click away under **run details**.

Conversations are stored locally in SQLite. API keys go to the Windows
Credential Manager, never to a file in the app.

- **Installing it?** See [INSTALL.md](INSTALL.md).
- **What changed?** See [CHANGELOG.md](CHANGELOG.md) and the
  [release notes](docs/release-notes-v1.1.0.md).
- **Publishing a build?** See [RELEASE-CHECKLIST.md](RELEASE-CHECKLIST.md).
- **Behaviour, parity and deviations?** See [SPEC.md](SPEC.md).
- **Engineering history?** See [docs/](docs/README.md).

---

## Features

- **Panel → judge → synthesizer pipeline.** Every panelist gets the identical
  prompt, in parallel. The judge compares drafts (consensus, contradictions,
  coverage gaps, unique insights, blind spots). The synthesizer writes the
  final reply from the drafts and the judge's read.
- **Five workers, one interface.** Claude, Codex (ChatGPT), MiniMax M3, and
  two NVIDIA slots that run any model on build.nvidia.com's free tier — mix
  any subset as your panel, pick any one as judge and synthesizer.
- **Fails loud.** If a worker in your cast is not connected, Fusion will not
  run the message — it checks the whole cast before spending a token. If a
  panelist drops out mid-run, that shows up live and stays visible in that
  reply's history.
- **Nothing is saved until the reply lands.** Your message, the reply and the
  run record are committed together after the provider succeeds; an error or
  a Stop leaves the conversation exactly as it was.
- **Projects.** Group conversations into folders in the sidebar, drag chats
  between them, rename anything inline, search across everything.
- **Live model lists.** The model dropdown for each NVIDIA slot is pulled
  from your own API key, so you are picking from what your account can
  actually reach — and can swap a slot when NVIDIA retires a model.
- **Secrets in the OS keystore.** API keys are encrypted via Windows
  Credential Manager, not stored in a config file or database.
- Markdown rendering, streaming replies, copy-to-clipboard, light/dark glass
  UI.

---

## Download

Grab the latest installer from [Releases](../../releases):
`Fusion_1.1.0_x64-setup.exe`, with `Fusion_1.1.0_x64-setup.exe.sha256` next
to it for verification. Windows 10 (1803+) / 11, x64, per-user install, no
administrator rights. The build is unsigned, so SmartScreen warns on first
run — [INSTALL.md](INSTALL.md) explains that and the silent-install flags.

---

## Workers

| Worker | Credential | Transport |
|---|---|---|
| Claude | `claude setup-token` token or `sk-ant-api…` key, else your local Claude Code sign-in | Anthropic Messages API (SSE) or the `claude` CLI |
| Codex | Your Codex CLI's ChatGPT sign-in (`~/.codex/auth.json`) | `codex exec` subprocess |
| MiniMax M3 | API key | `api.minimax.io`, SSE |
| NVIDIA slot 1 | NVIDIA `nvapi-…` key | `integrate.api.nvidia.com`, SSE — default model `moonshotai/kimi-k3` |
| NVIDIA slot 2 | The same NVIDIA key | Same endpoint — default model `deepseek-ai/deepseek-v4-pro-0813` |

The two NVIDIA slots are deliberately generic: NIM retires third-party models
often, so no model name lives in a slot's label. Pick each slot's model under
**Settings → Models**; the list comes live from your key.

Nothing is required to start: Fusion opens without credentials, disables what
it cannot run, and says exactly what is missing with a button to Settings.

### Connecting your models

Open **Settings** (⚙, top right of the chat) → **Connections**:

| Worker | What you need |
|---|---|
| **Claude** | Nothing, if [Claude Code](https://claude.com/claude-code) is installed and signed in — Fusion uses that session. Or paste a `claude setup-token` / Anthropic Console key for direct streaming. |
| **Codex** | Install the [Codex CLI](https://github.com/openai/codex) and run `codex login` once. Fusion detects the sign-in. |
| **MiniMax** | An API key from [platform.minimax.io](https://platform.minimax.io). |
| **NVIDIA slot 1 / slot 2** | One API key from [build.nvidia.com](https://build.nvidia.com) — covers the whole catalog. Pick each slot's model in Settings → Models (the list comes live from your key), and swap it when NVIDIA retires one. |

Every connection has a **Test** button that makes one call and reports what
happened.

---

## How it's built

- **Tauri 2** — the pipeline, provider integrations, auth, storage and
  streaming live in the Rust core; the webview is a thin view layer.
- **React + TypeScript** — the UI.
- **SQLite** (`rusqlite`) — conversations, messages, fusion run records,
  settings.
- **Windows Credential Manager** — secret storage.

### Architecture

A five-crate Rust workspace behind a thin Tauri shell; the React frontend is a
view layer that owns no business logic. The app is the repository root.

```
.
├─ crates/
│  ├─ fusion-core/       pipeline, prompts, run lifecycle, readiness, limits (no I/O, no Tauri)
│  ├─ fusion-providers/  the five transports, SSE parsing, CLI harness, discovery
│  ├─ fusion-store/      SQLite: versioned migrations, enforced FKs, actor thread
│  └─ fusion-secrets/    Windows Credential Manager facade
├─ src-tauri/            Tauri shell: 28 commands, 6 events, window + bundle config
├─ src/                  React frontend
├─ scripts/              build-release.ps1, verify-clean.ps1
├─ docs/                 engineering history and per-release notes
├─ .github/workflows/    CI: typecheck, build, fmt, clippy, tests, audits
├─ INSTALL.md            end-user and IT installation guide
├─ RELEASE-CHECKLIST.md  sanitization + QA gate for publishing
├─ SPEC.md               behaviour checklist and deviations log
└─ CHANGELOG.md          what changed in each version
```

---

## Develop

Prerequisites: Node 22, a stable Rust toolchain, and the
[Tauri 2 prerequisites](https://tauri.app/start/prerequisites/) for Windows.

```powershell
npm install
npm run tauri dev
```

Tests and lints (the same set CI runs, see `.github/workflows/ci.yml`):

```powershell
npm audit --audit-level=high                       # dependency advisories
npm run typecheck                                  # TypeScript strict, no emit
npm run build                                      # production bundle
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked                    # pipeline rules, run lifecycle, SSE fixtures, migrations, payload shapes
```

## Build the installer

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1
```

This is the **only** supported way to produce a publishable build. It compiles
the frontend, builds the NSIS installer, remaps developer paths out of the
binary, runs the sanitization check, and writes a SHA-256 checksum next to the
installer.

A bare `npm run tauri build` produces a working app but embeds the building
machine's absolute paths (including your Windows username) in the executable —
`strip` and `lto` do not remove them. See RELEASE-CHECKLIST.md §1.

---

## Where your data lives

| What | Where | Removed by uninstall? |
|---|---|---|
| Conversations, projects, settings | `%APPDATA%\app.fusion.chat\fusion.db` | Only if you tick "Delete the application data" |
| WebView2 cache | `%LOCALAPPDATA%\app.fusion.chat` | Only if you tick "Delete the application data" |
| API keys | Windows Credential Manager, service `fusion-app` | **Never automatically** — use Settings → Help & data → **Remove all keys** |

---

## First run and onboarding

1. A **setup wizard** asks only for what is needed to send a message: one
   working provider. Each key is validated with a real request before it counts
   as connected, and a link button opens the provider's key page in your
   browser. Claude and Codex CLI sign-ins are detected automatically. **Skip
   for now** is always available.
2. A **guided tour** then walks through the sidebar, composer, Fuse toggle and
   Settings, with Back/Next, a step counter, and a **Skip tutorial** button
   that is always visible. Escape exits, arrow keys navigate, and focus stays
   inside the tour card. It is shown once; replay it from **Settings → Help &
   data → Replay tutorial**.
3. Anything that needs a missing credential stays **disabled and labelled**
   rather than failing: the composer explains which provider is missing and
   offers **Open Settings**, unavailable workers are marked in the cast and
   model pickers, and adding a key enables the feature immediately — no
   restart, no reinstall.

---

## History

Fusion started as a single-crate prototype; 1.0.0 rebuilt it as the tested
workspace above, and 1.1.0 ports the improvements made since. The prototype's
review and the design the workspace was built against are kept under
[docs/](docs/README.md). Behaviour is pinned by [SPEC.md](SPEC.md), whose
deviations log lists every place the app deliberately differs from the
prototype.

---

## Platform

Windows only, by design: the credential store, CLI discovery paths, and the
NSIS bundle are Windows-specific. The seams to change for other platforms are
`crates/fusion-providers/src/discover.rs`, `crates/fusion-secrets/`, and the
bundle configuration.

---

## License

[PolyForm Noncommercial 1.0.0](LICENSE) — free to use, run, and modify for
personal, research, or hobby use. Commercial use requires a separate license
from the author.
