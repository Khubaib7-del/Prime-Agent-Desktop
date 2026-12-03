# M1: Oxyn foundation + MiniMax-grade shell

Goal: the desktop app should look and move like MiniMax Code's desktop app (dark and light), built on Oxyn's GPUI components, while every visible state comes from a real Prime Agent ACP event. Pure Rust, GPUI. Prime identity stays (Prime Agent mark, monochrome); MiniMax sets layout, density and interaction quality. Target: beat MiniMax, not match it.

Reference: `C:\Users\HP\Downloads\minimax.mp4` (6:49) plus the frame analysis in `docs/minimax-reference.md`.

## 0. Decisions (already researched)

1. **GPUI version: move to Oxyn's pin.** `oxyn-gpui` builds against Zed git rev `6ceb6fee8738274589b59139df27efc191ec2231`. The app is on crates.io `gpui 0.2.2` + `gpui-component 0.5.1`; the two GPUI copies cannot share elements. Switch `gpui` to that Zed rev and depend on Oxyn by git, pinned:
   ```toml
   gpui = { git = "https://github.com/zed-industries/zed", rev = "6ceb6fee8738274589b59139df27efc191ec2231", default-features = false }
   oxyn-gpui   = { git = "https://github.com/ismailqureshi72/Oxyn", rev = "dc100259e577069321fb8020f01097ec1d6dc3a7" }
   oxyn-core   = { git = "https://github.com/ismailqureshi72/Oxyn", rev = "dc100259e577069321fb8020f01097ec1d6dc3a7" }
   oxyn-tokens = { git = "https://github.com/ismailqureshi72/Oxyn", rev = "dc100259e577069321fb8020f01097ec1d6dc3a7" }
   ```
   Drop `gpui-component`. Its text input is replaced by Oxyn's `ImeInput` / `Composer` (IME, selection, clipboard). If a gpui-component piece has no Oxyn equivalent, port it locally rather than keep two GPUI versions. Check whether `gpui_platform` and the `windows-manifest` feature are needed at this rev for the Windows build.
2. **Agent events stay ACP.** Prime Agent's ACP already gives everything the UI needs (verified in `crates/pa-daemon/src/acp/`):
   - `agent_message_chunk`, `agent_thought_chunk` (thinking), `tool_call` / `tool_call_update`, a synthetic bash tool call with a stable id, `session_info_update`.
   - `session/new` advertises **`model` and `thought_level` select options**; `session/set_config_option` changes them and the agent republishes `config_option_update`. This drives the model + effort picker. Values are opaque `[provider, model-id]` strings: round-trip them, don't parse.
   - Prompts finish only after the subagents they started finish; the completion update reports how many are still running.
   - `session/new` accepts client **MCP servers** (stdio or http). This is how the app will later give the agent an `app-manage` tool (M3).
   - `session/list`, `session/load`, `session/close`.
3. **Never fake activity.** A label like "Running tests" or a token/s figure appears only when an event supports it. If no usage/throughput data arrives over ACP, show elapsed time only.

## 1. Tokens and theme (oxyn-tokens)

Build a `prime` theme in oxyn-tokens terms (dark default, light second). Sampled from the MiniMax recording at 1918x1078:

| Role | Dark | Light |
| --- | --- | --- |
| Window / sidebar | `#161616` | `#f9f9f9` |
| Conversation surface | `#1a1a1a` | `#fdfdfd` |
| Raised (composer, user bubble, menus) | `#252525` | white + 1px hairline |
| Card / hover | `#2e2e2e` | `#f2f2f2` (estimate) |
| Below-composer strip | `#131313` | n/a |

- No visible border between sidebar and conversation; separation is the 4-value step in lightness. Replace the current bordered conversation box with this layering.
- Radii: composer and cards ~16 px, menus ~12 px, rows/pills ~10 px (estimated from frames).
- Text: body 15 px, secondary muted ~60% opacity, footnote 12 px. Inline code chips on the raised colour, monospaced.
- Accent: monochrome. MiniMax's only colour accents are the brand mark, toggle blue and diff green; we keep diff green/red and use white/black for primary actions.
- Motion: use `oxyn-core`'s shared motion clock and easing. Keep the measured pane timings (320 ms open, 240 ms close) and support reversal mid-animation. Respect reduced motion.

## 2. Icons (biggest visible gap)

Every nav row, header action and composer control gets an outline icon, 18-20 px, ~1.5 px stroke (Lucide style; check the licence and ship the SVGs as GPUI assets). No text-only buttons such as "Hide sidebar", "Show details", "+ Attach", "Send", "Refresh"; use icon buttons with tooltips.

## 3. Shell layout (match MiniMax)

- **Top-left:** Prime Agent mark, sidebar toggle, search (Ctrl+K command palette: `CommandPaletteEl`).
- **Sidebar** (`WorkspaceSidebarEl` as base): New session (with shortcut), then sections we really have (Sessions, Skills, MCP, Scheduled later). Then a **Projects tree**: each workspace folder with its sessions nested and indented, active row on the raised colour. Recent sessions. Bottom: avatar/name + notifications bell + settings.
- **Header** over the conversation: session title (truncate) + `···` menu (rename, close, reveal in folder); right side: Open in editor split button, terminal, files, right-pane toggle.
- **Right pane as tabs** (`TabsEl`): Review (today's Changes pane), Subagents, Terminal, Files, plus `+` menu with shortcuts. Pane expand and close buttons at the right.
- **Empty state:** centred Prime mark + one-line headline, composer in the middle, project and Local chips under it, then 3-4 suggestion rows. The composer animates to the bottom on first send (already built, keep).

## 4. Composer (Oxyn `ChatComposerEl` + parts)

- Placeholder "Press ↑ to recall previous messages"; ↑ recalls history.
- Bottom row, left: `+` menu (Add files or photos, Skills, Compact, Plan), screenshot, permission-mode chip with shield icon (maps to Prime's approval behaviour).
- Bottom row, right: context ring (`ContextBarEl` / meter-only), **model + effort picker** (`ContextEffortMenuEl` or `ModelPickerMenuEl` fed by ACP `model` and `thought_level` options, set with `session/set_config_option`), mic placeholder hidden until real, round send button that **morphs into a stop square** while a turn runs.
- `@` opens a full-width popover listing skills and MCP tools with icon, name and one-line description.
- Footnote under the composer: "Prime Agent can make mistakes", 12 px muted.
- Drag-and-drop files onto the composer (`FileDropzoneEl` overlay). Verify on Windows.

## 5. Agent trail (where we beat MiniMax)

- **Run header:** "Working 1m 05s" live (`TimerText`), "Worked 45m 11s ›" when done; right side token/s only if real data exists. Hairline below.
- **Trail rows** (`AgentTrailEl`, `ToolCallRowEl`, `ReasoningEl`): muted rows with an icon per kind: Thinking (expand shows `agent_thought_chunk` text), Ran `<command>`, Read `<file chip>`, Searched, Edited `<file>`. Consecutive rows collapse into one summary line, e.g. "Thought 3 times, read 2 files, ran 3 commands ⌄".
- **Live row:** Prime mark + `ShimmerText` "Working…" (or `VerbCyclerView`), only while the turn is active.
- **Answer:** streaming markdown (`MarkdownEl`, `CodeBlockEl` with copy), H2 headings, inline code chips.
- **Result cards:** file list card with Open split button (Open, Show in folder); edits card "Edited 13 files +1358 · Review · Undo" opening the Review tab (`DiffViewerEl`). Undo only if we can do it safely through git.
- **Message actions** on hover: copy, retry, fork, time.
- **Approvals:** `ApprovalCardEl` inline in the trail, keyboard accessible.
- **Subagents:** `SubagentTreeEl` / `AgentLanesEl` (live lanes) in the Subagents tab, Running and Completed groups, fed by real subagent events. This is the multi-agent view MiniMax only half has; make it the signature.
- Floating jump-to-latest button when scrolled up.

## 6. Definition of done for M1

- Builds and runs on Windows with the Zed-rev GPUI; existing tests pass; new tests for the ACP→trail mapping using captured event sequences.
- Side-by-side screenshots of ours vs MiniMax at the same window size for: empty state, live run, finished run with file card, right pane open, `+` menu, `@` menu, model/effort menu. Save in `docs/concepts/m1/`.
- No mock data in the running app; fixtures only in tests.

## Next milestones (not in M1)

- **M2 Settings + providers:** full-window settings (Return to app, search; groups Preferences, Agent, Management) built from Oxyn's settings components. Providers list like Tern's: SubQ Savant first (`subq-savant-latest`, `https://api.subq.ai/v1`, OpenAI-compatible), then any OpenAI-compatible endpoint. Keys in Windows Credential Manager; the app writes Prime Agent's `models.json` custom provider. Connection test button. First live SubQ run.
- **M3 Self-editing settings:** one typed settings file (TOML) watched by the UI. The app runs a small stdio MCP server, passed in ACP `session/new`, exposing `app_settings.get`, `app_settings.propose`, `app_settings.apply`, and `agents.*` for subagent presets. Safe keys (theme, width, default model/effort, enabled skills) apply at once with an inline "Changed theme → Dark · Undo" trail row. Sensitive keys (providers, permissions, hooks, MCP servers) show an approval card. API keys are never readable or writable by the agent.
