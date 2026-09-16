# Fusion — Target Architecture (Rust Rebuild)

> Companion to `ARCHITECTURE.md` (current state) and `REVIEW.md` (parity
> checklist + weakness inventory). Section numbering and diagram shapes mirror
> ARCHITECTURE.md so the two read side by side.
>
> **Framing.** Fusion is already Tauri 2 with a Rust core — there is no
> Electron/Node layer to port. "Rebuild in Rust" therefore means: keep the
> stack (Tauri 2 + React/TS webview), **restructure the Rust core** into a
> tested cargo workspace that fixes the defects in REVIEW.md §5, and apply a
> small, enumerated patch set to the frontend (its bugs are state-keying bugs,
> not framework problems). A native-GUI rewrite (egui/iced/Slint) is rejected:
> the frontend is not trivial (streaming transcript, drag-and-drop projects
> rail, run-details accordions, liquid-glass design system) and rewriting it
> would burn the parity budget for zero user-visible gain.

---

## 0. Design goals

1. **Parity first**: every unchecked box in REVIEW.md §2 must behave
   identically unless explicitly listed in §5.2 ("deliberate fixes") below.
2. **The core must be testable without Tauri**: pipeline, prompts, SSE
   parsing, and degradation rules move into crates with zero Tauri deps.
3. **One owner per concern**: run lifecycle, persistence, provider transport,
   and event emission each live in exactly one module (today `commands.rs`
   owns all four).
4. **Preserve the hard-won provider quirks verbatim** (REVIEW.md §6.1–§6.3) —
   they are re-implemented behind the same seam but their behavior is pinned
   by fixture tests, not memory.

---

## 1. Target architecture

### 1.1 Top-level component diagram (compare: ARCHITECTURE.md §1)

```
┌────────────────────────────── WEBVIEW (React + TS — reused) ────────────────────┐
│  main.tsx ─► App.tsx                                                            │
│      state CHANGES (patch set §5.3):                                            │
│        · liveByConv: Map<convId, LiveReply>   (was: single global `live`)       │
│        · draftByConv: Map<convId, string>     (was: single global backup ref)   │
│      unchanged: Sidebar.tsx · Chat.tsx · Settings.tsx · Markdown.tsx*           │
│                                (*escaping strategy fixed, see §5.2-F3)          │
│                                ▼                                                │
│                        lib/api.ts (typed invoke wrappers — same command names,  │
│                                    + one new command: live_snapshot)            │
└────────────────────────────────┬────────────────────────────────────────────────┘
                    Tauri IPC    │   invoke ──►      ◄── events chat:* / fusion:*
┌────────────────────────────────┴──────── RUST WORKSPACE ────────────────────────┐
│                                                                                 │
│  crates/app  (Tauri shell — THIN: bind, translate, emit)                        │
│     commands.rs ──► one line per command: parse → call service → map error      │
│     events.rs   ──► single emitter owning all payload JSON shapes               │
│     state.rs    ──► managed handles: RunService, Store, Secrets, ProviderSet    │
│                                                                                 │
│  crates/core  (domain — NO I/O, NO Tauri)                                       │
│     pipeline.rs ─ panel ∥ → judge(opt) → synth; degradation rules              │
│     prompts.rs  ─ preamble, judge/synth prompts, CLI conversation rendering     │
│     run.rs      ─ RunService: registry, cancel tokens, live snapshots,          │
│                   config snapshot per run, persist-on-success choreography      │
│     config.rs   ─ AppConfig, defaults, normalization (dedupe panel)             │
│     error.rs    ─ WorkerError taxonomy (5 variants, same display strings)       │
│         ▲ depends on trait Provider + trait Repo (below) — mockable             │
│                                                                                 │
│  crates/providers  (impl Provider per transport)                                │
│     claude_api.rs  ─ Anthropic SSE; OAuth-vs-key paths pinned by fixtures       │
│     claude_cli.rs ┐─ shared cli_runner.rs (spawn, stdin, timeout, kill-on-      │
│     codex_cli.rs  ┘  cancel, auth-sniffing) — dedupes today's copy-paste        │
│     openai_compat.rs ─ MiniMax + NVIDIA SSE dialects incl. base_resp quirk      │
│     sse.rs         ─ one line-buffered SSE splitter used by all HTTP providers  │
│     discover.rs    ─ ambient detection: binaries, credential files, env vars    │
│                                                                                 │
│  crates/store  (impl Repo — SQLite behind a dedicated thread)                   │
│     schema.rs   ─ versioned migrations via PRAGMA user_version                  │
│     repo.rs     ─ conversations, folders, messages, runs, settings              │
│     actor.rs    ─ single connection on its own blocking thread; async facade    │
│                                                                                 │
│  crates/secrets ─ keystore facade (service "fusion-app"); never returns         │
│                   material across IPC, presence-booleans only                   │
└───────┬──────────────┬──────────────┬──────────────┬──────────────┬─────────────┘
        ▼              ▼              ▼              ▼              ▼
  api.anthropic  integrate.api   api.minimax    claude CLI      codex CLI
  .com (SSE)     .nvidia.com     .io (SSE)      (subprocess)    (subprocess)

  Local: fusion.db (SQLite, app-data dir) · OS keystore · temp scratch dirs
```

**What moved.** Today's `commands.rs` (command surface + config + orchestration
+ persistence choreography + event emission in one file) is split four ways:
`app/commands.rs` becomes a translation layer only; run lifecycle moves to
`core/run.rs`; persistence choreography moves behind the `Repo` trait; event
payload construction is centralized in `app/events.rs` so every payload shape
exists in exactly one place. `core` and `providers` compile and test without
Tauri; the pipeline's degradation rules — the product's heart — get unit tests
against a `MockProvider` for the first time.

### 1.2 Run lifecycle (new — this is the main structural change)

```
                     invoke send_message(conv, content)
                                   │
                        ┌──────────▼──────────┐
                        │  RunService (core)  │  one instance, owns:
                        │                     │   runs: Map<convId, RunHandle>
                        │ 1 snapshot config   │   RunHandle {
                        │ 2 preflight on THAT │     request_id,
                        │   snapshot          │     CancellationToken,
                        │ 3 reserve conv slot │     LiveState { phase, text,
                        │   (entry API — no   │       warnings }   ◄─ mirror of
                        │   TOCTOU)           │       everything emitted
                        │ 4 persist user msg  │   }
                        │   (Repo, txn)       │
                        │ 5 spawn guarded task│──► drop guard: slot ALWAYS freed,
                        └──────────┬──────────┘    even on panic (fixes §5.8)
                                   │
                    ┌──────────────▼───────────────┐
                    │ run task (core::pipeline or  │
                    │ solo path) — same config     │
                    │ snapshot end to end (fixes   │
                    │ §5.5)                        │
                    │                              │
                    │ cancel = CancellationToken   │
                    │ selected against EVERY await │
                    │ (connect, headers, chunks,   │
                    │ child-process wait) — fixes  │
                    │ §5.7; no 250 ms polling      │
                    └──────────────┬───────────────┘
                                   │ progress callbacks
                    ┌──────────────▼───────────────┐
                    │ RunService applies each      │
                    │ event to LiveState FIRST,    │
                    │ then forwards to app/events  │
                    │ emitter                      │
                    └──────────────┬───────────────┘
                                   │
              success: txn { insert assistant msg + run row } ── both or neither
              error/cancel: txn { delete user msg } · emit · free slot
                                   │
        NEW: invoke live_snapshot(conv) ──► Option<LiveState + request_id>
             (frontend calls it on every conversation switch — the stale-bubble
              class of bugs §5.1 becomes structurally impossible: the webview
              can always resynchronize instead of reconstructing from events)
```

**Prose.** The registry stops being a bare `Mutex<HashMap<i64, AtomicBool>>`
manipulated inline. `RunService` owns reservation (no check-then-insert race),
cancellation (token, not polled flag), the authoritative live state (so a
rejoining frontend can resync), and cleanup (drop guard — a panicking run can
no longer wedge a conversation until restart). Persist-on-success becomes two
real transactions instead of loose `.ok()` calls: the assistant message and its
run row commit atomically (fixes REVIEW.md "insert_run(...).ok() silently loses
drafts"), and the error path's user-message delete is explicit.

### 1.3 Fused reply flow (compare: ARCHITECTURE.md §2 — unchanged on the wire)

The event sequence, phase words, stage vocabulary, warning strings, prompt
texts, draft lettering, history cap (40), auto-title (48 chars), and
persist-on-success semantics are **identical** to ARCHITECTURE.md §2 — that
diagram remains the spec. Differences are invisible to the transcript:

```
  same as today ────────────────► chat:phase / fusion:stage / chat:delta /
                                  chat:done / chat:error / chat:cancelled
  new, behind the scenes:
    · every emitted event is first folded into RunService.LiveState
    · panel futures individually race the CancellationToken (Stop acts within
      one await point, not after join_all)
    · config snapshot taken once — the cast that was preflighted is the cast
      that runs (closes the "silently diminished panel" window)
```

### 1.4 Process / IPC boundary (compare: ARCHITECTURE.md §5)

Ownership split is unchanged — the webview still owns only view state and never
touches network/disk/secrets. Two boundary rules are added:

```
┌ WEBVIEW ──────────────────────────────────────────────────────────────┐
│ + on conversation switch: invoke live_snapshot(conv) and rebuild the  │
│   live bubble from the reply, instead of trusting accumulated events  │
│ + event handlers keyed by conversation_id → Map entries; completion   │
│   events for BACKGROUND conversations now update their map entry      │
│   (today they are dropped — root cause of the stuck-bubble bug)       │
└───────────────────────────────┬───────────────────────────────────────┘
                                │  same 22 commands + 1 new, same 6 events
┌ RUST ─────────────────────────┴───────────────────────────────────────┐
│ + all event payload shapes defined once in app/events.rs as serde     │
│   structs (today: ad-hoc json!() blocks scattered through commands)   │
│ + camelCase↔snake_case boundary unchanged (Tauri convention), but     │
│   every payload struct gets a serde round-trip test so a renamed      │
│   field fails CI instead of silently becoming `undefined`             │
└───────────────────────────────────────────────────────────────────────┘
```

---

## 2. Rust module structure

Cargo workspace (top-level `Cargo.toml` + `crates/`):

```
fusion/
├─ crates/
│  ├─ fusion-core/            # domain logic; deps: serde, tokio-util, futures only
│  │  ├─ lib.rs               # re-exports; the Provider + Repo traits
│  │  ├─ config.rs            # AppConfig, defaults, load-normalization (dedupe panel,
│  │  │                       #   blank model → worker default)
│  │  ├─ error.rs             # WorkerError (5 variants, exact display strings)
│  │  ├─ workers.rs           # WorkerInfo registry, display names, is_ready logic
│  │  │                       #   (readiness probes injected via trait)
│  │  ├─ prompts.rs           # BRAINSTORM_PREAMBLE, judge/synth prompt builders,
│  │  │                       #   draft lettering, CLI conversation rendering (single
│  │  │                       #   copy — dedupes claude_cli/codex_cli duplication)
│  │  ├─ history.rs           # 40-message window, alternation normalization (Claude)
│  │  ├─ pipeline.rs          # run_fusion: panel ∥ → judge → synth; degradation rules
│  │  ├─ run.rs               # RunService: slot reservation, CancellationToken,
│  │  │                       #   LiveState mirror, config snapshot, drop-guard cleanup,
│  │  │                       #   persist choreography (via Repo), progress fan-out
│  │  └─ ids.rs               # request-id format "req-{conv}-{ms}" (parity), now_ms
│  │
│  ├─ fusion-providers/       # deps: core, reqwest, tokio(process), serde_json
│  │  ├─ lib.rs               # ProviderSet: id → Box<dyn Provider>; dispatch
│  │  ├─ sse.rs               # line-buffered SSE splitter ("data: "/"data:", [DONE],
│  │  │                       #   CR trim, lenient JSON) — one copy, fixture-tested
│  │  ├─ claude_api.rs        # Messages API: oat-token vs api-key paths, identity
│  │  │                       #   block, oauth beta header, 8192 max_tokens — pinned
│  │  ├─ openai_compat.rs     # MiniMax + NVIDIA dialects: base_resp errors, message-
│  │  │                       #   not-delta fallback, NVIDIA entitlement hint — pinned
│  │  ├─ cli_runner.rs        # shared subprocess harness: scratch cwd, stdin feed,
│  │  │                       #   env scrubbing, 180 s timeout, token-based kill,
│  │  │                       #   stderr-tail capture, auth-substring sniffing
│  │  ├─ claude_cli.rs        # binary discovery + flags (-p, --output-format text,
│  │  │                       #   --max-turns 1, --model) on top of cli_runner
│  │  ├─ codex_cli.rs         # discovery (newest-mtime), exec flags, reply-file read
│  │  └─ discover.rs          # ambient checks: credential files, FUSION_* env vars
│  │
│  ├─ fusion-store/           # deps: core (Repo trait), rusqlite, tokio(sync)
│  │  ├─ schema.rs            # versioned migrations (PRAGMA user_version); v1 =
│  │  │                       #   today's schema + enabled FKs (see §5.2-B1)
│  │  ├─ repo.rs              # all SQL: conversations, folders, messages, runs,
│  │  │                       #   settings; transactions for send/persist paths
│  │  └─ actor.rs             # one Connection on a dedicated thread; mpsc+oneshot
│  │                          #   async facade implementing Repo (no Mutex across
│  │                          #   await, no lock poisoning)
│  │
│  ├─ fusion-secrets/         # deps: keyring
│  │  └─ lib.rs               # set/get/clear/has for accounts claude|minimax|nvidia;
│  │                          #   service "fusion-app" (unchanged — existing saved
│  │                          #   keys keep working)
│  │
│  └─ fusion-app/             # the only crate that depends on tauri
│     ├─ main.rs              # builder, managed state, window setup
│     ├─ state.rs             # construct RunService/Store/ProviderSet, wire traits
│     ├─ commands.rs          # 23 thin #[tauri::command] fns (parse → service → map)
│     └─ events.rs            # serde payload structs + the single emit() owner
│
├─ src/ (frontend — reused, patch set in §5.3)
└─ src-tauri → replaced by crates/fusion-app (tauri.conf.json moves with it)
```

Test layout: `fusion-core` unit-tests pipeline degradation with `MockProvider`
and `MockRepo`; `fusion-providers` replays recorded SSE fixture transcripts
(one per documented quirk in REVIEW.md §6.3) plus CLI-runner tests against a
fake binary; `fusion-store` tests migrations + cascade semantics on temp DBs;
`fusion-app` has serde round-trip tests for every command/event payload.

---

## 3. Dependency mapping

### 3.1 Frontend (kept as-is unless noted)

| Current | Target | Note |
|---|---|---|
| `react` / `react-dom` 18 | **kept as-is** | |
| `@tauri-apps/api` ^2.5 | **kept as-is** | one new wrapper (`live_snapshot`) |
| `marked` ^18 | **kept**, escaping strategy changed | pre-parse `escapeHtml` replaced by a marked renderer that escapes at render time (fixes code-block double-escape) |
| *(new)* `dompurify` | added | sanitizes marked's HTML output before `dangerouslySetInnerHTML` (decision Q4) |
| `vite`, `@vitejs/plugin-react`, `typescript`, `@types/*`, `@tauri-apps/cli` | **kept as-is** | |
| *(new)* `eslint` + `vitest` | added dev-only | frontend was previously untested/unlinted |

### 3.2 Rust core

| Current | Target | Note |
|---|---|---|
| `tauri` 2 / `tauri-build` | **kept** (isolated to `fusion-app`) | |
| `serde` / `serde_json` | **kept** | payload structs replace ad-hoc `json!()` |
| `tokio` | **kept** | same feature set |
| `rusqlite` 0.32 (bundled) | **kept** | moved behind store actor; migrations hand-rolled on `PRAGMA user_version` (a migration crate like `refinery` is overkill for 5 tables) |
| `reqwest` 0.12 (rustls) | **kept** | + per-run request cancellation via token select; connect timeout 20 s kept; **no read timeout kept deliberately** (streams can idle legally) but overall-run watchdog added in RunService — parity-safe because today's CLI paths already time out at 180 s |
| `futures` | **kept** | `join_all` panel semantics preserved |
| `keyring` 3 (windows-native) | **kept** | same service/account names — existing stored keys survive the rebuild |
| `dirs` 5 | **kept** | |
| *(new)* `tokio-util` | added | `CancellationToken` (replaces polled `AtomicBool` + 250 ms watchers) |
| *(new)* `thiserror` | added | error derives; display strings pinned to today's exact prefixes |
| SSE parsing (hand-rolled today) | **hand-rolled, kept** | deliberately NOT replaced with `eventsource-stream`/`reqwest-eventsource`: the provider quirks (`data:` no-space, in-band `base_resp` on 200, message-not-delta) live in this parser and a generic crate would fight them. One shared implementation + fixture tests instead |
| CLI subprocess harness (duplicated today) | **hand-rolled, unified** | no crate equivalent for the auth-sniffing/output-file conventions; single `cli_runner.rs` |

**Nothing lacks a good equivalent** — the only "no crate" areas (SSE dialects,
CLI harness, migrations) are intentionally hand-rolled because their value *is*
the app-specific behavior.

---

## 4. IPC design

This is a Tauri app, so this section maps the existing command/event inventory
(REVIEW.md §3) to the target. **Policy: names, argument shapes, return shapes,
and error strings are preserved verbatim** so the reused frontend works
mid-rebuild; the table only annotates what changes internally.

### 4.1 Commands (22 kept + 1 new)

| Command | Payload (JS → Rust) | Returns | Target change |
|---|---|---|---|
| `list_conversations` | — | `Conversation[]` | kept; via store actor |
| `search_conversations` | `{query}` | `Conversation[]` | kept incl. unescaped LIKE wildcards (parity — §5.4-P2) |
| `create_conversation` | — | `Conversation` | kept |
| `rename_conversation` | `{id, title}` | `void` | kept |
| `delete_conversation` | `{id}` | `void` | **now cancels any live run for the conversation first** (fixes orphan writes, §5.2-B2) |
| `list_folders` / `create_folder` / `rename_folder` / `delete_folder` | as today | as today | kept incl. `"empty name"` errors |
| `set_conversation_folder` | `{conversationId, folderId}` | `void` | kept |
| `get_messages` | `{conversationId}` | `Message[]` | kept |
| `get_run` | `{messageId}` | `RunDetails \| null` | kept |
| `get_config` | — | `AppConfig` | kept; normalization (panel dedupe) applied on load |
| `set_config` | `{config}` | `void` | kept |
| `list_workers` | — | `WorkerInfo[]` | kept |
| `set_secret` / `clear_secret` | `{account, value?}` | `void` | kept incl. `"empty value"` |
| `secret_status` | — | `Record<string,bool>` same 5 keys | kept |
| `list_models` | `{provider}` | `string[]` | kept; curated lists move to one data module (still hard-coded — Q5) |
| `test_worker` | `{workerId}` | `TestResult` | kept, incl. "any non-empty reply = ok" (parity — §5.4-P4) |
| `send_message` | `{conversationId, content}` | `request_id: string` | kept; internals per §1.2 (single config snapshot, slot reservation, txn persist) |
| `cancel_reply` | `{conversationId}` | `void` | kept; triggers CancellationToken |
| **`live_snapshot`** *(new)* | `{conversationId}` | `LiveSnapshot \| null` = `{request_id, fused, phase, text, warnings, started_at}` | powers frontend resync on conversation switch (§1.2) |

### 4.2 Events (6, unchanged on the wire)

| Event | Payload | Target change |
|---|---|---|
| `chat:phase` | `{conversation_id, request_id, phase}` | kept; also folded into LiveState |
| `fusion:stage` | `{…, stage, worker, status}` | kept, same vocabulary incl. `("judge","","skipped")` |
| `chat:delta` | `{…, text}` | kept; appended to LiveState first |
| `chat:done` | `{…, message, user_message}` | kept; emitted only after the atomic message+run txn commits |
| `chat:error` | `{…, message}` | kept, same message strings (preflight wording preserved verbatim) |
| `chat:cancelled` | `{…}` | kept |

Events remain **global broadcasts** (parity); correct multi-conversation
behavior is achieved by the frontend patch set + `live_snapshot`, not by
retargeting events (Q3 offers the alternative).

---

## 5. Improvements vs. deliberate parity

### 5.1 Fixed — backend (numbered against REVIEW.md §5)

| REVIEW ref | Defect | Fix in target |
|---|---|---|
| §5.5 | config loaded twice per send; preflighted cast ≠ running cast | one snapshot per run, passed end-to-end (§1.2) |
| §5.7 | cancel ignored during connect/headers; panel cancels only after `join_all` | `CancellationToken` selected at every await; per-panelist race |
| §5.8 | run-flag leak on task panic wedges the conversation | drop-guard in `RunHandle` — slot freed on every exit path |
| §5 (insert_run `.ok()`) | fused reply can silently lose its drafts | assistant message + run row in one transaction; failure = `chat:error`, nothing half-persisted |
| §5.4 / §6.5 | FKs declared but disabled; in-flight runs write orphans into deleted conversations | `delete_conversation` cancels the live run first, **and** FKs enabled in schema v1 (Q1 confirms) |
| §5 (mutex across async) | single `Mutex<Connection>` locked in async tasks; poisoning cascades | store actor on a dedicated thread; async facade; no poisoning possible |
| §5 (duplicate panel) | `panel:["claude","claude"]` representable | config normalization dedupes on load (UI already prevents it; this closes the hand-edited-config hole) |
| §5 (event shapes ad-hoc) | `json!()` blocks scattered; silent `undefined` on rename | payload structs in one module + serde round-trip tests |
| §6 (zero tests) | degradation rules, SSE quirks, CLI harness all untested | test layout in §2: mock-provider pipeline tests, SSE fixture replays, migration tests, payload round-trips |

### 5.2 Fixed — behavior-visible (each is a small, deliberate parity break)

- **B1 — FK enablement** (`PRAGMA foreign_keys = ON`, `folder_id … ON DELETE
  SET NULL`): delete semantics become what the current schema already
  *declares*. Only visible difference: orphan rows stop being creatable.
- **B2 — delete-while-running**: deleting a conversation now cancels its run
  (today: run completes into a ghost conversation). Strictly better; noted
  because it is observable.
- **F3 — Markdown hardening**: escape inside the marked renderer instead of
  pre-parse; `&`/`<`/`>` inside code blocks finally render correctly. Plus a
  real CSP in `tauri.conf.json` (today `csp: null`) and DOMPurify sanitization
  of the rendered HTML (decision Q4) — defense-in-depth for the
  `dangerouslySetInnerHTML` sink. Visible only as *corrected* rendering.

### 5.3 Fixed — frontend patch set (smallest change that kills the bug class)

1. `live` → `liveByConv: Map<convId, LiveReply>`; `draftBackup` →
   `draftByConv` (REVIEW §5.1, §5.2 — the stuck-bubble and wrong-draft bugs).
2. Event handlers update the map entry for the event's conversation even when
   it's not active (completion is never dropped).
3. On conversation switch, call `live_snapshot` and rebuild/clear the bubble
   from authoritative backend state.
4. Settings modal merges onto latest config at Save (re-fetch, apply changed
   fields) instead of writing its open-time snapshot (REVIEW §5.6).
5. Remove dead `rootRef`, unused `Markdown.className`.

### 5.4 Deliberately preserved, even though ugly (parity protection)

| # | Ugly thing kept | Why kept |
|---|---|---|
| P1 | Persist-on-success contract: user msg inserted up front, **deleted** on error/cancel; draft restored client-side; optimistic `-1` bubble | It's the product's defining UX contract (REVIEW §6.4). Re-specified precisely, not redesigned. |
| P2 | `search_conversations` LIKE with unescaped `%`/`_` | Observable search behavior; users may rely on it; trivial to change later behind one function |
| P3 | Auto-title = first 48 chars; history cap = 40 messages (count, not tokens); request-id format `req-{conv}-{ms}` | Checklist parity; no user benefit to changing |
| P4 | `test_worker` counts any non-empty reply as ok (never checks "pong") | Behavior users see in Settings; harmless; flagged as Q6 if you want it fixed |
| P5 | Claude OAuth path verbatim: `sk-ant-oat` prefix sniff, `anthropic-beta: oauth-2025-04-20`, identity line as first system block, `max_tokens: 8192` | Undocumented external contract (REVIEW §6.1) — any "cleanup" risks breaking auth |
| P6 | CLI auth detection by substring sniffing ("auth"/"login"/"401"…), stderr 300-char tails, 180 s timeouts, scratch-dir + env-scrub conventions | Reverse-engineered against real CLI versions (REVIEW §6.2); centralized in `cli_runner.rs` and fixture-tested, but the heuristics themselves are copied exactly |
| P7 | All provider SSE quirks (base_resp on HTTP 200, `data:` no-space, message-not-delta fallback, NVIDIA entitlement hint text) | REVIEW §6.3 — preserved verbatim, pinned by fixtures |
| P8 | Curated model lists + default model ids hard-coded | Already stale-prone, but remote config is scope creep — Q5 |
| P9 | Global event broadcast + frontend-side conversation filtering | Changing to targeted emission alters the IPC contract mid-rebuild; the frontend patch set fixes the actual bugs — Q3 |
| P10 | Windows-only ambient discovery paths, keyring `windows-native`, NSIS target | Cross-platform is a separate project — Q2 |

---

## 6. Build order — vertical slices

Each slice is a complete, end-to-end, demoable feature; the reused frontend
runs against the new backend from slice 1 onward (command names never change).

1. **Workspace + store + conversation shell.** Scaffold crates; store actor +
   migrations (schema v1, FK decision applied); commands: conversations,
   folders, messages-read, config get/set, `list_workers`. *Test gate:* full
   sidebar CRUD + search + drag-and-drop works in the real UI against the new
   backend; migration test proves a copied v0 `fusion.db` upgrades in place.
2. **Secrets + connections.** `fusion-secrets`, `secret_status` (incl. ambient
   detection probes in `providers/discover.rs`), set/clear. *Test gate:*
   Settings connection cards behave identically; existing saved keys are
   picked up (same service/account names).
3. **Solo chat, one HTTP provider, full lifecycle.** `RunService` (§1.2),
   `openai_compat` provider + shared `sse.rs`, events, `live_snapshot`,
   frontend patch set (§5.3). *Test gate:* send/stream/stop/error against
   MiniMax or NVIDIA; cancel mid-connect actually stops; conversation-switch
   mid-stream resyncs correctly; persist-on-success verified incl. draft
   restore; pipeline-free path fully green on the REVIEW §2.5 checklist.
4. **Remaining providers.** `claude_api` (both token flavors), `cli_runner` +
   `claude_cli` + `codex_cli`, `test_worker`, `list_models` (curated + NVIDIA
   live). *Test gate:* REVIEW §2.8–§2.10 checklists; SSE fixture suite green;
   each Test button in Settings reports real latency.
5. **Fusion pipeline.** `pipeline.rs` + prompts + run persistence + run
   details + warnings (live and persisted). *Test gate:* REVIEW §2.6
   checklist; mock-provider tests for every degradation rule (drop, empty
   panel, judge fail, synth fail); manual fused run shows identical phase
   words / warnings / run-details UI.
6. **Hardening + ship.** CSP enablement + Markdown renderer fix + DOMPurify
   (F3), payload
   round-trip tests, eslint/vitest/clippy in CI, NSIS packaging from
   `fusion-app`, delete-while-running cancellation (B2). *Test gate:* full
   REVIEW §2 checklist walked top to bottom against the built installer.

Slices 3–5 are the risk-ordered core: lifecycle first (most defects live
there), provider breadth second (most external risk), pipeline last (most
valuable, but it sits on already-proven seams by then).

---

## 7. Decisions (previously open questions — all resolved)

- **Q1 — Foreign keys: ENABLED.** `PRAGMA foreign_keys = ON` with proper FKs
  on `folder_id` (ON DELETE SET NULL) and `fusion_runs`. This is the standard,
  credible SQLite setup for a public release; migration v1 deletes any
  pre-existing orphan rows while upgrading.
- **Q2 — Platform scope: WINDOWS-ONLY.** Keyring `windows-native`, Windows CLI
  discovery paths, NSIS installer. Cross-platform is explicitly out of scope;
  forks can add it (the seams — `discover.rs`, `fusion-secrets` — are already
  the right isolation points).
- **Q3 — Event targeting: KEEP GLOBAL BROADCAST.** Events stay app-wide
  broadcasts filtered by the frontend (P9). Rationale in plain terms: the
  alternative was routing each streaming event to only the UI view showing
  that conversation. It's marginally cleaner but changes the IPC contract and
  buys nothing a user can see — the actual multi-conversation bugs are fixed
  by the frontend patch set + `live_snapshot` (§5.3). No change, no risk.
- **Q4 — Markdown hardening: FULL STACK — renderer fix + CSP + DOMPurify.**
  Plain-terms consequence: model output is rendered as HTML, so a hostile or
  buggy model reply is the one place the app could be attacked. Three layers,
  all cheap: (1) the renderer escaping fix (F3) corrects display bugs, (2) a
  strict CSP in `tauri.conf.json` blocks injected scripts app-wide, (3)
  `dompurify` (one small, universally-used npm package) sanitizes the final
  HTML, closing edge cases like `javascript:` links. Safest option for an app
  random people will install; costs one dependency.
- **Q5 — Curated model lists: KEEP HARD-CODED.** The dropdown UX stays exactly
  as-is (curated Claude/MiniMax lists, live NVIDIA fetch). No pluggable-model
  framework — anyone wanting other providers forks the repo. Matches P8.
- **Q6 — `test_worker`: KEEP AS-IS.** Any non-empty reply counts as connected
  (P4). Parity preserved.
- **Q7 — Bundle identity: `app.fusion.chat`.** Neutral reverse-DNS identifier
  with no personal information; already applied to `tauri.conf.json`.
  Consequence: the app-data directory is derived from the identifier, so any
  database created under the old identifier lives in a different folder — a
  fresh install starts clean (correct for public users); a one-time manual
  copy of `fusion.db` migrates an existing history if wanted.
