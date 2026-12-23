# Interaction references by delivery

[Full inventory](visual-inventory.md) · [Behavior and motion](visual-behavior.md)

Screened 201 entries in the [Affect UI catalog](https://www.affectui.com/components). These 65 initial examples are a quick guide. The complete inventory supersedes this selection. They do not add dependencies, screens or delivery items. The [approved design](design-review.md) controls geometry, icons, motion and palette. Implement only capabilities demonstrated by the adapter. Each row gives a review scenario for its existing PRs.

|PR|Catalog names|Prime behavior to verify|
|---|---|---|
|#31–32|Agent State Machine, Agent Timing, Response Stream|Use a transition table in tests. Bind timing, partial text and terminal state to each attempt. Reconnect and replay twice without duplicate effects. No diagram in chat.|
|#33|Agent Steering, Run Controls, Agent Task Queue|Separate queued input from immediate steering. Keep pending until the addressed run acknowledges. Rejection returns editable text. Never infer pause from silence.|
|#35–37|Icon Button, Tooltip, Command Menu, Context Menu, Tree View, Breadcrumb|One keyboard route per action. Show hover actions on focus too. Preserve the selected conversation when rows reorder.|
|#38|Resizable, Scroll Area, Source Map|Restore inspector target and width by stable ID. On narrow windows open a drawer and return focus on close.|
|#39–41|Chat Composer, Text Area, Model Picker, Dropzone, Context Window|One primary action. Preserve IME and paste. Offer context details on demand. Distinguish measured, estimated and unavailable counts. Keep the approved video outline.|
|#42|Setup Guide, Integration Settings, Switch, Form Field, Empty State|Use the full Settings route. Preserve the draft through provider failure and retry. Avoid setup overlays on repeat launch.|
|#43|Message Actions, Code Block, Reasoning Summary|Keep stopped output selectable. Start retry as a separate attempt. Allow exact continuation only with engine evidence. Show only safe public summaries.|
|#44–45|Agent Activity Log, Agent Trail, Agent Plan, Tool Call Card|Use one live row and stable call IDs. Expand bounded, redacted inputs and outputs separately. Preserve failed or pinned steps on settlement. Retrying a mutation needs a new decision.|
|#46|Approval Card, Approval Gates, Permission Request|One decision surface with target, effect and scope. Invalidate on revision changes. Replaying an old request never re-arms it.|
|#47–49|Inline Diff, Diff Timeline, Change Summary, Cited Answer, Agent Findings|Compare proposed and actual bytes. Show test receipt and exact revision. A stale citation opens the historical evidence with a warning.|
|#55–59|Repo Map, Filter Menu|Progressive file navigation with indexed revision and stale indicators. Keep plain search usable during rebuild.|
|#62–73|Deep Research Progress, Extraction Review, Data Table|Progress from observed retrieval events. Open the cited page, cell or time range. Omitted or failed extraction stays visible.|
|#77–81|Comment Thread, Agent Branches, Agent Tree, Agent Handoff, Context Relay|Distinguish side questions from durable delegated tasks. Preview included and omitted context. Keep private parent history out of worker messages.|
|#82–85|Agent Queue, Conflict Radar, Agent Recap, Away Summary, Decision Inbox|Reuse one queue and one return summary. Lead with unresolved decisions and failed work. A stale worker cannot apply changes. No permanent team dashboard.|
|#86–89|Integration Picker, Tool Access Map, Memory Panel, Feedback Memory|Review effective grants and memory provenance. Show scope, expiry and removal outcome. A preference never grants execution rights.|
|#93–100|Computer Use, Handoff Request|Show the selected target and intended action. On takeover stop automation and require a fresh observation before resuming.|
|#101–105|Trace Waterfall, Tool Call Lens, Context Compaction, Token Budget|Diagnostics only. Measure queue delay separately from tool execution. Report compaction only when confirmed. Never expose unsupported manual compact controls.|

## First run to test across deliveries

Send A, switch projects, start B, reconnect A and replay twice. A delayed tool result for A cannot change B. Stop B mid-sentence, reject a queued follow-up and retry. The original partial text remains inspectable. Exactly one status is current per attempt. A replay never sends a prompt, runs a tool or grants permission.

## Detailed references

- [Response Stream](https://www.affectui.com/components/response-stream) informs #31 state fixtures and #43 rendering. Keep the partial answer separate from the next attempt.
- [Run Controls](https://www.affectui.com/components/run-controls) and [Agent Steering](https://www.affectui.com/components/agent-steering) inform #33 receipts and #40 control availability.
- [Tool Call Card](https://www.affectui.com/components/tool-call-card) informs #44–45 disclosure and failure handling.
- [Agent Handoff](https://www.affectui.com/components/agent-handoff) informs #79 and #81 transfer review.
- [Context Compaction](https://www.affectui.com/components/context-compaction) informs #40 and #101 diagnostics only where the engine exposes facts.

Exclude animated maps, fake thinking loaders, blinking dots, heat maps in the transcript and unsolicited dashboards. Tool Activity is a historical usage visualization. Use Tool Call Card for a live invocation. Prefer one disclosure over multiple competing cards.
