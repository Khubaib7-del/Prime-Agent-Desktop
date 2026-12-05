# Composer and context

Where each composer and context part lives, what feeds it, and what is deliberately not shown.
The picks come from the UI kit component list (notes, 2026-12-04); the placement keeps the
composer to one clean row of controls.

## The composer

```
 ┌──────────────────────────────────────────────────────────────────────────┐
 │ [img shot.png 812 KB ×] [RS strip.rs 3 KB ×] [🔗 docs.subq.ai /v1/models] │  ← only when there are any
 │ Ask Prime Agent to work on this folder                                    │
 │ (+) (@)                                   [◆ Savant 1.4 ⌄]  (◌)  (↑)      │
 └──────────────────────────────────────────────────────────────────────────┘
```

| Part | Source | Notes |
| --- | --- | --- |
| `+` menu | app | Add files or photos (its row previews the kinds that attach: pictures, spreadsheets as CSV, code, text, in the strip's icons), Mention a file or folder, New session in a folder. No key hints in the menu (Settings › Keyboard shortcuts lists them). A second click on `+` closes it, a click elsewhere closes it without reopening, Esc closes it, and opening the model picker closes it (src/popover.rs). Opens with a gooey drop (`motion::gooey`): a 30 px round drop at the menu's corner swells into the sheet, height trailing width with a small overshoot, rows fading in last; 280 ms, instant under reduced motion. The open sheet is a flat surface in a 1 px border, 8 px from the composer (`glass::GAP`), never fused to it, no shadow. |
| `@` | app | Types `@` and opens the mention popover (unchanged). |
| Model pill | app (the kit `ModelPickerMenuEl` anatomy) | The maker's logo and the model name. Its popover: the model list grouped by provider with official logos, then one Effort row with Prime Agent's `thought_level` choices as segments. A model pick closes the popover; an effort pick leaves it open. |
| Context ring | app (the kit `context` model: thresholds, token format) | 16 px ring. Dashed when Prime Agent hasn't reported usage (unknown, not empty); an arc when it has, amber from 70 %, red from 85 % (the kit's thresholds). Opens the Context tab. |
| Send / Stop | app | Unchanged behaviour; takes the accent colour. |
| Attachment strip | app | Above the text field only when there is something in it. Images as 32 px thumbnails of the file itself; other files as their kind's Hugeicons glyph on a tinted tile (PDF, spreadsheet, document, slides, code coloured by language, archive, audio, video, text, other), the name shortened in the middle so the extension stays, and a coloured type badge (`CSV`, `PY`, `MD`) beside the size; × to remove shows on hover. The app attaches pictures and UTF-8 text only, so PDF, Office, archive and media kinds are recognised for their icon but refused at attach time as before. Links typed in the message as a globe, host and path; the app does not fetch them, so a chip never claims a title or picture it doesn't have. |
| Drop target | app | While files are dragged over the composer: a dashed outline, "Drop to attach" and the limits. |

## Above the composer, during a run

- **Run status line:** a live dot, what the turn is doing ("Thinking", "Running a command", or
  "Waiting for your approval"), the elapsed time and the tool-call count (Esc stops the run; no key hint is shown).
- **Approval card:** one `session/request_permission` at a time, "1 of 2" when several wait. The
  tool's icon, a plain title ("Run command", "Run Python cell", "Edit 3 files", "Open web page"),
  then the thing itself: a command as a code block with its folder, files as chips with `+n −m`
  from the request's diffs, a URL or a search as one line, anything else as a few name / value
  rows. Never JSON. The buttons come from the request's options by their ACP `kind`: Allow once
  (primary, accent), Always, Deny. Prime Agent does not send `session/request_permission` today
  (docs/backend-spec.md, F1); the card is wired to real requests and shown in CI from
  `tests/fixtures/acp/approvals.jsonl`, a composed fixture labelled as such in the app.

## Context tab (right pane)

From what Prime Agent sends and nothing else (`src/context_info.rs`):

- **Context window:** the large ring and either the share in use (only if the engine reports
  per-turn usage, U10 in docs/backend-spec.md) or "Prime Agent doesn't report context usage
  yet". With usage, the kit's cell grid (`ContextUsage::grid`) shows the share; with no breakdown
  from the engine it is a single share, never an invented split into system / files / tools /
  history. The model and its window size from the provider's own model list when it states one.
- **This session:** turns, tool calls and compactions, with the token count before the last
  compaction and its summary (Prime Agent's `session_info_update` `_meta.compaction`, which it
  does send).
- **Next prompt:** attached files against the limit of 8, their total size, mentions, and the
  per-file limits.

Not shown, because nothing reports it: what fills the window by category (system prompt, tool
definitions, files, history), the workspace's size on disk, token cost.

## Settings › Appearance

- Theme grid: Prime's Light, Dark and System (wired), then the kit's other themes from its swatch
  list, dimmed and marked "Soon".
- Accent (wired): Prime's monochrome or one of the kit's accent hues; the send button, primary
  buttons and the approval card's main answer take it at once. Saved in `app.json`.
- Density: The kit's Compact / Cozy / Roomy shown, not wired (fixed sizes in the app; no density
  token in the kit).
- Background: The kit's backdrop list; only the plain default exists.
- Display comfort: The kit's switches; Reduce motion shows the real state (it follows Windows'
  "Show animations"); the others are coming.

## Writing assistant

Not now (the user's call).
