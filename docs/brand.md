# Brand: the butterfly and how it moves

## Source

The mark is Prime Agent's butterfly. `assets/brand/prime-butterfly.svg` (white) and
`prime-butterfly-black.svg` are copied unchanged from
[PrimeIntellect-ai/prime-agent](https://github.com/PrimeIntellect-ai/prime-agent) `assets/brand/`
(last present before the Rust port, commit `39bc99a9^`; MIT, © Prime Intellect). Those are the only
variants upstream ships; its "compact" butterfly is a 7-row text rendering of the same SVG, not a
separate drawing. The mark identifies Prime Agent; this project is not affiliated with Prime
Intellect.

Files derived here:

- `prime-mark.svg`: the same two paths with `fill="currentColor"` and the viewBox cropped to the
  mark (178 x 114), so GPUI can tint it and size it by height. Used in the sidebar header and the
  collapsed-sidebar header (static).
- `prime-mark-fore.svg` / `prime-mark-hind.svg`: those two paths split one per file with the same
  viewBox (the first is the body and forewings, the second the hindwing), so the empty state can
  draw them as two layers that beat slightly out of phase. Stacked unmoved they are exactly
  `prime-mark.svg`.
- `prime-agent.ico`: the white mark on a `#161616` rounded square, 16 to 256 px. `build.rs` embeds
  it on Windows as icon resource 1, which GPUI loads for the window and taskbar and Explorer shows
  for the exe.
- `diamond*.svg`: the working pulse, drawn here.

## What the terminal UI does

Studied in the prime-agent repo: `crates/pa-tui/src/onboarding.rs`, `crates/pa-tui/src/chat.rs`,
`crates/pa-tui/src/chrome.rs`, and the TS originals `prime-onboarding-splash.ts`,
`theme/working-icon.ts`, `themes/prime-logo.ts` and `scripts/render-logo.py`.

1. **First-run splash ("lab field").** The compact butterfly (7 rows x 22 columns of quadrant
   block characters rendered from the SVG) sits still at column 5 while a field of dots, contour
   dashes, scan bars and particle traces advances around it every 120 ms. The desktop no longer
   ports this (see below).
2. **Session splash.** The same compact butterfly, static, beside version, model and folder.
3. **Working pulse.** `◇ ◈ ◆ ◈` every 250 ms, the shared "still working" marker on running agents,
   tools and subagents.

## What the desktop does

- **The empty state's butterfly flies.** No field around it: the mark itself is alive. It is drawn
  72 px tall above the welcome line, as the two layers above, each a GPUI `svg()` with
  `with_transformation` (scale about the centre, rotate, translate; the hitbox and layout don't
  move, and the box leaves 14 px of room on every side for the bob).
  - *Wing beat.* GPUI's transform has no skew or perspective, so the fold is a horizontal scale
    about the body axis (the waist where the forewings meet, 41 % across and 47 % down the mark),
    with 12 % vertical stretch per unit of fold for a hint of perspective. The mark is
    asymmetric (a three-quarter view), so it can't be split into mirrored left and right wings;
    instead the forewing and hindwing paths fold about the same axis, the hindwing following
    through a 35 ms low-pass and folding 80 % as far. Beats come in bursts of 2 or 3, each
    0.26 s ± 12 %: wings fold to 0.50 to 0.62 of their width over the first 55 % (upstroke), then
    snap open (downstroke). Between bursts it glides 0.55 to 1.35 s, wings open and breathing by
    4 %.
  - *Physics* (`src/flight.rs`). Fixed 4 ms steps of semi-implicit Euler on the vertical offset,
    fed by real elapsed time (gaps over 100 ms are cut), so it moves the same at any frame rate
    and, from its fixed seed, the same every launch. Gravity 240 px/s², drag 2.6 /s, a spring of
    34 /s² toward the hover point (ω ≈ 5.8 rad/s, damping ratio ≈ 0.22), and an upward impulse of
    42 px/s ± 15 % at the start of each downstroke. The hover point sits as far below centre as
    the beats lift it on average (about 2 px), so it hovers at centre, rising through a burst and
    sinking through a glide, about ±6 px; a tanh soft limit caps it at ±14 px. Tilt follows
    vertical speed (0.0018 rad per px/s, at most 0.1 rad, 150 ms lag): nose up rising, down
    sinking. A slow two-sine sway of under 2 px moves it sideways.
  - It advances only while the empty state is on screen: the shell asks for animation frames
    while it draws it and stops when a session has turns (or the window isn't drawing), resuming
    without a jump.
- The working pulse is the TUI's four-frame, 250 ms sequence, drawn as vector diamonds, on the
  live run row and on busy sessions in the sidebar, redrawn by a 125 ms timer while a run is live.
- Reduced motion (Windows "Show animations in Windows" off, or
  `PRIME_DESKTOP_REDUCED_MOTION=1`): the butterfly is the static mark (no frames are requested),
  the pulse holds on `◆`, the shimmer is off, and run timers update once a second.

Not ported: the onboarding flow itself (Prime Intellect login, trace opt-in); the desktop has no
first-run flow yet.

## Third-party logos

Other companies' marks (model providers, IDEs, GitHub, MCP) are not part of this brand. They live
in `assets/brands/` in their owners' official colours, with sources and the trademark note in
`assets/brands/README.md`, and are drawn through `src/brands.rs`.
