# Interaction design and component rules

[Visual acceptance by delivery and sheet family](design-review.md)

This document specifies target behavior. The Windows client should make three questions easy to answer: what is the task, what actually happened, and what needs my decision?

## Shared canvas

Use one opaque neutral background for sidebar, chat, inspector and composer, including the title area. This supersedes older inset mockups. Only interactive states, overlays and semantic content need distinct fills. Proposed sRGB values for D06 review follow.

|Token|Dark|Light|
|---|---|---|
|Canvas and resting composer|#202020|#FAFAFA|
|Primary text|#F2F2F2|#202020|
|Secondary text|#B5B5B5|#595959|
|Decorative divider|#383838|#E2E2E2|
|Composer outline|#707070|#888888|
|Hovered row|#2B2B2B|#EFEFEF|
|Selected row|#363636|#E6E6E6|
|Focus ring|#DEDEDE|#343434|

Use a 1 px divider, whitespace and type weight for pane hierarchy. Outline the rounded composer at 1 px and show a 2 px keyboard focus ring. Never pulse the activity icon. In high contrast use system colors. Sample flat interiors in both themes at 100% and 150% scaling and require identical resting fills. Test text contrast at 4.5:1 and essential control boundaries at 3:1. Keep status meaning available without color.

## One workspace, three regions

- **Left** — project folders, conversations, pinned work and search. Use square-and-pencil for new chat. Show row actions on hover and keyboard focus. A split rectangle with a moving divider toggles the sidebar. Preserve row identity when sorting.
- **Center** — the conversation, active decision and composer. Default to the last valid selection. Empty chat is a transient draft until meaningful. An active task must never be erased by navigating away.
- **Right** — one inspector, closed until requested. Its selected resource determines Files, Preview, Review, Sources, Context or Workers. Persist the previous inspector target when asking a side question. Use a drawer when three panes no longer fit. Escape closes the top surface and returns focus to its opener.
- **Settings** — replace the workspace with category navigation and detail. Back restores the draft, selection, anchor and panel. Separate provider, effective model, effort, permission scope, connections, accessibility and data retention. Hide unavailable integrations.
- **First run** — detect the executable, connect a provider and open a folder. Allow local inspection without remote setup. Repeat launch uses a short mark only while restoring. Never delay readiness for animation.

### Visual tokens to test

Proposed values in logical pixels. Verify contrast, font scaling and Windows high contrast before adoption. Use semantic token names across GPUI views.

|Role|Dark|Light|
|---|---|---|
|Link / success / error|#ACCFFF / #89D6AA / #FFA79D|#165CA1 / #176639 / #A12D21|

Start with 4, 8, 12, 16, 24 and 32 spacing. Use 14/20 for controls, 16/25 for answers and 13/20 monospace. Aim for a 760 px reading column. Use 18 px glyphs in 36 px targets, 10 px row corners, 14 px cards and a 22 px composer. Reserve circles for the single primary action or avatar. Avoid glass, glowing borders, pulsing dots and redundant nested cards. Name every control independently of its glyph. Pair status color with text.

## One representative turn

|Stage|User sees|Interaction contract|
|---|---|---|
|Draft|One prompt plus visible attachment tiles|IME commit, paste and drop cannot submit. Arrow dispatches only a valid draft.|
|Accepted|Project context and stop square|Show the exact target and any queue. A stop request stays pending until acknowledged. Play appears only on real resumable state.|
|Investigation|Short activity label with type icon and elapsed time|Use actual observations. Search, file, web, terminal and edit have distinct glyphs. No invented actions or hidden reasoning.|
|Tool running|Expandable row, elapsed time, bounded output|Independent disclosures. Show safe command, working location, stdout, stderr and eventual exit state. Escape restores focus.|
|Review|File tabs, selected hunks, scope, consequence and explicit decisions|Do not arm through paste. Enter on an undecided row must not approve. Accessible labels for both choices.|
|Settled|Short receipt above answer, files, checks, source links and preview|Keep pinned or failed steps open. Reopening the receipt restores the same event list. Copy preserves source.|
|Interrupted|Last confirmed step, pending effects and recovery action|Keep partial output. Distinguish a cancelled request from a confirmed rollback.|

Use [Arc AI Chat](https://uiarc.dev/components/blocks/ai-chat#motion) and [Agent Run](https://uiarc.dev/components/blocks/agent-run#motion) as motion references. At normal speed group three or four words per 34 ms, fade only new groups over 150 ms, and crossfade a changed verb over 100 ms out and 160 ms in. Use grapheme boundaries for scripts without whitespace. Never animate the entire transcript. Coalesce bursts above a proposed 250 ms display lag. Flush on settlement or reduced motion. Delay no decision behind presentation. Measure elapsed time independently from input frequency.

Keep the scroll anchor when the user reads earlier output. Use a visible jump-to-latest action. Preserve selected text while new events arrive. Recompute visible blocks and the unfinished tail only. Test a 1,000-turn history, an unfinished code fence, a giant paragraph and a resized table.

## Attachment anatomy

One wrapping tray serves drag, paste and file picker. Reserve a 100 × 104 tile, a 14 px radius and an 8 px gap. Limit visible tray height to two rows before internal scrolling. Reserve preview space before decoding. Show the full filename on focus and a persistent keyboard removal path. Restore references only under the chosen retention policy.

|Asset|Preview|Payload decision|
|---|---|---|
|Image|Aspect-preserving thumbnail|Check size, actual type and model capability|
|PDF or slides|First page or type mark|Expose sent pages and text extraction limitations|
|Spreadsheet|Sheet and range|Bound rows and never execute macros|
|Code|Language mark and relative path|Preserve text, range and source revision|
|Video|Poster and gray play silhouette|Offer supported video, explicit frames or transcript. No silent conversion.|

For video attachments draw a gray rounded play outline and trace its perimeter clockwise by measured bytes divided by total bytes for the current attempt. Keep the interior transparent at 0%, 50% and 100%. Reset on retry. Name the phase and percentage. Unknown totals keep the mark gray and show the actual stage. Local readiness, transfer and model receipt are different states. A failed preview does not imply a failed upload. Key callbacks by draft, file and attempt. A stale retry must never reattach a removed item.

## Component ownership

Use prime-ui-tokens for semantics, prime-ui for reusable views, pad-core for facts, and shell for routing. Keep the same file mark on the tile, cited source and review tab. Use licensed local SVGs with text fallbacks. Do not fetch arbitrary remote icons merely to display history.

Each new component needs a user task, owner, data model, loading/empty/success/failure behavior, keyboard path, focus return, accessible name, light/dark states and reduced-motion fixture. Treat size and color variants as states. Prefer existing primitives before adding a second disclosure, confirmation or data renderer. See [research choices](research.md).

## Desktop acceptance by proposed PR

These follow-ups come from a 1.3.8 walkthrough. The numbers are planning slots. Use the [queue](pr-plan.md) for dependencies. A stopped run followed by a successful turn in another project is a useful regression fixture. Use synthetic projects and provider data.

|Slot|Acceptance check|
|---|---|
|#29|Recover text and caret per conversation after forced close. Reject stale saves. Separately suppress opaque thought payloads in live, restored and replayed turns.|
|#30|Restore the visible turn, offset, inspector and intentional expansion per conversation. Keep Jump to latest clear of text and composer on resize.|
|#31|Use one run state keyed by session, generation and turn. Reject late events after switching projects. Derive phase and elapsed time once.|
|#32|Normalize provider events before presentation. Replay twice without duplicate status, opaque text, repeated effects or draft loss.|
|#33|Distinguish queued, delivered, rejected, paused and stopped. Confirm cancellation, preserve partial work and report known changes or uncertainty.|
|#34|Use one neutral canvas across navigation, conversation, inspector and composer. Centralize type, geometry, focus and motion. Capture both themes and high contrast.|
|#35|Share rounded icon buttons, disclosure and row states. Test hover, keyboard focus and contrast without permanent panel tint.|
|#36|Align folder, project and conversation labels by depth. Reveal actions on hover or focus and keep selection stable during refresh.|
|#37|Separate navigation with a hairline and spacing. Preserve native hit targets, focus and panel widths across DPI changes.|
|#38|Route files and worker detail by identity. Lead Review with changed files. Collapse unrelated skipped paths behind a count. Restore focus on close.|
|#39|Use one outlined, auto-growing composer with a quiet toolbar. Test IME, Win+V, drag, selection, undo and wrapping without unintended submission.|
|#40|One primary send, stop or supported resume action. Use a rounded play triangle for supported resume. Omit pause bars and keep steering separate. Expose model, effort and context usage on demand.|
|#41|Preview typed attachments with removal and retry. Show outgoing context and omissions before send. Reject late thumbnails.|
|#42|Use dedicated settings, diagnostics and short onboarding. Restore drafts on return. Keep the idle mark stationary and end launch motion at readiness.|
|#43|Animate only new Markdown. Preserve code, selection and scroll anchors during bursts. Keep the latest control clear of the last line.|
|#44|One contextual activity row with an event icon and one timer. Remove pulsing dots and duplicate composer status. Group tools by ID and show honest waits or failures.|
|#45|Collapse completed commands, retain pinned rows and expose bounded stdout, stderr, exit status and truncation on demand.|
|#46|Bind decisions to the exact operation and revision. Reject stale or pasted decisions. Distinguish denial from interruption.|
|#47|Open the selected file and hunk first. Keep skipped-file details collapsed. Invalidate review when bytes change.|
|#48|Show proposed, applied, reverted, tested or uncertain state per file. Preserve cancellation receipts and distinguish unverified output.|
|#49|Collapse activity into one receipt. Link files, previews and source ranges. State which checks ran and what remains uncertain.|
|#50|Reopen interrupted review, verify a real change and cover denied and disconnected paths. Repeat the two-project login-page scenario in both themes.|
|#55|Load a guarded file tree lazily. Offer a preview or explicit external open for the selected artifact. Keep active HTML behind browser isolation.|
|#60|Isolate profiles and credentials per project. Enforce network and file boundaries for generated HTML before rendering active content.|
|#63|Bind semantic targets and viewport captures to document revision and size. Reject stale observations after navigation.|
|#68|Test redirects, popups, downloads and stop. Render a local login page at two widths, compare visible intent, bound retries and recheck approved changes.|

For #44, a long provider silence shows one waiting row with elapsed time. A real file event can replace it with a filename and action. At settlement replace the live row with one expandable summary. Preserve tool failures. A timer cannot establish that the model read a file.

For #68, use a disposable page with a specified background effect. Check the rendered result against the request, retain viewport evidence and report uncertainty where judgment is subjective. Require the normal write approval for any revision. Opening a file alone proves no visual claim.
