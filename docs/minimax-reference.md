# MiniMax Code reference analysis

This recording is the interaction baseline for Prime Agent Desktop. Prime will use a Rust and GPUI interface, with Prime Agent as the execution engine. The reference informs layout behavior, feedback, and execution visibility. Prime's typography, color, iconography, and component composition will establish its own identity.

## Evidence and precision

- Source recording `minimax.mp4`, 1918 × 1078, 30 fps, 12,266 frames, duration about 6:49.
- Decoded all 12,266 frames and measured changes between adjacent frames. Visually reviewed contact sheets across the full recording, then inspected consecutive frames or every other frame around selected interactions. Frame numbers below are zero-based. At 30 fps, one frame is about 33 ms.
- Timing ranges measure visible change between frames. They cannot establish exact click latency, source animation duration, easing coefficients, or behavior between frames. Pixel dimensions are in the recording's coordinate space. Display scale and font family are unknown.

## Interaction inventory

| Video position | Observed behavior | Application to Prime |
| --- | --- | --- |
| 0:00–0:07 | A completed turn shows a file list with per-file open affordances and an overflow menu. A compact edited-files strip exposes file inspection, undo, and review. | Summarize changes in the transcript and open detailed diffs in the review pane. Display a revert action when the engine can describe its scope and apply it. |
| 0:10–0:24 | The user moves through a historical conversation. A long prompt uses a fade and an expansion affordance. Around 0:15 the thread shows grouped activity and a multi-step question card with choices, a custom answer, and skip or next actions. The sidebar shows that the session awaits input. | Preserve separate visual states for user input, permission decisions, and agent activity. Keep pending input discoverable in both the transcript and session list. |
| 0:29–0:31 | The terminal dock opens under the conversation. The composer stays at the bottom of the conversation region and moves above the dock. An attaching state precedes the shell. The dock closes and the visible transcript expands. | Anchor the composer to its own pane. Give terminal attachment and failure their own states. |
| 0:34–1:34 | A right-side workspace shows a launcher, then Files, Mini App, Browser, Canvas, and Side Chat examples. The right area has its own tabs and nested menus. Switching panes preserves the primary conversation. Opening and closing it changes message wrap and composer width. Canvas contains a dotted work surface and an empty-state prompt. | Start with a secondary pane for artifacts the engine supports, such as file inspection and review. Preserve selection, scroll position, and draft while opening it. Use tab actions when multiple views are present. |
| 1:36–1:56 | Compact controls at the bottom of the composer expose a hover hint, a context-usage breakdown, model-related controls, and voice-related controls. A menu can cover transcript space above the composer. | Keep the toolbar stable and anchor popovers at their trigger. Show context usage and model options when the associated values are available. |
| 1:58–2:27 | The attachment area shows a capture overlay in one path, then an add menu with a nested plugin menu. The slash command picker opens above the input and uses a wider scrollable list with icons, labels, and supporting text. Text in the draft enables Send. | Support an anchored attachment menu and a keyboard-operable picker for real commands and context. Keep attachment and command selection associated with the same draft. |
| 2:29–2:48 | The account menu opens layered entries. Settings use a separate navigation list and compact grouped controls. A settings change produces a short confirmation near the top. | Give preferences a dedicated view. Use inline feedback or a small confirmation for a saved change. |
| 2:49–4:07 | Appearance previews show light, dark, and system modes. The light theme changes the entire work surface and keeps selection visible. The remaining settings walkthrough shows lists, toggles, a centered form, and account or usage surfaces. | Share semantic theme tokens across the window, including overlays and chrome. Use the settings walkthrough as a density reference. |
| 4:08–5:03 | After other product views, a new-task screen centers the composer above optional suggestions. Workspace context sits below the composer. A suggested prompt fills the draft, expands it, and enables Send. | Use the same input and action layout in the empty screen and in a conversation. Keep workspace identity visible and allow an editable draft before submission. |
| 5:03–5:24 | The task view appears with the user message and live status. The composer moves to the bottom and switches to a stop affordance. A sidebar session row shows activity. The transcript displays elapsed processing time, muted activity rows, prose, and a grouped tool-call line. | Map real engine events to elapsed time, streaming output, tool groups, and session status. Allow switching sessions without interrupting active work. |
| 5:40–5:49 | Hover actions appear near the user message. The rewind dialog dims the window and lists the affected turn, file impact, and that the current response would stop. Dismissal returns to the active transcript. | Describe concrete consequences before confirmation. Derive the preview and ability to rewind from the engine's capabilities. |
| 6:04–6:49 | The activity group can expand into individual file, command, and processing rows. A jump control appears when the viewport is away from the latest output. There is an apparent stop request around 6:45, then live status disappears, the final tool group becomes a historical summary, and action controls appear below the turn. Existing output stays visible. | Preserve the user's scroll position while reading history. Keep partial output and tool results after stopping. Drive the settled status from the engine's terminal event. |

## Frame-level motion measurements

| Interaction | Frame evidence | Visible timing and behavior |
| --- | --- | --- |
| Terminal dock opens | f873–f879, 29.100–29.300 s | Dock and attaching state appear on f874. The major layout change occurs across one captured interval, with minor reflow on the next two frames. The shell appears later. |
| Terminal dock closes | f912–f920, 30.400–30.667 s | The dock fades down while the composer and transcript reclaim height. First visible change to settled layout spans roughly 230 ms. |
| Right pane opens | f1047–f1065, 34.900–35.500 s | The panel is visible by f1049. The message column narrows and content rewraps at several distinct widths through about f1063. The visible change spans roughly 470–530 ms and includes an initial layout jump. |
| Right pane closes | f1303–f1315, 43.433–43.833 s | The pane content dims, then the transcript and composer expand in several stages. The strongest reflow begins at f1305 and is mostly settled by f1314, about 300 ms later. |
| Context usage popover | f3179–f3188, 105.967–106.267 s | A small hover hint gives way to a larger anchored surface. The popover is initially translucent and offset downward, then moves up and becomes opaque. The main visual change takes about 100–170 ms. Low-amplitude settling is visible later. |
| Slash command picker | f3979–f3986, 132.633–132.867 s | The broad picker is already recognizable on f3980. Most of the visual change occurs in one captured interval. Selection and list contents change independently as the user navigates. |
| Theme switch | f5205–f5245, 173.500–174.833 s | The main surface changes from dark to light between f5205 and f5206. Some labels and window chrome update later. The change looks staggered across surfaces, with a briefly mismatched title bar. |
| Adjacent suggestion chips | f8665–f8669, 288.833–288.967 s | The first chip's blue fill fades while the second chip's purple fill appears. Both fills are visible on f8666 and f8667, with a clear gap between them. The dominant change takes about 100 ms. |
| Suggestion list expands | f8706–f8712, 290.200–290.400 s | The selected chip retains its shape while a list appears below the strip. The first row becomes legible ahead of the rows below it, with several rows visible by f8710. |
| Draft expansion and Send | f8768–f8778, 292.267–292.600 s | Three lines appear and the input grows on f8769. The toolbar moves with the bottom edge. The send glyph keeps its position within the toolbar while its fill goes from muted to near black by f8772–f8774, about 100–170 ms after the text appears. |
| Draft becomes a session | f9078–f9110, 302.600–303.667 s | Draft content clears at f9079. The recorded layout changes at f9103 with the message, status, and bottom composer already in place. Small residual shifts last through about f9110. The 800 ms between clearing and the new layout is an observed state gap. |
| Rewind dialog | f10341–f10353, 344.700–345.100 s | The backdrop and dialog fade in together. The card moves slightly upward, gains opacity, and is mostly settled at f10348–f10350. The entry is visible for about 200–270 ms. |
| Stopping the run | f12157–f12209, 405.233–406.967 s | The stop affordance changes state near f12159. The live row and running summary have settled by f12208. The roughly 1.6 s gap includes application or engine work. It does not establish when the engine received or acknowledged cancellation. |

The measured transitions mainly use opacity, position, and layout reflow. The chip sequence shows independent fill fades and the context popover's intermediate frames show a single surface throughout. The composer toolbar retains individually bounded controls when the draft expands. The reference gives insufficient evidence for liquid bridging, path morphing, SVG filters, physically modeled spring parameters, or interruption during a single animation. The blue status artwork changes shape in the recording, but it is a standalone indicator. Mouse-down versus mouse-up timing, drag behavior, live divider resizing, and keyboard focus order also require a separate test or recording.

## Visual hierarchy

| Element | Reference observations |
| --- | --- |
| Window | Compact title and action rows. Window controls occupy the traditional upper-right location. The sidebar and workspace extend to the window edges. |
| Workspace | The navigation rail measures about 359 captured pixels in sampled conversation frames, roughly 19% of the frame. The main transcript is narrower than the full workspace. On wide layouts, both transcript and composer share a centered column with usable margins. |
| Surfaces | Dark conversation samples were near `#171717` for idle sidebar, `#1b1b1b` for main canvas, and `#262626` for the composer interior. Light samples were near `#fafafa` for sidebar, `#ffffff` for main canvas, and `#f4f4f4` for settings groups. These are decoded pixel samples. |
| Typography | Compact sans-serif with medium-weight navigation and toolbar labels, regular body text, and muted metadata. Approximate sizes from the capture are 18–23 px for conversation and navigation text and 15–18 px for metadata. Inline code uses a small monospace treatment. |
| Boundaries | Low-contrast dividers and row highlights separate most regions. Menus use smaller corner radii than the composer and dialog. Popovers have a narrow border and soft shadow. The light composer has a visible shadow on white. The modal uses a neutral dimming scrim. Exact radii and shadow parameters are unresolved. |
| Accent and iconography | Compact outline icons with visible hover labels. Blue indicates activity or selection in several views. File changes add reserved green feedback and the rewind warning uses a warm tone. Most of the workspace remains neutral. |

## Proposed GPUI baseline

The values below are implementation starting points. Verify them at actual Windows display scales and revise based on the running app.

| Area | Prime design starting point |
| --- | --- |
| Shell | Persistent left workspace and session navigation, central conversation, optional right detail pane, and a bottom dock when the terminal is open. Give the transcript a readable maximum width around 760–800 logical px. |
| Type and spacing | Use system UI type with 13–14 logical px for controls and 14–15 px for transcripts. Start with 12 px for metadata and 16–18 px line icons. Use spacing increments of 4, 8, 12, 16, and 24 logical px. |
| Shape and surfaces | Start with small 6–8 px rounding for controls and 12–14 px for the composer and dialogs. Use semantic colors for window, rail, elevated panel, divider, text, focus, selection, active, warning, and error. Verify contrast in both themes. |
| Instant feedback | Press, selection, keyboard focus, and action availability appear immediately. An optional 80–100 ms fill transition can soften hover or enable feedback. |
| Popovers and tooltips | Start with a 120–160 ms entry combining a short 4–6 px offset and opacity. Use a shorter exit. Start placement from a stable anchor, preserve keyboard focus, and clamp the surface to the window. |
| Composer and transcript | Reflow multiline text immediately to preserve caret position. Limit draft growth and scroll independently after the limit. Keep the main action anchored as the composer grows. Keep scroll pinned only when the user is already following the latest output. |
| Layout transitions | Start with 240–320 ms for docks and panes, with deceleration near the end. Drive the pane and conversation from the same layout state. On reversal, continue from the current divider position. Minimize repeated text layout work during transitions. |
| Dialogs | Start with 180–220 ms for opacity and a small translation. Restore focus to the initiating control after dismissal. Apply the backdrop and dialog from the same transition. |
| Reduced motion | Apply layout changes immediately and use brief opacity changes only where they convey state. Keep active, pending, and terminal states legible without continuous animation. |

### Layout reference from the supplied screenshot

The screenshot shows the desktop concept embedded in Codex. In the concept, the left sidebar is a persistent workspace and session column, the conversation occupies the center, and the changes pane is a sibling column on the right. The composer sits inside the conversation column. Use that arrangement as the reference for the Prime shell.

When the detail pane opens, the sidebar keeps its width and selection. The conversation and its composer share the remaining width and reflow together. The transcript, session list, and detail pane each scroll independently as needed. Leave the draft, focus, scroll position, and active run intact as the pane changes. Verify the same layout with the pane closed, open, and at the narrowest supported window width.

### Compare each interaction as it is built

Before implementing a control or transition, open the matching part of the MiniMax recording. Check its idle state, intermediate frames, and resting state. During review, capture the same action in the GPUI client and compare it next to the source at matching window sizes where practical. Use the reference timings as starting points and tune from the running app. Record any behavior the footage leaves unresolved and test it directly.

| Interaction | MiniMax excerpt | What to compare in GPUI |
| --- | --- | --- |
| Right pane | 0:34.90–0:35.50, 0:43.43–0:43.83 | Sidebar stays grounded, pane content appears or fades, text wraps at intermediate widths, and the composer follows the conversation’s bounds. Check rapid open and close and confirm focus survives. |
| Sidebar collapse | 6:20–6:26 | The header control remains reachable and changes to “Expand sidebar.” The transcript and composer recenter in the freed space while the run continues. |
| Docked terminal and controls | 0:29.10–0:30.67 | Composer follows the transcript’s bottom edge. Check the attach state, the transcript height, hover hints, and the return to full height. |
| Popovers and menus | 1:45.97–1:46.27, 2:12.63–2:14.00 | Compare trigger alignment, motion direction, opacity, dismiss behavior, and keyboard focus. |
| Typing and submission | 4:52.27–4:52.60, 5:02.60–5:03.67 | Compare how draft lines wrap, when Send becomes available, and where attachment, model, and action controls land when the session opens. Check caret and draft preservation. |
| Streaming and tool activity | 5:03–5:24, 6:04–6:45 | Compare the first visible live state, output growth, running rows, expansion into history, and the jump-to-latest affordance. Check both following the output and reading earlier messages. The recording establishes visible updates. Use actual Prime Agent events to drive them. |
| Stop and settled state | 6:45.23–6:46.97 | Compare the immediate stop feedback, transition out of active status, and retention of existing output and tool rows. Verify the final state against real cancellation or completion events. |
| Questions and confirmations | 0:15–0:16, 5:44.70–5:45.10 | Compare where pending input appears, how controls become available, how the modal moves and dims the canvas, and where focus returns on dismissal. |

The workspace preview comparison checked MiniMax Code’s installed attachment menu and its workspace context below the composer. Prime keeps the attachment action beside its workspace label, shows selected files inside the composer, and keeps the send control at the trailing edge. The Prime window check captured the independent right pane opening while the left navigation stayed in place and the composer moved with the conversation surface.

### Component boundaries

- **Window shell** owns pane geometry, focus scopes, native window actions, and overlay placement.
- **Workspace navigation** owns workspace and session selection and receives active or awaiting-input state from the underlying session.
- **Conversation and turn view** render streaming text, tool groups, input requests, output artifacts, and terminal states. Expanding a group preserves the rest of the turn and its position.
- **Composer** owns draft and focus. Model, permissions, attachments, send, and stop are explicit actions with accessible labels and stable keyboard targets.
- **Detail pane and terminal dock** own view-specific selection and scrolling. Workspace and session identity tie those views to the transcript.
- **the kit evaluation** starts with its GPUI streaming, tool activity, and approval components. Test rendering, input access, and fit with Prime's event stream before adopting them. The recording establishes the visual behavior and the engine integration determines the available data and actions.

### First implementation checks

1. Verify Prime Agent's event and cancellation interfaces before choosing the transcript model, and determine which permission and pause-for-input events the engine exposes.
2. Validate keyboard focus, draft preservation, scroll anchoring, and pane reversal on the GPUI shell at 100%, 125%, and 150% Windows display scales.
3. Use one real run to verify start, streaming, tool grouping, stop, and settled output with a stable composer and no phantom activity.
4. Record the prototype at 30 or 60 fps. Compare the same interactions and adjust the shared timing values based on the actual layout and frame pacing.
