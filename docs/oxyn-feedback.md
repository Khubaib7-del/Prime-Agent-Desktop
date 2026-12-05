# Oxyn feedback from Prime Agent Desktop (M1)

Notes for the Oxyn maintainers, written while porting Prime Agent Desktop to `oxyn-gpui` at
`dc100259e577069321fb8020f01097ec1d6dc3a7` (free set plus the Pro overlay) on GPUI Zed rev
`6ceb6fee8738274589b59139df27efc191ec2231`. Each item says what we hit, what the app does about it
today, and what we would like upstream. The app never copies Pro source; it only calls Pro APIs
behind `cfg(oxyn_pro)` with free fallbacks.

## 1. Multiline text entry (the big one)

**Gap.** `ImeInput` is single-line. It shapes one `ShapedLine`; with `set_multiline(true)`
Shift+Enter inserts `\n`, but the layout draws a line break as a space (`buf.text.replace('\n', " ")`)
and the field has a fixed 32 px height. `Composer` / `ChatComposerEl` inherit that, so no Oxyn
composer can show a multi-line prompt, grow with it, or move the caret between lines. Up / Down are
not bound at all, so hosts cannot implement "↑ recalls the previous message" without guessing
where the caret is.

**What the app does now.** `src/input.rs` (`PromptInput`) keeps Oxyn's editing model
(`oxyn_core::kit::edit::TextBuffer`) and `ImeInput`'s input-handler plumbing, and adds a wrapped
layout and auto-grow. It is meant to be deleted once Oxyn has the equivalent.

**Proposed design for Oxyn** (`ImeInput` gains a multiline mode, or a sibling `TextAreaInput`):

- **Layout.** Shape with `WindowTextSystem::shape_text(text, font_size, runs, Some(wrap_width), None)`,
  which returns one `WrappedLine` per hard line with its soft-wrap boundaries. Keep the per-hard-line
  byte starts (`start += line.len() + 1`) so byte offsets map to `(line, local offset)`.
- **Height.** Request the element with `window.request_measured_layout`, measuring with the wrap
  width GPUI offers (`known.width` or `AvailableSpace::Definite`), and return
  `line_height * visual_lines.clamp(min_lines, max_lines)`. Measuring in layout (instead of
  remembering last frame's line count) gets the height right on the first frame and when the
  window resizes. Expose `rows(min, max)` (we use 2 and 8).
- **Scrolling.** Past `max_lines`, keep a first-visible visual line, clip paint with
  `with_content_mask`, and keep the caret row inside the window after every edit or move.
- **Geometry.** `WrappedLine::position_for_index` for caret and selection rects (one quad per visual
  row the selection crosses), `WrappedLine::closest_index_for_position` for mouse hits and for Up /
  Down with a remembered goal x. `bounds_for_range` and `character_index_for_point` must subtract the
  scroll offset so the IME candidate window lands on the caret.
- **Keys.** `up` / `down` / `shift-up` / `shift-down` move by visual line; `home` / `end` go to the
  hard line's ends; Enter submits, Shift+Enter inserts a break, Ctrl+Enter submits; paste keeps line
  breaks (normalise `\r\n`).
- **Events.** Emit `RecallPrevious` when Up is pressed on the first visual line and `RecallNext` for
  Down on the last one, so hosts implement history without reading caret geometry.
- **Tests.** `TextBuffer` stays the tested core; add a pure "visual rows for offsets" helper over
  wrap boundaries so line movement is tested without a window.

## 2. Icons are Unicode glyphs

`ButtonEl::icon`, `IconButtonEl` (Pro), `Tab::icon` and many rows map names to characters (`"search"
=> "⌕"`, `"folder" => "▭"`, `"file" => "▯"`). On Windows these come from fallback fonts with uneven
size, weight and baseline, and many have no outline equivalent. There is no SVG icon set in the
repo (`assets/` only has brand marks). **App workaround:** ships Lucide SVGs (ISC) as GPUI assets
and draws every icon with `svg()`; Oxyn parts that take only a glyph name (tab icons, `IconButtonEl`)
are avoided. **Ask:** an `IconSet` asset source (Lucide-style, 1.5 px stroke) plus an icon slot that
takes an `Svg`/`AnyElement` on buttons, tabs, rows and menus.

## 3. Pro menus can't be fed real options

- **`ContextEffortMenuEl` (Pro):** model name, context windows and effort levels are private fields
  filled from demo defaults (`"Atlas 6 Swift"`, `context_options()`, `effort_scale_api()`); only
  `value`, `open`, `theme` and `on_act` are public. There is no way to pass the agent's own list.
  Prime Agent advertises ACP `model` and `thought_level` select options with opaque values
  (`["provider","model-id"]`); showing anything else would be fake data, so the app draws its own
  menu. **Ask:** `ContextEffortMenuEl::new(model, windows, levels)` or a generic
  `options(Vec<OptionGroup { title, rows: Vec<(value, label, detail)>, current }>)`.
- **`ModelPickerMenuEl` (free):** effort is the fixed `Effort::{Low, Medium, High}` enum and the
  Thinking and Web search toggles always render. ACP effort levels are an arbitrary list
  (`off`, `minimal`, `low`, `medium`, `high`, `xhigh`…), and an always-on Web toggle we can't honour
  would be a fake control. **Ask:** level list as data, and hide toggles the host doesn't provide.

## 4. Display-only parts that need callbacks

- **`ApprovalCardEl`:** no decision callback, so it can't answer `session/request_permission`. The
  app draws its own card with the request's own options. **Ask:** `on_decision(Fn(option_id))` with
  options taken from the request.
- **`ToolCallRowEl`:** no `on_click`/expand for output, no icon slot (every kind draws `·`), so
  hosts wrap it and add their own expander. **Ask:** `on_toggle`, `expanded(body)`, `icon(Svg)`.
- **`SubagentTreeEl`:** no `.theme()` setter (always `Theme::DARK`, wrong in light mode) and no row
  press callback.

## 5. `WorkspaceSidebarEl` doesn't fit a coding-agent sidebar

It models SaaS workspaces (name + plan), favourites, flat projects and a storage meter whose default
is `0.38` (a fake value unless the host overrides it). A desktop agent needs a project → sessions
tree with nested, indented rows, an active row, a busy indicator per session and section rows with
icons and shortcuts. **App workaround:** own sidebar. **Ask:** a `ProjectTreeEl` (folders with
nested items, collapse state owned by the host, per-row trailing slot).

## 6. Fonts and sizes are hard-coded

`TimerText` and `ToolCallRowEl` set `font_family("JetBrains Mono")`; `MarkdownEl` and the code block
use the generic `"monospace"`. Neither is guaranteed on Windows (JetBrains Mono isn't installed by
default, and GPUI doesn't resolve generic families everywhere). `MarkdownEl` fixes body text at
14 px. **Ask:** a mono family token with platform fallbacks (Cascadia Mono, Consolas, SF Mono) and a
body size that follows the host's text size.

## 7. Smaller things

- **`MarkdownEl` id:** every instance uses `.id("oxyn-md")`, so two answers in one parent collide;
  hosts must wrap each in a unique id. Inline runs render as flex-wrapped `div`s per run, so a long
  run wraps as a block instead of flowing; code blocks have no copy button (only the separate
  `CodeBlockEl`).
- **Tooltips:** `TooltipEl` (Pro) is `RenderOnce`, but GPUI's `.tooltip()` wants an `AnyView`, so
  every host writes a wrapper view. **Ask:** `oxyn_gpui::tooltip(text, shortcut) -> impl Fn(&mut
  Window, &mut App) -> AnyView`.
- **Theming:** custom themes need const array writes over `Theme::colors`. **Ask:** a
  `Theme::with(&[(ColorRole, Color)])` const builder (the app has one in `src/theme.rs`). Elements
  silently default to `Theme::DARK` when a host forgets `.theme()`.
- **Honest states in run models:** `AgentState::Cancelled { after }` requires a duration and `Done`
  draws "Returned · {result}". Prime Agent's subagent roster has a status but no duration, so a
  cancelled child can't be shown without inventing "Interrupted after 0s". **Ask:**
  `Option<Duration>` there.
- **`ShimmerText` / `TimerText`:** both need host-side models (`Shimmer` with `update` + `paint`,
  `TimerView` usually from `timer_view(state, meter, pack)`). A small `ShimmerText::live(text, now)`
  and `TimerText::elapsed(duration)` would cover the common case.
- **`TabsEl::on_select`** takes `Fn(usize, …)` while GPUI listeners pass `&T`; it can't take
  `cx.listener(..)` directly. Worth documenting.
- **Pro coverage on Windows:** Oxyn's CI builds the GPUI example on Linux only; this app's Windows
  CI is the first Windows build of `oxyn-gpui` we know of. No Windows-specific breakage so far.

## Found while building the brand, icons and streaming pass (2026-12-04)

- `MarkdownEl` re-parses the whole message on every render, and its block renderer is private, so apps can't draw cached or incrementally parsed blocks. Proposal: expose the block renderer and an incremental parser (re-parse only the open tail block).
- No tail-following, virtualised thread component. Agent apps all need one (pinned to latest unless the user scrolls up).
- No reduced-motion detection; `ShimmerText` needs a redraw every frame. Proposal: a shared motion setting read from the OS, and timer-driven shimmer.
- `CommandPaletteEl` draws ⌕ and ⌘ as glyphs (⌘ is wrong on Windows), has no real text input, and has no icon slot per command.

## Found while making the empty-state butterfly fly (2026-12-04)

- **No transforms beyond `Svg::with_transformation`.** GPUI's transform is scale + rotate + translate about the element's centre, for `svg()` only (divs and images can't be transformed), with no skew or perspective. A faux-3D wing fold had to be a horizontal scale about an offset pivot (the host solves the translation that keeps the pivot fixed) plus a little vertical stretch. **Ask:** an `oxyn_gpui` transform helper that takes a pivot (`pivot`, `scale`, `rotate`), and, if GPUI ever grows it, skew for fold effects.
- **Springs are tokens, not integrators.** `spring.snap/soft/follow/calm` give nominal t95 durations for tools without spring support; there is no stepper, so impulse-driven motion (a wingbeat kick, gravity, drag) is host code (`src/flight.rs`: fixed-step semi-implicit Euler, frame-rate independent). **Ask:** a small deterministic `Spring { stiffness, damping }` stepper with `impulse(v)` and a fixed-step accumulator in `oxyn-core`, unit-testable like `MotionClock`.
- **`MotionClock` isn't wired to GPUI window state.** It knows focused / unfocused / hidden and per-kind rate caps, but the host must feed it the window state and drive frames itself; this app requests frames directly while the empty state is drawn. **Ask:** an `oxyn_gpui` adapter that reads GPUI's window activation/visibility into `MotionClock` and requests frames per `next_frame_in`, plus the OS reduced-motion read (asked above).
- **Brand marks are single paths.** `brand_mark` draws a whole SVG; animating parts of a mark (wings, layers) meant splitting the app's SVG into per-layer files sharing one viewBox. **Ask:** let `brand_mark` take a layer / element id so one asset can be drawn in parts.

## Found while building the command palette and `@` mentions (2026-12-04)

- **`ImeInput` reused for the palette query, and it fits.** Bare mode + `set_theme` + `ImeEvent::Changed/Enter` was all the palette needed, and its Tab / Escape actions propagate when there is no ghost, so a host context above it can bind them. Two rough edges: the theme is `&'static Theme` (hosts with runtime themes must keep statics), and there is no `focus_in_on_open` / select-all helper for "reopen with the last query selected".
- **`CommandPaletteEl` still can't be used as is** (see above: glyph icons, ⌘ hints, no input). The model, `primitives::command::Palette`, carried the whole behaviour (fuzzy ranking, sections, Tab between groups, recents). Gaps in the model: `Escape` clears the query before closing (two presses; most desktop palettes close on one, so the app overrides it); `search` hides every non-suggested item when the query is empty, so a host that wants "recent sessions" visible must mark them `suggested`; the match ranges are char indices while GPUI's `StyledText` highlights take byte ranges (the app converts). **Ask:** an `escape_closes` flag, a per-group "show N when empty", and byte ranges (or a helper) next to `Hit::ranges`.
- **No mention text field.** `composer::parts` has the right pure pieces (`active_token`, `accept`, `pills`, `rank`), but nothing in `oxyn-gpui` draws a token as an atomic chip inside an editable field (the app's own `PromptInput` paints rounded fills behind registered tokens and deletes a chip with one Backspace). `pills` matches any `@word` against a list split on spaces, so it misses paths with spaces and tokens followed by punctuation. **Ask:** chip ranges in the multiline input (alongside item 1), and a range-based `pills`.
- **`composer::parts::rank` is prefix/substring only**, and `composer::model::fuzzy` is greedy subsequence on a flat name. Neither knows paths (file name first, then directories; shallower wins; `src/ui/` as a folder query). The app has its own path ranker (`src/mention.rs`). **Ask:** a `rank_paths` in `oxyn-core` with match positions.
- **No file source for mentions.** A workspace index (Git-aware listing, `.gitignore` fallback, entry cap, background build, staleness) is every coding-agent app's job; it lives in the app for now. Possibly out of Oxyn's scope, but a `MentionSource` trait the popover can query would let Oxyn ship the popover itself.
- **No overlay enter/exit motion.** The palette and popover fade and rise with a small host-side `Reveal` (eases from wherever it is, `dur.base` + `ease.out` in, `dur.fast` + `ease.in` out, jumps under reduced motion). GPUI's `with_animation` can't play an exit because the element is gone. **Ask:** a presence helper in `oxyn-gpui` that keeps a closing overlay drawn until its exit finishes.
- **`ScrollHandle::scroll_to_item` counts children, headers included.** Keyboard movement in a sectioned list needs the host to map row → child index. A sectioned list element that scrolls its active row into view would remove that.

## Found while building Settings › Providers (2026-12-04)

- **The settings screens are sample-only.** `SettingsEl`, `ModelsSettingsEl`, `SecuritySettingsEl`, `ApiKeysWebhooksEl` and the rest of `kit/setscr*.rs` draw `oxyn_core::kit::setscr` demo data (`DEFAULT_MODELS`, `PERSON`, …) chosen by `ScreenState` and an `extra` string; a host can't pass its own pages, rows or values, only receive `on_act` ids. The settings shell layout (Back to app, page list, centred 696 px column, grouped cards) is exactly what desktop agents need, so the app rebuilt it by hand (`src/settings.rs`). **Ask:** expose the pieces as data-driven parts: `SettingsShellEl { pages, active, on_page, back }`, `SettingsCardEl` (titled group with hairline-separated rows) and `SettingsRowEl { icon/logo slot, title, description, status slot, trailing actions slot, expandable body }`.
- **No masked text input.** `ImeInput` draws its text in the clear and Ctrl+C copies it out; Pro's `PasswordFieldEl` only draws a value the host already holds (no editing, glyph eye `⊘`/`◉`). An API-key field needs: dots instead of text, paste, no copy/cut, a length readout, and wipe on drop. The app has a small `SecretInput` (`src/secret_input.rs`). **Ask:** `ImeInput::set_masked(true)` (draw `•`, disable copy/cut, report length) or a `SecretFieldEl` entity.
- **`SelectEl` is display-only.** It takes a `Select` model and a label but has no click / choose callback and no `.theme()` setter, so it can't be a real dropdown in a themed app; the default-model picker is an app-drawn inline list. **Ask:** `on_toggle`, `on_choose(value)` and `theme`, plus a max height with scrolling for long lists (OpenRouter lists 300+ models).
- **`ButtonEl` loading needs the host to request frames.** `.loading(None, now)` draws a spinner frozen at `now` unless the host keeps calling `window.request_animation_frame()` while it is loading. **Ask:** have the spinner request its own frames while drawn.
- **No logos for several model providers.** The brand set has OpenAI and Anthropic but no OpenRouter, Subquadratic / SubQ or Prime Intellect mark. *Resolved in the app by `assets/brands/` (see below), not upstream.*
- **`MonogramEl` (Pro) has no theme setter** (it always draws with `Theme::DARK`), so the app draws its own monogram tile.

## Found while making popovers glass and the title bar native (2026-12-04)

- **No glass surface in `oxyn-gpui` (free or Pro).** We searched both sets (and the Pro repo) for glass, blur, frost, acrylic, backdrop and Mica. Oxyn has the token (`semantic.blur.lg`, "Glass surfaces (composer/desktop)") and Dioxus-only uses (the display-comfort sample's frosted panel, `composer-input/liquid-glass` and `token-chip/glass` in the specs, the context-tide card), but no GPUI popover, menu or panel that is glass. The app draws its own (`src/glass.rs`): translucent fill (91 % dark / 86 % light) with a top sheen gradient, 1 px outer hairline, a 1 px inner rim plus a brighter top lip as inset `BoxShadow`s, a two-layer soft shadow and a 128 px grain tile. **Ask:** a `GlassSurface` (or a `glass` variant on `PopoverEl` / menus / `CommandPaletteEl`) built from the tokens, with a "reduce transparency" switch that makes it solid (the display-comfort spec already describes that behaviour).
- **GPUI has no backdrop blur for elements at this Zed rev.** `semantic.blur.*` has nothing to bind to: there is no element-level backdrop filter, and the window-level backdrops (`WindowBackgroundAppearance::Blurred`, `MicaBackdrop`, `MicaAltBackdrop` on Windows 11) blur the desktop behind the window, not the app's content under a popover, so they do not give in-app glass. Using Mica for the window would also mean every surface going translucent. The app approximates (opacity high enough that what is behind reads as a ghost, grain over it). **Ask (upstream GPUI, or Oxyn's fork if it carries one):** a backdrop-blur primitive (a `backdrop_blur(radius)` style that samples the already-drawn scene under the element's bounds); until then, document the approximation recipe with the token.
- **resvg in GPUI is built without its `filter` feature**, so SVG `feTurbulence` grain (the usual CSS-free noise) renders nothing; the grain tile is 900 explicit 1 px specks. Worth noting for any Oxyn asset that relies on SVG filters.
- **Popover placement is host code.** `anchored()` flips around a point, so a popover anchored inside the composer flipped or snapped *over* the composer on small windows (the model and `+` menus covered it). The app records the composer's painted bounds (a `canvas` probe) and places each popover above it, below it, or capped and scrolling on the roomier side (`glass::place`, unit tested). **Ask:** an Oxyn popover that takes a target rect and a preferred side, never overlaps the target, and caps its own height (GPUI's newer `anchored().attach(target, corner)` covers the flip, not the cap).
- **No window chrome component.** No caption-button set (minimise / maximise-restore / close) or title-bar drag region in `oxyn-gpui`; Zed's own lives in its `platform_title_bar` crate, which depends on Zed's `ui`. The app draws them (`src/caption.rs`): 46 x 32 hit areas, 10 px line glyphs, Windows-11 red close hover, `WindowControlArea::{Min, Max, Close}` so Windows handles the clicks and shows snap layouts on maximise, `WindowControlArea::Drag` on empty top-bar space. **Ask:** an `oxyn-gpui` `WindowControls` + `TitleBar` (Windows caption buttons, macOS traffic-light inset, Linux client decorations) themed from the tokens.

## Found while building the right pane's tabs (2026-12-04)

- **`TabsEl` drops the tab icon.** `Tab` has an `icon` field ("Oxyn plus: icon name") but `TabsEl` never draws it, so a MiniMax-style strip (icon + label per tab) can't come from it. **Ask:** draw `icon` through the host's icon source (or a `Fn(&str) -> AnyElement` slot), the way `brand_icon` resolves marks.
- **`TabsEl` close is a text `×`, always visible.** No hover-only close on unselected tabs, no hit-area sizing, no tooltip, and the close handler can't stop the click from also selecting the tab (the app stops propagation itself). **Ask:** a close slot that is an icon button, shown on hover / selection, with its own `stop_propagation`.
- **No drag to reorder in `TabsEl`**, though the model has `Tabs::reorder`. The app wires GPUI `on_drag` / `drag_over` / `on_drop` per tab with a small drag preview. **Ask:** `TabsEl::on_reorder(from, to)` with the drag preview and drop indicator built in.
- **No middle-click close, no overflow handling.** `overflow_edges` exists in the model but no element uses it; the app's strip scrolls sideways. **Ask:** a scrolling strip with the edge fades / buttons `overflow_edges` describes.
- **The pill variant's sunken track and bordered selected pill don't match MiniMax** (flat strip, selected tab a soft raised pill, no track). **Ask:** a `flat` variant.
- **No "add tab" menu with pinning.** MiniMax's `+` menu ("Commonly used" with Edit / Done pinning, then More, shortcuts and disabled "coming soon" rows) is drawn by the app on its glass surface. **Ask:** a `TabLauncherMenu` model (pinned / rest groups, enabled, shortcut) next to `Tabs`.
- **Pro's `TermTabsEl` is hard-coded dark** (`0x0d0f12` etc., no theme) and terminal-specific, so it couldn't be reused for a general strip.
- **Used:** `oxyn_core::primitives::layout::Tabs` carries the pane's open / select / close / reorder behaviour (closing the shown tab passes to its right neighbour, else its left), so the app's tab model is a thin serialisable wrapper over it (`src/pane_tabs.rs`).

## Found while switching every third-party brand to official colour logos (2026-12-04)

App rule now: wherever a third-party brand appears (providers, services, MCP servers, plugins, IDEs) the app draws the brand's original full-colour logo, never a monogram or tinted glyph. Oxyn covers part of that, so the app ships its own set for the rest (`assets/brands/`, served by `src/brands.rs`; sources and trademark note in `assets/brands/README.md`). Where the app has no file it falls back to Oxyn's `brand_mark` (colour) rather than `brand_icon(…, false)` (tinted), which the composer used before.

- **Missing brands.** Not in `oxyn-core` `brand.rs`: Subquadratic / SubQ, Prime Intellect, OpenRouter, Visual Studio Code, Model Context Protocol (plus `together`, `fireworks`, `cerebras` asked earlier). Agent apps need IDE (VS Code, JetBrains), forge and MCP marks as much as model-provider marks.
- **Marks are redraws, not the owners' files.** Every entry's `source` is `LobeIcons`, `SimpleIcons` or `Oxyn`, so shapes and colours are third-party approximations of the brand kits (OpenAI's Blossom, for example, is LobeIcons' 24 px redraw, not `openai-logos.zip`). **Ask:** take marks from the owners' brand / press kits where they publish one, and record the source URL and guideline URL per entry.
- **Only 28 brands have a multi-colour body (`COLOURED`).** The rest are one path tinted with `hex`, or with black / white ink when `display_hex()` rejects a near-black or near-white colour. That turns Anthropic into generic black / white instead of its official Ivory `#FAF9F5` / Slate `#141413`, and gives no way to carry an owner's own light and dark variants (OpenRouter's violet `#7624F4` on light, lime `#C8FF00` on dark). **Ask:** per-brand `on_dark` / `on_light` bodies, used by `brand_mark` according to the theme.
- **`img()` rasterises SVG at its intrinsic size x 2** (`ImageAssetLoader` → `render_single_frame(bytes, 1.0)`), not at the drawn size. `brand-color/<id>.svg` has no width / height, so it rasterises from its 24-unit viewBox (48 px) whatever size `brand_mark` is asked for: blurry above 24 px, heavy downsampling at 12 px. The app's files declare 32 x 32 and the asset source rewrites the root size per call (`brands/<file>.svg@<px>`) so the raster is always 2x the drawn size. **Ask:** the same in `brand_mark` (or render at the window's scale factor).
- **No guideline metadata.** A registry entry could say whether a container tile is allowed and the minimum clear space, so hosts follow each owner's rules without re-reading every brand kit.

## Found while building the Subagents pane (2026-12-04)

The pane is app-drawn (`src/shell.rs` `subagents_view`); Oxyn's run components didn't fit yet. It
still uses `TimerText` for each child's elapsed time.

- **`SubagentTreeEl` has no `.theme()`** and always draws `Theme::DARK`, so it breaks Prime light.
  Every kit element made by the `el!` macro has the same gap: `AgentTrailEl`, `FlowStepperEl`, and
  Pro's `ActivityFeedEl`, `AgentTreeEl`, `FleetEl`, `OrchestratorEl`. **Ask:** `.theme()` on every
  run element, like `ToolCallRowEl`.
- **`SubagentTreeEl` rows are fixed:** a braille spinner (no soft pulsing dot option), identity
  colour squares (no monochrome variant), one 32 px line per node with no second line for a task
  or last activity, and no row click, expand slot or per-row action ("Show in transcript"). The
  `collapsed` set folds children of a node, not a node's own details. **Ask:** an `on_select(id)`
  and an expandable detail slot per row, a `Mark::PulseDot` status mark that honours reduced
  motion, and a monochrome variant.
- **`AgentNode` wants things ACP may not have.** `RunGraph::view` formats elapsed only from
  `started` / `ended` and `AgentState::Done { elapsed, waited }` needs durations; Prime Agent's
  ACP rows carry neither (the app times what it saw itself and shows nothing for a replayed
  child). `Option<Duration>` in `Done` / `Cancelled` would let hosts stay honest (also asked
  above).
- **No trail model for non-step events.** `AgentTrailEl` takes `Trail` steps with states; a
  subagent's trail here is status changes and parent messages with time offsets. Pro's
  `ActivityFeedEl` is a notification feed (an "Activity" heading, "Mark all read", day groups,
  unread dots), not an event list for one agent. **Ask:** a plain event-list element with
  `(mark, text, trailing)` rows and theme support.

## Found while matching MiniMax's layout and settings (2026-12-04)

- **Drop shadows can't be turned off.** Pro's `TooltipEl` (`primitives/pro.rs`, `shadow_lg`), the
  shared `menu_rows` surface, the composer's popover (`composer.rs`) and several kit screens
  (`chatfid`, `chatscr`, `apps`, `arcscr`) hard-code `shadow_lg`. The app now draws its own
  tooltip in every build and every popover as a flat surface in a 1 px border, because the user
  wants no shadows at all. **Ask:** an `elevation` token (or `.shadow(false)`) on overlay parts,
  and a theme-level "flat overlays" switch that `SurfaceOverlay` parts honour.
- **No settings primitives.** MiniMax's settings are rows (title, muted description, control on
  the right) inside grouped rounded cards, with a grouped page list and a settings search. Oxyn's
  settings screens are sample-data screens; the app builds rows, cards, the page list, a switch,
  keycaps and theme preview tiles itself (`src/settings.rs`). **Ask:** `SettingsRow`,
  `SettingsCard`, `SettingsNav { groups, search }`, `Switch`, and an appearance `ThemeTile`, all
  themeable.
- **No model-catalog model.** Hosts that let a user browse a provider's models need the same
  pieces: a parsed model with display name, context window and a category (chat, reasoning,
  vision, code, embedding, image, audio, video, moderation), where the category came from
  (API metadata vs. a name guess), grouping, search, per-model enable state. The app has its own
  (`src/model_catalog.rs`). **Ask:** an `oxyn_core::models` module with that shape and a
  `ModelListEl` (grouped, collapsible, per-row switch, "guessed" marker).
- **No window title-strip part.** The app draws the strip across the window (mark, sidebar
  toggle, search; drag space; caption buttons at the right end) and keeps the conversation header
  and the right pane's tab row on one row under it. **Ask:** a `TitleStrip` with leading / trailing
  slots and the Windows caption buttons built in.

## Found while building the composer controls, approval cards and the Context tab (2026-12-04)

Every part below was app-drawn in the end; the free-set elements were read in Oxyn's public
source at `dc10025`, Pro ones only by name (their source is not in this repository and must not
be).

- **`ModelPickerMenuEl` is a whole demo composer, not a picker.** It renders its own card with an
  "Ask anything…" placeholder and a dead send button, positions its menu at a fixed `top: 84px`
  with `shadow_lg`, uses emoji glyphs (💡, 🌐), and its rows need speed / quality / cost ratings
  that no provider API gives (we would have to invent them, so "Varies" everywhere). **Ask:** a
  `ModelPill` trigger and a `ModelMenu { groups, effort }` popover body, separately, with brand
  logos per row, no ratings unless given, an effort segment row, a theme setter, and no shadow.
- **`ModelMenuEl` / `RunControlsEl` / `FileDropzoneEl` hard-code `Theme::DARK` and fixed widths**
  (300, 520, 420 px) with no theme setter; `RunControlsEl` is a 520 px run panel (prompt,
  steering segments, queue, mode tags), not a send / stop control. **Ask:** `.theme()` on every
  element, width from the parent, and a plain `SendStopButton { busy, enabled }`.
- **`ApprovalCardEl` / `ApprovalPagerEl` can't answer.** The card's Allow / Deny buttons have no
  click handler (`hitl.rs`), only the pager's prev / next / allow-all / deny-all report; both are
  dark-only, the card's details are `(key, value)` strings, so a command or a diff has to be
  flattened first. **Ask:** `on_decision(Decision)` on the card, a body slot (or `Command`,
  `Files { path, added, removed }`, `Url` variants), option kinds mapped from ACP
  (`allow_once`, `allow_always`, `reject_once`, `reject_always`), and `.theme()`.
- **`CodeBlockEl` asks for the font family `"monospace"`,** which Windows doesn't resolve (the app
  uses Consolas everywhere for that reason), and always draws a 36 px header. **Ask:** a mono
  family token and an optional header.
- **Gooey parts are Pro-only and fused.** The user wants the gooey only as the opening effect,
  with the open menu keeping a visible gap from the composer. GPUI has no blur / threshold
  filter, so the app approximates the goo with a size-and-radius morph from a small drop
  (`motion::gooey`). **Ask:** a gooey *opening* transition usable on any popover, ending detached.
- **Context meter models are good; the elements aren't usable from real data.** `oxyn_core::
  composer::context` (usage, thresholds, levels, grid) is exactly right and the app uses it; but
  `ContextTreemapEl` defaults to demo blocks, `ContextGridEl` / `ContextBarEl` /
  `ContextEffortMenuEl` are Pro, and none has a state for "the engine reports nothing"
  (`ContextLevel::Unknown` exists in the model but the elements draw a filled demo). **Ask:** an
  unknown / not-reported state drawn as such (e.g. a dashed track), and a ring element with a
  size prop for composer rows.
- **Appearance: models public, elements Pro, nothing wires a host.** `themefid` (swatches,
  accents, densities, backdrops, comfort switches) is public and the app reads its lists; the
  elements (`ThemeGridEl`, `AccentDensityEl`, `BackgroundPickerEl`, `DisplayComfortEl`) are Pro.
  More importantly, Oxyn tokens have no density scale and accents don't flow into `Theme`, so a
  host can't apply them without overriding colours by hand (the app overrides `accent` and
  `on_accent` in its own palette). **Ask:** `Theme::with_accent(hex)` that derives
  `AccentSolid` / `FgOnAccent` / hover / pressed, and density tokens (row, padding, gap).
- **Shadows removed:** none newly; every new surface here (menus, approval card, strip chips,
  Context cards) is drawn flat with a 1 px border.
