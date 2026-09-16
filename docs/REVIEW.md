# Fusion — Code Review & Rebuild Parity Checklist

> Scope: full review of the Fusion desktop app as of this snapshot.
> Stack: **Tauri 2** (Rust backend) + **React 18 / TypeScript** webview + **SQLite** (rusqlite) + OS keystore.
> This is a Tauri app, not Electron — the "IPC inventory" below documents the Tauri
> equivalent: `invoke` commands (renderer → Rust) and emitted events (Rust → renderer).
>
> Note: no secrets or personal information appear in the source tree (verified by scan);
> all credentials live in the OS keystore under service name `fusion-app`. The bundle
> identifier in `src-tauri/tauri.conf.json` is the neutral `app.fusion.chat`.

---

## 1. What the app is

A multi-model brainstorm chat client. Each user message is answered either by a single
"worker" (solo mode) or by a **fusion pipeline**: a *panel* of models drafts replies in
parallel, an optional *judge* compares the drafts, and a *synthesizer* writes the one
final reply, streamed to the UI. Drafts and judge analysis are stored per reply and
viewable in a "run details" expander. Conversations are stored in SQLite, organizable
into folders ("Projects"), searchable, renamable.

Five workers exist behind one call seam:

| Worker id | Display name | Transport | Credential |
|---|---|---|---|
| `claude` | Claude | Anthropic Messages API (SSE) **or** local `claude` CLI subprocess | keystore `claude` (setup-token `sk-ant-oat…` or API key `sk-ant-api…`), else ambient CLI session |
| `codex` | Codex | `codex exec` subprocess | ambient (`~/.codex/auth.json`) |
| `minimax` | MiniMax M3 | `https://api.minimax.io/v1/text/chatcompletion_v2` (SSE, OpenAI-ish) | keystore `minimax` |
| `kimi` | Kimi K2.6 | `https://integrate.api.nvidia.com/v1/chat/completions` (SSE) | keystore `nvidia` |
| `glm` | GLM-5.2 | same NVIDIA endpoint | keystore `nvidia` (shared with kimi) |

A pseudo-worker id `fusion` is stored as `worker_id` on fused assistant messages.

---

## 2. Complete feature inventory (parity checklist)

### 2.1 Conversations

- [ ] List conversations ordered by `updated_at DESC`.
- [ ] Search conversations: case-per-SQLite `LIKE '%q%'` against **title OR any message content**, `DISTINCT`, ordered by `updated_at DESC`. Empty/whitespace query falls back to full list. (Note: `%`/`_` in the query act as wildcards — unescaped.)
- [ ] Create conversation with title `"New chat"`; returned row becomes active.
- [ ] Auto-title: when a conversation receives its **first user message**, the title is set to the first **48 characters** of the message (char-based, then trimmed). Only fires when the user-message count is exactly 1.
- [ ] Rename conversation (also bumps `updated_at`).
- [ ] Delete conversation — deletes its messages and fusion_runs rows explicitly, then the conversation row. UI selects the next most-recent conversation (or none).
- [ ] `touch` (bump `updated_at`) on send and on reply persist.
- [ ] Boot behavior: load conversations, folders, config, worker list in parallel; auto-select the most recently updated conversation if any.
- [ ] Sending with no active conversation implicitly creates one first.

### 2.2 Folders ("Projects")

- [ ] List folders sorted by `name COLLATE NOCASE`.
- [ ] Create folder — name trimmed; empty name rejected (`"empty name"` error). Inline creation row in sidebar (`+` button): Enter commits, Escape cancels, blur commits if non-empty.
- [ ] Rename folder — same trim/empty validation. Inline input: Enter commit, Escape cancel, blur commit.
- [ ] Delete folder — conversations inside are **unfiled** (folder_id set NULL), not deleted. Two-step confirm in menu ("Delete project" → "Really delete?").
- [ ] Assign / move conversation to folder or back to unfiled ("Remove from project").
- [ ] Drag & drop: conversation rows are draggable (`dataTransfer` type `text/fusion-conv` carrying the id); folder rows and the "Chats" heading are drop targets with a visual `dropTarget` highlight; dropping on "Chats" unfiles.
- [ ] Folder rows: collapse/expand chevron (▸/▾) toggled by clicking the row; per-folder conversation count badge; collapse state is in-memory only (not persisted).
- [ ] Folder menu (⋯): "New chat here" (creates conversation pre-assigned to folder), "Rename", "Delete project" (two-step confirm).
- [ ] While a search query is active, the sidebar shows a **flat** result list (no folder grouping); empty state "Nothing matches that search."
- [ ] Empty states: "No projects yet — group chats with +", "No loose chats."

### 2.3 Sidebar chrome

- [ ] Brand row "✦ Fusion".
- [ ] Search input, placeholder `"Search conversations   Ctrl+K"`; **Ctrl/Cmd+K** focuses and selects it (global key handler); **Escape** in the field clears the query.
- [ ] "+ New chat" primary button (creates unfiled chat, clears search).
- [ ] Conversation rows: title + relative time; ⋯ menu with **Rename** (inline input), **Move to <each other folder>**, **Remove from project** (only when filed), **Delete** with inline two-step confirm ("Delete" → "Really delete?").
- [ ] Click-away (mousedown outside `.menuPop`/`.rowMenuBtn`) closes any open menu and any pending delete confirm.
- [ ] Active conversation row highlighted.

### 2.4 Chat pane

- [ ] Header: conversation title; **Fuse pill** (`✦ Fuse on/off`) toggling `config.fuse` (persists immediately via `set_config`); gear button opens Settings.
- [ ] Empty state (no messages, no live reply): ✦ glyph + explainer copy about Fuse.
- [ ] Message turns: "You" for user (plain text, not markdown-rendered); worker display name for assistant (markdown-rendered); relative timestamp; **copy button** on assistant turns (clipboard write, shows "✓ copied" for 1.5 s).
- [ ] Relative time formatting: `just now` (<1 min), `Nm ago`, `Nh ago`, `yesterday` (1 day), `Nd ago` (<7 days), else locale date.
- [ ] Markdown rendering: model output is **HTML-escaped first** (`& < > "`), then parsed with `marked` (`breaks: true`) into `dangerouslySetInnerHTML`. (See §5 — this double-escapes entities inside code blocks.)
- [ ] Live (in-flight) reply bubble labeled "Fusion" (fused) or "Assistant" (solo):
  - [ ] Before any text arrives: spinner + phase word + **elapsed seconds** counter (re-rendered on a 1 s interval only while no text has streamed).
  - [ ] Phase words: `panel` → "Your panel is thinking…", `judge` → "Weighing the replies…", `synth` → "Writing the reply…", fallback "Thinking…". Solo mode has `phase: null` → shows synth word only once text… actually falls back to `PHASE_WORDS['synth']`.
  - [ ] Once deltas arrive: markdown-rendered streaming text with a stream-cursor style.
  - [ ] Live warnings appended under the bubble as `⚠` lines, deduplicated by string: panelist dropped out / judge failed ("drafts go forward unweighed") / synthesizer failed.
- [ ] Error banner line in transcript on `chat:error` or send failure.
- [ ] Autoscroll: pinned-to-bottom only; a scroll position within 80 px of bottom counts as pinned; never scrolls a reader who scrolled up.
- [ ] Composer: single textarea, placeholder "Type here", autosizes up to 140 px; **Enter** sends (Shift+Enter = newline); Send button disabled when empty/whitespace; while busy the button becomes **Stop** (cancels); composer regains focus on chat switch and when a reply finishes.
- [ ] Draft handling ("persist-on-success contract"): on send the draft is backed up and cleared; on error/cancel the draft is **restored** to the composer; on success it stays cleared.
- [ ] Optimistic user bubble with sentinel `id: -1` shown immediately; replaced by the persisted user message on `chat:done`; removed on error/cancel.
- [ ] Fused replies (worker_id `fusion`) render:
  - [ ] Persisted warnings, fetched eagerly (no expansion needed): each failed panelist ("X was NOT part of this reply — <error>") and judge failure ("The judge (X) failed — drafts went to the synthesizer unweighed").
  - [ ] `⚙ run details` expander → one accordion per draft ("Draft — <worker>", markdown), one per failed panelist ("Failed — <worker>", raw error text), judge accordion ("Judge — <worker>", markdown) when analysis exists, and a "Synthesized by <worker>" meta line. "Loading…" placeholder until fetch resolves.

### 2.5 Send / run lifecycle (backend)

- [ ] `send_message` trims content; empty → error `"empty message"`.
- [ ] **Pre-flight readiness**: every required cast member (fused: panel ∪ judge ∪ synth, deduped; solo: chat worker) must pass `is_ready` *before* the run starts. Failure returns: `"Not connected: <names>. Connect them in Settings or take them out of the cast — Fusion won't run a diminished panel silently."`
- [ ] **One live run per conversation**: in-memory map conversation_id → cancel `AtomicBool`; second send while running → error `"a reply is already in progress for this conversation"`. Flag removed when the spawned task finishes (any outcome).
- [ ] Request id format: `req-{conversation_id}-{unix_ms}` returned synchronously.
- [ ] User message persisted **up front**; on later error/cancel it is **deleted** from the DB (nothing persisted on failure).
- [ ] History window: last **40 messages** (count-based, not tokens) including the just-inserted user message, oldest→newest order preserved.
- [ ] Config is loaded fresh from SQLite at send time (twice: once for pre-flight, once for the run).
- [ ] Fused mode requires `fuse == true` **and** non-empty panel; otherwise solo path runs.
- [ ] Solo path: single worker streamed with system prompt = brainstorm preamble; assistant message stored with that worker's id; no run row.
- [ ] Fused path: assistant message stored with `worker_id = "fusion"`; a `fusion_runs` row is inserted (panel JSON, judge worker, synth worker, drafts JSON, judge analysis, status `"complete"`); run-row insert failure is silently ignored (reply still saved).
- [ ] On persist failure of the assistant message → `chat:error` with `"failed to save reply: <e>"`.
- [ ] Cancel (`cancel_reply`): sets the flag; run aborts at the next check; user message deleted; `chat:cancelled` emitted. Cancelling a conversation with no live run is a silent no-op.

### 2.6 Fusion pipeline (`fusion.rs`)

- [ ] Brainstorm system preamble (exact string): "You are brainstorming with the operator. Be a sharp, concrete thinking partner — surface ideas, sharp questions, and trade-offs. Do not summarize; move the thinking forward. Reply in markdown, in a natural conversational voice."
- [ ] **Stage 1 — Panel**: every panelist gets the *identical* request (full history + preamble), truly in parallel (`join_all`); per-panelist `active` stage event fires at spawn; `done`/`failed` after settle; panelist deltas are discarded (sink).
- [ ] Failed panelists are recorded (worker, ok=false, error string) and skipped. The **only fatal panel outcome is an empty panel** — then the run fails with the *first* panelist error (or "no panelists produced a draft").
- [ ] Cancellation short-circuits after the panel join and any panelist returning Cancelled propagates.
- [ ] **Stage 2 — Judge** (optional): single call, no system prompt, one user message = judge prompt containing the operator's last user message and all drafts labeled `## Draft A (Name)` … letters `A–H` (a 9th+ draft would be labeled `?`). Judge is instructed to return exactly the sections **Consensus / Contradictions / Coverage gaps / Unique insights / Blind spots**, compare only, never merge, name drafts by letter. Judge failure → stage `failed`, silently degrades (no analysis, drafts flow forward). No judge configured → stage event `("judge", "", "skipped")`.
- [ ] **Stage 3 — Synthesizer** (required): takes the full history but **rewrites the last user message** into the synth prompt: original message + `---` + "[Internal — not visible to the operator]" + draft count + drafts block + optional "# A judge compared the drafts" section + instruction to write the SINGLE best reply, one voice, merge strongest ideas, never mention panel/drafts/judge, output only markdown. System prompt = brainstorm preamble. Synth deltas stream to the UI. Synth failure fails the whole run (stage `failed` then error propagates; nothing persisted).
- [ ] Stage/status vocabulary: stages `panel|judge|synth`; statuses `active|done|failed|skipped`.
- [ ] Phase events derived from stage events (first judge-active → phase `judge`; first synth-active → phase `synth`; phase `panel` emitted at run start).

### 2.7 Workers — shared seam (`workers/mod.rs`)

- [ ] `WorkerInfo { id, name, needs, default_model }`; registry order: claude, codex, minimax, kimi, glm. Codex has `default_model: ""` (no model selection anywhere; the Models UI hides it).
- [ ] Default models: claude `claude-sonnet-5`, minimax `MiniMax-M3`, kimi `moonshotai/kimi-k2.6`, glm `z-ai/glm-5.2`.
- [ ] `is_ready`: claude = keystore key **or** ambient CLI; codex = ambient; minimax = keystore; kimi/glm = shared `nvidia` keystore entry; unknown id = false.
- [ ] `send_prompt` dispatch by id; unknown worker → Provider error `"unknown worker '<id>'"`. Missing minimax/nvidia key at call time → InvalidKey error.
- [ ] `WorkerError` variants and display prefixes: `Unauthenticated` → "Sign-in required — …", `InvalidKey` → "Invalid API key — …", `Unreachable` → "Unreachable — …", `Provider` → "Provider error — …", `Cancelled` → "Cancelled".
- [ ] Streaming contract: `on_delta` gets chunks as they arrive; workers that cannot stream (both CLI workers) call it **once** with the full text; the function also returns the complete text.

### 2.8 Claude worker (`workers/claude.rs`)

- [ ] Credential preference order: keystore `claude` entry → ambient CLI; neither → Unauthenticated ("no Claude credential saved and no local Claude Code session found").
- [ ] Token type sniffing by prefix `sk-ant-oat` (OAuth/setup-token) vs anything else (treated as API key).
- [ ] OAuth path: `authorization: Bearer <token>` + `anthropic-beta: oauth-2025-04-20`; system prompt sent as **array of two text blocks**: the exact Claude Code identity line ("You are Claude Code, Anthropic's official CLI for Claude.") followed by the app's system prompt. (OAuth tokens are only accepted when the system opens with that identity line.)
- [ ] API-key path: `x-api-key` header; system sent as a plain string.
- [ ] Request: POST `https://api.anthropic.com/v1/messages`, `anthropic-version: 2023-06-01`, `max_tokens: 8192`, `stream: true`.
- [ ] Message normalization: consecutive same-role messages merged with `\n\n` (Anthropic strict alternation requirement).
- [ ] Non-2xx: error message extracted from body `error.message`, else HTTP status; 401/403 → Unauthenticated, others → Provider.
- [ ] SSE parse: line-buffered on `\n` (CR trimmed), `data: ` prefix required; `content_block_delta` → `delta.text` appended + streamed; `error` event → Provider with `error.message`; all other events ignored; malformed JSON lines ignored.
- [ ] Cancellation checked per received chunk → Cancelled.
- [ ] Empty final text → Provider "empty response".
- [ ] **Ambient CLI fallback**: available iff a claude binary is found **and** `~/.claude/.credentials.json` exists.
- [ ] Binary discovery order: `FUSION_CLAUDE_BIN` env override → `~/.local/bin/claude.exe` → `%APPDATA%\npm\claude.cmd`; `.cmd`/`.bat` are wrapped through `cmd /C`.
- [ ] CLI prompt rendering: system + blank line; if >1 message, `# Conversation so far` with `Operator:`/`You:` lines; then `# The operator's message — reply to this` + last message.
- [ ] CLI invocation: `-p --output-format text --max-turns 1` (+ `--model <m>` when non-empty), prompt over **stdin**, run in a scratch temp dir `fusion-claude-<pid>` (so no project context leaks), env vars `ANTHROPIC_API_KEY` / `CLAUDE_CODE_OAUTH_TOKEN` / `ANTHROPIC_AUTH_TOKEN` removed, `kill_on_drop`, stdout/stderr piped.
- [ ] CLI timeout **180 s** → Unreachable "claude timed out"; cancel watched on a 250 ms poll → Cancelled (process killed via kill_on_drop).
- [ ] CLI failure heuristics: empty stdout or non-zero exit; if combined output contains "auth"/"log in"/"login" → Unauthenticated ("sign in to Claude Code once"); else Provider with the **last 300 chars of stderr**.
- [ ] CLI success: full stdout (trimmed) delivered as a single delta.

### 2.9 Codex worker (`workers/codex.rs`)

- [ ] Availability: `~/.codex/auth.json` exists, and env `FUSION_DISABLE_CODEX=1` force-disables.
- [ ] Binary discovery: `FUSION_CODEX_BIN` override → newest-mtime version folder under `%LOCALAPPDATA%\OpenAI\Codex\bin\<hash>\codex.exe` (Windows) → bare `codex` on PATH.
- [ ] Prompt rendering identical to the Claude-CLI rendering (system / "# Conversation so far" / "# The operator's message — reply to this").
- [ ] Invocation: `codex exec --skip-git-repo-check --cd <tmpdir> --output-last-message <file> -` with the prompt over stdin (the trailing `-`; dodges Windows ~32 K command-line limit). Temp dir `fusion-codex-<pid>`; output file `reply-<ms>.md`, read then deleted.
- [ ] The model field is **ignored** — Codex always uses the CLI's own default.
- [ ] Timeout 180 s → Unreachable "codex timed out"; cancel poll 250 ms; `kill_on_drop`.
- [ ] Failure heuristics on empty reply file: combined stdout+stderr containing "auth"/"log in"/"login"/"401"/"unauthorized" → Unauthenticated ("run `codex login`"); else Provider with last 300 chars.
- [ ] Success: file content trimmed, delivered as one delta.

### 2.10 OpenAI-compatible worker (`workers/openai_compat.rs`) — MiniMax, Kimi, GLM

- [ ] Request body: `{ model, messages, stream: true }`; system prompt becomes a leading `role: "system"` message when non-empty; history mapped 1:1 (no alternation normalization).
- [ ] Auth: `authorization: Bearer <key>`.
- [ ] Non-2xx error extraction tries, in order: `error.message`, `message`, `detail`, `title`, `base_resp.status_msg`; falls back to HTTP status. 401/403 → InvalidKey, else Provider.
- [ ] **NVIDIA special case**: when the URL contains "nvidia" and the error contains "not found" (case-insensitive), an explanation is appended telling the user to generate the key from the model's page on build.nvidia.com.
- [ ] SSE parse: line-buffered; accepts both `data: ` and `data:` prefixes; `[DONE]` skipped; malformed JSON skipped.
- [ ] **MiniMax in-band errors**: an HTTP-200 body may carry `base_resp.status_code != 0`; code `1004` → InvalidKey, others → Provider `"<msg> (<code>)"`.
- [ ] Delta extraction: `choices[0].delta.content`; fallback — if nothing has streamed yet, `choices[0].message.content` (providers that send the last chunk as a full message).
- [ ] Cancellation per chunk; empty final text → Provider "empty response".

### 2.11 Settings UI

- [ ] Modal overlay; closes on Escape, on clicking the overlay backdrop, and via Cancel. **Save** persists the whole draft config and closes.
- [ ] **Connections** section — three key cards (Claude, MiniMax, "NVIDIA (build.nvidia.com)") plus a Codex ambient card:
  - [ ] Status dot per card: green when a test passed or a credential is present; red when the last test failed; neutral otherwise. (The NVIDIA card's dot reflects only the *first* of its workers — kimi.)
  - [ ] Detail text: "Key saved" / "Using your local Claude Code session" / "No key and no local Claude Code session" (Claude only) / "No key".
  - [ ] Password-type input, placeholder "Paste key…" or "Replace key…"; Enter or Save button stores it (trimmed; empty rejected backend-side); input cleared after save; "Remove" button (only when a key is saved) clears the keystore entry.
  - [ ] Per-worker **Test** buttons (NVIDIA card gets two: Test Kimi, Test GLM) → live "Testing…" label → result line "Connected (<ms>ms)" or the error detail.
  - [ ] Claude hint mentions ambient sign-in and both token flavors; NVIDIA hint says one key covers both models; Codex card has no key input — only detection ("Using your Codex sign-in" / "Install Codex and run `codex login`") and a Test button when available.
- [ ] **Fusion cast** section: Panel = toggle chips (one per worker, multi-select); Judge = dropdown with "No judge" option (empty string → null); Synthesizer = dropdown; "Solo chat uses" = dropdown. Hint: more panelists = slower turn; judge and synth can be the same worker.
- [ ] **Models** section: one dropdown per worker that has a default model (codex excluded). Options fetched per provider on open: claude and minimax curated by backend; NVIDIA list fetched **live** from `/v1/models` with the stored key, sorted alphabetically (kimi and glm share it). The currently configured model is prepended when absent from the fetched list. Failures are silent (dropdown falls back to just the current value).
- [ ] Backend `test_worker`: sends the real prompt "ping" with system "Health check. Reply with exactly: pong" through the normal worker path; reports ok + latency-ms or the worker error string. (It never checks the reply content — any non-empty reply counts.)
- [ ] Backend `list_models`: curated Claude list (`claude-sonnet-5`, `claude-opus-4-8`, `claude-haiku-4-5-20251001`), curated MiniMax list (`MiniMax-M3`, `MiniMax-M2`), NVIDIA live fetch (requires saved key, error "no NVIDIA key saved"), unknown provider → error.

### 2.12 Config

- [ ] Shape: `{ fuse: bool, chat_worker, panel: string[], judge: string|null, synth, models: {workerId: model} }`.
- [ ] Defaults: fuse **off**; chat worker claude; panel `[claude, kimi, glm, minimax]` (codex not defaulted in); judge glm; synth claude; models = each worker's default.
- [ ] Persisted as a single JSON string under key `config` in the `settings` table. Unparseable/missing config silently falls back to defaults.
- [ ] Per-worker model override; empty/whitespace override falls back to the worker's compiled-in default.

### 2.13 Secrets

- [ ] OS keystore (Windows Credential Manager via `keyring` crate, `windows-native`), service `fusion-app`; accounts: `claude`, `minimax`, `nvidia`.
- [ ] `set_secret` rejects empty values; values trimmed before store.
- [ ] `clear_secret` succeeds when the entry doesn't exist.
- [ ] **No command ever returns a secret to the webview** — only booleans (`secret_status`: `claude`, `claude_ambient`, `minimax`, `nvidia`, `codex`).
- [ ] Empty/whitespace stored values are treated as absent on read.

### 2.14 Persistence (SQLite)

- [ ] DB file `fusion.db` in the Tauri app-data dir (created on demand); WAL journal mode.
- [ ] Tables: `conversations(id, title, created_at, updated_at, folder_id†)`, `messages(id, conversation_id→conversations ON DELETE CASCADE, role CHECK('user'|'assistant'), worker_id, content, created_at)`, `fusion_runs(id, conversation_id, message_id, panel_json, judge_worker, synth_worker, drafts_json, judge_analysis, status, created_at)`, `settings(key PK, value)`, `folders(id, name, created_at)`.
- [ ] Indexes: `idx_messages_conv(conversation_id)`, `idx_runs_message(message_id)`.
- [ ] † `folder_id` added by an idempotent `ALTER TABLE` migration whose error (column exists) is ignored.
- [ ] Foreign keys are declared but **`PRAGMA foreign_keys` is never enabled** — the declared cascade is inert; deletion is done manually in `delete_conversation`. A rebuild must preserve one behavior or the other deliberately.
- [ ] All timestamps are Unix milliseconds (i64).
- [ ] `get_run_for_message`: first row for message_id (`LIMIT 1`), JSON columns parsed leniently (`null` on parse failure).

### 2.15 Events / streaming contract (frontend behavior)

- [ ] All event handlers filter on `conversation_id === activeId` (via a ref) — events for background conversations are dropped, except `chat:done` which always refreshes the conversation list (for updated_at/title ordering).
- [ ] Delta accumulation appends to the live bubble only when the request id matches.
- [ ] `chat:done`: clears live state, removes the optimistic bubble, appends the authoritative user + assistant messages (deduped by id), clears the draft backup.
- [ ] `chat:error` / `chat:cancelled`: clear live state, drop the optimistic bubble, restore the draft; error additionally shows the message.
- [ ] Warning dedupe by exact string in the live bubble.

### 2.16 App shell / window / build

- [ ] Window: title "Fusion", 1280×820, min 940×620, `dragDropEnabled: false` (required so HTML5 drag-and-drop works in WebView2).
- [ ] CSP: **null** (disabled).
- [ ] Tauri capability: `core:default` only, window `main`.
- [ ] Dev: Vite on fixed port 1420 (strictPort), `npm run tauri dev`. Build: `tsc && vite build`, target chrome110, then NSIS installer (`targets: ["nsis"]`).
- [ ] Release profile: `strip = true`, `lto = true`.
- [ ] Frontend TS is `strict` with `noUnusedLocals`/`noUnusedParameters`.
- [ ] Design system: liquid-glass tokens (CSS custom properties), light + dark via `prefers-color-scheme`, `prefers-reduced-motion` kill-switch, custom scrollbars, `user-select: none` at body level, focus ring tokens, animated glass panels. Layout: left rail (264 px) + chat pane inside a padded shell over a gradient backdrop.
- [ ] HTTP client: single shared `reqwest` client, connect timeout 20 s, rustls TLS. **No read/overall timeout** on streaming requests.
- [ ] Env-var switches: `FUSION_CLAUDE_BIN`, `FUSION_CODEX_BIN`, `FUSION_DISABLE_CODEX=1`.

---

## 3. IPC inventory (Tauri commands + events)

### 3.1 Commands (renderer → Rust, via `invoke`)

Args arrive camelCase from JS and map to snake_case Rust params (Tauri convention).

| Command | Args (JS shape) | Returns | Errors |
|---|---|---|---|
| `list_conversations` | — | `Conversation[]` | db error string |
| `search_conversations` | `{ query: string }` | `Conversation[]` (full list when query blank) | db error |
| `create_conversation` | — | `Conversation` (title "New chat") | db error |
| `rename_conversation` | `{ id: number, title: string }` | `void` | db error |
| `delete_conversation` | `{ id: number }` | `void` | db error |
| `list_folders` | — | `Folder[]` | db error |
| `create_folder` | `{ name: string }` | `Folder` | `"empty name"`, db error |
| `rename_folder` | `{ id, name }` | `void` | `"empty name"`, db error |
| `delete_folder` | `{ id }` | `void` (unfiles children) | db error |
| `set_conversation_folder` | `{ conversationId, folderId: number\|null }` | `void` | db error |
| `get_messages` | `{ conversationId }` | `Message[]` (ascending id) | db error |
| `get_run` | `{ messageId }` | `RunDetails \| null` | db error |
| `get_config` | — | `AppConfig` (infallible; defaults on corruption) | — |
| `set_config` | `{ config: AppConfig }` | `void` | serialize/db error |
| `list_workers` | — | `WorkerInfo[]` | — |
| `set_secret` | `{ account, value }` | `void` | `"empty value"`, keystore error |
| `clear_secret` | `{ account }` | `void` | keystore error |
| `secret_status` | — | `Record<string, bool>` keys: `claude`, `claude_ambient`, `minimax`, `nvidia`, `codex` | — |
| `list_models` | `{ provider: "claude"\|"minimax"\|"nvidia" }` | `string[]` | `"no NVIDIA key saved"`, HTTP errors, `"no model list for '<p>'"` |
| `test_worker` | `{ workerId }` | `TestResult { ok, latency_ms: number\|null, detail }` | (worker errors folded into result) |
| `send_message` | `{ conversationId, content }` | `string` request_id, immediately | `"empty message"`, not-connected preflight, `"a reply is already in progress…"`, db error |
| `cancel_reply` | `{ conversationId }` | `void` (fire-and-forget) | — |

Record shapes: `Conversation { id, title, created_at, updated_at, folder_id }`; `Folder { id, name, created_at }`; `Message { id, conversation_id, role, worker_id, content, created_at }`; `RunDetails { id, message_id, panel: [{worker, ok, error?}], judge_worker, synth_worker, drafts: [{worker, text}], judge_analysis, status, created_at }`; `WorkerInfo { id, name, needs, default_model }`.

### 3.2 Events (Rust → renderer, via `emit` / `listen`)

All payloads include `conversation_id: number` and `request_id: string`.

| Event | Extra payload | When |
|---|---|---|
| `chat:phase` | `phase: "panel" \| "judge" \| "synth"` | Fused runs only: at panel start, first judge-active, first synth-active |
| `fusion:stage` | `stage: "panel"\|"judge"\|"synth"`, `worker: string` (empty for judge-skipped), `status: "active"\|"done"\|"failed"\|"skipped"` | every stage transition of every cast member |
| `chat:delta` | `text: string` | each streamed chunk of the final reply (synth or solo) |
| `chat:done` | `message: Message`, `user_message: Message` | reply persisted |
| `chat:error` | `message: string` | any failure after send accepted |
| `chat:cancelled` | — | run cancelled |

Events are broadcast app-wide (no per-window targeting); the frontend does its own conversation filtering.

---

## 4. Dependency inventory

### 4.1 Frontend (npm, all renderer-side)

| Package | Kind | Used for |
|---|---|---|
| `react` / `react-dom` 18 | runtime | UI, StrictMode root |
| `@tauri-apps/api` ^2.5 | runtime | `invoke` (core) and `listen` (event) bridges |
| `marked` ^18 | runtime | Markdown → HTML for assistant messages, drafts, judge analysis |
| `@tauri-apps/cli` ^2.5 | dev | `tauri dev` / `tauri build` orchestration |
| `vite` ^6 + `@vitejs/plugin-react` | dev | bundler/dev server (fixed port 1420) |
| `typescript` ~5.6 + `@types/react`, `@types/react-dom` | dev | type checking (`tsc` runs in the build script) |

No router, no state library, no CSS framework, no test framework. Styling is two hand-written CSS files plus a token sheet.

### 4.2 Backend (Cargo, all main-process/Rust)

| Crate | Used for |
|---|---|
| `tauri` 2 (+ `tauri-build`) | app shell, command dispatch, event emit, app-data path, async runtime handle |
| `serde` / `serde_json` | command payloads, config JSON, SSE event parsing, run JSON columns |
| `tokio` (macros, rt-multi-thread, process, time, io-util, fs, sync) | async runtime, subprocess spawning (claude/codex CLIs), timeouts, cancel polling |
| `rusqlite` 0.32 (bundled) | SQLite storage (bundled C library — no system dependency) |
| `reqwest` 0.12 (json, stream, rustls-tls; default features off) | HTTPS + SSE streaming to Anthropic / NVIDIA / MiniMax |
| `futures` | `join_all` for the parallel panel; `StreamExt` for byte streams |
| `keyring` 3 (windows-native) | OS credential store (Windows Credential Manager) |
| `dirs` 5 | home-dir discovery for ambient CLI detection |

---

## 5. Code quality assessment

### Correctness bugs

1. **Stale live bubble on conversation switch (frontend, worst UX bug).** `live` state in `App.tsx` is not keyed to a conversation and is never cleared when `activeId` changes. Switch conversations while a reply is streaming and the half-finished bubble follows you into the other conversation; because `chat:done`/`chat:error`/`chat:cancelled` handlers early-return when the event's conversation is not active, the bubble (and the `busy` state that hides the Send button) can persist indefinitely once you've navigated away. The completed reply lands in the DB but the UI stays stuck until you reload or revisit in the right order.
2. **Draft backup is global, not per conversation.** `draftBackup` is a single ref; an error in conversation A restores A's draft into whatever conversation is active now.
3. **Double-escaped entities in code blocks (Markdown.tsx).** The whole model output is HTML-escaped *before* `marked` parses it. Marked then escapes again inside code spans/blocks, so `&`, `<`, `>`, `"` in code render literally as `&amp;`, `&lt;`, etc. Correct approach: escape at render time (custom renderer / sanitizer), not pre-parse.
4. **Foreign keys declared but never enabled.** `PRAGMA foreign_keys` is off (SQLite default), so `ON DELETE CASCADE` on `messages` does nothing; `delete_conversation` compensates manually. Consequence: deleting a conversation **while a run is in flight** lets the run later insert an orphan assistant message and run row for a dead conversation id — invisible but permanent garbage.
5. **Config read twice per send.** Pre-flight and run use two separate `load_config` calls; a settings save between them produces a run whose cast was never pre-flighted (a panelist could be missing its key and "silently shrink" — exactly what the pre-flight comment promises can't happen).
6. **Settings modal can clobber concurrent changes.** The modal snapshots config on open; Save writes the whole object. Toggling the Fuse pill while Settings is open is silently reverted on Save.
7. **Cancel during connection setup isn't honored.** Cancellation is only checked per received chunk (HTTP workers) — a request stuck in connect/headers (up to the 20 s connect timeout, or indefinitely while streaming stalls, since there is **no read timeout**) ignores Stop. The panel also only re-checks after `join_all`.
8. **Run-flag leak on panic.** If the spawned reply task panics, the conversation's entry in `RunFlags` is never removed; that conversation permanently reports "a reply is already in progress" until app restart. (No `catch_unwind`/drop-guard.)
9. **`search_conversations` doesn't escape LIKE wildcards** — `%`/`_` in user queries behave as wildcards (harmless but surprising; parameterization prevents injection).
10. **`list_models` curated lists will silently go stale** (hard-coded Claude/MiniMax model ids in Rust).

### Structural problems / coupling

- **`commands.rs` is doing four jobs**: command surface, config management, run orchestration, and persistence choreography. `send_message` is ~200 lines with nested closures and clone-forests (`app2`, `request_id2`, `db_handle`…). The event-emission concerns leak into everything. A rebuild should isolate: (a) run lifecycle/registry, (b) persistence transaction, (c) event emission.
- **State via three parallel channels**: return values, events, and DB. The frontend must reconcile all three (optimistic bubble → event stream → refetch). Ordering assumptions (e.g., `chat:done` arrives after all deltas) are implicit.
- **`App.tsx` owns all state** (conversations, folders, messages, live reply, draft, config, errors) and threads 12+ callbacks into `Sidebar`. Fine at this size, but the live-reply bugs above are a direct result of keying nothing by conversation.
- **Two identical prompt renderers**: `claude.rs::send_via_cli` and `codex.rs::send` contain copy-pasted conversation-rendering and copy-pasted `watch_cancel`; drift risk.
- **Duplicated worker-name maps**: Rust `display_name` and TS `WORKER_NAMES` must stay in sync by hand (plus the `fusion` pseudo-entry existing only in TS).
- **Single SQLite connection behind a `std::sync::Mutex`**, locked inside async tasks. Works because all queries are trivial, but any slow query blocks every command and violates "don't block the async runtime". Lock poisoning (`.unwrap()`) would cascade panics.
- **`insert_run(...).ok()`** — if the run row fails to insert, the fused reply silently loses its drafts/warnings forever.
- **Duplicate panel entries are representable**: config is trusted from the frontend; `panel: ["claude","claude"]` (via a hand-edited config or a future UI bug) runs the same worker twice and produces duplicate React keys in run details.
- **CSP is disabled** (`csp: null`) while rendering model-controlled markdown via `dangerouslySetInnerHTML`. The pre-escape currently prevents raw-HTML injection, but `marked` link output is not sanitized (`javascript:` hrefs are blocked by marked's default? — no: marked does not sanitize since v0.7; a model can emit `[x](javascript:...)` — WebView2 will likely refuse, but this is one bug away from XSS in a no-CSP webview with IPC access). Defense-in-depth is absent.

### Dead / vestigial code

- `Sidebar.tsx`: `rootRef` is created and attached but never read.
- `Markdown.tsx`: `className` prop is never passed by any caller.
- `store.rs`: `fusion_runs.status` is always `"complete"`; `RunDetails.status` is dead weight. `conversations.created_at` is never surfaced.
- `fusion.rs`: `DRAFT_LETTERS` covers 8 panelists but only 5 workers exist (latent, not dead).
- `capabilities/default.json` grants only `core:default` — fine, but the schema path references a `gen/` dir not in the repo.

### Error-handling gaps

- Many `.ok()` swallows: `touch_conversation`, auto-title rename, run insert, temp-file cleanup.
- Frontend swallows most fetch errors into empty states (`.catch(() => {})`) — e.g., a failing `list_models` or `secret_status` shows as "no key" with no hint.
- `test_worker` counts *any* non-empty reply as ok — it never verifies "pong".
- CLI auth detection is substring sniffing ("auth", "login", "401") over stdout+stderr — a reply that merely *mentions* login would misclassify a Provider error as Unauthenticated (only reached on empty-reply paths, so low risk, but fragile).
- `now_ms()` collisions: request ids and codex output filenames use wall-clock ms — two sends in the same ms across conversations are still unique (conv id in request id), but the codex reply file name can collide across *processes* only, mitigated by pid-scoped dirs. OK, but subtle.

### Testing / tooling

- **Zero tests** (no Rust unit tests, no frontend tests, no e2e). The fusion degradation rules — the heart of the app — are unverified by anything but manual use.
- No linting (no eslint/clippy config), no CI, no formatting config.

---

## 6. Known-risk areas for a faithful rebuild

1. **Claude OAuth path** (`sk-ant-oat…` + `anthropic-beta: oauth-2025-04-20` + the exact Claude Code identity line as the first system block). This is an undocumented/beta contract; the identity-line requirement is behavioral, not in any spec. Highest reproduction risk; likely to change server-side.
2. **Ambient CLI integrations** (both Claude and Codex): binary discovery paths, credential-file locations, CLI flags (`--output-last-message`, `--max-turns`), stdout pollution behavior, and auth-failure text sniffing are all reverse-engineered from specific CLI versions and Windows installer layouts. Any CLI update can break them; none of it is covered by tests.
3. **Provider SSE quirks**: MiniMax's in-band `base_resp` errors on HTTP 200; providers that send the final chunk as `message` instead of `delta`; `data:` without space; the NVIDIA "Function not found" entitlement message. These were clearly learned by debugging — preserve them verbatim.
4. **The persist-on-success contract** (user message inserted up front, deleted on error/cancel; draft restored client-side) interacts subtly with the optimistic `-1` bubble, event filtering by active conversation, and the one-run-per-conversation flag. The current code already has bugs here (§5.1, §5.2); a rebuild should re-specify this flow rather than clone it.
5. **FK behavior**: declared-but-disabled foreign keys plus manual cascade — a rebuild that innocently enables `PRAGMA foreign_keys` changes delete semantics (and would need `folder_id` FK handling too).
6. **Windows-only assumptions**: keyring `windows-native`, `cmd /C` shim wrapping, `%APPDATA%`/`%LOCALAPPDATA%` discovery, NSIS bundle. A cross-platform rebuild must re-derive all ambient-detection paths per OS.
7. **Model-name churn**: curated model lists and default model ids are hard-coded in Rust; they are already time-bombs (the README's "provider upgrades are a text change" only holds for the editable overrides).
8. **Cancellation semantics**: what "Stop" guarantees (no persistence, draft restore) vs what it actually does mid-connect (waits) — reproduce deliberately, and decide whether cancelled panel calls should still bill/complete server-side.
