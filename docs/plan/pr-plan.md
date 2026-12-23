# Pull request plan

[Full inventory](visual-inventory.md) · [Behavior and motion](visual-behavior.md)

[Visual acceptance by delivery and sheet family](design-review.md)

[Roadmap](../roadmap.md) · [Acceptance checks](delivery.md) · [Review workflow](verification.md)

Use this queue to pick a change. Use the matching D number in the delivery plan to determine when it is done. GitHub assigns PR numbers independently. [#25](https://github.com/Khubaib7-del/Prime-Agent-Desktop/pull/25) is the baseline feature merge, [#26](https://github.com/Khubaib7-del/Prime-Agent-Desktop/pull/26) covers the plan and [#27](https://github.com/Khubaib7-del/Prime-Agent-Desktop/pull/27) covers D01. PRs #26 and #27 merged. [#28](https://github.com/Khubaib7-del/Prime-Agent-Desktop/pull/28) delivered D02. D03a (#29) and D03b (#30) merged. Next is D04a (#31).

## Operating rules

- Follow phase order by default. The dependency column records minimum technical prerequisites for independent preparation. Confirm each prerequisite on the actual base. A closed, unmerged PR does not satisfy it.
- Start from refreshed main. Use one isolated branch per row. Keep the title and branch stable unless the work splits. Record the D ID, base, changed scope, test results and rollback in the PR description. Search open and merged PRs by ID before duplicating work.
- A second writer may work only on disjoint files with satisfied prerequisites. Serialize shared shell changes. On a changed base, rerun the relevant fixtures. Keep protocol or storage migrations separate from visual refinements when either needs its own rollback.
- If a row needs multiple reviews, suffix the ID with a, b and so on. Record the dependency in each PR. Prefer tests and the correction together. A dependency is complete when all its required parts land.
- Security, privacy, recovery and accessibility regressions block their affected feature immediately. Recheck after D17 before committing to later work. No phase automatically authorizes a release or external action.

## Next implementation contract

D04a (#31) owns live event identity and measured timing. Bind workspace, local session, engine generation, remote session and attempt at the adapter boundary. Exercise stale tools, switching, stopped partials and late acknowledgments. Keep replay side effects disabled. Protect draft and viewport restoration. Cover stale pinned empty sessions, read-only misclassification and updater diagnostics in reversible fixes.

D04b (#32) owns idempotent history reconciliation. D05 (#33) owns control receipts. Use the [interaction reference matrix](affectui.md) for fixtures now and visual work at the assigned deliveries.

See [interaction acceptance](interaction.md#desktop-acceptance-by-proposed-pr) for the numbered split and later follow-ups.

## Queue


### Session correctness

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D01|`fix/gpui-scroll-reentrancy`|Base|Defer transcript measurement|Scroll callback, coalescing and stale view guards|
|D02|`fix/restore-selection`|D01|Restore the last eligible session|Startup selector and preferences only|
|D03|`fix/draft-recovery`|D02|Recover drafts and viewport, guard thought display|D03a draft and display safety, D03b stable anchor|
|D04|`fix/replay-identity`|D02|Isolate live updates from replay|ACP adapter and reducer|
|D05|`fix/control-receipts`|D03, D04|Acknowledge queue and steering|Control intents and delivery receipts|

### Shell and input

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D06|`refactor/ui-tokens`|D01|Consolidate native design primitives|Token crate and fixture gallery|
|D07|`feat/project-navigation`|D02, D06|Keep project navigation stable|Left pane and title bar|
|D08|`feat/inspector-routing`|D07|Route inspection by object identity|Inspector state, focus and resize|
|D09|`fix/composer-input`|D05, D06|Make input and stop deterministic|Editor, IME and key routing|
|D10|`feat/attachment-tray`|D03, D09|Track file preparation by attempt|Existing formats and outgoing review|
|D11|`feat/settings-route`|D07, D09|Restore workspace after settings|Startup and connection surfaces|

### Inspectable execution

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D12|`perf/stream-tail`|D04, D06|Render only the changing tail|Stream assembler and visible blocks|
|D13|`feat/tool-activity`|D08, D12|Make tool calls individually inspectable|Tool state and disclosure controls|
|D14|`fix/decision-identity`|D05, D13|Bind decisions to the reviewed operation|Approval target and revocation|
|D15|`feat/review-revisions`|D08, D14|Track proposed and applied revisions|Review surface and stale checks|
|D16|`feat/evidence-links`|D13, D15|Link settled claims to evidence|Summary and source selection|
|D17|`test/resume-acceptance`|D10, D11, D16|Prove interrupted review recovery|End-to-end fixture and opt-in live procedure|

### Terminal and search

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D18|`feat/pty-lifecycle`|D17|Own interactive process lifetime|PTY adapter without UI|
|D19|`feat/terminal-view`|D18|Render a bounded terminal|Grid, resize and selection|
|D20|`feat/file-tree`|D08, D17|Browse guarded project files|Explorer and preview routing|
|D21|`feat/search-index`|D20|Index changed project content|Exclusions, invalidation and cancellation|
|D22|`feat/search-ranking`|D21|Measure ranked local retrieval|Ranking and labeled query set|

### Browser and research

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D23|`feat/source-reader`|D16, D22|Open a source at its citation|Read-only snapshot view|
|D24|`feat/browser-profile`|D23|Isolate project browsing|Profile, tab state and navigation|
|D25|`feat/web-retrieval`|D22, D24|Retrieve scoped web evidence|Query policy, cache and deduplication|
|D26|`feat/browser-observe`|D24|Address the current document|Accessibility snapshots and stale references|
|D27|`feat/browser-actions`|D14, D26|Gate browser interactions|Scoped action adapter and stop|
|D28|`feat/source-comparison`|D25|Compare conflicting claims|Provenance and uncertainty|
|D29|`test/browser-boundaries`|D27, D28|Exercise hostile navigation changes|Disposable web fixtures|

### Documents and views

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D30|`feat/pdf-evidence`|D10, D23|Link extracted text to PDF pages|Bounded reader and extraction fallback|
|D31|`feat/office-evidence`|D30|Extract sheet ranges and sections|Inert structured readers|
|D32|`feat/media-context`|D10, D23|Attach explicit media excerpts|Timecodes, poster and capability checks|
|D33|`feat/result-schema`|D14, D16|Validate generated view updates|Schema, resource limits and fallback|
|D34|`feat/interactive-results`|D31, D32, D33|Render interactive evidence|Native table, report and review renderers|

### Project threads

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D35|`feat/side-questions`|D05, D08, D17|Ask beside a running task|Independent draft and frozen source|
|D36|`feat/task-threads`|D03, D35|Persist linked work|Dependencies, outcome and explicit return|
|D37|`feat/worker-slots`|D04, D36|Inspect individual worker attempts|Capability-gated addressed input|
|D38|`feat/delegation-policy`|D14, D37|Bound parallel investigations|Scheduler, budget and cancellation|
|D39|`feat/worktree-leases`|D15, D38|Isolate concurrent edits|Checkout leases and conflict reporting|
|D40|`test/thread-recovery`|D39|Reopen interrupted parallel tasks|Parent, child and decision recovery suite|

### Harness and evaluation

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D41|`feat/connector-policy`|D11, D14|Scope and revoke connected tools|Connection authority and diagnostics|
|D42|`feat/knowledge-revisions`|D28, D36, D41|Track project knowledge corrections|Provenance, scope and deletion|
|D43|`feat/skill-discovery`|D41, D42|Select versioned task guidance|Trigger tests and explicit updates|
|D44|`test/agent-evals`|D34, D40, D43|Compare equivalent workloads|Frozen fixtures and independent graders|
|D45|`experiment/skill-promotion`|D44|Evaluate reversible skill revisions|Offline only, no personal training data|

### Windows control

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D46|`feat/window-target`|D29, D41|Bind an approved desktop target|Process and window identity|
|D47|`feat/window-inspection`|D46|Inspect one authorized window|UI Automation and scoped capture|
|D48|`feat/window-actions`|D14, D47|Gate native interactions|Preconditions and postconditions in fixtures|
|D49|`feat/desktop-takeover`|D48|Stop on human intervention|Revocation and input queue cancellation|
|D50|`test/desktop-control`|D49|Validate desktop action boundaries|Isolated multi-window test suite|

### Distribution

|ID|Branch|Requires|Review title|Boundary|
|---|---|---|---|---|
|D51|`perf/release-baseline`|D34, D40, D45, D50|Measure full-workspace latency|Cold, warm and long-run measurements|
|D52|`test/accessible-workspace`|D51|Verify non-pointer workflows|DPI, keyboard and assistive technology|
|D53|`test/cli-compatibility`|D40, D50|Record supported engine profiles|Versioned negotiation fixtures|
|D54|`build/package-provenance`|D52, D53|Verify release inputs|Hashes, licenses and signing policy|
|D55|`test/upgrade-recovery`|D54|Rehearse install lifecycle|Clean account and interrupted upgrade|
|D56|`docs/evaluation-report`|D44, D55|Report the measured comparison|Reproduction steps, limitations and rollback|

## Intent and evidence across deliveries

These checks refine existing reviews. Keep the CLI capability boundary. Unsupported events remain unavailable. No new provider or planner is required by this plan.

|Delivery|Observable requirement|
|---|---|
|D04a–D05 · #31–33|Test event ownership, replay and control receipts separately. Use synthetic inspection metadata for lifecycle tests only.|
|D09–D11 · #39–42|Keep original text and attachments through clarification, failed send and successful submission. Use [visual rules](visual-behavior.md#inspection-gallery).|
|D13–D17 · #44–50|Distinguish procedure selection, tool calls, inspection and completion. Test independent gallery state and cited navigation through restart.|
|D22, D28 · #58, #66–67|Test everyday descriptions against technical terms. Show source-backed answers and material uncertainty.|
|D30–D34 · #69–76|Bind evidence to pages, ranges, oriented frames and derived crops. Validate generated views and source access on open.|
|D35–D40 · #77–85|Preserve the parent goal, explicit constraints and acceptance checks across delegation. A child gets only its permitted context.|
|D41–D43 · #86–89|Separate user decisions and inferred preferences. Show the selected skill version and allow correction. A skill cannot grant tool permissions.|
|D44–D45 · #90–92|Pair novice and technical prompts. Score wrong assumptions, avoidable questions, unsupported claims, verified outcomes and cost. Hold out tasks for regression checks.|
|D46–D50 · #93–100|Confirm consequential actions against the actual target. Stop on human takeover or stale identity.|
|D53 · #104–105|Prove negotiated behavior and honest fallback. Never repeat effects on reconnect.|
