---
name: prime-runtime
description: Investigate Prime Agent Desktop ACP compatibility, task identity, recovery, tool authority, worker messaging and browser or computer actions. Use when a change crosses a process, protocol, storage or permission boundary.
---

# prime runtime

Read [runtime boundaries](../../../docs/plan/runtime.md) and [verification](../../../docs/plan/verification.md). Inspect the current engine profile, client wire parser and a redacted fixture. Do not assume a documented protocol operation exists in the installed CLI.

Trace workspace, thread, engine session, connection generation, turn, call ID and target revision. Record the authoritative source for each. Identify which component can actually prevent a side effect. Disable actions whose required capability is absent.

Exercise duplicate replay, out-of-order completion, denied permission, cancellation, worker exit and disconnect after a mutation. Confirm no blind retry or delivery to the foreground thread. For desktop automation, use an isolated fixture, verify exact target ownership and stop on focus change.

Report a compatibility row, minimal counterexample, expected invariant and rollback. Keep raw traces and secrets private. An upstream issue or PR needs separate authorization and must follow upstream intake rules.
