# Visual behavior and comprehension

This revision supersedes the flat palette and compact scale in earlier studies. Keep the butterfly, icon semantics, dedicated Settings route and one primary composer action. Use the [inventory](visual-inventory.md) as a coverage register. Implement native GPUI primitives once and compose them by capability. A catalog entry is a design obligation, not a requirement to mount every view in every chat.

## Teach through evidence

The visible answer must work for someone who has never used Git or a terminal. Default to an action, its purpose and consequence. Let the user expand proof, then technical detail. Show a persistent What does this mean? action for unfamiliar terms. Return keyboard focus after opening and closing an explanation. Keep explanations available offline from a reviewed glossary.

|Observed event|First line|Expand for evidence|Avoid claiming|
|---|---|---|---|
|Search returned three candidate files|Found three places that may control sign-in|Filenames and matching lines|The cause is known|
|Two sources disagree|Two instructions disagree about retry limits|Source, date, scope and cited passages, then ask which applies|Newer means correct|
|Proposed file changes|Ready to change how sign-in retries work|Before and after, reason, affected files, reversibility|The file changed|
|One successful check|The retry check passed|Command, target revision, output and other checks left|All tests passed|
|Working without telemetry|Waiting for the service|Elapsed time, last verified step and Stop|A made-up percentage|
|Interrupted with unknown effects|Stopped receiving updates. Checking whether the change landed.|Last receipt and reconciliation options|Nothing changed|

## Contract before animation

D04a binds workspace, conversation, connection generation and attempt in the adapter. Track a call ID only on call events. Preserve parent, sequence, event time, provenance and revision where supplied. Derive elapsed time from a monotonic clock. Tag unavailable facts unknown. D04b deduplicates replay without reissuing effects. D05 binds intent and receipt. A queued instruction stays editable until acknowledged. During cancellation keep the stop request pending. Ignore stale callbacks and never infer failure from silence.

D12–16 project events into text, step, tool group, decision, evidence and result views. D33–34 extend this with versioned generated views. Model proposals may request a registered presentation and provide bounded data. Host validates type, size, references, scope and action capability. Reject arbitrary executable markup, remote icons and synthetic approvals. Unknown or invalid views fall back to escaped readable text. Persist semantic records independently of appearance. No hidden reasoning in summaries, logs, clipboard or accessibility. A replayed control cannot dispatch.

## Geometry and palette • #34–42

These are proposed logical pixels and sRGB targets. Use three restrained opaque surfaces. Title bar and side navigation share the frame. The main conversation occupies one inset. The inspector shares the inset and a divider. Reserve the raised fill for the active composer, menu or discrete result. Never add a separate box behind each paragraph.

|Role|Dark|Light|
|---|---|---|
|Outer frame|#101011|#EFEFF1|
|Work surface|#1E1E20|#FAFAFB|
|Raised component|#29292C|#FFFFFF|
|Hover / selected|#313135 / #39393E|#EEEEF1 / #E4E4E9|
|Decorative rule / essential edge|#39393D / #898991|#DFDFE4 / #74747C|
|Primary / secondary|#F4F4F5 / #BDBDC4|#202024 / #56565F|
|Link and focus|#A3C9FF|#164E9A|
|Success / warning / failure|#86D9AB / #FFD08B / #FFA69E|#11673D / #804900 / #A52C28|

Use system UI font with system fallback. Body 17/27, controls 16/22, supporting text 14/20, monospace 14/22, empty heading 32/40 semibold. Readable width 760, rail 264, inspector 340, outer gutter 10. Below 1120 logical width make the inspector a drawer. Below 820 collapse navigation. Test text zoom and 820×480 without hiding Stop. Targets 40×40 with 20 px icons, primary 44 circle and 22 glyph. Preserve 4, 8, 12, 16, 24, 32 spacing.

- Circles for avatars, primary send, stop and supported resume. Use a rounded stop square and soft triangle inside the circle. No pause bars. Use true capsules only for short mode selectors, counts or filters.
- Continuous corners for tool tiles, highlights, cards, composer and inset. Use a local quarter superellipse |x/r|^4 + |y/r|^4 = 1 joined to straight edges at its axis endpoints. Mirror a cached path at each corner. Clamp extent r to half the short side. Extents 6 for icon tiles, 10 for highlighted rows, 16 for cards, 20 for inset, 24 for composer. Use the same contour for clipping, border and focus. Never stretch an entire square into a long pill. Compare pixel edges at fractional DPI. Fall back to ordinary radii when native path rendering is unavailable and record the difference.
- Real service and file marks from licensed local assets. Stable neutral fallback with text for unknown sources. No color alone conveys status. Keep video progress on the perimeter of the rounded play glyph. Unknown length shows stage text.

## Motion recipes • native starting targets

Use cubic Bézier (0.2,0,0,1) entering and (0.4,0,1,1) leaving. Interrupt from the current presentation value. Reduced motion snaps to the final geometry, disables translation, blur and cycling, and retains status text. Timings are engineering targets, not inferred vendor constants.

|Family|Trigger and behavior|Interruption and failure|
|---|---|---|
|S shell|Hover tint 90 ms, press 60 ms, focus immediate. Popover opacity and 4 px lift 140/100 ms. Pane width and divider 200/160 ms. Toggle thumb 130 ms.|Escape restores focus. Drag tracks pointer directly. No easing during resize.|
|C composer|Height follows measured lines over 120 ms. Primary glyph crossfade 100 ms. Ghost text changes only when empty and idle, 150 ms fade with optional 2 px blur on departing placeholder.|Cancel on IME, typing or focus. No ghost text in draft, history or accessibility value.|
|L live|Batch streamed words for at most 50 ms, reveal new spans over 90 ms. Replace action label with 120 ms crossfade and 3 px rise only when the activity changes.|Flush immediately at settlement or under backlog. Never blur the answer, reanimate history, fake a cursor or move an anchored reader.|
|R review|Open detail over 180 ms with a 90 ms text fade. Collapse over 140 ms. A changed revision immediately disarms decisions.|Preserve selected file. Keep failed and uncertain steps discoverable.|
|W workers|Add a branch over 160 ms. Update keyed rows in place. Reorder settled rows over 180 ms only when unfocused.|Keep a focused row in place. Name the task awaiting input.|
|M memory|Select a fact to highlight provenance over 120 ms. Compare both facts side by side or stacked at narrow widths.|Never overwrite from animation. Require explicit resolution or defer.|
|D diagnostics|Interpolate measured bars over 140 ms. Reserve fixed-width numerals. Unknown remains blank with a label.|No animation for replay. Never fabricate intermediate numeric readings.|
|E experiment|Side-by-side alternatives, one selected trace, instant keyboard navigation.|Keep measured and simulated examples visibly distinct.|
|X service|Preview, confirm, pending, receipt. Show actual recipient and scope.|Uncertain delivery disables automatic retry. Preserve draft.|
|P screen / B block|Compose the above families on a single route. Slide inspector, keep primary transcript fixed.|Avoid duplicate bars and independent clocks.|
|I artwork / A effect|Apply only to optional teaching or artifact previews. Demonstrate in an isolated gallery.|Static equivalent required. No glow, particle loops or compulsory animation in core chrome.|

## Signature interactions

**Tool summary #44–45.** One 40 px row. Up to three 24 px continuous-corner tiles overlap by 6 px. Show overflow count, a plain verb, measured duration and chevron. Enter or click opens the group. Each child independently opens sanitized arguments, result, copy, exit status and timing. Store group and child expansion separately by run and call. Clip height and fade on close, reverse without jumping. Keep manual choices across live → settled and restart. Expose failed counts and pending decisions even when collapsed.

**Notifications #35.** Show up to three layers, 6 px offsets and one readable foreground message. Expand the stack on deliberate action. Freeze ordering while focused. Coalesce repeat notices by operation. A success can dismiss after 5 s outside hover/focus. Errors and decisions persist until addressed. Undo only when a real inverse exists. Screen readers announce one settled change.

**Checkpoints #48 and threads #78–85.** Show branch, parent, changed files and validation status. Select a point to inspect it. Branch only if a recoverable snapshot exists, with a separate confirmation before modifying files. Distinguish navigation, retry and rollback. On return show decisions first, then failures, then verified outcomes.

**Memory #87–88.** Compare conflicting claims with source, date, scope, confidence if supplied and last use. Keep both, correct, supersede or forget with an explicit scope and receipt. A saved preference cannot confer authority.

## Acceptance

For every mapped pattern log fixture, trigger, before, midpoint, settled, interruption, reduced motion, keyboard route, screen-reader name and status, data source and fallback. Include long paths, unavailable telemetry, cancellation and replay. Capture both themes at 100%, 125%, 150% and 200% DPI. Keep text contrast at least 4.5:1 and required non-text cues at least 3:1. Profile frame times under simultaneous streaming and scrolling. Target p95 under 16.7 ms on a documented 60 Hz Windows fixture. Report misses.

At #50 ask a new user to identify what changed, which service saw data, what is still pending and how to stop without reading a log. Record answers and time. Repeat at #85 with conflicting workers and #109 with a missed handoff. Service packages F1–F7 get a mock, capability negotiation, owner approval and failure test before activation. No public release is implied.


## Attachment continuity and composer • #39–42

- #34–35 Use a continuous-corner path. Local corner extent 40 on a 125 px square preview. Sample uses a local superellipse exponent approximately 3.39. Explicit path clipping applies to the thumbnail, prompt, composer and footer. No ordinary rectangular image inside a rounded outer frame. Keep icons and file controls circular where appropriate. Do not clip removal handles or focus rings.
- #39 Keep the editor independent of the tray. Type a workspace suggestion, hold, erase and replace only while empty and idle. Suppress it on IME composition, input, attachments, history or reduced motion. The suggestion never enters undo, selection or dispatch.
- #40 Plus, permission, effective model, microphone when supported, one circular primary action. Keep the folder and eligible apps in the lower strip. Show Auto only for a real supported mode. While preparing required media, disable submission with an accessible reason and progress. Offer retry or removal. Do not equate preview decoding with upload or with model access.
- #41 Use the same ordered tile list in draft, pending, sent and restored turns. Before send allow removal, retry and full preview. After send remove editing handles, preserve the thumbnail and filename, and open the original authorized version on selection. Keep the sent text in a separate right-aligned continuous rectangle. No chip conversion. Wrap instead of shrinking tiles to illegibility. Use stable IDs for keyboard focus. Capture the exact ordered manifest on submit. Clear the visible draft immediately, keep recovery until acceptance and never replace a newer draft after a rejection. A late thumbnail must match workspace, draft or message ID, file version and attempt. No silent omission.
- Images show the actual crop with uncropped preview on open. PDF and office files show a real first-page or first-slide preview when renderable. Sheets show a bounded first range. Text and code show a safe excerpt with language identity. Videos show a poster, measured perimeter progress on the rounded triangle and duration when known. Audio uses a measured waveform or file identity. Unknown, unavailable, locked or expired files retain a named visual tile and reason. Do not fabricate sample content for a real file.
- #42 Verify initial load, narrow layout, Settings round-trip, high contrast, interrupted send, two equally named files, re-open, cleared history and stale source. Preserve current history policy and never silently resend. #69–73 add full document and media reading capabilities. Local preview alone does not prove provider support.

## Inspection gallery

- D10 keeps the same continuous-corner preview tile before and after send. Use images, inert document pages, code excerpts and video posters where supported. Show a named type fallback otherwise. Trace measured video preparation along a rounded triangular outline. Keep its center clear.
- D13 separates the integration summary from the inline gallery. Open the gallery on the first confirmed inspection. Append unique receipts in stable order. Extraction, caching and retries cannot increase the inspected count. If only extraction is known, say “Prepared” instead of “Viewed”.
- Keep one bounded horizontal row. Preserve the reader's position and manual collapse as new results arrive. Show unseen count. Offer keyboard navigation, accessible names, focus return and reduced motion. Command logs may collapse independently.
- D16 keeps evidence reachable after settlement. D17 tests replay without double-counting, a project switch and a cancelled attempt. Do not reveal hidden reasoning or fabricate activity.
- D30–D34 resolve references by authorized artifact revision, source page or actual frame timestamp and crop rectangle. Link crops to parents. Recheck access on open. Test failed, expired, revoked and unsupported media with explicit fallback.
