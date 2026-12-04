# Subagents over ACP

What Prime Agent sends about its subagents over ACP, and what the Subagents pane shows from it.
Read from Prime Agent's source at `3b8f40e` (`crates/pa-daemon/src/acp/wire_events.rs`,
`acp/meta.rs`, `acp/daemon.rs`, `acp/producer.rs`, `rlm_children.rs`,
`rlm_children/run_state.rs`).

## What Prime Agent sends

Subagents are RLM children: the agent calls `rlm.spawn(prompt, *, name=…, model=…)` inside a
Python cell. ACP has no subagent concept, so everything rides prime-agent's namespaced `_meta`
on `session_info_update` (`_meta["ai.primeintellect.prime-agent"]`).

| Frame | When | Fields |
| --- | --- | --- |
| `session_info_update` with `subagents: [row]` | Each time a child's **status changes** (`rlm_child_update`; the daemon de-duplicates on status) | `id`, `status`, and when known `sessionName`, `model`, `error`. `tokenCount` and `depth` exist in the type but the daemon's mapping never fills them today. |
| the same, replayed | `session/load`: every live child once, with `promptTurnId: 0` | as above |
| `session_info_update` with `agentMessage` | The parent sends a message from a cell (`agent_message.send(…)`) | `toolCallId` (the parent's cell), `target` (session name or id), `deliveryStatus` (`delivered` / `queued`) |
| `session_info_update` with `quiescence` | Completion points of a turn; the prompt response waits until no child is running | `outstandingSubagents` (children `queued` or `running`) |
| `tool_call` | The parent's own Python cell | `title: "Python cell"`, `kind: "execute"`, `rawInput.code` (the code that calls `rlm.spawn`) |

Status values on the ACP stream: `running`, then `done`, `error` or `cancelled` (a deleted child
carries `error: "Deleted by parent orchestrator"`). The kernel roster elsewhere says `completed`;
the app treats both as done, and any unknown word is shown verbatim.

## What it does not send

The daemon keeps these internal; the pane shows nothing for them:

- A child's own tool calls, thoughts and answer text (they stream in the child's session, which
  ACP never exposes; `session/list` even hides subagent sessions).
- Its tool-call count and progress note (`toolUseCount`, `progressNote` on the daemon's live
  summary).
- Its label / task (`label` is in the daemon's snapshot but dropped by the ACP mapping), duration
  (`durationMs`, same) and depth.
- Its token count (the field is mapped but the snapshot doesn't carry it).
- Messages from a child back to the parent.

## What the pane derives, and how

Everything else on screen is something this client observed itself, never estimated:

- **Elapsed**: the time between the `running` row and the row that ended it, on this app's clock,
  only for a child first seen running while a prompt was in flight. A child that arrives through
  a `session/load` replay has no start the client saw, so it shows no time.
- **Spawned in / task**: when a child first appears running, the parent's in-flight tool calls are
  checked. A cell whose `rawInput.code` contains `rlm.spawn(…, name="<sessionName>")` is the
  spawn site, and the call's prompt is shown as the task when it is a plain string literal (a
  variable or f-string gives no task). Without a name match, the spawn site is recorded only when
  exactly one tool call was in flight. "Spawned in Python cell" scrolls the transcript to that
  cell, opens its group and marks it.
- **Trail**: one line per frame that mentioned the child (each status change, each message the
  parent sent it), with its offset from the first.

The reducer is `src/subagents.rs`; it has no GPUI dependency and is tested against the recorded
streams in `tests/fixtures/acp/` (`subagents-run.jsonl`: a full run with three children, a message
and every terminal status; `subagents-load.jsonl`: a `session/load` replay; `subagents-live.jsonl`:
the run cut mid-way, used for the CI screenshot through `PRIME_DESKTOP_REPLAY`). The fixtures are
handwritten to the exact frame shapes the daemon's mapping and producer emit (its own test
`rlm_child_update_maps_to_the_subagents_meta` and `producer.rs`'s correlation fields), not captured
from a live process; recapture them from `prime-agent --mode acp` when Prime Agent changes.

## Asks for Prime Agent

Small additions to `wire_events.rs`'s `rlm_child_update` mapping would let the pane show more
without guessing: `label` (the task), `durationMs`, `parentId` / `depth` (nesting), and the live
summary's `toolUseCount` and `progressNote` on a periodic row. A child's tool calls could ride a
`tool_call` with a `_meta…subagentId` so clients can nest them.
