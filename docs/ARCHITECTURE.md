# Fusion — Current Architecture

Fusion is a **Tauri 2** desktop app: a Rust core owns *all* logic (pipeline,
providers, auth, storage, streaming) and a React/TypeScript webview is a thin
view layer. The Tauri equivalents of Electron's main/renderer split apply:
the Rust process is the "main process", the WebView2 webview is the "renderer",
and the IPC boundary is Tauri `invoke` commands (request/response) plus emitted
events (server-push streaming).

---

## 1. Top-level component diagram

```
┌────────────────────────────── WEBVIEW (React + TS) ─────────────────────────────┐
│                                                                                 │
│  main.tsx ─ mounts ─► App.tsx  (all state: conversations, folders, messages,   │
│                         │       live reply, draft, config, errors)             │
│              ┌──────────┼─────────────┬──────────────┐                          │
│              ▼          ▼             ▼              ▼                          │
│         Sidebar.tsx  Chat.tsx    Settings.tsx   Markdown.tsx                    │
│         (rail: search,(transcript,(keys, cast,   (escape + marked)              │
│          projects,     composer,   models, tests)                               │
│          menus, DnD)   run details)                                             │
│              │          │             │                                         │
│              └──────────┴──────┬──────┘                                         │
│                                ▼                                                │
│                        lib/api.ts  (typed invoke wrappers + event types)        │
└────────────────────────────────┬────────────────────────────────────────────────┘
                    Tauri IPC    │    invoke (cmd + JSON args)  ──►
                                 │    ◄──  events chat:* / fusion:*
┌────────────────────────────────┴─────────────── RUST CORE ──────────────────────┐
│                                                                                 │
│  main.rs ── registers state + 22 commands                                       │
│     managed state: Db(Mutex<Connection>) · RunFlags{conv→cancel} · reqwest      │
│                                                                                 │
│  commands.rs (command surface + run orchestration + event emission)             │
│     │  ├── AppConfig (defaults, load from settings table)                       │
│     │  ├── preflight readiness / one-run-per-conversation guard                 │
│     │  └── spawned reply task: run_reply → persist → emit done/error/cancelled  │
│     │                                                                           │
│     ├────► fusion.rs      panel ∥ → judge (opt) → synth (streamed)              │
│     │        │              callbacks: on_stage, on_delta, model_for            │
│     │        ▼                                                                  │
│     ├────► workers/mod.rs  (seam: is_ready, send_prompt dispatch, WorkerError)  │
│     │        ├── claude.rs        Anthropic SSE  ──or──  claude CLI subprocess  │
│     │        ├── codex.rs         codex CLI subprocess                          │
│     │        └── openai_compat.rs SSE for MiniMax + NVIDIA (kimi, glm)          │
│     │                                                                           │
│     ├────► store.rs    SQLite: conversations, messages, fusion_runs,            │
│     │                  settings, folders (WAL, manual cascade)                  │
│     └────► secrets.rs  OS keystore (service "fusion-app")                       │
└───────┬──────────────┬──────────────┬──────────────┬──────────────┬─────────────┘
        ▼              ▼              ▼              ▼              ▼
  api.anthropic  integrate.api   api.minimax    claude CLI      codex CLI
  .com (SSE)     .nvidia.com     .io (SSE)      (subprocess,    (subprocess,
                 (SSE, 2 models)                ambient auth)   ambient auth)
        │                                            │               │
        └────────── HTTPS (reqwest/rustls) ──────────┴── stdin/stdout pipes
                                                                     
  Local persistence:  fusion.db (SQLite, app-data dir) · OS Credential Manager
```

**Prose.** The webview never talks to a provider, never sees a secret, and holds
no durable state — every arrow out of it is a Tauri `invoke` or an event
subscription. The Rust side is organized as four small modules behind a command
facade: `fusion.rs` is pure orchestration (it knows nothing about Tauri or
SQLite — progress flows out through callbacks), `workers/` hides five transports
behind one `send_prompt` seam with a shared error taxonomy, `store.rs` is plain
SQL helpers, and `secrets.rs` wraps the OS keystore. Cross-cutting state lives
in three Tauri-managed singletons: the SQLite connection (one, mutex-guarded),
the per-conversation cancel-flag map, and a shared HTTP client.

---

## 2. Data flow: fused reply (the core flow), end to end

```
 USER                WEBVIEW                       RUST CORE                       PROVIDERS
  │                     │                             │                               │
  │ types msg, Enter    │                             │                               │
  ├────────────────────►│ optimistic bubble (id -1)   │                               │
  │                     │ backup draft, clear input   │                               │
  │                     ├── invoke send_message ─────►│                               │
  │                     │                             │ trim / preflight is_ready ALL │
  │                     │                             │ cast members (fail loud)      │
  │                     │                             │ RunFlags: 1 run per conv      │
  │                     │                             │ INSERT user msg, auto-title,  │
  │                     │                             │ build history (last 40)       │
  │                     │◄─── request_id (sync) ──────┤                               │
  │                     │ live={phase:'panel'}        │ spawn async task              │
  │                     │                             │  ┌─ fusion::run_fusion ─────┐ │
  │                     │◄─ chat:phase "panel" ───────┤  │ PANEL: identical prompt  │ │
  │                     │◄─ fusion:stage active ×N ───┤  ├──────────────────────────┼►│ N parallel calls
  │  "Your panel is     │                             │  │  join_all; failures      │◄┤ (deltas discarded)
  │   thinking… 12s"    │◄─ fusion:stage done/failed ─┤  │  recorded+skipped;       │ │
  │  (⚠ dropout lines)  │                             │  │  empty panel = fatal     │ │
  │                     │◄─ chat:phase "judge" ───────┤  │ JUDGE (optional):        │ │
  │                     │◄─ fusion:stage … ───────────┤  │  compare drafts A,B,C…   ├►│ 1 call
  │                     │                             │  │  failure = silent degrade│◄┤
  │                     │◄─ chat:phase "synth" ───────┤  │ SYNTH: last user msg     │ │
  │                     │◄─ chat:delta ×many ─────────┤  │  rewritten w/ drafts +   ├►│ 1 streamed call
  │  reply streams in   │  (append to live bubble)    │  │  judge notes; streams;   │◄┤
  │                     │                             │  │  failure = run fails     │ │
  │                     │                             │  └──────────────────────────┘ │
  │                     │                             │ INSERT assistant msg          │
  │                     │                             │  (worker_id="fusion")         │
  │                     │                             │ INSERT fusion_run row         │
  │                     │◄─ chat:done {message,       │ release RunFlags entry        │
  │                     │      user_message} ─────────┤                               │
  │                     │ swap optimistic → real,     │                               │
  │                     │ clear live + draft backup   │                               │
  │  later: expand      ├── invoke get_run(msg_id) ──►│ SELECT fusion_runs            │
  │  "run details"      │◄─ drafts, judge, failures ──┤                               │
```

**Prose.** `send_message` returns a request id immediately; everything after is
push-based. The panel's drafts never reach the transcript — the user sees phase
words with an elapsed counter, then exactly one reply streams (the synthesizer's
deltas are the only `chat:delta`s in fused mode). Failure policy is asymmetric
by design: panelists may drop (recorded in the run row, surfaced as ⚠ warnings),
the judge may fail silently, but a synth failure aborts the run, deletes the
already-persisted user message, and the composer restores the draft — the DB
only ever contains completed exchanges.

---

## 3. Data flow: solo chat reply

```
 USER            WEBVIEW                    RUST CORE                    ONE PROVIDER
  │ Enter          │                           │                             │
  ├───────────────►│ optimistic bubble         │                             │
  │                ├─ invoke send_message ────►│ preflight chat_worker only  │
  │                │◄─ request_id ─────────────┤ INSERT user msg, history≤40 │
  │                │ live={phase:null}         │ send_prompt(chat_worker,    │
  │                │                           │   system=BRAINSTORM, hist)  ├──► API (SSE)
  │                │◄─ chat:delta ×many ───────┤   deltas forwarded live     │◄─── or CLI
  │                │◄─ chat:done ──────────────┤ INSERT assistant msg        │     (one delta)
  │                │                           │  (worker_id=<worker>)       │
  │                │                           │ no fusion_run row           │
```

**Prose.** Solo mode reuses the entire lifecycle (preflight, run flag, persist-
on-success, cancel) minus the pipeline: one worker, the same brainstorm system
prompt, live streaming when the transport supports it (API workers) or a single
end-of-run delta (CLI workers). The stored message carries the worker's id, so
the transcript labels it "Claude"/"Codex"/… instead of "Fusion", and no run-
details expander appears.

---

## 4. Data flow: connections & settings (keys, tests, models)

```
 USER                 WEBVIEW (Settings modal)            RUST CORE                 EXTERNAL
  │ opens gear           │                                   │                         │
  │                      ├─ invoke secret_status ───────────►│ keystore has()? ───────►│ Credential Mgr
  │                      │◄─ {claude, claude_ambient,        │ ambient checks ────────►│ ~/.claude/.credentials.json
  │                      │    minimax, nvidia, codex} ───────┤                         │ ~/.codex/auth.json
  │                      ├─ invoke list_models ×3 ──────────►│ claude/minimax: curated │
  │                      │◄─ model ids ──────────────────────┤ nvidia: GET /v1/models ─►│ NVIDIA API
  │ pastes key, Save     ├─ invoke set_secret(acct, val) ───►│ keystore set ──────────►│ Credential Mgr
  │                      │  (input cleared; never read back) │                         │
  │ clicks Test          ├─ invoke test_worker(id) ─────────►│ send_prompt("ping",     │
  │                      │◄─ {ok, latency_ms, detail} ───────┤   "reply pong") ───────►│ real provider call
  │ edits cast/models    │ local draft of AppConfig          │                         │
  │ clicks Save          ├─ invoke set_config(draft) ───────►│ settings["config"]=JSON │ fusion.db
```

**Prose.** Secrets travel one way: the webview can set, clear, and ask "is one
saved?", but no command returns secret material. Readiness shown in the UI is a
merge of keystore presence and ambient-CLI detection (Claude falls back to the
local Claude Code sign-in; Codex only ever uses its own CLI sign-in). "Test"
buttons issue a real one-shot prompt through the normal worker path and report
latency or the worker's typed error. Config (cast, models, fuse) is a single
JSON blob in the `settings` table, snapshotted into the modal on open and
written wholesale on Save.

---

## 5. Process / IPC boundary — who owns what

```
┌───────────────── WEBVIEW (untrusted-ish, no secrets) ─────────────────┐
│ owns: view state, optimistic UI, draft backup/restore, event          │
│       filtering by active conversation, markdown escaping+rendering,  │
│       relative times, Ctrl+K / Esc / Enter keyboard handling,         │
│       drag-and-drop, menus & two-step delete confirms                 │
│ never: touches network, disk, secrets, or subprocesses                │
└──────────────────────────────┬────────────────────────────────────────┘
                               │
        invoke (typed wrappers in lib/api.ts) ─────────────►
        ◄───────── broadcast events (payloads carry conversation_id
                    + request_id; webview drops non-active ones)
                               │
┌──────────────────────────────┴─── RUST CORE (trusted) ────────────────┐
│ owns: ALL business rules —                                            │
│   · config defaults + persistence          · preflight readiness      │
│   · one-run-per-conversation + cancel flags· fusion degradation rules │
│   · prompt construction (preamble, judge,  · history windowing (40)   │
│     synth, CLI conversation rendering)     · auto-titling (48 chars)  │
│   · SSE parsing per provider dialect       · error taxonomy (5 kinds) │
│   · persist-on-success (delete user msg    · SQLite schema+migration  │
│     on error/cancel)                       · keystore access          │
│   · subprocess sandboxing (temp cwd, env   · ambient CLI discovery    │
│     scrubbing, timeouts, kill_on_drop)                                │
└───────────────────────────────────────────────────────────────────────┘
```

**Prose.** The split is deliberately extreme: the webview holds nothing that
matters. If the renderer were rebuilt in another framework, the only contract
to honor is §3 of REVIEW.md — 22 commands and 6 events. Two boundary caveats a
rebuild must respect: (1) events are broadcast globally and the *frontend* is
responsible for filtering by conversation (and currently does it imperfectly —
see REVIEW.md §5.1); (2) argument names cross the boundary translating
camelCase (JS) to snake_case (Rust), which Tauri does implicitly — a renamed
field silently becomes `undefined` rather than erroring.
