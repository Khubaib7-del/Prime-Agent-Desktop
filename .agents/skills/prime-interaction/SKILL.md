---
name: prime-interaction
description: Review Prime Desktop GPUI interactions, including scrolling, stream rendering, input, menus, panes, attachments, approvals and accessibility. Use when changing native UI or reproducing UI regressions.
---

# prime interaction

Use [interaction rules](../../../docs/plan/interaction.md) and the [failure matrix](../../../docs/plan/verification.md). Start with the affected task and the real user input path. Inspect existing prime-ui and prime-ui-tokens before adding a primitive.

Trace focus, hover, keyboard, selection and scroll anchor before, during and after the action. Include empty, loading, denied, failed, interrupted and restored states where relevant. Never use a view's current row as an identity. Avoid reading the same mutable list inside a GPUI list callback.

For streams, compare the final raw source to the assembled result. Replay delayed UTF-8, resize mid-fence and scroll away from the latest turn. For composer changes, exercise Win+V, IME, rejection and focus return. For tool panels, verify disclosure is independent from acceptance and stop remains reachable.

Return a compact table with input, expected, observed and evidence for each tested profile. Identify mock-only or unsupported paths. Mask private content before capturing anything.
