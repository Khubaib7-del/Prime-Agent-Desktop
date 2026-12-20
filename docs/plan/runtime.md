# Runtime and recovery proposal

[Delivery sequence](delivery.md) · [Interaction rules](interaction.md) · [Verification](verification.md)

## Ownership

Prime Agent owns model calls, the recursive runtime and engine sessions. Desktop owns views, drafts, local evidence and actions explicitly delegated to it. External tools and pages are data sources. They cannot grant permissions. An integration starts by recording the CLI version and the negotiated profile. Disable an unavailable action with a reason, or remove its entry point.

|Boundary|Reads|Produces|Must never do|
|---|---|---|---|
|ACP adapter in pad-core|Versioned session frames|Validated events, unsupported variants, delivery receipts|Infer recipient from the active UI|
|Conversation reducer|Ordered input for one generation|Stable message, call and decision records|Execute a tool on replay|
|Workspace store|Local snapshots and acknowledged revisions|Atomic replacement or typed failure|Convert an I/O failure into a blank successful save|
|Execution coordinator|Intent, policy and live target|Operation ID, status, evidence and reconciliation|Resend an uncertain mutation|
|GPUI views|Projected state and focus|User intents addressed by stable ID|Block the paint loop on file or provider I/O|

Use the current storage format while it meets the tests. A schema change needs a backup, an older-format fixture, a newer-version refusal and rollback steps. Do not introduce a scheduler, vector database or second engine solely to display a new view.

## Project, thread, worker and slot

One project contains the main conversation and a source library. A thread stores an objective, parent turn, frozen context revision, dependencies, allowed operations, branch, acceptance checks and returned evidence. It may own zero or more worker attempts. A slot pins a view of one attempt. A human-created task can exist before a worker does.

Example: the user asks to prepare a release. Suggest Windows packaging and release notes as separate read-only investigations. Show scope, maximum calls and files before delegation. Each sees a bounded set of references. The release notes thread depends on confirmed packaging results. A changed parent commit marks the analysis stale. Returning a result adds only the selected summary, unresolved questions and links to the parent. No history concatenation.

|User action|Required semantics|Fallback|
|---|---|---|
|Ask beside|Snapshot selected excerpt or turn. Independent draft and recipient. Works while idle or busy.|Offer an explicit queue or scoped read-only session. Never steer the busy parent implicitly.|
|Make a task|Promote the question and user-selected evidence into a durable objective.|Save a local task without implying execution.|
|Pin worker|Open its normal transcript without spawning another worker.|Show an observation-only view.|
|Send to worker|Require a stable address, supported operation and acknowledgement. Persist the unsent draft if it exits.|Offer an explicitly linked follow-up.|
|Fork|Create a distinct conversation from an exact turn and provenance.|Label a summary-based new conversation as such.|
|Cancel child|Require child-specific cancellation. Show the impact before escalation.|Never silently substitute whole-session cancellation.|

### Ordering contract

Proposed local envelope: workspace, local thread, engine session, connection generation, turn, sequence, kind, payload, optional parent, call and operation IDs. Distinguish local, replay and live origins. A sequence counter orders one connection only. Use a persisted high-water mark only with stable server IDs. Otherwise reconcile an isolated replay with the saved snapshot before replacing it. Repeated identical answers are valid. Never deduplicate by text alone.

1. Capture the target and draft revision before dispatch. Persist submission intent. If writing intent fails, do not start an irreversible action.
2. For each tool, reduce updates by call ID. Preserve an unknown result when disconnected. A late event from another generation cannot target the selected chat.
3. A permission binds workspace, call, scope, revision, target, expiry and generation. Any material change invalidates it. Each decision resolves once. Application-owned checks do not stop independent engine actions.
4. Distinguish completed, denied, refused, limited, cancelled, failed and interrupted. Separate observation time, owner wait and provider-reported usage. Never invent missing usage.
5. Persist a receipt only after an observed postcondition. On restart, inspect the live state against the recorded before/after evidence. If mixed or inaccessible, require manual reconciliation. Never repeat a write just to learn whether it happened.

### Durability and workflow

Borrow deterministic orchestration, checkpointed steps, timers and approval hooks from [Workflow SDK](https://github.com/vercel/workflow) and [Vercel Workflows](https://vercel.com/docs/workflows). Keep a Rust-local coordinator until there is a demonstrated need for a hosted scheduler. A durable record does not keep the laptop executing when asleep.

|Step class|Replay and retry|Failure test|
|---|---|---|
|Pure projection|Rebuild from recorded inputs without effects|Replay twice yields identical visible state|
|Read-only probe|Retry transient failure within deadline, record revision and cost|Source changes during retry|
|Billable model request|Reattach via provider ID when possible. Require an explicit retry if delivery is unknown.|Connection drops after accepted request|
|Human decision|One-use response for the exact pending ID. Expire on changed scope.|Old approval after session switch|
|External mutation|Persist intent, use an idempotency key where supported, reconcile before any retry|Crash after success before receipt|

Begin with manual delegation. Opt-in parallel investigation starts at two workers, one child level and one inclusive budget. Stop new work on exhaustion. If a hard limit cannot be enforced, label an estimate and require confirmation before additional calls. Worktrees separate modifications but do not sandbox processes or network. Serialize application into the target revision.

## Native surfaces

- **Terminal.** Use a Rust host for [Windows ConPTY](https://learn.microsoft.com/en-us/windows/console/pseudoconsoles), separate reader and writer tasks, bounded byte queues, cell damage tracking and cancellable shutdown. Test wide characters, ANSI boundaries, resize under output flood, EOF, shell exit and orphan cleanup. A command receipt is a finite log, not an interactive terminal.
- **Search.** Start with project-relative exact paths, symbols and text. Keep an exclusion policy separate from ignore preferences. Invalidate by digest and tombstone on rename. Rank exact matches first. Evaluate recall at five against labeled tasks before adding embeddings. Remote queries require a different scope and visible destination.
- **Browser.** Own chrome, policy and action contracts. Start with read-only artifacts. Use an isolated profile and origin-scoped credentials for live browsing. An engine adapter returns document version, origin, semantic target and optional screenshot. Re-observe before acting. Stop on unexpected navigation, new account, file chooser or login challenge. No unreviewed form submission. A new HTML and JavaScript engine is a separate research project.
- **Computer.** Prefer [Windows UI Automation](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationoverview) for a single approved window. Require fresh ownership, foreground and geometry checks. Limit capture to that window. Pause on secure prompts and resume only after user takeover returns. An independent stop revokes queued input. Never replay a click without a checked outcome.

## Upstream compatibility questions

At [f3a3acf](https://github.com/PrimeIntellect-ai/prime-agent/tree/f3a3acfa5daaf4018204d20a1c4bcd9b75e00e28), the [child event fixture](https://github.com/PrimeIntellect-ai/prime-agent/blob/f3a3acfa5daaf4018204d20a1c4bcd9b75e00e28/crates/pa-daemon/src/acp/wire_events.rs#L803-L834) supplies more fields than the resulting roster. Test the installed release before requesting metadata. A child ID alone establishes neither a hierarchy nor permission to message it.

Maintain a versioned evidence row for each operation: CLI version, negotiated flag, request, observed result, negative case and rendering. Cover session load, usage, native approval, child metadata and cancellation, addressed input, fork, rewind, pause, terminal tail, reload, harness updates, typed diffs and daemon ownership. Distinguish absent, untested and supported. See [ACP setup](https://agentclientprotocol.com/protocol/v1/session-setup) and [tool updates](https://agentclientprotocol.com/protocol/v1/tool-calls).
