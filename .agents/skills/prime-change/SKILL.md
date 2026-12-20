---
name: prime-change
description: Plan and verify one Prime Agent Desktop delivery item or regression. Use for a scoped Rust GPUI change, a Windows reproduction or a PR handoff.
---

# prime change

Read [the delivery sequence](../../../docs/plan/delivery.md) and [verification](../../../docs/plan/verification.md). Resolve links relative to this skill. Inspect branch, status and actual base. Derive scope from the current request. If work already exists, compare the diff before implementing anything.

1. Write down one user outcome, one reproducer and an explicit exclusion. Example: relaunch restores the selected session without starting a provider call. Do not bundle a theme rewrite.
2. Trace the current path from the GPUI input through pad-core to storage or ACP. Identify which layer owns the correction. Avoid changing pinned dependencies for unrelated fixes.
3. Reproduce, then implement the smallest coherent change and test the original failure. Use a fake engine or disposable profile. Never send project material or invoke paid services without approval.
4. Run the applicable checks. Inspect the exact paths staged. Separate fixture results from real Windows or provider evidence. Report failed, skipped and untested paths.
5. Return the handoff format in verification.md. Preserve unrelated work. A handoff does not authorize a push, merge, release or subsequent item.
