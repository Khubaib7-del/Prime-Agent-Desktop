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
| --- | --- | --- |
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
   it and this spec lists it as an upstream ask (section 5). Test fixtures may replay recorded or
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
   and no API keys (use the fake engine in section 8).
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
| --- | --- | --- |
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
| --- | --- | --- |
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
   | --- | --- | --- |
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
messageId}`, admitted only while the turn is busy, deduplicated by `messageId`, conflicting text
for the same id rejected (`daemon.rs:1632-1712`, test at `2635-2725`). Side chat: the daemon can
`start_side_question`/`abort_side_question` and streams a side answer with no effect on the main
transcript (`pa-core/src/session_engine/side_question.rs`), but ACP has no method for it (F4).

**Backend work.**

1. `SessionHandle::steer(message_id, text)`: generate a UUID `messageId`; on an "idle" answer
   (`_meta.steering.idleBehavior: "promptRequired"` in the test), send it as a normal
   `session/prompt` instead. Retries reuse the same id.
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
