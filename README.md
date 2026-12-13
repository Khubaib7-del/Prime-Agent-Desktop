<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/prime-butterfly.svg">
    <img src="assets/brand/prime-butterfly-black.svg" alt="Prime Agent butterfly" width="96">
  </picture>
</p>

# Prime Agent Desktop

A native Windows client for [Prime Agent](https://github.com/PrimeIntellect-ai/prime-agent),
written in Rust with [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui). It starts
the `prime-agent` executable and talks to it over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP)
on stdio. Everything the window shows about a run comes from ACP events; the app never invents
agent activity.

<p align="center">
  <a href="https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest/download/PrimeAgentDesktop-Setup-x64.exe"><img src="https://img.shields.io/badge/Download%20for%20Windows-installer%20(x64)-000000?style=for-the-badge&logo=windows&logoColor=white" alt="Download for Windows"></a>
  <br>
  <a href="https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest">All downloads and release notes</a> ·
  <a href="https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest/download/PrimeAgentDesktop-windows-x64.zip">Portable zip</a>
</p>

## Download

Get the latest release for Windows 10 or 11 (x64):

- **Installer:** [`PrimeAgentDesktop-Setup-x64.exe`](https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest/download/PrimeAgentDesktop-Setup-x64.exe)
  installs for your user (no admin prompt), with a Start-menu shortcut and an uninstaller in
  Settings › Apps.
- **Portable:** [`PrimeAgentDesktop-windows-x64.zip`](https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest/download/PrimeAgentDesktop-windows-x64.zip):
  unzip anywhere and run `prime-agent-desktop.exe`.
- `SHA256SUMS.txt` on the [release page](https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest)
  has the checksums.

The links always point at the newest release:
`https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest/download/<file>`.

**Prime Agent is included.** Both downloads bundle the Prime Agent engine (Prime Intellect's
official Windows build, MIT licence) and [uv](https://github.com/astral-sh/uv), which Prime Agent
uses to set up its Python kernel, so there is nothing else to install. Add a provider key in
Settings › Providers (Ctrl+,) and open a folder (Ctrl+O). The first session needs the internet
once while Prime Agent sets up its kernel.

**Windows SmartScreen.** The exe is not code-signed yet, so Windows may say "Windows protected
your PC". Choose **More info → Run anyway**.

![Prime Agent Desktop: a session with the Subagents tab open](docs/screenshots/main-window.png)

| Composer with attachments | Model and effort picker | Settings › Providers |
| --- | --- | --- |
| ![Attachment strip with file-type icons](docs/screenshots/composer-attachments.png) | ![Model list grouped by provider, Effort row](docs/screenshots/model-picker.png) | ![Providers page](docs/screenshots/settings.png) |

Screenshots from Windows CI, 2026-12-05 (v1.2.0).

## Highlights (v1.3.6, released 2026-12-13)

- **App MCP tool bus, Prime Agent v0.10.8, permissions & UI motion polish** (new in 1.3.6): bundles `prime-agent` `v0.10.8` with real `U10` ACP `usage_update` token and cost tracking (`grid(20, 5)` Context inspector), adds the first-party loopback HTTP `pad-core::app_mcp` server (`plan_*`, `ask_user`, `settings_*`, `workspace_info`, jailed `fs_*` / `artifact_read`) paired with composer Mode (`Code` / `Plan` / `Architect` / `Debug` / `Ask`) and Permission (`Ask` / `Auto-edit` / `Read-only` / `Full auto`) pills, a live collapsible Plan card, `DockPrompt`, and a 10s Settings Undo toast, fixes PR #23 partial hunk/file revert `Undo blocked` conflicts with a pre-turn `TurnStart` snapshot gate, adds UTF-8 `Ctrl+Backspace` / `Ctrl+Delete` / Undo-Redo plus visual Table Paste Cards, Large Text chips, and screenshot/Explorer paste, fixes dark-mode monochrome contrast and expandable live/completed command drawers (`Consolas` mono + Markdown Table `Copy` + unique `chevron-left` icon), and upgrades popovers, Settings transitions, and toggle switches with reverse close animations and spring rectangular sliding-bar toggles.
- **Shadow-Git checkpoints, per-turn diffs, safe Undo & response bar cleanup** (1.3.5): captures private bare-repo snapshots before and after each turn (including non-Git folders and Python-cell side effects) without touching the user's `.git` repository, adds a `Working tree` | `Turn changes` Review tab with per-file and per-hunk revert plus conflict-checked Undo/Redo, surfaces a compact per-turn file-change summary card in chat, and streamlines response and prompt action bars into minimalist icon buttons with a `⋯` overflow menu.
- **ACP client, connection recovery & message chrome** (1.3.4): replaces the single-loop client with typed `pad-core::acp` events, `session/load` replay, `session/list` engine-and-local merge, and an offline `pad-fake-engine` Windows CI suite; keeps active turns alive across transient drops with visual `Reconnecting…` indicators and `Reconnect now`; launches on one clean `New session` without duplicate ghost chats; starts the right pane empty with a working center `+` and quick-open pills; and adds user/assistant Copy (`✓ Copied`), inline prompt Edit with a `Prompt edited` divider, WhatsApp-style Reply/Quote, Retry, and `.md` / language-matched code file Export.
- **Kernel, UI & session stability** (1.3.3): disables Inno Setup `RedirectionGuard` so Windows `uv` trampolines spawn Python cleanly without access errors, switches kernel readiness to a real Python execution probe with session cleanup, replaces GPUI sidebar hover/active flicker with spring-eased glide and steady active rows, adds atomic debounced session & layout persistence with full per-chat state isolation, and adds a right-edge Turn-Tick Navigation Rail for jumping between turns.
- **Kernel & daemon reliability** (1.3.2): extracts the GPUI-free `crates/pad-core`
  backend, bootstraps bundled `uv.exe` to `~/.local/bin/uv.exe` when missing from `PATH` so
  detached `prime-agent` daemon workers find it cleanly, repairs pre-epoch timestamps in both
  `prime-agent-runtime/` and built-in `skills/`, adds `.cmd` launcher fallback and orphan tool
  closure, captures a 64 KB redacted stderr ring on disconnects, and adds **Settings › Connection ›
  Check tools / Repair kernel**.
- **Tool-call reliability** (1.3.1): fixes pre-epoch timestamps on bundled Prime Agent
  runtime files that broke `uv` in positive UTC offsets, shows real tool errors inline instead of
  generic text, and adds a **Retry** button on failed turns.

- **Motion and menus** (new in 1.3.0): Settings opens and closes with motion, a gliding highlight in
  lists and menus, a draggable effort slider, hover submenus, right-click menus on projects, and a
  chat-row menu (Rename, Pin, Mark unread, Open in File Explorer, Copy, Archive, Delete). Reduce
  motion lives in Settings › Appearance.

- **Composer** with attachments (images as thumbnails, other files with their kind's icon and a
  type badge, links), `+` and `@` popovers, a model pill and a context ring.
- **Popover toggles** that behave the same everywhere: click opens, a second click or Esc closes.
- **Model and effort** from what Prime Agent advertises, grouped by provider with official logos.
- **Providers** including SubQ, Prime Inference, OpenAI, Anthropic, OpenRouter and any
  OpenAI-compatible endpoint; keys live only in Windows Credential Manager.
- **Right pane tabs**: Review (Git changes), Subagents (live from ACP frames), Context, Files.
- **Settings**, full-window, including every keyboard shortcut.
- **In-app updates** checked against GitHub Releases and verified with SHA-256, and a per-user
  **installer** that bundles the Prime Agent engine.

## Updates

Install once; after that the app updates itself (from 1.2.0 on).

- At start-up and every six hours the app reads this repository's latest GitHub Release (the
  public API, no token) and compares its tag with its own version as semver. Without a network,
  nothing happens and nothing is shown.
- When a newer release is out, an **Update** pill appears in the title bar beside the window
  buttons. Click it: the installer (`PrimeAgentDesktop-Setup-x64.exe`) downloads to
  `%TEMP%\PrimeAgentDesktop-update\<tag>\` with its real progress in the pill, and its SHA-256 is
  checked against the release's `SHA256SUMS.txt`. Only then does the pill say **Restart to
  update**; clicking that runs the installer silently (Inno Setup `/SILENT /SUPPRESSMSGBOXES
  /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1`, its progress window only), closes the app and
  starts the new version when it is done.
- A failed download or checksum shows **Update failed · Retry**, with the reason in its tooltip.
- Settings › General › About shows the version, the update state, when it last checked, a
  **Check for updates** button and **Check for updates automatically** (on by default, saved in
  `app.json`).

The portable zip checks too, but its update installs the per-user installed version.

## What works today

- **Sessions and projects.** Open a folder (Ctrl+O) to start a session in it; the sidebar groups
  sessions under their project folders. New session (Ctrl+N), collapsible sidebar (Ctrl+B).
  Settled sessions are saved under `%LOCALAPPDATA%\Prime Agent Desktop\sessions` and resume
  through ACP `session/load`.
- **Thread menu.** Hover a session for its ⋯ button, or right-click it: Rename (inline), Pin /
  Unpin (a Pinned section at the top), Mark as unread, Open in File Explorer, Copy › (Session ID,
  Working directory, the transcript as Markdown), Archive (a collapsed Archived section at the
  bottom, with Unarchive), and Delete, which asks first. Names and marks are saved with the
  session. Right-click a project folder for New session here, Open in File Explorer, Copy path
  and Collapse. Menus open submenus on hover (a short intent delay, and a safe triangle so a
  diagonal move toward the submenu keeps it open), on click or with →; ↑↓ Enter Esc work too.
  See [docs/motion-and-menus.md](docs/motion-and-menus.md).
- **Motion.** Settings opens with a fade, a short rise and a 0.98 to 1 scale (200 ms) and closes
  faster (150 ms); the sidebar gear turns a quarter on hover. In every menu, picker and list the
  hover and selected background glides between rows. The effort control's thumb slides to the
  chosen level, can be dragged (it snaps to the nearest level) and steps with ← →. Settings ›
  Appearance › Reduce motion holds all of it still (Windows' "Show animations" does too).
- **Composer.** Multi-line input that grows from 2 to 8 lines, Enter to send, Shift+Enter for a
  new line, ↑ to recall earlier prompts. One row of controls under the text: on the left `+`
  (add files or photos, mention a file or folder, new session in a folder; the menu opens with a
  gooey drop that settles 8 px clear of the composer) and `@`; on the right one model pill (the
  maker's logo and the model) that opens the model list and the effort control together, a small
  context ring that opens the Context tab, and Send / Stop (Esc also stops). Every popover a
  button opens (`+`, the model pill, the right pane's `+`) behaves the same way: a click opens
  it, a second click on the same button closes it, a click anywhere else closes it without
  reopening it, Esc closes it, and opening one closes any other (src/popover.rs, tested).
  Attached files and links typed in the message show in a strip above the text only when there
  are any: images as thumbnails, other files with their kind's icon (PDF, spreadsheet, document,
  slides, code coloured by language, archive, audio, video, text, other), a coloured type badge
  and the size, the name shortened in the middle so the extension stays; the remove button shows
  on hover. Links show a globe, the host and the path (not fetched). The UI shows no inline
  keyboard hints: every shortcut is listed in Settings › Keyboard shortcuts.
  Dragging files over the composer shows the drop target with the limits (UTF-8 text up to
  256 KB and images up to 5 MB, as the agent's prompt capabilities allow). See
  [docs/composer.md](docs/composer.md).
- **Command palette** (Ctrl+K). Fuzzy search over the commands the app can run right now (new
  session, open folder, attach, mention, sidebar and panel toggles, review, subagents, reveal
  folder, theme, stop) and your other sessions. ↑↓ move, Tab jumps between groups, Enter runs,
  Esc closes. IME-capable query field; fades in and out (instant under reduced motion).
- **`@` mentions.** Type `@` (or use the `@` button) to pick a file or folder from the session's
  folder: the list comes from Git (`git ls-files`, so `.gitignore` applies; a plain walk that
  reads `.gitignore` files otherwise), built in the background and capped at 50,000 entries.
  ↑↓ move, Enter inserts, Tab opens a folder, Esc closes. Picked paths become chips; Backspace
  removes a whole chip. On send, each mentioned file goes to Prime Agent as an ACP embedded
  `resource` (UTF-8 text up to 256 KB, 1 MB per prompt) and anything else, folders included, as a
  `resource_link`.
- **Model and effort.** The pill's popover lists the `model` options Prime Agent advertises
  (grouped by provider with official logos) and its `thought_level` choices as one segmented
  Effort row, and changes them with `session/set_config_option`.
- **Settings** (Ctrl+, or the sidebar's Settings entry). Full-window, MiniMax's pages in its three
  groups with a settings search: General (language, motion, app data and crash log, version),
  Appearance (Light / Dark / System theme and the accent colour, saved in `app.json`; System
  follows Windows' app mode live; the other themes, density, backgrounds and most display
  comfort switches are listed as coming), Keyboard shortcuts (every shortcut, grouped: app,
  composer, palette and pickers), Providers and Connection (where Prime Agent is found, the agent
  folder, models.json) are wired; Voice, Personalization, Browser, Plugins, Skills, MCP, Agents,
  Hooks, Usage and Account say plainly that they are coming and show nothing pretend.
- **Providers and models.** SubQ, Prime Inference, OpenAI, Anthropic, OpenRouter and a custom
  OpenAI-compatible endpoint, each with its official logo. Open one to paste a key (stored only in
  Windows Credential Manager, handed to Prime Agent as an environment variable), test the
  connection for real, pick the model new sessions start on, and see the provider's whole model
  list as its own `/models` API returns it, grouped by category (from the API's metadata where it
  gives any, otherwise guessed from the name and labelled so), searchable, with a switch per
  model and per category. Switched-off models leave the composer's model menu. SubQ Savant is
  added to Prime Agent's `models.json` by variable name. See `docs/providers.md`.
- **Agent trail.** Thinking (expandable to the thought text), tool calls with an icon per ACP kind
  and expandable output, consecutive steps folded into one summary line ("Thought once, read 2
  files, ran 1 command"), a live working row, and the elapsed run time. No token or speed figures
  are shown, because ACP does not send them.
- **Streaming answers.** Markdown (headings, lists, quotes, tables, code blocks with copy, inline
  code, links that open in the browser). Text is parsed incrementally as it streams, chunks that
  arrive together are applied in one update, and the transcript is a virtualised list that stays
  pinned to the latest output unless you scroll up.
- **Approvals.** A `session/request_permission` request shows as a tool card above the composer:
  the tool's icon, what it wants in plain words ("Run command", "Edit 3 files"), the command as a
  code block with its folder or the files as chips with their line counts (never raw JSON), and
  Allow once / Always / Deny from the request's own options, paged "1 of 2" when several wait.
  Prime Agent doesn't send these requests yet (its tools run unasked; docs/backend-spec.md, F1),
  so the CI screenshot shows the card from a labelled replay fixture. While a turn runs, a status
  line above the composer shows what it is doing, the elapsed time and the tool-call count.
- **Right pane** (Ctrl+Alt+B). *Review*: Git's staged, unstaged and untracked files in the session
  folder with their diffs. *Subagents*: one row per subagent Prime Agent spawns
  (`rlm.spawn`), driven only by its ACP frames: status (a softly pulsing dot while running, then
  done / failed / cancelled), name, elapsed time as this app observed it, the spawn task when the
  spawning Python cell passes it as a string literal, and the newest event; a row opens to its
  trail (status changes, messages from Prime Agent) and "Spawned in Python cell", which scrolls
  the transcript to that cell. Prime Agent doesn't send a subagent's own tool calls, progress
  notes or tool-call count over ACP, so the pane shows none
  (see [docs/subagents.md](docs/subagents.md)). *Context*: the context window as far as Prime
  Agent reports it. It reports compactions (with the token count before each) but not usage, so
  the meter says "Prime Agent doesn't report context usage yet" instead of estimating; the tab
  also shows the model and its window from the provider's model list, the session's turns, tool
  calls and compactions, and what is attached to the next prompt against the per-prompt limits.
- **Layout.** MiniMax's: one title strip across the window (mark, sidebar toggle and search over
  the sidebar, the caption buttons at the far right), the conversation and the right pane side by
  side under it with the header and the pane's tabs on one row; opening the pane narrows the
  chat, nothing overlays it. Popovers, menus and tooltips are flat surfaces in a 1 px border, no
  drop shadows.
- **Theme.** Prime dark and light (Ctrl+Shift+L, or Settings › Appearance, which also offers System). Windows' "Show animations" setting turns the
  butterfly's flight and the working animations off (or set `PRIME_DESKTOP_REDUCED_MOTION=1`).
- **Brand.** The Prime Agent butterfly in the window, taskbar and exe icon; on the empty state it
  flies (wings folding about the body in bursts of beats, bobbing on simple physics), and running
  work shows the ◇◈◆ pulse from Prime Agent's terminal UI (see [docs/brand.md](docs/brand.md)).

Not built yet: the Terminal tab, result cards with Review / Undo and the "coming soon" Settings
pages. See the roadmap below.

## Requirements

- Windows 10 or 11 (x64).
- The Prime Agent engine, bundled with the release downloads. The app looks for it in this order,
  first match wins:
  1. the `PRIME_AGENT_PATH` environment variable (an explicit override, for development);
  2. `prime-agent.exe` next to `prime-agent-desktop.exe`;
  3. the bundled engine, `prime-agent\prime-agent.exe` next to `prime-agent-desktop.exe`;
  4. a separate Prime Agent install from Prime Intellect's installer
     (`irm https://app.primeintellect.ai/prime-agent/install.ps1 | iex`), found at
     `%USERPROFILE%\.local\share\prime-agent\prime-agent.exe`;
  5. `prime-agent.exe` on `PATH`.

  When you have no `uv` of your own, the bundled `uv\` folder is added to Prime Agent's `PATH`.
  Model-backed answers need a provider key (Settings › Providers).

Without any engine the window still opens and the composer says how to get one.

## Building from source

You need Git, the Visual Studio C++ build tools (MSVC and the Windows SDK) and Rust. The
toolchain is pinned in `rust-toolchain.toml` (Rust 1.99); `rustup` picks it up automatically.
Everything else is in this repository: the UI components are the `crates/prime-ui*` crates.

```powershell
cargo run --locked
cargo test --locked
```

GPUI comes from Zed at a pinned revision (`6ceb6fee`), so the first build downloads and
compiles a large dependency tree.

## Continuous integration

`.github/workflows/windows.yml` runs on every push and pull request on `windows-latest`: it
builds with `cargo build --locked`, launches the app without Prime Agent and uploads a
screenshot of the window (a 1280 x 720 window, MiniMax's reference size, when the runner's screen
can be raised to 1920 x 1080; maximized otherwise), then again in the light theme
(`PRIME_DESKTOP_THEME=light`), with the command palette and the `@` popover open
(`PRIME_DESKTOP_OPEN=palette` / `mention:<query>`), every Settings page (`settings:<page>`),
OpenRouter's live public model list (`settings:providers/openrouter`), the right pane's tabs
(`pane:<tab>[+wide][+menu][+expand]`) and the Subagents tab populated by a replayed recording
(`PRIME_DESKTOP_REPLAY=tests/fixtures/acp/subagents-live.jsonl`), the composer (idle with its
model pill, `+` menu, model and effort popover, attachment strip: `composer:plus`,
`composer:model`, `attach:<paths>[;<text>]`), an approval card, a failed tool call with its real error and Retry, and the Context tab from labelled
replays (`approvals.jsonl`, `tool-error.jsonl`, `models.jsonl`), the title bar's Update pill and Settings' update
section with a made-up v9.9.9 (`PRIME_DESKTOP_SCREENSHOT_UPDATE=available|downloading|ready|failed`,
read by debug builds only, nothing fetched or run), as the `screenshot` artifact,
runs `cargo test --locked`, then builds the release exe and packages it with the bundled engine (`packaging/package.ps1`). It checks that the bundled
engine answers ACP `initialize` (`scripts/acp-smoke.ps1`) and uploads `prime-agent-desktop` (the
app folder with the engine) and `prime-agent-desktop-setup` (the installer) as artifacts.

## Releases

`.github/workflows/release.yml` runs when a `v*` tag is pushed. It builds the release exe, packages
it with Prime Agent and uv (both pinned by version and SHA-256 in `packaging/package.ps1`), builds
the Inno Setup installer (`packaging/prime-agent-desktop.iss`), smoke-tests the engine and the app,
and publishes a GitHub Release with the installer, the portable zip and `SHA256SUMS.txt`. The tag
must match `version` in `Cargo.toml`. Running it by hand (Actions › release › Run workflow) builds
the same packages as artifacts without publishing.

```powershell
# after setting version in Cargo.toml and merging to main:
git tag v1.0.0; git push origin v1.0.0
```

## Project layout

```
src/
  main.rs          window, key bindings
  shell.rs         the window: sidebar, header, transcript, composer, right pane
  agent.rs         Prime Agent process and ACP client (JSON-RPC over stdio)
  conversation.rs  the transcript model, built only from ACP events
  stream.rs        chunk coalescing and incremental markdown parsing
  markdown.rs      answer rendering from parsed blocks
  splash.rs        the flying butterfly's layers and the working pulse (ported from the TUI)
  flight.rs        the butterfly's wingbeat and flight physics (pure, fixed-step, tested)
  input.rs         multi-line prompt input on the UI kit's text buffer
  config.rs        ACP config options (model, effort)
  approval.rs      session/request_permission read into a tool card model, the pager (tested)
  context_info.rs  context facts Prime Agent reports: compactions, usage when sent (tested)
  strip.rs         the attachment strip: file kinds and links in the draft (tested)
  settings.rs      full-window Settings: MiniMax's pages, Providers with each provider's models
  providers.rs     the provider catalog, providers.json (keys never), models.json entries
  provider_test.rs Test connection and the model-list requests (system curl, key on stdin)
  model_catalog.rs a provider's /models answer parsed and grouped by category (tested)
  prefs.rs         app.json: the theme choice, the accent, automatic update checks
  update.rs        in-app updates: latest release, semver, download, SHA256SUMS, installer (tested)
  caption.rs       the window's own minimise / maximise / close
  glass.rs         popover surface (flat, 1 px border) and placement
  popover.rs       the open / close state machine every button popover shares (tested)
  subagents.rs     the Subagents pane's state, reduced from Prime Agent's ACP frames (tested)
  session.rs       saved sessions
  workspace.rs     attachments and Git changes
  theme.rs         Prime dark and light in design-token terms
  motion.rs        reduced motion (Windows and the app's switch), tweens, the gooey opening
  glide.rs         the gliding hover / selected highlight menus and lists share
  menu.rs          context menus: rows, hover intent, the submenu safe triangle (tested)
  effort.rs        the effort selector's track, drag and snap (tested)
  threads.rs       thread names, pin, archive, unread; sidebar sections; Markdown copy (tested)
  assets.rs        embedded icons and brand marks
crates/
  prime-ui/        GPUI components (buttons, menus, tabs, markdown, inputs, brand marks)
  prime-ui-core/   their UI-free models (text buffer, command palette, tabs, context meter)
  prime-ui-tokens/ design tokens: themes, colour roles, motion
assets/
  icons/           Hugeicons stroke-rounded icons (MIT)
  brand/           Prime Agent butterfly (SVG, ICO), working-pulse diamonds
docs/              plan, reference analysis, brand notes, subagents over ACP, screenshots
packaging/         release packaging (bundled engine, Inno Setup installer, notices)
scripts/           CI screenshot, ACP smoke test
tests/fixtures/    ACP streams for the reducer tests and the replay: recorded (subagents,
                   tool-error) and composed in Prime Agent's wire format (approvals, models),
                   each labelled; providers' /models answers (models/) for the catalog tests
```

### Replaying a recorded ACP stream

`PRIME_DESKTOP_REPLAY=<file.jsonl>` starts the app without Prime Agent and feeds the file's
frames (one JSON-RPC frame per line: `session/update` notifications, `session/request_permission`
requests and the `session/prompt` result that ends the turn) into the launch session through the
same code a live connection uses, one frame every 400 ms. Answering an approval in a replay only
removes the card; nothing is sent anywhere. It exists for CI screenshots and UI
work: the turn is prefixed "Replay ·", the status line and the Subagents header say it is a
replay, nothing can be sent from it and it is never saved. Normal runs never set it.

## Roadmap

- **M1, foundation and shell** (in progress). GPUI at a pinned revision, the UI components, the
  MiniMax-grade layout, icons, streaming trail, brand, Ctrl+K command palette, `@` mentions.
  Remaining: Terminal and Files tabs, file and edit result cards with Review / Undo, a diff viewer in
  Review, side-by-side comparison screenshots. Plan: [docs/plan/M1-minimax-shell.md](docs/plan/M1-minimax-shell.md).
- **M2, settings and providers.** Full-window settings; a provider list (SubQ Savant first, then
  any OpenAI-compatible endpoint) with keys in Windows Credential Manager, written to Prime Agent's
  `models.json`; a connection test.
- **M3, self-editing settings.** One typed settings file the UI watches, exposed to the agent
  through an app MCP server passed in `session/new`, with approval for sensitive keys. API keys
  are never readable by the agent.

## Licence

Prime Agent Desktop is released under the [MIT licence](LICENSE), © 2026 Khubaib Nazeer. That
covers the app and the UI crates in `crates/`. Third-party material keeps its own licence:

- **Prime Agent name and butterfly mark** belong to Prime Intellect. The SVGs in `assets/brand/`
  come from [PrimeIntellect-ai/prime-agent](https://github.com/PrimeIntellect-ai/prime-agent)
  (MIT) and are used only to identify Prime Agent; the `.ico` is rendered from them. This project
  is not affiliated with or endorsed by Prime Intellect.
- **Icons** from [Hugeicons](https://hugeicons.com) free, stroke-rounded set, MIT
  (`assets/icons/LICENSE.hugeicons`).
- **GPUI** from the Zed repository (Apache-2.0).
- **Bundled in the release downloads, not in this repository:** Prime Agent's Windows build (MIT,
  © Prime Intellect Ltd; its `LICENSE` and `THIRD-PARTY-NOTICES.txt` ship in `prime-agent\`) and
  uv (MIT OR Apache-2.0, © Astral; licences in `uv\`). See `packaging/NOTICE.txt`.
