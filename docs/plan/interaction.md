# Interaction design and component rules

This document specifies target behavior. The Windows client should make three questions easy to answer: what is the task, what actually happened, and what needs my decision?

## One workspace, three surfaces

- **Left** — project folders, conversations, pinned work and search. Use square-and-pencil for new chat. Show row actions on hover and keyboard focus. A split rectangle with a moving divider toggles the sidebar. Preserve row identity when sorting.
- **Center** — the conversation, active decision and composer. Default to the last valid selection. Empty chat is a transient draft until meaningful. An active task must never be erased by navigating away.
- **Right** — one inspector, closed until requested. Its selected resource determines Files, Preview, Review, Sources, Context or Workers. Persist the previous inspector target when asking a side question. Use a drawer when three panes no longer fit. Escape closes the top surface and returns focus to its opener.
- **Settings** — replace the workspace with category navigation and detail. Back restores the draft, selection, anchor and panel. Separate provider, effective model, effort, permission scope, connections, accessibility and data retention. Hide unavailable integrations.
- **First run** — detect the executable, connect a provider and open a folder. Allow local inspection without remote setup. Repeat launch uses a short mark only while restoring. Never delay readiness for animation.

### Visual tokens to test

Proposed values in logical pixels. Verify contrast, font scaling and Windows high contrast before adoption. Use semantic token names across GPUI views.

|Role|Dark|Light|
|---|---|---|
|Sidebar / workspace|#1B1B1B / #222222|#F6F6F6 / #FFFFFF|
|Composer / hover / selected|#303030 / #343434 / #404040|#F2F2F2 / #EBEBEB / #E3E3E3|
|Divider / focus|#3B3B3B / #A9CEFF|#DEDEDE / #185CA0|
|Text / secondary / muted|#F2F2F2 / #C8C8C8 / #ABABAB|#181818 / #414141 / #595959|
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

For a right-facing triangle filled left to right, covering fraction x of the width fills approximately 2x − x² of its area. Map measured progress p to x = 1 − √(1 − p). Name the phase and percentage. Unknown totals keep the mark gray and show the actual stage. Local readiness, transfer and model receipt are different states. A failed preview does not imply a failed upload. Key callbacks by draft, file and attempt. A stale retry must never reattach a removed item.

## Component ownership

Use prime-ui-tokens for semantics, prime-ui for reusable views, pad-core for facts, and shell for routing. Keep the same file mark on the tile, cited source and review tab. Use licensed local SVGs with text fallbacks. Do not fetch arbitrary remote icons merely to display history.

Each new component needs a user task, owner, data model, loading/empty/success/failure behavior, keyboard path, focus return, accessible name, light/dark states and reduced-motion fixture. Treat size and color variants as states. Prefer existing primitives before adding a second disclosure, confirmation or data renderer. See [research choices](research.md).
