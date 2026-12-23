# Desktop delivery plan

[Visual acceptance by delivery and sheet family](design-review.md)

The 1.3.10 baseline includes D01, D02, D03a, and D03b. D04a (proposed PR #31) is in review on `fix/replay-identity`. See the [numbered interaction checks](interaction.md#desktop-acceptance-by-proposed-pr). IDs identify reviewable changes, not GitHub PR numbers or shipped features. Verify the current branch before assigning work. The shortest useful release proves that someone can leave a task, return to the same conversation, understand an interruption and verify a real change.

## Starting points

- [Shell](../../src/shell.rs) owns startup selection, events and views. D02 restored startup selection. Preserve explicit New and the no-duplicate-history tests. Count persisted histories separately before reporting duplicates.
- [Core](../../crates/pad-core/src/) already has ACP, project input, permissions and usage parsing. [Session history](../../src/session.rs) and engine replay have distinct lifetimes. Preserve the CLI as execution authority.
- [Fake engine](../../crates/pad-fake-engine/) and [ACP fixtures](../../tests/fixtures/acp/) provide the offline test path. Keep the GPUI revision pinned. Revalidate the existing scroll fix separately before merging any list changes.

## Planning envelope

Each entry below is a candidate PR. Take one numbered item at a time. Estimates allow splitting platform adapters or isolating regressions. The base is 56 changes and the upper estimate is 83. Reforecast after phase 3. The range excludes upstream contributions, a new browser engine, remote fleet management and a web-scale search index. The dependency order takes priority over numbering.

|Phase|Scope|Count|Exit evidence|
|---|---|---:|---|
|1|Session correctness|5–7|Ten launches, one selected key, no duplicate turn or unintended dispatch|
|2|Native shell and input|6–9|Keyboard, pointer, IME, high contrast and DPI suite|
|3|Inspectable execution|6–8|Replay, one opt-in real run, rejection and interruption|
|4|Terminal and search|5–8|Verified process cleanup and ranked local fixture|
|5|Browser and research|7–10|Origin-scoped browsing, citations and denial|
|6|Documents and generated views|5–8|Source-linked results with safe fallback|
|7|Threads and parallel work|6–9|Two independent tasks and one conflict without lost work|
|8|Harness and evaluation|5–7|Versioned evaluations and reversible learning experiment|
|9|Windows computer use|5–8|Scoped test window, stop and wrong-window refusal|
|10|Distribution|6–9|Clean install, upgrade, rollback and measured comparison|

## 1 • Session correctness

1. **D01 Scroll ownership.** Reconcile deferred measurement after list callbacks. Prove 71/72/73 px boundaries, rapid switching and release of old views.
2. **D02 Selection.** Restore an eligible stable key. Explicit New wins. Handle missing, archived and corrupt records with a visible fallback. Preserve replay mode.
3. **D03 Drafts and display safety (merged in #29 and #30).** Persisted caret, draft revision, pane, thought filtering and turn-relative viewport anchor with atomic saves and instant composer clearing.
4. **D04a Event identity (in review on `fix/replay-identity`).** Bound local and remote IDs, connection generation, monotonic sequence, attempt ID, and event origin in `AcpEnvelope`; single authoritative `RunState` owner for phase, elapsed time, cancellation and terminal state; separate replay/reconnect/live paths; plus post-release corrections for stale empty pinned session retirement, false `LocalOnly` read-only lockouts and updater diagnostics. Full history reconciliation and replay-twice equivalence stay in D04b.
5. **D05 Control receipts.** Queue, steering, pause and cancellation acknowledge independently. Reject stale delivery after navigation.

## 2 • Native shell and input

1. **D06 Tokens.** Share a single canvas across the shell and composer. Extract semantic surfaces, geometry, icon metrics and motion. Capture dark, light and high contrast.
2. **D07 Navigation.** Project tree, chat search and native title-bar hit testing. Prove collapse and keyboard focus restore.
3. **D08 Inspector.** Route by object and revision. Resize around a known turn without a scroll jump.
4. **D09 Composer.** Multiline, IME, clipboard and one primary action. No paste or composition event submits a turn.
5. **D10 Attachments.** Generation-bound tray and capability checks. Removing a preparing item prevents resurrection.
6. **D11 Settings and onboarding.** Dedicated route with navigation, CLI discovery, account state and first useful task. Restore the exact draft on return.

## 3 • Inspectable execution

1. **D12 Stream.** Preserve Unicode, code and selection across arbitrary chunks. Bound display lag and flush on settlement.
2. **D13 Tools.** Key disclosures by call ID. Bound stdout and stderr, retain exit state and distinguish incomplete output.
3. **D14 Decisions.** Bind permission to exact target, operation and generation. Test denial, paste, expiry and stale focus.
4. **D15 Changes.** Proposed, applied, reverted and verified are distinct. Invalidate the review when the base changes.
5. **D16 Evidence.** Link each claim to file range, result or explicit uncertainty. Preserve failed and pinned steps in the receipt.
6. **D17 Candidate.** Reopen a real interrupted review, independently rerun a test and publish a redacted fixture report. This is the first product checkpoint.

## 4 • Terminal and local search

1. **D18 Process ownership.** Separate interactive terminal lifetime from a captured tool call. Prove cancel, exit, resize and disconnect.
2. **D19 Terminal renderer.** Rust PTY adapter and GPUI cells. Test wide text, selection, ANSI, bounded scrollback and idle CPU.
3. **D20 Files.** Lazy tree, guarded paths, preview and editor handoff. A stale link cannot open a different file.
4. **D21 Index.** Cancellable path, text and symbol retrieval. Test ignore policies, rename, deletion and changed bytes.
5. **D22 Ranking.** Evaluate exact identifiers and natural-language queries on a labeled corpus. Separate local and network scopes.

## 5 • Browser before full desktop control

1. **D23 Read-only source viewer.** Display full origin, page identity and snapshot timestamp without arbitrary script execution.
2. **D24 Browser host.** Separate project profiles, tabs, back and forward. Verify storage separation.
3. **D25 Retrieval.** Query preview, origin limits, cache expiry and deduplication. Never forward private search by default.
4. **D26 Observations.** Stable accessibility references scoped to document revision. Invalidate on navigation.
5. **D27 Actions.** Locate, inspect and fill a disposable test site. Require a separate decision for submission and external side effects.
6. **D28 Research.** Compare conflicting sources, quote ranges and uncertainty. Follow a citation to its original excerpt.
7. **D29 Browser acceptance.** Redirect, popup, permission, download, login takeover and stop fixtures. Refuse unrelated origins.

## 6 • Documents and generated views

1. **D30 PDF.** Bounded extraction, page provenance and explicit OCR absence.
2. **D31 Structured files.** Spreadsheet ranges and Office sections. Keep formulas and macros inert.
3. **D32 Media.** Poster, accessible progress, timecodes and user-selected transcript or frame scope.
4. **D33 View contract.** Validate typed patches against a versioned component registry. Preserve text on unknown types.
5. **D34 Interactive results.** Source-linked table, test report and diff review. Validate action requests in the host.

## 7 • Parallel project work

1. **D35 Side questions.** Capture a frozen excerpt and an independent draft. Test idle and busy parent.
2. **D36 Task threads.** Stable task identity, dependency checks and explicit return of a summary.
3. **D37 Worker views.** Pin a real child without creating one. Route addressed messages only on advertised support.
4. **D38 Scheduling.** Bounded investigation, parent budget, child cancellation and blocked dependencies.
5. **D39 Worktrees.** Lease an isolated revision or serialize writes. Reconcile two edits to one file safely.
6. **D40 Reopen.** Restore parent, tasks, child receipts and pending decisions. Distinguish detached, interrupted and running.

## 8 • Harness and evaluation

1. **D41 Connectors.** Account scope, per-tool policy, revoke and audited failure.
2. **D42 Knowledge.** Source revisions, citations, contradictions, expiration and deletion.
3. **D43 Skills.** Versioned skill discovery, trigger tests and explicit opt-in to changes.
4. **D44 Evaluations.** Freeze workload, model, budget and scorer. Compare cost, reliability and user effort across variants.
5. **D45 Learning.** Offline candidate evaluation, regression veto and rollback. Training requires a separate approved dataset and plan.

## 9 • Windows interaction

1. **D46 Target.** Bind exact process, window and user session. Detect focus or owner change.
2. **D47 Inspection.** Semantic UI Automation tree with scoped visual fallback and redaction.
3. **D48 Actions.** Typed interactions with preconditions, user preview and postcondition checks.
4. **D49 Intervention.** Immediate stop, takeover and no continued input after revocation.
5. **D50 Acceptance.** Run a disposable app at mixed DPI, including duplicate window titles, failed action and unexpected dialog.

## 10 • Release evidence

1. **D51 Performance.** Cold and warm launch, frame latency, long transcript memory and idle CPU.
2. **D52 Accessibility.** Keyboard-only and screen reader audit, text scaling, contrast and reduced motion.
3. **D53 Compatibility.** Pinned CLI and next supported version, offline and unsupported paths.
4. **D54 Packaging.** Reproducible hashes and provenance, licensing and signature policy.
5. **D55 Lifecycle.** Clean account install, upgrade, interrupted update, rollback and uninstall preserving user data.
6. **D56 Comparison.** Publish methodology, failures and limitations alongside the demo. Shipping remains a separate decision.

## Review discipline

Write one failing example or a measurable baseline. Define a rollback and touched modules. Commit one behavior at a time. Include the exact base, CLI capability profile, test results and untested cases. Record actual PR numbers only after creation. A new defect takes priority when it risks lost work, unintended actions or inaccurate evidence. Keep planned work distinct from release notes.
