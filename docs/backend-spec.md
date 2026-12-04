---
title: "Prime Agent Desktop: Backend Specification for Implementers"
subtitle: "What to build behind the UI, feature by feature, with contracts and Windows CI acceptance tests"
date: "4 December 2026"
author: "Prepared for Khubaib Nazeer (Prime Agent Desktop)"
---

# 0. How to use this document

This is the hand-off for the coding agent that builds the **backend** of Prime Agent Desktop while
the UI is built separately. "Backend" here means every piece of Rust that is not a GPUI view: the
ACP client that drives Prime Agent, the stores, the Windows integrations and the packaging.

Every feature section has the same five parts:

1. **Current state**: what the desktop repository does today, with `file:line` references.
2. **Prime Agent over ACP today**: what the engine actually exposes, read from its source.
3. **Backend work**: the exact work, in order.
4. **Contracts**: the Rust types and JSON shapes the UI will consume. Treat them as the interface
   between the backend and the UI teams; change them only together.
5. **Acceptance tests**: tests that run on the Windows CI runner (`windows-latest`) and gate the PR.

## 0.1 Pinned sources

| Source | Revision | Notes |
| ---------------------- | ---------------------------- | -------------------------------------------------- |
| Prime Agent Desktop `main` | `b4087a6` (merge of PR #11, subagents panel) | All `file:line` references are to this commit unless marked otherwise. |
| Desktop branch `ci/release-v1` | `4d5b2c8` | Release workflow, Inno Setup installer, engine discovery fix (not merged yet). |
| Desktop branch `m6/subagents-panel` | `4a4f15b` | Already merged into `main`. |
| Desktop branch `m7/minimax-parity` | not on GitHub | Exists only as a local work tree (model catalog by category in progress). Not a source of truth. |
| Prime Agent (`PrimeIntellect-ai/prime-agent`) | `3b8f40e` | ACP adapter in `crates/pa-daemon/src/acp/`, installer `install.ps1`. |
| Oxyn (`ismailqureshi72/Oxyn`) | `dc10025` | Pinned by `.github/workflows/windows.yml`. Pro is overlaid from a private repo in CI only. |
| GPUI (Zed) | `6ceb6fe` | Pinned in `Cargo.toml` exactly as Oxyn pins it. |

## 0.2 Implementer rules (non-negotiable)

1. **Never fake agent activity.** Every status, tool row, subagent row, timer, diff or label the UI
   shows about a run must come from a real ACP frame or from something the app itself measured
   (for example its own clock between two frames). No placeholder progress, no invented tool
   names, no estimated tokens. When Prime Agent does not send something, the UI shows nothing for
   it and this spec lists it as an upstream ask (section 4). Test fixtures may replay recorded or
   hand-written frames, but a replay path must never be reachable in a release build except through
   the explicit `PRIME_DESKTOP_REPLAY` developer variable.
2. **Pure Rust.** No Node, Python, Electron, C# or shell scripts in the shipped app. Windows APIs
   through `windows-sys`/`windows` crates or well-known Rust crates (`keyring`, `portable-pty`,
   `notify`, `git2` is acceptable only if you decide against shelling out to `git.exe`, see open
   decisions). PowerShell is fine for CI and packaging scripts only.
3. **Never commit Oxyn Pro source.** Pro is overlaid into the git-ignored `vendor/oxyn` by
   `.github/actions/oxyn/action.yml`. Do not copy Pro files into `src/`, do not vendor them, do
   not paste them into fixtures or docs. Backend crates must not depend on Oxyn at all.
4. **Windows CI gates every PR.** `.github/workflows/windows.yml` must stay green: `cargo build
   --locked`, `cargo test --locked`, the screenshot steps and the release build. New backend
   crates add their own `cargo test -p <crate>` and must pass on `windows-latest` with no network
   and no API keys (use the fake engine in section 7).
5. **Secrets.** API keys live only in Windows Credential Manager (`src/secret.rs:10`,
   service `Prime Agent Desktop`). Never in files, logs, command lines, crash reports, fixtures,
   the app MCP server or settings undo history.
6. **Keep the GPUI-free split.** Backend logic goes in a new crate `crates/pad-core` with no GPUI
   or Oxyn dependency. Views call it; it never calls views.

# 1. Architecture

![Target architecture: the desktop process (UI, reducers, backend services, ACP client and app MCP server) next to the separately installed Prime Agent engine](backend-architecture.png){width=100%}

The desktop is one Windows process. It starts one `prime-agent --mode acp` child per open session
and speaks ACP (JSON-RPC 2.0, newline-delimited, over stdio) to it. `--mode acp` attaches to the
Prime Agent daemon (starting it when needed); the daemon runs the session worker and the Python
(RLM) kernel where subagents are spawned. Provider keys reach the worker as environment variables
set on the ACP child (`src/agent.rs:208-225`), which the daemon forwards on `create`
(`pa-cli/src/print_runtime.rs`, `pa-types/src/daemon/launch_env.rs`).

## 1.1 Target crate layout

```text
Cargo.toml                 workspace: [".", "crates/pad-core", "crates/pad-fake-engine"]
crates/pad-core/           GPUI-free backend, unit + integration tests
  src/acp/                 client.rs (process + JSON-RPC), wire.rs (frame types), events.rs
  src/engine/              discovery.rs, install.rs (first run), version.rs
  src/providers/           spec.rs, keys.rs (KeyStore), models_json.rs, catalog.rs, probe.rs
  src/session/             store.rs (history on disk), reducer.rs (conversation), subagents.rs
  src/workspace/           files.rs (index, watcher), review.rs (git), undo.rs
  src/terminal/            pty.rs (ConPTY via portable-pty)
  src/checkpoints/         shadow_git.rs
  src/settings/            store.rs, schema.rs, undo_log.rs
  src/app_mcp/             server.rs (127.0.0.1 HTTP), tools.rs, approval.rs
  src/hooks/               runner.rs
  src/plugins/             mcp_registry.rs, limits.rs
crates/pad-fake-engine/    test-only binary: replays JSONL ACP scripts over stdio
src/                       the GPUI app (views only, plus glue)
```

Files that move from `src/` to `pad-core` with no behaviour change in PR P0-1: `agent.rs`,
`config.rs`, `conversation.rs` (minus GPUI types), `subagents.rs`, `session.rs`, `secret.rs`,
`providers.rs`, `provider_test.rs`, `workspace.rs`, `mention.rs` (index part), `stream.rs`
(parsing part). They already have no GPUI dependency except where noted; `docs/subagents.md`
calls `src/subagents.rs` GPUI-free and tested against `tests/fixtures/acp/*.jsonl`.

## 1.2 The event contract between backend and UI

The UI consumes one typed stream per session. This replaces `agent::Event` (`src/agent.rs:22-42`)
and keeps its rule: every variant maps to a real frame.

```rust
// crates/pad-core/src/acp/events.rs
pub enum AcpEvent {
    Connected { agent: AgentInfo, caps: AgentCaps },          // initialize result
    SessionReady { session_id: String, config: Vec<ConfigOption>, replaying: bool },
    ReplayDone,                                               // session/load answered
    UserChunk { message_id: Option<String>, text: String },   // user_message_chunk (replay)
    Thought { message_id: Option<String>, text: String },     // agent_thought_chunk
    Text { message_id: Option<String>, text: String },        // agent_message_chunk
    Tool(ToolPatch),                                          // tool_call / tool_call_update
    Plan(Vec<PlanEntry>),                                     // plan (if the engine sends it)
    Config(Vec<ConfigOption>),                                // config_option_update / set answer
    ConfigError { config_id: String, message: String },
    Subagents(Vec<SubagentInput>),                            // session_info_update _meta
    PermissionRequest(PermissionRequest),                     // session/request_permission
    SteerAccepted { message_id: String },                     // _session/steering result
    SteerRejected { message_id: String, reason: String },
    TurnEnded { stop_reason: StopReason },                    // session/prompt result
    TurnFailed { message: String },
    Disconnected { message: String, stderr_tail: Option<String> },
}

pub struct ToolPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<ToolKind>,           // read | edit | delete | move | search | execute | think | fetch | other
    pub status: Option<ToolStatus>,       // pending | in_progress | completed | failed
    pub raw_input: Option<serde_json::Value>,
    pub raw_output: Option<serde_json::Value>,
    pub locations: Vec<ToolLocation>,     // { path, line }
    pub content: Vec<ToolContent>,        // Text(String) | Diff { path, old_text, new_text } | Terminal { terminal_id }
    pub meta: Option<serde_json::Value>,  // _meta["ai.primeintellect.prime-agent"], e.g. diffCount, attachments
}
pub enum StopReason { EndTurn, MaxTokens, MaxTurnRequests, Refusal, Cancelled, Other(String) }
```

Commands go the other way through one handle per session:

```rust
pub struct SessionHandle { /* Sender<Command> */ }
impl SessionHandle {
    pub fn prompt(&self, blocks: Vec<ContentBlock>) -> Result<(), BusyError>;
    pub fn steer(&self, message_id: String, text: String) -> Result<(), NotRunning>;
    pub fn cancel(&self);
    pub fn set_config(&self, config_id: &str, value: &str);
    pub fn answer_permission(&self, request_id: RequestId, outcome: PermissionOutcome);
    pub fn close(self);                    // session/close, then kill after 5 s
}
```

# 2. Ground truth: what Prime Agent exposes over ACP today

Read from `crates/pa-daemon/src/acp/` at `3b8f40e`.

## 2.1 Methods the agent serves

| Method | Where | Notes |
| ---------------------- | -------------------------- | ---------------------------------------------------- |
| `initialize` | `daemon.rs:1174`, result `types.rs:478-503` | `protocolVersion: 1`; `loadSession: true`; `promptCapabilities {image, embeddedContext}`; `mcpCapabilities {http: true}`; `sessionCapabilities {close: {}, list: {}}`; `_meta.steering.supported: true`. |
| `session/new` | `daemon.rs:1177`, `1241` | Takes `cwd`, `mcpServers` (HTTP servers are accepted and resolved, `daemon.rs:1308`). Returns `sessionId` and `configOptions`. |
| `session/load` | `sessions.rs:115` | Replays history as updates, then answers. |
| `session/list` | `sessions.rs:27` | Paged (`cursor`), filterable by `cwd`; hides subagent sessions. |
| `session/close` | `daemon.rs:766`, `2232` | Ends the hosted session. |
| `session/prompt` | `daemon.rs:753`, `1619` | Ordinary prompts are admitted on the steering lane (test `an_acp_user_prompt_admits_on_the_steering_lane`, `daemon.rs:2790`). |
| `session/cancel` (notification) | `daemon.rs:797` | Serialised with steering (`daemon.rs:867-869`). |
| `session/set_config_option` | `wire_config.rs:31` | `model` (value is the JSON pair `["provider","model-id"]`) and `thought_level` (`config_options.rs:124`, `144`). |
| `_session/steering` (extension) | `daemon.rs:1190`, `1637`; params `types.rs:366-410` | `{sessionId, prompt: [text blocks], messageId?}`; accepted only while a turn is busy; dedupes on `messageId`. |
| anything else | `daemon.rs:1196-1201` | `-32601 Method not found`. |

## 2.2 What the agent never calls on the client

`grep -rn request_permission` over every checked-out crate returns nothing. The agent never sends
`session/request_permission`, never calls `fs/read_text_file` / `fs/write_text_file`, never calls
`terminal/*`. Tools run inside the worker without asking the client.

## 2.3 Session updates it emits

`agent_message_chunk`, `agent_thought_chunk`, `user_message_chunk` (on load), `tool_call`,
`tool_call_update`, `config_option_update`, `session_info_update` (with the namespaced `_meta`
`ai.primeintellect.prime-agent`: `subagents`, `agentMessage`, `quiescence`), mapped in
`wire_events.rs`. Python-cell rich output rides `_meta` as `attachments` and **`diffCount` only**
(`wire_events.rs:458-503`): the diffs themselves are dropped.

## 2.4 Verified findings (carried over from the lost run, re-checked)

| # | Finding | Evidence |
| ---- | ------------------------------------------------------------------ | ------------------------------ |
| F1 | Prime Agent never sends `session/request_permission`; tools run unasked. The desktop's approval card (`src/shell.rs:563-567`, `src/agent.rs:361-372`) can never fire against the real engine. | No occurrence in `pa-daemon`, `pa-core`, `pa-cli`, `pa-ai`. |
| F2 | ACP drops a subagent's task label, duration, depth, tool count and tokens. The daemon event carries `label` and `durationMs` (test fixture `wire_events.rs:699-712`), but the mapping (`wire_events.rs:292-325`) copies only `id`, `sessionName`, `status`, `model`, `error`, sets `depth: None` and reads a `tokenCount` the snapshot does not carry. `toolUseCount`/`progressNote` stay internal. | `wire_events.rs:292-325`; `docs/subagents.md` "What it does not send". |
| F3 | Python-cell diffs collapse to a count (`diffCount`). | `wire_events.rs:487-500`. |
| F4 | No side chat over ACP, although the daemon has `start_side_question` / `abort_side_question` (`pa-daemon/src/protocol.rs:81-82`) and `run_side_question` (`agent_engine/session_engine_impl.rs:1022`, `pa-core/src/session_engine/side_question.rs:115`). | ACP router `daemon.rs:1173-1202` has no such method. |
| F5 | Steering is supported (`_session/steering`, `_meta.steering.supported`). | `daemon.rs:1190`, `types.rs:467`. |
| F6 | The official installer puts the binary at `%PRIME_AGENT_RUST_PREFIX%` (default `%USERPROFILE%\.local`) `\share\prime-agent\prime-agent.exe` and puts only `bin\prime-agent.cmd` (plus a POSIX `bin\prime-agent`) on PATH (`install.ps1:190`, `420-421`, `560-571`). `std::process::Command` does not resolve `.cmd`, so `executable()` on `main` (`src/agent.rs:183-199`: `PRIME_AGENT_PATH`, then sibling, then bare name) misses a normal install. The fix exists on `ci/release-v1` (`src/agent.rs:195-260` there) but is not merged. | Both files. |
| F7 | The `.cmd` launcher also sets `PRIME_AGENT_CODING_AGENT_DIR=%USERPROFILE%\.prime\agent` when unset (`install.ps1:562`). Spawning the `.exe` directly skips that; the engine's own default (`pa-cli/src/config.rs get_agent_dir`) is the same folder, and `src/providers.rs:313-321` resolves it the same way, so behaviour matches, but the desktop should set the variable explicitly on the child so both always agree. | as cited |
| F8 | Prime Agent needs `uv` for its Python kernel; the installer installs it into `%USERPROFILE%\.local\bin` (`install.ps1:650-680`). The release branch bundles `uv\uv.exe` and appends it to the child's PATH only when the user has none (`ci/release-v1` `src/agent.rs:265-283`). | as cited |
| F9 | The desktop sends `clientCapabilities: {}` (`src/agent.rs:274-277`) and answers every other client method with `-32601` (`src/agent.rs:373-378`). It drops `diff` tool content: only `content[].content.text` is read (`src/agent.rs:558-564`). | as cited |
| F10 | `session/list` is never called; the sidebar is built from the app's own files under `%LOCALAPPDATA%\Prime Agent Desktop\sessions` (`src/session.rs:37-60`, `87-92`). | as cited |

# 3. Features

## 3.1 ACP session lifecycle (new, load, list, close, cancel, model and thought level)

**Current state.**

- One thread per session runs the whole protocol in a single loop (`src/agent.rs:227-506`):
  `initialize` with id 1, then `session/new` or `session/load` with id 2 (`src/agent.rs:402-427`),
  prompts from id 3 (`src/agent.rs:280`). A 30 s deadline guards the handshake
  (`src/agent.rs:279`, `426`) and 15 s guards a cancel (`src/agent.rs:352`).
- `session/close` is sent on drop, after a cancel when a turn is active (`src/agent.rs:305-317`);
  the child is then killed by `Engine::drop` (`src/agent.rs:174-181`) without waiting for the
  close answer.
- A second prompt while one runs is silently dropped (`src/agent.rs:324-327`).
- `session/set_config_option` is sent with an opaque value (`src/agent.rs:334-345`); the answer or
  `config_option_update` becomes `Event::Config` (`src/agent.rs:449-458`, `567-569`). The parsed
  option is `ConfigOption {id, name, category, current, options}` (`src/config.rs:9-16`). The
  default model from Settings is applied to new sessions only (`src/shell.rs:572-583`).
- Session history (turns, workspace, resume id, pane tabs) is the app's own JSON under
  `%LOCALAPPDATA%\Prime Agent Desktop\sessions` (`src/session.rs:12-92`); `session/list` is never
  used (F10).
- stderr of the child is discarded (`src/agent.rs:215`), so a crash shows only
  "Prime Agent disconnected."

**Prime Agent today.** All of `initialize`, `session/new|load|list|close|prompt|cancel|
set_config_option` (section 2.1). `session/load` replays `user_message_chunk`, agent chunks and tool
calls before answering. `configOptions` carries `model` and `thought_level` selects; the
`thought_level` list changes when the model changes (republished as `config_option_update`).

**Backend work.**

1. Move the protocol into `pad-core::acp` as a typed client: a writer task, a reader task, a
   request table keyed by id with per-request timeouts, and one `AcpEvent` stream (section 1.2).
   Keep the single-child-per-session model.
2. Capture the last 64 KB of the child's stderr in a ring buffer; attach it to
   `Disconnected` and to the crash report (`src/crash.rs`), with keys redacted by
   `secret::redact` (`src/secret.rs:74`).
3. Session list: call `session/list {cwd}` (paged with `cursor`) when a workspace opens and merge
   it with the local store by `sessionId`: local entries keep their transcript cache; engine-only
   sessions appear with title and `updatedAt` and open through `session/load`. A local entry whose
   id the engine no longer lists is marked "Not in Prime Agent" and opens read-only.
4. Load: during replay, route frames into the transcript without marking them live (no timers, no
   "running" rows), then emit `ReplayDone`.
5. Close: send `session/close`, wait up to 5 s for its answer, then kill. Closing the window closes
   every session in parallel.
6. Config: one in-flight `set_config_option` per `configId`; a newer choice supersedes an older
   pending one (send the newest when the older answers). On error restore the previous `current`.
7. Busy prompts: while a turn runs, a new composer submission becomes a **steer** (section 3.5),
   not a dropped message.

**Contracts.**

```rust
pub struct SessionSummary {            // sidebar row
    pub session_id: Option<String>,    // None until session/new answers
    pub local_key: String,             // History::key
    pub cwd: PathBuf,
    pub title: Option<String>,         // from session/list or the first prompt
    pub updated_at: Option<SystemTime>,
    pub origin: SessionOrigin,         // Local | Engine | Both | LocalOnly
}
pub struct ConfigOption { pub id: String, pub name: String, pub category: String,
                          pub current: String, pub options: Vec<(String, String)> }
```

```json
{"jsonrpc":"2.0","id":7,"method":"session/list","params":{"cwd":"C:\\work\\repo","cursor":null}}
{"jsonrpc":"2.0","id":8,"method":"session/set_config_option",
 "params":{"sessionId":"acp-1","configId":"model","value":"[\"subq\",\"subq-savant-latest\"]"}}
```

**Acceptance tests (Windows CI, fake engine).**

- `lifecycle_new_prompt_close`: script answers initialize, new, one prompt, close; the client
  emits `Connected, SessionReady, Text..., TurnEnded(EndTurn)` and the child exits within 6 s.
- `load_replays_without_live_state`: a load script with 3 turns produces transcript entries with no
  running tool and no elapsed timer, then `ReplayDone`.
- `list_merges_local_and_engine`: two local histories plus a `session/list` page with one shared id
  and one engine-only id yields three rows with the right `origin`.
- `config_supersedes_pending`: two rapid model changes send two requests; only the second value
  ends as `current`; an error answer restores the old value.
- `handshake_timeout`: a script that never answers initialize ends in `Disconnected` after the
  timeout with the stderr tail attached.
- `cancel_settles_permissions_then_turn`: cancel during a turn sends `session/cancel` and the turn
  ends `Cancelled` within 15 s.

## 3.2 Streaming, tool calls and permissions

**Current state.** `updates()` maps chunks and tool frames (`src/agent.rs:526-580`). Tool output
keeps only text content (`src/agent.rs:558-564`); `diff` and `terminal` content and `rawOutput`
are ignored (F9). Chunks are coalesced (`src/stream.rs:21`) and Markdown is parsed incrementally
(`src/stream.rs:35-104`). The conversation reducer folds patches (`src/conversation.rs:193-355`).
Permission requests are parsed (`src/agent.rs:56-106`), shown as cards (`src/shell.rs:563-567`),
answered or cancelled (`src/agent.rs:328-333`, `512-518`), and auto-cancelled when a turn ends.

**Prime Agent today.** Streams thought and text chunks with message ids, `tool_call` and
`tool_call_update` with `kind` from its tool map (`types.rs` test `tool_kind_map_matches_the_ts_map`:
`python_repl` and `bash` -> execute, `read` -> read, `edit`/`write` -> edit, `fetch` -> other).
Python-cell attachments and `diffCount` ride `_meta` (F3). **It never asks for permission (F1).**

**Backend work.**

1. Parse the full ACP `ToolCallContent` union into `ToolContent` (text, diff, terminal) and keep
   `rawOutput` and the namespaced `_meta`. A Python cell's `diffCount` is shown as "changed N
   files" only; never synthesise the diff (the Review tab shows the real working-tree diff).
2. Keep the permission path complete and tested even though the engine does not use it yet, so
   it lights up the day U1 lands. Answer with the chosen `optionId`; `cancelled` on Stop, on turn
   end and on window close.
3. Add an app-side **tool policy** that only reports: because tools run unasked, the UI must not
   present an "approval" control for them. Settings shows "Prime Agent runs tools without asking
   in this version" until `initialize` advertises U1's capability.
4. Throughput: coalesce chunks per 16 ms frame in the backend (move `stream::coalesce` into
   `pad-core`), never drop or reorder text.

**Contracts.** `ToolPatch`, `ToolContent`, `PermissionRequest`:

```rust
pub struct PermissionRequest {
    pub request_id: serde_json::Value,     // JSON-RPC id, echoed back
    pub tool_call: ToolPatch,
    pub options: Vec<PermissionOption>,     // { option_id, name, kind: allow_once|allow_always|reject_once|reject_always }
}
pub enum PermissionOutcome { Selected(String), Cancelled }
```

**Acceptance tests.**

- `diff_content_survives`: a `tool_call_update` with `{"type":"diff","path":"a.rs","oldText":"x","newText":"y"}`
  yields `ToolContent::Diff`.
- `python_cell_diff_count_is_not_expanded`: `_meta.diffCount: 3` produces a `meta` value and no
  `Diff` items.
- `permission_round_trip`: a scripted `session/request_permission` reaches the UI stream; answering
  `allow_once` sends exactly `{"outcome":{"outcome":"selected","optionId":"allow_once"}}`.
- `permission_cancelled_on_turn_end`: an unanswered request is answered `cancelled` when the prompt
  result arrives.
- `stream_order_is_preserved`: 10,000 one-character chunks arrive in order after coalescing.

## 3.3 Providers, keys and model listing

**Current state.**

- Provider table (`src/providers.rs:72-146`): SubQ (`SUBQ_API_KEY`, `https://api.subq.ai/v1`),
  Prime Inference (`PRIME_API_KEY`, `https://api.pinference.ai/api/v1`), OpenAI
  (`OPENAI_API_KEY`), Anthropic (`ANTHROPIC_API_KEY`), OpenRouter (`OPENROUTER_API_KEY`) and a
  custom OpenAI-compatible endpoint (`PRIME_DESKTOP_CUSTOM_API_KEY`).
- Keys: `Secret` (redacted `Debug`, wiped on drop, `src/secret.rs:15-70`); Windows Credential
  Manager generic credentials named `Prime Agent Desktop/<provider>` (`src/secret.rs:96-160`,
  `keyring` with `windows-native` in `Cargo.toml`).
- `providers.json` in `%LOCALAPPDATA%\Prime Agent Desktop` (`src/providers.rs:183-282`).
- `models.json` merge for SubQ and custom only, entries the app owns, JSONC backup
  (`src/providers.rs:329-569`); SubQ entry with `subq-savant-latest` and `subq-savant-1.4`,
  thinking map `low/high/max` (`src/providers.rs:359-399`, explained in `docs/providers.md`).
- Keys reach the child as env vars only (`src/providers.rs:571-576`, `src/agent.rs:216-218`;
  test `provider_keys_ride_the_child_env_not_its_arguments`, `src/agent.rs:587-601`).
- Test connection via `curl.exe` with a stdin config so keys never hit a command line
  (`src/provider_test.rs:88-320`).
- Model list: ids only, capped at 400 (`src/providers.rs:211`, `284`). A by-category catalog is
  being written in the local `m7/minimax-parity` tree (`model_catalog.rs`, not pushed).

**Prime Agent today.** Reads built-in keys from fixed env vars; custom providers from
`<agentDir>/models.json` (`pa-core/src/models/custom.rs`); `apiKey` may name an env var. ACP
`model` option lists every model the session can authenticate.

**Backend work.**

1. Move providers, keys and the probe into `pad-core::providers` unchanged; add a `KeyStore` trait
   implementation for tests (already `MemoryStore`, `src/secret.rs:161`).
2. **Real model listing by category.** One `list_models(provider)` per provider that calls the
   provider's own endpoint and never adds a model the endpoint did not return:

   | Provider | Request | Category source |
   | -------------- | ---------------------------------------------- | ---------------------------------------- |
   | SubQ | `GET https://api.subq.ai/v1/models` (public; any key) | ids; `subq-savant-*` = chat+reasoning; `subq-snap-*` listed but marked "not usable by Prime Agent" (Decisions API) |
   | OpenAI | `GET https://api.openai.com/v1/models` | ids only: category from the name, flagged `source: name` |
   | Anthropic | `GET https://api.anthropic.com/v1/models?limit=100` (`x-api-key`, `anthropic-version: 2023-06-01`), follow `has_more`/`last_id` | all chat; `display_name` used as name |
   | OpenRouter | `GET https://openrouter.ai/api/v1/models` | `architecture.input_modalities`/`output_modalities`, `supported_parameters` contains `reasoning` |
   | Prime Inference | `GET https://api.pinference.ai/api/v1/models` | `type`/capabilities when present, else name |
   | Custom | `GET {base}/models` | `type`/capabilities when present, else name |

   Categories: `chat, reasoning, vision, code, embedding, image, audio, video, moderation, other`.
   Enabled-by-default: chat, reasoning, vision, code. The user's on/off choices persist in
   `providers.json`. Only enabled models are written to `models.json` for SubQ/custom.
3. Keep SubQ specifics: `subq-savant-latest` is the probe model; `temperature` omitted;
   `max_tokens` field; reasoning `low|high|max`; a `403 model_not_allowed` means "Savant not
   enabled for this organisation", not a bad key.
4. Never put a key into `models.json`: the `apiKey` value is always the variable name.

**Contracts.**

```rust
pub struct CatalogModel { pub id: String, pub name: String, pub category: Category,
                          pub source: CategorySource /* Api | Name */, pub context: Option<u64>,
                          pub enabled: bool }
pub struct ProviderCatalog { pub provider: String, pub fetched_at: SystemTime,
                             pub models: Vec<CatalogModel>, pub error: Option<String> }
pub fn list_models(spec: &ProviderSpec, base_url: &str, key: Option<&Secret>) -> ProviderCatalog;
```

```json
// providers.json (non-secret)
{"providers":{"openrouter":{"models":["anthropic/claude-sonnet-4"],
  "enabled":{"openai/text-embedding-3-small":false}}},
 "default_model":{"provider":"subq","model":"subq-savant-latest"},
 "managed":["subq"]}
```

**Acceptance tests.** All offline against recorded bodies in `tests/fixtures/models/*.json`:
`openrouter_categories_from_modalities`, `anthropic_pagination_followed`,
`subq_snap_marked_unusable`, `name_guess_is_flagged`, `disabled_models_not_written_to_models_json`,
`models_json_never_contains_a_key` (scan output for every stored secret),
`credential_manager_round_trip` (Windows only: write, read, delete a test target
`Prime Agent Desktop/ci-test`).

## 3.4 Subagents and swarm

**Current state.** `src/subagents.rs` (GPUI-free) parses `_meta["ai.primeintellect.prime-agent"]`
rows (`Row::parse`, lines 43-58), agent messages (61-79) and quiescence, keeps a roster (237-355)
and derives spawn site and task from the parent cell's `rawInput.code` (`spawn_calls`, 403-575).
Tested on `tests/fixtures/acp/subagents-{run,load,live}.jsonl`. Elapsed time is measured on the app
clock only for children first seen running live (`docs/subagents.md`).

**Prime Agent today.** Subagents are RLM children (`rlm.spawn(prompt, name=, model=)`); status rows
on each status change; `agentMessage` from parent to child; `quiescence.outstandingSubagents`.
Missing: label/task, duration, depth, tool count, tokens, the child's own stream (F2). Daemon
commands exist for `cancel_rlm_child`, `delete_rlm_subagent`, `get_rlm_children`,
`set_rlm_max_depth` (`pa-daemon/src/protocol.rs`) but none is on ACP.

**Backend work.**

1. Move the reducer to `pad-core::session::subagents` as is.
2. Accept the U2 fields when present (label, durationMs, parentId, depth, toolUseCount,
   progressNote, tokenCount) and prefer them over app-derived values; keep the derivation only as
   a fallback and label it "from the spawning cell".
3. "Swarm" view = the same roster grouped by `parentId` once U2 provides it; until then a flat list
   (no invented tree).
4. Stop a child: wire to U3 (`_session/subagent_cancel`) when advertised; hide the control otherwise.
5. Child transcript: when U2's child `tool_call`s with `_meta.subagentId` arrive, route them into a
   per-child trail. Never show the parent's own tools as the child's.

**Contracts.**

```rust
pub struct Subagent { pub id: String, pub session_name: Option<String>, pub status: Phase,
    pub model: Option<String>, pub label: Option<String>, pub label_source: LabelSource /* Engine | SpawnCell */,
    pub parent_id: Option<String>, pub depth: Option<u32>, pub tool_count: Option<u64>,
    pub tokens: Option<u64>, pub engine_duration_ms: Option<u64>, pub observed_elapsed_ms: Option<u64>,
    pub error: Option<String>, pub trail: Vec<Entry> }
```

**Acceptance tests.** Existing fixture tests keep passing after the move; new
`u2_fields_override_derivation` (fixture with `label`/`durationMs`), `no_tree_without_parent_id`,
`stop_hidden_without_capability`, `replayed_child_has_no_elapsed`.

## 3.5 Steering and side chat

**Current state.** None. A message typed while a turn runs is dropped (`src/agent.rs:327`).

**Prime Agent today.** Steering: `_session/steering {sessionId, prompt:[{type:"text",text}],
messageId}`, admitted only while the turn is busy (and not cancelled), deduplicated by `messageId`,
conflicting text for the same id rejected (`daemon.rs:1632-1712`, test at `2635-2725`). Side chat: the daemon can
`start_side_question`/`abort_side_question` and streams a side answer with no effect on the main
transcript (`pa-core/src/session_engine/side_question.rs`), but ACP has no method for it (F4).

**Backend work.**

1. `SessionHandle::steer(message_id, text)`: generate a UUID `messageId` and send
   `_session/steering` with `_meta.steering.idleBehavior: "promptRequired"`. The receipt is
   `{"outcome":"injected"}` (delivered into the running turn) or
   `{"outcome":"promptRequired","reason":"noRunningTurn"}` (the turn ended first): then send the
   same text as a normal `session/prompt`. Retries reuse the same id; the same id with different
   text is `-32602` (`daemon.rs:1665-1711`).
2. Steering is text only (the extension rejects non-text blocks): attachments in a steer are
   refused before sending with a clear message.
3. Side chat: implement against U4 when `initialize._meta` advertises `sideQuestion.supported`.
   Until then the UI hides side chat. Do **not** emulate it with a second hidden session.

**Contracts.**

```json
{"jsonrpc":"2.0","id":12,"method":"_session/steering",
 "params":{"sessionId":"acp-1","messageId":"6f1c...","prompt":[{"type":"text","text":"use pytest, not unittest"}]}}
```

**Acceptance tests.** `steer_while_busy_is_accepted`, `steer_when_idle_falls_back_to_prompt`,
`steer_retry_reuses_message_id`, `steer_with_image_refused_locally`,
`side_chat_hidden_without_capability`.

## 3.6 Files

**Current state.** The Files tab (`TabKind::Files`, `src/pane_tabs.rs:28-29`) lists the workspace
from the mention index (`src/mention.rs:67-160`: `git ls-files` so `.gitignore` applies, else a
walk honouring `.gitignore`, capped at 50,000 entries and a 4 s budget, skipping `.git`,
`node_modules`, `target`, `.venv`). Indexes are cached per root and rebuilt when stale
(`src/shell.rs:1500-1510`). Clicking a file mentions it in the composer. Mentions are sent as
embedded `resource` blocks up to 256 KB each and 1 MB per prompt (`src/mention.rs:34-38`).

**Prime Agent today.** Nothing file-related is exposed to the client beyond `locations[]` on tool
calls. The agent reads and writes files itself (section 2.2: no `fs/*` client calls).

**Backend work.**

1. `pad-core::workspace::files`: the index (moved), plus a file watcher (`notify` crate,
   `ReadDirectoryChangesW`) that applies create/delete/rename incrementally and debounces 200 ms.
2. "Touched by the agent": every `ToolLocation.path` seen in the session, with the last tool kind
   (read/edit/delete/move), so the tab can badge files the agent read or changed. Source: tool
   frames only.
3. Preview: read-only UTF-8 text up to 1 MB with a binary check (NUL in the first 8 KB); images by
   extension; anything else shows size and "Open externally" (`ShellExecuteW`).
4. All paths are canonicalised and must stay under the workspace root (reject `..` and symlink
   escapes) before any read.

**Contracts.**

```rust
pub struct FileEntry { pub rel_path: String, pub is_dir: bool, pub size: Option<u64>,
                       pub agent_touch: Option<ToolKind> }
pub enum FileEvent { Added(String), Removed(String), Renamed { from: String, to: String }, Reindexed }
pub enum Preview { Text { text: String, truncated: bool }, Image { path: PathBuf }, Binary { size: u64 } }
```

**Acceptance tests.** `index_respects_gitignore` (temp git repo), `watcher_sees_create_and_rename`
(Windows temp dir, 2 s budget), `preview_rejects_path_escape`, `binary_detection`,
`agent_touch_from_tool_locations`.

## 3.7 Terminal

**Current state.** Listed but not available (`TabKind::Terminal`, `src/pane_tabs.rs:94-101`
returns false for it; "the pane never shows a stand-in terminal").

**Prime Agent today.** The agent runs commands inside its worker (`bash`, Python cells). It does not
use ACP `terminal/*`. The daemon has persistent shells and kernel bash listing/tailing
(`list_persistent_shells`, `tail_persistent_shell`, `list_kernel_bash`, `tail_kernel_bash` in
`pa-daemon/src/protocol.rs`) that ACP does not expose.

**Backend work.**

1. A **user terminal**: ConPTY through `portable-pty`, one per tab, starting in the session's
   workspace with the user's default shell (`%COMSPEC%`, or `pwsh.exe` when present; a setting).
   Output to the UI as raw bytes; a VT parser (`vte`/`alacritty_terminal`) lives in the UI layer or
   a `pad-core::terminal::screen` model. Resize, kill on tab close, kill all on exit.
2. The user terminal never gets provider keys in its environment.
3. **Agent command output** stays in tool rows (execute kind). Mirroring the agent's own shells into
   the Terminal tab requires U6 (persistent shell tail over ACP); until then the tab is for the
   user only and says so.
4. Optional later: implement ACP client `terminal/*` if Prime Agent ever advertises it.

**Contracts.**

```rust
pub struct TerminalId(u32);
pub fn spawn(cwd: &Path, shell: ShellChoice, size: PtySize) -> io::Result<(TerminalId, Receiver<Vec<u8>>)>;
pub fn write(id: TerminalId, bytes: &[u8]) -> io::Result<()>;
pub fn resize(id: TerminalId, size: PtySize) -> io::Result<()>;
pub fn kill(id: TerminalId);
```

**Acceptance tests (Windows only).** `conpty_echo` (spawn `cmd.exe /c echo hi`, read `hi`),
`resize_does_not_panic`, `kill_reaps_child` (process gone within 2 s), `env_has_no_provider_keys`.

## 3.8 Review and Undo (diffs)

**Current state.** The Review tab reads Git status (staged, unstaged, untracked) and per-file
diffs with `git.exe` (`src/workspace.rs:92-260`, diffs capped at 96 KB, `DIFF_LIMIT` line 16;
`git_executable` line 185). It refreshes when the tab is visible (`src/shell.rs:966-980`). No
undo.

**Prime Agent today.** Edits arrive as `edit`-kind tool calls with `locations`; Python-cell changes
only as `diffCount` (F3). No ACP `diff` content. The daemon has `restore_actions` /
`restore_next_turn` and session tree navigation internally, none on ACP.

**Backend work.**

1. Per-turn change sets from the app's own checkpoints (section 3.15): at turn start snapshot, at
   turn end snapshot, diff the two. This attributes changes to a turn without trusting the agent's
   report and covers Python-cell edits.
2. **Undo a turn** = restore the files changed between the two snapshots to their pre-turn
   content, only if each file still matches its post-turn content; otherwise list conflicts and
   change nothing. Undo is itself recorded so it can be redone.
3. Per-file and per-hunk revert in the working tree (`git apply -R` of the selected hunk on a temp
   patch, or a pure-Rust patch apply), with the same "still matches" check.
4. Keep the Git working-tree view as is for repositories; for non-Git folders, use checkpoints only.

**Contracts.**

```rust
pub struct TurnChanges { pub turn: u32, pub before: CheckpointId, pub after: CheckpointId,
                         pub files: Vec<FileChange> }
pub struct FileChange { pub path: String, pub status: ChangeKind /* Added|Modified|Deleted|Renamed */,
                        pub additions: u32, pub deletions: u32, pub binary: bool }
pub enum UndoResult { Applied { files: Vec<String> }, Conflicts { files: Vec<String> } }
```

**Acceptance tests.** `turn_changes_include_python_cell_edits` (fake engine turn that writes a file
outside any tool frame), `undo_restores_pre_turn_bytes`, `undo_refuses_on_later_user_edit`,
`hunk_revert_round_trip`, `non_git_folder_supported`, CRLF preserved byte for byte.

## 3.9 Browser tabs

**Current state.** Listed, not available (`TabKind::Browser`, `src/pane_tabs.rs:32`, `94-101`).

**Prime Agent today.** Web access happens inside the worker (`fetch`, web search settings
`web_search_provider` in `pa-core/src/settings/types.rs`). Tool frames carry the URL in
`rawInput`; no browser control is exposed.

**Backend work.** Decide first (open decision D4). The pure-Rust-friendly default:

1. v1 "Browser" = the list of URLs the agent fetched this session (from `fetch`/web tool
   `rawInput.url` and `locations`), each opening in the user's default browser
   (`ShellExecuteW`), plus a user address bar that also opens externally. No embedded engine.
2. Embedded pages (v2) would need WebView2 through `wry`/`webview2-com`. That pulls a system
   component (Edge WebView2 runtime) and a non-GPUI child window; only with Khubaib's approval.

**Contracts.** `pub struct VisitedUrl { pub url: Url, pub first_seen_turn: u32, pub tool_call_id: String }`.

**Acceptance tests.** `urls_collected_from_fetch_tools`, `non_http_urls_ignored` (`file:`,
`javascript:`), `open_external_uses_shell_execute` (mocked opener).

## 3.10 Skills

**Current state.** None in the app.

**Prime Agent today.** Skills follow the Agent Skills layout: a folder with `SKILL.md`
(frontmatter `name` <= 64 chars, `description` <= 1024 chars; `pa-core/src/skills/mod.rs:13-16`),
optionally a Python package (`pyproject.toml`). Discovery: `<agentDir>/skills/`,
`<cwd>/.prime/agent/skills/`, packages, and the `skills` list in `settings.json`
(`pa-core/src/resources/mod.rs` tests at 443-620); bundled skills controlled by
`enable_builtin_skills` / `bundled_skills`. Prompt templates live in `prompts/`. Skill state is
read when a session starts (`reload` is a daemon command, not on ACP).

**Backend work.**

1. A skills store that lists global and project skills by scanning those folders with the same
   rules (`SKILL.md` root stops recursion; `.gitignore`-style ignores), parses frontmatter, and
   reports the same validation errors the engine would (name/description length, name must match
   folder).
2. Create, edit, enable/disable (via the `skills` list or moving into a `disabled/` folder:
   decision D6), import from a folder or Git URL (clone into `<agentDir>/skills/<name>`).
3. Changes apply to **new** sessions; the UI says so. Hot reload needs U7.

**Contracts.**

```rust
pub struct SkillInfo { pub name: String, pub description: String, pub scope: Scope /* Global|Project */,
    pub path: PathBuf, pub python: bool, pub enabled: bool, pub diagnostics: Vec<String> }
```

**Acceptance tests.** `discovers_global_and_project_skills`, `frontmatter_limits_match_engine`,
`name_mismatch_reported`, `create_skill_writes_valid_skill_md`, `import_rejects_path_escape`.

## 3.11 MCP servers and plugins manager (with plan limits)

**Current state.** `session/new` always sends `"mcpServers": []` (`src/agent.rs:414-415`). Brand
art for MCP exists (`src/brands.rs:52-63`); nothing else.

**Prime Agent today.** ACP accepts MCP servers per session: HTTP (`mcpCapabilities.http: true`) and
stdio, resolved in `daemon.rs:1308`, `1574-1585` and `acp/mcp.rs:112-280`, and pushes changes with the internal
`replace_acp_mcp_servers` command. Globally configured servers live in `settings.json`
`mcp_servers` with catalog sources (`mcp_catalog_sources`) and OAuth/static-token connection
records (`pa-core/src/mcp/`, daemon `get_mcp_connections`, `set_mcp_static_token`,
`remove_mcp_connection`). Packages (`packages`) are installed by the engine's package manager
(`pa-core/src/packages/`: git and npm sources).

**Backend work.**

1. Registry in `%LOCALAPPDATA%\Prime Agent Desktop\mcp.json` (non-secret): name, URL, transport
   (`http` or `stdio`), enabled, scope (all sessions or one workspace).
   Tokens go to Credential Manager as `Prime Agent Desktop/mcp/<name>` and are sent only in the
   `headers` of the `mcpServers` entry at `session/new`/`session/load`.
2. Read-only view of the engine's own `settings.json` `mcp_servers` so the user sees both, labelled
   "configured in Prime Agent".
3. stdio servers: the adapter also accepts stdio entries `{name, command, args, env}` and runs
   them with the session `cwd` (`acp/mcp.rs:140-266`); `sse` and `acp` transports are rejected
   with "uses unsupported ... transport", which fails `session/new`. So the registry offers HTTP
   and stdio only, validates before sending, and passes stdio secrets through `env` read from
   Credential Manager at spawn time.
4. Health check: `initialize` + `tools/list` against the server from the app (HTTP, 10 s), showing
   tool count; this is the app's own measurement.
5. **Plan limits (numbers undecided).** A `Limits` provider with no hard-coded numbers:
   `max_enabled_mcp_servers`, `max_enabled_plugins`, `max_skills` as `Option<u32>` (None =
   unlimited), loaded from a signed or bundled `limits.json` by plan (decision D2). Enforcement is
   in the backend (enable call returns `LimitReached { limit, current }`), never only in the UI.
   Until numbers exist, ship with all `None` and the tests use injected limits.

**Contracts.**

```json
// session/new params with app-managed servers
{"cwd":"C:\\work\\repo","mcpServers":[
  {"type":"http","name":"github","url":"https://api.githubcopilot.com/mcp/",
   "headers":[{"name":"Authorization","value":"Bearer <from Credential Manager>"}]}]}
```

```rust
pub struct McpServer { pub name: String, pub url: Url, pub enabled: bool, pub scope: McpScope,
                       pub has_token: bool, pub last_check: Option<McpHealth> }
pub struct Limits { pub plan: String, pub max_enabled_mcp_servers: Option<u32>,
                    pub max_enabled_plugins: Option<u32>, pub max_skills: Option<u32> }
pub enum EnableError { LimitReached { limit: u32, current: u32 }, Invalid(String) }
```

**Acceptance tests.** `session_new_carries_enabled_servers_only`,
`token_only_in_headers_never_on_disk` (scan `%LOCALAPPDATA%` tree), `limit_enforced_in_backend`
(injected limit 2, third enable fails), `no_limits_means_unlimited`, `sse_rejected_before_session_new`,
`health_check_against_local_mock_server`.

## 3.12 Hooks

**Current state.** None.

**Prime Agent today.** There is no user hook system in Prime Agent at `3b8f40e`: no `hooks` key in
`settings.json` (`pa-core/src/settings/types.rs`), and `grep -rn '"hooks"'` finds only provider
stream hooks in `pa-ai`. Because the engine never asks for permission (F1), the app cannot run a
blocking "before tool" hook today.

**Backend work.**

1. App-side, **observing** hooks only: run a user command on `turn_ended`, `turn_failed`,
   `tool_completed` (by kind), `subagent_finished`, `session_opened`. The command gets a JSON
   payload on stdin built from the real frames (never secrets), runs with a 60 s timeout, no shell
   by default (`program` + `args`), in the workspace, with its output captured to the hook log.
2. Blocking hooks (`before_tool` that can deny) are specified but disabled until U1 lands: the hook
   decides the permission answer (`allow_once`/`reject_once`) and the UI shows which hook decided.
3. Hooks are stored per scope (global, workspace) in `hooks.json`; a workspace hook needs a
   one-time trust confirmation per workspace (it runs code from a cloned repo).

**Contracts.**

```json
// %LOCALAPPDATA%\Prime Agent Desktop\hooks.json
{"hooks":[{"id":"notify-done","event":"turn_ended","program":"pwsh.exe",
  "args":["-NoProfile","-File","C:\\Users\\me\\hooks\\done.ps1"],"timeoutMs":60000,"enabled":true}]}
// stdin payload
{"event":"turn_ended","sessionId":"acp-1","cwd":"C:\\work\\repo","stopReason":"end_turn",
 "turn":4,"changedFiles":["src/lib.rs"]}
```

**Acceptance tests.** `hook_runs_on_turn_end_with_payload`, `hook_timeout_kills_process`,
`workspace_hook_requires_trust`, `payload_contains_no_secret` (scan against stored keys),
`blocking_hook_inactive_without_permission_capability`.

## 3.13 Agents editor

**Current state.** None.

**Prime Agent today.** "Agent" instructions come from context files: the global
`<agentDir>/AGENTS.md` first, then the ancestor chain of the workspace, root-most first, each folder
taking the first of `AGENTS.md`, `AGENTS.MD`, `CLAUDE.md`, `CLAUDE.MD`
(`pa-core/src/resources/mod.rs:15-60`). `SYSTEM.md` in `<agentDir>` or `<cwd>/.prime/agent/`
replaces or appends the system prompt (`pa-core/src/prompts/system_prompt.rs:84`, tests in
`resources/mod.rs:380-390`). Prime Agent has no named agent profiles; subagents take a prompt and
an optional `model` in `rlm.spawn`. The harness also keeps `subagent` refinement entries
(`pa-core/src/refinement/mod.rs:10`).

**Backend work.**

1. Resolve and list exactly the files the engine will load for a workspace, in the engine's order,
   with which one wins in each folder, so the editor never edits a file the engine ignores.
2. Edit with atomic write (`write_atomic`, `src/providers.rs:300`) and an on-disk backup of the
   previous version; show "applies to new sessions".
3. Read-only listing of harness `subagent` entries (format owned by Prime Agent; do not write them
   until Prime Agent documents the format, decision D7).

**Contracts.** `pub struct ContextFileInfo { pub path: PathBuf, pub scope: Scope, pub kind:
ContextKind /* Agents | Claude | System */, pub active: bool, pub shadowed_by: Option<PathBuf> }`.

**Acceptance tests.** `resolution_order_matches_engine` (fixture tree with AGENTS.md and
CLAUDE.md in the same folder: AGENTS.md wins), `global_first_then_root_to_leaf`,
`edit_is_atomic_with_backup`.

## 3.14 Memory

**Current state.** None.

**Prime Agent today.** Memory is part of the continual "harness": refinement entries of kinds
`prompt, memory, skill, subagent, factory` stored under `<agentDir>/harness` (global) and a local
harness dir, with `refinement_history.jsonl` (`pa-core/src/refinement/mod.rs:9-40`). Entries are
created by refinement runs (`auto_refine`, `harness_refinements` settings; daemon `refine`
command). None of this is on ACP.

**Backend work.**

1. A read-only Memory page from the harness files: list `memory` entries (title, content, scope,
   updated), and the refinement history.
2. Delete/edit only after decision D7 (the harness format is Prime Agent's; writing it from the app
   risks corrupting state). Prefer upstream U8 (`_harness/list|update|delete` over ACP).
3. Toggle `auto_refine.enabled` through the settings store (section 3.16), which is a safe key.

**Contracts.** `pub struct MemoryEntry { pub id: String, pub title: String, pub content: String,
pub scope: Scope, pub updated_at: Option<SystemTime> }`.

**Acceptance tests.** `reads_memory_entries_from_fixture_harness`, `unknown_kinds_ignored`,
`no_write_without_capability`.

## 3.15 Checkpoints

**Current state.** None.

**Prime Agent today.** The session tree, `fork`, `navigate_tree`, `restore_actions` and
`restore_next_turn` exist as daemon commands (`pa-daemon/src/protocol.rs`), not on ACP. They
restore conversation state, not the user's files.

**Backend work.** A shadow Git store owned by the app, independent of the user's repository:

1. Location: `%LOCALAPPDATA%\Prime Agent Desktop\checkpoints\<workspace-hash>.git` (bare), with
   `core.worktree` pointed at the workspace only for the duration of a command, and the workspace's
   `.gitignore` plus the always-skip list from `src/mention.rs:40` applied. Never touches the user's
   `.git`, index or stash.
2. Snapshot at turn start and turn end (and before an Undo). A snapshot is a commit of the full
   tree; unchanged files cost nothing. Large files (> 10 MB) are recorded as skipped.
3. Restore a checkpoint: preview the file list, then write files back with the same "still
   matches" rule as Undo. Restoring files does not rewind the conversation; rewinding the
   conversation needs U5.
4. Retention: keep the last 50 turns per workspace or 2 GB, whichever first; prune with `git gc`.
5. Implementation: shell out to `git.exe` (already required by Review) or `gix`; decision D5.

**Contracts.**

```rust
pub struct Checkpoint { pub id: CheckpointId /* commit sha */, pub session_id: String,
    pub turn: u32, pub phase: Phase /* TurnStart | TurnEnd | BeforeUndo */, pub at: SystemTime,
    pub skipped: Vec<String> }
pub fn snapshot(ws: &Path, label: CheckpointLabel) -> io::Result<Checkpoint>;
pub fn diff(a: &CheckpointId, b: &CheckpointId) -> io::Result<Vec<FileChange>>;
pub fn restore(ws: &Path, to: &CheckpointId, only: Option<&[String]>) -> io::Result<UndoResult>;
```

**Acceptance tests.** `snapshot_ignores_gitignored`, `user_repo_untouched` (compare `.git`
before/after), `restore_round_trip_binary_and_crlf`, `large_file_skipped_and_reported`,
`retention_prunes_oldest`, `works_in_non_git_folder`, `paths_with_unicode_and_spaces`.

## 3.16 Self-editing settings through the app MCP server

Goal: the user can ask the agent "make the sidebar narrower" or "use SubQ by default" and the
agent changes the app's settings itself, safely.

**Current state.** Settings has one page, Providers (`src/settings.rs:47-49`). App preferences are
scattered: theme, pane pins (`src/pane_tabs.rs:202-270`), providers.json. No settings schema, no
undo, no MCP server.

**Prime Agent today.** Accepts per-session HTTP MCP servers in `session/new`/`session/load`
(section 3.11). That is the whole integration surface needed: the app runs its own MCP server and
passes it to every session.

**Backend work.**

1. **Settings store** (`pad-core::settings`): one typed schema, one file
   `%LOCALAPPDATA%\Prime Agent Desktop\settings.json`, atomic writes, change notifications to the
   UI, and an append-only **undo log** (`settings-undo.jsonl`: `{seq, at, key, before, after,
   actor: "user"|"agent", sessionId?}`). Migrate theme and pane pins into it.
2. Every key has a **sensitivity class** in the schema:
   - `safe`: applied immediately, recorded in the undo log, shown as a toast with **Undo**
     (theme, density, sidebar width, reduced motion, default pane tab, default thinking level,
     auto-refine on/off, notification preferences).
   - `sensitive`: queued as a pending change and applied only after the user approves it in the
     app (default model/provider, enabled MCP servers and plugins, hooks, terminal shell, engine
     path, anything that runs code or sends data elsewhere).
   - `forbidden`: never readable or writable through MCP: **API keys and every Credential Manager
     entry**, MCP tokens, the app MCP server's own token, crash-report upload, limits.
3. **App MCP server** (`pad-core::app_mcp`): MCP over Streamable HTTP on `127.0.0.1` with a random
   port, a random 256-bit bearer token per app run, `Origin`/`Host` checks against DNS rebinding,
   and no listener on other interfaces. It is added to each session's `mcpServers` as
   `{"type":"http","name":"prime-desktop","url":"http://127.0.0.1:<port>/mcp","headers":[{"name":"Authorization","value":"Bearer <token>"}]}`.
   The token is held in memory only.
4. Tools (JSON Schema inputs, structured results):
   - `settings_list` -> keys with type, current value, class (forbidden keys omitted).
   - `settings_get {key}`.
   - `settings_set {key, value, reason}` -> `{"status":"applied","undoId":17}` for safe keys,
     `{"status":"pending_approval","requestId":"r-3"}` for sensitive keys,
     `{"status":"refused","reason":"forbidden key"}` for forbidden ones.
   - `settings_undo {undoId}` (agent may undo only its own changes).
5. Every tool call is attributed to the calling session (token + session id header the app adds
   per session), rate-limited (10 writes/minute), and appears in the transcript as the normal ACP
   tool call Prime Agent already reports. The app adds nothing to the transcript itself.

**Contracts.**

```rust
pub enum Sensitivity { Safe, Sensitive, Forbidden }
pub struct SettingDef { pub key: &'static str, pub ty: SettingType, pub default: Value, pub class: Sensitivity }
pub enum SetOutcome { Applied { undo_id: u64 }, PendingApproval { request_id: String }, Refused { reason: String } }
pub struct PendingChange { pub request_id: String, pub key: String, pub before: Value, pub after: Value,
                           pub reason: String, pub session_id: String }
```

**Acceptance tests.** `safe_key_applies_and_undoes`, `sensitive_key_waits_for_approval`,
`forbidden_key_refused_and_not_listed`, `api_keys_unreachable` (call every tool with every
Credential Manager target name; assert no secret byte in any response),
`server_binds_loopback_only`, `wrong_token_401`, `bad_origin_403`, `rate_limit_enforced`,
`undo_log_survives_restart`.

## 3.17 First-run engine discovery and bundling Prime Agent

**Current state.** `main` (`src/agent.rs:183-199`) tries `PRIME_AGENT_PATH`, a sibling
`prime-agent.exe`, then the bare name: it misses the official install (F6). `ci/release-v1`
(`src/agent.rs:195-283` there) adds: the bundled engine in `prime-agent\` beside the app, the
installer prefix `%PRIME_AGENT_RUST_PREFIX%` or `%USERPROFILE%\.local` `\share\prime-agent\prime-agent.exe`,
`prime-agent.exe` on absolute PATH entries, and the bundled `uv\` appended to the child's PATH when
the user has no uv (F8), with unit tests (`executable_lookup_prefers_the_bundled_engine`, line 712).

**Prime Agent today.** Installer: `irm https://app.primeintellect.ai/prime-agent/install.ps1 | iex`,
SHA-256 verified tarball from the channel manifest, payload in `share\prime-agent\`, launchers in
`bin\` (F6), uv into `%USERPROFILE%\.local\bin`. `--mode acp` starts the daemon if needed.

**Backend work.**

1. Land the `ci/release-v1` discovery as P0 (separately from the release workflow), in
   `pad-core::engine::discovery`, and also read the `.cmd` launcher as a last resort: parse its
   `"%~dp0..\share\prime-agent\prime-agent.exe"` line to find a relocated prefix.
2. Report **which** engine was chosen and its version (`agentInfo.version` from `initialize`) in
   Settings > Engine; allow an explicit path override stored as a `sensitive` setting.
3. Set `PRIME_AGENT_CODING_AGENT_DIR` on the child to the folder `providers::agent_dir()` resolves
   (F7), so the app and engine always use the same `models.json`.
4. First run: if nothing is found, offer (a) use the bundled engine (release builds always have
   it), or (b) "Install Prime Agent" which downloads Prime Intellect's `install.ps1` to a temp file,
   shows its URL and SHA-256, and runs it with `pwsh -NoProfile -ExecutionPolicy Bypass -File` only
   after the user clicks Install. Never pipe a download straight into `iex`.
5. Version policy: bundled wins over a user install (tested version); a "Prefer my installed Prime
   Agent" setting flips it (decision D3). Show a notice when the user's engine is older than the
   bundled one.
6. Daemon hygiene: the daemon outlives the ACP child. On uninstall the installer stops
   `prime-agent` processes started from the app folder (already in the `.iss`, line 71); the app
   never kills a daemon it did not start.

**Contracts.**

```rust
pub enum EngineSource { Override, Sibling, Bundled, Installer { prefix: PathBuf }, Path, Launcher }
pub struct EngineChoice { pub exe: PathBuf, pub source: EngineSource, pub version: Option<String>,
                          pub uv_on_path: bool }
pub fn discover(env: &EnvSnapshot, fs: &dyn FsProbe) -> Result<EngineChoice, DiscoveryError>;
```

**Acceptance tests.** Table-driven with a fake filesystem: each source alone, precedence of all
of them together, `.cmd`-only install found through the prefix, relocated prefix found through the
launcher, PATH entries that are relative are ignored, uv appended only when absent. On the Windows
runner: install Prime Agent with the official script into a temp prefix
(`PRIME_AGENT_RUST_PREFIX`), then `discover()` finds it and `initialize` answers (`scripts/acp-smoke.ps1`
pattern; network allowed in this one job only).

## 3.18 Release packaging

**Current state.** `windows.yml` builds, screenshots, tests and uploads a release exe per push
(`.github/workflows/windows.yml`). `ci/release-v1` adds `release.yml` (tag `vX.Y.Z` must equal
`Cargo.toml` version; Oxyn Pro required; release build; Inno Setup; `packaging/package.ps1`
downloads Prime Agent 0.10.7 win32-x64 and uv 0.13.12 at pinned SHA-256s into `prime-agent\` and
`uv\`; zip, `PrimeAgentDesktop-Setup-x64.exe` (per-user, `PrivilegesRequired=lowest`) and
`SHA256SUMS.txt`; two smokes: bundled engine answers `initialize`, app stays up 10 s; publish on
tag). Branch pushes to `ci/release-*` do dry runs only.

**Backend work.**

1. Merge the release workflow after P0 discovery lands (they share `src/agent.rs`).
2. Add the third smoke: start the app with `PRIME_DESKTOP_SMOKE=1`, which opens a temp workspace,
   runs `initialize` + `session/new` against the bundled engine with no provider, writes a JSON
   result and exits. No model call.
3. Code signing (Authenticode) for the exe and installer once a certificate exists (decision D1);
   until then, publish SHA256SUMS and say "unsigned" in the release notes.
4. Licences: ship `NOTICE.txt` with Prime Agent's `LICENSE` and `THIRD-PARTY-NOTICES.txt` and uv's
   licences (already checked by `package.ps1:59-60`). Oxyn Pro binaries are compiled in, its source
   is never shipped or committed.
5. Updates: v1 checks GitHub Releases `latest` on start (opt-out setting) and links to the
   download; no silent self-update.

**Acceptance tests.** The release workflow itself on `ci/release-*` pushes: package builds, all
three smokes pass, SHA256SUMS matches the files, the installer installs silently
(`/VERYSILENT /CURRENTUSER`) into a temp dir and uninstalls cleanly with no `prime-agent`
process left.

# 4. Proposed upstream Prime Agent changes

Each item is a small, additive change to `crates/pa-daemon/src/acp/` that keeps today's clients
working. Each is advertised in `initialize` `_meta["ai.primeintellect.prime-agent"].capabilities`
so the desktop can light features up only when present. The desktop must work without any of them.

| ID | Change | Unblocks |
| ----- | ----------------------------------------------------------------- | ------------------------------ |
| U1 | Send `session/request_permission` for mutating tools, governed by a `permission_mode` config option | Approvals (3.2), blocking hooks (3.12) |
| U2 | Fill the subagent row: `label`, `durationMs`, `parentId`, `depth`, `toolUseCount`, `progressNote`, `tokenCount`; periodic rows while running; child tool calls tagged with `subagentId` | Subagents and swarm (3.4) |
| U3 | `_session/subagent_cancel` over the existing `cancel_rlm_child` | Stop a child (3.4) |
| U4 | `_session/side_question` and `_session/side_question_abort` over `start_side_question` / `abort_side_question`, streamed answer | Side chat (3.5) |
| U5 | `_session/rewind` and `_session/fork` over `restore_actions` / `navigate_tree` / `fork` | Conversation rewind with checkpoints (3.15) |
| U6 | `_session/shells` list and tail over `list_persistent_shells` / `tail_persistent_shell` | Agent shells in Terminal (3.7) |
| U7 | `_session/reload` over the daemon `reload` command | Skills and settings without a new session (3.10) |
| U8 | `_harness/list`, `_harness/update`, `_harness/delete` | Memory editing (3.14), agents (3.13) |
| U9 | Python-cell file edits as ACP `diff` tool content instead of `_meta.diffCount` only | Review per tool call (3.2, 3.8) |
| U10 | Per-turn usage on the `session/prompt` result `_meta` (from `get_session_stats`) | Token and cost display (no estimates allowed today) |

## U1: permissions

```json
// initialize result, _meta["ai.primeintellect.prime-agent"]
{"capabilities":{"permissions":{"supported":true,"modes":["ask","auto_edits","auto"]}}}
// configOptions gains
{"id":"permission_mode","name":"Approvals","category":"permission_mode","type":"select",
 "currentValue":"auto","options":[{"value":"ask","name":"Ask before every change"},
 {"value":"auto_edits","name":"Ask before commands"},{"value":"auto","name":"Never ask"}]}
// agent -> client while a tool waits
{"jsonrpc":"2.0","id":"perm-41","method":"session/request_permission","params":{
 "sessionId":"acp-1",
 "toolCall":{"toolCallId":"t-9","title":"bash: cargo test","kind":"execute","status":"pending",
             "rawInput":{"command":"cargo test"}},
 "options":[{"optionId":"allow_once","name":"Allow","kind":"allow_once"},
            {"optionId":"allow_always","name":"Always allow cargo test","kind":"allow_always"},
            {"optionId":"reject_once","name":"Deny","kind":"reject_once"}]}}
```

Default stays `auto` so existing clients see no change. A `cancelled` outcome fails the tool with
"denied by user". Python cells count as `execute`.

## U2: subagent rows

```json
{"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{"subagents":[{
 "id":"c-2","sessionName":"tests","status":"running","model":"subq-savant-latest",
 "label":"run the failing tests and report","parentId":null,"depth":1,
 "durationMs":4200,"toolUseCount":3,"progressNote":"running pytest -x","tokenCount":18234}]}}}
// a child's own tool call, on the parent session's stream
{"sessionUpdate":"tool_call","toolCallId":"c-2/t-1","title":"bash: pytest -x","kind":"execute",
 "status":"in_progress","_meta":{"ai.primeintellect.prime-agent":{"subagentId":"c-2"}}}
```

`label` and `durationMs` already exist on the daemon event (`wire_events.rs:699-712` test); the
mapping at `wire_events.rs:292-325` only needs to copy them. Periodic rows: at most one per child
per 2 s while running, only when a field changed.

## U3, U4, U5, U6, U7, U8: extension requests

```json
{"method":"_session/subagent_cancel","params":{"sessionId":"acp-1","subagentId":"c-2"}}
  -> {"outcome":"cancelled"} | {"outcome":"notRunning"}

{"method":"_session/side_question","params":{"sessionId":"acp-1","questionId":"q-1",
  "prompt":[{"type":"text","text":"what does this regex match?"}]}}
  -> {"outcome":"started"}
  // streamed while it runs, never mixed into the main transcript
  {"sessionUpdate":"session_info_update","_meta":{"ai.primeintellect.prime-agent":{
    "sideQuestion":{"questionId":"q-1","delta":"It matches ...","done":false}}}}
{"method":"_session/side_question_abort","params":{"sessionId":"acp-1","questionId":"q-1"}}

{"method":"_session/rewind","params":{"sessionId":"acp-1","toUserMessageId":"m-17"}}
  -> {"outcome":"rewound","removedTurns":2}
{"method":"_session/fork","params":{"sessionId":"acp-1","atUserMessageId":"m-17"}}
  -> {"sessionId":"acp-9"}

{"method":"_session/shells","params":{"sessionId":"acp-1"}}
  -> {"shells":[{"id":"sh-1","command":"npm run dev","running":true}]}
{"method":"_session/shell_tail","params":{"sessionId":"acp-1","shellId":"sh-1","fromByte":0}}
  -> {"data":"...","nextByte":5120,"running":true}

{"method":"_session/reload","params":{"sessionId":"acp-1","what":["skills","settings","context"]}}
  -> {"outcome":"reloaded"}

{"method":"_harness/list","params":{"kind":"memory","scope":"global"}}
  -> {"entries":[{"id":"m1","kind":"memory","title":"Tactic","content":"Use tactic A","updatedAt":"..."}]}
{"method":"_harness/update","params":{"id":"m1","title":"Tactic","content":"Use tactic B"}}
{"method":"_harness/delete","params":{"id":"m1"}}
```

## U9: Python-cell diffs

Replace (or accompany) `diffCount` with standard content items on the cell's `tool_call_update`:
`{"type":"diff","path":"C:\\work\\repo\\src\\lib.rs","oldText":"...","newText":"..."}`, capped at
256 KB per item with `_meta.truncated: true` beyond it.

## U10: usage

```json
{"result":{"stopReason":"end_turn","_meta":{"ai.primeintellect.prime-agent":{"usage":{
  "inputTokens":51234,"outputTokens":2210,"cacheReadTokens":40000,"costUsd":0.0062,
  "model":["subq","subq-savant-latest"]}}}}}
```

# 5. Open decisions for Khubaib

| ID | Decision | Options | Recommendation |
| ----- | ---------------------- | -------------------------------------- | ----------------------------------- |
| D1 | Code signing | Buy an OV/EV certificate or Azure Trusted Signing; or ship unsigned with SHA256SUMS | Ship v1 unsigned, plan Trusted Signing before wider release (SmartScreen warnings otherwise). |
| D2 | Plan limits for MCP servers, plugins, skills | Numbers per plan, and where plans come from (bundled `limits.json`, signed remote file, account API) | Keep `None` everywhere until decided; the code path and tests exist either way. |
| D3 | Engine precedence | Bundled engine first (tested) vs the user's installed engine first (newer) | Bundled first, with a "Prefer my installed Prime Agent" setting. |
| D4 | Browser tab | v1 external links only, or embedded WebView2 via `wry` | v1 external; revisit after the core features. |
| D5 | Git for Review and checkpoints | Require Git for Windows (`git.exe`), bundle MinGit, or pure-Rust `gix` | `git.exe` when present plus `gix` fallback for checkpoints, so non-Git users still get Undo. |
| D6 | Disabling a skill | Edit Prime Agent's `skills` list in `settings.json`, or move the folder to `skills-disabled/` | Settings list, so Prime Agent stays the source of truth. |
| D7 | Writing Prime Agent's harness (memory, subagent entries) | Write files directly, or wait for U8 | Read-only until U8. |
| D8 | Upstream work | Who proposes U1-U10 to PrimeIntellect-ai, in what order | U1, U2, U9 first (they fix visible gaps), then U4. |
| D9 | Crash reports | Local only, or opt-in upload | Local only for v1 (keys are redacted, but logs contain paths). |
| D10 | Default user-terminal shell | `pwsh.exe` when installed, else `cmd.exe`; or always `cmd.exe` | `pwsh.exe` when installed. |

# 6. PR order

Every PR: one feature, its tests, green Windows CI, no UI redesign (UI work happens in parallel;
contracts in this document are the meeting point). Each PR description lists which contracts it
adds or changes.

| Order | PR | Contents | Depends on |
| ------- | -------------------- | ------------------------------------------------------------ | ------------- |
| P0-1 | `crates/pad-core` | Cargo workspace; move GPUI-free modules (section 1.1) with no behaviour change; `cargo test -p pad-core` in CI; app compiles against it. | none |
| P0-2 | Engine discovery fix | Port `ci/release-v1` discovery and bundled-uv PATH into `pad-core::engine`; launcher parsing; `PRIME_AGENT_CODING_AGENT_DIR` on the child; stderr ring buffer. | P0-1 |
| P0-3 | ACP client rewrite + fake engine | Typed `AcpEvent`/`SessionHandle`, request table, load replay, list, close-with-wait, full tool content, permission path kept; `crates/pad-fake-engine`; lifecycle and streaming tests (3.1, 3.2). | P0-1 |
| P1-1 | Steering | `_session/steering` with prompt fallback (3.5). | P0-3 |
| P1-2 | Session list merge | `session/list` + local store (3.1). | P0-3 |
| P1-3 | Model catalog by category | Provider list endpoints, categories, enable/disable, models.json writes (3.3). | P0-1 |
| P1-4 | Checkpoints | Shadow store, snapshots per turn (3.15). | P0-3 |
| P1-5 | Review + Undo | Turn change sets, undo, hunk revert (3.8). | P1-4 |
| P1-6 | Release workflow | Merge `release.yml`, packaging, third smoke (3.18). | P0-2 |
| P2-1 | Files | Watcher, agent-touched badges, previews (3.6). | P0-3 |
| P2-2 | Terminal | ConPTY user terminal (3.7). | P0-1 |
| P2-3 | Settings store + app MCP server | Schema, undo log, loopback MCP with safe/sensitive/forbidden (3.16). | P0-3 |
| P2-4 | MCP and plugins manager | Registry, health check, plan-limit mechanism (3.11). | P2-3 |
| P2-5 | Skills | Discovery, validation, create/import (3.10). | P0-1 |
| P2-6 | Agents editor | Context file resolution and editing (3.13). | P0-1 |
| P3-1 | Hooks | Observing hooks; blocking hooks behind U1 (3.12). | P0-3 |
| P3-2 | Memory | Read-only harness view (3.14). | P0-1 |
| P3-3 | Browser v1 | Visited URLs, external open (3.9). | P0-3 |
| P3-4 | Upstream adoption | U2 fields, U3 stop, U4 side chat, U9 diffs, U10 usage, each behind its capability. | upstream |

# 7. Test harness: the fake engine and Windows CI

`crates/pad-fake-engine` is a small test-only binary that speaks ACP over stdio from a script, so
every acceptance test runs on `windows-latest` without Prime Agent, network or keys.

```json
{"expect":{"method":"initialize"},"reply":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"embeddedContext":true},"sessionCapabilities":{"close":{},"list":{}}},"agentInfo":{"name":"prime-agent","title":"Prime Agent","version":"fake"},"_meta":{"steering":{"supported":true}}}}
{"expect":{"method":"session/new"},"reply":{"sessionId":"acp-1","configOptions":[]}}
{"expect":{"method":"session/prompt"},"hold":true}
{"notify":{"method":"session/update","params":{"sessionId":"acp-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello"}}}},"delayMs":20}
{"release":{"stopReason":"end_turn"}}
{"expect":{"method":"session/close"},"reply":{}}
```

Rules:

1. The binary is built only for tests (`[[bin]]` with `required-features = ["fake"]`, or as an
   integration-test helper) and tests point `PRIME_AGENT_PATH` at it.
2. `packaging/package.ps1` fails if any file named `*fake*` is staged; CI checks the zip listing.
3. Scripts live in `tests/fixtures/acp/`. Hand-written scripts must follow shapes in Prime Agent's
   source and say so in a header comment; recapture from a real `prime-agent --mode acp` run when
   Prime Agent is bumped (the bundled version is the reference).
4. A nightly (or manual) job runs the same lifecycle tests against the real bundled engine with no
   provider (handshake, new, list, close only) so drift is caught without spending tokens.

CI additions to `.github/workflows/windows.yml`, before the existing `Test` step:

```yaml
      - name: Backend tests
        run: cargo test --locked -p pad-core -p pad-fake-engine --all-features
      - name: Backend tests (Windows integrations)
        run: cargo test --locked -p pad-core --features windows-integration -- --test-threads=1
```

The Windows-integration feature covers Credential Manager, ConPTY, file watching and the
loopback MCP server; they run single-threaded and clean up their temp targets.

# 8. Definition of done for any backend PR

- Contracts used by the UI are unchanged, or changed in the same PR as their UI callers with a
  note in the PR description.
- Nothing shown about a run is synthesised (rule 1); new events cite the ACP frame they come from.
- No secret in files, logs, command lines, fixtures or MCP responses; a test proves it where the
  feature touches keys.
- `cargo build --locked`, `cargo test --locked` and the screenshot steps pass on `windows-latest`;
  free-set Oxyn build passes when the Pro token is absent (pull requests), Pro build passes on push.
- No Oxyn Pro source added anywhere in the repository.
