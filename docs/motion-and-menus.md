# Motion and menus

What moves in the app, how long it takes, and how the menus behave. Timings follow the kit's
motion tokens (`dur.*`, `ease.*` in crates/prime-ui-tokens) and the MiniMax reference.

## Motion

| What | In | Out | Curve |
| --- | --- | --- | --- |
| Settings screen (fade, rise 10 px, 0.98 to 1 scale) | 200 ms | 150 ms | `ease.out` / `ease.in` |
| Sidebar gear, a quarter turn on hover | 260 ms | 200 ms | `ease.out` / `ease.in` |
| Hover / selected highlight gliding between rows | 140 ms | | `ease.out` |
| Effort thumb sliding to a level | 180 ms | | ease-out-back (about 3% overshoot) |
| Command palette, `@` popover | 180 ms | 120 ms | `ease.out` / `ease.in` |
| Composer menus' gooey opening | 280 ms | | ease-out-back |

GPUI has no transform for ordinary elements, so Settings' scale is its edges moving in by 1% of
the window on each side while it opens. Reduce motion (Settings › Appearance, saved in app.json,
or Windows' "Show animations" off, or `PRIME_DESKTOP_REDUCED_MOTION=1`) shows every end state at
once.

## The gliding highlight (src/glide.rs)

One helper for the composer's `+` menu and model picker, the context menus, the sidebar's thread
list and Settings' page list. Each row records where it was painted; one background moves to the
hovered row, or rests on the selected one (the active session, the open page, the chosen model).
It lingers 90 ms after the pointer leaves, so the 1 px gaps between rows never flicker.

## Effort (src/effort.rs)

Equal stops, one thumb. Click a level, drag the thumb (it follows the pointer anywhere in the
window and snaps to the nearest level on release), or press ← → while the model popover is open.
The thumb moves at once; the choice goes to Prime Agent as `session/set_config_option`.

## Context menus (src/menu.rs)

- Thread rows: ⋯ on hover, or right-click. Rename, Pin / Unpin, Mark as unread / read, Open in
  File Explorer, Copy › (Session ID once Prime Agent gave one, Working directory, Markdown),
  Archive / Unarchive, then Delete in red, which asks before removing the history file.
- Project rows: right-click. New session here, Open in File Explorer, Copy path, Collapse /
  Expand.
- A › row opens its submenu after 100 ms of hover, at once on click or →. While a submenu is
  open, moving toward it through other rows (inside the triangle from the pointer to the
  submenu's near edge) waits 300 ms before switching, and the switch is dropped once the pointer
  reaches the submenu. ↑↓ move, Enter or Space runs, ← leaves a submenu, Esc closes.
- Menus are flat glass sheets with a 1 px edge and no shadow, and list only actions that work.
  Not offered: Fork (ACP has no clean fork of a session) and Move to project (a session belongs to
  the folder Prime Agent runs in; moving it would break `session/load`).

Names, pins, archive and unread marks are saved in each session's history file (`meta`).
