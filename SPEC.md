# Fusion — SPEC / parity checklist

Source of truth for what the app does and where it deliberately differs from
the original prototype. Started from `docs/REVIEW.md` §2 (the parity
checklist) + §3 (IPC inventory) for the 1.0.0 rebuild; the
[v1.1.0 section](#v110--changes-ported-from-the-development-app) at the end
lists what changed since. Check items off as they land; an interrupted session
resumes here.

Status legend: `[x]` ported + verified · `[~]` ported, changed deliberately
(see Deviations) · `[ ]` not done.

## Golden-test note

The original app cannot be executed headlessly here (GUI WebView2 app requiring
live API keys and interactive sign-ins), so per the fallback rule the goldens
are **derived from the original source**, not captured from a running process:

- Exact prompt strings (brainstorm preamble, judge prompt, synth prompt, CLI
  conversation rendering) are pinned by unit tests in `fusion-core`.
- Exact error display strings (5 `WorkerError` variants, preflight message,
  busy message) pinned by tests.
- SSE dialect fixtures (Anthropic `content_block_delta`/`error`; OpenAI-compat
  delta / message-fallback / `[DONE]` / `data:` no-space; MiniMax `base_resp`
  in-band errors; NVIDIA entitlement hint) pinned in `fusion-providers`.
- Event payload JSON shapes pinned by serde round-trip tests in `src-tauri`.
- Store behavior (auto-title, cascade, search, migration from a v0 database)
  pinned in `fusion-store` tests against temp databases.

## Deviations log

- **D1 (location):** the Tauri app crate lives at `src-tauri/` (crate
  name `fusion-app`) instead of `crates/fusion-app/` — the Tauri CLI resolves
  the app directory by the `src-tauri` convention; fighting it adds risk for
  zero benefit. Module layout inside the crate matches NEW-ARCHITECTURE §2.
- **D2 (new dep `async-trait`):** NEW-ARCHITECTURE's dependency table omitted
  it; dyn-dispatched async traits (`Provider`, `Repo`, `EventSink`) need it
  (native async-fn-in-trait is not dyn-compatible). Standard crate, no risk.
- **D3 (goldens):** derived from source, not captured from a live run — see
  Golden-test note above.
- **D4 (config merge on save):** implemented as "Settings Save preserves the
  latest persisted `fuse` value" (the only field mutable outside the modal),
  per NEW-ARCHITECTURE §5.3-4.
- **D5 (marked renderer):** marked v18 renderer API takes token objects; the
  html-escaping renderer handles both token and string forms defensively.
- **D6 (folder_id FK):** `conversations.folder_id` keeps NO foreign key —
  SQLite cannot add an FK to an existing table without a full table rebuild,
  and `delete_folder` unfiles children explicitly (behaviorally identical to
  the planned ON DELETE SET NULL). Messages and fusion_runs DO cascade via
  enforced FKs.
- **D7 (REVIEW.md correction):** rusqlite's bundled SQLite compiles with
  `SQLITE_DEFAULT_FOREIGN_KEYS=1`, so the ORIGINAL app already enforced the
  messages→conversations FK; REVIEW.md §5.4's "declared but inert" claim was
  wrong for that build. Orphan *runs* were still possible (fusion_runs had no
  FK declared) — the v1 schema closes that. The migration's orphan cleanup
  remains correct either way.
- **D8 (app crate location):** see D1 — additionally the binary is named
  `fusion` and the crate `fusion-app`.
- **D9 (invalid stored config, 1.1.0):** a stored config that parses but
  fails `AppConfig::validate()` (an unknown worker, an empty panel, an
  oversized model name — only reachable by hand-editing the database) is
  replaced by `AppConfig::default()` on load instead of making `get_config`
  fail. The development app fails the command; that leaves the UI unable to
  open Settings, and therefore unable to repair the config. Saving through
  `set_config` still validates and rejects.
- **D10 (`folder_id` FK, 1.1.0):** unchanged from D6 — `conversations.folder_id`
  still carries no foreign key, and `delete_folder` unfiles children
  explicitly (now inside one transaction). Restated here because the
  development app's schema also lacks the FK, so 1.1.0 did not add one.
- **D11 (`img-src https:`, 1.1.0):** the CSP allows `img-src 'self' asset:
  http://asset.localhost https: data:`, as in the development app, so an image
  in model output can load from any HTTPS origin — a request the model's
  provider could observe. Accepted as a privacy trade-off by the maintainer in
  exchange for images rendering; the markdown allowlist still strips every
  non-`http(s)` `src`.

---

## 2.1 Conversations

- [x] List conversations ordered by `updated_at DESC`.
- [x] Search: `LIKE '%q%'` against title OR any message content, `DISTINCT`, ordered by `updated_at DESC`; blank query = full list; wildcards deliberately unescaped (parity P2).
- [x] Create conversation titled "New chat".
- [~] Auto-title: first user message → first 48 chars (trimmed), applied inside the persist-turn transaction when the conversation has no earlier user message (1.1.0 — was a separate write at send time).
- [x] Rename conversation (bumps `updated_at`; 1.1.0: a missing id is an error, not a silent no-op).
- [x] Delete conversation (messages + runs removed; UI selects next).
- [~] Touch on reply persist only (1.1.0 — nothing is written at send time).
- [x] Boot: parallel load, auto-select most recent conversation.
- [x] Sending with no active conversation creates one.

## 2.2 Folders ("Projects")

- [x] List folders `name COLLATE NOCASE`.
- [x] Create folder; trim; `"empty name"` error; inline row (Enter/Escape/blur).
- [x] Rename folder; same validation; inline input.
- [x] Delete folder unfiles children; two-step confirm.
- [x] Assign/move/unfile conversation.
- [x] Drag & drop (`text/fusion-conv`), drop targets incl. "Chats" heading, highlight.
- [x] Collapse/expand chevron; count badge; in-memory collapse state.
- [x] Folder menu: New chat here / Rename / Delete project.
- [x] Search mode flattens list; "Nothing matches that search."
- [x] Empty states: "No projects yet — group chats with +", "No loose chats."

## 2.3 Sidebar chrome

- [x] Brand row "✦ Fusion".
- [x] Search placeholder incl. Ctrl+K; Ctrl/Cmd+K focuses+selects; Escape clears.
- [x] "+ New chat" button (unfiled, clears search).
- [x] Conversation rows: title, relative time, ⋯ menu (Rename / Move to / Remove from project / two-step Delete).
- [x] Click-away closes menus and pending confirms.
- [x] Active row highlight.

## 2.4 Chat pane

- [x] Header: title, Fuse pill (persists immediately), gear.
- [x] Empty state with ✦ and explainer.
- [x] Turns: "You" plain text; worker display name + markdown for assistant; relative time; copy button ("✓ copied" 1.5 s).
- [x] Relative time buckets (just now / Nm / Nh / yesterday / Nd / locale date).
- [x] Markdown pipeline (changed deliberately: renderer-level escape + DOMPurify — F3).
- [x] Live bubble: "Fusion"/"Assistant" label; spinner + phase word + elapsed seconds before text; streamed markdown + cursor after.
- [x] Phase words exact: panel/judge/synth/Thinking… fallback.
- [x] Live ⚠ warnings, deduped by string, exact texts.
- [x] Error banner line.
- [x] Autoscroll pinned-within-80px rule.
- [x] Composer: autosize ≤140px; Enter sends, Shift+Enter newline; Send disabled when blank; Stop while busy; refocus on switch/finish; `maxLength` 50 000 (1.1.0, mirrors `MESSAGE_CHAR_CAP`).
- [x] Draft backup/restore contract (per-conversation pending drafts — §2.15).
- [x] Optimistic user bubble id -1, replaced on done, removed on error/cancel; re-shown from the pending draft when switching back mid-reply (1.1.0).
- [x] Copy button shows "copy failed" for 1.5 s when the clipboard rejects; run-details fetch errors render in place of "Loading…" (1.1.0).
- [x] Fused replies: eager warnings (failed panelists, judge failure) + run-details expander (drafts / failed / judge accordions, "Synthesized by X", "Loading…").

## 2.5 Send / run lifecycle (backend)

- [x] Trim; `"empty message"` error.
- [x] Message cap: more than `MESSAGE_CHAR_CAP` (50 000) chars → `"message is too long (maximum 50000 characters)"` (1.1.0).
- [~] Request id is **client-generated** (`req-<conversationId>-<uuid>`) and passed to `send_message`, so the live bubble exists before the first delta can arrive; the backend validates it (≤ 128 bytes, must start with `req-`, else `"invalid request id"`) and falls back to `ids::request_id(conv)` when none is given (1.1.0 — was backend-generated `req-{conv}-{unix_ms}`). Still returned synchronously.
- [x] Config snapshot taken once per run (fixes REVIEW §5.5) and validated (`AppConfig::validate`, §2.12) before preflight.
- [x] Preflight readiness of full cast; exact "Not connected: …" message.
- [x] One live run per conversation; exact busy message; slot always freed (drop guard — fixes REVIEW §5.8).
- [x] Conversation must exist before the run starts: `"conversation not found"` (1.1.0).
- [~] **Persist on success** (1.1.0): nothing is written when a send starts. User message + assistant reply (+ fusion-run row) are committed together in ONE transaction (`Repo::persist_turn`) only after the provider succeeds; the auto-title and the `updated_at` touch happen in that same transaction. Nothing is written on error or cancel, so nothing has to be deleted. (Was: user message inserted up front, deleted on error/cancel.)
- [~] History window: the pending message last, preceded by at most 39 stored messages (`HISTORY_CAP - 1`), newest first, and only while the running character total (pending included) stays within `HISTORY_CHAR_CAP` (120 000) — count-based AND char-budgeted (1.1.0).
- [x] Fused path requires fuse && non-empty panel; else solo.
- [x] Solo: streamed, brainstorm system prompt, worker id stored, no run row.
- [x] Fused: `worker_id="fusion"`; run row atomically with message (fixes silent `.ok()` loss).
- [x] Persist failure → `chat:error` "failed to save reply: …".
- [x] Cancel: token-based, honored at every await incl. while connecting (fixes REVIEW §5.7); `chat:cancelled`; cancel with no run = no-op.
- [x] `chat:done` carries both `message` and `user_message` so the UI can swap the optimistic bubble for the stored pair.
- [x] Delete-conversation cancels its live run first (B2).

## 2.6 Fusion pipeline

- [x] Brainstorm preamble exact string.
- [x] Panel: identical request, parallel, per-panelist active/done/failed stage events; deltas discarded.
- [x] Failed panelists recorded+skipped; empty panel fatal with first error / "no panelists produced a draft".
- [x] Cancellation propagates from panel.
- [x] Judge optional; no system prompt; judge prompt exact (sections Consensus/Contradictions/Coverage gaps/Unique insights/Blind spots; letters A–H then "?"); silent degrade on failure; `("judge","","skipped")` when unset.
- [x] Synth: last user message rewritten with synth prompt (exact text incl. "[Internal — not visible to the operator]"); preamble system; streams; failure fails run.
- [x] Stage vocabulary: panel|judge|synth × active|done|failed|skipped.
- [x] Phase events: panel at start; first judge-active; first synth-active.

## 2.7 Workers — shared seam

- [x] WorkerInfo registry, order claude/codex/minimax/kimi/glm; codex default_model "".
- [~] Worker ids `kimi` / `glm` are kept (saved configs and run history keep working) but display as **NVIDIA slot 1** / **NVIDIA slot 2** (1.1.0). NIM retires third-party models often (Kimi K2.6 and GLM-5.2 both went end-of-life in Aug 2026), so no version number lives in a label; the operator picks each slot's model from the live build.nvidia.com list.
- [~] Default models exact (claude-sonnet-5 / MiniMax-M3 / moonshotai/kimi-k3 / deepseek-ai/deepseek-v4-pro-0813) — the two NVIDIA defaults changed in 1.1.0.
- [x] is_ready per worker incl. claude ambient fallback, shared nvidia key.
- [x] Dispatch; unknown worker error; missing-key InvalidKey errors.
- [x] WorkerError display strings exact (5 variants).
- [x] Streaming contract: deltas or single full-text delta; returns full text.

## 2.8 Claude worker

- [x] Keystore → ambient → Unauthenticated order; exact no-credential message.
- [x] `sk-ant-oat` prefix sniff.
- [x] OAuth path: Bearer + `anthropic-beta: oauth-2025-04-20` + identity line as first system block.
- [x] API-key path: `x-api-key`, plain string system.
- [x] POST /v1/messages, version 2023-06-01, max_tokens 8192, stream.
- [x] Alternation normalization (merge same-role with \n\n).
- [x] Error extraction `error.message`; 401/403 → Unauthenticated.
- [x] SSE: content_block_delta → delta.text; error event; lenient parse; byte-accurate line buffering so a multi-byte UTF-8 character split across chunks is reassembled; an invalid UTF-8 line → "Claude returned invalid UTF-8" (1.1.0).
- [x] Cancel per chunk (token, also mid-connect); 60 s per-chunk idle timeout → "Claude stream timed out" (1.1.0).
- [x] Response cap: a delta that would push the reply past `MAX_RESPONSE_BYTES` (1 MB) → "Claude response was too large" (1.1.0).
- [x] Empty → "empty response".
- [x] Ambient availability: binary + `~/.claude/.credentials.json`.
- [x] Binary discovery: FUSION_CLAUDE_BIN → ~/.local/bin/claude.exe → %APPDATA%\npm\claude.cmd; cmd/bat via `cmd /C`.
- [x] CLI prompt rendering exact (Operator/You, headers).
- [~] CLI flags `-p --output-format text --max-turns 1 [--model]`; stdin; env scrub of 3 vars; kill_on_drop. Scratch dir is unique per call (`fusion-claude-<pid>-<ms>-<seq>` under the temp dir) and removed when the call finishes (1.1.0 — was a shared `fusion-claude-<pid>`).
- [x] Child process runs with no console window (`CREATE_NO_WINDOW`) — a GUI app must not flash a console every time it shells out (1.1.0).
- [x] 180 s timeout "claude timed out"; cancel kills process.
- [x] Output cap: stdout over `MAX_RESPONSE_BYTES` → "claude response was too large", checked before the empty/failed heuristics (1.1.0).
- [x] Failure heuristics: auth substrings → "sign in to Claude Code once"; else stderr 300-char tail "claude produced no reply: …".
- [x] Success: trimmed stdout as single delta.

## 2.9 Codex worker

- [x] Availability: `~/.codex/auth.json`; FUSION_DISABLE_CODEX=1.
- [x] Discovery: FUSION_CODEX_BIN → newest-mtime %LOCALAPPDATA%\OpenAI\Codex\bin\*\codex.exe → "codex".
- [x] Same prompt rendering.
- [~] `exec --skip-git-repo-check --cd <tmp> --output-last-message <file> -`, stdin prompt; `<tmp>` is a unique per-call scratch dir (`fusion-codex-<pid>-<ms>-<seq>`) and `<file>` is `reply.md` inside it; the whole directory is removed when the call finishes (1.1.0 — was `reply-<ms>.md` in a shared dir, read then deleted).
- [x] No console window (`CREATE_NO_WINDOW`); output file over `MAX_RESPONSE_BYTES` → "codex response was too large" (1.1.0).
- [x] Model field ignored.
- [x] 180 s timeout "codex timed out"; cancel; kill_on_drop.
- [x] Failure heuristics incl. 401/unauthorized → "run `codex login`"; else 300-char tail "codex produced no reply: …".
- [x] Success: trimmed file content as one delta.

## 2.10 OpenAI-compatible worker (MiniMax / Kimi / GLM)

- [~] Body {model, messages, stream:true, max_tokens}; system as leading system message. `max_tokens` is 8192, or 32 768 when the URL contains `nvidia` — NIM's frontier models think before answering and the reasoning tokens count against `max_tokens`, so a tight cap surfaces as an "empty response" after a long think (1.1.0).
- [x] Bearer auth.
- [x] Error extraction chain (error.message → message → detail → title → base_resp.status_msg); 401/403 InvalidKey.
- [~] NVIDIA "not found" hint appended, reworded in 1.1.0: " — this NVIDIA slot's model is unavailable to your key: it may have been retired from build.nvidia.com, or your key may not be entitled to it. Pick a different model for the slot from the live list in Settings, or generate a fresh key from that model's page on build.nvidia.com." (NIM returns "Function '…' not found for account '…'" both when the key is not entitled and when the model was retired — 404/410.)
- [x] SSE: `data: `/`data:`, [DONE], lenient JSON; byte-accurate line buffering; invalid UTF-8 line → "provider returned invalid UTF-8" (1.1.0).
- [x] MiniMax base_resp on HTTP 200: 1004 → InvalidKey; else "<msg> (<code>)".
- [x] delta.content; message.content fallback only if nothing streamed.
- [x] Cancel per chunk (token, also mid-connect); 60 s idle timeout → "provider stream timed out"; 1 MB cap → "provider response was too large"; empty → "empty response" (1.1.0).

## 2.11 Settings UI

- [~] Modal: Esc / overlay click / Cancel close; Save persists (merge — D4). Save awaits `set_config` first and only then closes; a rejected save stays open and shows the error (1.1.0). Save shows "Saving…" while in flight and is **disabled while the panel is empty** (1.1.0).
- [x] Action errors: a failed key save / key removal / config save renders in an error line inside the modal instead of being swallowed (1.1.0).
- [x] Three key cards + Codex card; status dots (test result overrides presence; NVIDIA dot = kimi).
- [x] Detail texts exact (Key saved / ambient / no key variants).
- [x] Password input, Enter or Save; cleared after; Remove button.
- [x] Per-worker Test buttons (NVIDIA has two); "Testing…"; "Connected (Nms)" or error detail.
- [~] Hints exact (Claude ambient/token; Codex CLI). NVIDIA hint reworded for the slots: "One nvapi-… key covers every model on build.nvidia.com, free tier included. It powers two NVIDIA slots — pick which model fills each slot under Models, and swap them whenever the catalog changes." (1.1.0)
- [~] Fusion cast: panel chips, judge dropdown with "No judge", synth, solo-chat dropdowns; hint text; "Select at least one panelist before saving." under the hint when the panel is empty. NVIDIA slot labels show the model currently filling the slot (`NVIDIA slot 1 · kimi-k3` — the part after the last `/`) in chips and dropdowns (1.1.0).
- [~] Models section: per-worker dropdown (codex hidden); curated claude/minimax; live sorted NVIDIA list; current-value prepend; silent failure. Hint (1.1.0): "The NVIDIA slot lists come live from your key — pick the exact entry the key can see, and swap a slot when NVIDIA retires a model. Claude and MiniMax are curated; a provider upgrade is a dropdown change, not a code change."
- [x] test_worker: ping/pong prompt, real call, latency, any non-empty ok (parity P4).
- [x] list_models: curated lists exact; NVIDIA fetch "no NVIDIA key saved"; unknown provider error; NVIDIA fetch has a 30 s timeout ("model list timed out") and the 1 MB cap ("model list response was too large") (1.1.0).

## 2.12 Config

- [x] Shape + defaults exact (fuse off, panel [claude,kimi,glm,minimax], judge glm, synth claude).
- [~] JSON under settings key "config"; corrupt → defaults; parses-but-invalid → defaults (D9, 1.1.0).
- [x] Per-worker model override; blank → compiled default.
- [x] Panel dedupe on load (normalization — improvement).
- [x] `AppConfig::validate()` (1.1.0), run by `set_config` and before every send, with these checks and messages in this order: unknown `chat_worker` → "Solo chat worker is invalid"; unknown `synth` → "Synthesizer is invalid"; empty panel → "Select at least one panelist"; more than `MAX_PANELISTS` (8) → "A panel can contain at most 8 workers"; per panel entry, unknown → "Unknown panel worker '<id>'", repeated → "Panel worker '<id>' is duplicated"; `judge` set and unknown → "Judge is invalid"; per model entry, unknown worker → "Unknown model worker '<id>'", more than `MODEL_NAME_CHAR_CAP` (256) chars → "Model name for '<id>' is too long". "Known" = present in `workers::worker_infos()`.

## 2.13 Secrets

- [x] Keystore service "fusion-app"; accounts claude/minimax/nvidia (existing keys survive).
- [x] `set_secret` / `clear_secret` accept only those three accounts (derived from `worker_infos()` `needs` values other than `codex`); anything else → "unsupported secret account" (1.1.0).
- [x] set rejects empty; trims; more than `SECRET_CHAR_CAP` (16 384) chars → "secret is too long" (1.1.0).
- [x] clear tolerates missing entry.
- [x] Presence booleans only; secret_status keys claude/claude_ambient/minimax/nvidia/codex.
- [x] Blank stored value = absent.

## 2.14 Persistence (SQLite)

- [x] fusion.db in app-data dir; WAL; `busy_timeout` 5 s; a failure to create the data directory is an error, not ignored (1.1.0).
- [x] Same 5 tables + 2 indexes.
- [x] `rename_conversation`, `touch_conversation`, `set_conversation_folder`, `rename_folder` fail with `QueryReturnedNoRows` when no row changed; `set_conversation_folder` verifies the target folder exists first; `delete_folder` runs its two statements in one transaction; `conversation_exists` added (1.1.0).
- [x] `persist_turn` replaces `persist_reply`: user message, auto-title (when no earlier user message), assistant message, optional run row and the `updated_at` touch in one transaction (1.1.0).
- [x] Versioned migrations (user_version); v0→v1 in-place upgrade incl. folder_id add + orphan cleanup.
- [x] `PRAGMA foreign_keys = ON`; messages and fusion_runs cascade from conversations (decision Q1). `folder_id` intentionally carries no FK — see deviation D6; `delete_folder` unfiles children explicitly, which is behaviorally identical to ON DELETE SET NULL.
- [x] Unix-ms timestamps.
- [x] get_run_for_message LIMIT 1, lenient JSON columns.

## 2.15 Events / streaming contract (frontend)

- [x] Handlers keyed per conversation (liveByConv) — background events update their entry (patch §5.3).
- [x] The live entry is set **before** `send_message` is invoked, with the client-generated request id, so the first delta always finds its bubble (1.1.0).
- [x] Delta append matched by request id; `finishLive` only clears the entry when the request id matches (1.1.0).
- [x] done: swap optimistic → `user_message` + `message`, clear live + pending draft, refresh list.
- [x] error/cancelled: clear live, drop optimistic, restore draft from the pending-draft map; error banner; the conversation is reloaded from the store if active (1.1.0).
- [x] Pending drafts are per conversation; switching away mid-reply and back re-shows the optimistic user bubble (`withPendingMessage`) because the message is not stored until the reply succeeds (1.1.0).
- [x] Request sequencing: conversation-list and message loads carry a request counter and stale responses are discarded; message loads also check the conversation is still active (1.1.0).
- [x] Search input debounced 150 ms (1.1.0).
- [x] Every IPC failure (new chat, rename, move, folders, delete, refresh, stop, settings save) surfaces in the error line; a failed send restores the draft and removes the live entry only if its request id matches (1.1.0).
- [x] Folder creation cannot double-submit (Enter + blur guard) (1.1.0).
- [x] Warning dedupe by string.
- [x] live_snapshot resync on conversation switch (new command).

## 2.16 App shell / window / build

- [x] Window 1280×820 min 940×620, dragDropEnabled false, title Fusion.
- [~] CSP enabled (was null — F3). 1.1.0 value: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' asset: http://asset.localhost https: data:; font-src 'self' data:; connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; frame-src 'none'` (see D11 for `img-src https:`).
- [x] Markdown output restricted to a tag/attribute allowlist (a, blockquote, br, code, del, em, h1–h6, hr, img, li, ol, p, pre, strong, table, tbody, td, th, thead, tr, ul; href, title, src, alt, class); links get `target="_blank"` + `rel="noopener noreferrer"`; `href`/`src` with a protocol other than http/https (plus mailto and `#fragment` for links) are removed (1.1.0).
- [x] Capability core:default.
- [x] Vite port 1420 strict; tsc + vite build; chrome110; NSIS; `npm run typecheck` / `npm run check` scripts (1.1.0).
- [x] Release profile strip+lto; dev profile `debug = "line-tables-only"` with `debug = false` for dependencies to keep `target/` small (1.1.0).
- [x] TS strict + noUnused*.
- [x] Design system files copied unchanged (header comments neutralised).
- [x] reqwest client connect timeout 20 s **and** 300 s overall timeout (streams additionally have the 60 s per-chunk idle timeout in the transports), rustls (1.1.0).
- [x] Version 1.1.0 in `package.json`, `tauri.conf.json` and every workspace `Cargo.toml`; identifier and publisher unchanged; `bundle.licenseFile` unset (1.1.0).
- [x] Env switches FUSION_CLAUDE_BIN / FUSION_CODEX_BIN / FUSION_DISABLE_CODEX.
- [x] Identifier `app.fusion.chat` (decision Q7).

## Release hardening (added for public distribution)

Beyond parity. Everything here is new behavior, not a port.

### First run and onboarding
- [x] `get_ui_state` / `set_ui_state` commands persisting `{setup_complete, tour_completed}` under settings key `ui_state`; unknown/corrupt state falls back to "first run" (`#[serde(default)]`, tested).
- [x] Setup wizard (Welcome → Connect → Ready): per-provider key entry, **validated with a real request** (`set_secret` then `test_worker`) before counting as connected; ambient Claude/Codex sign-ins shown as detected; "Get a key" opens the provider page in the real browser; **Skip for now** on every step.
- [x] Guided tour: 8 steps, spotlight cut-out over the live UI, Back/Next, step counter and dots, **Skip tutorial** always visible, Escape to exit, arrow-key navigation, Tab focus trap, `aria-live` step announcements, `scrollIntoView` for off-screen anchors, ResizeObserver + capture-phase scroll tracking, graceful centered fallback when an anchor is absent.
- [x] Tour shown once (skip counts as done); replay from **Settings → Help & data → Replay tutorial**.
- [x] `data-tour` anchors: `sidebar-new`, `sidebar-search`, `sidebar-projects`, `chat-fuse`, `chat-settings`, `chat-composer`.

### Graceful degradation without credentials
- [x] `readiness` command returning `{ready, missing_ids, missing, required, can_send, any_ready}`, computed by the **same** `readiness::required_cast` the send-time preflight uses (a shared function, so the disabled state and the error can never disagree — tested including the fuse+empty-panel parity edge case).
- [x] Composer gated: Send disabled with a tooltip, and a warning bar naming the missing providers with an **Open Settings** button.
- [x] Unavailable workers marked in Settings: dashed chips with a ⚠, and "— not connected" suffixes in the judge/synth/solo dropdowns.
- [x] Readiness refreshed on boot, after Settings save, after the Fuse toggle, after any credential change, and after the wizard finishes — no restart needed to enable a feature.

### Production/runtime fixes
- [x] Startup failures show a native message box (a GUI build has no console); WebView2 failures name the runtime and its download URL.
- [x] Static C runtime (`.cargo/config.toml`) — removes the undeclared VCRUNTIME140.dll prerequisite. Verified absent from the release binary's import table.
- [x] Single-instance guard: a second launch focuses the running window instead of opening a second process against the same WAL database.
- [x] `clear_all_secrets` command + **Remove all keys** in Settings (Windows uninstallers never touch the Credential Manager).
- [x] `open_external` command with a **fixed allowlist** of four provider/help URLs — the webview renders model output, so a general URL opener would be an abuse surface.

### Installer and packaging
- [x] Bundle metadata: publisher, copyright, category, short/long description, icon, version (1.1.0 — what Add/Remove Programs displays).
- [x] NSIS `installMode: currentUser` — no UAC prompt, installs to `%LOCALAPPDATA%\Fusion`, metadata under HKCU.
- [x] `webviewInstallMode: embedBootstrapper` — the Microsoft WebView2 bootstrapper ships inside the installer.
- [x] Strict CSP (was `csp: null`) plus DOMPurify on rendered markdown.
- [x] `scripts/build-release.ps1`: frontend + bundle + sanitization gate + SHA-256 checksum.
- [x] `scripts/verify-clean.ps1`: seven-check sanitization scan (1.1.0 added the `bundle.licenseFile` check), identity derived from the build machine at runtime so the script holds no personal data and scans itself. `LICENSE` at the repo root is the only file exempt from the bare-account-name check, because the PolyForm Required Notice must name the licensor.

### Fixed after adversarial review

An independent multi-lens review (5 lenses × 49 findings, each verified by a
skeptic that had to refute it; 34 survived) produced these code changes:

- [x] **Errors on the first message of a new chat were invisible.** The error
      line rendered inside the messages list, which the empty state replaces
      when there are no messages and no live reply — so a failed first send
      showed nothing at all. It now renders outside that branch.
- [x] **Fuse-on with an empty panel gated the wrong cast.** `required_cast`
      branched on `fuse` alone while the runner branched on
      `fuse && !panel.is_empty()`, so the UI could block a workable solo chat
      or let a send through that the preflight never checked. Both now share
      `readiness::is_fused`. *This is a deliberate divergence from the
      prototype*, which had the same split and the same bug.
- [x] **A failed reply persist left the question behind.** The error path
      emitted `chat:error` without deleting the user message, so a reload
      showed a question with no answer while the UI had dropped its optimistic
      bubble. 1.0.0 fixed it by deleting, matching the cancel path; 1.1.0
      superseded both with persist-on-success (§2.5), where nothing is written
      until the reply has landed, so there is nothing to delete.
- [x] **The wizard called an unverified key "connected".** A key whose probe
      failed was still saved, so presence-based status showed a green dot,
      "Key saved", and listed the worker under "can answer right now" — while
      the error sat underneath. Failed probes now show a red dot, "Saved, but
      not working yet", and are excluded from the ready summary.
- [x] **Only the first worker on a card was probed.** An NVIDIA key entitled
      to Kimi but not GLM passed and both were reported connected. Every
      worker a credential unlocks is now tested.
- [x] **Boot was all-or-nothing.** One failing load left config null, which
      disabled Settings — with no way to recover. Each load now applies
      independently.
- [x] **Config writes could not fail visibly.** The Fuse toggle and Settings
      save applied optimistically with no catch; a rejected write left the UI
      showing a setting the backend never stored. They now revert and report.
- [x] **The tour swallowed typing.** Its capture-phase key handler consumed
      Enter and arrows unconditionally, and the spotlight lets clicks through
      to the composer. Editable targets are now exempt, and the Tab trap pulls
      focus back from outside the card in both directions.
- [x] **The scanner skipped hidden files and was case-sensitive.** A hidden
      `.env` holding a key was never read, and an upper-cased variant of a
      user-profile path would not match. Both fixed.
- [x] Documentation corrected where it contradicted the code: command count,
      the `folder_id` foreign key claim, WebView2 "bundled" wording, and the
      `/R`/`/ARGS` silent-mode restriction.

### Sanitization findings fixed
- [x] **Release binaries embedded the build machine's absolute paths** (`%USERPROFILE%\.cargo\registry\...`) despite `strip = true` and `lto = true` — Rust records panic locations as source paths. `trim-paths` is not stable in the pinned toolchain, so the release script passes `--remap-path-prefix` for the cargo home, rustup home, repo and repo parent, via `CARGO_ENCODED_RUSTFLAGS` (space-safe). Verified: zero user-profile paths, 333 remapped `/cargo` placeholders.
- [x] Bundle identifier is neutral (`app.fusion.chat`); no author/publisher personal data anywhere.
- [x] Test fixtures no longer contain literal `sk-ant-…` tokens or user-profile paths, so the scanner needs no allowlist.
- [x] Crash dump removed from the repo root; `.gitignore` extended with `*.stackdump` and `*.log`.

---

## Verification walk (how each area was verified for 1.1.0)

- **Backend logic (§2.1, 2.2 storage, 2.5–2.10, 2.12–2.14, §3 payloads):**
  covered by **119 passing tests** (59 core / 37 providers / 20 store / 3 app),
  including the golden prompt strings, error strings, SSE dialect fixtures
  (now byte-based, with a multi-byte character split across chunks),
  degradation rules, run lifecycle (busy / cancel / panic / persist-fail /
  oversized message / client request id / unknown conversation / invalid
  stored config), the persist-on-success transaction (first-turn titling,
  rollback), v0→v1 migration, cascade semantics, the response cap, the
  per-call scratch directory, and the keystore account allowlist.
  `cargo test --workspace`, `cargo clippy --workspace --all-targets --locked
  -- -D warnings` and `cargo fmt --all -- --check` were run clean on the
  release tree.
- **Frontend** (App.tsx, Chat.tsx, Settings.tsx, Sidebar.tsx, Markdown.tsx,
  api.ts, providers.ts — all modified in 1.1.0): `npm run typecheck`
  (TypeScript strict) and a production Vite build pass; `npm audit
  --audit-level=high` reports no advisories. The changed state logic was
  reviewed against the scenarios in §2.15 (first message in a new chat with
  early deltas, switch away and back mid-stream, error and cancel paths, rapid
  conversation switches, a rejected Settings save, hostile markdown) and three
  defects found in that review were fixed before release: a stale
  `live_snapshot` could overwrite a newer local entry, a failed send edited
  whichever conversation was on screen, and a repeated Enter on a brand-new
  chat could create two conversations.
- **Packaging:** `scripts\build-release.ps1` produced the installer with the
  path remaps; `scripts\verify-clean.ps1` passed all seven checks; the release
  `fusion.exe` was launched on the build machine and opened its window with
  WebView2 running.
- **Live-provider paths** (real Anthropic/NVIDIA/MiniMax calls, real
  claude/codex CLI sessions): the transports are fixture-tested, but
  end-to-end calls require real keys/sign-ins. The Settings → Test buttons
  are the intended verification; see RELEASE-CHECKLIST.md §4 for the manual
  QA still to run on a clean machine.

## 3. IPC surface

- [x] 22 original commands, same names/returns/error strings; 28 in total with the release-hardening additions.
- [~] `send_message(conversation_id, content, request_id)` — the request id argument is new in 1.1.0 (see §2.5).
- [x] New `live_snapshot` command.
- [x] 6 events, same names + payload shapes (serde round-trip tested).

---

## v1.1.0 — changes ported from the development app

Everything below was made in the single-crate development app after the
1.0.0 snapshot and ported into the workspace. Each item is checked when the
port landed with its tests.

- [x] **1. Two generic NVIDIA slots.** Ids `kimi` / `glm` kept; names `NVIDIA slot 1` / `NVIDIA slot 2`; defaults `moonshotai/kimi-k3` and `deepseek-ai/deepseek-v4-pro-0813`; rationale kept as a code comment in `workers.rs` (§2.7).
- [x] **2. Input limits** in `fusion_core::limits`: `MESSAGE_CHAR_CAP = 50_000`, `HISTORY_CHAR_CAP = 120_000`, `SECRET_CHAR_CAP = 16_384`, `MODEL_NAME_CHAR_CAP = 256`, `MAX_PANELISTS = 8`, `MAX_RESPONSE_BYTES = 1_000_000`, `REQUEST_ID_MAX_LEN = 128`; `AppConfig::validate()` (§2.12).
- [x] **3. Persist-on-success rework.** No write at send time; user message + reply (+ run row) + auto-title + touch in one `persist_turn` transaction after the provider succeeds; nothing written on error or cancel (§2.5, §2.14).
- [x] **4. Client-generated request ids** `req-<conversationId>-<uuid>`, validated by the backend (≤ 128 bytes, `req-` prefix → else "invalid request id") (§2.5, §3).
- [x] **5. Char-budgeted history window** — `HISTORY_CAP - 1` stored messages at most, and only while the running total (pending message included) stays within `HISTORY_CHAR_CAP` (§2.5).
- [x] **6. Transport hardening** — cancel honoured while connecting; 60 s per-chunk idle timeout; 1 MB response cap; byte-accurate SSE line buffering; `max_tokens` 8192 / 32 768 for NVIDIA; reworded NVIDIA hint; 300 s overall HTTP timeout next to the 20 s connect timeout; model-list fetch with a 30 s timeout and the size cap (§2.8, §2.10, §2.11, §2.16).
- [x] **7. CLI workers** — `CREATE_NO_WINDOW`; a unique scratch directory per call, removed when the call finishes; output size capped (§2.8, §2.9).
- [x] **8. Store hardening** — `busy_timeout` 5 s; directory-creation failure is an error; no-row updates fail with `QueryReturnedNoRows`; `set_conversation_folder` checks the folder exists; `delete_folder` in a transaction (§2.14).
- [x] **9. Secrets commands** — account allowlist claude/minimax/nvidia ("unsupported secret account"); `SECRET_CHAR_CAP` ("secret is too long") (§2.13).
- [x] **10. Frontend** — per-conversation pending drafts; request sequencing; 150 ms search debounce; every IPC failure in the error line; copy-failed state; run-details fetch error shown; composer `maxLength` 50 000; Settings action errors, "Saving…", Save disabled with an empty panel, slot labels with the current model; folder creation cannot double-submit; markdown allowlist with safe link handling (§2.4, §2.11, §2.15, §2.16).
- [x] **11. CSP** — exact value in §2.16; D11 for `img-src https:`.
- [x] **12. Versions** — 1.1.0 in `package.json`, `src-tauri/tauri.conf.json` and every workspace `Cargo.toml`; identifier `app.fusion.chat`, publisher/copyright `Fusion`, no `bundle.licenseFile`.
- [x] **13. Unit tests** — config validation (default valid; empty/duplicate panel rejected; unknown worker and oversized model rejected); store FK + cascade; SSE line consumption (delta, error event, oversized response); plus the run-lifecycle, history-window, `persist_turn`, `TempWorkDir`, `append_capped`, `build_body` and `keystore_accounts` tests added alongside the port.

**Deviations introduced by this port:** D9 (invalid stored config falls back
to defaults instead of failing `get_config`), D10 (`folder_id` still has no
FK; `delete_folder` unfiles explicitly), D11 (`img-src https:` kept from the
development app). See the deviations log at the top.

**Repository changes in the same release:** `LICENSE` (PolyForm
Noncommercial 1.0.0), `CHANGELOG.md`, `docs/release-notes-v1.1.0.md`,
`docs/README.md`, a GitHub Actions workflow (`.github/workflows/ci.yml`),
`release/` gitignored, and `scripts/verify-clean.ps1` gaining the
`bundle.licenseFile` check, the `LICENSE` exemption for the bare-name pattern,
and `release\*.exe` in the binary scan.
