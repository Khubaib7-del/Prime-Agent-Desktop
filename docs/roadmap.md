# Prime Agent Desktop roadmap

[Documentation index](README.md) · [Full work breakdown](plan/delivery.md) · [Earlier preview milestones](plan/preview-history.md)

Prime Agent Desktop is an independent Windows client. The first product checkpoint is a simple test. A user can close the window during a task, return to the right conversation, see what happened, and verify the result without accidentally repeating an action.

## Baseline and priorities

The 1.3.7 source already contains a GPUI shell, ACP session handling, provider configuration, input, streaming, tool displays and change review. Engine versions and permissions determine which actions are available. A rendered button alone does not establish backend support.

|Priority|Outcome|Proof|
|---|---|---|
|Now · D01–D05|Restore the user's work and separate local history from engine replay|No blank replacement of a valid session, no duplicate turn, no cross-session delivery|
|Next · D06–D17|One readable workflow from prompt through review|Keyboard, mouse, cancellation, restart and independent verification|
|D18–D29|Terminal, local search and scoped browser actions|A bounded task with citations and explicit external-action approval|
|D30–D40|Document views, side questions and project threads|A short main transcript with inspectable child evidence|
|D41–D50|Memory, evaluations and optional desktop control|Reversible updates, bounded autonomy, wrong-window refusal|
|D51–D56|Release evidence|Install, upgrade, rollback and a reproducible CLI comparison|

Browser work comes first. Later Windows actions remain restricted to approved targets. Human decisions and recovery are requirements throughout the plan. The later acceptance stages repeat these checks across features.

## Reading the plan

- [Interaction design](plan/interaction.md) explains how conversation, tools, attachments and the inspector work together.
- [Runtime](plan/runtime.md) separates the project, worker, task, permission and durable operation.
- [Research](plan/research.md) connects evidence to testable product choices.
- [Verification](plan/verification.md) defines evidence and contribution boundaries.
- [PR plan](plan/pr-plan.md) maps each item to its prerequisites, branch and review boundary.

No schedule, upstream commitment, service availability or automatic permission to implement or publish is implied.
