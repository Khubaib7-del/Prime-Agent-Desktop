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
