# Prime Agent Desktop roadmap

The Windows client uses Rust and GPUI. The visual baseline combines Prime Agent’s black palette and white mark with the desktop interaction details in the [MiniMax recording analysis](minimax-reference.md). The header and sidebar sit on the window background. The chat is a separate, rounded surface above that background. The composer stays inside the chat surface as the optional detail pane opens, closes, or changes width.

## Preview milestones

| Phase | Deliverable | What you can see or try |
| --- | --- | --- |
| 1. Foundation | Verified the Windows build and Prime Agent ACP handshake. | The native shell compiles and opens on Windows. |
| 2. First Windows preview | Built the layered shell, sidebar collapse, pane transitions, editable draft, and keyboard activation. | The local Preview build opens on Windows. Type into the composer and open or close either pane. |
| 3. Live agent preview | The composer uses Prime Agent ACP for prompts, streamed text, tool activity, and cancellation. | Windows fixture testing verified live text, Stop, and a follow-up. A configured Savant run remains to be verified. |
| 4. Workspace and review | Build folder and session navigation, local attachments, a Git-backed changes pane, and ACP tool approvals. | Switch conversations, reopen settled turns, attach context, and review working tree changes. |
| 5. Interaction polish | Compare the Windows build to the recording and tune motion, layout, focus, and streaming states. | Exercise the complete desktop flow with a local fixture. |
| 6. Provider setup and live test | Add a provider list, API key entry, model selection, and connection checks. | Pick a provider, paste its key, and run the first paid model check. |
| 7. Windows release | Package and verify launch, Stop, session restore, and layout behavior. | Install and run the desktop client. |

The Windows live-agent preview is available. It uses the native Prime Agent executable. Model-backed answers require a provider configured in Prime Agent.

## Build the foundation window

From an x64 Visual Studio developer shell in the repository, run:

```powershell
cargo +stable-x86_64-pc-windows-msvc run --locked
```

The local build creates `target/debug/prime-agent-desktop.exe`. Start it from the folder you want the agent to work in. It uses `PRIME_AGENT_PATH` when set, a Prime Agent executable beside the desktop binary when present, or `prime-agent` on PATH. On Windows, Ctrl+Enter sends the draft and Enter adds a line.

The Windows shell check verified initial window fit, draft focus, multiline editing, sidebar collapse and expansion, and opening Changes while the draft retains focus. The composer stays centered on the empty screen and moves to the bottom after submission. The transcript and composer stay in the same bounded column as the side pane opens.

The Phase 3 live check used the official engine with its local scripted model fixture. Visible text streamed into the transcript, Stop retained partial text, and a follow-up returned formatted Markdown. The provider phase follows the desktop UI review.

The workspace picker starts a session with the selected folder as its Prime Agent working directory. Sessions keep separate drafts and running processes during the window lifetime. Settled conversation history is stored under `%LOCALAPPDATA%\Prime Agent Desktop\sessions`, along with the ID Prime Agent uses to resume the session. The attachment button and composer file drop support UTF-8 text and supported image types. ACP prompt capabilities control whether the engine can receive each attachment type. The Changes pane reads Git's staged, unstaged, and untracked files for the workspace. Permission cards show the tool request and the options supplied by Prime Agent.

The Windows review checked the native folder and attachment pickers, the composer as Changes opened, restored sessions in the sidebar, the approval card, and separate staged and working-tree patches in a disposable Git workspace. The local ACP fixture verified embedded text delivery and a follow-up through `session/load`. Drag-and-drop, resume through the official engine, and measured motion comparisons remain to be checked alongside the remaining UI polish.

The preview uses GPUI Component’s input on GPUI 0.2.2 for text editing, selection, clipboard, and IME behavior. The draft stays mounted while the sidebar and detail pane change width. The timing starts from the recorded motion, with 320 ms for opening and 240 ms for closing. The pane width tests cover settled states and reversal from the current width.

## Foundation findings

- An official Prime Agent 0.10.7 Windows executable downloaded by release manifest and verified by SHA-256 answered ACP `initialize` over stdio. The reply advertised session load, list and close, image and embedded-context prompts, and steering metadata. This check used no configured model or prompt.
- ACP is the initial integration choice. Prime Agent’s Rust implementation maps text and thought deltas to distinct chunks, correlates message IDs, publishes tool calls and updates, replays history on session load, advertises configuration options, and tests cancellation. Verify the full path against a real configured run before marking streaming or Stop complete. [ACP event mapping](https://github.com/PrimeIntellect-ai/prime-agent/blob/e955fba0803be8450ade01644e3d8082052ae763/crates/pa-daemon/src/acp/wire_events.rs) · [ACP integration tests](https://github.com/PrimeIntellect-ai/prime-agent/blob/e955fba0803be8450ade01644e3d8082052ae763/crates/pa-cli/tests/acp_mode_e2e.rs)
- SubQ documents `subq-savant-latest` at `https://api.subq.ai/v1` through OpenAI-compatible Chat Completions. Prime Agent’s Rust model registry supports a custom provider in `models.json` using `openai-completions`. These interfaces support the proposed configuration. A live Savant request through Prime Agent still needs verification with the configured account. [SubQ coding agent setup](https://docs.subq.ai/cookbook/coding-agents/) · [Prime Agent custom model registry](https://github.com/PrimeIntellect-ai/prime-agent/blob/e955fba0803be8450ade01644e3d8082052ae763/crates/pa-core/src/models/custom.rs)
- Keep the ACP process, message decoding, and typed session state outside the GPUI view. Views read display state and send user actions. This lets the shell be exercised independently and lets captured event sequences test the live conversation.
- Use a compact visible status line while the agent works. Labels such as “Reading files”, “Running tests”, or “Compacting context” require a matching event. Use a general working label and elapsed time when the engine supplies no specific current action. Keep regular assistant text distinct from tool actions and engine status.
- Oxyn MCP 0.1.0 is installed and verified over stdio. Its registry search returned free GPUI streaming Markdown and code-block components. Oxyn pins a Zed source revision, while the first shell is pinned to published GPUI 0.2.2. Evaluate source and API compatibility before adopting Oxyn views. [Oxyn GPUI components](https://oxynui.com/components/) · [Oxyn workspace dependency](https://github.com/ismailqureshi72/Oxyn/blob/main/Cargo.toml)
- The Rust MSVC toolchain, Visual Studio C++ Build Tools, and Windows SDK 10.0.26100 are installed. The preview built with the installed SDK’s shader compiler and import libraries, and both animation unit tests passed. [GPUI build script](https://docs.rs/crate/gpui/0.2.2/source/build.rs) · [Zed Windows prerequisites](https://zed.dev/docs/development/windows)

## Interaction review during implementation

Use the matching footage for each component, including sidebar toggles, hover and press feedback, icon placement, composer growth, anchored popovers, tool rows, and how streamed content affects scrolling. Compare the in-progress GPUI recording beside the source. When an interaction looks fluid, inspect consecutive frames to distinguish moving geometry, overlapping opacity, and shapes that visibly merge. Apply the mechanism that produces the observed behavior. Retain the Prime visual identity throughout.

The current recording covers a complete live state and Stop sequence. A close-up recording would help if finer text reveal behavior remains ambiguous after testing the live integration.

The Phase 2 comparison opened the installed MiniMax Code and checked its dark idle screen and opening and closing its side panel. With the panel open, the MiniMax composer narrows, its status text and action strip stay aligned, and the sidebar remains in place. The recording supplied the live session states and timing. The strongest remaining differences are the control density of the sidebar and the amount of chrome above the conversation. Prime keeps its inset surface, simpler navigation, and monochrome palette. The live preview follows the bottom-anchored composer, separate transcript scrolling, compact activity, and retained output after Stop. Timing parity still needs a capture of the built app at matched window sizes.
