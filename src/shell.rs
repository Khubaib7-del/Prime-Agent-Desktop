//! The window: sidebar (projects with their sessions), conversation (run header, agent trail,
//! streaming answer, composer) and a tabbed right pane (Review, Subagents). Layout and density
//! follow the reference layout; colours, motion values and most parts come from the kit. Every
//! visible agent state comes from a typed ACP event (`crate::acp::AcpEvent`).

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, AnyView, App, Bounds, ClickEvent, Context, Div, ElementId, Entity, ExternalPaths,
    FocusHandle, Focusable, FollowMode, FontWeight, HighlightStyle, IntoElement, ListAlignment,
    ListOffset, ListState, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString, Stateful, StyledText,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, DispatchPhase, KeyDownEvent, Transformation, Point, UniformListScrollHandle, WeakEntity, Window, WindowAppearance, anchored, canvas, deferred, div, list, prelude::*, px,
    uniform_list,
};
use crate::popover::{Popovers, Triggers};
use pad_core::draft_store::{
    DraftStore, DraftTarget, SaveOutcome, canonical_workspace_key, normalize_selection,
};
use pad_core::viewport_store::{
    ExpansionState, InspectorViewState, ViewportAnchor, ViewportSaveOutcome, ViewportStore,
};
use prime_ui_core::{
    AgentState, ClockMs,
    composer::parts::{Trigger, active_token},
    primitives::command::PaletteKey,
    run::{CancelledBy, Target, ToolCall, ToolCallState, ToolErrorKind, ToolKind},
    text::{Shimmer, ShimmerVariant, TimerView},
};
use prime_ui::{ImeEvent, ImeInput, ShimmerText, TimerText, ToolCallRowEl};

use crate::{
    acp::{
        self, AcpEnvelope, AcpEvent, AgentCaps, ClientOptions, EnvelopeVerdict, EventMeta,
        EventOrigin, RunState, SessionHandle, StopReason,
    },
    app_mcp::{
        AppMcpConfig, AppMcpEvent, AppMcpServer, ModeEnvelope, PermissionMode, PlanState,
        PlanStep, PlanStepStatus, WorkspaceSnapshot,
    },
    approval::{self, Approval, Pager},
    assets::{icon, prime_mark},
    caption,
    checkpoints::{
        self, CheckpointId, CheckpointLabel, DiffHunk, FileChange, Phase as CpPhase, ShadowStore,
        UndoResult,
    },
    clock,
    config::{Pickers, split_provider},
    context_info::{self, Ledger},
    conversation::{
        Conversation, Step, Tool, TurnChangesRecord, groups,
        summary, thought_row_presentation, tool_error_summary,
    },
    input::{PopupKey, PromptEvent, PromptInput},
    flight::{Flight, Pose},
    effort, glass, markdown,
    glide::{Glide, frames_while},
    menu,
    mention::{self, Mention},
    motion::{self, Curve, Reveal, Tween},
    palette::{self, CommandPalette},
    pane_tabs::{self, PaneTabs, Pins, TabKind},
    placeholder::{self, GhostTypewriter},
    model_catalog::Catalog,
    prefs::{Accent, Prefs, ThemeChoice},
    project::{self, ProjectPreset, ProjectStore},
    providers::{self, ProvidersFile},
    secret,
    session::{History, RetireOutcome},
    session_link::{self, SessionLink, SessionLinkKind},
    session_merge::{EngineSessionEntry, LocalSessionEntry, SessionOrigin, merge_sessions_checked},
    settings::{self, Page, SettingsEvent, SettingsView},
    settings_store::{AppliedSetting, SensitiveProposal},
    splash, stream, strip, syntax,
    subagents::{EntryKind, Phase, Subagent},
    theme::{self, Palette, radius, text},
    threads,
    update::{Pill, Updater},
    workspace::{Attachment, Changes, MAX_ATTACHMENTS},
};

gpui::actions!(
    prime_desktop,
    [
        NewSession,
        OpenWorkspace,
        AttachFiles,
        ToggleSidebar,
        ToggleRightPane,
        ShowFiles,
        ShowReview,
        StopRun,
        ToggleTheme,
        OpenPalette,
        PaletteUp,
        PaletteDown,
        PaletteNextGroup,
        PalettePreviousGroup,
        ClosePalette
    ]
);

const PANE_OPEN: Duration = Duration::from_millis(320);
const PANE_CLOSE: Duration = Duration::from_millis(240);
/// MiniMax's sidebar (about 240 px in its 1280 px window).
const SIDEBAR_WIDTH: f32 = 240.;
/// The window's top strip, as tall as the caption buttons at its right end. Over the sidebar it
/// carries the mark, the sidebar toggle and search; over the conversation and the right pane it
/// is empty drag space, so nothing ever sits under the caption buttons.
const TITLE_H: f32 = caption::BUTTON_H;
/// The conversation's header and the right pane's tab row: one row, side by side.
const HEADER_H: f32 = 44.;
/// Rows the Files tab lists (the index holds up to `mention::MAX_ENTRIES`).
const FILE_ROW_H: f32 = 28.;
const COLUMN: f32 = 768.;
/// Popover row height (palette, `@`, model and `+` menus): MiniMax's compact 32 px.
const ROW_H: f32 = 32.;
/// Command palette width and the height of its result list (about eight rows).
const PALETTE_W: f32 = 520.;
const PALETTE_LIST_H: f32 = 296.;
/// `@` popover width and the rows it shows before scrolling.
const MENTION_W: f32 = 380.;
const MENTION_VISIBLE: usize = 6;
/// A composer menu's padding (both edges together) and its group heading height.
const MENU_PAD: f32 = 8.;
const MENU_HEADING_H: f32 = 26.;
/// Composer menu widths: the model and effort popover, and the `+` menu.
const MODEL_MENU_W: f32 = 300.;
const PLUS_MENU_W: f32 = 264.;
/// The drop a composer menu's gooey opening starts from (px across).
const GOOEY_START: f32 = 30.;
/// The effort row in the model popover.
const EFFORT_ROW_H: f32 = 36.;
/// One stop of the effort selector's track, at most; with more stops they share
/// `EFFORT_TRACK_MAX` so the track fits the model popover beside its label.
const EFFORT_SEG_W: f32 = 56.;
const EFFORT_TRACK_MAX: f32 = 200.;
/// The context menu, its submenu and Delete's confirmation.
const CTX_MENU_W: f32 = 232.;
const CTX_SUB_W: f32 = 204.;
const CTX_CONFIRM_W: f32 = 260.;
/// Settings opens over 200 ms and closes over 150 ms.
const SETTINGS_OPEN: Duration = Duration::from_millis(200);
const SETTINGS_CLOSE: Duration = Duration::from_millis(150);
/// The settings gear's quarter turn on hover, and back.
const GEAR_IN: Duration = Duration::from_millis(260);
const GEAR_OUT: Duration = Duration::from_millis(200);
/// Lines of a command an approval card shows before "… N more lines".
const APPROVAL_CODE_LINES: usize = 8;
/// The butterfly's flight is the same every launch (any seed flies; this one opens well).
const FLIGHT_SEED: u64 = 0x5052_494D_4501;
/// Rows an open activity group shows before the rest fold behind "Show N earlier steps".
const TRAIL_TAIL: usize = 40;
/// Most ACP events applied in one update (one redraw); the rest wait for the next.
const EVENT_BATCH: usize = 512;
/// Maximum concurrent ACP child processes kept warm for background/idle tabs (never evicts busy
/// or approval-waiting threads).
const MAX_LIVE_AGENTS: usize = 6;
/// `PRIME_DESKTOP_REPLAY`: one recorded frame per step.
const REPLAY_STEP_MS: u64 = 400;
/// One breath of the running subagent dot.
const LIVE_DOT_MS: u64 = 1600;

/// A workspace's file index is rebuilt (in the background) when the popover opens after this.
const INDEX_FRESH: Duration = Duration::from_secs(20);
/// Rows the `@` popover ranks and shows.
const MENTION_ROWS: usize = 40;

const PLACEHOLDER_NEW: &str = "Ask Prime Agent to work on this folder";
const PLACEHOLDER_FOLLOW: &str = "Ask a follow-up";
const MAX_PREVIEW_BYTES: u64 = 512 * 1024;
const TOOL_CMD_INLINE_LINES: usize = 20;
const TOOL_OUT_INLINE_LINES: usize = 24;

/// What a context menu is for.
#[derive(Clone, Debug, PartialEq)]
enum CtxTarget {
    Thread(usize),
    Project(PathBuf),
}

/// The open context menu (src/menu.rs holds its rows and pointer rules).
struct CtxMenu {
    target: CtxTarget,
    at: Point<Pixels>,
    entries: Vec<menu::Entry>,
    /// The row whose submenu is open.
    sub: Option<usize>,
    /// A submenu switch waiting out the hover intent or the safe-triangle grace: (to, when).
    pending: Option<(Option<usize>, Instant)>,
    pointer: Option<Point<Pixels>>,
    /// Delete was chosen: the menu shows its confirmation.
    confirm_delete: bool,
    /// The keyboard (or pointer) is in the submenu.
    in_sub: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Model,
    Plus,
    Permission,
    /// Compact context usage popover opened from the composer meter ring.
    Context,
    /// The right pane's `+` (open a tab, pin "Commonly used" ones).
    Tabs,
    /// The centered `+` when the right pane has no open tabs.
    EmptyTabs,
}

#[derive(Clone)]
enum PreviewState {
    Loading,
    Text {
        text: String,
        lang: String,
    },
    Markdown {
        text: String,
        raw: bool,
    },
    Image(PathBuf),
    TooLarge(u64),
    Error(String),
}

#[derive(Clone)]
struct FilePreview {
    rel_path: String,
    full_path: PathBuf,
    line: Option<usize>,
    request: u64,
    state: PreviewState,
}

struct PendingAsk {
    question: String,
    options: Vec<String>,
    allow_free_text: bool,
    reply: Option<std::sync::mpsc::SyncSender<Result<String, String>>>,
    input: Entity<ImeInput>,
}

impl Drop for PendingAsk {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Err("Question cancelled.".into()));
        }
    }
}

struct PendingSettingApproval {
    proposal: SensitiveProposal,
    reply: Option<std::sync::mpsc::SyncSender<bool>>,
}

impl Drop for PendingSettingApproval {
    fn drop(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(false);
        }
    }
}

/// A right-pane tab being dragged to a new place in the strip.
#[derive(Clone)]
struct TabDrag {
    from: usize,
    kind: TabKind,
    palette: Palette,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .bg(p.raised)
            .border_1()
            .border_color(p.border)
            .opacity(0.92)
            .text_size(px(text::UI))
            .text_color(p.fg)
            .child(icon(self.kind.icon(), 14., p.fg))
            .child(self.kind.label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SessionId(u64);

/// In-flight `session/prompt` draft saved for delayed `PromptAccepted` disk clearing or
/// rollback if the send fails before the engine accepts it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingSendDraft {
    attempt_id: u64,
    post_clear_rev: u64,
    submitted_text: String,
    submitted_sel: std::ops::Range<usize>,
    submitted_reversed: bool,
    submitted_target: DraftTarget,
}

fn resolve_mcp_session_index(
    sessions: &[(bool, &str, Option<&str>, u64)],
    session_id: &str,
) -> Option<usize> {
    sessions.iter().position(|(deleted, key, resume, id)| {
        !*deleted && (*key == session_id || *resume == Some(session_id) || id.to_string() == session_id)
    })
}

fn should_clear_stale_empty_resume(
    deleted: bool,
    is_replay: bool,
    origin: SessionOrigin,
    turn_count: usize,
    replaying: bool,
    busy: bool,
    has_pending_send: bool,
) -> bool {
    !deleted
        && !is_replay
        && origin != SessionOrigin::Engine
        && turn_count == 0
        && !replaying
        && !busy
        && !has_pending_send
}

fn pending_draft_matches_attempt(
    pending: Option<&PendingSendDraft>,
    attempt_id: Option<u64>,
    allow_untagged: bool,
) -> bool {
    let Some(p) = pending else {
        return false;
    };
    match attempt_id {
        Some(got) => got == p.attempt_id,
        None => allow_untagged,
    }
}

#[derive(Default)]
struct WorkspaceChanges {
    request: u64,
    changes: Option<Result<Arc<Changes>, String>>,
    selected: Option<usize>,
    patch: Option<Result<String, String>>,
}

fn parse_plan_steps(entries: Vec<serde_json::Value>) -> Vec<PlanStep> {
    entries
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let title = v["content"]
                .as_str()
                .or_else(|| v["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())?
                .to_owned();
            let status = v["status"]
                .as_str()
                .and_then(PlanStepStatus::parse)
                .unwrap_or(PlanStepStatus::Pending);
            let note = v["activeForm"]
                .as_str()
                .or_else(|| v["note"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            Some(PlanStep {
                id: v["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("step-{}", i + 1)),
                title,
                status,
                note,
            })
        })
        .collect()
}

fn normalize_workspace_key(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let trimmed = if raw.len() > 3 {
        raw.trim_end_matches(['\\', '/'])
    } else {
        raw.as_ref()
    };
    #[cfg(windows)]
    {
        PathBuf::from(trimmed.to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(trimmed)
    }
}

pub struct Shell {
    weak: WeakEntity<Shell>,
    focus: FocusHandle,
    palette: Palette,
    sidebar: Pane,
    details: Pane,
    /// Whether the pane width last laid out was the wide one (a change animates).
    details_wide: bool,
    /// The `+` menu's "Commonly used" kinds (app-wide) and whether the menu is editing them.
    pins: Pins,
    pins_editing: bool,
    sessions: Vec<Session>,
    next_session_id: u64,
    active: usize,
    /// True only while a native OS file/folder dialog is open.
    os_dialog_open: bool,
    /// The popover a button opened (composer `+`, model picker, the right pane's `+`), the one
    /// state machine they share (src/popover.rs), and where their triggers were painted.
    menu: Popovers<Menu>,
    triggers: Triggers<Menu>,
    /// Git working-tree diff state scoped cleanly per workspace folder.
    workspace_changes: HashMap<PathBuf, WorkspaceChanges>,
    /// Workspaces whose complete engine `session/list` merge already completed for the current window.
    synced_workspaces: HashSet<PathBuf>,
    /// Workspaces with an in-flight `session/list` request.
    syncing_workspaces: HashSet<PathBuf>,
    /// Monotonic counter for steering message IDs so same-ms submits never collide.
    next_steer_seq: u64,
    /// Engine sessions discovered by `session/list` queued until `render` has a `&mut Window`.
    pending_engine_sessions: Vec<History>,
    storage_error: Option<String>,
    collapsed_projects: BTreeSet<PathBuf>,
    /// Subagent rows whose trail is open when `subagents_expand_all` is false (folded when true).
    subagents_expand_all: bool,
    /// The tool call "Show in transcript" last jumped to: (session key, turn, tool call id).
    focused_tool: Option<(String, usize, String)>,
    /// Last time the ticker redrew for a second-resolution timer (reduced motion only).
    last_tick_s: u64,
    /// The empty state's butterfly, and the clock reading it was last advanced to (`None` while
    /// the empty state is off screen, so it resumes without a jump).
    flight: Flight,
    flight_ms: Option<u64>,
    /// The Ctrl+K command palette while it is open (or fading out), its query field, its
    /// open / close motion and its row scroller.
    commands: Option<CommandPalette>,
    commands_input: Entity<ImeInput>,
    commands_reveal: Reveal,
    commands_scroll: ScrollHandle,
    /// The `@` popover while the caret is in a mention token.
    mention_popup: Option<MentionPopup>,
    mention_reveal: Reveal,
    mention_scroll: ScrollHandle,
    /// File indexes by workspace folder.
    indexes: HashMap<PathBuf, IndexState>,
    /// The full-window settings screen while it is open.
    settings: Option<Entity<SettingsView>>,
    /// app.json: the theme choice.
    prefs: Prefs,
    /// providers.json as last read: which models the user switched off (the model menu leaves
    /// them out). Re-read when Settings closes.
    providers_file: ProvidersFile,
    /// The composer's window bounds as last painted: the `@`, model and `+` popovers open
    /// beside it (src/glass.rs) instead of over it.
    composer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// In-app updates: the title bar's Update pill and Settings > General > About.
    updater: Entity<Updater>,
    /// Settings' opening and closing, and the sidebar gear's quarter turn.
    settings_reveal: Reveal,
    pending_settings_apply: bool,
    gear: Reveal,
    sidebar_scroll: ScrollHandle,
    /// The gliding highlights (src/glide.rs): composer `+` menu, model picker, mode/permission menus, sidebar,
    /// context menu and its submenu.
    glide_plus: Glide,
    glide_model: Glide,
    glide_perm: Glide,
    glide_sidebar: Glide,
    glide_ctx: Glide,
    glide_sub: Glide,
    placeholder_tw: GhostTypewriter,
    placeholder_ws_key: Option<PathBuf>,
    placeholder_dirty_count: usize,
    /// First-party loopback App MCP server & active setting Undo toast.
    app_mcp: Option<AppMcpServer>,
    setting_toast: Option<(AppliedSetting, Instant)>,
    last_system_dark: bool,
    /// The effort selector: the thumb's slide, a press or drag in progress, and where the track
    /// starts (window x).
    effort_slide: RefCell<Tween>,
    effort_drag: Option<effort::Drag>,
    effort_track_x: Rc<Cell<f32>>,
    /// The sidebar's context menu, its reveal animation, where its submenu was painted, and the menu
    /// a press last closed (so the ⋯ press that closed it does not reopen it).
    ctx: Option<CtxMenu>,
    ctx_reveal: Reveal,
    ctx_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    ctx_closed: Option<(CtxTarget, Instant)>,
    /// The thread being renamed inline, and its field.
    renaming: Option<usize>,
    rename_input: Entity<ImeInput>,
    /// Short-lived action confirmation labels (`"Copied"`, `"Saved"`), automatically cleared after 2 s.
    action_feedback: HashMap<String, (String, Instant)>,
    /// Turn whose assistant overflow `⋯` action menu is currently open, and debounce for trigger click.
    open_turn_menu: Option<usize>,
    turn_menu_closed: Option<(usize, Instant)>,
    /// The sidebar's Archived section is open.
    archived_open: bool,
    /// Per-project reusable defaults (`projects.json`).
    projects: ProjectStore,
    /// Atomic, revision-aware persistent draft store (unsent text, caret, selection).
    draft_store: DraftStore,
    /// Atomic per-conversation reading-position, inspector, and expansion store.
    viewport_store: ViewportStore,
    /// Stable writer identifier for this window instance (recorded in `DraftRecord`).
    window_writer_id: String,
    /// Session created by a one-launch `PRIME_DESKTOP_NEW=1` override; cleared once the user
    /// modifies it, switches away, or deliberately clicks New session.
    explicit_new_session_id: Option<SessionId>,
}

struct Session {
    id: SessionId,
    history: History,
    agent: Option<SessionHandle>,
    connection: Connection,
    connection_gen: u64,
    /// Single authoritative owner of run phase, elapsed time, cancellation, and terminal state.
    run_state: RunState,
    /// Origin from engine/local session merge (`LocalOnly` is read-only).
    origin: SessionOrigin,
    /// True while `session/load` is replaying stored frames for an engine session.
    replaying: bool,
    last_active_at: Instant,
    conversation: Conversation,
    pickers: Pickers,
    /// The transcript: one list item per turn, virtualised, following the tail unless the user
    /// scrolls up.
    list: ListState,
    /// Cycle-free, generation-guarded deferred scroll reconciliation state.
    scroll_sync: Rc<ScrollSync>,
    /// Per-session composer field preserving cursor, selection, IME and undo stack across switches.
    draft_input: Entity<PromptInput>,
    /// Persistent draft slot (`NewChat` for transient 0-turn composer, `Conversation(key)` otherwise).
    draft_target: DraftTarget,
    /// Monotonic local revision incremented on every text edit or accepted clear.
    draft_revision: u64,
    /// Last known on-disk `DraftStore` revision for optimistic concurrency control.
    draft_base_revision: u64,
    /// True when the composer text, caret, or selection differs from the last persisted snapshot.
    draft_dirty: bool,
    /// Last persisted `(text, selection, reversed)` snapshot used to avoid redundant disk writes.
    draft_last_saved: (String, std::ops::Range<usize>, bool),
    /// In-flight `session/prompt` draft waiting for `AcpEvent::PromptAccepted`.
    pending_send_draft: Option<PendingSendDraft>,
    /// In-flight mid-turn steering message ID and draft revision waiting for acknowledgment.
    pending_steer_draft: Option<(String, u64)>,
    sent: Vec<String>,
    recall: Option<usize>,
    recall_draft: Option<String>,
    pasted: Vec<strip::PastedItem>,
    attachments: Vec<Attachment>,
    attaching: bool,
    /// Files and folders picked from the `@` popover (sent while their chip is in the draft).
    mentions: Vec<Mention>,
    /// Escape closed the popover for the token starting here; stays closed per chat until token changes.
    mention_dismissed: Option<usize>,
    /// Quoted message selected via the WhatsApp-style Reply button for the next sent prompt.
    reply_to: Option<crate::export::QuotedReply>,
    /// Turn index currently open for inline editing, its input, and any live-turn edit waiting for cancel.
    editing_turn: Option<usize>,
    edit_input: Entity<ImeInput>,
    pending_edit_submit: Option<(usize, String)>,
    /// Effort stop pick waiting for ACP `config_option_update`, scoped per session.
    effort_pending: Option<usize>,
    /// Right-pane Files tab filter field & scroll position, scoped per session.
    files_query: String,
    files_filter_input: Entity<ImeInput>,
    files_scroll: UniformListScrollHandle,
    /// Right-pane File Preview state & scroller.
    preview: Option<FilePreview>,
    preview_req: u64,
    preview_scroll: ScrollHandle,
    /// Lightweight workspace git change count probe (also updated while Review tab is closed).
    git_change_count: Option<usize>,
    git_probe_req: u64,
    /// Explicit open/closed overrides for activity groups, keyed by `"{turn}:{first_step}"`
    /// (or `"{turn}:prior:{first_step}"`). Prevents live→settled polarity flips.
    group_overrides: BTreeMap<String, bool>,
    /// Long activity groups the user unfolded completely.
    full_groups: BTreeSet<String>,
    /// Expanded full-output tool drawer keys (`{turn}:{id_prefix}:{index}`) & session-relative code blocks.
    expanded_full_tools: HashSet<String>,
    expanded_code_blocks: HashSet<String>,
    shimmer: Shimmer,
    status: Option<String>,
    /// Negotiated agent capabilities from ACP initialize.
    caps: AgentCaps,
    /// Pending `session/request_permission` requests, oldest first, and which one the card shows.
    permissions: Vec<Approval>,
    pager: Pager,
    /// Composer execution mode envelope and permission gating policy.
    mode: ModeEnvelope,
    permission_mode: PermissionMode,
    /// Structured plan steps from `plan_set`/`plan_update_step` or ACP `plan` frames.
    plan: Option<PlanState>,
    plan_collapsed: bool,
    plan_minimized: bool,
    todo_input: Entity<ImeInput>,
    /// Prompts queued with `Ctrl+Enter` or fallback steer; timestamp of latest accepted mid-turn steer.
    queued_prompts: Vec<String>,
    steer_picked_up_at: Option<Instant>,
    paused: bool,
    /// Active `ask_user` / sensitive-setting App MCP prompts waiting in the dock.
    pending_ask: Option<PendingAsk>,
    pending_setting_approval: Option<PendingSettingApproval>,
    /// What Prime Agent reported about the context window (src/context_info.rs).
    ledger: Ledger,
    /// The current model's context window from its provider's model list, when stated.
    window: Option<u64>,
    /// Set for a `PRIME_DESKTOP_REPLAY` session: the fixture's file name. Never connected,
    /// never saved, nothing can be sent from it.
    replay: Option<String>,
    /// History frames from `session/load` replay only when the session has no local turns yet.
    skip_replay: bool,
    /// Pending `TurnStart` shadow checkpoint for the currently executing turn.
    pending_turn_cp: Option<(usize, std::sync::mpsc::Receiver<Option<checkpoints::Checkpoint>>)>,
    /// Turn awaiting inline Undo affected-files confirmation.
    confirm_undo_turn: Option<usize>,
    /// Latest Undo/hunk conflict list blocking restore for `(turn_index, paths)`.
    undo_conflicts: Option<(usize, Vec<String>)>,
    /// Review tab sub-mode: Git working tree vs per-turn checkpoint diffs.
    review_mode: ReviewMode,
    /// Selected `(turn_index, path)` in Review > Turn changes and its loaded diff.
    cp_selected: Option<(usize, String)>,
    cp_patch: Option<Result<String, String>>,
    cp_request: u64,
    /// True while a background Undo/Redo/Revert restore is running.
    cp_busy: bool,
    /// Last known on-disk `ViewportStore` revision for optimistic concurrency control.
    viewport_base_revision: u64,
    /// Subagent row IDs expanded (or folded when `Shell::subagents_expand_all` is true).
    expanded_subagents: HashSet<String>,
    /// Per-conversation Context tab scroll handle.
    context_scroll: ScrollHandle,
    /// Last selected file path in Review > Working tree so refreshes keep selection.
    saved_review_file: Option<String>,
    /// Last validated workspace-relative file preview path, line, and markdown raw flag.
    saved_preview_rel: Option<String>,
    saved_preview_line: Option<usize>,
    saved_preview_raw: bool,
    /// Anchor waiting to be clamped/reconciled after GPUI finishes laying out the transcript.
    pending_restore_anchor: Option<ViewportAnchor>,
    /// Monotonic generation counter for debounced scroll-position disk flushes.
    viewport_flush_gen: u64,
    /// Last laid-out transcript viewport `(width, height)` captured by the post-layout probe.
    last_layout_size: Rc<Cell<(f32, f32)>>,
    /// Guard preventing duplicate deferred post-layout reconciliations in the same frame.
    layout_reconcile_pending: Rc<Cell<bool>>,
    /// True when this session's local history JSON is known to exist on disk.
    persisted_on_disk: bool,
    /// Armed only after an explicit persistence-reason removal (unpin, unarchive, clear title)
    /// drops `should_persist` from true to false for a persisted empty session.
    pending_retirement: bool,
    /// Deleted from the sidebar: hidden, never saved again.
    deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReviewMode {
    WorkingTree,
    TurnChanges(usize),
}

enum IndexState {
    /// A walk is running; the index it replaces (if any) stays usable meanwhile.
    Loading(Option<Arc<mention::Index>>),
    Ready(Arc<mention::Index>, Instant),
}

struct MentionPopup {
    /// Byte offset of the `@` in the draft.
    start: usize,
    query: String,
    active: usize,
    matches: Vec<mention::Match>,
    /// `None` while the first walk of this folder runs.
    index: Option<Arc<mention::Index>>,
}

#[derive(Clone, PartialEq)]
enum Connection {
    Idle,
    Connecting,
    Ready,
    Reconnecting {
        attempt: u32,
        max_attempts: u32,
        reason: String,
    },
    Failed(String),
}

const JUMP_LATEST_THRESHOLD_PX: f32 = 72.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScrollObservedState {
    top_item: usize,
    away: bool,
    following_tail: bool,
}

struct ScrollSync {
    pending: Cell<Option<u64>>,
    generation: Cell<u64>,
    last_observed: Cell<Option<ScrollObservedState>>,
}

impl ScrollSync {
    fn new(initial_top: usize) -> Rc<Self> {
        Rc::new(Self {
            pending: Cell::new(None),
            generation: Cell::new(0),
            last_observed: Cell::new(Some(ScrollObservedState {
                top_item: initial_top,
                away: false,
                following_tail: true,
            })),
        })
    }

    fn invalidate(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.pending.set(None);
    }

    #[cfg(test)]
    fn is_pending(&self) -> bool {
        self.pending.get() == Some(self.generation.get())
    }
}

struct ClearPendingOnDrop<'a> {
    pending: &'a Cell<Option<u64>>,
    expected_gen: u64,
}

impl Drop for ClearPendingOnDrop<'_> {
    fn drop(&mut self) {
        if self.pending.get() == Some(self.expected_gen) {
            self.pending.set(None);
        }
    }
}

fn scroll_distance_from_bottom(max_y: f32, cur_y: f32) -> f32 {
    if !max_y.is_finite() || !cur_y.is_finite() || max_y <= 0. {
        return 0.;
    }
    (max_y - cur_y.clamp(0., max_y)).max(0.)
}

fn away_from_latest_metrics(
    has_turns: bool,
    is_following_tail: bool,
    max_y: f32,
    cur_y: f32,
) -> bool {
    if !has_turns || is_following_tail {
        return false;
    }
    scroll_distance_from_bottom(max_y, cur_y) > JUMP_LATEST_THRESHOLD_PX
}

/// Attaches a cycle-free scroll handler that never reads `list` inside GPUI's mutable `RefCell`
/// borrow during `StateInner::scroll`. All measurements are deferred until after the scroll
/// listener returns and guarded by `session_id` + `ScrollSync::generation`.
fn attach_transcript_scroll_handler(
    list: &ListState,
    session_id: SessionId,
    sync: Rc<ScrollSync>,
    weak_shell: WeakEntity<Shell>,
) {
    list.set_scroll_handler(move |_event, window, cx| {
        let expected_gen = sync.generation.get();
        if sync.pending.get() == Some(expected_gen) {
            return;
        }
        sync.pending.set(Some(expected_gen));
        let sync_deferred = Rc::clone(&sync);
        let weak = weak_shell.clone();
        window.defer(cx, move |window, cx| {
            let _clear = ClearPendingOnDrop {
                pending: &sync_deferred.pending,
                expected_gen,
            };
            let _ = weak.update(cx, |shell, cx| {
                shell.finish_transcript_scroll(session_id, expected_gen, window, cx);
            });
        });
    });
}

impl Session {
    fn new(
        id: SessionId,
        mut history: History,
        palette: Palette,
        draft_store: Option<&DraftStore>,
        viewport_store: Option<&ViewportStore>,
        window_ui: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        history.pane.sanitize();
        let turns = std::mem::take(&mut history.turns);
        // A disk-loaded 0-turn local session cannot safely depend on an ephemeral engine session
        // ID from a previous run; clearing it lets the first send open a clean `session/new`.
        if turns.is_empty() && history.loaded_from_disk && history.resume.is_some() {
            history.resume = None;
        }
        let sent = turns.iter().map(|turn| turn.prompt.clone()).collect();
        let pickers = history.pickers.clone();
        let ledger = history.ledger.clone();
        let is_persisted = history.should_persist(&turns, "");
        let draft_target = if is_persisted {
            DraftTarget::Conversation(history.key.clone())
        } else {
            DraftTarget::NewChat
        };
        let loaded_viewport = if is_persisted {
            viewport_store
                .and_then(|store| store.load(&history.workspace, &history.key).ok().flatten())
        } else {
            None
        };
        let viewport_base_revision = loaded_viewport.as_ref().map_or(0, |r| r.revision);
        let initial_inspector = loaded_viewport
            .as_ref()
            .map(|r| r.inspector.clone())
            .unwrap_or_default();
        let initial_expansion = loaded_viewport
            .as_ref()
            .map(|r| r.expansion.clone())
            .unwrap_or_default();
        let (initial_draft, initial_sel, initial_rev, draft_base_revision) =
            if let Some(store) = draft_store
                && let Ok(Some(rec)) = store.load(&history.workspace, &draft_target)
            {
                let (sel, rev) = rec.normalized_selection();
                (rec.text, sel, rev, rec.revision)
            } else if !history.draft.is_empty() {
                let len = history.draft.len();
                (history.draft.clone(), len..len, false, 0)
            } else {
                (String::new(), 0..0, false, 0)
            };
        let draft_last_saved = (initial_draft.clone(), initial_sel.clone(), initial_rev);
        let placeholder = if turns.is_empty() { PLACEHOLDER_NEW } else { PLACEHOLDER_FOLLOW };
        let draft_input = cx.new(|cx| {
            let mut input = PromptInput::new(cx, placeholder, palette);
            if !initial_draft.is_empty() {
                input.restore_state(&initial_draft, initial_sel.clone(), initial_rev, cx);
            }
            input
        });
        cx.subscribe_in(&draft_input, window_ui, move |shell, entity, event, window, cx| {
            shell.prompt_event(id, entity, event, window, cx);
        })
        .detach();
        let edit_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Edit your prompt…");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        cx.subscribe_in(&edit_input, window_ui, move |shell, _, event: &ImeEvent, window, cx| {
            if let ImeEvent::Enter { .. } = event {
                shell.commit_edit_turn(id, window, cx);
            }
        })
        .detach();
        let initial_files_query = initial_inspector.files_query.clone();
        let files_filter_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Filter files…");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            if !initial_files_query.is_empty() {
                input.set_text(&initial_files_query, cx);
            }
            input
        });
        cx.subscribe_in(&files_filter_input, window_ui, move |shell, entity, event: &ImeEvent, _, cx| {
            if matches!(event, ImeEvent::Changed) {
                let query = entity.read(cx).text().to_owned();
                if let Some(idx) = shell.index_of(id) {
                    shell.sessions[idx].files_query = query;
                    shell.persist_viewport_state(idx, None, cx);
                    cx.notify();
                }
            }
        })
        .detach();
        let context_window = model_window(&pickers);
        let list = ListState::new(turns.len(), ListAlignment::Top, px(800.));
        list.set_follow_mode(FollowMode::Tail);
        let initial_anchor = loaded_viewport
            .as_ref()
            .and_then(|r| r.anchor.as_ref())
            .and_then(|a| a.clamped_for_turns(turns.len()));
        let mut pending_restore_anchor = None;
        if let Some(ref anchor) = initial_anchor
            && !anchor.follow_tail
        {
            list.scroll_to(ListOffset {
                item_ix: anchor.turn_index,
                offset_in_item: px(anchor.offset_in_item_px),
            });
            pending_restore_anchor = Some(anchor.clone());
        }
        let scroll_sync = ScrollSync::new(
            initial_anchor
                .as_ref()
                .map_or_else(|| turns.len().saturating_sub(1), |a| a.turn_index),
        );
        attach_transcript_scroll_handler(&list, id, Rc::clone(&scroll_sync), cx.weak_entity());
        let todo_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Add task…");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        cx.subscribe_in(&todo_input, window_ui, move |shell, _, event: &ImeEvent, _, cx| {
            if let ImeEvent::Enter { .. } = event {
                shell.add_todo_step(id, cx);
            }
        })
        .detach();
        let initial_plan = history.plan.clone();
        let permission_mode = history
            .permission_mode
            .as_deref()
            .or_else(|| pickers.permission_mode().map(|o| o.current.as_str()))
            .and_then(PermissionMode::parse)
            .unwrap_or_default();
        let initial_review_mode = if initial_inspector.review_mode == "turn_changes" {
            let max_turn = turns.len().saturating_sub(1);
            ReviewMode::TurnChanges(initial_inspector.selected_turn_cp.unwrap_or(0).min(max_turn))
        } else {
            ReviewMode::WorkingTree
        };
        let context_scroll = ScrollHandle::new();
        if initial_inspector.context_scroll_px.is_finite()
            && initial_inspector.context_scroll_px > 0.0
        {
            context_scroll.set_offset(gpui::point(px(0.), px(-initial_inspector.context_scroll_px)));
        }
        let expanded_subagents: HashSet<String> =
            initial_inspector.expanded_subagents.into_iter().collect();
        let saved_review_file = initial_inspector.selected_review_file;
        let saved_preview_rel = initial_inspector.preview_rel_path;
        let saved_preview_line = initial_inspector.preview_line;
        let saved_preview_raw = initial_inspector.preview_raw;
        let group_overrides = initial_expansion.group_overrides;
        let full_groups: BTreeSet<String> = initial_expansion.full_groups.into_iter().collect();
        let expanded_full_tools: HashSet<String> =
            initial_expansion.expanded_tools.into_iter().collect();
        let expanded_code_blocks: HashSet<String> =
            initial_expansion.expanded_code_blocks.into_iter().collect();
        let plan_collapsed = initial_expansion.plan_collapsed;
        let plan_minimized = initial_expansion.plan_minimized;
        let persisted_on_disk = history.loaded_from_disk;
        let run_state = RunState::new(
            canonical_workspace_key(&history.workspace),
            history.key.clone(),
        );
        Self {
            id,
            history,
            agent: None,
            connection: Connection::Idle,
            connection_gen: 0,
            run_state,
            origin: SessionOrigin::Local,
            replaying: false,
            last_active_at: Instant::now(),
            conversation: Conversation {
                turns,
                ..Conversation::default()
            },
            pickers,
            list,
            scroll_sync,
            draft_input,
            draft_target,
            draft_revision: 0,
            draft_base_revision,
            draft_dirty: false,
            draft_last_saved,
            pending_send_draft: None,
            pending_steer_draft: None,
            sent,
            recall: None,
            recall_draft: None,
            pasted: Vec::new(),
            attachments: Vec::new(),
            attaching: false,
            mentions: Vec::new(),
            mention_dismissed: None,
            reply_to: None,
            editing_turn: None,
            edit_input,
            pending_edit_submit: None,
            effort_pending: None,
            files_query: initial_files_query,
            files_filter_input,
            files_scroll: UniformListScrollHandle::new(),
            preview: None,
            preview_req: 0,
            preview_scroll: ScrollHandle::new(),
            git_change_count: None,
            git_probe_req: 0,
            group_overrides,
            full_groups,
            expanded_full_tools,
            expanded_code_blocks,
            shimmer: Shimmer::new(ShimmerVariant::default()),
            status: None,
            caps: AgentCaps::default(),
            permissions: Vec::new(),
            pager: Pager::default(),
            mode: ModeEnvelope::Code,
            permission_mode,
            plan: initial_plan,
            plan_collapsed,
            plan_minimized,
            todo_input,
            queued_prompts: Vec::new(),
            steer_picked_up_at: None,
            paused: false,
            pending_ask: None,
            pending_setting_approval: None,
            ledger,
            window: context_window,
            replay: None,
            skip_replay: false,
            pending_turn_cp: None,
            confirm_undo_turn: None,
            undo_conflicts: None,
            review_mode: initial_review_mode,
            cp_selected: None,
            cp_patch: None,
            cp_request: 0,
            cp_busy: false,
            viewport_base_revision,
            expanded_subagents,
            context_scroll,
            saved_review_file,
            saved_preview_rel,
            saved_preview_line,
            saved_preview_raw,
            pending_restore_anchor,
            viewport_flush_gen: 0,
            last_layout_size: Rc::new(Cell::new((0., 0.))),
            layout_reconcile_pending: Rc::new(Cell::new(false)),
            persisted_on_disk,
            pending_retirement: false,
            deleted: false,
        }
    }

    fn is_confirmed_empty_local(&self) -> bool {
        should_clear_stale_empty_resume(
            self.deleted,
            self.replay.is_some(),
            self.origin,
            self.conversation.turns.len(),
            self.replaying,
            self.run_state.is_busy() || self.conversation.busy,
            self.pending_send_draft.is_some(),
        )
    }

    fn is_live_or_pending(&self) -> bool {
        (self.agent.is_some() && !matches!(self.connection, Connection::Idle | Connection::Failed(_)))
            || self.run_state.is_busy()
            || self.conversation.busy
            || self.pending_send_draft.is_some()
            || !self.queued_prompts.is_empty()
    }

    fn title(&self) -> String {
        self.conversation
            .turns
            .first()
            .and_then(|turn| {
                turn.prompt
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .map(|line| line.trim().to_owned())
                    .or_else(|| turn.attachments.first().cloned())
            })
            .unwrap_or_else(|| "New session".into())
    }
}

enum PartialRevertOutcome {
    Applied {
        before_undo: CheckpointId,
        new_after: CheckpointId,
        remaining_files: Vec<FileChange>,
        updated_patch: Option<Result<String, String>>,
    },
    Conflicts(Vec<String>),
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prefs = Prefs::load();
        motion::set_user_reduced(prefs.reduce_motion);
        let last_system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let palette = palette_for(&prefs, window);
        // "System" follows Windows' app mode while the app runs.
        cx.observe_window_appearance(window, |shell, window, cx| {
            if shell.prefs.theme == ThemeChoice::System {
                shell.apply_palette(palette_for(&shell.prefs, window), cx);
            }
        })
        .detach();
        let check_updates = prefs.check_updates;
        let updater = cx.new(|cx| Updater::new(check_updates, cx));
        cx.observe(&updater, |_, _, cx| cx.notify()).detach();
        let replay = std::env::var("PRIME_DESKTOP_REPLAY").ok().filter(|path| !path.trim().is_empty());
        let (history, mut storage_error) = match History::read_all_lenient() {
            Ok((history, skipped)) => {
                let err = (!skipped.is_empty()).then(|| {
                    format!(
                        "History · skipped {} unreadable session {}",
                        skipped.len(),
                        if skipped.len() == 1 { "file" } else { "files" }
                    )
                });
                (history, err)
            }
            Err(error) => (Vec::new(), Some(format!("History · {error}"))),
        };
        let explicit_new = std::env::var("PRIME_DESKTOP_NEW")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));
        let fallback_dir = prefs
            .last_workspace
            .clone()
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let startup = prepare_startup_sessions(
            history,
            StartupRequest {
                saved_key: prefs.last_active_session.as_deref(),
                prefer_new: prefs.prefer_new_on_launch,
                explicit_new,
                fallback_dir,
                is_replay: replay.is_some(),
            },
        );
        let active = startup.active;
        let startup_fallback = startup.fallback;
        let history = startup.sessions;
        let sidebar_open = prefs.sidebar_open;
        let collapsed_projects: BTreeSet<PathBuf> = prefs.collapsed_projects.iter().cloned().collect();
        let archived_open = prefs.archived_open;
        let draft_store = DraftStore::open_default().unwrap_or_else(|_| {
            DraftStore::new(std::env::temp_dir().join(format!("pad-drafts-{}", std::process::id())))
        });
        let viewport_store = ViewportStore::open_default().unwrap_or_else(|_| {
            ViewportStore::new(
                std::env::temp_dir().join(format!("pad-viewport-{}", std::process::id())),
            )
        });
        let window_writer_id = format!("win-{}-{}", std::process::id(), clock::now_ms());
        let mut next_session_id = 1_u64;
        let sessions: Vec<Session> = history
            .into_iter()
            .map(|h| {
                let id = SessionId(next_session_id);
                next_session_id += 1;
                Session::new(
                    id,
                    h,
                    palette,
                    replay.is_none().then_some(&draft_store),
                    replay.is_none().then_some(&viewport_store),
                    window,
                    cx,
                )
            })
            .collect();
        let handle = sessions[active].draft_input.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        let commands_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Type a command or search sessions");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        cx.subscribe_in(&commands_input, window, Self::palette_input_event).detach();
        let rename_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Session name");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        cx.subscribe_in(&rename_input, window, |shell, _, event: &ImeEvent, window, cx| {
            if let ImeEvent::Enter { .. } = event {
                shell.finish_rename(true, window, cx);
            }
        })
        .detach();
        let (app_mcp, app_mcp_rx) = match AppMcpServer::start(AppMcpConfig::default()) {
            Ok((srv, rx)) => (Some(srv), Some(rx)),
            Err(error) => {
                if storage_error.is_none() {
                    storage_error = Some(format!("App MCP · {error}"));
                }
                (None, None)
            }
        };
        let explicit_new_session_id = (explicit_new && replay.is_none()).then(|| sessions[active].id);
        let initial_ws = sessions[active].history.workspace.clone();
        let initial_hints = placeholder::inspect_workspace(&initial_ws, &[]);
        let initial_prompts = placeholder::build_prompts(&initial_hints);
        let placeholder_tw = GhostTypewriter::new(initial_prompts);
        let placeholder_ws_key = Some(normalize_workspace_key(&initial_ws));
        let active_pane = &sessions[active].history.pane;
        let initial_details_wide = active_pane.wide;
        let initial_details_open = active_pane.shown && active_pane.active.is_some();
        let initial_details_width = if initial_details_wide {
            pane_tabs::wide_width(1280., if sidebar_open { SIDEBAR_WIDTH } else { 0. })
        } else {
            pane_tabs::NORMAL_MIN
        };
        let mut shell = Self {
            weak: cx.weak_entity(),
            focus: cx.focus_handle(),
            palette,
            sidebar: Pane::new(SIDEBAR_WIDTH, sidebar_open),
            details: Pane::new(initial_details_width, initial_details_open),
            details_wide: initial_details_wide,
            pins: Pins::load(),
            pins_editing: false,
            sessions,
            next_session_id,
            active,
            os_dialog_open: false,
            menu: Popovers::new(),
            triggers: Triggers::default(),
            workspace_changes: HashMap::new(),
            synced_workspaces: HashSet::new(),
            syncing_workspaces: HashSet::new(),
            next_steer_seq: 1,
            pending_engine_sessions: Vec::new(),
            storage_error: storage_error.take(),
            collapsed_projects,
            subagents_expand_all: false,
            focused_tool: None,
            last_tick_s: 0,
            flight: Flight::new(FLIGHT_SEED),
            flight_ms: None,
            commands: None,
            commands_input,
            commands_reveal: Reveal::new(motion::reduced()),
            commands_scroll: ScrollHandle::new(),
            mention_popup: None,
            mention_reveal: Reveal::new(motion::reduced()),
            mention_scroll: ScrollHandle::new(),
            indexes: HashMap::new(),
            settings: None,
            prefs,
            providers_file: ProvidersFile::load().unwrap_or_default(),
            composer_bounds: Rc::default(),
            updater,
            settings_reveal: Reveal::with_durations(motion::reduced(), SETTINGS_OPEN, SETTINGS_CLOSE),
            pending_settings_apply: false,
            gear: Reveal::with_durations(motion::reduced(), GEAR_IN, GEAR_OUT),
            sidebar_scroll: ScrollHandle::new(),
            glide_plus: Glide::new(),
            glide_model: Glide::new(),
            glide_perm: Glide::new(),
            glide_sidebar: Glide::new(),
            glide_ctx: Glide::new(),
            glide_sub: Glide::new(),
            placeholder_tw,
            placeholder_ws_key,
            placeholder_dirty_count: 0,
            app_mcp,
            setting_toast: None,
            last_system_dark,
            effort_slide: RefCell::new(Tween::new(Duration::from_millis(180), Curve::Spring)),
            effort_drag: None,
            effort_track_x: Rc::default(),
            ctx: None,
            ctx_reveal: Reveal::with_durations(
                motion::reduced(),
                Duration::from_millis(140),
                Duration::from_millis(100),
            ),
            ctx_sub_bounds: Rc::default(),
            ctx_closed: None,
            renaming: None,
            rename_input,
            action_feedback: HashMap::new(),
            open_turn_menu: None,
            turn_menu_closed: None,
            archived_open,
            projects: ProjectStore::load_default(),
            draft_store,
            viewport_store,
            window_writer_id,
            explicit_new_session_id,
        };
        if let Some(problem) = providers::sync_at_launch(secret::store())
            && shell.storage_error.is_none()
        {
            shell.storage_error = Some(format!("Providers · {problem}"));
        }
        let missing_workspace = {
            let ws = &shell.sessions[active].history.workspace;
            (!ws.is_dir()).then(|| ws.clone())
        };
        if let Some(notice) = startup_fallback_notice(&startup_fallback, missing_workspace.as_deref()) {
            shell.sessions[active].status = Some(notice);
        }
        shell.sync_app_mcp();
        if let Some(rx) = app_mcp_rx {
            cx.spawn(async move |shell, cx| {
                while let Ok(ev) = rx.recv().await {
                    let ok = shell.update(cx, |shell, cx| {
                        shell.handle_app_mcp_event(ev, cx);
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        match replay {
            Some(path) => shell.start_replay(active, PathBuf::from(path), cx),
            None => {
                if shell.sessions[active].history.workspace.is_dir() {
                    shell.connect(active, cx);
                }
                if shell.session().history.pane.shown {
                    shell.sync_pane(true, cx);
                }
            }
        }
        let close_weak = shell.weak.clone();
        window.on_window_should_close(cx, move |_window, cx| {
            let _ = close_weak.update(cx, |shell, cx| shell.flush_on_close(cx));
            true
        });
        Self::start_ticker(cx);
        Self::start_placeholder_rotator(cx);
        shell.probe_change_count(active, cx);
        Self::open_on_start(window, cx);
        shell
    }

    #[cfg(test)]
    fn new_for_scroll_test(
        histories: Vec<History>,
        active: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        motion::set_user_reduced(true);
        let palette = Palette::dark();
        let updater = cx.new(|cx| Updater::new(false, cx));
        let commands_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Type a command or search sessions");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        let rename_input = cx.new(|cx| {
            let mut input = ImeInput::new(cx, "Session name");
            input.set_bare(true);
            input.set_theme(palette.theme, cx);
            input
        });
        let draft_store = DraftStore::new(
            std::env::temp_dir().join(format!("pad-scroll-test-drafts-{}", std::process::id())),
        );
        let viewport_store = ViewportStore::new(
            std::env::temp_dir().join(format!("pad-scroll-test-viewport-{}", std::process::id())),
        );
        let mut next_session_id = 1_u64;
        let sessions: Vec<Session> = histories
            .into_iter()
            .map(|h| {
                let id = SessionId(next_session_id);
                next_session_id += 1;
                let mut s = Session::new(id, h, palette, None, None, window, cx);
                s.replay = Some("scroll-test.jsonl".into());
                s.origin = SessionOrigin::LocalOnly;
                s
            })
            .collect();
        let mut shell = Self {
            weak: cx.weak_entity(),
            focus: cx.focus_handle(),
            palette,
            sidebar: Pane::with_motion(SIDEBAR_WIDTH, true, true),
            details: Pane::with_motion(pane_tabs::NORMAL_MIN, false, true),
            details_wide: false,
            pins: Pins::default(),
            pins_editing: false,
            sessions,
            next_session_id,
            active,
            os_dialog_open: false,
            menu: Popovers::new(),
            triggers: Triggers::default(),
            workspace_changes: HashMap::new(),
            synced_workspaces: HashSet::new(),
            syncing_workspaces: HashSet::new(),
            next_steer_seq: 1,
            pending_engine_sessions: Vec::new(),
            storage_error: None,
            collapsed_projects: BTreeSet::new(),
            subagents_expand_all: false,
            focused_tool: None,
            last_tick_s: 0,
            flight: Flight::new(FLIGHT_SEED),
            flight_ms: None,
            commands: None,
            commands_input,
            commands_reveal: Reveal::new(true),
            commands_scroll: ScrollHandle::new(),
            mention_popup: None,
            mention_reveal: Reveal::new(true),
            mention_scroll: ScrollHandle::new(),
            indexes: HashMap::new(),
            settings: None,
            prefs: Prefs::default(),
            providers_file: ProvidersFile::default(),
            composer_bounds: Rc::default(),
            updater,
            settings_reveal: Reveal::with_durations(true, SETTINGS_OPEN, SETTINGS_CLOSE),
            pending_settings_apply: false,
            gear: Reveal::with_durations(true, GEAR_IN, GEAR_OUT),
            sidebar_scroll: ScrollHandle::new(),
            glide_plus: Glide::new(),
            glide_model: Glide::new(),
            glide_perm: Glide::new(),
            glide_sidebar: Glide::new(),
            glide_ctx: Glide::new(),
            glide_sub: Glide::new(),
            placeholder_tw: GhostTypewriter::new(vec![PLACEHOLDER_NEW.to_owned()]),
            placeholder_ws_key: None,
            placeholder_dirty_count: 0,
            app_mcp: None,
            setting_toast: None,
            last_system_dark: true,
            effort_slide: RefCell::new(Tween::new(Duration::from_millis(180), Curve::Spring)),
            effort_drag: None,
            effort_track_x: Rc::default(),
            ctx: None,
            ctx_reveal: Reveal::with_durations(true, Duration::from_millis(140), Duration::from_millis(100)),
            ctx_sub_bounds: Rc::default(),
            ctx_closed: None,
            renaming: None,
            rename_input,
            action_feedback: HashMap::new(),
            open_turn_menu: None,
            turn_menu_closed: None,
            archived_open: false,
            projects: ProjectStore::default(),
            draft_store,
            viewport_store,
            window_writer_id: format!("scroll-test-{}", std::process::id()),
            explicit_new_session_id: None,
        };
        shell.sync_pane(false, cx);
        shell
    }

    /// `PRIME_DESKTOP_OPEN=pane:<tab>[+wide][+menu]` opens the right pane on `<tab>`
    /// (`review`, `files`, `subagents`), wide and / or with its `+` menu open.
    fn open_on_start_pane(&mut self, spec: &str, cx: &mut Context<Self>) {
        let mut parts = spec.split('+');
        let kind = parts.next().and_then(TabKind::from_value).unwrap_or(TabKind::Review);
        let flags: Vec<&str> = parts.collect();
        self.update_pane(cx, |pane| {
            pane.open(kind);
            pane.shown = true;
            pane.wide = flags.contains(&"wide");
            true
        });
        if flags.contains(&"menu") {
            self.menu.show(Menu::Tabs);
        }
        self.subagents_expand_all = flags.contains(&"expand");
        cx.notify();
    }

    /// `PRIME_DESKTOP_REPLAY=<fixture.jsonl>`: feeds a recorded ACP stream (one JSON-RPC frame
    /// per line, as in tests/fixtures/acp/) through the same event path a live connection uses,
    /// one frame every `REPLAY_STEP_MS`, into the launch session. For CI screenshots and
    /// development only: the session is labelled as a replay where it shows, Prime Agent is not
    /// started, nothing can be sent and the session is never saved. A `// prompt: …` line in
    /// the fixture sets the replayed turn's prompt.
    fn start_replay(&mut self, index: usize, path: PathBuf, cx: &mut Context<Self>) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) => {
                self.storage_error = Some(format!("Replay · {}: {error}", path.display()));
                return;
            }
        };
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let prompt = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("// prompt:"))
            .map(|prompt| prompt.trim().to_owned())
            .unwrap_or_else(|| "Recorded run".into());
        let frames = crate::agent::fixture_frames(&text);
        let sid = self.sessions[index].id;
        let session = &mut self.sessions[index];
        let ws_key = canonical_workspace_key(&session.history.workspace);
        let local_key = session.history.key.clone();
        session.status = Some(format!(
            "Replay of {name}: ACP frames from a test fixture, not a live Prime Agent run."
        ));
        session.replay = Some(name);
        let turns = session.conversation.turns.len();
        session.run_state.begin_attempt(clock::now_ms(), false);
        session.conversation.submit(format!("Replay · {prompt}"), Vec::new(), false);
        session.conversation.sync_from_run_state(&session.run_state);
        session.list.splice(turns..turns, 1);
        let replay_attempt = session.run_state.active_attempt_id;
        cx.spawn(async move |shell, cx| {
            let mut seq = 0_u64;
            for frame in frames {
                cx.background_executor()
                    .timer(Duration::from_millis(REPLAY_STEP_MS))
                    .await;
                // Stopping the replayed turn ends the replay.
                let applied = shell.update(cx, |shell, cx| {
                    let Some(idx) = shell.index_of(sid) else {
                        return false;
                    };
                    if !shell.sessions[idx].conversation.busy {
                        return false;
                    }
                    for event in acp::wire::replay_events(&frame) {
                        seq = seq.saturating_add(1);
                        let env = AcpEnvelope {
                            meta: EventMeta {
                                workspace_key: ws_key.clone(),
                                local_session_key: local_key.clone(),
                                connection_gen: 1,
                                seq,
                                remote_session_id: None,
                                attempt_id: replay_attempt,
                                request_id: None,
                                origin: EventOrigin::Live,
                            },
                            event,
                        };
                        shell.agent_envelope(idx, env, cx);
                    }
                    true
                });
                if !matches!(applied, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// `PRIME_DESKTOP_OPEN=palette` opens the command palette at launch, and
    /// `PRIME_DESKTOP_OPEN=mention[:query]` types `@query` into the composer so the `@` popover
    /// opens over the launch folder. CI uses these for its screenshots.
    fn open_on_start(window: &mut Window, cx: &mut Context<Self>) {
        let Ok(open) = std::env::var("PRIME_DESKTOP_OPEN") else { return };
        cx.defer_in(window, move |shell, window, cx| {
            if open == "palette" {
                shell.open_palette(window, cx);
            } else if let Some(rest) = open.strip_prefix("settings") {
                // settings[:<page>[/<provider>]]
                let rest = rest.trim_start_matches(':');
                let (page, provider) = rest.split_once('/').unwrap_or((rest, ""));
                let page = Page::from_key(page).unwrap_or(Page::General);
                let provider = providers::spec(provider).map(|spec| spec.id);
                shell.open_settings_at(page, provider, window, cx);
            } else if let Some(spec) = open.strip_prefix("pane") {
                shell.open_on_start_pane(spec.trim_start_matches(':'), cx);
            } else if let Some(menu) = open.strip_prefix("composer:") {
                // composer:plus | composer:model opens that composer menu.
                match menu {
                    "plus" => shell.toggle_menu(Menu::Plus, cx),
                    "model" => shell.toggle_menu(Menu::Model, cx),
                    _ => {}
                }
            } else if let Some(rest) = open.strip_prefix("attach:") {
                // attach:<path>,<path>[;<draft text>][#plus]: attaches files (relative to the
                // launch folder) and types the text, for the attachment strip screenshots; `#plus`
                // then opens the `+` menu over it.
                let (rest, plus) = match rest.strip_suffix("#plus") {
                    Some(rest) => (rest, true),
                    None => (rest, false),
                };
                let (paths, text) = rest.split_once(';').unwrap_or((rest, ""));
                let cwd = std::env::current_dir().unwrap_or_default();
                let paths = paths.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| cwd.join(p)).collect();
                shell.attach_paths(paths, cx);
                if !text.is_empty() {
                    let draft = shell.draft().clone();
                    draft.update(cx, |input, cx| input.insert(text, window, cx));
                }
                if plus {
                    shell.toggle_menu(Menu::Plus, cx);
                }
            } else if open.starts_with("rowmenu") || open == "projectmenu" {
                // rowmenu[:copy] opens the active thread's ⋯ menu (with its Copy submenu);
                // projectmenu right-clicks the active thread's folder. After the first frames, so
                // the rows have been painted.
                let open = open.clone();
                cx.spawn_in(window, async move |shell, cx| {
                    cx.background_executor().timer(Duration::from_millis(1200)).await;
                    let _ = shell.update_in(cx, |shell, window, cx| {
                        let index = shell.active;
                        if open == "projectmenu" {
                            let project = shell.sessions[index].history.workspace.clone();
                            let key = format!("p-{}", project.display());
                            let at = shell
                                .glide_sidebar
                                .bounds(&key)
                                .map(|b| gpui::point(b.left() + px(96.), b.top() + px(20.)))
                                .unwrap_or_else(|| gpui::point(px(120.), px(160.)));
                            shell.open_ctx(CtxTarget::Project(project), at, window, cx);
                        } else {
                            let key = thread_key(&shell.sessions[index].history.key);
                            shell.glide_sidebar.set_hover(Some(key));
                            shell.thread_more(index, window, cx);
                            if open.ends_with(":copy")
                                && let Some(menu) = shell.ctx.as_mut()
                            {
                                menu.sub = menu.entries.iter().position(|e| e.item().is_some_and(|i| i.act == menu::Act::Copy));
                                shell.glide_ctx.set_hover(menu.sub.map(|i| SharedString::from(i.to_string())));
                                shell.glide_sub.set_hover(Some("1".into()));
                                menu.in_sub = true;
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            } else if let Some(query) = open.strip_prefix("mention") {
                let text = format!("@{}", query.trim_start_matches(':'));
                let draft = shell.draft().clone();
                draft.update(cx, |input, cx| input.insert(&text, window, cx));
            }
        });
    }

    fn session(&self) -> &Session {
        &self.sessions[self.active]
    }

    fn draft(&self) -> &Entity<PromptInput> {
        &self.sessions[self.active].draft_input
    }

    fn index_of(&self, id: SessionId) -> Option<usize> {
        self.sessions.iter().position(|s| s.id == id && !s.deleted)
    }

    fn workspace_review(&self) -> Option<&WorkspaceChanges> {
        let key = normalize_workspace_key(&self.session().history.workspace);
        self.workspace_changes.get(&key)
    }

    /// Redraws every 125 ms while a run is live (the working pulse, run timers), once a second
    /// under reduced motion. Smooth per-frame animation (the empty state's butterfly, pane slides,
    /// the shimmer) asks for frames itself, only while it is on screen.
    fn start_ticker(cx: &mut Context<Self>) {
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(splash::TICK_MS))
                    .await;
                let alive = shell.update(cx, |shell, cx| {
                    shell
                        .action_feedback
                        .retain(|_, (_, at)| at.elapsed() < Duration::from_secs(2));
                    let has_feedback = !shell.action_feedback.is_empty();
                    // A running subagent's dot and clock move too, even between prompts.
                    let busy = has_feedback
                        || shell
                            .sessions
                            .iter()
                            .any(|s| {
                                s.conversation.busy
                                    || s.conversation.roster.running() > 0
                                    || s.steer_picked_up_at
                                        .is_some_and(|at| at.elapsed() < Duration::from_secs(3))
                            });
                    if motion::reduced() {
                        let second = clock::now_ms() / 1000;
                        if busy && second != shell.last_tick_s {
                            shell.last_tick_s = second;
                            cx.notify();
                        }
                    } else if busy {
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn refresh_placeholder_prompts(&mut self, cx: &mut Context<Self>) {
        let workspace = self.session().history.workspace.clone();
        let ws_key = normalize_workspace_key(&workspace);
        let dirty_files: Vec<String> = self
            .workspace_review()
            .and_then(|r| r.changes.as_ref())
            .and_then(|c| c.as_ref().ok())
            .map(|c| {
                c.files
                    .iter()
                    .take(12)
                    .map(|f| f.path.to_string_lossy().replace('\\', "/"))
                    .collect()
            })
            .unwrap_or_default();
        let dirty_count = dirty_files.len();
        if self.placeholder_ws_key.as_ref() == Some(&ws_key)
            && self.placeholder_dirty_count == dirty_count
        {
            return;
        }
        self.placeholder_ws_key = Some(ws_key);
        self.placeholder_dirty_count = dirty_count;
        let hints = placeholder::inspect_workspace(&workspace, &dirty_files);
        let prompts = placeholder::build_prompts(&hints);
        if self.placeholder_tw.set_prompts(prompts)
            && self.sessions[self.active].conversation.turns.is_empty()
        {
            let next = self.placeholder_tw.visible_text();
            let draft = self.sessions[self.active].draft_input.clone();
            if draft.read(cx).text().is_empty() {
                draft.update(cx, |input, cx| input.set_placeholder(&next, cx));
            }
        }
    }

    fn start_placeholder_rotator(cx: &mut Context<Self>) {
        cx.spawn(async move |shell, cx| {
            let mut last = Instant::now();
            loop {
                let wait_ms = shell
                    .update(cx, |shell, _| {
                        shell.placeholder_tw.next_tick_ms(motion::reduced())
                    })
                    .unwrap_or(1000);
                cx.background_executor()
                    .timer(Duration::from_millis(wait_ms))
                    .await;
                let now = Instant::now();
                let delta_ms = now.saturating_duration_since(last).as_millis() as u64;
                last = now;
                let alive = shell.update(cx, |shell, cx| {
                    shell.refresh_placeholder_prompts(cx);
                    if !shell.sessions[shell.active].conversation.turns.is_empty() {
                        return;
                    }
                    let draft = shell.sessions[shell.active].draft_input.clone();
                    if !draft.read(cx).text().is_empty() {
                        return;
                    }
                    let reduced = motion::reduced();
                    if shell.placeholder_tw.advance(delta_ms, reduced) {
                        let next = shell.placeholder_tw.visible_text();
                        draft.update(cx, |input, cx| input.set_placeholder(&next, cx));
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    // ── agent connection ──

    /// Keeps at most `MAX_LIVE_AGENTS` idle ACP processes open; never evicts busy or
    /// permission-waiting threads so parallel chats finish undisturbed.
    fn evict_idle_workers(&mut self, keep_index: usize) {
        let mut live_count = self
            .sessions
            .iter()
            .filter(|s| !s.deleted && s.agent.is_some())
            .count();
        while live_count > MAX_LIVE_AGENTS {
            let candidate = self
                .sessions
                .iter()
                .enumerate()
                .filter(|(i, s)| {
                    *i != keep_index
                        && *i != self.active
                        && !s.deleted
                        && s.agent.is_some()
                        && !s.conversation.busy
                        && s.permissions.is_empty()
                })
                .min_by_key(|(_, s)| s.last_active_at)
                .map(|(i, _)| i);
            let Some(victim) = candidate else {
                break;
            };
            let s = &mut self.sessions[victim];
            s.connection_gen += 1;
            s.agent = None;
            s.connection = Connection::Idle;
            s.run_state.reset_connection();
            s.conversation.sync_from_run_state(&s.run_state);
            live_count -= 1;
        }
    }

    /// Starts Prime Agent for a session that has none. New sessions connect at once so the model
    /// and effort pickers come from the agent's own `session/new` options.
    fn connect(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let mcp_servers = self
            .app_mcp
            .as_ref()
            .map(|srv| vec![srv.spec()])
            .unwrap_or_default();
        let session = &mut self.sessions[index];
        if session.origin == SessionOrigin::LocalOnly || session.replay.is_some() {
            return false;
        }
        if session.agent.is_some() {
            return true;
        }
        // Clear any stale ephemeral resume ID on a confirmed-empty local session before connecting
        // so it opens cleanly via `session/new` instead of failing on `session/load`.
        if session.is_confirmed_empty_local() && session.history.resume.is_some() {
            session.history.resume = None;
        }
        let options = ClientOptions {
            mcp_servers,
            local_session_key: session.history.key.clone(),
            ..ClientOptions::default()
        };
        session.connection_gen += 1;
        session.run_state.reset_connection();
        let sid = session.id;
        let conn_gen = session.connection_gen;
        match SessionHandle::start_with_options(
            session.history.workspace.clone(),
            session.history.resume.clone(),
            providers::agent_env(secret::store()),
            options,
        ) {
            Ok((agent, events)) => {
                session.agent = Some(agent);
                session.connection = Connection::Connecting;
                session.last_active_at = Instant::now();
                self.evict_idle_workers(index);
                cx.spawn(async move |shell, cx| {
                    // Everything that queued while the UI was busy is applied in one update:
                    // chunks coalesce only within matching owners, and the window redraws once.
                    while let Ok(first) = events.recv().await {
                        let mut batch = vec![first];
                        while batch.len() < EVENT_BATCH
                            && let Ok(next) = events.try_recv()
                        {
                            batch.push(next);
                        }
                        let applied = shell.update(cx, |shell, cx| {
                            let Some(idx) = shell.index_of(sid) else {
                                return false;
                            };
                            if shell.sessions[idx].connection_gen != conn_gen {
                                return false;
                            }
                            for env in stream::coalesce_envelopes(batch) {
                                let Some(cur) = shell.index_of(sid) else {
                                    return false;
                                };
                                if shell.sessions[cur].connection_gen != conn_gen {
                                    return false;
                                }
                                shell.agent_envelope(cur, env, cx);
                            }
                            true
                        });
                        if !matches!(applied, Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
                true
            }
            Err(error) => {
                session.connection = Connection::Failed(error.to_string());
                false
            }
        }
    }

    fn sync_workspace_sessions(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        if session.replay.is_some() || !session.caps.session_list {
            return;
        }
        let workspace = session.history.workspace.clone();
        let norm = normalize_workspace_key(&workspace);
        if self.synced_workspaces.contains(&norm) || self.syncing_workspaces.contains(&norm) {
            return;
        }
        let Some(agent) = &session.agent else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        if !agent.list_sessions(workspace.clone(), tx) {
            return;
        }
        self.syncing_workspaces.insert(norm.clone());
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { rx.recv().ok() })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                shell.syncing_workspaces.remove(&norm);
                if let Some(Ok(list)) = result {
                    if list.complete {
                        shell.synced_workspaces.insert(norm);
                    }
                    shell.apply_session_merge(workspace, list.entries, list.complete, cx);
                }
            });
        })
        .detach();
    }

    fn apply_session_merge(
        &mut self,
        workspace: PathBuf,
        engine: Vec<EngineSessionEntry>,
        engine_list_complete: bool,
        cx: &mut Context<Self>,
    ) {
        let norm = normalize_workspace_key(&workspace);
        let local: Vec<LocalSessionEntry> = self
            .sessions
            .iter()
            .filter(|s| {
                !s.deleted
                    && s.replay.is_none()
                    && normalize_workspace_key(&s.history.workspace) == norm
                    && s.history.should_persist(&s.conversation.turns, "")
            })
            .map(|s| LocalSessionEntry {
                local_key: s.history.key.clone(),
                session_id: s.history.resume.clone(),
                cwd: s.history.workspace.clone(),
                title: s
                    .history
                    .meta
                    .title
                    .clone()
                    .or_else(|| (!s.conversation.turns.is_empty()).then(|| s.title())),
                updated_at: s.conversation.turns.last().and_then(|t| t.started_at),
                has_turns: !s.conversation.turns.is_empty(),
                is_live: s.is_live_or_pending(),
            })
            .collect();
        let mut save_indices = Vec::new();
        for summary in merge_sessions_checked(&local, &engine, engine_list_complete) {
            match summary.origin {
                SessionOrigin::Both => {
                    if let Some(key) = &summary.local_key
                        && let Some(s) = self
                            .sessions
                            .iter_mut()
                            .find(|s| !s.deleted && s.history.key == *key)
                    {
                        s.origin = SessionOrigin::Both;
                    }
                }
                SessionOrigin::Local => {
                    if let Some(key) = &summary.local_key
                        && let Some(pos) = self
                            .sessions
                            .iter()
                            .position(|s| !s.deleted && s.history.key == *key)
                    {
                        let s = &mut self.sessions[pos];
                        if summary.session_id.is_none()
                            && s.is_confirmed_empty_local()
                            && s.history.resume.is_some()
                        {
                            s.history.resume = None;
                            save_indices.push(pos);
                        }
                        s.origin = SessionOrigin::Local;
                    }
                }
                SessionOrigin::LocalOnly => {
                    if let Some(key) = &summary.local_key
                        && let Some(s) = self
                            .sessions
                            .iter_mut()
                            .find(|s| !s.deleted && s.history.key == *key)
                    {
                        if !s.is_live_or_pending() && !s.conversation.turns.is_empty() {
                            s.origin = SessionOrigin::LocalOnly;
                        }
                    }
                }
                SessionOrigin::Engine => {
                    let Some(sid) = summary.session_id.clone() else {
                        continue;
                    };
                    let exists = self
                        .sessions
                        .iter()
                        .any(|s| !s.deleted && s.history.resume.as_deref() == Some(sid.as_str()))
                        || self
                            .pending_engine_sessions
                            .iter()
                            .any(|h| h.resume.as_deref() == Some(sid.as_str()));
                    if !exists {
                        let mut hist = History::new(summary.cwd.clone());
                        hist.resume = Some(sid);
                        hist.meta.title = summary.title.clone();
                        self.pending_engine_sessions.push(hist);
                    }
                }
            }
        }
        for pos in save_indices {
            self.save_session(pos, cx);
        }
        cx.notify();
    }

    fn settle_local_disconnect(&mut self, index: usize, message: String, cx: &mut Context<Self>) {
        if index >= self.sessions.len() {
            return;
        }
        let now = clock::now_ms();
        let attempt_id = self.sessions[index].run_state.active_attempt_id;
        let conn_gen = self.sessions[index].run_state.connection_gen.max(1);
        let seq = self.sessions[index].run_state.last_seq.saturating_add(1);
        let ws_key = self.sessions[index].run_state.workspace_key.clone();
        let local_key = self.sessions[index].run_state.local_session_key.clone();
        let remote_sid = self.sessions[index].run_state.remote_session_id.clone();
        let _ = now;
        let env = AcpEnvelope {
            meta: EventMeta {
                workspace_key: ws_key,
                local_session_key: local_key,
                connection_gen: conn_gen,
                seq,
                remote_session_id: remote_sid,
                attempt_id,
                request_id: None,
                origin: EventOrigin::Live,
            },
            event: AcpEvent::Disconnected {
                message,
                stderr_tail: None,
            },
        };
        self.agent_envelope(index, env, cx);
    }

    fn settle_local_cancelled(&mut self, index: usize, attempt_id: u64, cx: &mut Context<Self>) {
        if index >= self.sessions.len() {
            return;
        }
        let conn_gen = self.sessions[index].run_state.connection_gen.max(1);
        let seq = self.sessions[index].run_state.last_seq.saturating_add(1);
        let ws_key = self.sessions[index].run_state.workspace_key.clone();
        let local_key = self.sessions[index].run_state.local_session_key.clone();
        let remote_sid = self.sessions[index].run_state.remote_session_id.clone();
        let env = AcpEnvelope {
            meta: EventMeta {
                workspace_key: ws_key,
                local_session_key: local_key,
                connection_gen: conn_gen,
                seq,
                remote_session_id: remote_sid,
                attempt_id: Some(attempt_id),
                request_id: None,
                origin: EventOrigin::Live,
            },
            event: AcpEvent::TurnEnded {
                stop_reason: StopReason::Cancelled,
            },
        };
        self.agent_envelope(index, env, cx);
    }

    fn agent_envelope(&mut self, index: usize, envelope: AcpEnvelope, cx: &mut Context<Self>) {
        let now = clock::now_ms();
        let accepted_origin = match self.sessions[index].run_state.ingest(&envelope, now) {
            EnvelopeVerdict::Accept(origin) => origin,
            EnvelopeVerdict::Reject(_) => return,
        };
        let meta = envelope.meta;
        let event = envelope.event;
        let s = &mut self.sessions[index];
        s.conversation.sync_from_run_state(&s.run_state);

        // Explicit HistoryReplay branch: never dispatch live effects, presets, or draft clears.
        if accepted_origin == EventOrigin::HistoryReplay {
            let draft_now = self.sessions[index].draft_input.read(cx).text().to_owned();
            let mut trigger_sync = false;
            let mut save_after = false;
            let session = &mut self.sessions[index];
            match event {
                AcpEvent::ReplayStarted { session_id } => {
                    session.history.resume = Some(session_id);
                    if session.conversation.turns.is_empty() && !session.conversation.busy {
                        session.replaying = true;
                        session.skip_replay = false;
                    } else {
                        session.replaying = false;
                        session.skip_replay = true;
                    }
                }
                AcpEvent::SessionReady {
                    session_id,
                    config,
                    ..
                } => {
                    session.history.resume = Some(session_id);
                    session.connection = Connection::Ready;
                    session.status = None;
                    session.pickers.options = config;
                    session.window = model_window(&session.pickers);
                    save_after =
                        !session.skip_replay
                            && session
                                .history
                                .should_persist(&session.conversation.turns, &draft_now);
                    trigger_sync = true;
                }
                AcpEvent::ReplayDone => {
                    session.replaying = false;
                    session.skip_replay = false;
                    let turn_count = session.conversation.turns.len();
                    if let Some(anchor) = session
                        .pending_restore_anchor
                        .clone()
                        .and_then(|a| a.clamped_for_turns(turn_count))
                    {
                        if !anchor.follow_tail {
                            session.list.set_follow_mode(FollowMode::Tail);
                            session.list.scroll_to(ListOffset {
                                item_ix: anchor.turn_index,
                                offset_in_item: px(anchor.offset_in_item_px),
                            });
                            session.pending_restore_anchor = Some(anchor);
                        } else {
                            session.pending_restore_anchor = None;
                        }
                    }
                    save_after = session
                        .history
                        .should_persist(&session.conversation.turns, &draft_now);
                }
                AcpEvent::Disconnected { message, .. } => {
                    session.connection_gen += 1;
                    session.agent = None;
                    session.replaying = false;
                    session.skip_replay = false;
                    session.connection = Connection::Failed(message);
                    session.conversation.sync_from_run_state(&session.run_state);
                }
                _ if session.skip_replay => return,
                AcpEvent::Config(options) => {
                    session.pickers.options = options;
                    session.window = model_window(&session.pickers);
                }
                AcpEvent::Compaction(compaction) => {
                    session.ledger.compactions.push(compaction);
                }
                AcpEvent::Usage(usage) => {
                    session.ledger.record_usage(usage);
                }
                AcpEvent::Plan(entries) => {
                    let steps = parse_plan_steps(entries);
                    if !steps.is_empty() {
                        let plan = PlanState { title: None, steps };
                        session.history.plan = Some(plan.clone());
                        session.plan = Some(plan);
                    }
                }
                AcpEvent::UserChunk { .. }
                | AcpEvent::Text { .. }
                | AcpEvent::Thought { .. }
                | AcpEvent::Tool(_)
                | AcpEvent::Subagents(_) => {
                    let before = session.conversation.turns.len();
                    session.conversation.apply_replay(event);
                    let after = session.conversation.turns.len();
                    if after != before {
                        session.scroll_sync.invalidate();
                        session.list.reset(after);
                    }
                }
                _ => {}
            }
            if save_after {
                self.save_session(index, cx);
            }
            if trigger_sync {
                self.sync_workspace_sessions(index, cx);
                if index == self.active {
                    self.sync_app_mcp();
                }
            }
            cx.notify();
            return;
        }

        // Explicit Reconnect branch: update connection/pickers without presets or duplicate acks.
        if accepted_origin == EventOrigin::Reconnect {
            let session = &mut self.sessions[index];
            match event {
                AcpEvent::Reconnecting {
                    attempt,
                    max_attempts,
                    reason,
                    ..
                } => {
                    session.connection = Connection::Reconnecting {
                        attempt,
                        max_attempts,
                        reason,
                    };
                    session.conversation.sync_from_run_state(&session.run_state);
                }
                AcpEvent::Reconnected => {
                    session.connection = Connection::Ready;
                    session.status = None;
                    session.conversation.sync_from_run_state(&session.run_state);
                }
                AcpEvent::SessionReady {
                    session_id, config, ..
                } => {
                    session.history.resume = Some(session_id);
                    session.connection = Connection::Ready;
                    session.status = None;
                    if !config.is_empty() {
                        session.pickers.options = config;
                        session.window = model_window(&session.pickers);
                    }
                    if index == self.active {
                        self.sync_app_mcp();
                    }
                }
                AcpEvent::Config(options) => {
                    session.pickers.options = options;
                    session.effort_pending = None;
                    session.window = model_window(&session.pickers);
                }
                AcpEvent::ConfigError { message, .. } => {
                    session.effort_pending = None;
                    session.status = Some(message);
                }
                AcpEvent::Subagents(inputs) => {
                    session.conversation.apply(AcpEvent::Subagents(inputs));
                }
                AcpEvent::Compaction(compaction) => {
                    session.ledger.compactions.push(compaction);
                }
                _ => {}
            }
            cx.notify();
            return;
        }

        // Live event branch.
        let mut save_after = false;
        let mut trigger_sync = false;
        let draft_now = self.sessions[index].draft_input.read(cx).text().to_owned();
        let mut sync_mcp_after = false;
        let session = &mut self.sessions[index];
        let event = match event {
            AcpEvent::Connected { caps, .. } => {
                session.caps = caps;
                cx.notify();
                return;
            }
            AcpEvent::PermissionRequest(permission) if !session.run_state.is_stopping() => {
                let kind_str = match permission.kind {
                    approval::ApprovalKind::Command | approval::ApprovalKind::Python => "execute",
                    approval::ApprovalKind::Edit => "edit",
                    approval::ApprovalKind::Delete => "delete",
                    approval::ApprovalKind::Move => "move",
                    approval::ApprovalKind::Read => "read",
                    approval::ApprovalKind::Fetch => "fetch",
                    approval::ApprovalKind::Search => "search",
                    approval::ApprovalKind::Other => "other",
                };
                if session.replay.is_none()
                    && let Some(approve) = session.permission_mode.auto_decision_for_acp_kind(kind_str)
                    && let Some(agent) = &session.agent
                {
                    let opt_id = if approve {
                        permission
                            .options
                            .iter()
                            .find(|o| {
                                matches!(
                                    o.choice,
                                    Some(approval::Choice::AllowOnce | approval::Choice::AllowAlways)
                                )
                            })
                            .or_else(|| permission.options.first())
                            .map(|o| o.id.clone())
                    } else {
                        permission
                            .options
                            .iter()
                            .find(|o| {
                                matches!(
                                    o.choice,
                                    Some(approval::Choice::RejectOnce | approval::Choice::RejectAlways)
                                )
                            })
                            .map(|o| o.id.clone())
                    };
                    if agent.answer_permission(permission.id.clone(), opt_id) {
                        cx.notify();
                        return;
                    }
                }
                session.permissions.push(permission);
                session
                    .run_state
                    .set_waiting_for_approval(session.permissions.len());
                cx.notify();
                return;
            }
            AcpEvent::PermissionRequest(_) => return,
            AcpEvent::Plan(entries) => {
                let steps = parse_plan_steps(entries);
                if !steps.is_empty() {
                    let plan = PlanState { title: None, steps };
                    session.history.plan = Some(plan.clone());
                    session.plan = Some(plan);
                }
                cx.notify();
                return;
            }
            AcpEvent::PromptAccepted => {
                let matches_attempt = pending_draft_matches_attempt(
                    session.pending_send_draft.as_ref(),
                    meta.attempt_id,
                    false,
                );
                if matches_attempt
                    && let Some(pending) = session.pending_send_draft.take()
                {
                    let current_rev = session.draft_revision;
                    let current_target = session.draft_target.clone();
                    let workspace = session.history.workspace.clone();
                    let should_clear_store =
                        should_clear_draft_on_ack(current_rev, pending.post_clear_rev);
                    if should_clear_store {
                        session.draft_last_saved = (String::new(), 0..0, false);
                        session.draft_dirty = false;
                        if session.replay.is_none() {
                            if pending.submitted_target == current_target {
                                let base = session.draft_base_revision;
                                if let Ok(SaveOutcome::Cleared { revision }) =
                                    self.draft_store.clear(
                                        &workspace,
                                        &pending.submitted_target,
                                        base,
                                        &self.window_writer_id,
                                    )
                                {
                                    self.sessions[index].draft_base_revision = revision;
                                }
                            } else if pending.submitted_target == DraftTarget::NewChat {
                                let base = self
                                    .draft_store
                                    .load(&workspace, &pending.submitted_target)
                                    .ok()
                                    .flatten()
                                    .map_or(0, |r| r.revision);
                                let _ = self.draft_store.clear(
                                    &workspace,
                                    &pending.submitted_target,
                                    base,
                                    &self.window_writer_id,
                                );
                            }
                        }
                    } else if session.replay.is_none()
                        && pending.submitted_target == DraftTarget::NewChat
                        && current_target != DraftTarget::NewChat
                    {
                        let base = self
                            .draft_store
                            .load(&workspace, &pending.submitted_target)
                            .ok()
                            .flatten()
                            .map_or(0, |r| r.revision);
                        let _ = self.draft_store.clear(
                            &workspace,
                            &pending.submitted_target,
                            base,
                            &self.window_writer_id,
                        );
                    }
                    self.save_session(index, cx);
                }
                cx.notify();
                return;
            }
            AcpEvent::SteerAccepted { message_id } => {
                session.steer_picked_up_at = Some(Instant::now());
                session.status = None;
                self.finish_steer_draft_ack(index, &message_id, true, cx);
                cx.notify();
                return;
            }
            AcpEvent::SteerPromptRequired { message_id, text } => {
                session.queued_prompts.insert(0, text);
                self.finish_steer_draft_ack(index, &message_id, true, cx);
                cx.notify();
                return;
            }
            AcpEvent::SteerRejected { message_id, reason } => {
                self.finish_steer_draft_ack(index, &message_id, false, cx);
                self.sessions[index].status =
                    Some(format!("Steer rejected — draft preserved ({reason})"));
                cx.notify();
                return;
            }
            AcpEvent::Paused => {
                session.paused = true;
                session.status = None;
                cx.notify();
                return;
            }
            AcpEvent::Resumed => {
                session.paused = false;
                session.status = None;
                cx.notify();
                return;
            }
            AcpEvent::SessionReady {
                session_id,
                config,
                replaying,
            } => {
                session.history.resume = Some(session_id.clone());
                sync_mcp_after = index == self.active;
                session.connection = Connection::Ready;
                session.status = None;
                session.pickers.options = config;
                session.replaying = false;
                session.skip_replay = false;
                // A new session prefers the workspace's ProjectPreset (model & effort), then falls back
                // to the default model from Settings › Providers.
                if session.conversation.turns.is_empty()
                    && !replaying
                    && let Some(agent) = &session.agent
                {
                    let preset = self
                        .projects
                        .get_for_workspace(&session.history.workspace)
                        .map(|p| p.preset.clone());
                    let wanted = if let Some(m_val) = preset.as_ref().and_then(|p| p.model.as_deref()) {
                        session.pickers.model().and_then(|model| {
                            model
                                .options
                                .iter()
                                .find(|(v, _)| v == m_val)
                                .map(|(v, _)| (model.id.clone(), v.clone()))
                        })
                    } else {
                        providers::ProvidersFile::load()
                            .ok()
                            .and_then(|f| f.default_model)
                            .and_then(|default| {
                                session.pickers.model().and_then(|model| {
                                    providers::find_model_value(
                                        model.options.iter().map(|(v, _)| v.as_str()),
                                        &default,
                                    )
                                    .map(|v| (model.id.clone(), v.to_owned()))
                                })
                            })
                    };
                    if let Some((config_id, value)) = wanted
                        && session.pickers.model().is_some_and(|m| value != m.current)
                        && agent.set_config(config_id.clone(), value.clone())
                    {
                        session.pickers.select(&config_id, &value);
                    }
                    if let Some(wanted_effort) = preset.and_then(|p| p.thought_level)
                        && let Some(effort) = session.pickers.effort()
                        && effort.options.iter().any(|(v, _)| *v == wanted_effort)
                        && wanted_effort != effort.current
                    {
                        let config_id = effort.id.clone();
                        if agent.set_config(config_id.clone(), wanted_effort.clone()) {
                            session.pickers.select(&config_id, &wanted_effort);
                        }
                    }
                }
                session.window = model_window(&session.pickers);
                save_after = session
                    .history
                    .should_persist(&session.conversation.turns, &draft_now);
                trigger_sync = true;
                AcpEvent::SessionReady {
                    session_id,
                    config: Vec::new(),
                    replaying,
                }
            }
            AcpEvent::Config(options) => {
                session.pickers.options = options;
                session.effort_pending = None;
                session.window = model_window(&session.pickers);
                let persist = session
                    .history
                    .should_persist(&session.conversation.turns, &draft_now);
                if persist {
                    self.save_session(index, cx);
                }
                cx.notify();
                return;
            }
            AcpEvent::Compaction(compaction) => {
                session.ledger.compactions.push(compaction);
                let persist = session
                    .history
                    .should_persist(&session.conversation.turns, &draft_now);
                if persist {
                    self.save_session(index, cx);
                }
                cx.notify();
                return;
            }
            AcpEvent::Usage(usage) => {
                session.ledger.record_usage(usage);
                let persist = session
                    .history
                    .should_persist(&session.conversation.turns, &draft_now);
                if persist {
                    self.save_session(index, cx);
                }
                cx.notify();
                return;
            }
            AcpEvent::ConfigError { message, .. } => {
                session.effort_pending = None;
                session.status = Some(message);
                cx.notify();
                return;
            }
            AcpEvent::Reconnecting {
                attempt,
                max_attempts,
                retry_in_ms,
                reason,
            } => {
                session.connection = Connection::Reconnecting {
                    attempt,
                    max_attempts,
                    reason: reason.clone(),
                };
                AcpEvent::Reconnecting {
                    attempt,
                    max_attempts,
                    retry_in_ms,
                    reason,
                }
            }
            AcpEvent::Reconnected => {
                session.connection = Connection::Ready;
                session.status = None;
                AcpEvent::Reconnected
            }
            event => event,
        };
        if matches!(event, AcpEvent::TurnFailed { .. } | AcpEvent::Disconnected { .. }) {
            let matching_attempt = pending_draft_matches_attempt(
                self.sessions[index].pending_send_draft.as_ref(),
                meta.attempt_id,
                true,
            );
            if matching_attempt {
                self.restore_rejected_send_draft(index, cx);
            }
        } else if matches!(event, AcpEvent::TurnEnded { .. }) {
            let matching_attempt = pending_draft_matches_attempt(
                self.sessions[index].pending_send_draft.as_ref(),
                meta.attempt_id,
                false,
            );
            if matching_attempt {
                self.sessions[index].pending_send_draft = None;
            }
        }
        let session = &mut self.sessions[index];
        if let AcpEvent::Disconnected { message, .. } = &event {
            session.connection_gen += 1;
            session.agent = None;
            session.replaying = false;
            session.skip_replay = false;
            session.connection = Connection::Failed(message.clone());
            // If an initial `session/load` fails on a confirmed-empty local session, clear the
            // obsolete resume ID so the next send/retry starts a fresh `session/new`.
            if session.is_confirmed_empty_local() && session.history.resume.is_some() {
                session.history.resume = None;
                session.origin = SessionOrigin::Local;
            }
        }
        let was_busy = session.conversation.busy;
        let is_terminal = matches!(
            event,
            AcpEvent::TurnEnded { .. } | AcpEvent::TurnFailed { .. } | AcpEvent::Disconnected { .. }
        );
        let settled_elapsed = is_terminal.then(|| session.run_state.elapsed_ms(now)).flatten();
        session.conversation.apply(event);
        if let Some(ms) = settled_elapsed
            && let Some(last) = session.conversation.turns.last_mut()
        {
            last.worked_ms = Some(ms);
        }
        session.conversation.sync_from_run_state(&session.run_state);
        if was_busy && !session.run_state.is_busy() {
            session.paused = false;
            session.permissions.clear();
            session.pager = Pager::default();
            session.pending_ask = None;
            session.pending_setting_approval = None;
            session.pending_steer_draft = None;
            if index != self.active && session.replay.is_none() {
                session.history.meta.set_unread(true);
            }
            save_after = true;
            if index == self.active && self.visible_tab() == Some(TabKind::Review) {
                self.refresh_changes(cx);
            } else {
                self.probe_change_count(index, cx);
            }
            if let Some((edit_turn, edit_prompt)) = self.sessions[index].pending_edit_submit.take() {
                self.sessions[index].pending_turn_cp = None;
                self.submit_edited_turn(index, edit_turn, edit_prompt, cx);
            } else {
                let finished_turn = self.sessions[index].conversation.turns.len().saturating_sub(1);
                self.finish_turn_checkpoint(index, finished_turn, cx);
                if !self.sessions[index].queued_prompts.is_empty()
                    && self.sessions[index].replay.is_none()
                    && self.sessions[index].origin != SessionOrigin::LocalOnly
                {
                    let next = self.sessions[index].queued_prompts.remove(0);
                    self.dispatch_text_prompt(index, next, cx);
                }
            }
        }
        if save_after {
            self.save_session(index, cx);
        }
        if trigger_sync {
            self.sync_workspace_sessions(index, cx);
        }
        if sync_mcp_after {
            self.sync_app_mcp();
        }
        cx.notify();
    }

    // ── sessions ──

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.sessions.len() || index == self.active || self.sessions[index].deleted {
            return;
        }
        let prev = self.active;
        self.sessions[prev].scroll_sync.invalidate();
        self.sessions[prev].viewport_flush_gen =
            self.sessions[prev].viewport_flush_gen.wrapping_add(1);
        let prev_anchor = self.capture_viewport_anchor(&self.sessions[prev]);
        self.persist_viewport_state(prev, prev_anchor, cx);
        self.sessions[index].scroll_sync.invalidate();
        if self.sessions[index].pending_restore_anchor.is_none() {
            // Re-run post-layout check on cold switch so Jump-to-latest matches the pane size.
            self.sessions[index].last_layout_size.set((0., 0.));
        }
        self.save_session(prev, cx);
        if self.sessions[prev].draft_dirty {
            self.persist_session_draft(prev, cx);
        }
        self.active = index;
        self.sessions[index].last_active_at = Instant::now();
        self.menu.close();
        self.open_turn_menu = None;
        self.effort_drag = None;
        self.close_mentions(cx);
        if self.sessions[index].history.meta.unread {
            self.update_meta(index, cx, |m| m.set_unread(false));
        }
        let handle = self.sessions[index].draft_input.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        if self.sessions[index].agent.is_none()
            && self.sessions[index].replay.is_none()
            && self.sessions[index].origin != SessionOrigin::LocalOnly
        {
            self.connect(index, cx);
        }
        // The pane follows the session: its tabs, open or closed, normal or wide.
        self.sync_pane(true, cx);
        self.refresh_placeholder_prompts(cx);
        self.probe_change_count(index, cx);
        self.sync_app_mcp();
        self.save_prefs();
        cx.notify();
    }

    fn new_session(&mut self, workspace: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.os_dialog_open {
            return;
        }
        let target_key = normalize_workspace_key(&workspace);
        // Reuse only a truly untouched blank session in the same folder; never hijack drafts,
        // attachments, renamed, pinned or archived threads.
        if let Some(index) = self.sessions.iter().position(|session| {
            !session.deleted
                && session.conversation.turns.is_empty()
                && !session.attaching
                && session.attachments.is_empty()
                && session.draft_input.read(cx).text().trim().is_empty()
                && session.history.meta.title.is_none()
                && !session.history.meta.pinned
                && !session.history.meta.archived
                && normalize_workspace_key(&session.history.workspace) == target_key
        }) {
            let was_override = self.explicit_new_session_id.take().is_some();
            if index == self.active {
                if was_override {
                    self.save_prefs();
                }
            } else {
                self.select(index, window, cx);
            }
            return;
        }
        self.explicit_new_session_id = None;
        let id = SessionId(self.next_session_id);
        self.next_session_id += 1;
        let index = self.sessions.len();
        let mut history = History::new(workspace.clone());
        history.project_id = Some(project::normalize_workspace_key(&workspace));
        if let Some(profile) = self.projects.get_for_workspace(&workspace)
            && let Some(pm) = profile.preset.permission_mode
        {
            history.permission_mode = Some(pm.as_str().to_owned());
        }
        self.sessions
            .push(Session::new(id, history, self.palette, Some(&self.draft_store), Some(&self.viewport_store), window, cx));
        self.select(index, window, cx);
    }

    fn select_by_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .sessions
            .iter()
            .position(|s| !s.deleted && s.history.key == key)
        {
            self.select(index, window, cx);
        }
    }

    fn steer_or_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        if !self.sessions[index].conversation.busy {
            self.send(window, cx);
            return;
        }
        let session = &self.sessions[index];
        if session.replay.is_some()
            || session.origin == SessionOrigin::LocalOnly
            || session.pending_steer_draft.is_some()
        {
            return;
        }
        let raw = session.draft_input.read(cx).text().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let submitted_rev = session.draft_revision;
        let steer_seq = self.next_steer_seq;
        self.next_steer_seq = self.next_steer_seq.saturating_add(1);
        let msg_id = format!("steer-{}-{steer_seq}", clock::now_ms());
        let sent_steer = if self.sessions[index].caps.steering
            && let Some(agent) = &self.sessions[index].agent
        {
            agent.steer(msg_id.clone(), raw.clone())
        } else {
            false
        };
        if sent_steer {
            self.sessions[index].pending_steer_draft = Some((msg_id, submitted_rev));
        } else {
            self.sessions[index].queued_prompts.push(raw);
            self.clear_session_draft_if_rev(index, submitted_rev, cx);
        }
        self.save_session(index, cx);
        cx.notify();
    }

    fn queue_or_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        if !self.sessions[index].conversation.busy {
            self.send(window, cx);
            return;
        }
        let session = &self.sessions[index];
        if session.replay.is_some() || session.origin == SessionOrigin::LocalOnly {
            return;
        }
        let raw = session.draft_input.read(cx).text().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let draft_input = session.draft_input.clone();
        draft_input.update(cx, |input, cx| input.set_text("", cx));
        self.sessions[index].queued_prompts.push(raw);
        self.save_session(index, cx);
        cx.notify();
    }

    fn dispatch_text_prompt(&mut self, index: usize, prompt: String, cx: &mut Context<Self>) {
        if index >= self.sessions.len() || prompt.trim().is_empty() {
            return;
        }
        if !self.ensure_connected(index, cx) {
            return;
        }
        let session = &self.sessions[index];
        let mut wire_prompt = String::new();
        if let Some(prefix) = session.mode.prompt_prefix() {
            wire_prompt.push_str(prefix);
        }
        if let Some(perm_prefix) = session.permission_mode.prompt_prefix(session.caps.permissions) {
            wire_prompt.push_str(perm_prefix);
        }
        wire_prompt.push_str(&prompt);
        let content = vec![serde_json::json!({"type":"text","text":wire_prompt})];
        if self.dispatch_prompt(index, prompt, Vec::new(), content, cx).is_some() {
            self.save_session(index, cx);
        }
        cx.notify();
    }

    fn trigger_queued_now(&mut self, q_idx: usize, cx: &mut Context<Self>) {
        let index = self.active;
        if q_idx >= self.sessions[index].queued_prompts.len() {
            return;
        }
        let text = self.sessions[index].queued_prompts.remove(q_idx);
        if !self.sessions[index].conversation.busy {
            self.dispatch_text_prompt(index, text, cx);
            return;
        }
        let steered = if self.sessions[index].caps.steering
            && let Some(agent) = &self.sessions[index].agent
        {
            agent.steer(format!("steer-{}", clock::now_ms()), text.clone())
        } else {
            false
        };
        if !steered {
            self.sessions[index].queued_prompts.insert(0, text);
            if let Some(agent) = &self.sessions[index].agent {
                let _ = agent.pause();
            }
        }
        cx.notify();
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if !session.run_state.is_busy() || session.replay.is_some() {
            return;
        }
        if !session.caps.pause {
            session.status = Some("Engine does not support soft pause; use Stop.".into());
            cx.notify();
            return;
        }
        let Some(agent) = &session.agent else {
            return;
        };
        if session.paused {
            if !agent.resume() {
                session.paused = false;
            }
        } else if !agent.pause() {
            session.status = Some("Engine does not support soft pause; use Stop.".into());
        }
        cx.notify();
    }

    fn add_todo_step(&mut self, sid: SessionId, cx: &mut Context<Self>) {
        let Some(idx) = self.index_of(sid) else { return };
        let input = self.sessions[idx].todo_input.clone();
        let title = input.read(cx).text().trim().to_owned();
        if title.is_empty() {
            return;
        }
        input.update(cx, |i, cx| i.set_text("", cx));
        let session = &mut self.sessions[idx];
        let plan = session.plan.get_or_insert_with(|| PlanState {
            title: Some("Checklist".into()),
            steps: Vec::new(),
        });
        let next_n = plan.steps.len() + 1;
        plan.steps.push(PlanStep {
            id: format!("todo-{}-{next_n}", clock::now_ms()),
            title,
            status: PlanStepStatus::Pending,
            note: None,
        });
        session.history.plan = Some(plan.clone());
        self.save_session(idx, cx);
        cx.notify();
    }

    fn cycle_todo_step(&mut self, step_idx: usize, cx: &mut Context<Self>) {
        let active = self.active;
        let session = &mut self.sessions[active];
        if let Some(plan) = session.plan.as_mut()
            && let Some(step) = plan.steps.get_mut(step_idx)
        {
            step.status = match step.status {
                PlanStepStatus::Pending => PlanStepStatus::InProgress,
                PlanStepStatus::InProgress => PlanStepStatus::Done,
                PlanStepStatus::Done | PlanStepStatus::Skipped => PlanStepStatus::Pending,
            };
            session.history.plan = Some(plan.clone());
            self.save_session(active, cx);
            cx.notify();
        }
    }

    fn remove_todo_step(&mut self, step_idx: usize, cx: &mut Context<Self>) {
        let active = self.active;
        let session = &mut self.sessions[active];
        if let Some(plan) = session.plan.as_mut()
            && step_idx < plan.steps.len()
        {
            plan.steps.remove(step_idx);
            session.history.plan = Some(plan.clone());
            self.save_session(active, cx);
            cx.notify();
        }
    }

    fn save_project_defaults(&mut self, path: &Path, cx: &mut Context<Self>) {
        let session = self.session();
        let preset = ProjectPreset {
            model: session.pickers.model().map(|m| m.current.clone()),
            thought_level: session.pickers.effort().map(|e| e.current.clone()),
            permission_mode: Some(session.permission_mode),
            ..ProjectPreset::default()
        };
        if let Err(err) = self.projects.upsert_preset(path, preset) {
            self.storage_error = Some(format!("Projects · {err}"));
        } else {
            self.sessions[self.active].status = Some(format!("Saved defaults for {}", folder_name(path)));
        }
        cx.notify();
    }

    fn continue_in_linked_session(&mut self, parent_idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if parent_idx >= self.sessions.len() || self.sessions[parent_idx].deleted {
            return;
        }
        self.save_session(parent_idx, cx);
        let parent = &self.sessions[parent_idx];
        let workspace = parent.history.workspace.clone();
        let parent_key = parent.history.key.clone();
        let root_key = parent
            .history
            .link
            .as_ref()
            .map(|l| l.root_key.clone())
            .unwrap_or_else(|| parent_key.clone());
        let parent_title = parent.history.meta.title_or(parent.title());
        let parent_session_id = parent.history.resume.clone();
        let plan_snapshot = parent.plan.clone().or_else(|| parent.history.plan.clone());
        let mut modified_files = Vec::new();
        for turn in parent.conversation.turns.iter().rev() {
            if let Some(ch) = &turn.changes {
                for f in &ch.files {
                    if !modified_files.contains(&f.path) {
                        modified_files.push(f.path.clone());
                    }
                }
            }
        }
        let draft = session_link::build_handoff_draft(
            &parent_title,
            None,
            plan_snapshot.as_ref(),
            &modified_files,
        );
        let mut history = History::new(workspace.clone());
        history.project_id = Some(project::normalize_workspace_key(&workspace));
        if let Some(profile) = self.projects.get_for_workspace(&workspace)
            && let Some(pm) = profile.preset.permission_mode
        {
            history.permission_mode = Some(pm.as_str().to_owned());
        } else {
            history.permission_mode = parent.history.permission_mode.clone();
        }
        history.draft = draft;
        history.link = Some(SessionLink {
            parent_key,
            parent_session_id,
            root_key,
            kind: SessionLinkKind::Handoff,
            parent_title: Some(parent_title),
            source_turn_id: None,
            source_git_sha: None,
            phase_label: None,
            created_at_ms: clock::now_ms(),
        });
        let id = SessionId(self.next_session_id);
        self.next_session_id += 1;
        let idx = self.sessions.len();
        self.sessions
            .push(Session::new(id, history, self.palette, Some(&self.draft_store), Some(&self.viewport_store), window, cx));
        self.select(idx, window, cx);
        self.save_session(idx, cx);
    }

    /// Creates a fresh writable session from a genuine multi-turn `LocalOnly` history without
    /// mutating the original conversation. Copied context is placed explicitly in the editable
    /// composer draft (prompts + visible answer text only; zero opaque thoughts).
    fn continue_local_only_in_new_session(
        &mut self,
        parent_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if parent_idx >= self.sessions.len() || self.sessions[parent_idx].deleted {
            return;
        }
        let parent = &self.sessions[parent_idx];
        let workspace = parent.history.workspace.clone();
        let parent_key = parent.history.key.clone();
        let root_key = parent
            .history
            .link
            .as_ref()
            .map(|l| l.root_key.clone())
            .unwrap_or_else(|| parent_key.clone());
        let parent_title = parent.history.meta.title_or(parent.title());
        let parent_session_id = parent.history.resume.clone();
        let plan_snapshot = parent.plan.clone().or_else(|| parent.history.plan.clone());
        let mut modified_files = Vec::new();
        for turn in parent.conversation.turns.iter().rev() {
            if let Some(ch) = &turn.changes {
                for f in &ch.files {
                    if !modified_files.contains(&f.path) {
                        modified_files.push(f.path.clone());
                    }
                }
            }
        }
        let total_turns = parent.conversation.turns.len();
        let start = total_turns.saturating_sub(3);
        let recent_turns: Vec<(String, String)> = parent.conversation.turns[start..]
            .iter()
            .map(|t| {
                let answer = t
                    .steps
                    .iter()
                    .filter_map(|step| match step {
                        Step::Text(ans) => Some(ans.text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                (t.prompt.clone(), answer)
            })
            .collect();
        let draft = session_link::build_local_only_continuation_draft(
            &parent_title,
            parent_session_id.as_deref(),
            None,
            plan_snapshot.as_ref(),
            &modified_files,
            &recent_turns,
            total_turns,
        );
        let mut history = History::new(workspace.clone());
        history.project_id = Some(project::normalize_workspace_key(&workspace));
        history.resume = None;
        if let Some(profile) = self.projects.get_for_workspace(&workspace)
            && let Some(pm) = profile.preset.permission_mode
        {
            history.permission_mode = Some(pm.as_str().to_owned());
        } else {
            history.permission_mode = parent.history.permission_mode.clone();
        }
        history.draft = draft;
        history.link = Some(SessionLink {
            parent_key,
            parent_session_id,
            root_key,
            kind: SessionLinkKind::Handoff,
            parent_title: Some(parent_title),
            source_turn_id: None,
            source_git_sha: None,
            phase_label: None,
            created_at_ms: clock::now_ms(),
        });
        let id = SessionId(self.next_session_id);
        self.next_session_id += 1;
        let idx = self.sessions.len();
        self.sessions.push(Session::new(
            id,
            history,
            self.palette,
            Some(&self.draft_store),
            Some(&self.viewport_store),
            window,
            cx,
        ));
        self.select(idx, window, cx);
        self.save_session(idx, cx);
    }

    fn prompt_event(
        &mut self,
        sid: SessionId,
        input: &Entity<PromptInput>,
        event: &PromptEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(sid) else {
            return;
        };
        match event {
            PromptEvent::Submit if index == self.active => self.steer_or_send(window, cx),
            PromptEvent::QueueSubmit if index == self.active => self.queue_or_send(window, cx),
            PromptEvent::Submit | PromptEvent::QueueSubmit => {}
            PromptEvent::Changed | PromptEvent::Moved => {
                let (caret, text, sel, rev) = {
                    let read = input.read(cx);
                    let (sel, rev) = read.selection();
                    (read.caret(), read.text().to_owned(), sel, rev)
                };
                if *event == PromptEvent::Changed {
                    let session = &mut self.sessions[index];
                    session.draft_revision = session.draft_revision.saturating_add(1);
                    session.draft_dirty = true;
                    // Prune mentions whose word-boundary chip token was removed or altered.
                    let before_len = session.mentions.len();
                    let tokens: Vec<String> = session.mentions.iter().map(Mention::token).collect();
                    let valid_ranges = mention::ranges(&text, &tokens);
                    session.mentions.retain(|m| {
                        let tok = m.token();
                        valid_ranges.iter().any(|r| text.get(r.clone()) == Some(tok.as_str()))
                    });
                    if session.mentions.len() != before_len {
                        let chips: Vec<String> = session.mentions.iter().map(Mention::token).collect();
                        let input_clone = input.clone();
                        input_clone.update(cx, |editor, cx| editor.set_chips(chips, cx));
                    }
                    // A dismissed token stays dismissed only while it is the one being typed.
                    let session = &mut self.sessions[index];
                    if session.mention_dismissed.is_some()
                        && active_token(&text, caret).map(|(_, start, _)| start) != session.mention_dismissed
                    {
                        session.mention_dismissed = None;
                    }
                } else {
                    let session = &mut self.sessions[index];
                    if (text, sel, rev) != session.draft_last_saved {
                        session.draft_dirty = true;
                    }
                }
                if self.sessions[index].draft_dirty {
                    self.persist_session_draft(index, cx);
                }
                if index == self.active {
                    self.refresh_mentions(cx);
                }
                cx.notify()
            }
            PromptEvent::Paste if index == self.active => {
                if self.sessions[index].conversation.busy || self.sessions[index].replay.is_some() {
                    return;
                }
                let Some(item) = cx.read_from_clipboard() else {
                    return;
                };
                let mut paths = Vec::new();
                let mut pasted_image = None;
                for entry in item.entries() {
                    match entry {
                        gpui::ClipboardEntry::ExternalPaths(ext) => {
                            paths.extend(ext.paths().iter().cloned());
                        }
                        gpui::ClipboardEntry::Image(img) if pasted_image.is_none() => {
                            pasted_image = Some(img.clone());
                        }
                        _ => {}
                    }
                }
                if !paths.is_empty() {
                    self.attach_paths(paths, cx);
                    return;
                }
                if let Some(img) = pasted_image {
                    let session = &mut self.sessions[index];
                    if session.attachments.len() >= MAX_ATTACHMENTS {
                        session.status = Some(format!(
                            "Each prompt can include up to {MAX_ATTACHMENTS} files."
                        ));
                    } else {
                        let name = format!("clipboard-{}.{}", img.id, img.format.extension());
                        match Attachment::from_image_bytes(name, img.bytes) {
                            Ok(att) => {
                                session.status = None;
                                session.attachments.push(att);
                            }
                            Err(err) => session.status = Some(err),
                        }
                    }
                    cx.notify();
                    return;
                }
                if let Some(raw_text) = item.text() {
                    let normalized = raw_text.replace("\r\n", "\n").replace('\r', "\n");
                    if let Some((prose, tables)) = strip::extract_paste_tables(&normalized) {
                        for table in tables {
                            self.sessions[index].pasted.push(strip::PastedItem::Table(table));
                        }
                        if !prose.trim().is_empty() {
                            let input_clone = input.clone();
                            input_clone.update(cx, |editor, cx| editor.insert(&prose, window, cx));
                        }
                        cx.notify();
                    } else if let Some(table) = strip::parse_table(&normalized) {
                        self.sessions[index].pasted.push(strip::PastedItem::Table(table));
                        cx.notify();
                    } else if let Some(large) = strip::classify_large_paste(&normalized) {
                        self.sessions[index].pasted.push(large);
                        cx.notify();
                    } else {
                        let input_clone = input.clone();
                        input_clone.update(cx, |editor, cx| editor.insert(&normalized, window, cx));
                    }
                }
            }
            PromptEvent::Paste => {}
            PromptEvent::Popup(key) if index == self.active => self.mention_key(*key, window, cx),
            PromptEvent::Popup(_) => {}
            PromptEvent::RecallPrevious | PromptEvent::RecallNext if index == self.active => {
                let previous = *event == PromptEvent::RecallPrevious;
                let current = input.read(cx).text().to_owned();
                let session = &mut self.sessions[index];
                if session.sent.is_empty() {
                    return;
                }
                // Only recall over an empty draft or one that is itself a recalled message.
                if !current.trim().is_empty() && session.recall.is_none() {
                    return;
                }
                if session.recall.is_none() && previous {
                    session.recall_draft = Some(current);
                }
                let last = session.sent.len() - 1;
                let next = match (session.recall, previous) {
                    (None, true) => Some(last),
                    (None, false) => None,
                    (Some(i), true) => Some(i.saturating_sub(1)),
                    (Some(i), false) if i < last => Some(i + 1),
                    (Some(_), false) => None,
                };
                session.recall = next;
                let text = match next {
                    Some(i) => session.sent[i].clone(),
                    None => session.recall_draft.take().unwrap_or_default(),
                };
                let input_clone = input.clone();
                input_clone.update(cx, |editor, cx| editor.set_text(&text, cx));
            }
            PromptEvent::RecallPrevious | PromptEvent::RecallNext => {}
        }
    }

    fn ensure_connected(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        if self.connect(index, cx) {
            return true;
        }
        let session = &mut self.sessions[index];
        if let Connection::Failed(message) = &session.connection {
            session.status = Some(message.clone());
        }
        cx.notify();
        false
    }

    fn toggle_tool_expanded(&mut self, is_prior: bool, turn: usize, index: usize, cx: &mut Context<Self>) {
        let active = self.active;
        let mut changed = false;
        let session = &mut self.sessions[active];
        session.list.pause_following_tail();
        if let Some(t) = session.conversation.turns.get_mut(turn) {
            let steps = if is_prior { &mut t.prior_steps } else { &mut t.steps };
            if let Some(Step::Tool(tool)) = steps.get_mut(index) {
                tool.expanded = !tool.expanded;
                changed = true;
            }
        }
        if changed {
            self.save_session(active, cx);
        }
        self.remeasure(turn);
        cx.notify();
    }

    fn dispatch_prompt(
        &mut self,
        index: usize,
        prompt: String,
        names: Vec<String>,
        content: Vec<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if !self.ensure_connected(index, cx) {
            return None;
        }
        let session = &mut self.sessions[index];
        let connecting = session.connection != Connection::Ready;
        let turns = session.conversation.turns.len();
        let attempt_id = session.run_state.begin_attempt(clock::now_ms(), connecting);
        session.conversation.submit(prompt.clone(), names, connecting);
        session.conversation.sync_from_run_state(&session.run_state);
        if session.draft_target == DraftTarget::NewChat {
            session.draft_target = DraftTarget::Conversation(session.history.key.clone());
            session.draft_base_revision = 0;
        }
        session.list.splice(turns..turns, 1);
        // Sending jumps back to the latest turn and follows it again.
        session.list.set_follow_mode(FollowMode::Tail);
        session.sent.push(prompt);
        session.recall = None;
        let ok = self.dispatch_after_checkpoint(index, turns, attempt_id, content, cx);
        self.save_session(index, cx);
        self.save_prefs();
        ok.then_some(attempt_id)
    }

    fn dispatch_after_checkpoint(
        &mut self,
        index: usize,
        turn_index: usize,
        attempt_id: u64,
        content: Vec<serde_json::Value>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(index) else {
            return false;
        };
        if session.agent.is_none() {
            self.settle_local_disconnect(index, "Prime Agent disconnected.".into(), cx);
            return false;
        }
        // Replay and local-only sessions do not take shadow-Git snapshots; send synchronously.
        if session.replay.is_some() || session.origin == SessionOrigin::LocalOnly {
            let ok = session
                .agent
                .as_ref()
                .is_some_and(|agent| agent.prompt_attempt(attempt_id, content));
            if ok {
                session.status = None;
            } else {
                self.settle_local_disconnect(index, "Prime Agent disconnected.".into(), cx);
            }
            return ok;
        }
        let read_only = !session.mode.allows_write()
            || session.permission_mode == PermissionMode::ReadOnly;
        let sid = session.id;
        let conn_gen = session.connection_gen;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        session.pending_turn_cp = Some((turn_index, rx));
        session.status = None;

        // Read-only modes dispatch immediately (0ms wait) while the TurnStart snapshot runs
        // in the background so casual queries never block on workspace scanning.
        if read_only {
            let ok = session
                .agent
                .as_ref()
                .is_some_and(|agent| agent.prompt_attempt(attempt_id, content));
            if !ok {
                session.pending_turn_cp = None;
                self.settle_local_disconnect(index, "Prime Agent disconnected.".into(), cx);
                return false;
            }
            cx.background_executor()
                .spawn(async move {
                    let store = ShadowStore::open(workspace);
                    let cp = store
                        .snapshot(CheckpointLabel {
                            session_id,
                            turn: turn_index as u32,
                            phase: CpPhase::TurnStart,
                        })
                        .ok();
                    let _ = tx.send(cp);
                })
                .detach();
            return true;
        }

        // Editing modes give the incremental TurnStart snapshot a short 250ms head start so
        // fast workspaces preserve pre-turn capture ordering while large workspaces never stall.
        let dispatched = Rc::new(Cell::new(false));
        let pending_content = Rc::new(RefCell::new(Some(content)));
        let dispatch_once = {
            let dispatched = dispatched.clone();
            let pending_content = pending_content.clone();
            move |shell: &mut Shell, cx: &mut Context<Shell>| {
                if dispatched.get() {
                    return;
                }
                let Some(idx) = shell.index_of(sid) else {
                    dispatched.set(true);
                    return;
                };
                if shell.sessions[idx].connection_gen != conn_gen
                    || shell.sessions[idx].run_state.active_attempt_id != Some(attempt_id)
                    || shell.sessions[idx].conversation.turns.len() <= turn_index
                {
                    dispatched.set(true);
                    shell.sessions[idx].pending_turn_cp = None;
                    return;
                }
                dispatched.set(true);
                if shell.sessions[idx].run_state.is_stopping() {
                    shell.sessions[idx].pending_turn_cp = None;
                    // User explicitly stopped before stdin send: settle cleanly without
                    // misclassifying cancellation as a rejected send.
                    if shell.sessions[idx]
                        .pending_send_draft
                        .as_ref()
                        .is_some_and(|p| p.attempt_id == attempt_id)
                    {
                        shell.sessions[idx].pending_send_draft = None;
                    }
                    shell.settle_local_cancelled(idx, attempt_id, cx);
                    return;
                }
                let Some(content) = pending_content.borrow_mut().take() else {
                    return;
                };
                let ok = shell.sessions[idx]
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.prompt_attempt(attempt_id, content));
                if !ok {
                    shell.settle_local_disconnect(idx, "Prime Agent disconnected.".into(), cx);
                }
            }
        };
        let dispatch_on_cp = dispatch_once.clone();
        cx.spawn(async move |shell, cx| {
            let cp = cx
                .background_executor()
                .spawn(async move {
                    let store = ShadowStore::open(workspace);
                    store
                        .snapshot(CheckpointLabel {
                            session_id,
                            turn: turn_index as u32,
                            phase: CpPhase::TurnStart,
                        })
                        .ok()
                })
                .await;
            let _ = tx.send(cp);
            let _ = shell.update(cx, |shell, cx| {
                dispatch_on_cp(shell, cx);
            });
        })
        .detach();
        cx.spawn(async move |shell, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = shell.update(cx, |shell, cx| {
                dispatch_once(shell, cx);
            });
        })
        .detach();
        true
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        if self.sessions[index].conversation.busy
            || self.sessions[index].attaching
            || self.os_dialog_open
            || self.sessions[index].replay.is_some()
            || self.sessions[index].origin == SessionOrigin::LocalOnly
        {
            return;
        }
        let (raw_prompt, raw_sel, raw_rev) = {
            let read = self.sessions[index].draft_input.read(cx);
            let (sel, rev) = read.selection();
            (read.text().to_owned(), sel, rev)
        };
        let session = &self.sessions[index];
        if raw_prompt.trim().is_empty() && session.attachments.is_empty() && session.pasted.is_empty() {
            return;
        }
        let prompt = if session.pasted.is_empty() {
            raw_prompt.clone()
        } else {
            let mut blocks = Vec::new();
            for item in &session.pasted {
                match item {
                    strip::PastedItem::Table(t) => blocks.push(strip::format_markdown_table(t)),
                    strip::PastedItem::LargeText { raw, .. } => blocks.push(raw.clone()),
                }
            }
            let pasted_joined = blocks.join("\n\n");
            if raw_prompt.trim().is_empty() {
                pasted_joined
            } else {
                format!("{raw_prompt}\n\n{pasted_joined}")
            }
        };
        if !self.ensure_connected(index, cx) {
            return;
        }
        let reply = self.sessions[index].reply_to.take();
        let session = &self.sessions[index];
        let mut body_prompt = String::new();
        if let Some(prefix) = session.mode.prompt_prefix() {
            body_prompt.push_str(prefix);
        }
        if let Some(perm_prefix) = session.permission_mode.prompt_prefix(session.caps.permissions) {
            body_prompt.push_str(perm_prefix);
        }
        body_prompt.push_str(&prompt);
        let wire_prompt = match &reply {
            Some(quoted) => crate::export::format_reply_prompt(quoted, &body_prompt),
            None => body_prompt,
        };
        let mut content = vec![serde_json::json!({"type":"text","text":wire_prompt})];
        content.extend(
            session
                .attachments
                .iter()
                .map(|attachment| attachment.content.clone()),
        );
        // Mentions whose chip is still in the prompt: embedded text when the agent takes
        // embedded context, links otherwise (ACP `resource` / `resource_link`).
        let embeds = session.agent.as_ref().is_some_and(SessionHandle::embeds_context);
        content.extend(mention::blocks(&prompt, &session.mentions, embeds));
        let names = session
            .attachments
            .iter()
            .map(|attachment| attachment.name.clone())
            .collect();
        let submitted_target = self.sessions[index].draft_target.clone();
        if let Some(attempt_id) = self.dispatch_prompt(index, prompt, names, content, cx) {
            let draft_input = {
                let session = &mut self.sessions[index];
                if let Some(last_turn) = session.conversation.turns.last_mut() {
                    last_turn.reply_to = reply;
                }
                session.attachments.clear();
                session.pasted.clear();
                session.recall_draft = None;
                session.mentions.clear();
                session.mention_dismissed = None;
                session.reply_to = None;
                session.draft_revision = session.draft_revision.saturating_add(1);
                session.draft_dirty = false;
                session.draft_input.clone()
            };
            self.mention_popup = None;
            draft_input.update(cx, |draft, cx| {
                draft.set_popup(false);
                draft.set_chips(Vec::new(), cx);
                draft.restore_state("", 0..0, false, cx);
                draft.set_placeholder(PLACEHOLDER_FOLLOW, cx);
            });
            let post_clear_rev = self.sessions[index].draft_revision;
            self.sessions[index].draft_dirty = false;
            self.sessions[index].pending_send_draft = Some(PendingSendDraft {
                attempt_id,
                post_clear_rev,
                submitted_text: raw_prompt,
                submitted_sel: raw_sel,
                submitted_reversed: raw_rev,
                submitted_target,
            });
            let handle = draft_input.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        } else {
            self.sessions[index].pending_send_draft = None;
            self.sessions[index].reply_to = reply;
        }
        cx.notify();
    }

    fn set_feedback(&mut self, key: impl Into<String>, label: impl Into<String>, cx: &mut Context<Self>) {
        self.action_feedback
            .insert(key.into(), (label.into(), Instant::now()));
        cx.notify();
    }

    fn feedback_label(&self, key: &str) -> Option<&str> {
        self.action_feedback
            .get(key)
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
            .map(|(label, _)| label.as_str())
    }

    fn copy_with_feedback(
        &mut self,
        feedback_key: String,
        label: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.set_feedback(feedback_key, label, cx);
    }

    fn quote_reply(
        &mut self,
        sender: crate::export::ReplySender,
        turn_index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snippet = crate::export::make_reply_snippet(text, 140);
        if snippet.is_empty() {
            return;
        }
        self.sessions[self.active].reply_to = Some(crate::export::QuotedReply {
            sender,
            turn_index,
            snippet,
        });
        let handle = self.draft().read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    fn clear_reply(&mut self, cx: &mut Context<Self>) {
        if self.sessions[self.active].reply_to.take().is_some() {
            cx.notify();
        }
    }

    fn inline_pasted_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if index >= session.pasted.len() || session.conversation.busy {
            return;
        }
        let item = session.pasted.remove(index);
        let text = match item {
            strip::PastedItem::Table(t) => strip::format_markdown_table(&t),
            strip::PastedItem::LargeText { raw, .. } => raw,
        };
        let draft = session.draft_input.clone();
        draft.update(cx, |editor, cx| editor.insert(&text, window, cx));
        cx.notify();
    }

    fn start_edit_turn(&mut self, turn_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let session = &self.sessions[index];
        if self.os_dialog_open
            || session.replay.is_some()
            || session.origin == SessionOrigin::LocalOnly
        {
            return;
        }
        let Some(prompt) = session
            .conversation
            .turns
            .get(turn_index)
            .map(|t| t.prompt.clone())
        else {
            return;
        };
        let edit_input = {
            let session = &mut self.sessions[index];
            session.editing_turn = Some(turn_index);
            session.pending_edit_submit = None;
            session.edit_input.clone()
        };
        edit_input.update(cx, |input, cx| input.set_text(&prompt, cx));
        let handle = edit_input.read(cx).focus().clone();
        window.focus(&handle, cx);
        self.remeasure(turn_index);
        cx.notify();
    }

    fn cancel_edit_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let changed = self.sessions[index].editing_turn.take();
        self.sessions[index].pending_edit_submit = None;
        if let Some(turn) = changed {
            self.remeasure(turn);
        }
        let handle = self.draft().read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    fn commit_edit_turn(&mut self, sid: SessionId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(sid) else {
            return;
        };
        let Some(turn_index) = self.sessions[index].editing_turn.take() else {
            return;
        };
        let new_prompt = self.sessions[index].edit_input.read(cx).text().trim().to_owned();
        if new_prompt.is_empty() {
            self.remeasure(turn_index);
            cx.notify();
            return;
        }
        if self.sessions[index].conversation.busy {
            // Live ongoing turn: cancel current generation, then run the edited prompt once settled.
            self.sessions[index].pending_edit_submit = Some((turn_index, new_prompt));
            if let Some(agent) = &self.sessions[index].agent {
                if agent.cancel() {
                    self.sessions[index].conversation.stopping = true;
                } else {
                    self.sessions[index].pending_edit_submit = None;
                }
            }
        } else {
            self.submit_edited_turn(index, turn_index, new_prompt, cx);
        }
        let handle = self.sessions[index].draft_input.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    fn submit_edited_turn(
        &mut self,
        index: usize,
        turn_index: usize,
        new_prompt: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.sessions.get(index) else {
            return false;
        };
        if session.origin == SessionOrigin::LocalOnly || session.replay.is_some() {
            return false;
        }
        if !self.ensure_connected(index, cx) {
            return false;
        }
        let wire_prompt = {
            let session = &self.sessions[index];
            let reply = session
                .conversation
                .turns
                .get(turn_index)
                .and_then(|t| t.reply_to.as_ref());
            let mut prefixed = String::new();
            if let Some(prefix) = session.mode.prompt_prefix() {
                prefixed.push_str(prefix);
            }
            if let Some(perm_prefix) = session.permission_mode.prompt_prefix(session.caps.permissions) {
                prefixed.push_str(perm_prefix);
            }
            prefixed.push_str(&new_prompt);
            match reply {
                Some(quoted) => crate::export::format_reply_prompt(quoted, &prefixed),
                None => prefixed,
            }
        };
        let session = &mut self.sessions[index];
        let connecting = session.connection != Connection::Ready;
        let attempt_id = session.run_state.begin_attempt(clock::now_ms(), connecting);
        if !session
            .conversation
            .begin_edit_turn(turn_index, new_prompt.clone(), connecting)
        {
            session.run_state.settle_local_cancelled(clock::now_ms());
            return false;
        }
        session.conversation.sync_from_run_state(&session.run_state);
        session.prune_expansions_from_turn(turn_index);
        session.scroll_sync.invalidate();
        session.list.reset(session.conversation.turns.len());
        session.list.set_follow_mode(FollowMode::Tail);
        session.sent.push(new_prompt);
        session.recall = None;
        let content = vec![serde_json::json!({"type":"text","text":wire_prompt})];
        let ok = self.dispatch_after_checkpoint(index, turn_index, attempt_id, content, cx);
        self.persist_viewport_state(index, None, cx);
        self.save_session(index, cx);
        self.save_prefs();
        cx.notify();
        ok
    }

    fn export_markdown_file(
        &mut self,
        feedback_key: String,
        suggested_name: String,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.os_dialog_open {
            return;
        }
        let dir = self.session().history.workspace.clone();
        let result = cx.prompt_for_new_path(&dir, Some(&suggested_name));
        self.os_dialog_open = true;
        cx.spawn_in(window, async move |shell, cx| {
            let chosen = result.await;
            let _ = cx.update(|_, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.os_dialog_open = false;
                    match chosen {
                        Ok(Ok(Some(path))) => {
                            if let Err(error) = crate::export::write_exported_file(&path, &content) {
                                shell.storage_error = Some(format!("Export · {error}"));
                            } else {
                                shell.set_feedback(feedback_key.clone(), "Saved", cx);
                            }
                        }
                        Ok(Err(error)) => {
                            shell.storage_error = Some(format!("Export · {error}"));
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn retry_turn(&mut self, turn_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let session = &mut self.sessions[index];
        if session.conversation.busy || session.attaching || self.os_dialog_open {
            return;
        }
        if session.origin == SessionOrigin::LocalOnly {
            session.status = Some("Local-only history is read-only (session unavailable on engine).".into());
            cx.notify();
            return;
        }
        if session.replay.is_some() {
            session.status = Some(
                "Replay: cannot retry a test fixture (no Prime Agent is connected).".into(),
            );
            cx.notify();
            return;
        }
        let Some(prompt) = session
            .conversation
            .turns
            .get(turn_index)
            .map(|turn| turn.prompt.clone())
        else {
            return;
        };
        if prompt.trim().is_empty() {
            session.status = Some("Reattach files to retry a file-only prompt.".into());
            cx.notify();
            return;
        }
        let mut wire_prompt = String::new();
        if let Some(prefix) = session.mode.prompt_prefix() {
            wire_prompt.push_str(prefix);
        }
        if let Some(perm_prefix) = session.permission_mode.prompt_prefix(session.caps.permissions) {
            wire_prompt.push_str(perm_prefix);
        }
        wire_prompt.push_str(&prompt);
        let content = vec![serde_json::json!({"type":"text","text":wire_prompt})];
        if self.dispatch_prompt(index, prompt, Vec::new(), content, cx).is_some() {
            let handle = self.sessions[index].draft_input.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn reconnect(&mut self, index: usize, cx: &mut Context<Self>) {
        let session = &mut self.sessions[index];
        if session.conversation.busy || session.replay.is_some() {
            return;
        }
        session.connection_gen += 1;
        session.agent = None;
        session.connection = Connection::Idle;
        session.run_state.reset_connection();
        session.conversation.sync_from_run_state(&session.run_state);
        session.status = None;
        let _ = self.ensure_connected(index, cx);
        cx.notify();
    }

    /// Triggers an immediate retry when reconnecting in the background, or reconnects if failed.
    fn reconnect_now(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        if session.replay.is_some() || session.origin == SessionOrigin::LocalOnly {
            return;
        }
        if matches!(session.connection, Connection::Reconnecting { .. })
            && let Some(agent) = &session.agent
        {
            if agent.reconnect_now() {
                cx.notify();
            }
            return;
        }
        self.reconnect(index, cx);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let index = self.active;
        let session = &mut self.sessions[index];
        session.pending_ask = None;
        session.pending_setting_approval = None;
        if !session.run_state.is_busy() || session.run_state.is_stopping() {
            cx.notify();
            return;
        }
        if session.replay.is_some() {
            self.settle_local_disconnect(index, "Replay stopped.".into(), cx);
        } else if session.agent.as_ref().is_some_and(SessionHandle::cancel) {
            session.run_state.request_stop();
            session.conversation.sync_from_run_state(&session.run_state);
            cx.notify();
        } else {
            self.settle_local_disconnect(index, "Prime Agent disconnected.".into(), cx);
        }
    }

    /// Sends a model or effort choice; `close` closes the popover (a model pick does, an effort
    /// pick leaves it open).
    fn set_config(&mut self, config_id: String, value: String, close: bool, cx: &mut Context<Self>) {
        if self.sessions[self.active].agent.is_none()
            && self.sessions[self.active].replay.is_none()
            && self.sessions[self.active].origin != SessionOrigin::LocalOnly
        {
            let _ = self.connect(self.active, cx);
        }
        let draft_now = self.draft().read(cx).text().to_owned();
        let session = &mut self.sessions[self.active];
        if let Some(agent) = &session.agent
            && agent.set_config(config_id.clone(), value.clone())
        {
            // The agent answers with the refreshed options (and republishes them), or queues while connecting.
            session.pickers.select(&config_id, &value);
            session.window = model_window(&session.pickers);
            if session.history.should_persist(&session.conversation.turns, &draft_now) {
                self.save_session(self.active, cx);
            }
        }
        if close {
            self.menu.close();
        }
        cx.notify();
    }

    fn respond_to_permission(
        &mut self,
        request: serde_json::Value,
        option: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let session = &mut self.sessions[self.active];
        if session.conversation.stopping {
            return;
        }
        if let Some(index) = session
            .permissions
            .iter()
            .position(|pending| pending.id == request)
        {
            if session.replay.is_some() {
                // A replay has no engine to answer: the card goes and nothing is sent.
                session.permissions.remove(index);
                let len = session.permissions.len();
                session.pager.removed(index, len);
                session.run_state.set_waiting_for_approval(len);
                session.status = Some("Replay: that answer went nowhere (no Prime Agent is connected).".into());
                cx.notify();
            } else if session
                .agent
                .as_ref()
                .is_some_and(|agent| agent.answer_permission(request, option))
            {
                session.permissions.remove(index);
                let len = session.permissions.len();
                session.pager.removed(index, len);
                session.run_state.set_waiting_for_approval(len);
                cx.notify();
            } else {
                self.settle_local_disconnect(self.active, "Prime Agent disconnected.".into(), cx);
            }
        }
    }

    fn sync_app_mcp(&self) {
        let Some(srv) = &self.app_mcp else { return };
        let session = self.session();
        let session_id = session
            .history
            .resume
            .clone()
            .unwrap_or_else(|| session.id.0.to_string());
        srv.set_workspace_snapshot(WorkspaceSnapshot {
            workspace: session.history.workspace.clone(),
            session_id,
            mode: session.mode,
            permission_mode: session.permission_mode,
        });
    }

    fn session_index_for_mcp(&self, session_id: &str) -> Option<usize> {
        let rows: Vec<(bool, &str, Option<&str>, u64)> = self
            .sessions
            .iter()
            .map(|s| (s.deleted, s.history.key.as_str(), s.history.resume.as_deref(), s.id.0))
            .collect();
        resolve_mcp_session_index(&rows, session_id)
    }

    fn palette_from_system(&self, system_dark: bool) -> Palette {
        let palette = if self.prefs.theme.is_dark(system_dark) {
            Palette::dark()
        } else {
            Palette::light()
        };
        palette.with_accent(self.prefs.accent)
    }

    fn handle_app_mcp_event(&mut self, event: AppMcpEvent, cx: &mut Context<Self>) {
        match event {
            AppMcpEvent::PlanUpdated { session_id, plan } => {
                let Some(idx) = self.session_index_for_mcp(&session_id) else {
                    return;
                };
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.history.plan = Some(plan.clone());
                    session.plan = Some(plan);
                }
                cx.notify();
            }
            AppMcpEvent::SettingApplied { applied, .. } => {
                self.apply_setting_value(&applied.key, &applied.new_value, cx);
                self.setting_toast = Some((applied, Instant::now()));
                cx.notify();
            }
            AppMcpEvent::SettingApprovalRequested {
                session_id,
                proposal,
                reply,
            } => {
                let Some(idx) = self.session_index_for_mcp(&session_id) else {
                    let _ = reply.send(false);
                    return;
                };
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.pending_setting_approval = Some(PendingSettingApproval {
                        proposal,
                        reply: Some(reply),
                    });
                }
                cx.notify();
            }
            AppMcpEvent::AskUser {
                session_id,
                question,
                options,
                allow_free_text,
                reply,
            } => {
                let Some(idx) = self.session_index_for_mcp(&session_id) else {
                    let _ = reply.send(Err("Session unavailable.".into()));
                    return;
                };
                let Some(sid) = self.sessions.get(idx).map(|s| s.id) else {
                    let _ = reply.send(Err("Session unavailable.".into()));
                    return;
                };
                let theme = self.palette.theme;
                let input = cx.new(|cx| {
                    let mut ed = ImeInput::new(cx, "Type your answer…");
                    ed.set_bare(true);
                    ed.set_theme(theme, cx);
                    ed
                });
                cx.subscribe(&input, move |shell, _, event: &ImeEvent, cx| {
                    if let ImeEvent::Enter { .. } = event {
                        shell.submit_pending_ask_text(sid, cx);
                    }
                })
                .detach();
                if let Some(session) = self.sessions.get_mut(idx) {
                    session.pending_ask = Some(PendingAsk {
                        question,
                        options,
                        allow_free_text,
                        reply: Some(reply),
                        input,
                    });
                }
                cx.notify();
            }
            AppMcpEvent::AuditEntry { .. } => {}
        }
    }

    fn apply_setting_value(&mut self, key: &str, value: &serde_json::Value, cx: &mut Context<Self>) {
        match key {
            "theme" => {
                if let Some(choice) = value.as_str().and_then(ThemeChoice::parse) {
                    self.save_theme(choice);
                    let pal = self.palette_from_system(self.last_system_dark);
                    self.apply_palette(pal, cx);
                }
            }
            "accent" => {
                if let Some(raw) = value.as_str()
                    && let Some(acc) = Accent::ALL.into_iter().find(|a| a.key() == raw)
                {
                    self.prefs.accent = acc;
                    if let Err(error) = self.prefs.save() {
                        self.storage_error = Some(format!("Preferences · {error}"));
                    }
                    let pal = self.palette_from_system(self.last_system_dark);
                    self.apply_palette(pal, cx);
                }
            }
            "reduce_motion" => {
                if let Some(on) = value.as_bool() {
                    self.set_reduce_motion(on, cx);
                }
            }
            "auto_update" => {
                if let Some(on) = value.as_bool() {
                    self.set_check_updates(on, cx);
                }
            }
            "mode" => {
                if let Some(m) = value.as_str().and_then(ModeEnvelope::parse) {
                    self.set_mode(m, cx);
                }
            }
            "permission_mode" => {
                if let Some(pm) = value.as_str().and_then(PermissionMode::parse) {
                    self.set_permission_mode(pm, cx);
                }
            }
            "sidebar_open" => {
                if let Some(on) = value.as_bool()
                    && self.sidebar.open != on
                {
                    self.sidebar.toggle(Instant::now());
                    self.save_prefs();
                }
            }
            "right_pane_open" => {
                if let Some(on) = value.as_bool()
                    && self.session().history.pane.shown != on
                {
                    self.toggle_details(cx);
                }
            }
            _ => {}
        }
    }

    fn undo_setting(&mut self, cx: &mut Context<Self>) {
        let Some((applied, _)) = self.setting_toast.take() else {
            return;
        };
        let sid = self.sessions[self.active].history.key.clone();
        if let Some(srv) = &self.app_mcp
            && let Ok(reverted) = srv.settings().undo(&sid, Some(&applied.undo_id))
        {
            self.apply_setting_value(&reverted.key, &reverted.new_value, cx);
        }
        cx.notify();
    }

    fn set_mode(&mut self, mode: ModeEnvelope, cx: &mut Context<Self>) {
        self.sessions[self.active].mode = mode;
        self.menu.close();
        self.sync_app_mcp();
        cx.notify();
    }

    fn set_permission_mode(&mut self, perm: PermissionMode, cx: &mut Context<Self>) {
        let active = self.active;
        self.sessions[active].permission_mode = perm;
        self.sessions[active].history.permission_mode = Some(perm.as_str().to_owned());
        self.sessions[active].pickers.select("permission_mode", perm.as_str());
        self.menu.close();
        self.save_session(active, cx);
        self.sync_app_mcp();
        cx.notify();
    }

    fn submit_pending_ask_text(&mut self, sid: SessionId, cx: &mut Context<Self>) {
        let Some(idx) = self.index_of(sid) else { return };
        let answer = {
            let Some(ask) = self.sessions[idx].pending_ask.as_ref() else {
                return;
            };
            ask.input.read(cx).text().trim().to_owned()
        };
        if answer.is_empty() {
            return;
        }
        self.answer_pending_ask(idx, Ok(answer), cx);
    }

    fn answer_pending_ask(&mut self, idx: usize, answer: Result<String, String>, cx: &mut Context<Self>) {
        let Some(mut ask) = self.sessions.get_mut(idx).and_then(|s| s.pending_ask.take()) else {
            return;
        };
        if let Some(reply) = ask.reply.take() {
            let _ = reply.send(answer);
        }
        cx.notify();
    }

    fn answer_pending_setting(&mut self, idx: usize, approve: bool, cx: &mut Context<Self>) {
        let Some(mut pending) = self
            .sessions
            .get_mut(idx)
            .and_then(|s| s.pending_setting_approval.take())
        else {
            return;
        };
        if let Some(reply) = pending.reply.take() {
            let _ = reply.send(approve);
        }
        cx.notify();
    }

    fn measure_scroll_state(&self, session: &Session) -> ScrollObservedState {
        let following_tail = session.list.is_following_tail();
        let max_y = f32::from(session.list.max_offset_for_scrollbar().y);
        let cur_y = -f32::from(session.list.scroll_px_offset_for_scrollbar().y);
        let away = away_from_latest_metrics(
            !session.conversation.turns.is_empty(),
            following_tail,
            max_y,
            cur_y,
        );
        ScrollObservedState {
            top_item: session.list.logical_scroll_top().item_ix,
            away,
            following_tail,
        }
    }

    fn capture_viewport_anchor(&self, session: &Session) -> Option<ViewportAnchor> {
        let count = session.conversation.turns.len();
        if count == 0 {
            return None;
        }
        if session.list.is_following_tail() {
            return Some(ViewportAnchor {
                turn_index: count - 1,
                offset_in_item_px: 0.0,
                follow_tail: true,
            });
        }
        let top = session.list.logical_scroll_top();
        ViewportAnchor {
            turn_index: top.item_ix,
            offset_in_item_px: f32::from(top.offset_in_item).max(0.0),
            follow_tail: false,
        }
        .clamped_for_turns(count)
    }

    fn flush_viewport_anchor_now(&mut self, index: usize, cx: &App) {
        if let Some(s) = self.sessions.get_mut(index) {
            s.viewport_flush_gen = s.viewport_flush_gen.wrapping_add(1);
        }
        let anchor = self
            .sessions
            .get(index)
            .and_then(|s| self.capture_viewport_anchor(s));
        self.persist_viewport_state(index, anchor, cx);
    }

    fn schedule_viewport_anchor_flush(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(index) else {
            return;
        };
        if session.replay.is_some()
            || session.deleted
            || !session
                .history
                .should_persist(&session.conversation.turns, &session.history.draft)
        {
            return;
        }
        session.viewport_flush_gen = session.viewport_flush_gen.wrapping_add(1);
        let expected_flush_gen = session.viewport_flush_gen;
        let sid = session.id;
        cx.spawn(async move |shell, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                if shell.sessions[idx].viewport_flush_gen != expected_flush_gen {
                    return;
                }
                let anchor = shell.capture_viewport_anchor(&shell.sessions[idx]);
                shell.persist_viewport_state(idx, anchor, cx);
            });
        })
        .detach();
    }

    fn reconcile_viewport_after_layout(
        &mut self,
        session_id: SessionId,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.sessions.get_mut(self.active) else {
            return;
        };
        if active.id != session_id || active.deleted {
            return;
        }
        active.last_layout_size.set((width, height));
        let mut need_refresh = false;
        if let Some(anchor) = active.pending_restore_anchor.take() {
            let count = active.conversation.turns.len();
            if let Some(clamped) = anchor.clamped_for_turns(count)
                && !clamped.follow_tail
            {
                let max_y = f32::from(active.list.max_offset_for_scrollbar().y);
                let cur_y = -f32::from(active.list.scroll_px_offset_for_scrollbar().y);
                if max_y > 0. && cur_y > max_y + 0.5 {
                    active.list.scroll_to_end();
                } else {
                    active.list.set_follow_mode(FollowMode::Tail);
                    active.list.scroll_to(ListOffset {
                        item_ix: clamped.turn_index,
                        offset_in_item: px(clamped.offset_in_item_px),
                    });
                }
                need_refresh = true;
            }
        }
        let observed = self.measure_scroll_state(&self.sessions[self.active]);
        if self.sessions[self.active].scroll_sync.last_observed.get() != Some(observed) {
            self.sessions[self.active]
                .scroll_sync
                .last_observed
                .set(Some(observed));
            need_refresh = true;
        }
        if need_refresh {
            window.refresh();
            cx.notify();
        }
    }

    fn finish_transcript_scroll(
        &mut self,
        session_id: SessionId,
        expected_gen: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_idx = self.active;
        let Some(active) = self.sessions.get(active_idx) else {
            return;
        };
        if active.id != session_id
            || active.deleted
            || active.scroll_sync.generation.get() != expected_gen
        {
            return;
        }
        let observed = self.measure_scroll_state(active);
        if active.scroll_sync.last_observed.get() != Some(observed) {
            active.scroll_sync.last_observed.set(Some(observed));
            window.refresh();
            cx.notify();
        }
        self.schedule_viewport_anchor_flush(active_idx, cx);
    }

    #[cfg(test)]
    fn away_from_latest(&self) -> bool {
        self.measure_scroll_state(self.session()).away
    }

    // ── files ──

    fn choose_paths(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.os_dialog_open {
            return;
        }
        let session = self.session();
        if !directories
            && (session.attaching || session.conversation.busy || session.attachments.len() >= MAX_ATTACHMENTS)
        {
            return;
        }
        let target_id = session.id;
        self.menu.close();
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !directories,
            prompt: Some(if directories { "Open folder" } else { "Attach files" }.into()),
        });
        self.os_dialog_open = true;
        cx.spawn_in(window, async move |shell, cx| {
            let selection = result.await;
            let _ = cx.update(|window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.os_dialog_open = false;
                    match selection {
                        Ok(Ok(Some(paths))) if directories => {
                            if let Some(path) = paths.into_iter().next() {
                                shell.new_session(path, window, cx);
                            }
                        }
                        Ok(Ok(Some(paths))) => {
                            if let Some(idx) = shell.index_of(target_id) {
                                shell.attach_paths_to(idx, paths, cx);
                            }
                        }
                        Ok(Err(error)) => {
                            if let Some(idx) = shell.index_of(target_id) {
                                shell.sessions[idx].status = Some(error.to_string());
                            }
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            });
        })
        .detach();
        cx.notify();
    }

    fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.attach_paths_to(self.active, paths, cx);
    }

    fn attach_paths_to(&mut self, index: usize, mut paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if index >= self.sessions.len() || self.sessions[index].deleted {
            return;
        }
        let session = &self.sessions[index];
        if session.attaching || session.conversation.busy {
            return;
        }
        let remaining = MAX_ATTACHMENTS - session.attachments.len();
        let mut seen: Vec<_> = session
            .attachments
            .iter()
            .map(|file| file.path.clone())
            .collect();
        paths.retain(|path| {
            if seen.contains(path) {
                return false;
            }
            seen.push(path.clone());
            true
        });
        if paths.is_empty() {
            return;
        }
        let overflow = paths.len() > remaining;
        paths.truncate(remaining);
        let sid = session.id;
        self.sessions[index].attaching = true;
        self.sessions[index].status = Some("Reading attachments…".into());
        let results = cx
            .background_executor()
            .spawn(async move { paths.into_iter().map(Attachment::read).collect::<Vec<_>>() });
        cx.spawn(async move |shell, cx| {
            let results = results.await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                let session = &mut shell.sessions[idx];
                session.attaching = false;
                let mut errors = Vec::new();
                for result in results {
                    match result {
                        Ok(file) => session.attachments.push(file),
                        Err(error) => errors.push(error),
                    }
                }
                if overflow {
                    errors.push(format!(
                        "Each prompt can include up to {MAX_ATTACHMENTS} files."
                    ));
                }
                session.status = (!errors.is_empty()).then(|| errors.join("\n"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_turn_checkpoint(&mut self, index: usize, turn_index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(index) else {
            return;
        };
        let Some((pending_turn, rx)) = session.pending_turn_cp.take() else {
            return;
        };
        if pending_turn != turn_index || session.replay.is_some() {
            return;
        }
        let sid = session.id;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        cx.spawn(async move |shell, cx| {
            let record = cx
                .background_executor()
                .spawn(async move {
                    let before = rx.recv().ok().flatten()?;
                    let store = ShadowStore::open(workspace);
                    let after = store
                        .snapshot(CheckpointLabel {
                            session_id,
                            turn: turn_index as u32,
                            phase: CpPhase::TurnEnd,
                        })
                        .ok()?;
                    let files = store.diff(&before.id, &after.id).ok()?;
                    let mut skipped = before.skipped;
                    for s in after.skipped {
                        if !skipped.contains(&s) {
                            skipped.push(s);
                        }
                    }
                    if files.is_empty() && skipped.is_empty() {
                        return None;
                    }
                    Some(TurnChangesRecord {
                        before: before.id.0,
                        after: after.id.0,
                        files,
                        skipped,
                        undone: false,
                        before_undo: None,
                    })
                })
                .await;
            if let Some(rec) = record {
                let _ = shell.update(cx, |shell, cx| {
                    let Some(idx) = shell.index_of(sid) else {
                        return;
                    };
                    if let Some(turn) = shell.sessions[idx].conversation.turns.get_mut(turn_index) {
                        turn.changes = Some(rec);
                    }
                    shell.save_session(idx, cx);
                    if idx == shell.active {
                        shell.remeasure(turn_index);
                        if shell.visible_tab() == Some(TabKind::Review) {
                            shell.refresh_changes(cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_turn_review(&mut self, turn_index: usize, cx: &mut Context<Self>) {
        let first_path = {
            let session = &mut self.sessions[self.active];
            session.review_mode = ReviewMode::TurnChanges(turn_index);
            session
                .conversation
                .turns
                .get(turn_index)
                .and_then(|t| t.changes.as_ref())
                .and_then(|c| c.files.first())
                .map(|f| f.path.clone())
        };
        self.open_tab(TabKind::Review, cx);
        if let Some(path) = first_path {
            self.select_checkpoint_file(turn_index, path, cx);
        }
    }

    fn select_checkpoint_file(&mut self, turn_index: usize, path: String, cx: &mut Context<Self>) {
        let (sid, req, workspace, before_id, after_id, source) = {
            let session = &mut self.sessions[self.active];
            let Some(rec) = session
                .conversation
                .turns
                .get(turn_index)
                .and_then(|t| t.changes.as_ref())
            else {
                return;
            };
            let source = rec
                .files
                .iter()
                .find(|f| f.path == path)
                .and_then(|f| f.source.clone());
            session.cp_request += 1;
            session.cp_selected = Some((turn_index, path.clone()));
            session.cp_patch = None;
            (
                session.id,
                session.cp_request,
                session.history.workspace.clone(),
                CheckpointId(rec.before.clone()),
                CheckpointId(rec.after.clone()),
                source,
            )
        };
        cx.spawn(async move |shell, cx| {
            let path_bg = path.clone();
            let diff = cx
                .background_executor()
                .spawn(async move {
                    ShadowStore::open(workspace)
                        .file_diff(&before_id, &after_id, &path_bg, source.as_deref())
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(idx) = shell.index_of(sid)
                    && shell.sessions[idx].cp_request == req
                {
                    shell.sessions[idx].cp_patch = Some(diff);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn undo_turn(&mut self, turn_index: usize, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if session.cp_busy {
            return;
        }
        let Some(rec) = session
            .conversation
            .turns
            .get(turn_index)
            .and_then(|t| t.changes.clone())
        else {
            return;
        };
        if rec.undone {
            return;
        }
        session.cp_busy = true;
        session.confirm_undo_turn = None;
        session.undo_conflicts = None;
        let sid = session.id;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    ShadowStore::open(workspace)
                        .restore(
                            &CheckpointId(rec.after),
                            &CheckpointId(rec.before),
                            None,
                            &session_id,
                            turn_index as u32,
                        )
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                shell.sessions[idx].cp_busy = false;
                match result {
                    Ok(UndoResult::Applied { before_undo, .. }) => {
                        if let Some(changes) = shell.sessions[idx]
                            .conversation
                            .turns
                            .get_mut(turn_index)
                            .and_then(|t| t.changes.as_mut())
                        {
                            changes.undone = true;
                            changes.before_undo = Some(before_undo.0);
                        }
                        shell.save_session(idx, cx);
                        if idx == shell.active {
                            shell.remeasure(turn_index);
                            shell.refresh_changes(cx);
                        }
                    }
                    Ok(UndoResult::Conflicts { files }) => {
                        shell.sessions[idx].undo_conflicts = Some((turn_index, files));
                        if idx == shell.active {
                            shell.remeasure(turn_index);
                        }
                    }
                    Err(err) => {
                        shell.sessions[idx].status = Some(format!("Undo · {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn redo_turn(&mut self, turn_index: usize, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if session.cp_busy {
            return;
        }
        let Some(rec) = session
            .conversation
            .turns
            .get(turn_index)
            .and_then(|t| t.changes.clone())
        else {
            return;
        };
        let Some(before_undo) = rec.before_undo else {
            return;
        };
        if !rec.undone {
            return;
        }
        session.cp_busy = true;
        session.undo_conflicts = None;
        let sid = session.id;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    ShadowStore::open(workspace)
                        .restore(
                            &CheckpointId(rec.before),
                            &CheckpointId(before_undo),
                            None,
                            &session_id,
                            turn_index as u32,
                        )
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                shell.sessions[idx].cp_busy = false;
                match result {
                    Ok(UndoResult::Applied { .. }) => {
                        if let Some(changes) = shell.sessions[idx]
                            .conversation
                            .turns
                            .get_mut(turn_index)
                            .and_then(|t| t.changes.as_mut())
                        {
                            changes.undone = false;
                        }
                        shell.save_session(idx, cx);
                        if idx == shell.active {
                            shell.remeasure(turn_index);
                            shell.refresh_changes(cx);
                        }
                    }
                    Ok(UndoResult::Conflicts { files }) => {
                        shell.sessions[idx].undo_conflicts = Some((turn_index, files));
                        if idx == shell.active {
                            shell.remeasure(turn_index);
                        }
                    }
                    Err(err) => {
                        shell.sessions[idx].status = Some(format!("Redo · {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_partial_revert_result(
        &mut self,
        idx: usize,
        turn_index: usize,
        reverted_path: &str,
        feedback_key: String,
        feedback_label: &'static str,
        result: Result<PartialRevertOutcome, String>,
        cx: &mut Context<Self>,
    ) {
        self.sessions[idx].cp_busy = false;
        match result {
            Ok(PartialRevertOutcome::Applied {
                before_undo,
                new_after,
                remaining_files,
                updated_patch,
            }) => {
                self.set_feedback(feedback_key, feedback_label, cx);
                let mut select_next: Option<String> = None;
                let mut clear_selection = false;
                let was_selected = idx == self.active
                    && self.sessions[idx]
                        .cp_selected
                        .as_ref()
                        .is_some_and(|(t, p)| *t == turn_index && p == reverted_path);
                let mut patch_to_set: Option<Result<String, String>> = None;
                if let Some(changes) = self.sessions[idx]
                    .conversation
                    .turns
                    .get_mut(turn_index)
                    .and_then(|t| t.changes.as_mut())
                {
                    if remaining_files.is_empty() {
                        changes.undone = true;
                        changes.before_undo = Some(before_undo.0);
                    } else {
                        changes.after = new_after.0;
                        changes.undone = false;
                        changes.before_undo = None;
                        changes.files = remaining_files;
                        if was_selected {
                            if let Some(diff) = updated_patch {
                                patch_to_set = Some(diff);
                            } else if let Some(first) = changes.files.first() {
                                select_next = Some(first.path.clone());
                            } else {
                                clear_selection = true;
                            }
                        }
                    }
                }
                if let Some(diff) = patch_to_set {
                    self.sessions[idx].cp_patch = Some(diff);
                }
                if idx == self.active {
                    if let Some(next_path) = select_next {
                        self.select_checkpoint_file(turn_index, next_path, cx);
                    } else if clear_selection {
                        self.sessions[idx].cp_selected = None;
                        self.sessions[idx].cp_patch = None;
                    }
                    self.remeasure(turn_index);
                    self.refresh_changes(cx);
                }
                self.save_session(idx, cx);
            }
            Ok(PartialRevertOutcome::Conflicts(files)) => {
                self.sessions[idx].undo_conflicts = Some((turn_index, files));
                if idx == self.active {
                    self.remeasure(turn_index);
                }
            }
            Err(err) => {
                self.sessions[idx].status = Some(format!("{feedback_label} · {err}"));
            }
        }
        cx.notify();
    }

    fn revert_turn_file(&mut self, turn_index: usize, path: String, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if session.cp_busy {
            return;
        }
        let Some(rec) = session
            .conversation
            .turns
            .get(turn_index)
            .and_then(|t| t.changes.clone())
        else {
            return;
        };
        session.cp_busy = true;
        session.undo_conflicts = None;
        let sid = session.id;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        let path_ui = path.clone();
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = ShadowStore::open(workspace);
                    let only = vec![path.clone()];
                    let before_id = CheckpointId(rec.before);
                    let after_id = CheckpointId(rec.after);
                    match store
                        .restore(
                            &after_id,
                            &before_id,
                            Some(&only),
                            &session_id,
                            turn_index as u32,
                        )
                        .map_err(|e| e.to_string())?
                    {
                        UndoResult::Applied { before_undo, .. } => {
                            let (new_after, remaining_files) = store
                                .refresh_turn_after(&before_id, &session_id, turn_index as u32)
                                .map_err(|e| e.to_string())?;
                            Ok(PartialRevertOutcome::Applied {
                                before_undo,
                                new_after,
                                remaining_files,
                                updated_patch: None,
                            })
                        }
                        UndoResult::Conflicts { files } => {
                            Ok(PartialRevertOutcome::Conflicts(files))
                        }
                    }
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                shell.apply_partial_revert_result(
                    idx,
                    turn_index,
                    &path_ui,
                    format!("cp-file-{turn_index}-{path_ui}"),
                    "Reverted",
                    result,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    fn revert_turn_hunk(
        &mut self,
        turn_index: usize,
        path: String,
        hunk: DiffHunk,
        cx: &mut Context<Self>,
    ) {
        let session = &mut self.sessions[self.active];
        if session.cp_busy {
            return;
        }
        let Some(rec) = session
            .conversation
            .turns
            .get(turn_index)
            .and_then(|t| t.changes.clone())
        else {
            return;
        };
        session.cp_busy = true;
        session.undo_conflicts = None;
        let sid = session.id;
        let workspace = session.history.workspace.clone();
        let session_id = session.history.key.clone();
        let path_ui = path.clone();
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let store = ShadowStore::open(workspace);
                    match store
                        .revert_hunk(&path, &hunk, &session_id, turn_index as u32)
                        .map_err(|e| e.to_string())?
                    {
                        UndoResult::Applied { before_undo, .. } => {
                            let before_id = CheckpointId(rec.before);
                            let (new_after, remaining_files) = store
                                .refresh_turn_after(&before_id, &session_id, turn_index as u32)
                                .map_err(|e| e.to_string())?;
                            let updated_patch = remaining_files
                                .iter()
                                .find(|f| f.path == path)
                                .map(|f| {
                                    store
                                        .file_diff(&before_id, &new_after, &path, f.source.as_deref())
                                        .map_err(|e| e.to_string())
                                });
                            Ok(PartialRevertOutcome::Applied {
                                before_undo,
                                new_after,
                                remaining_files,
                                updated_patch,
                            })
                        }
                        UndoResult::Conflicts { files } => {
                            Ok(PartialRevertOutcome::Conflicts(files))
                        }
                    }
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else {
                    return;
                };
                shell.apply_partial_revert_result(
                    idx,
                    turn_index,
                    &path_ui,
                    format!("cp-hunk-{turn_index}"),
                    "Reverted hunk",
                    result,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let workspace = self.session().history.workspace.clone();
        let key = normalize_workspace_key(&workspace);
        let visible = self.visible_tab() == Some(TabKind::Review);
        let preferred_file = self.session().saved_review_file.clone();
        let entry = self.workspace_changes.entry(key.clone()).or_default();
        entry.request += 1;
        entry.changes = None;
        entry.patch = None;
        if !visible {
            return;
        }
        let request = entry.request;
        let result = cx
            .background_executor()
            .spawn(async move { Changes::read(&workspace).map(Arc::new) });
        cx.spawn(async move |shell, cx| {
            let changes = result.await;
            let _ = shell.update(cx, |shell, cx| {
                let count = changes.as_ref().ok().map(|c| c.files.len());
                let restored_idx = preferred_file.as_deref().and_then(|wanted| {
                    changes
                        .as_ref()
                        .ok()
                        .and_then(|c| {
                            c.files
                                .iter()
                                .position(|f| f.path.to_string_lossy().replace('\\', "/") == wanted)
                        })
                });
                let mut reselect = None;
                if let Some(entry) = shell.workspace_changes.get_mut(&key)
                    && entry.request == request
                {
                    let keep_idx = restored_idx.or_else(|| {
                        entry
                            .selected
                            .filter(|&i| changes.as_ref().ok().is_some_and(|c| i < c.files.len()))
                    });
                    entry.changes = Some(changes);
                    entry.selected = keep_idx;
                    if shell.visible_tab() == Some(TabKind::Review)
                        && normalize_workspace_key(&shell.session().history.workspace) == key
                    {
                        reselect = keep_idx;
                    }
                    for s in &mut shell.sessions {
                        if normalize_workspace_key(&s.history.workspace) == key {
                            s.git_change_count = count;
                        }
                    }
                    if normalize_workspace_key(&shell.session().history.workspace) == key {
                        shell.refresh_placeholder_prompts(cx);
                    }
                    if let Some(idx) = reselect {
                        shell.select_change(idx, cx);
                    } else {
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn probe_change_count(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(index) else { return };
        if session.replay.is_some() {
            return;
        }
        let workspace = session.history.workspace.clone();
        let sid = session.id;
        session.git_probe_req += 1;
        let req = session.git_probe_req;
        let task = cx
            .background_executor()
            .spawn(async move { Changes::read(&workspace).ok().map(|c| c.files.len()) });
        cx.spawn(async move |shell, cx| {
            let count = task.await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(idx) = shell.index_of(sid)
                    && shell.sessions[idx].git_probe_req == req
                {
                    shell.sessions[idx].git_change_count = count;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_file_preview(&mut self, raw_path: String, line: Option<usize>, cx: &mut Context<Self>) {
        let sid = self.sessions[self.active].id;
        let workspace = self.sessions[self.active].history.workspace.clone();
        let clean = raw_path
            .trim()
            .trim_matches(|c| c == '`' || c == '"' || c == '\'')
            .replace('\\', "/");
        if clean.is_empty() {
            return;
        }
        let candidate = if Path::new(&clean).is_absolute() {
            PathBuf::from(&clean)
        } else {
            workspace.join(&clean)
        };
        let req = {
            let s = &mut self.sessions[self.active];
            s.preview_req += 1;
            s.preview = Some(FilePreview {
                rel_path: clean.clone(),
                full_path: candidate.clone(),
                line,
                request: s.preview_req,
                state: PreviewState::Loading,
            });
            s.preview_req
        };
        self.open_tab(TabKind::Preview, cx);

        let task = cx.background_executor().spawn(async move {
            let Ok(root_canon) = std::fs::canonicalize(&workspace) else {
                return Err(("Outside workspace or unavailable folder.".to_owned(), candidate));
            };
            let Ok(target_canon) = std::fs::canonicalize(&candidate) else {
                return Err((format!("Cannot locate `{clean}` inside workspace."), candidate));
            };
            if !target_canon.starts_with(&root_canon) {
                return Err(("Blocked: path is outside the active workspace.".to_owned(), target_canon));
            }
            let rel = target_canon
                .strip_prefix(&root_canon)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| clean.clone());
            let Ok(meta) = std::fs::metadata(&target_canon) else {
                return Err((format!("Cannot inspect `{rel}`."), target_canon));
            };
            if !meta.is_file() {
                return Err((format!("`{rel}` is a directory, not a file."), target_canon));
            }
            let ext = target_canon
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let is_image = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp");
            if is_image {
                if meta.len() > 10 * 1024 * 1024 {
                    return Ok((rel, target_canon, PreviewState::TooLarge(meta.len())));
                }
                return Ok((rel, target_canon.clone(), PreviewState::Image(target_canon)));
            }
            if meta.len() > MAX_PREVIEW_BYTES {
                return Ok((rel, target_canon, PreviewState::TooLarge(meta.len())));
            }
            match std::fs::read(&target_canon) {
                Ok(bytes) => {
                    if bytes.contains(&0) {
                        return Ok((
                            rel,
                            target_canon,
                            PreviewState::Error("Binary file preview is not supported.".into()),
                        ));
                    }
                    match String::from_utf8(bytes) {
                        Ok(text) if matches!(ext.as_str(), "md" | "markdown") => Ok((
                            rel,
                            target_canon,
                            PreviewState::Markdown { text, raw: false },
                        )),
                        Ok(text) => Ok((
                            rel,
                            target_canon,
                            PreviewState::Text { text, lang: ext },
                        )),
                        Err(_) => Ok((
                            rel,
                            target_canon,
                            PreviewState::Error("Non-UTF-8 file preview is not supported.".into()),
                        )),
                    }
                }
                Err(err) => Ok((
                    rel,
                    target_canon,
                    PreviewState::Error(format!("Failed to read file: {err}")),
                )),
            }
        });

        cx.spawn(async move |shell, cx| {
            let outcome = task.await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(idx) = shell.index_of(sid) else { return };
                let saved_rel_before = shell.sessions[idx].saved_preview_rel.clone();
                let saved_raw_before = shell.sessions[idx].saved_preview_raw;
                let Some(prev) = shell.sessions[idx].preview.as_mut() else { return };
                if prev.request != req {
                    return;
                }
                match outcome {
                    Ok((rel, full, mut state)) => {
                        let restore_raw =
                            saved_rel_before.as_deref() == Some(rel.as_str()) && saved_raw_before;
                        if restore_raw
                            && let PreviewState::Markdown { raw, .. } = &mut state
                        {
                            *raw = true;
                        }
                        prev.rel_path = rel.clone();
                        prev.full_path = full;
                        prev.state = state;
                        let is_raw = matches!(prev.state, PreviewState::Markdown { raw: true, .. });
                        shell.sessions[idx].saved_preview_rel = Some(rel);
                        shell.sessions[idx].saved_preview_line = line;
                        shell.sessions[idx].saved_preview_raw = is_raw;
                        shell.persist_viewport_state(idx, None, cx);
                    }
                    Err((msg, full)) => {
                        prev.full_path = full;
                        prev.state = PreviewState::Error(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_change(&mut self, index: usize, cx: &mut Context<Self>) {
        let key = normalize_workspace_key(&self.session().history.workspace);
        let (request, changes, change) = {
            let Some(entry) = self.workspace_changes.get_mut(&key) else {
                return;
            };
            let Some(Ok(changes)) = &entry.changes else {
                return;
            };
            let changes = Arc::clone(changes);
            let change = changes.files[index].clone();
            entry.request += 1;
            entry.selected = Some(index);
            entry.patch = None;
            (entry.request, changes, change)
        };
        let active_idx = self.active;
        self.sessions[active_idx].saved_review_file =
            Some(change.path.to_string_lossy().replace('\\', "/"));
        self.persist_viewport_state(active_idx, None, cx);
        let task = cx
            .background_executor()
            .spawn(async move { changes.diff(&change) });
        cx.spawn(async move |shell, cx| {
            let patch = task.await;
            let _ = shell.update(cx, |shell, cx| {
                if let Some(entry) = shell.workspace_changes.get_mut(&key)
                    && entry.request == request
                {
                    entry.patch = Some(patch);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.update_pane(cx, |pane| {
            pane.shown = !pane.shown;
            true
        });
    }

    // ── right pane tabs ──

    /// The tab the pane is showing, while it is open.
    fn visible_tab(&self) -> Option<TabKind> {
        let pane = &self.session().history.pane;
        (self.details.open && pane.shown).then_some(pane.active).flatten()
    }

    /// Changes the active session's pane state; `change` says whether anything changed. The
    /// pane slides to match, the newly shown tab loads, and the session file is rewritten.
    fn update_pane(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut PaneTabs) -> bool) {
        let before = self.visible_tab();
        if change(&mut self.sessions[self.active].history.pane) {
            self.save_session(self.active, cx);
        }
        self.sync_pane(false, cx);
        if self.visible_tab() != before {
            self.load_tab(cx);
        }
        cx.notify();
    }

    /// Slides the pane open or closed to match the active session; `load` reloads its tab.
    fn sync_pane(&mut self, load: bool, cx: &mut Context<Self>) {
        let shown = self.session().history.pane.shown;
        if self.details.open != shown {
            self.details.toggle(Instant::now());
        }
        if load {
            self.load_tab(cx);
        }
    }

    /// Reads what the shown tab displays: the git changes, the folder's file index, or a
    /// re-validated file preview restored from disk.
    fn load_tab(&mut self, cx: &mut Context<Self>) {
        match self.visible_tab() {
            Some(TabKind::Review) => self.refresh_changes(cx),
            Some(TabKind::Files) => {
                let root = self.session().history.workspace.clone();
                self.mention_index(&root, cx);
            }
            Some(TabKind::Preview) => {
                let active = self.active;
                if self.sessions[active].preview.is_none()
                    && let Some(rel) = self.sessions[active].saved_preview_rel.clone()
                {
                    let line = self.sessions[active].saved_preview_line;
                    self.open_file_preview(rel, line, cx);
                }
            }
            _ => {}
        }
    }

    fn open_tab(&mut self, kind: TabKind, cx: &mut Context<Self>) {
        self.update_pane(cx, |pane| pane.open(kind));
    }

    fn save_prefs(&mut self) {
        if self.sessions[self.active].replay.is_some() {
            return;
        }
        #[cfg(test)]
        if self.sessions.iter().any(|s| s.replay.is_some()) {
            return;
        }
        let active = &self.sessions[self.active];
        let workspace = active.history.workspace.clone();
        let active_restorable = !active.deleted
            && active.replay.is_none()
            && !active.history.meta.archived
            && active
                .history
                .should_persist(&active.conversation.turns, &active.history.draft);
        let active_transient_blank = !active.deleted && !active.history.meta.archived && !active_restorable;
        let has_other_restorable = self.sessions.iter().enumerate().any(|(i, s)| {
            i != self.active
                && !s.deleted
                && s.replay.is_none()
                && !s.history.meta.archived
                && s.history.should_persist(&s.conversation.turns, &s.history.draft)
        });
        let on_untouched_launch_override = self.explicit_new_session_id == Some(active.id)
            && active_transient_blank
            && active.draft_revision == 0
            && active.draft_last_saved.0.trim().is_empty();
        if !on_untouched_launch_override {
            self.explicit_new_session_id = None;
        }
        apply_saved_selection(
            &mut self.prefs,
            active_restorable.then_some(active.history.key.as_str()),
            active_transient_blank,
            has_other_restorable,
            on_untouched_launch_override,
            workspace,
        );
        self.prefs.sidebar_open = self.sidebar.open;
        self.prefs.collapsed_projects = self.collapsed_projects.iter().cloned().collect();
        self.prefs.archived_open = self.archived_open;
        if let Err(error) = self.prefs.save()
            && self.storage_error.is_none()
        {
            self.storage_error = Some(format!("Preferences · {error}"));
        }
    }

    fn snapshot_inspector_state(&self, index: usize) -> InspectorViewState {
        let session = &self.sessions[index];
        let (review_mode, selected_turn_cp) = match session.review_mode {
            ReviewMode::WorkingTree => ("working_tree".to_owned(), None),
            ReviewMode::TurnChanges(t) => ("turn_changes".to_owned(), Some(t)),
        };
        let mut expanded_subagents: Vec<String> = session.expanded_subagents.iter().cloned().collect();
        expanded_subagents.sort();
        let raw_ctx_y = -f32::from(session.context_scroll.offset().y);
        let context_scroll_px = if raw_ctx_y.is_finite() && raw_ctx_y > 0.0 {
            raw_ctx_y
        } else {
            0.0
        };
        InspectorViewState {
            files_query: session.files_query.clone(),
            review_mode,
            selected_review_file: session.saved_review_file.clone(),
            selected_turn_cp,
            preview_rel_path: session.saved_preview_rel.clone(),
            preview_line: session.saved_preview_line,
            preview_raw: session.saved_preview_raw,
            expanded_subagents,
            context_scroll_px,
        }
    }

    fn snapshot_expansion_state(&self, index: usize) -> ExpansionState {
        let session = &self.sessions[index];
        let mut full_groups: Vec<String> = session.full_groups.iter().cloned().collect();
        full_groups.sort();
        let mut expanded_tools: Vec<String> = session.expanded_full_tools.iter().cloned().collect();
        expanded_tools.sort();
        let mut expanded_code_blocks: Vec<String> =
            session.expanded_code_blocks.iter().cloned().collect();
        expanded_code_blocks.sort();
        ExpansionState {
            group_overrides: session.group_overrides.clone(),
            full_groups,
            expanded_tools,
            expanded_code_blocks,
            plan_collapsed: session.plan_collapsed,
            plan_minimized: session.plan_minimized,
        }
    }

    fn persist_viewport_state(
        &mut self,
        index: usize,
        anchor_override: Option<ViewportAnchor>,
        _cx: &App,
    ) {
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        if session.replay.is_some()
            || session.deleted
            || !session
                .history
                .should_persist(&session.conversation.turns, &session.history.draft)
        {
            return;
        }
        let workspace = session.history.workspace.clone();
        let key = session.history.key.clone();
        let base_rev = session.viewport_base_revision;
        let existing = self.viewport_store.load(&workspace, &key).ok().flatten();
        let anchor = anchor_override.or_else(|| existing.as_ref().and_then(|r| r.anchor.clone()));
        let expansion = self.snapshot_expansion_state(index);
        let inspector = self.snapshot_inspector_state(index);
        match self.viewport_store.save(
            &workspace,
            &key,
            anchor,
            inspector,
            expansion,
            base_rev,
            &self.window_writer_id,
        ) {
            Ok(ViewportSaveOutcome::Saved { revision }) => {
                self.sessions[index].viewport_base_revision = revision;
            }
            Ok(ViewportSaveOutcome::RejectedStale { current_revision }) => {
                self.sessions[index].viewport_base_revision = current_revision;
            }
            Err(_) => {}
        }
    }

    fn flush_on_close(&mut self, cx: &App) {
        let active = self.active;
        if self.sessions[active].replay.is_some() {
            return;
        }
        self.sessions[active].viewport_flush_gen =
            self.sessions[active].viewport_flush_gen.wrapping_add(1);
        if self.sessions[active].draft_dirty {
            self.persist_session_draft(active, cx);
        }
        let anchor = self.capture_viewport_anchor(&self.sessions[active]);
        self.persist_viewport_state(active, anchor, cx);
        self.save_session(active, cx);
        self.save_prefs();
    }

    fn persist_session_draft(&mut self, index: usize, cx: &App) {
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        if session.replay.is_some() || session.deleted || !session.draft_dirty {
            return;
        }
        let (text, sel, rev) = {
            let read = session.draft_input.read(cx);
            let (sel, rev) = read.selection();
            (read.text().to_owned(), sel, rev)
        };
        let (norm_sel, norm_rev) = normalize_selection(&text, sel, rev);
        if (text.as_str(), norm_sel.clone(), norm_rev)
            == (
                session.draft_last_saved.0.as_str(),
                session.draft_last_saved.1.clone(),
                session.draft_last_saved.2,
            )
        {
            self.sessions[index].draft_dirty = false;
            return;
        }
        let workspace = session.history.workspace.clone();
        let target = session.draft_target.clone();
        let base_rev = session.draft_base_revision;
        let outcome = self.draft_store.save(
            &workspace,
            &target,
            &text,
            norm_sel.clone(),
            norm_rev,
            base_rev,
            &self.window_writer_id,
        );
        let session = &mut self.sessions[index];
        match outcome {
            Ok(SaveOutcome::Saved { revision } | SaveOutcome::Cleared { revision }) => {
                session.draft_base_revision = revision;
                session.draft_last_saved = (text, norm_sel, norm_rev);
                session.draft_dirty = false;
                if self.storage_error.as_deref().is_some_and(|e| e.starts_with("Draft · ")) {
                    self.storage_error = None;
                }
            }
            Ok(SaveOutcome::RejectedStale { current_revision }) => {
                session.draft_dirty = false;
                session.status = Some(format!(
                    "Draft changed in another window (rev {current_revision}); local edits kept."
                ));
            }
            Err(error) => {
                self.storage_error = Some(format!("Draft · {error}"));
            }
        }
    }

    fn restore_rejected_send_draft(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(index) else {
            return;
        };
        let Some(pending) = session.pending_send_draft.take() else {
            return;
        };
        if !should_restore_rejected_draft(session.draft_revision, pending.post_clear_rev) {
            return;
        }
        let (norm_sel, norm_rev) = normalize_selection(
            &pending.submitted_text,
            pending.submitted_sel,
            pending.submitted_reversed,
        );
        let placeholder = if session.conversation.turns.is_empty() {
            PLACEHOLDER_NEW
        } else {
            PLACEHOLDER_FOLLOW
        };
        let draft_input = session.draft_input.clone();
        session.draft_revision = session.draft_revision.saturating_add(1);
        session.draft_dirty = true;
        draft_input.update(cx, |draft, cx| {
            draft.restore_state(&pending.submitted_text, norm_sel, norm_rev, cx);
            draft.set_placeholder(placeholder, cx);
        });
    }

    fn clear_session_draft_if_rev(&mut self, index: usize, submitted_rev: u64, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(index) else {
            return;
        };
        if !should_clear_draft_on_ack(session.draft_revision, submitted_rev) {
            return;
        }
        let workspace = session.history.workspace.clone();
        let target = session.draft_target.clone();
        let base = session.draft_base_revision;
        let draft_input = session.draft_input.clone();
        session.draft_revision = session.draft_revision.saturating_add(1);
        session.draft_last_saved = (String::new(), 0..0, false);
        session.draft_dirty = false;
        draft_input.update(cx, |input, cx| input.restore_state("", 0..0, false, cx));
        if session.replay.is_none()
            && let Ok(SaveOutcome::Cleared { revision }) =
                self.draft_store.clear(&workspace, &target, base, &self.window_writer_id)
        {
            self.sessions[index].draft_base_revision = revision;
        }
    }

    fn finish_steer_draft_ack(
        &mut self,
        index: usize,
        message_id: &str,
        accepted: bool,
        cx: &mut Context<Self>,
    ) {
        let matched = self.sessions[index]
            .pending_steer_draft
            .as_ref()
            .is_some_and(|(id, _)| id == message_id);
        if !matched {
            return;
        }
        let Some((_, submitted_rev)) = self.sessions[index].pending_steer_draft.take() else {
            return;
        };
        if accepted {
            self.clear_session_draft_if_rev(index, submitted_rev, cx);
        }
    }

    /// Writes a session when it holds turns or meaningful metadata (name/pin/archive/plan/link).
    /// When an explicit metadata removal drops `should_persist` to false on a persisted empty
    /// session, safely retires the stale record under lock while protecting recoverable drafts.
    fn save_session(&mut self, index: usize, cx: &App) {
        let (draft, draft_sel, draft_rev) = {
            let read = self.sessions[index].draft_input.read(cx);
            let (sel, rev) = read.selection();
            (read.text().to_owned(), sel, rev)
        };
        let mut sync_prefs = false;
        let session = &mut self.sessions[index];
        session.history.draft = draft.clone();
        if session.replay.is_some() || session.deleted {
            return;
        }
        if session
            .history
            .should_persist(&session.conversation.turns, &draft)
        {
            session.pending_retirement = false;
            let key = session.history.key.clone();
            let archived = session.history.meta.archived;
            match session.history.save(
                &session.conversation.turns,
                &session.pickers,
                &session.ledger,
                &draft,
            ) {
                Ok(()) => {
                    session.persisted_on_disk = true;
                    if self
                        .storage_error
                        .as_deref()
                        .is_some_and(|e| e.starts_with("History · "))
                    {
                        self.storage_error = None;
                    }
                    if index == self.active
                        && !archived
                        && (self.prefs.last_active_session.as_deref() != Some(key.as_str())
                            || self.prefs.prefer_new_on_launch)
                    {
                        sync_prefs = true;
                    }
                }
                Err(error) => {
                    self.storage_error = Some(format!("History · {error}"));
                }
            }
        } else if session.pending_retirement && session.persisted_on_disk {
            // Guard against incomplete loads, replay, busy turns, or engine-only shells.
            if session.replaying
                || session.run_state.is_busy()
                || session.conversation.busy
                || session.pending_send_draft.is_some()
                || session.origin == SessionOrigin::Engine
                || (session.history.resume.is_some()
                    && matches!(
                        session.connection,
                        Connection::Connecting | Connection::Reconnecting { .. }
                    ))
            {
                return;
            }
            let ws = session.history.workspace.clone();
            let key = session.history.key.clone();
            // Protect recoverable drafts before retiring the session JSON so no draft is deleted
            // or stranded in an unreachable `Conversation(key)` slot.
            let conv_target = DraftTarget::Conversation(key.clone());
            if session.draft_target == conv_target {
                let disk_conv_draft = self
                    .draft_store
                    .load(&ws, &conv_target)
                    .ok()
                    .flatten()
                    .filter(|r| !r.text.is_empty());
                let recoverable = if !draft.is_empty() {
                    Some((draft.clone(), draft_sel, draft_rev))
                } else {
                    disk_conv_draft.map(|rec| {
                        let (sel, rev) = rec.normalized_selection();
                        (rec.text, sel, rev)
                    })
                };
                if let Some((text, sel, rev)) = recoverable {
                    let existing_new = self
                        .draft_store
                        .load(&ws, &DraftTarget::NewChat)
                        .ok()
                        .flatten();
                    let new_is_empty = existing_new
                        .as_ref()
                        .is_none_or(|r| r.text.is_empty());
                    if new_is_empty {
                        let base = existing_new.map_or(0, |r| r.revision);
                        match self.draft_store.save(
                            &ws,
                            &DraftTarget::NewChat,
                            &text,
                            sel.clone(),
                            rev,
                            base,
                            &self.window_writer_id,
                        ) {
                            Ok(SaveOutcome::Saved { revision }) => {
                                session.draft_target = DraftTarget::NewChat;
                                session.draft_base_revision = revision;
                                session.draft_last_saved = (text, sel, rev);
                                session.draft_dirty = false;
                            }
                            Ok(SaveOutcome::RejectedStale { .. }) | Ok(SaveOutcome::Cleared { .. }) => {
                                // Concurrent edit to NewChat: never clobber either draft or retire.
                                return;
                            }
                            Err(error) => {
                                self.storage_error = Some(format!("Draft · {error}"));
                                return;
                            }
                        }
                    } else {
                        // A different non-empty NewChat draft already exists: preserve both slots.
                        return;
                    }
                } else {
                    // No recoverable draft in Conversation(key): switch target cleanly to NewChat
                    // without writing or clobbering any existing NewChat draft on disk.
                    let new_base = self
                        .draft_store
                        .load(&ws, &DraftTarget::NewChat)
                        .ok()
                        .flatten()
                        .map_or(0, |r| r.revision);
                    session.draft_target = DraftTarget::NewChat;
                    session.draft_base_revision = new_base;
                    session.draft_last_saved = (String::new(), 0..0, false);
                    session.draft_dirty = false;
                }
            }
            match session.history.retire_if_stale() {
                Ok(RetireOutcome::Retired | RetireOutcome::AlreadyAbsent) => {
                    session.persisted_on_disk = false;
                    session.pending_retirement = false;
                    if self
                        .storage_error
                        .as_deref()
                        .is_some_and(|e| e.starts_with("History · "))
                    {
                        self.storage_error = None;
                    }
                    let _ = self.viewport_store.delete_slot(&ws, &key);
                    session.viewport_base_revision = 0;
                    if index == self.active
                        || self.prefs.last_active_session.as_deref() == Some(key.as_str())
                    {
                        sync_prefs = true;
                    }
                }
                Ok(RetireOutcome::SkippedNewerOnDisk) => {
                    session.pending_retirement = false;
                }
                Err(error) => {
                    self.storage_error = Some(format!("History · {error}"));
                }
            }
        }
        if sync_prefs {
            self.save_prefs();
        }
    }

    fn toggle_pin(&mut self, kind: TabKind, cx: &mut Context<Self>) {
        self.pins.toggle(kind);
        if let Err(error) = self.pins.save() {
            self.storage_error = Some(format!("Pane · {error}"));
        }
        cx.notify();
    }

    /// Mentions a file or folder from the Files tab in the composer, at the caret.
    fn mention_from_files(&mut self, entry: mention::Entry, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.session().conversation.busy {
            return;
        }
        let mention = Mention::new(&root, &entry);
        let token = mention.token();
        let draft = {
            let session = &mut self.sessions[self.active];
            if !session.mentions.contains(&mention) {
                session.mentions.push(mention);
            }
            session.draft_input.clone()
        };
        let chips: Vec<String> = self.sessions[self.active].mentions.iter().map(Mention::token).collect();
        draft.update(cx, |input, cx| {
            let caret = input.caret();
            let spaced = caret > 0 && !input.text()[..caret].ends_with(char::is_whitespace);
            input.set_chips(chips, cx);
            input.insert(&format!("{}{token} ", if spaced { " " } else { "" }), window, cx);
        });
        let handle = draft.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Ctrl+Shift+L and the palette: light or dark, the opposite of what shows now.
    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let (choice, palette) = if self.palette.dark {
            (ThemeChoice::Light, Palette::light())
        } else {
            (ThemeChoice::Dark, Palette::dark())
        };
        self.save_theme(choice);
        self.apply_palette(palette.with_accent(self.prefs.accent), cx);
    }

    /// Settings > Appearance.
    fn set_theme(&mut self, choice: ThemeChoice, window: &Window, cx: &mut Context<Self>) {
        self.save_theme(choice);
        self.apply_palette(palette_for(&self.prefs, window), cx);
    }

    /// Settings > Appearance > Accent.
    fn set_accent(&mut self, accent: Accent, window: &Window, cx: &mut Context<Self>) {
        self.prefs.accent = accent;
        if let Err(error) = self.prefs.save() {
            self.storage_error = Some(format!("Preferences · {error}"));
        }
        self.apply_palette(palette_for(&self.prefs, window), cx);
    }

    /// Settings > General > "Check for updates automatically".
    fn set_check_updates(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.check_updates = on;
        if let Err(error) = self.prefs.save() {
            self.storage_error = Some(format!("Preferences · {error}"));
        }
        self.updater.update(cx, |updater, cx| updater.set_auto(on, cx));
    }

    fn save_theme(&mut self, choice: ThemeChoice) {
        self.prefs.theme = choice;
        if let Err(error) = self.prefs.save() {
            self.storage_error = Some(format!("Preferences · {error}"));
        }
    }

    fn apply_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        let drafts: Vec<_> = self
            .sessions
            .iter()
            .filter(|s| !s.deleted)
            .map(|s| s.draft_input.clone())
            .collect();
        for draft in drafts {
            draft.update(cx, |input, cx| input.set_palette(palette, cx));
        }
        for s in self.sessions.iter().filter(|s| !s.deleted) {
            s.edit_input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
            if let Some(ask) = &s.pending_ask {
                ask.input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
            }
        }
        self.commands_input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
        self.rename_input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
        let (choice, accent) = (self.prefs.theme, self.prefs.accent);
        if let Some(settings) = &self.settings {
            settings.update(cx, |view, cx| {
                view.set_palette(palette, cx);
                view.set_theme_choice(choice, cx);
                view.set_accent(accent, cx);
            });
        }
        cx.notify();
    }

    // ── settings ──

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(Page::General, None, window, cx);
    }

    /// Opens Settings on `page` (and, on Providers, on one provider's page).
    fn open_settings_at(&mut self, page: Page, provider: Option<&'static str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            // Closing: turn back and open again from where it is.
            if !self.settings_reveal.shown() {
                self.settings_reveal.set(true, Instant::now());
                cx.notify();
            }
            return;
        }
        self.menu.close();
        if self.ctx.is_some() {
            self.ctx = None;
            self.ctx_reveal = Reveal::with_durations(
                motion::reduced(),
                Duration::from_millis(140),
                Duration::from_millis(100),
            );
        }
        let palette = self.palette;
        let (theme, accent) = (self.prefs.theme, self.prefs.accent);
        let updater = self.updater.clone();
        let view = cx.new(|cx| SettingsView::new(palette, theme, accent, page, provider, updater, window, cx));
        cx.subscribe_in(&view, window, |shell, _, event: &SettingsEvent, window, cx| match event {
            SettingsEvent::Close => shell.close_settings(window, cx),
            SettingsEvent::Theme(choice) => shell.set_theme(*choice, window, cx),
            SettingsEvent::Accent(accent) => shell.set_accent(*accent, window, cx),
            SettingsEvent::CheckUpdates(on) => shell.set_check_updates(*on, cx),
            SettingsEvent::ReduceMotion(on) => shell.set_reduce_motion(*on, cx),
        })
        .detach();
        self.settings = Some(view);
        // Opens with motion (fade, a short rise, 0.98 to 1 scale); the screen stays until its
        // closing motion ends (render drops it).
        self.settings_reveal = Reveal::with_durations(motion::reduced(), SETTINGS_OPEN, SETTINGS_CLOSE);
        self.settings_reveal.set(true, Instant::now());
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_reveal.set_reduced(motion::reduced());
        self.settings_reveal.set(false, Instant::now());
        self.pending_settings_apply = true;
        let handle = self.draft().read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    fn apply_closed_settings(&mut self, cx: &mut Context<Self>) {
        self.providers_file = ProvidersFile::load().unwrap_or_default();
        // Refresh idle connections so newly saved API keys, toggled models or default model changes
        // take effect without stalling the close animation (busy or approval-waiting threads stay untouched).
        for s in &mut self.sessions {
            if !s.deleted
                && s.replay.is_none()
                && s.origin != SessionOrigin::LocalOnly
                && s.agent.is_some()
                && !s.conversation.busy
                && s.permissions.is_empty()
            {
                s.connection_gen += 1;
                s.agent = None;
                s.connection = Connection::Idle;
            }
        }
        if self.sessions[self.active].agent.is_none()
            && self.sessions[self.active].replay.is_none()
            && self.sessions[self.active].origin != SessionOrigin::LocalOnly
        {
            let _ = self.connect(self.active, cx);
        }
    }

    // ── thread menu, context menus and inline rename ──

    /// Opens the context menu for a thread or a project row at `at` (window coordinates). The
    /// menu takes keyboard focus (arrows, Enter, Escape) and gives it back to the composer when
    /// it closes.
    fn open_ctx(&mut self, target: CtxTarget, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let entries = match &target {
            CtxTarget::Thread(index) => {
                let session = &self.sessions[*index];
                let meta = &session.history.meta;
                menu::thread_menu(menu::ThreadFacts {
                    pinned: meta.pinned,
                    archived: meta.archived,
                    unread: meta.unread,
                    has_session_id: session.history.resume.is_some(),
                    has_turns: !session.conversation.turns.is_empty(),
                })
            }
            CtxTarget::Project(path) => menu::project_menu(self.collapsed_projects.contains(path)),
        };
        self.menu.close();
        if self.renaming.is_some() {
            self.finish_rename(true, window, cx);
        }
        self.glide_ctx.reset();
        self.glide_ctx.select(None);
        self.glide_sub.reset();
        self.ctx = Some(CtxMenu { target, at, entries, sub: None, pending: None, pointer: None, confirm_delete: false, in_sub: false });
        self.ctx_reveal = Reveal::with_durations(
            motion::reduced(),
            Duration::from_millis(140),
            Duration::from_millis(100),
        );
        self.ctx_reveal.set(true, Instant::now());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn close_ctx(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.ctx.as_ref() {
            if !self.ctx_reveal.shown() {
                return;
            }
            self.ctx_closed = Some((menu.target.clone(), Instant::now()));
            self.ctx_reveal.set_reduced(motion::reduced());
            self.ctx_reveal.set(false, Instant::now());
            if motion::reduced() {
                self.ctx = None;
            }
            if refocus && self.renaming.is_none() {
                let handle = self.draft().read(cx).focus_handle().clone();
                window.focus(&handle, cx);
            }
            cx.notify();
        }
    }

    /// The ⋯ button: opens the thread's menu under the button, or leaves it closed when this
    /// same press just closed it (the press outside closes first).
    fn thread_more(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .ctx_closed
            .as_ref()
            .is_some_and(|(target, at)| *target == CtxTarget::Thread(index) && at.elapsed() < Duration::from_millis(250))
        {
            return;
        }
        let key = thread_key(&self.sessions[index].history.key);
        let at = self
            .glide_sidebar
            .bounds(&key)
            .map(|b| gpui::point(b.right() - px(28.), b.bottom() + px(2.)))
            .unwrap_or_else(|| window.mouse_position());
        self.open_ctx(CtxTarget::Thread(index), at, window, cx);
    }

    /// The rows a menu level shows: the menu's own, or the open submenu's.
    fn ctx_entries(menu: &CtxMenu, sub: bool) -> Vec<menu::Entry> {
        if !sub {
            return menu.entries.clone();
        }
        menu.sub
            .and_then(|i| menu.entries.get(i))
            .and_then(menu::Entry::item)
            .map(|item| item.sub.iter().cloned().map(menu::Entry::Row).collect())
            .unwrap_or_default()
    }

    /// The pointer moved over main-menu row `row`: open, keep or switch submenus (hover intent
    /// and the safe triangle, src/menu.rs).
    fn ctx_pointer(&mut self, row: usize, has_sub: bool, at: Point<Pixels>, cx: &mut Context<Self>) {
        let sub_bounds = self.ctx_sub_bounds.get();
        let Some(menu) = self.ctx.as_mut() else { return };
        let previous = menu.pointer.replace(at);
        menu.in_sub = false;
        if menu.confirm_delete {
            return;
        }
        let heading = match (previous, menu.sub, sub_bounds) {
            (Some(prev), Some(_), Some(b)) => menu::heading_to_submenu(
                (f32::from(prev.x), f32::from(prev.y)),
                (f32::from(at.x), f32::from(at.y)),
                (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)),
            ),
            _ => false,
        };
        match menu::on_hover_row(menu.sub, row, has_sub, heading) {
            menu::Intent::Keep => {
                if menu.sub == Some(row) {
                    menu.pending = None;
                }
            }
            menu::Intent::Switch(target, delay) => self.ctx_schedule(target, delay, cx),
        }
    }

    /// The pointer reached the open submenu: a pending switch away from it is dropped.
    fn ctx_enter_sub(&mut self) {
        if let Some(menu) = self.ctx.as_mut() {
            menu.pending = None;
            menu.in_sub = true;
        }
    }

    fn ctx_schedule(&mut self, target: Option<usize>, delay: Duration, cx: &mut Context<Self>) {
        let Some(menu) = self.ctx.as_mut() else { return };
        if delay.is_zero() {
            menu.pending = None;
            if menu.sub != target {
                menu.sub = target;
                self.glide_sub.reset();
                cx.notify();
            }
            return;
        }
        if menu.pending.is_some_and(|(pending, _)| pending == target) {
            return;
        }
        menu.pending = Some((target, Instant::now() + delay));
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(delay + Duration::from_millis(4)).await;
            let _ = shell.update(cx, |shell, cx| shell.ctx_tick(cx));
        })
        .detach();
    }

    fn ctx_tick(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.ctx.as_mut() else { return };
        if let Some((target, due)) = menu.pending
            && Instant::now() >= due
        {
            menu.pending = None;
            if menu.sub != target {
                menu.sub = target;
                self.glide_sub.reset();
            }
            cx.notify();
        }
    }

    /// A click on row `i` (of the submenu when `sub`): a row with › opens its submenu at once,
    /// any other row runs.
    fn ctx_click(&mut self, i: usize, sub: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.ctx.as_mut() else { return };
        let entries = Self::ctx_entries(menu, sub);
        let Some(item) = entries.get(i).and_then(menu::Entry::item).cloned() else { return };
        if !sub && !item.sub.is_empty() {
            menu.sub = Some(i);
            menu.pending = None;
            self.glide_sub.reset();
            cx.notify();
            return;
        }
        self.ctx_run(item.act, window, cx);
    }

    /// Arrow keys, Enter and the rest while a context menu has focus.
    fn ctx_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.ctx.as_mut() else { return false };
        if menu.confirm_delete {
            if key == "enter"
                && let CtxTarget::Thread(index) = menu.target
            {
                self.ctx = None;
                self.delete_thread(index, window, cx);
                return true;
            }
            return false;
        }
        let in_sub = menu.in_sub && menu.sub.is_some();
        let glide = if in_sub { self.glide_sub.clone() } else { self.glide_ctx.clone() };
        let entries = Self::ctx_entries(menu, in_sub);
        let active = glide.hovered().and_then(|k| k.parse::<usize>().ok());
        match key {
            "up" | "down" => {
                let next = menu::next_row(&entries, active, if key == "up" { -1 } else { 1 });
                glide.set_hover(next.map(|i| SharedString::from(i.to_string())));
            }
            "right" => {
                let Some(i) = active.filter(|_| !in_sub) else { return true };
                if entries.get(i).and_then(menu::Entry::item).is_some_and(|item| !item.sub.is_empty()) {
                    menu.sub = Some(i);
                    menu.in_sub = true;
                    menu.pending = None;
                    self.glide_sub.reset();
                    self.glide_sub.set_hover(Some("0".into()));
                }
            }
            "left" => {
                if in_sub {
                    menu.in_sub = false;
                    menu.sub = None;
                    self.glide_sub.reset();
                }
            }
            "enter" | "space" => {
                if let Some(i) = active {
                    if in_sub {
                        self.ctx_click(i, true, window, cx);
                    } else {
                        let opens = entries.get(i).and_then(menu::Entry::item).is_some_and(|item| !item.sub.is_empty());
                        self.ctx_click(i, false, window, cx);
                        if opens && let Some(menu) = self.ctx.as_mut() {
                            menu.in_sub = true;
                            self.glide_sub.set_hover(Some("0".into()));
                        }
                    }
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn ctx_run(&mut self, act: menu::Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.ctx.as_mut() else { return };
        if act == menu::Act::Delete {
            menu.confirm_delete = true;
            menu.sub = None;
            menu.pending = None;
            cx.notify();
            return;
        }
        let target = menu.target.clone();
        self.close_ctx(act != menu::Act::Rename, window, cx);
        match target {
            CtxTarget::Thread(index) => self.thread_act(index, act, window, cx),
            CtxTarget::Project(path) => self.project_act(path, act, window, cx),
        }
        cx.notify();
    }

    fn thread_act(&mut self, index: usize, act: menu::Act, window: &mut Window, cx: &mut Context<Self>) {
        use menu::Act;
        if index >= self.sessions.len() || self.sessions[index].deleted {
            return;
        }
        let session = &self.sessions[index];
        let copy = |cx: &mut Context<Self>, text: String| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        match act {
            Act::Rename => self.start_rename(index, window, cx),
            Act::Pin | Act::Unpin => self.update_meta(index, cx, |m| m.toggle_pin()),
            Act::MarkUnread => self.update_meta(index, cx, |m| m.set_unread(true)),
            Act::MarkRead => self.update_meta(index, cx, |m| m.set_unread(false)),
            Act::OpenInExplorer => open_in_explorer(&session.history.workspace),
            Act::CopySessionId => {
                if let Some(id) = session.history.resume.clone() {
                    copy(cx, id);
                }
            }
            Act::CopyWorkdir => copy(cx, session.history.workspace.display().to_string()),
            Act::CopyMarkdown => {
                let title = session.history.meta.title_or(session.title());
                copy(cx, threads::transcript_markdown(&title, &session.conversation.turns));
            }
            Act::Archive => {
                self.update_meta(index, cx, |m| m.set_archived(true));
                if index == self.active {
                    self.save_prefs();
                }
            }
            Act::Unarchive => {
                self.update_meta(index, cx, |m| m.set_archived(false));
                if index == self.active {
                    self.save_prefs();
                }
            }
            Act::ContinueLinked => self.continue_in_linked_session(index, window, cx),
            Act::Delete => self.delete_thread(index, window, cx),
            Act::Copy | Act::NewSessionHere | Act::SaveProjectDefaults | Act::Collapse | Act::Expand => {}
        }
    }

    fn project_act(&mut self, path: PathBuf, act: menu::Act, window: &mut Window, cx: &mut Context<Self>) {
        use menu::Act;
        match act {
            Act::NewSessionHere => self.new_session(path, window, cx),
            Act::SaveProjectDefaults => self.save_project_defaults(&path, cx),
            Act::OpenInExplorer => open_in_explorer(&path),
            Act::CopyWorkdir => cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.display().to_string())),
            Act::Collapse => {
                self.collapsed_projects.insert(path);
                self.save_prefs();
            }
            Act::Expand => {
                self.collapsed_projects.remove(&path);
                self.save_prefs();
            }
            _ => {}
        }
    }

    /// Changes a thread's sidebar marks and saves (or safely retires) its history.
    fn update_meta(&mut self, index: usize, cx: &App, change: impl FnOnce(&mut threads::Meta)) {
        let was_persisting = self.sessions[index]
            .history
            .should_persist(&self.sessions[index].conversation.turns, "");
        change(&mut self.sessions[index].history.meta);
        let now_persisting = self.sessions[index]
            .history
            .should_persist(&self.sessions[index].conversation.turns, "");
        if was_persisting && !now_persisting && self.sessions[index].persisted_on_disk {
            self.sessions[index].pending_retirement = true;
        } else if now_persisting {
            self.sessions[index].pending_retirement = false;
        }
        self.save_session(index, cx);
    }

    fn start_rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = &self.sessions[index];
        let title = session.history.meta.title_or(session.title());
        self.renaming = Some(index);
        self.rename_input.update(cx, |input, cx| {
            input.set_text(&title, cx);
            input.select_all_text(cx);
        });
        let handle = self.rename_input.read(cx).focus().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Ends an inline rename: Enter or a click elsewhere keeps the name, Escape drops it.
    fn finish_rename(&mut self, commit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.renaming.take() else { return };
        if commit {
            let text = self.rename_input.read(cx).text().to_owned();
            let session = &mut self.sessions[index];
            // Leaving the shown title as it was keeps following the first prompt.
            let unchanged = session.history.meta.title.is_none() && text.trim() == session.title();
            if !unchanged && session.history.meta.rename(&text) {
                let now_persisting = session
                    .history
                    .should_persist(&session.conversation.turns, "");
                if !now_persisting && session.persisted_on_disk {
                    session.pending_retirement = true;
                } else if now_persisting {
                    session.pending_retirement = false;
                }
                self.save_session(index, cx);
            }
        }
        if self.ctx.is_none() {
            let handle = self.draft().read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    /// Deletes a thread: its history file goes, its agent stops, and it leaves the sidebar
    /// (the slot stays, hidden, so session indexes in flight stay valid).
    fn delete_thread(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let session = &mut self.sessions[index];
        let del_ws = session.history.workspace.clone();
        let del_target = session.draft_target.clone();
        if session.replay.is_none()
            && let Err(error) = session.history.delete()
        {
            self.storage_error = Some(format!("History · {error}"));
            cx.notify();
            return;
        }
        if session.replay.is_none() {
            let _ = self.draft_store.delete_slot(&del_ws, &del_target);
            let _ = self.viewport_store.delete_slot(&del_ws, &session.history.key);
        }
        session.expanded_subagents.clear();
        session.deleted = true;
        session.scroll_sync.invalidate();
        session.list.set_scroll_handler(|_, _, _| {});
        session.list.reset(0);
        session.connection_gen += 1;
        session.agent = None;
        session.replaying = false;
        session.skip_replay = false;
        // Release heavy payloads on the tombstoned slot while keeping indexes in flight valid.
        session.conversation = Conversation::default();
        session.history.turns.clear();
        session.history.turns.shrink_to_fit();
        session.history.draft.clear();
        session.sent.clear();
        session.sent.shrink_to_fit();
        session.pasted.clear();
        session.attachments.clear();
        session.mentions.clear();
        session.queued_prompts.clear();
        session.permissions.clear();
        session.pager = Pager::default();
        session.group_overrides.clear();
        session.full_groups.clear();
        session.expanded_full_tools.clear();
        session.expanded_code_blocks.clear();
        session.preview = None;
        session.plan = None;
        session.status = None;
        session.pending_ask = None;
        session.pending_setting_approval = None;
        if self.renaming == Some(index) {
            self.renaming = None;
        }
        if index == self.active {
            let workspace = session.history.workspace.clone();
            let next = (0..self.sessions.len())
                .rev()
                .find(|&i| i != index && !self.sessions[i].deleted && !self.sessions[i].history.meta.archived);
            match next {
                Some(next) => self.select(next, window, cx),
                None => self.new_session(workspace, window, cx),
            }
        }
        self.save_prefs();
        cx.notify();
    }

    /// Settings > Appearance > Reduce motion.
    fn set_reduce_motion(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.reduce_motion = on;
        motion::set_user_reduced(on);
        if let Err(error) = self.prefs.save() {
            self.storage_error = Some(format!("Preferences · {error}"));
        }
        self.gear.set_reduced(motion::reduced());
        self.settings_reveal.set_reduced(motion::reduced());
        self.commands_reveal.set_reduced(motion::reduced());
        self.mention_reveal.set_reduced(motion::reduced());
        self.ctx_reveal.set_reduced(motion::reduced());
        cx.notify();
    }

    // ── effort selector ──

    /// The effort choices as a track, and the stop the thumb shows (a pick waiting for the
    /// agent's answer, else the current one).
    fn effort_track(&self) -> Option<(effort::Track, usize)> {
        let session = self.session();
        let option = session.pickers.effort()?;
        let count = option.options.len();
        let track = effort::Track { count, seg: (EFFORT_TRACK_MAX / count.max(1) as f32).min(EFFORT_SEG_W) };
        let current = option.options.iter().position(|(value, _)| *value == option.current).unwrap_or(0);
        Some((track, session.effort_pending.filter(|&i| i < track.count).unwrap_or(current)))
    }

    /// Chooses stop `i`: the thumb slides there at once and the choice goes to the agent.
    fn effort_pick(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((track, shown)) = self.effort_track() else { return };
        let Some(option) = self.session().pickers.effort() else { return };
        let Some((value, _)) = option.options.get(i).cloned() else { return };
        let config_id = option.id.clone();
        let from = self.effort_drag.and_then(|d| d.thumb_left(track)).unwrap_or(track.stop(shown));
        {
            let mut slide = self.effort_slide.borrow_mut();
            // A drop slides from where the thumb was let go.
            slide.retarget([from, 0., 0., 0.], Instant::now(), false);
            slide.retarget([track.stop(i), 0., 0., 0.], Instant::now(), !motion::reduced());
        }
        self.sessions[self.active].effort_pending = Some(i);
        self.set_config(config_id, value, false, cx);
    }

    fn effort_press(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((track, shown)) = self.effort_track() else { return };
        self.effort_drag = Some(effort::Drag::begin(track, shown, x));
        cx.notify();
    }

    fn effort_drag_to(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(drag) = self.effort_drag.as_mut() {
            drag.x = x;
            cx.notify();
        }
    }

    fn effort_release(&mut self, cx: &mut Context<Self>) {
        let Some((track, _)) = self.effort_track() else {
            self.effort_drag = None;
            return;
        };
        if let Some(drag) = self.effort_drag {
            let i = drag.release(track);
            self.effort_pick(i, cx);
        }
        self.effort_drag = None;
        cx.notify();
    }

    /// Left / Right while the model popover is open step the effort.
    fn effort_key(&mut self, dir: i32, cx: &mut Context<Self>) -> bool {
        if !self.menu.is_open(Menu::Model) {
            return false;
        }
        let Some((track, shown)) = self.effort_track() else { return false };
        let next = track.step(shown, dir);
        if next != shown {
            self.effort_pick(next, cx);
        }
        true
    }

    // ── command palette ──

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.os_dialog_open {
            return;
        }
        let session = self.session();
        let sessions = self
            .sessions
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, s)| *i != self.active && !s.deleted && !s.conversation.turns.is_empty())
            .map(|(i, s)| {
                let folder = s.history.workspace.file_name().and_then(|n| n.to_str()).unwrap_or("");
                (i, s.history.meta.title_or(s.title()), folder)
            })
            .collect();
        self.commands = Some(CommandPalette::new(palette::Context {
            busy: session.conversation.busy,
            can_attach: !session.conversation.busy && session.attachments.len() < MAX_ATTACHMENTS,
            dark: self.palette.dark,
            sidebar_open: self.sidebar.open,
            pane_open: self.details.open,
            sessions,
        }));
        self.commands_reveal.set(true, Instant::now());
        self.commands_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.menu.close();
        self.close_mentions(cx);
        let theme = self.palette.theme;
        self.commands_input.update(cx, |input, cx| {
            input.set_text("", cx);
            input.set_theme(theme, cx);
        });
        let handle = self.commands_input.read(cx).focus().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Starts the close; the overlay is dropped in `render` once it has faded out.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.commands.is_none() || !self.commands_reveal.shown() {
            return;
        }
        self.commands_reveal.set(false, Instant::now());
        let handle = self.draft().read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.notify();
    }

    /// The palette is open and taking input (not fading out).
    fn palette_live(&self) -> bool {
        self.commands.is_some() && self.commands_reveal.shown()
    }

    fn palette_input_event(
        &mut self,
        input: &Entity<ImeInput>,
        event: &ImeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_live() {
            return;
        }
        match event {
            ImeEvent::Changed => {
                let query = input.read(cx).text().to_owned();
                if let Some(commands) = &mut self.commands {
                    commands.set_query(&query);
                }
                self.commands_scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            }
            ImeEvent::Enter { .. } => self.palette_key(PaletteKey::Enter, window, cx),
            _ => {}
        }
    }

    fn palette_key(&mut self, key: PaletteKey, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_live() {
            return;
        }
        let outcome = match &mut self.commands {
            Some(commands) => commands.key(key, clock::now()),
            None => return,
        };
        self.palette_result(outcome, window, cx);
    }

    /// Scrolls the active row into view (rows sit between their section headings).
    fn reveal_active_command(&self) {
        let Some(commands) = &self.commands else { return };
        let active = commands.model.active;
        let mut seen = 0;
        for (n, section) in commands.sections().iter().enumerate() {
            if active < seen + section.rows.len() {
                self.commands_scroll.scroll_to_item(active + n + 1);
                return;
            }
            seen += section.rows.len();
        }
    }

    fn palette_result(&mut self, outcome: palette::Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let run = match outcome {
            palette::Outcome::Stay => {
                self.reveal_active_command();
                cx.notify();
                return;
            }
            palette::Outcome::Close => {
                self.close_palette(window, cx);
                return;
            }
            palette::Outcome::Run(run) => run,
        };
        self.close_palette(window, cx);
        match run {
            palette::Run::NewSession => {
                let workspace = self.session().history.workspace.clone();
                self.new_session(workspace, window, cx)
            }
            palette::Run::OpenFolder => self.choose_paths(true, window, cx),
            palette::Run::AttachFiles => self.choose_paths(false, window, cx),
            palette::Run::MentionFile => {
                let draft = self.draft().clone();
                draft.update(cx, |input, cx| {
                    let caret = input.caret();
                    let text = input.text();
                    // Start a new word so the trigger is recognised.
                    let spaced = caret > 0 && !text[..caret].ends_with(char::is_whitespace);
                    input.insert(if spaced { " @" } else { "@" }, window, cx);
                });
            }
            palette::Run::ToggleSidebar => {
                self.sidebar.toggle(Instant::now());
                self.save_prefs();
                cx.notify();
            }
            palette::Run::TogglePane => self.toggle_details(cx),
            palette::Run::ShowReview => self.open_tab(TabKind::Review, cx),
            palette::Run::ShowFiles => self.open_tab(TabKind::Files, cx),
            palette::Run::ShowSubagents => self.open_tab(TabKind::Subagents, cx),
            palette::Run::RevealFolder => {
                let folder = self.session().history.workspace.clone();
                cx.reveal_path(&folder);
            }
            palette::Run::ToggleTheme => self.toggle_theme(cx),
            palette::Run::Settings => self.open_settings_at(Page::Providers, None, window, cx),
            palette::Run::Stop => self.stop(cx),
            palette::Run::Session(index) if index < self.sessions.len() => self.select(index, window, cx),
            palette::Run::Session(_) => {}
        }
    }

    fn palette_overlay(&self, now: Instant, cx: &Context<Self>) -> Option<AnyElement> {
        let commands = self.commands.as_ref()?;
        let model = &commands.model;
        let (shown, _) = self.commands_reveal.value(now);
        let p = self.palette;
        let mut rows = div()
            .id("palette-rows")
            .flex()
            .flex_col()
            .p(px(4.))
            // About eight rows and their group labels: compact like MiniMax's palette.
            .max_h(px(PALETTE_LIST_H))
            .overflow_y_scroll()
            .track_scroll(&self.commands_scroll);
        let mut flat = 0usize;
        let sections = commands.sections();
        if sections.is_empty() {
            rows = rows.child(
                div()
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.subtle)
                    .child("No matching commands or sessions"),
            );
        }
        for section in sections {
            rows = rows.child(
                div()
                    .px(px(8.))
                    .pt(px(6.))
                    .pb(px(2.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(section.label.clone()),
            );
            for (item, hit) in section.rows {
                let row = flat;
                flat += 1;
                let command = &model.items[item];
                let active = model.active == row;
                let glyph = command.icon.clone().unwrap_or_default();
                let label: SharedString = command.label.clone().into();
                let highlights = palette::byte_ranges(&label, &hit.ranges).into_iter().map(|range| {
                    (
                        range,
                        HighlightStyle {
                            font_weight: Some(FontWeight::SEMIBOLD),
                            ..Default::default()
                        },
                    )
                });
                rows = rows.child(
                    div()
                        .id(("palette-row", row))
                        .h(px(ROW_H))
                        .px(px(8.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(7.))
                        .when(active, |r| r.bg(p.hover))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(15.))
                                .flex_none()
                                .when(crate::assets::has_icon(&glyph), |slot| {
                                    slot.child(icon(&glyph, 15., if active { p.fg } else { p.muted }))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(StyledText::new(label.clone()).with_highlights(highlights)),
                        )
                        .when_some(command.hint.clone(), |r, hint| {
                            r.child(div().max_w(px(140.)).truncate().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(hint))
                        })
                        .on_mouse_move(cx.listener(move |shell, _, _, cx| {
                            if let Some(palette) = &mut shell.commands
                                && palette.model.active != row
                            {
                                palette.model.hover(row);
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |shell, _, window, cx| {
                            if !shell.palette_live() {
                                return;
                            }
                            let outcome = match &mut shell.commands {
                                Some(palette) => palette.click(item, clock::now()),
                                None => return,
                            };
                            shell.palette_result(outcome, window, cx);
                        })),
                );
            }
        }
        let panel = glass::surface(p, radius::MENU)
            .id("palette")
            .key_context("CommandPalette")
            .w(px(PALETTE_W))
            .max_w(relative_px(0.9))
            .flex()
            .flex_col()
            .text_size(px(text::UI))
            .text_color(p.fg)
            .opacity(shown)
            .mt(px(10. * (1. - shown)))
            .on_action(cx.listener(|shell, _: &PaletteUp, window, cx| shell.palette_key(PaletteKey::Up, window, cx)))
            .on_action(cx.listener(|shell, _: &PaletteDown, window, cx| shell.palette_key(PaletteKey::Down, window, cx)))
            .on_action(cx.listener(|shell, _: &PaletteNextGroup, window, cx| shell.palette_key(PaletteKey::Tab, window, cx)))
            .on_action(cx.listener(|shell, _: &PalettePreviousGroup, window, cx| {
                shell.palette_key(PaletteKey::ShiftTab, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &ClosePalette, window, cx| shell.close_palette(window, cx)))
            .on_mouse_down_out(cx.listener(|shell, _, window, cx| shell.close_palette(window, cx)))
            .child(
                div()
                    .h(px(42.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .child(icon("search", 15., p.muted))
                    .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.commands_input.clone())),
            )
            .child(rows);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(72.))
                .bg(gpui::black().opacity(shown * if p.dark { 0.28 } else { 0.08 }))
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }

    // ── @ mentions ──

    /// The file index for `root`: ready, or started in the background (the popover shows
    /// "Indexing…" until it lands). An index older than [`INDEX_FRESH`] is rebuilt behind the
    /// one in use.
    fn mention_index(&mut self, root: &Path, cx: &mut Context<Self>) -> Option<Arc<mention::Index>> {
        let (ready, stale) = match self.indexes.get(root) {
            Some(IndexState::Ready(index, at)) => (Some(index.clone()), at.elapsed() > INDEX_FRESH),
            Some(IndexState::Loading(previous)) => return previous.clone(),
            None => (None, true),
        };
        if stale {
            self.indexes.insert(root.to_path_buf(), IndexState::Loading(ready.clone()));
            let path = root.to_path_buf();
            let walk = cx.background_spawn(async move { mention::walk(&path, mention::MAX_ENTRIES) });
            let root = root.to_path_buf();
            cx.spawn(async move |shell, cx| {
                let index = Arc::new(walk.await);
                let _ = shell.update(cx, |shell, cx| {
                    shell.indexes.insert(root, IndexState::Ready(index, Instant::now()));
                    shell.refresh_mentions(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        ready
    }

    /// Opens, updates or closes the `@` popover for the token at the caret.
    fn refresh_mentions(&mut self, cx: &mut Context<Self>) {
        let (text, caret, composing) = {
            let draft = self.draft().read(cx);
            (draft.text().to_owned(), draft.caret(), draft.is_composing())
        };
        let token = (!composing && !self.session().conversation.busy && !self.palette_live())
            .then(|| active_token(&text, caret))
            .flatten()
            .filter(|(kind, _, _)| *kind == Trigger::Mention);
        let Some((_, start, query)) = token else {
            self.close_mentions(cx);
            return;
        };
        // The caret sits inside a finished chip, or Escape dismissed this token.
        let typed = format!("@{query}");
        let session = self.session();
        if session.mentions.iter().any(|m| m.token() == typed) || session.mention_dismissed == Some(start) {
            self.close_mentions(cx);
            return;
        }
        let root = session.history.workspace.clone();
        let index = self.mention_index(&root, cx);
        let matches = index
            .as_ref()
            .map(|index| mention::rank(&index.entries, &query, MENTION_ROWS))
            .unwrap_or_default();
        let opened = self.mention_popup.is_none();
        let keep_active = self
            .mention_popup
            .as_ref()
            .filter(|popup| popup.start == start && popup.query == query)
            .map(|popup| popup.active);
        if opened {
            self.mention_reveal = Reveal::new(motion::reduced());
            self.mention_reveal.set(true, Instant::now());
        }
        self.mention_popup = Some(MentionPopup {
            start,
            active: keep_active.unwrap_or(0).min(matches.len().saturating_sub(1)),
            query,
            matches,
            index,
        });
        if keep_active.is_none() {
            self.mention_scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        let draft = self.draft().clone();
        draft.update(cx, |input, _| input.set_popup(true));
        cx.notify();
    }

    fn close_mentions(&mut self, cx: &mut Context<Self>) {
        if self.mention_popup.is_some() {
            self.mention_reveal.set_reduced(motion::reduced());
            if self.mention_reveal.shown() {
                self.mention_reveal.set(false, Instant::now());
            }
            if motion::reduced() {
                self.mention_popup = None;
            }
            let draft = self.draft().clone();
            draft.update(cx, |input, _| input.set_popup(false));
            cx.notify();
        }
    }

    fn mention_key(&mut self, key: PopupKey, window: &mut Window, cx: &mut Context<Self>) {
        if !self.mention_reveal.shown() {
            return;
        }
        let Some(popup) = &mut self.mention_popup else { return };
        let rows = popup.matches.len();
        match key {
            PopupKey::Up if rows > 0 => popup.active = (popup.active + rows - 1) % rows,
            PopupKey::Down if rows > 0 => popup.active = (popup.active + 1) % rows,
            PopupKey::Accept | PopupKey::Complete => {
                let active = popup.active;
                self.accept_mention(active, key == PopupKey::Complete, window, cx);
                return;
            }
            PopupKey::Dismiss => {
                let start = popup.start;
                self.sessions[self.active].mention_dismissed = Some(start);
                self.close_mentions(cx);
                return;
            }
            _ => {}
        }
        let active = popup.active;
        self.mention_scroll.scroll_to_item(active);
        cx.notify();
    }

    /// Puts row `row` into the draft. Tab on a folder opens it (the query becomes `folder/`);
    /// Enter, a click, or Tab on a file inserts the chip.
    fn accept_mention(&mut self, row: usize, open_folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = &self.mention_popup else { return };
        let (Some(found), Some(index)) = (popup.matches.get(row), popup.index.clone()) else {
            return;
        };
        let entry = index.entries[found.index].clone();
        let start = popup.start;
        let draft = self.draft().clone();
        let caret = draft.read(cx).caret();
        if caret < start || !draft.read(cx).text()[start..].starts_with('@') {
            self.close_mentions(cx);
            return;
        }
        if open_folder && entry.is_dir {
            let query = format!("@{}/", entry.rel);
            draft.update(cx, |input, cx| input.replace_range(start..caret, &query, window, cx));
            return;
        }
        let mention = Mention::new(&index.root, &entry);
        let token = mention.token();
        let session = &mut self.sessions[self.active];
        if !session.mentions.contains(&mention) {
            session.mentions.push(mention);
        }
        let chips = session.mentions.iter().map(Mention::token).collect();
        self.mention_popup = None;
        draft.update(cx, |input, cx| {
            input.set_popup(false);
            input.set_chips(chips, cx);
            input.replace_range(start..caret, &format!("{token} "), window, cx);
        });
        cx.notify();
    }

    fn mention_popover(&self, now: Instant, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let popup = self.mention_popup.as_ref()?;
        // Opens beside the composer as last painted; the first frame after it opens measures.
        let composer = self.composer_bounds.get()?;
        let p = self.palette;
        let (shown, _) = self.mention_reveal.value(now);
        // Header, footer (only when the index was cut short), list padding and the border around
        // the rows.
        let truncated = popup.index.as_ref().is_some_and(|index| index.truncated);
        let chrome = 24. + if truncated { 26. } else { 0. } + 8. + 2.;
        let rows = match &popup.index {
            Some(_) if !popup.matches.is_empty() => popup.matches.len().min(MENTION_VISIBLE),
            _ => 1,
        };
        let viewport = window.viewport_size();
        let room = glass::place(
            f32::from(composer.top()),
            f32::from(composer.bottom()),
            f32::from(viewport.height),
            chrome + rows as f32 * ROW_H,
        );
        // At the `@` sign, kept inside the composer and the window.
        let at = self.draft().read(cx).x_of(popup.start).unwrap_or(composer.left() + px(12.));
        let x = glass::clamp_x(
            f32::from(at) - 10.,
            MENTION_W,
            f32::from(composer.left()),
            f32::from(composer.right()),
            f32::from(viewport.width),
        );
        let y = glass::edge_y(room, f32::from(composer.top()), f32::from(composer.bottom()));
        // Slides the last 6 px toward its place as it fades in, away from the composer.
        let slide = 6. * (1. - shown) * if room.above { 1. } else { -1. };
        let mut list = div()
            .id("mention-rows")
            .flex()
            .flex_col()
            // Six rows, or what fits beside the composer on a small window.
            .max_h(px((room.max_h - chrome).clamp(ROW_H, MENTION_VISIBLE as f32 * ROW_H)))
            .overflow_y_scroll()
            .track_scroll(&self.mention_scroll);
        let note = |glyph: &'static str, text: String| {
            div()
                .h(px(ROW_H))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(p.subtle)
                .child(icon(glyph, 14., p.subtle))
                .child(text)
        };
        match &popup.index {
            None => list = list.child(note("loader-circle", "Indexing this folder…".into())),
            Some(_) if popup.matches.is_empty() => {
                list = list.child(note("search", format!("No files match “{}”", popup.query)))
            }
            Some(index) => {
                for (row, found) in popup.matches.iter().enumerate() {
                    let entry = &index.entries[found.index];
                    let active = row == popup.active;
                    let name = entry.name().to_owned();
                    let parent = entry.parent().trim_end_matches('/').to_owned();
                    let name_start = entry.rel.chars().count() - name.chars().count();
                    let name_hits: Vec<(usize, usize)> = found
                        .hits
                        .iter()
                        .filter(|&&h| h >= name_start)
                        .map(|&h| (h - name_start, h - name_start + 1))
                        .collect();
                    let highlights = palette::byte_ranges(&name, &name_hits).into_iter().map(|range| {
                        (
                            range,
                            HighlightStyle {
                                font_weight: Some(FontWeight::SEMIBOLD),
                                color: Some(p.fg),
                                ..Default::default()
                            },
                        )
                    });
                    let glyph = if entry.is_dir { "folder" } else { file_glyph(&name) };
                    list = list.child(
                        div()
                            .id(("mention-row", row))
                            .h(px(ROW_H))
                            .px(px(8.))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(7.))
                            .when(active, |r| r.bg(p.hover))
                            .cursor_pointer()
                            .child(icon(glyph, 14., if active { p.fg } else { p.muted }))
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(px(200.))
                                    .truncate()
                                    .text_color(if active { p.fg } else { p.muted })
                                    .child(StyledText::new(if entry.is_dir { format!("{name}/") } else { name }).with_highlights(highlights)),
                            )
                            .child(div().flex_1().min_w_0().truncate().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(parent))
                            .on_mouse_move(cx.listener(move |shell, _, _, cx| {
                                if let Some(popup) = &mut shell.mention_popup
                                    && popup.active != row
                                {
                                    popup.active = row;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |shell, _, window, cx| shell.accept_mention(row, false, window, cx))),
                    );
                }
            }
        }
        let footer = truncated.then(|| div()
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_t_1()
            .border_color(p.hairline)
            .text_size(px(text::FOOTNOTE))
            .text_color(p.subtle)
            .child(format!("First {} entries", group_thousands(mention::MAX_ENTRIES as u64))));
        Some(
            deferred(
                anchored()
                    .position(gpui::point(px(x), px(y + slide)))
                    .anchor(if room.above { gpui::Anchor::BottomLeft } else { gpui::Anchor::TopLeft })
                    .snap_to_window_with_margin(px(glass::MARGIN))
                    .child(
                        glass::surface(p, radius::MENU)
                            .occlude()
                            .opacity(shown)
                            .w(px(MENTION_W))
                            .flex()
                            .flex_col()
                            .text_size(px(text::UI))
                            .on_mouse_down_out(cx.listener(|shell, _, _, cx| {
                                if let Some(popup) = &shell.mention_popup {
                                    let start = popup.start;
                                    shell.sessions[shell.active].mention_dismissed = Some(start);
                                }
                                shell.close_mentions(cx);
                            }))
                            .child(
                                div()
                                    .h(px(24.))
                                    .px(px(12.))
                                    .pt(px(6.))
                                    .text_size(px(text::FOOTNOTE))
                                    .text_color(p.subtle)
                                    .child(if popup.query.is_empty() { "Files and folders".to_owned() } else { format!("Files matching “{}”", popup.query) }),
                            )
                            .child(div().p(px(4.)).child(list))
                            .children(footer),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    // ── drawing ──

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let glide = &self.glide_sidebar;
        glide.select(None);
        let sections = threads::sections(
            self.sessions
                .iter()
                .enumerate()
                .map(|(i, s)| (i, &s.history.meta, s.history.workspace.as_path(), !s.deleted)),
        );
        let heading = |label: SharedString| {
            div()
                .mt(px(14.))
                .mb(px(4.))
                .px(px(10.))
                .text_size(px(text::FOOTNOTE))
                .text_color(p.subtle)
                .child(label)
        };
        let mut list = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(glide.origin())
            .child(glide.layer(p.hover, p.hover, radius::ROW));
        if !sections.pinned.is_empty() {
            list = list.child(heading("Pinned".into()));
            for index in &sections.pinned {
                list = list.child(self.thread_row(*index, false, cx));
            }
        }
        list = list.child(heading("Projects".into()));
        for (project, threads) in sections.projects {
            let collapsed = self.collapsed_projects.contains(&project);
            let key: SharedString = format!("p-{}", project.display()).into();
            let (toggle, menu_path) = (project.clone(), project.clone());
            list = list.child(
                div()
                    .id(ElementId::Name(key.clone()))
                    .relative()
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(text::UI))
                    .text_color(if glide.is_hovered(&key) { p.fg } else { p.muted })
                    .cursor_pointer()
                    .child(glide.row(key.clone()))
                    .on_hover(glide.hover_listener(key.clone()))
                    .child(icon(if collapsed { "folder" } else { "folder-open" }, 17., p.muted))
                    .child(div().flex_1().min_w_0().truncate().child(folder_name(&project)))
                    .child(icon(if collapsed { "chevron-right" } else { "chevron-down" }, 14., p.subtle))
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        if !shell.collapsed_projects.remove(&toggle) {
                            shell.collapsed_projects.insert(toggle.clone());
                        }
                        shell.save_prefs();
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                            shell.open_ctx(CtxTarget::Project(menu_path.clone()), event.position, window, cx)
                        }),
                    ),
            );
            if !collapsed {
                let active_ws = normalize_workspace_key(&self.session().history.workspace);
                if normalize_workspace_key(&project) == active_ws
                    && let Some(n) = self.session().git_change_count.filter(|n| *n > 0)
                {
                    list = list.child(
                        div()
                            .id("sidebar-active-changes")
                            .h(px(28.))
                            .pl(px(30.))
                            .pr(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(radius::ROW))
                            .text_size(px(text::SMALL))
                            .text_color(p.muted)
                            .hover(|r| r.bg(p.hover).text_color(p.fg))
                            .cursor_pointer()
                            .child(icon("git-compare", 13., p.subtle))
                            .child(div().flex_1().child("Changes"))
                            .child(
                                div()
                                    .px(px(6.))
                                    .rounded_full()
                                    .bg(p.raised)
                                    .text_size(px(11.))
                                    .text_color(p.fg)
                                    .child(n.to_string()),
                            )
                            .on_click(cx.listener(|shell, _, _, cx| shell.open_tab(TabKind::Review, cx))),
                    );
                }
                for index in threads {
                    list = list.child(self.thread_row(index, true, cx));
                }
            }
        }
        if !sections.archived.is_empty() {
            let open = self.archived_open;
            list = list.child(
                div()
                    .id("archived-heading")
                    .mt(px(14.))
                    .mb(px(4.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .hover(|h| h.text_color(p.muted))
                    .cursor_pointer()
                    .child(format!("Archived · {}", sections.archived.len()))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., p.subtle))
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.archived_open = !shell.archived_open;
                        shell.save_prefs();
                        cx.notify();
                    })),
            );
            if open {
                for index in &sections.archived {
                    list = list.child(self.thread_row(*index, false, cx));
                }
            }
        }
        let gear = self.gear.value(Instant::now()).0;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .px(px(10.))
            .child(
                // MiniMax's top-left cluster: mark, sidebar toggle, search, in the title strip.
                div()
                    .h(px(TITLE_H))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .w(px(30.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .window_control_area(gpui::WindowControlArea::Drag)
                            .child(prime_mark(15., p.fg)),
                    )
                    .child(self.sidebar_toggle(true, cx))
                    .child(self.search_button(cx))
                    .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag)),
            )
            .child(
                nav_row("new-session", p, "add-circle", "New session".into(), false)
                    .on_click(cx.listener(|shell, _, window, cx| {
                        let workspace = shell.session().history.workspace.clone();
                        shell.new_session(workspace, window, cx)
                    })),
            )
            .child(
                nav_row("open-folder", p, "folder-plus", "Open folder".into(), false)
                    .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(true, window, cx))),
            )
            .child(
                div()
                    .id("projects")
                    .mt(px(4.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .child(list),
            )
            .when_some(self.storage_error.clone(), |pane, error| {
                pane.child(
                    div()
                        .px(px(10.))
                        .py(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.danger)
                        .child(error),
                )
            })
            .child(
                // MiniMax's account footer: here the way into Settings (there is no account). The
                // gear turns a quarter on hover.
                div().flex_none().py(px(8.)).border_t_1().border_color(p.hairline).child(
                    div()
                        .id("open-settings")
                        .h(px(32.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(radius::ROW))
                        .text_size(px(text::UI))
                        .text_color(p.muted)
                        .hover(|row| row.bg(p.hover).text_color(p.fg))
                        .cursor_pointer()
                        .child(
                            icon("settings", 17., p.muted)
                                .with_transformation(Transformation::rotate(gpui::radians(gear * std::f32::consts::FRAC_PI_2))),
                        )
                        .child(div().flex_1().child("Settings"))
                        .on_hover(cx.listener(|shell, hovered: &bool, _, cx| {
                            shell.gear.set(*hovered, Instant::now());
                            cx.notify();
                        }))
                        .on_click(cx.listener(|shell, _, window, cx| shell.open_settings(window, cx))),
                ),
            )
    }

    /// One thread in the sidebar: its name (or the inline rename field), an unread dot, the
    /// working pulse, and on hover the ⋯ button that opens its menu (right-click opens it too).
    fn thread_row(&self, index: usize, indent: bool, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let glide = &self.glide_sidebar;
        let session = &self.sessions[index];
        let key = thread_key(&session.history.key);
        let active = index == self.active;
        let hovered = glide.is_hovered(&key);
        let menu_open = self.ctx.as_ref().is_some_and(|m| m.target == CtxTarget::Thread(index));
        let renaming = self.renaming == Some(index);
        let needs_approval = !session.permissions.is_empty() && !active;
        let unread = session.history.meta.unread && !active && !needs_approval;
        let busy = session.conversation.busy;
        let title = session.history.meta.title_or(session.title());
        let more = (hovered || menu_open) && !renaming;
        div()
            .id(ElementId::Name(key.clone()))
            .relative()
            .when(indent, |row| row.ml(px(14.)))
            .h(px(30.))
            .pl(px(10.))
            .pr(px(4.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .rounded(px(radius::ROW))
            .when(active, |row| row.bg(p.raised))
            .text_size(px(text::UI))
            .text_color(if active || hovered || unread || needs_approval { p.fg } else { p.muted })
            .cursor_pointer()
            .child(glide.row(key.clone()))
            .on_hover(glide.hover_listener(key))
            .when(needs_approval, |row| {
                row.child(
                    div()
                        .id(("thread-approval", index))
                        .size(px(7.))
                        .flex_none()
                        .rounded_full()
                        .bg(p.warning)
                        .tooltip(tooltip(p, "Waiting for approval")),
                )
            })
            .when(unread, |row| row.child(div().size(px(6.)).flex_none().rounded_full().bg(p.fg)))
            .child(if renaming {
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(24.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(self.rename_input.clone())
            } else {
                div().flex_1().min_w_0().truncate().child(title)
            })
            .when(busy && !more && !renaming, |row| {
                row.child(splash::pulse(splash::pulse_frame(clock::now_ms(), motion::reduced()), 11., p.muted))
            })
            .when(more, |row| {
                row.child(
                    div()
                        .id(("thread-more", index))
                        .size(px(22.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .when(menu_open, |b| b.bg(p.strip))
                        .hover(|b| b.bg(p.strip))
                        .child(icon("ellipsis", 14., if menu_open { p.fg } else { p.muted }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                shell.thread_more(index, window, cx);
                            }),
                        ),
                )
            })
            .when(renaming, |row| {
                row.on_mouse_down_out(cx.listener(|shell, _: &MouseDownEvent, window, cx| shell.finish_rename(true, window, cx)))
            })
            .when(!renaming, |row| {
                row.on_click(cx.listener(move |shell, _, window, cx| shell.select(index, window, cx)))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
                    shell.open_ctx(CtxTarget::Thread(index), event.position, window, cx)
                }),
            )
    }

    /// The open context menu and its submenu, each its own sheet (no shadow), anchored where it
    /// opened and kept inside the window.
    fn context_menu(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some(menu) = self.ctx.as_ref() else { return Vec::new() };
        let p = self.palette;
        let now = Instant::now();
        let (shown, _) = self.ctx_reveal.value(now);
        let slide = 4. * (1. - shown);
        let mut out = Vec::new();
        self.glide_ctx.select(menu.sub.map(|i| SharedString::from(i.to_string())));
        let body = if menu.confirm_delete { self.delete_confirm(cx) } else { self.menu_rows(&menu.entries, false, cx) };
        let main = glass::surface(p, radius::MENU)
            .id("context-menu")
            .occlude()
            .opacity(shown)
            .mt(px(slide))
            .w(px(if menu.confirm_delete { CTX_CONFIRM_W } else { CTX_MENU_W }))
            .on_mouse_down_out(cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                let in_sub = shell.ctx.as_ref().is_some_and(|m| m.sub.is_some())
                    && shell.ctx_sub_bounds.get().is_some_and(|b| b.contains(&event.position));
                if !in_sub {
                    shell.close_ctx(true, window, cx);
                }
            }))
            .child(body);
        out.push(
            deferred(
                anchored()
                    .position(menu.at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(glass::MARGIN))
                    .child(main),
            )
            .with_priority(2)
            .into_any_element(),
        );
        if !menu.confirm_delete
            && self.ctx_reveal.shown()
            && let Some(i) = menu.sub
            && let Some(row) = self.glide_ctx.bounds(&i.to_string())
        {
            let entries = Self::ctx_entries(menu, true);
            let cell = self.ctx_sub_bounds.clone();
            let sheet = glass::surface(p, radius::MENU)
                .id("context-submenu")
                .occlude()
                .w(px(CTX_SUB_W))
                .on_mouse_move(cx.listener(|shell, _: &MouseMoveEvent, _, _| shell.ctx_enter_sub()))
                .child(
                    canvas(move |bounds, _, _| cell.set(Some(bounds)), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .child(self.menu_rows(&entries, true, cx));
            out.push(
                deferred(
                    anchored()
                        .position(gpui::point(row.right() + px(MENU_PAD / 2. + 2.), row.top() - px(MENU_PAD / 2. + 1.)))
                        .anchor(gpui::Anchor::TopLeft)
                        .snap_to_window_with_margin(px(glass::MARGIN))
                        .child(sheet),
                )
                .with_priority(3)
                .into_any_element(),
            );
        } else {
            self.ctx_sub_bounds.set(None);
        }
        out
    }

    /// A menu level's rows over its gliding highlight. Rows with › open their submenu.
    fn menu_rows(&self, entries: &[menu::Entry], sub: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let glide = if sub { &self.glide_sub } else { &self.glide_ctx };
        let mut col = div()
            .relative()
            .p(px(MENU_PAD / 2.))
            .flex()
            .flex_col()
            .text_size(px(text::UI))
            .child(glide.origin())
            .child(glide.layer(p.hover, p.hover, 7.));
        for (i, entry) in entries.iter().enumerate() {
            let Some(item) = entry.item() else {
                col = col.child(div().my(px(4.)).mx(px(6.)).h(px(1.)).flex_none().bg(p.hairline));
                continue;
            };
            let key = SharedString::from(i.to_string());
            let has_sub = !item.sub.is_empty();
            let lit = glide.is_hovered(&key) || (!sub && self.ctx.as_ref().is_some_and(|m| m.sub == Some(i)));
            let (fg, glyph) = match (item.danger, lit) {
                (true, _) => (p.danger, p.danger),
                (false, true) => (p.fg, p.fg),
                (false, false) => (p.fg, p.muted),
            };
            let row = div()
                .id(ElementId::Name(format!("{}-{i}", if sub { "ctx-sub" } else { "ctx" }).into()))
                .relative()
                .h(px(ROW_H))
                .flex_none()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_color(fg)
                .cursor_pointer()
                .child(glide.row(key.clone()))
                .on_hover(glide.hover_listener(key))
                .child(icon(item.icon, 15., glyph))
                .child(div().flex_1().min_w_0().truncate().child(item.label))
                .when(has_sub, |row| row.child(icon("chevron-right", 14., p.subtle)))
                .on_click(cx.listener(move |shell, _, window, cx| shell.ctx_click(i, sub, window, cx)));
            col = col.child(if sub {
                row
            } else {
                row.on_mouse_move(cx.listener(move |shell, event: &MouseMoveEvent, _, cx| {
                    shell.ctx_pointer(i, has_sub, event.position, cx)
                }))
            });
        }
        col
    }

    /// Delete's confirmation, in place of the menu's rows.
    fn delete_confirm(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let button = |id: &'static str, label: &'static str, danger: bool| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(text::SMALL))
                .border_1()
                .border_color(if danger { p.danger } else { p.border })
                .text_color(if danger { p.danger } else { p.fg })
                .hover(|b| b.bg(p.hover))
                .cursor_pointer()
                .child(label)
        };
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().text_color(p.fg).child("Delete this session?"))
            .child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child("Its transcript is removed from this PC. This can't be undone."),
            )
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(button("delete-cancel", "Cancel", false).on_click(cx.listener(|shell, _, window, cx| shell.close_ctx(true, window, cx))))
                    .child(button("delete-confirm", "Delete", true).on_click(cx.listener(|shell, _, window, cx| {
                        if let Some(CtxTarget::Thread(index)) = shell.ctx.as_ref().map(|m| m.target.clone()) {
                            shell.close_ctx(true, window, cx);
                            shell.delete_thread(index, window, cx);
                        }
                    }))),
            )
    }

    fn sidebar_toggle(&self, open: bool, cx: &Context<Self>) -> Stateful<Div> {
        icon_button(
            if open { "sidebar-hide" } else { "sidebar-show" },
            self.palette,
            "panel-left",
            if open { "Hide sidebar" } else { "Show sidebar" },
            cx.listener(|shell, _, _, cx| {
                shell.sidebar.toggle(std::time::Instant::now());
                shell.save_prefs();
                cx.notify();
            }),
        )
    }

    fn search_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        icon_button(
            "search",
            self.palette,
            "search",
            "Search and commands",
            cx.listener(|shell, _, window, cx| {
                if !shell.palette_live() {
                    shell.open_palette(window, cx);
                }
            }),
        )
    }

    /// The window's top strip: over the conversation and the right pane it is drag space with the
    /// caption buttons at its right end; with the sidebar hidden it carries the sidebar's mark,
    /// toggle and search. Settings draws it too (`settings` true: just the mark).
    fn title_strip(&self, settings: bool, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let cluster = settings || !self.sidebar.open;
        div()
            .h(px(TITLE_H))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .when(cluster, |bar| {
                bar.pl(px(10.)).gap(px(2.)).child(
                    div()
                        .w(px(30.))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .window_control_area(gpui::WindowControlArea::Drag)
                        .child(prime_mark(15., p.fg)),
                )
            })
            .when(!settings && !self.sidebar.open, |bar| {
                bar.child(self.sidebar_toggle(false, cx)).child(self.search_button(cx))
            })
            .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag))
            .when_some(self.update_pill(cx), |bar, pill| bar.child(pill))
            .when(caption::custom(), |bar| bar.child(caption::controls(window, p)))
    }

    /// The Update pill beside the caption buttons, only while a newer release is on offer
    /// (src/update.rs): Update, then the real download progress, then Restart to update, or
    /// Update failed · Retry with the reason in its tooltip.
    fn update_pill(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let p = self.palette;
        let updater = self.updater.read(cx);
        let pill = updater.status.pill()?;
        let tag = updater.status.release().map(|r| r.tag.clone()).unwrap_or_default();
        let mb = |bytes: u64| format!("{:.0} MB", bytes as f64 / (1024. * 1024.));
        let total = updater.status.release().map_or(0, |r| r.installer.size);
        let (glyph, label, tip): (&'static str, String, String) = match &pill {
            Pill::Update => ("download", "Update".into(), format!("Prime Agent Desktop {tag} is available. Download and install it")),
            Pill::Downloading { fraction: Some(f), received } => (
                "download",
                format!("{}%", (f * 100.).floor() as u32),
                format!("Downloading {tag}: {} of {}", mb(*received), mb(total)),
            ),
            Pill::Downloading { fraction: None, received } => ("download", mb(*received), format!("Downloading {tag}")),
            Pill::Restart => ("download", "Restart to update".into(), format!("{tag} is downloaded and verified. Restart to install it")),
            Pill::Failed(reason) => ("circle-alert", "Update failed · Retry".into(), format!("Update failed: {reason}. Click to retry")),
        };
        let fraction = match pill {
            Pill::Downloading { fraction, .. } => Some(fraction.unwrap_or(0.)),
            _ => None,
        };
        let busy = fraction.is_some();
        let weak = self.updater.downgrade();
        Some(
            div()
                .id("update-pill")
                .occlude()
                .flex_none()
                .mr(px(6.))
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .border_1()
                .border_color(p.border)
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.fg)
                .when(!busy, |d| d.cursor_pointer().hover(|b| b.bg(p.hover)).active(|b| b.bg(p.pressed)))
                .child(icon(glyph, 14., p.fg))
                .child(label)
                .when_some(fraction, |d, f| {
                    // The download's real progress: bytes on disk against the asset's size.
                    d.child(
                        div()
                            .w(px(40.))
                            .h(px(3.))
                            .rounded_full()
                            .bg(p.hover)
                            .child(div().h_full().rounded_full().bg(p.fg).w(px(40. * f))),
                    )
                })
                .tooltip(tooltip(p, tip))
                .on_click(move |_, _, cx| {
                    if let Some(updater) = weak.upgrade() {
                        updater.update(cx, |updater, cx| updater.press(cx));
                    }
                }),
        )
    }

    /// The conversation's header, under the title strip and level with the right pane's tabs:
    /// the session title and folder, then show-in-Explorer and the pane toggle.
    fn header(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let has_turns = !session.conversation.turns.is_empty();
        div()
            .h(px(HEADER_H))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(16.))
            .pr(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    // Empty top-bar space moves the window (double-click maximises / restores,
                    // Aero snap); the buttons around it stay buttons.
                    .window_control_area(gpui::WindowControlArea::Drag)
                    .when_some(session.history.link.clone(), |bar, link| {
                        let parent_key = link.parent_key.clone();
                        let label = link
                            .parent_title
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Parent session");
                        let short: String = if label.chars().count() > 24 {
                            let h: String = label.chars().take(23).collect();
                            format!("← Continued from {h}…")
                        } else {
                            format!("← Continued from {label}")
                        };
                        bar.child(
                            div()
                                .id("header-continued-from")
                                .flex_none()
                                .h(px(24.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .rounded(px(radius::CHIP))
                                .bg(p.raised)
                                .border_1()
                                .border_color(p.hairline)
                                .text_size(px(11.5))
                                .text_color(p.muted)
                                .hover(|b| b.bg(p.hover).text_color(p.fg))
                                .cursor_pointer()
                                .tooltip(tooltip(p, "Jump to parent session"))
                                .child(icon("link", 11., p.subtle))
                                .child(short)
                                .on_click(cx.listener(move |shell, _, window, cx| {
                                    shell.select_by_key(&parent_key, window, cx);
                                })),
                        )
                    })
                    .when(has_turns || session.history.meta.title.is_some(), |title| {
                        title.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(session.history.meta.title_or(session.title())),
                        )
                    })
                    .child(
                        div()
                            .id("header-folder-pill")
                            .flex_none()
                            .h(px(24.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded(px(radius::CHIP))
                            .text_size(px(text::SMALL))
                            .text_color(p.muted)
                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                            .cursor_pointer()
                            .tooltip(tooltip(p, "Switch workspace folder"))
                            .child(icon("folder", 12., p.subtle))
                            .child(folder_name(&session.history.workspace))
                            .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(true, window, cx))),
                    )
                    .when_some(session.git_change_count.filter(|n| *n > 0), |bar, n| {
                        bar.child(
                            div()
                                .id("header-changes-pill")
                                .flex_none()
                                .h(px(24.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .rounded(px(radius::CHIP))
                                .bg(p.raised)
                                .border_1()
                                .border_color(p.hairline)
                                .text_size(px(11.5))
                                .text_color(p.fg)
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .tooltip(tooltip(p, "Inspect uncommitted changes"))
                                .child(icon("git-compare", 12., p.subtle))
                                .child(format!("Changes · {n}"))
                                .on_click(cx.listener(|shell, _, _, cx| shell.open_tab(TabKind::Review, cx))),
                        )
                    }),
            )
            .child(icon_button(
                "reveal",
                p,
                "folder-open",
                "Show folder in Explorer",
                cx.listener(|shell, _, _, cx| {
                    let folder = shell.session().history.workspace.clone();
                    cx.reveal_path(&folder);
                }),
            ))
            // While the pane is open its own tab row carries the toggle.
            .when(!self.details.open, |bar| {
                bar.child(icon_button(
                    "right-pane",
                    p,
                    "panel-right",
                    "Show panel",
                    cx.listener(|shell, _, _, cx| shell.toggle_details(cx)),
                ))
            })
    }

    fn composer(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let busy = session.conversation.busy;
        let read_only = session.origin == SessionOrigin::LocalOnly;
        let draft_text = session.draft_input.read(cx).text().to_owned();
        let can_send = !read_only
            && !session.attaching
            && !self.os_dialog_open
            && (!draft_text.trim().is_empty()
                || !session.attachments.is_empty()
                || !session.pasted.is_empty());
        let enabled = if busy {
            !session.conversation.stopping
        } else {
            can_send
        };
        let model = session.pickers.model();
        let effort = session.pickers.effort();
        let model_label = model.map(|m| split_provider(m.current_name()).0.to_owned());
        let effort_label = effort.map(|e| capitalize(e.current_name()));
        let fallback_model = if model_label.is_none() {
            self.providers_file.default_model.as_ref().map(|d| {
                self.sessions
                    .iter()
                    .filter_map(|s| s.pickers.model())
                    .find_map(|opt| {
                        providers::find_model_value(opt.options.iter().map(|(v, _)| v.as_str()), d)
                            .and_then(|val| opt.options.iter().find(|(v, _)| v == val))
                            .map(|(_, name)| split_provider(name).0.to_owned())
                    })
                    .unwrap_or_else(|| d.model.clone())
            })
        } else {
            None
        };
        let model_display = model_label.clone().or(fallback_model);
        let connecting_chip = model_display.is_none()
            && effort_label.is_none()
            && session.replay.is_none()
            && matches!(session.connection, Connection::Connecting | Connection::Idle);
        let menu_open = self.menu.open();

        // ── the strip above the text field: attached files, then links typed in the draft ──
        let links = strip::links(&draft_text, 3);
        let has_strip =
            !session.attachments.is_empty() || !session.pasted.is_empty() || !links.is_empty();
        let attachments = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(session.attachments.iter().enumerate().map(|(index, file)| {
                let (kind, badge) = strip::file_kind(&file.name);
                let tint = kind_color(kind, Some(&strip::extension(&file.name)), p);
                let thumb = match kind {
                    strip::FileKind::Image => div()
                        .size(px(32.))
                        .flex_none()
                        .rounded(px(7.))
                        .overflow_hidden()
                        .bg(p.raised)
                        .child(
                            gpui::img(file.path.clone())
                                .size(px(32.))
                                .object_fit(gpui::ObjectFit::Cover),
                        ),
                    _ => div()
                        .size(px(32.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .bg(tint.opacity(0.14))
                        .child(icon(kind.glyph(), 17., tint)),
                };
                let preview_path = file.path.clone();
                div()
                    .id(("attachment", index))
                    .group("attachment-chip")
                    .h(px(44.))
                    .pl(px(6.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(10.))
                    .bg(p.card)
                    .hover(|b| b.bg(p.hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.open_file_preview(preview_path.display().to_string(), None, cx);
                    }))
                    .child(thumb)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .max_w(px(180.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(text::SMALL))
                                    .text_color(p.fg)
                                    .child(strip::middle_truncate(&file.name, 26)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(11.))
                                    .text_color(p.subtle)
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(10.))
                                            .text_color(tint)
                                            .child(badge),
                                    )
                                    .child("·")
                                    .child(context_info::human_bytes(file.size as u64)),
                            ),
                    )
                    .child(
                        div()
                            .id(("attachment-remove", index))
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .opacity(0.)
                            .group_hover("attachment-chip", |b| b.opacity(1.))
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon("x", 12., p.muted))
                            .tooltip(tooltip(p, "Remove"))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                let session = &mut shell.sessions[shell.active];
                                if index < session.attachments.len() && !session.conversation.busy {
                                    session.attachments.remove(index);
                                    cx.notify();
                                }
                            })),
                    )
            }))
            .children(links.into_iter().enumerate().map(|(index, link)| {
                div()
                    .id(("link", index))
                    .h(px(44.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(p.hairline)
                    .child(
                        div()
                            .size(px(32.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(p.raised)
                            .child(icon("globe", 15., p.muted)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .max_w(px(200.))
                                    .truncate()
                                    .text_size(px(text::SMALL))
                                    .text_color(p.fg)
                                    .child(link.host.clone()),
                            )
                            .child(
                                div()
                                    .max_w(px(200.))
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(p.subtle)
                                    .child(if link.path.is_empty() { "Link in your message".to_owned() } else { link.path.clone() }),
                            ),
                    )
                    .tooltip(tooltip(p, "Sent as text in your message; not fetched"))
            }))
            .children(session.pasted.iter().enumerate().map(|(index, item)| match item {
                strip::PastedItem::Table(table) => {
                    let cols = table.headers.len();
                    let rows = table.rows.len();
                    let vis_cols = cols.min(4);
                    let preview_rows: Vec<&Vec<String>> = table.rows.iter().take(2).collect();
                    let extra_rows = rows.saturating_sub(preview_rows.len());
                    div()
                        .id(("pasted-table", index))
                        .min_w(px(210.))
                        .max_w(px(340.))
                        .p(px(7.))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .rounded(px(10.))
                        .bg(p.card)
                        .border_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(icon("file-sheet", 13., p.muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg)
                                        .child(format!("Table · {rows}×{cols}")),
                                )
                                .child(
                                    div()
                                        .id(("pasted-table-edit", index))
                                        .px(px(6.))
                                        .py(px(2.))
                                        .rounded(px(5.))
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                        .cursor_pointer()
                                        .child("Inline")
                                        .on_click(cx.listener(move |shell, _, window, cx| {
                                            shell.inline_pasted_item(index, window, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("pasted-table-remove", index))
                                        .size(px(18.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .child(icon("x", 11., p.muted))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            let s = &mut shell.sessions[shell.active];
                                            if index < s.pasted.len() && !s.conversation.busy {
                                                s.pasted.remove(index);
                                                cx.notify();
                                            }
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .rounded(px(6.))
                                .overflow_hidden()
                                .border_1()
                                .border_color(p.hairline)
                                .bg(p.surface)
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .bg(p.raised)
                                        .children(table.headers.iter().take(vis_cols).map(|h| {
                                            div()
                                                .flex_1()
                                                .min_w(px(48.))
                                                .px(px(6.))
                                                .py(px(2.))
                                                .truncate()
                                                .text_size(px(11.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.fg)
                                                .child(h.clone())
                                        })),
                                )
                                .children(preview_rows.into_iter().map(|r| {
                                    div()
                                        .flex()
                                        .border_t_1()
                                        .border_color(p.hairline)
                                        .children(r.iter().take(vis_cols).map(|cell| {
                                            div()
                                                .flex_1()
                                                .min_w(px(48.))
                                                .px(px(6.))
                                                .py(px(2.))
                                                .truncate()
                                                .text_size(px(11.))
                                                .text_color(p.muted)
                                                .child(cell.clone())
                                        }))
                                }))
                                .when(extra_rows > 0 || cols > vis_cols, |g| {
                                    g.child(
                                        div()
                                            .px(px(6.))
                                            .py(px(2.))
                                            .border_t_1()
                                            .border_color(p.hairline)
                                            .text_size(px(10.5))
                                            .text_color(p.subtle)
                                            .child(format!("+{extra_rows} more rows")),
                                    )
                                }),
                        )
                }
                strip::PastedItem::LargeText { line_count, char_count, preview, .. } => {
                    div()
                        .id(("pasted-text", index))
                        .h(px(44.))
                        .pl(px(8.))
                        .pr(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(10.))
                        .bg(p.card)
                        .border_1()
                        .border_color(p.hairline)
                        .child(icon("file-text", 15., p.muted))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .max_w(px(190.))
                                        .truncate()
                                        .text_size(px(text::SMALL))
                                        .text_color(p.fg)
                                        .child(preview.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.subtle)
                                        .child(format!("Pasted · {line_count} lines · {char_count} chars")),
                                ),
                        )
                        .child(
                            div()
                                .id(("pasted-text-edit", index))
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .hover(|b| b.bg(p.hover).text_color(p.fg))
                                .cursor_pointer()
                                .child("Inline")
                                .on_click(cx.listener(move |shell, _, window, cx| {
                                    shell.inline_pasted_item(index, window, cx);
                                })),
                        )
                        .child(
                            div()
                                .id(("pasted-text-remove", index))
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .child(icon("x", 12., p.muted))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    let s = &mut shell.sessions[shell.active];
                                    if index < s.pasted.len() && !s.conversation.busy {
                                        s.pasted.remove(index);
                                        cx.notify();
                                    }
                                })),
                        )
                }
            }));

        // ── one model pill: the maker's logo and the model; effort lives in its popover ──
        let has_live_picker = model.is_some() || effort.is_some();
        let picker = (model_display.is_some() || effort_label.is_some() || connecting_chip).then(|| {
            let label = model_display
                .clone()
                .or(effort_label.clone())
                .unwrap_or_else(|| "Model…".into());
            div()
                .id("model-picker")
                .h(px(30.))
                .pl(px(8.))
                .pr(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(radius::CHIP))
                .text_size(px(text::SMALL))
                .text_color(if connecting_chip { p.subtle } else { p.muted })
                .hover(|b| b.bg(p.hover).text_color(p.fg))
                .when(menu_open == Some(Menu::Model), |b| b.bg(p.hover).text_color(p.fg))
                .cursor_pointer()
                .when_some(model_display.as_ref(), |b, name| b.child(model_glyph(name, p)))
                .when(connecting_chip, |b| b.child(icon("cpu", 13., p.subtle)))
                .child(div().max_w(px(170.)).truncate().child(label))
                .child(icon("chevron-down", 13., p.subtle))
                .relative()
                .child(self.triggers.track(Menu::Model))
                .tooltip(tooltip(p, "Model and effort"))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if shell.sessions[shell.active].agent.is_none()
                        && shell.sessions[shell.active].replay.is_none()
                    {
                        let _ = shell.connect(shell.active, cx);
                    }
                    if has_live_picker {
                        shell.toggle_menu(Menu::Model, cx);
                    } else {
                        cx.notify();
                    }
                }))
        });

        // ── the context ring: opens the Context tab ──
        let ratio = session.ledger.ratio(session.window);
        let ring_note = match (ratio, session.window) {
            (Some(r), Some(w)) => format!(
                "Context {}% · {} of {} tokens",
                (r * 100.).round() as u32,
                context_info::tokens(session.ledger.usage.map_or(0, |u| u.input)),
                context_info::tokens(w)
            ),
            _ => "Context: Prime Agent doesn't report usage yet".to_owned(),
        };
        let ring = div()
            .id("context-ring")
            .relative()
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .hover(|b| b.bg(p.hover))
            .when(menu_open == Some(Menu::Context), |b| b.bg(p.hover))
            .cursor_pointer()
            .child(context_ring(p, ratio, 16.))
            .child(self.triggers.track(Menu::Context))
            .tooltip(tooltip(p, ring_note))
            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_menu(Menu::Context, cx)));

        let connection_failed =
            !read_only && matches!(session.connection, Connection::Failed(_)) && !busy && session.replay.is_none();
        let reconnecting_now = !read_only
            && session.replay.is_none()
            && matches!(session.connection, Connection::Reconnecting { .. });
        let connection_note = if read_only {
            Some((
                "file-text",
                "Local history only (read-only on this engine)".to_owned(),
                p.subtle,
            ))
        } else {
            match &session.connection {
                Connection::Reconnecting {
                    attempt,
                    max_attempts,
                    reason,
                } => Some((
                    "refresh-cw",
                    format!("Reconnecting… ({attempt}/{max_attempts}) · {reason}"),
                    p.warning,
                )),
                Connection::Connecting if model_label.is_none() => {
                    Some(("loader-circle", "Connecting to Prime Agent…".to_owned(), p.subtle))
                }
                Connection::Failed(message) if !busy => Some(("circle-alert", message.clone(), p.warning)),
                _ => None,
            }
        };

        let picked_up = session
            .steer_picked_up_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(3));
        let paused = session.paused;
        let has_draft_text = !draft_text.trim().is_empty();
        let pause_btn = (busy && session.replay.is_none() && session.caps.pause).then(|| {
            div()
                .id("pause-resume")
                .size(px(30.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(p.card)
                .border_1()
                .border_color(p.hairline)
                .hover(|b| b.bg(p.hover))
                .cursor_pointer()
                .child(icon(if paused { "play" } else { "pause" }, 13., p.fg))
                .tooltip(tooltip(p, if paused { "Resume turn" } else { "Pause at safe boundary" }))
                .on_click(cx.listener(|shell, _, _, cx| shell.toggle_pause(cx)))
        });
        let steer_btn = (busy && has_draft_text && !read_only && session.replay.is_none()).then(|| {
            let can_steer = session.caps.steering;
            div()
                .id("steer-send")
                .h(px(30.))
                .px(px(10.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .text_size(px(11.5))
                .text_color(p.fg)
                .hover(|b| b.bg(p.hover))
                .cursor_pointer()
                .child(icon("arrow-up", 13., p.fg))
                .child(if can_steer { "Steer" } else { "Queue" })
                .tooltip(tooltip(
                    p,
                    if can_steer {
                        "Enter sends mid-turn steer · Ctrl+Enter queues"
                    } else {
                        "Queue for next turn"
                    },
                ))
                .on_click(cx.listener(|shell, _, window, cx| shell.steer_or_send(window, cx)))
        });
        let send = div()
            .id("send")
            .size(px(32.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(if enabled { p.fg } else { p.card })
            .when(enabled, |b| b.cursor_pointer().hover(|b| b.opacity(0.88)))
            .child(icon(
                if busy { "square" } else { "arrow-up" },
                if busy { 13. } else { 17. },
                if enabled { p.surface } else { p.subtle },
            ))
            .tooltip(tooltip(p, if busy { "Stop (Esc)" } else { "Send (Enter)" }))
            .on_click(cx.listener(|shell, _, window, cx| {
                if shell.session().conversation.busy {
                    shell.stop(cx)
                } else {
                    shell.send(window, cx)
                }
            }));

        // Shown only while files are dragged over the composer.
        let drop_overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .rounded(px(radius::COMPOSER))
            .border_1()
            .border_dashed()
            .border_color(p.muted)
            .bg(p.raised)
            .opacity(0.)
            .group_drag_over::<ExternalPaths>("composer-drop", |style| style.opacity(1.))
            .child(icon("cloud-upload", 20., p.fg))
            .child(div().text_size(px(text::UI)).text_color(p.fg).child("Drop to attach"))
            .child(
                div()
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(format!("Up to {MAX_ATTACHMENTS} files · images up to 5 MB · text up to 256 KB")),
            );

        let mut composer = div()
            .id("composer")
            .group("composer-drop")
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(radius::COMPOSER))
            .bg(p.raised)
            .when(!p.dark, |c| c.border_1().border_color(p.border))
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, _, cx| {
                shell.attach_paths(paths.paths().to_vec(), cx)
            }))
            .child({
                // Records where the composer is painted, for the popovers that open beside it.
                let cell = self.composer_bounds.clone();
                canvas(
                    move |bounds, window, _| {
                        if cell.get() != Some(bounds) {
                            cell.set(Some(bounds));
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            })
            .when(has_strip, |c| c.child(attachments))
            .when_some(session.reply_to.clone(), |c, reply| {
                let sender = match reply.sender {
                    crate::export::ReplySender::User => "Replying to You",
                    crate::export::ReplySender::Assistant => "Replying to Prime Agent",
                };
                c.child(
                    div()
                        .id("composer-reply-banner")
                        .px(px(10.))
                        .py(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.hairline)
                        .child(div().w(px(3.)).h(px(26.)).rounded_full().bg(p.border))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.fg)
                                        .child(sender),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.muted)
                                        .child(reply.snippet),
                                ),
                        )
                        .child(
                            div()
                                .id("composer-reply-dismiss")
                                .size(px(20.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .tooltip(tooltip(p, "Cancel reply"))
                                .child(icon("x", 12., p.subtle))
                                .on_click(cx.listener(|shell, _, _, cx| shell.clear_reply(cx))),
                        ),
                )
            })
            .child(div().px(px(4.)).child(session.draft_input.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        icon_button(
                            "plus",
                            p,
                            "plus",
                            "Add files, mentions and more",
                            cx.listener(|shell, _, _, cx| shell.toggle_menu(Menu::Plus, cx)),
                        )
                        .relative()
                        .child(self.triggers.track(Menu::Plus))
                        .when(menu_open == Some(Menu::Plus), |b| b.bg(p.hover)),
                    )
                    .child(
                        div()
                            .id("perm-picker")
                            .relative()
                            .h(px(28.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded(px(radius::CHIP))
                            .text_size(px(text::SMALL))
                            .text_color(if session.permission_mode != PermissionMode::Ask || menu_open == Some(Menu::Permission) {
                                p.fg
                            } else {
                                p.muted
                            })
                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                            .when(menu_open == Some(Menu::Permission), |b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon(permission_icon(session.permission_mode), 13., p.muted))
                            .child(session.permission_mode.label())
                            .child(icon("chevron-down", 12., p.subtle))
                            .child(self.triggers.track(Menu::Permission))
                            .tooltip(tooltip(p, "Tool approval policy"))
                            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_menu(Menu::Permission, cx))),
                    )
                    .when_some(connection_note, |row, (glyph, note, color)| {
                        row.child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .px(px(6.))
                                .text_size(px(text::FOOTNOTE))
                                .text_color(color)
                                .child(icon(glyph, 13., color))
                                .child(div().min_w_0().truncate().child(note))
                                .when(read_only && session.replay.is_none() && !session.conversation.turns.is_empty(), |r| {
                                    r.child(
                                        div()
                                            .id("continue-in-new-session")
                                            .h(px(22.))
                                            .px(px(8.))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .rounded(px(radius::CHIP))
                                            .bg(p.card)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_size(px(11.5))
                                            .text_color(p.fg)
                                            .hover(|b| b.bg(p.hover))
                                            .cursor_pointer()
                                            .child(icon("square-pen", 11., p.fg))
                                            .child("Continue in new session")
                                            .on_click(cx.listener(|shell, _, window, cx| {
                                                shell.continue_local_only_in_new_session(shell.active, window, cx);
                                            })),
                                    )
                                })
                                .when(connection_failed, |r| {
                                    r.child(retry_button(
                                        "connection-retry",
                                        p,
                                        cx.listener(|shell, _, _, cx| shell.reconnect(shell.active, cx)),
                                    ))
                                })
                                .when(reconnecting_now, |r| {
                                    r.child(
                                        div()
                                            .id("connection-reconnect-now")
                                            .h(px(22.))
                                            .px(px(8.))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .rounded(px(radius::CHIP))
                                            .bg(p.card)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_size(px(11.5))
                                            .text_color(p.fg)
                                            .hover(|b| b.bg(p.hover))
                                            .cursor_pointer()
                                            .child(icon("refresh-cw", 11., p.fg))
                                            .child("Reconnect now")
                                            .on_click(cx.listener(|shell, _, _, cx| {
                                                shell.reconnect_now(shell.active, cx)
                                            })),
                                    )
                                }),
                        )
                    })
                    .when(picked_up, |row| {
                        row.child(
                            div()
                                .px(px(8.))
                                .h(px(22.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .rounded_full()
                                .bg(p.card)
                                .text_size(px(11.))
                                .text_color(p.add)
                                .child(icon("check", 11., p.add))
                                .child("Picked up"),
                        )
                    })
                    .child(div().flex_1())
                    .children(picker)
                    .child(ring)
                    .child(div().w(px(4.)))
                    .children(steer_btn)
                    .children(pause_btn)
                    .child(send),
            )
            .child(drop_overlay);

        let composer_menu = self.menu.open().map(|m| (m, true, self.menu.opened_at())).or_else(|| {
            self.menu.closing().and_then(|(m, at)| {
                (!motion::reduced() && at.elapsed() < motion::GOOEY_CLOSE).then_some((m, false, at))
            })
        });
        if let Some((menu, opening, at)) = composer_menu.filter(|(m, _, _)| !matches!(m, Menu::Tabs | Menu::EmptyTabs))
            && let Some(bounds) = self.composer_bounds.get()
        {
            let perm_note_h = if self.session().caps.permissions { 0. } else { 42. };
            let (body, want, width) = match menu {
                Menu::Model => (self.model_menu(cx), self.model_menu_height(), MODEL_MENU_W),
                Menu::Permission => (
                    self.permission_menu(cx),
                    MENU_PAD + PermissionMode::ALL.len() as f32 * 40. + perm_note_h + 2.,
                    296.,
                ),
                Menu::Context => (self.context_popover_menu(cx), MENU_PAD + 158., 256.),
                Menu::Plus | Menu::Tabs | Menu::EmptyTabs => {
                    (self.plus_menu(cx), MENU_PAD + 3. * ROW_H + 2., PLUS_MENU_W)
                }
            };
            // Above the composer when it fits, else below it, else capped and scrolling on the
            // roomier side: the menu never covers the composer (src/glass.rs).
            let (top, bottom) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
            let room = glass::place(top, bottom, f32::from(window.viewport_size().height), want);
            let y = glass::edge_y(room, top, bottom);
            // Model and Context align right, Permission anchors beside its pill, `+` aligns left.
            let (x, anchor) = match (menu, room.above) {
                (Menu::Model | Menu::Context, true) => (bounds.right(), gpui::Anchor::BottomRight),
                (Menu::Model | Menu::Context, false) => (bounds.right(), gpui::Anchor::TopRight),
                (Menu::Permission, true) => (bounds.left() + px(44.), gpui::Anchor::BottomLeft),
                (Menu::Permission, false) => (bounds.left() + px(44.), gpui::Anchor::TopLeft),
                (_, true) => (bounds.left(), gpui::Anchor::BottomLeft),
                (_, false) => (bounds.left(), gpui::Anchor::TopLeft),
            };
            let morph = if opening {
                motion::gooey(at.elapsed(), motion::reduced())
            } else {
                motion::gooey_close(at.elapsed(), motion::reduced())
            };
            let full_h = want.min(room.max_h);
            let sheet = glass::surface(p, motion::lerp(GOOEY_START / 2., radius::MENU, morph.shape))
                .id("composer-menu")
                .occlude()
                .w(px(motion::lerp(GOOEY_START, width, morph.width)))
                .h(px(motion::lerp(GOOEY_START, full_h, morph.height)))
                .when(opening, |s| {
                    s.on_mouse_down_out(cx.listener(|shell, event: &MouseDownEvent, _, cx| {
                        shell.press_outside_menu(event.position, cx)
                    }))
                })
                .child(
                    div()
                        .id("composer-menu-rows")
                        .w(px(width))
                        .h(px(full_h))
                        .overflow_y_scroll()
                        .opacity(morph.content)
                        .child(body),
                );
            composer = composer.child(
                deferred(
                    anchored()
                        .position(gpui::point(x, px(y)))
                        .anchor(anchor)
                        .snap_to_window_with_margin(px(glass::MARGIN))
                        .child(sheet),
                )
                .with_priority(1),
            );
        }
        if let Some(popover) = self.mention_popover(Instant::now(), window, cx) {
            composer = composer.child(popover);
        }

        let shown_status = session.status.clone().filter(|s| {
            !matches!(&session.connection, Connection::Failed(msg) if !busy && msg == s)
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(self.run_dock(cx))
            .child(composer)
            .when_some(shown_status, |c, status| {
                c.child(
                    div()
                        .px(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.warning)
                        .child(status),
                )
            })
    }

    /// A click on a popover's trigger: opens it, or closes it when it is open (src/popover.rs).
    fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let opened = self.menu.toggle(menu);
        if opened && matches!(menu, Menu::Tabs | Menu::EmptyTabs) {
            self.pins_editing = false;
        }
        if opened {
            self.ctx = None;
            self.glide_plus.reset();
            self.glide_model.reset();
            self.glide_perm.reset();
            self.effort_slide.borrow_mut().reset();
            self.effort_drag = None;
        }
        cx.notify();
    }

    /// A mouse-down outside the open popover: closes it, unless it landed on that popover's own
    /// trigger, whose click then closes it (so the press never closes and reopens it).
    fn press_outside_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.menu.press_outside(self.triggers.at(at)) {
            cx.notify();
        }
    }

    /// Types `@` at the caret (with a space before it when it would touch a word) and focuses
    /// the composer, which opens the `@` popover.
    fn insert_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu.close();
        let draft = self.draft().clone();
        draft.update(cx, |input, cx| {
            let caret = input.caret();
            let spaced = caret > 0 && !input.text()[..caret].ends_with(char::is_whitespace);
            input.insert(if spaced { " @" } else { "@" }, window, cx);
        });
        let handle = draft.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
    }

    /// Whether a popover menu is still opening or reversing closed (frames are needed).
    fn menu_morphing(&self) -> bool {
        if motion::reduced() {
            return false;
        }
        let open_moving = self.menu.open().is_some() && self.menu.opened_at().elapsed() < motion::GOOEY;
        let close_moving = self
            .menu
            .closing()
            .is_some_and(|(_, at)| at.elapsed() < motion::GOOEY_CLOSE);
        open_moving || close_moving
    }

    /// The rows' column inside a composer menu; the sheet around it is drawn where the menu
    /// opens.
    fn menu_shell(&self) -> Div {
        div()
            .p(px(MENU_PAD / 2.))
            .flex()
            .flex_col()
            .text_size(px(text::UI))
    }

    /// The model menu's full height: the model heading and rows (the list scrolls past 360 px),
    /// the effort row, then "Manage providers".
    fn model_menu_height(&self) -> f32 {
        let session = self.session();
        let models = session.pickers.model().map_or(0., |option| {
            let mut rows = 0usize;
            let mut providers: BTreeSet<&str> = BTreeSet::new();
            for (value, name) in &option.options {
                let chosen = *value == option.current;
                if !chosen
                    && providers::parse_model_value(value)
                        .is_some_and(|(provider, model)| self.providers_file.model_switched_off(&provider, &model))
                {
                    continue;
                }
                rows += 1;
                if let Some(provider) = split_provider(name).1 {
                    providers.insert(provider);
                }
            }
            (rows as f32 * (ROW_H + 1.) + providers.len() as f32 * 24. + 4.).min(360.)
        });
        let heading = if session.pickers.model().is_some() { MENU_HEADING_H } else { 0. };
        let effort = if session.pickers.effort().is_some() { 9. + EFFORT_ROW_H } else { 0. };
        MENU_PAD + 2. + heading + models + effort + 9. + ROW_H
    }

    fn model_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let mut menu = self.menu_shell();
        if let Some(option) = session.pickers.model() {
            menu = menu.child(menu_heading(p, option.name.clone()));
            // Models come from every provider Prime Agent has a key for: grouped by provider in
            // the agent's order, in a list that scrolls when it is long.
            let glide = &self.glide_model;
            glide.select(None);
            let mut rows = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(glide.origin())
                .child(glide.layer(p.hover, p.hover, 7.));
            let mut last_provider: Option<String> = None;
            for (i, (value, name)) in option.options.iter().enumerate() {
                let chosen = *value == option.current;
                // Models switched off in Settings > Providers stay out (unless one is current).
                if !chosen
                    && providers::parse_model_value(value)
                        .is_some_and(|(provider, model)| self.providers_file.model_switched_off(&provider, &model))
                {
                    continue;
                }
                let config_id = option.id.clone();
                let value = value.clone();
                let (label, provider) = split_provider(name);
                if provider.is_some() && provider.map(str::to_owned) != last_provider {
                    last_provider = provider.map(str::to_owned);
                    // Every provider group gets its header with the provider's official logo.
                    let provider = provider.unwrap_or_default();
                    rows = rows.child(
                        div()
                            .px(px(8.))
                            .pt(px(if i > 0 { 6. } else { 2. }))
                            .pb(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.subtle)
                            .children(crate::brands::provider_logo(provider, 14., p))
                            .child(provider.to_owned()),
                    );
                }
                let key = SharedString::from(format!("m-{i}"));
                rows = rows.child(
                    div()
                        .id(ElementId::Name(format!("{}-{i}", option.id).into()))
                        .relative()
                        .h(px(ROW_H))
                        .flex_none()
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(glide.row(key.clone()))
                        .on_hover(glide.hover_listener(key))
                        .cursor_pointer()
                        .child(model_glyph(label, p))
                        .child(div().flex_1().min_w_0().truncate().child(capitalize(label)))
                        .child(div().w(px(16.)).when(chosen, |slot| slot.child(icon("check", 14., p.fg))))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.set_config(config_id.clone(), value.clone(), true, cx)
                        })),
                );
            }
            menu = menu.child(
                div()
                    .id(ElementId::Name(format!("menu-{}", option.id).into()))
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .child(rows),
            );
        }
        // Effort: Prime Agent's `thought_level` choices for this model, as one segmented track
        // whose thumb slides to the chosen stop, can be dragged (it snaps to the nearest stop on
        // release) and steps with Left / Right (src/effort.rs).
        if let Some(option) = session.pickers.effort()
            && let Some((track, shown)) = self.effort_track()
        {
            let now = Instant::now();
            let (slid, sliding) = {
                let mut slide = self.effort_slide.borrow_mut();
                slide.retarget([track.stop(shown), 0., 0., 0.], now, !motion::reduced());
                let (value, moving) = slide.value(now);
                (value[0], moving)
            };
            let dragging = self.effort_drag.and_then(|drag| drag.thumb_left(track));
            let left = dragging.unwrap_or(slid);
            let lit = if dragging.is_some() { track.nearest(left) } else { shown };
            let origin = self.effort_track_x.clone();
            let mut segments = div()
                .id("effort-track")
                .relative()
                .flex_none()
                .w(px(track.width() + 4.))
                .h(px(28.))
                .p(px(2.))
                .rounded(px(8.))
                .bg(p.strip)
                .cursor(if dragging.is_some() { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::PointingHand })
                .child(
                    canvas(move |bounds, _, _| origin.set(f32::from(bounds.origin.x) + 2.), |_, _, _, _| {})
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(2. + left))
                        .w(px(track.seg))
                        .h(px(24.))
                        .rounded(px(6.))
                        .bg(p.card)
                        .border_1()
                        .border_color(if dragging.is_some() { p.border } else { p.hairline }),
                )
                .child(frames_while(sliding))
                .child(div().flex().children(option.options.iter().enumerate().map(|(i, (_, name))| {
                    div()
                        .w(px(track.seg))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(text::SMALL))
                        .text_color(if i == lit { p.fg } else { p.muted })
                        .child(capitalize(name))
                })))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, event: &MouseDownEvent, _, cx| {
                        let x = f32::from(event.position.x) - shell.effort_track_x.get();
                        shell.effort_press(x, cx);
                    }),
                );
            if self.effort_drag.is_some() {
                // While the press lasts the thumb follows the pointer anywhere in the window.
                let weak = self.weak.clone();
                segments = segments.child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            let on_move = weak.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    let _ = on_move.update(cx, |shell, cx| {
                                        let x = f32::from(event.position.x) - shell.effort_track_x.get();
                                        shell.effort_drag_to(x, cx);
                                    });
                                }
                            });
                            let on_up = weak.clone();
                            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble {
                                    let _ = on_up.update(cx, |shell, cx| shell.effort_release(cx));
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_full(),
                );
            }
            menu = menu.child(div().my(px(4.)).h(px(1.)).bg(p.hairline)).child(
                div()
                    .h(px(EFFORT_ROW_H))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("brain", 14., p.muted))
                    .child(div().flex_1().text_color(p.muted).child("Effort"))
                    .child(segments),
            );
        }
        menu.child(div().my(px(4.)).h(px(1.)).bg(p.hairline)).child(
            div()
                .id("manage-providers")
                .h(px(ROW_H))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .text_color(p.muted)
                .hover(|row| row.bg(p.hover).text_color(p.fg))
                .cursor_pointer()
                .child(icon("plug", 14., p.muted))
                .child(div().flex_1().child("Manage providers…"))
                .on_click(cx.listener(|shell, _, window, cx| shell.open_settings_at(Page::Providers, None, window, cx))),
        )
    }

    fn plus_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let busy = self.session().conversation.busy;
        // Each row leads with its glyph on the same small tile the attachment strip uses; "Add
        // files" previews the kinds that attach (pictures, spreadsheets as CSV, code, text).
        let glide = &self.glide_plus;
        let row = |id: &'static str, glyph: &'static str, label: &'static str, kinds: &'static [strip::FileKind], enabled: bool| {
            div()
                .id(id)
                .relative()
                .h(px(ROW_H))
                .flex_none()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .when(enabled, |row| {
                    row.child(glide.row(id)).on_hover(glide.hover_listener(id)).cursor_pointer()
                })
                .when(!enabled, |row| row.opacity(0.5))
                .child(
                    div()
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(p.hover)
                        .child(icon(glyph, 14., p.muted)),
                )
                .child(div().flex_1().child(label))
                .child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .children(kinds.iter().map(|kind| icon(kind.glyph(), 13., kind_color(*kind, None, p)))),
                )
        };
        self.menu_shell()
            .relative()
            .child(glide.origin())
            .child(glide.layer(p.hover, p.hover, 7.))
            .child(
                row("attach", "paperclip", "Add files or photos", &[strip::FileKind::Image, strip::FileKind::Sheet, strip::FileKind::Code, strip::FileKind::Text], !busy)
                    .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(false, window, cx))),
            )
            .child(
                row("mention-row", "at-sign", "Mention a file or folder", &[], !busy)
                    .on_click(cx.listener(|shell, _, window, cx| {
                        if !shell.session().conversation.busy {
                            shell.insert_mention(window, cx)
                        }
                    })),
            )
            .child(
                row("open-folder", "folder-plus", "New session in a folder…", &[], true)
                    .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(true, window, cx))),
            )
    }

    fn context_popover_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let ledger = &session.ledger;
        let ratio = ledger.ratio(session.window);
        let window_tokens = ledger.window(session.window);
        let used = ledger.usage.map(|u| context_info::tokens(u.input));
        let headline = match (ratio, used.clone(), window_tokens) {
            (Some(r), Some(u), Some(w)) => {
                format!("{}% · {} / {}", (r * 100.).round() as u32, u, context_info::tokens(w))
            }
            (None, Some(u), _) => format!("{u} input tokens"),
            _ => "Usage not reported yet".to_owned(),
        };
        let compactions = ledger.compactions.len();
        let turns = session.conversation.turns.len();
        let attachments = session.attachments.len();
        self.menu_shell()
            .gap(px(6.))
            .p(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(context_ring(p, ratio, 20.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(text::SMALL)).font_weight(FontWeight::MEDIUM).text_color(p.fg).child("Context window"))
                            .child(div().text_size(px(11.)).text_color(p.subtle).truncate().child(headline)),
                    ),
            )
            .child(
                div()
                    .px(px(2.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.muted)
                    .child(format!("Turns: {turns} · Attachments: {attachments}"))
                    .child(format!("Compactions: {compactions}")),
            )
            .child(div().h(px(1.)).bg(p.hairline))
            .child(
                div()
                    .id("context-open-full")
                    .h(px(28.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .rounded(px(7.))
                    .text_size(px(text::SMALL))
                    .text_color(p.fg)
                    .hover(|b| b.bg(p.hover))
                    .cursor_pointer()
                    .child("Open full report ›")
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.menu.close();
                        shell.open_tab(TabKind::Context, cx);
                    })),
            )
    }

    fn permission_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let current = session.permission_mode;
        let caps_perms = session.caps.permissions;
        let glide = &self.glide_perm;
        glide.select(None);
        let mut list = self
            .menu_shell()
            .relative()
            .child(glide.origin())
            .child(glide.layer(p.hover, p.hover, 7.));
        for perm in PermissionMode::ALL {
            let active = perm == current;
            let key: SharedString = format!("perm-{}", perm.as_str()).into();
            list = list.child(
                div()
                    .id(ElementId::Name(key.clone()))
                    .relative()
                    .h(px(40.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(7.))
                    .child(glide.row(key.clone()))
                    .on_hover(glide.hover_listener(key))
                    .when(active, |r| r.bg(p.hover))
                    .cursor_pointer()
                    .child(icon(permission_icon(perm), 14., if active { p.fg } else { p.muted }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(text::SMALL)).text_color(p.fg).child(perm.label()))
                            .child(div().truncate().text_size(px(11.)).text_color(p.subtle).child(perm.description())),
                    )
                    .when(active, |r| r.child(icon("check", 13., p.fg)))
                    .on_click(cx.listener(move |shell, _, _, cx| shell.set_permission_mode(perm, cx))),
            );
        }
        if !caps_perms {
            list = list.child(
                div()
                    .mt(px(4.))
                    .pt(px(6.))
                    .px(px(8.))
                    .border_t_1()
                    .border_color(p.hairline)
                    .text_size(px(10.5))
                    .line_height(px(14.))
                    .text_color(p.subtle)
                    .child("Advisory policy: bundled Prime Agent v0.10.8 receives prompt instructions; native approval hooks activate when the engine advertises permissions."),
            );
        }
        list
    }

    /// Above the composer: live collapsible Plan Card, unified DockPrompt (ACP permission,
    /// App MCP sensitive setting approval, or App MCP ask_user), Setting Undo toast, and run status.
    fn run_dock(&self, cx: &Context<Self>) -> Option<Div> {
        let p = self.palette;
        let active_idx = self.active;
        let session = self.session();
        let busy = session.conversation.busy;
        let has_plan = session.plan.as_ref().is_some_and(|pl| !pl.steps.is_empty());
        let has_queue = !session.queued_prompts.is_empty();
        let paused = session.paused;
        let has_toast = self
            .setting_toast
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(10));
        let has_prompt = !session.permissions.is_empty()
            || session.pending_setting_approval.is_some()
            || session.pending_ask.is_some();
        if !busy && !has_prompt && !has_plan && !has_toast && !has_queue && !paused {
            return None;
        }
        let mut dock = div().w_full().flex().flex_col().gap(px(6.));
        if paused && busy {
            dock = dock.child(
                div()
                    .id("dock-paused-banner")
                    .w_full()
                    .px(px(12.))
                    .py(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.border)
                    .child(icon("pause", 13., p.warning))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(text::SMALL))
                            .text_color(p.fg)
                            .child("Paused · You can edit files, type a steer, or resume."),
                    )
                    .child(
                        div()
                            .id("dock-resume-btn")
                            .h(px(24.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(6.))
                            .bg(p.fg)
                            .text_size(px(11.5))
                            .text_color(p.surface)
                            .hover(|b| b.opacity(0.88))
                            .cursor_pointer()
                            .child(icon("play", 11., p.surface))
                            .child("Resume")
                            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_pause(cx))),
                    ),
            );
        }
        if has_queue {
            dock = dock.child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(session.queued_prompts.iter().enumerate().map(|(qi, text)| {
                        let snippet: String = {
                            let one = text.lines().next().unwrap_or(text).trim();
                            if one.chars().count() > 42 {
                                let head: String = one.chars().take(41).collect();
                                format!("{head}…")
                            } else {
                                one.to_owned()
                            }
                        };
                        div()
                            .id(("queued-chip", qi))
                            .h(px(28.))
                            .pl(px(9.))
                            .pr(px(4.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(8.))
                            .bg(p.raised)
                            .border_1()
                            .border_color(p.hairline)
                            .text_size(px(text::FOOTNOTE))
                            .child(icon("clock", 12., p.subtle))
                            .child(div().max_w(px(240.)).truncate().text_color(p.fg).child(snippet))
                            .child(
                                div()
                                    .id(("queued-now", qi))
                                    .h(px(20.))
                                    .px(px(6.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(5.))
                                    .bg(p.card)
                                    .text_size(px(11.))
                                    .text_color(p.fg)
                                    .hover(|b| b.bg(p.hover))
                                    .cursor_pointer()
                                    .child("Now")
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.trigger_queued_now(qi, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id(("queued-drop", qi))
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .hover(|b| b.bg(p.hover))
                                    .cursor_pointer()
                                    .child(icon("x", 11., p.subtle))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        let q = &mut shell.sessions[shell.active].queued_prompts;
                                        if qi < q.len() {
                                            q.remove(qi);
                                        }
                                        cx.notify();
                                    })),
                            )
                    })),
            );
        }
        if let Some(plan) = session.plan.as_ref().filter(|pl| !pl.steps.is_empty()) {
            let done = plan
                .steps
                .iter()
                .filter(|s| s.status == PlanStepStatus::Done)
                .count();
            let total = plan.steps.len();
            if session.plan_minimized {
                dock = dock.child(
                    div().w_full().flex().child(
                        div()
                            .id("live-plan-pill")
                            .h(px(26.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded_full()
                            .bg(p.raised)
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.fg)
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon("list-checks", 12., p.subtle))
                            .child(format!("Tasks · {done}/{total}"))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                let active = shell.active;
                                shell.sessions[active].plan_minimized = false;
                                shell.persist_viewport_state(active, None, cx);
                                cx.notify();
                            })),
                    ),
                );
            } else {
                let collapsed = session.plan_collapsed;
                dock = dock.child(
                    div()
                        .id("live-plan-card")
                        .w_full()
                        .flex()
                        .flex_col()
                        .rounded(px(radius::CARD))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .id("live-plan-toggle")
                                .h(px(34.))
                                .px(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .cursor_pointer()
                                .hover(|b| b.bg(p.hover))
                                .child(icon("list-checks", 14., p.fg))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(text::SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.fg)
                                        .child(plan.title.clone().unwrap_or_else(|| "Execution Plan".into())),
                                )
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded(px(5.))
                                        .bg(p.surface)
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .child(format!("{done}/{total}")),
                                )
                                .child(
                                    div()
                                        .id("live-plan-minimize")
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .hover(|b| b.bg(p.card))
                                        .tooltip(tooltip(p, "Minimize to pill"))
                                        .child(icon("minimize-2", 12., p.subtle))
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            let active = shell.active;
                                            shell.sessions[active].plan_minimized = true;
                                            shell.persist_viewport_state(active, None, cx);
                                            cx.notify();
                                        })),
                                )
                                .child(icon(
                                    if collapsed { "chevron-right" } else { "chevron-down" },
                                    13.,
                                    p.subtle,
                                ))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    let active = shell.active;
                                    let s = &mut shell.sessions[active];
                                    s.plan_collapsed = !s.plan_collapsed;
                                    shell.persist_viewport_state(active, None, cx);
                                    cx.notify();
                                })),
                        )
                        .when(!collapsed, |card| {
                            let todo_sid = session.id;
                            card.child(
                                div()
                                    .px(px(12.))
                                    .pb(px(10.))
                                    .pt(px(4.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.))
                                    .border_t_1()
                                    .border_color(p.hairline)
                                    .children(plan.steps.iter().enumerate().map(|(si, step)| {
                                        let (glyph, tint) = match step.status {
                                            PlanStepStatus::Done => ("check", p.success),
                                            PlanStepStatus::InProgress => ("loader-circle", p.fg),
                                            PlanStepStatus::Skipped => ("ban", p.subtle),
                                            PlanStepStatus::Pending => ("clock", p.subtle),
                                        };
                                        let row_group: SharedString = format!("plan-step-row-{si}").into();
                                        div()
                                            .id(("plan-step", si))
                                            .group(row_group.clone())
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .text_size(px(text::SMALL))
                                            .child(
                                                div()
                                                    .id(("plan-step-check", si))
                                                    .size(px(20.))
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .rounded(px(5.))
                                                    .hover(|b| b.bg(p.hover))
                                                    .cursor_pointer()
                                                    .child(icon(glyph, 13., tint))
                                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                                        shell.cycle_todo_step(si, cx);
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_color(if step.status == PlanStepStatus::InProgress {
                                                        p.fg
                                                    } else if step.status == PlanStepStatus::Done {
                                                        p.muted
                                                    } else {
                                                        p.subtle
                                                    })
                                                    .child(step.title.clone()),
                                            )
                                            .when_some(step.note.clone(), |row, note| {
                                                row.child(
                                                    div()
                                                        .max_w(px(160.))
                                                        .truncate()
                                                        .text_size(px(11.))
                                                        .text_color(p.subtle)
                                                        .child(note),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(("plan-step-del", si))
                                                    .size(px(18.))
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .rounded(px(4.))
                                                    .opacity(0.)
                                                    .group_hover(row_group, |b| b.opacity(1.))
                                                    .hover(|b| b.bg(p.hover))
                                                    .cursor_pointer()
                                                    .child(icon("x", 11., p.subtle))
                                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                                        shell.remove_todo_step(si, cx);
                                                    })),
                                            )
                                    }))
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .h(px(26.))
                                            .px(px(6.))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .rounded(px(6.))
                                            .bg(p.surface)
                                            .border_1()
                                            .border_color(p.hairline)
                                            .child(div().flex_1().min_w_0().child(session.todo_input.clone()))
                                            .child(
                                                div()
                                                    .id("plan-step-add")
                                                    .size(px(20.))
                                                    .flex_none()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .rounded(px(5.))
                                                    .hover(|b| b.bg(p.hover))
                                                    .cursor_pointer()
                                                    .child(icon("plus", 12., p.muted))
                                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                                        shell.add_todo_step(todo_sid, cx);
                                                    })),
                                            ),
                                    ),
                            )
                        }),
                );
            }
        }
        let len = session.permissions.len();
        if let Some(approval) = session.permissions.get(session.pager.page(len)) {
            dock = dock.child(self.approval_card(approval, session.pager.label(len), cx));
        } else if let Some(pending) = &session.pending_setting_approval {
            let prop = &pending.proposal;
            dock = dock.child(
                div()
                    .id("dock-setting-approval")
                    .w_full()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(radius::CARD))
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("settings", 15., p.fg))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(text::UI))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg)
                                    .child(format!("Approve setting change: {}", prop.key)),
                            ),
                    )
                    .child(
                        div()
                            .p(px(8.))
                            .rounded(px(6.))
                            .bg(p.surface)
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(prop.summary.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(6.))
                            .child(
                                div()
                                    .id("setting-deny")
                                    .h(px(28.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(radius::CHIP))
                                    .text_size(px(text::SMALL))
                                    .text_color(p.danger)
                                    .hover(|b| b.bg(p.hover))
                                    .cursor_pointer()
                                    .child("Deny")
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.answer_pending_setting(active_idx, false, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("setting-approve")
                                    .h(px(28.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(radius::CHIP))
                                    .bg(p.fg)
                                    .text_size(px(text::SMALL))
                                    .text_color(p.surface)
                                    .hover(|b| b.opacity(0.88))
                                    .cursor_pointer()
                                    .child("Approve")
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        shell.answer_pending_setting(active_idx, true, cx);
                                    })),
                            ),
                    ),
            );
        } else if let Some(ask) = &session.pending_ask {
            let sid = session.id;
            dock = dock.child(
                div()
                    .id("dock-ask-user")
                    .w_full()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(radius::CARD))
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(icon("message-square", 15., p.fg))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(text::UI))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.fg)
                                    .child(ask.question.clone()),
                            ),
                    )
                    .when(!ask.options.is_empty(), |card| {
                        card.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .children(ask.options.iter().enumerate().map(|(oi, opt)| {
                                    let chosen = opt.clone();
                                    div()
                                        .id(("ask-option", oi))
                                        .h(px(28.))
                                        .px(px(10.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(radius::CHIP))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_size(px(text::SMALL))
                                        .text_color(p.fg)
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .child(opt.clone())
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.answer_pending_ask(active_idx, Ok(chosen.clone()), cx);
                                        }))
                                })),
                        )
                    })
                    .when(ask.allow_free_text, |card| {
                        card.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(10.))
                                        .py(px(6.))
                                        .rounded(px(radius::CHIP))
                                        .bg(p.surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .child(ask.input.clone()),
                                )
                                .child(
                                    div()
                                        .id("ask-send")
                                        .h(px(30.))
                                        .px(px(12.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(radius::CHIP))
                                        .bg(p.fg)
                                        .text_size(px(text::SMALL))
                                        .text_color(p.surface)
                                        .hover(|b| b.opacity(0.88))
                                        .cursor_pointer()
                                        .child("Send")
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.submit_pending_ask_text(sid, cx);
                                        })),
                                ),
                        )
                    }),
            );
        }
        if let Some((applied, _)) = self
            .setting_toast
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(10))
        {
            dock = dock.child(
                div()
                    .id("setting-undo-toast")
                    .w_full()
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(text::SMALL))
                    .child(icon("check", 13., p.fg))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(p.fg)
                            .child(format!("Setting updated · {}", applied.key)),
                    )
                    .child(
                        div()
                            .id("setting-undo-btn")
                            .h(px(22.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(6.))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_size(px(11.5))
                            .text_color(p.fg)
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon("undo", 11., p.muted))
                            .child("Undo")
                            .on_click(cx.listener(|shell, _, _, cx| shell.undo_setting(cx))),
                    )
                    .child(
                        div()
                            .id("setting-undo-x")
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon("x", 11., p.subtle))
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.setting_toast = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        if busy {
            let turn = session.conversation.turns.last();
            let tools = turn.map_or(0, |turn| turn.steps.iter().filter(|step| matches!(step, Step::Tool(_))).count());
            let elapsed = session
                .run_state
                .elapsed_ms(clock::now_ms())
                .map(|ms| ms / 1000)
                .unwrap_or(0);
            let state = if session.run_state.is_stopping() {
                "Stopping…".to_owned()
            } else if len > 0 {
                if len == 1 { "Waiting for your approval".to_owned() } else { format!("{len} approvals waiting") }
            } else if session.pending_ask.is_some() {
                "Waiting for your answer".to_owned()
            } else if session.pending_setting_approval.is_some() {
                "Waiting for setting approval".to_owned()
            } else {
                capitalize(session.run_state.activity_label())
            };
            let mut facts = vec![format_elapsed(elapsed)];
            if tools > 0 {
                facts.push(format!("{tools} tool {}", if tools == 1 { "call" } else { "calls" }));
            }
            dock = dock.child(
                div()
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(live_dot(p, 6.))
                    .child(div().text_color(p.muted).child(state))
                    .children(facts.into_iter().map(|fact| div().flex().gap(px(8.)).child("·").child(fact))),
            );
        }
        Some(dock)
    }

    /// A pending `session/request_permission` as a tool card (src/approval.rs): the tool's icon,
    /// what it wants to do in plain words, the command or files themselves, and the answers.
    fn approval_card(&self, approval: &Approval, pager: Option<String>, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let stopping = self.session().conversation.stopping;
        let body: Option<AnyElement> = match &approval.body {
            approval::Body::Code { code, language, cwd } => {
                let lines: Vec<&str> = code.lines().collect();
                let hidden = lines.len().saturating_sub(APPROVAL_CODE_LINES);
                let python = *language == "python";
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .rounded(px(radius::ROW))
                        .bg(p.strip)
                        .border_1()
                        .border_color(p.hairline)
                        .overflow_hidden()
                        .child(
                            div()
                                .h(px(28.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .border_b_1()
                                .border_color(p.hairline)
                                .text_size(px(11.5))
                                .text_color(p.subtle)
                                .child(icon(if python { "code" } else { "terminal" }, 12., p.subtle))
                                .child(if python { "Python" } else { "Shell" })
                                .when_some(cwd.clone(), |head, cwd| {
                                    head.child(div().flex_1())
                                        .child(icon("folder", 12., p.subtle))
                                        .child(div().max_w(px(260.)).truncate().child(cwd))
                                }),
                        )
                        .child(
                            div()
                                .px(px(10.))
                                .py(px(8.))
                                .flex()
                                .flex_col()
                                .font_family(theme::MONO)
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(p.fg)
                                .children(lines.iter().take(APPROVAL_CODE_LINES).enumerate().map(|(i, line)| {
                                    let prompt = !python && i == 0;
                                    div()
                                        .flex()
                                        .when(prompt, |row| row.child(div().text_color(p.subtle).child("$ ")))
                                        .child(div().min_w_0().truncate().child((*line).to_owned()))
                                }))
                                .when(hidden > 0, |code| {
                                    code.child(div().text_color(p.subtle).child(format!("… {hidden} more lines")))
                                }),
                        )
                        .into_any_element(),
                )
            }
            approval::Body::Files(files) => Some(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(files.iter().map(|file| {
                        div()
                            .h(px(28.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(radius::CHIP))
                            .bg(p.card)
                            .text_size(px(text::SMALL))
                            .child(icon(file_glyph(file.name()), 13., p.muted))
                            .child(div().text_color(p.fg).child(file.name().to_owned()))
                            .when_some(file.folder().map(str::to_owned), |chip, folder| {
                                chip.child(div().max_w(px(160.)).truncate().text_color(p.subtle).child(folder))
                            })
                            .when_some(file.added.filter(|n| *n > 0), |chip, n| chip.child(div().text_color(p.add).child(format!("+{n}"))))
                            .when_some(file.removed.filter(|n| *n > 0), |chip, n| chip.child(div().text_color(p.del).child(format!("−{n}"))))
                    }))
                    .into_any_element(),
            ),
            approval::Body::Line(line) => Some(
                div()
                    .h(px(30.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .bg(p.strip)
                    .text_size(px(text::SMALL))
                    .child(icon(approval.kind.icon(), 13., p.subtle))
                    .child(div().min_w_0().truncate().text_color(p.fg).child(line.clone()))
                    .into_any_element(),
            ),
            approval::Body::Fields(rows) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(radius::ROW))
                    .bg(p.strip)
                    .text_size(px(text::SMALL))
                    .children(rows.iter().map(|(name, value)| {
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(div().w(px(110.)).flex_none().truncate().text_color(p.subtle).child(name.clone()))
                            .child(div().flex_1().min_w_0().truncate().text_color(p.fg).child(value.clone()))
                    }))
                    .into_any_element(),
            ),
            approval::Body::Nothing => None,
        };
        let buttons = approval.buttons();
        let request = approval.id.clone();
        div()
            .id(ElementId::Name(format!("approval-{}", approval.id).into()))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(radius::CARD))
            .bg(p.raised)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(28.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(p.card)
                            .child(icon(approval.kind.icon(), 15., p.fg)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(approval.title.clone()))
                            .child(
                                div()
                                    .text_size(px(text::FOOTNOTE))
                                    .text_color(p.subtle)
                                    .child(match &approval.detail {
                                        Some(tool) => format!("Prime Agent asks to use {tool}"),
                                        None => "Prime Agent asks before it goes on".to_owned(),
                                    }),
                            ),
                    )
                    .when_some(pager, |head, label| {
                        head.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.muted)
                                .child(
                                    div()
                                        .id("approval-previous")
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .child(icon("chevron-left", 13., p.muted))
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            let session = &mut shell.sessions[shell.active];
                                            let len = session.permissions.len();
                                            session.pager.previous(len);
                                            cx.notify();
                                        })),
                                )
                                .child(div().px(px(4.)).child(label))
                                .child(
                                    div()
                                        .id("approval-next")
                                        .size(px(22.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .child(icon("chevron-right", 13., p.muted))
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            let session = &mut shell.sessions[shell.active];
                                            let len = session.permissions.len();
                                            session.pager.next(len);
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
            .children(body)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1())
                    .children(buttons.into_iter().enumerate().map(|(i, button)| {
                        let request = request.clone();
                        let option = button.option.clone();
                        div()
                            .id(ElementId::Name(format!("approval-button-{i}").into()))
                            .h(px(30.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(radius::CHIP))
                            .text_size(px(text::UI))
                            .map(|b| match button.tone {
                                approval::Tone::Primary => b.bg(p.fg).text_color(p.surface).hover(|b| b.opacity(0.88)),
                                approval::Tone::Plain => b.bg(p.card).text_color(p.fg).hover(|b| b.bg(p.hover)),
                                approval::Tone::Deny => b.text_color(p.danger).hover(|b| b.bg(p.hover)),
                            })
                            .when(!stopping, |b| b.cursor_pointer())
                            .child(button.label)
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.respond_to_permission(request.clone(), Some(option.clone()), cx)
                            }))
                    })),
            )
    }

    fn empty_state(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let workspace = &self.session().history.workspace;
        let folder = folder_name(workspace);
        let has_changes = self.session().git_change_count.is_some_and(|n| n > 0);
        let indexed_names = match self.indexes.get(workspace) {
            Some(IndexState::Ready(idx, _)) => Some(&idx.entries),
            Some(IndexState::Loading(Some(idx))) => Some(&idx.entries),
            _ => None,
        };
        let has_file = |name: &str| {
            indexed_names.is_some_and(|entries| entries.iter().any(|e| e.rel.eq_ignore_ascii_case(name)))
        };
        let first_prompt = if has_changes {
            ("git-compare", "Review uncommitted changes in this workspace")
        } else if has_file("Cargo.toml") {
            ("list-checks", "Run cargo check and explain the crate architecture")
        } else if has_file("package.json") {
            ("search", "Trace entry points, scripts, and dependencies here")
        } else {
            ("search", "Explain how this codebase is organised")
        };
        let suggestions = [
            first_prompt,
            ("circle-alert", "Find a bug and propose a minimal fix"),
            ("code", "Write tests for the recent changes"),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN - 48.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        // The Prime Agent butterfly in flight, centred over the centred welcome
                        // line (its box has the same room for the bob and tilt on every side,
                        // so centring the box centres the mark).
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .mb(px(10.))
                            .child(splash::butterfly(
                                72.,
                                if motion::reduced() { Pose::REST } else { self.flight.pose() },
                                p.fg,
                            ))
                            .child(
                                div()
                                    .w_full()
                                    .px(px(4.))
                                    .text_center()
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("What should we build in {folder}?")),
                            ),
                    )
                    .child(self.composer(window, cx))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .px(px(4.))
                            .child(chip(p, "folder", folder.clone()))
                            .child(chip(p, "cpu", "Local".into())),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .flex()
                            .flex_col()
                            .children(suggestions.into_iter().enumerate().map(|(i, (glyph, label))| {
                                div()
                                    .id(("suggestion", i))
                                    .h(px(40.))
                                    .px(px(12.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .rounded(px(radius::ROW))
                                    .text_size(px(text::UI))
                                    .text_color(p.muted)
                                    .hover(|row| row.bg(p.hover).text_color(p.fg))
                                    .cursor_pointer()
                                    .child(icon(glyph, 16., p.subtle))
                                    .child(label)
                                    .on_click(cx.listener(move |shell, _, window, cx| {
                                        let draft = shell.draft().clone();
                                        draft.update(cx, |input, cx| input.set_text(label, cx));
                                        let handle = draft.read(cx).focus_handle().clone();
                                        window.focus(&handle, cx);
                                    }))
                            })),
                    ),
            )
    }

    /// Wraps a handler so it reaches this shell through a weak handle. Unlike `cx.listener` it
    /// needs no `Context`, so rows the transcript list renders outside `Shell::render` use it.
    fn on<E: ?Sized + 'static>(
        &self,
        f: impl Fn(&mut Shell, &E, &mut Window, &mut Context<Shell>) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let weak = self.weak.clone();
        move |event, window, cx| {
            let _ = weak.update(cx, |shell, cx| f(shell, event, window, cx));
        }
    }

    /// Height of turn `turn` changed outside the stream (a toggle): let the list measure it again.
    fn remeasure(&self, turn: usize) {
        self.session().list.remeasure_items(turn..turn + 1);
    }

    fn render_steps(
        &self,
        key: &str,
        id_prefix: &str,
        turn_index: usize,
        steps: &[Step],
        live: bool,
        code_actions: &markdown::CodeBlockActions,
        mut out_answer: Option<&mut String>,
    ) -> Vec<AnyElement> {
        let p = self.palette;
        let mut out = Vec::new();
        for part in groups(steps) {
            match part {
                Ok(index) => {
                    if let Step::Text(text) = &steps[index] {
                        if let Some(buf) = out_answer.as_deref_mut() {
                            buf.push_str(&text.text);
                            buf.push('\n');
                        }
                        out.push(
                            markdown::answer_with_actions(
                                p,
                                &format!("{id_prefix}-{key}-{turn_index}-{index}"),
                                &text.doc,
                                Some(code_actions),
                            )
                            .into_any_element(),
                        );
                    }
                }
                Err(group) => {
                    let lookup_key = if id_prefix == "md" {
                        ExpansionState::group_key(turn_index, group.range.start)
                    } else {
                        format!("{turn_index}:{id_prefix}:{}", group.range.start)
                    };
                    let explicit = self
                        .session()
                        .group_overrides
                        .get(&lookup_key)
                        .copied();
                    let slice = &steps[group.range.clone()];
                    let has_failed = slice
                        .iter()
                        .any(|step| matches!(step, Step::Tool(tool) if tool.failed()));
                    // Explicit user overrides persist stably across live → settled transitions.
                    let open = resolve_group_open(explicit, live, slice.len() == 1 || has_failed);
                    let mut trail = div().flex().flex_col().gap(px(2.));
                    if slice.len() > 1 {
                        let k = lookup_key.clone();
                        let next_open = !open;
                        trail = trail.child(
                            div()
                                .id(ElementId::Name(
                                    format!("{id_prefix}-group-{turn_index}-{}", group.range.start)
                                        .into(),
                                ))
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(text::UI))
                                .text_color(p.muted)
                                .hover(|row| row.text_color(p.fg))
                                .cursor_pointer()
                                .child(summary(slice))
                                .child(icon(
                                    if open { "chevron-down" } else { "chevron-right" },
                                    14.,
                                    p.subtle,
                                ))
                                .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                    let active = shell.active;
                                    shell.sessions[active].list.pause_following_tail();
                                    shell.sessions[active]
                                        .group_overrides
                                        .insert(k.clone(), next_open);
                                    shell.persist_viewport_state(active, None, cx);
                                    shell.remeasure(turn_index);
                                    cx.notify();
                                })),
                        );
                    }
                    if open {
                        let full = self.session().full_groups.contains(&lookup_key);
                        let hidden = if full {
                            0
                        } else {
                            slice.len().saturating_sub(TRAIL_TAIL)
                        };
                        if hidden > 0 {
                            let k = lookup_key.clone();
                            trail = trail.child(
                                div()
                                    .id(ElementId::Name(
                                        format!(
                                            "{id_prefix}-earlier-{turn_index}-{}",
                                            group.range.start
                                        )
                                        .into(),
                                    ))
                                    .h(px(26.))
                                    .pl(px(6.))
                                    .flex()
                                    .items_center()
                                    .text_size(px(text::SMALL))
                                    .text_color(p.subtle)
                                    .hover(|row| row.text_color(p.fg))
                                    .cursor_pointer()
                                    .child(format!(
                                        "Show {hidden} earlier {}",
                                        if hidden == 1 { "step" } else { "steps" }
                                    ))
                                    .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                        let active = shell.active;
                                        shell.sessions[active].list.pause_following_tail();
                                        shell.sessions[active].full_groups.insert(k.clone());
                                        shell.persist_viewport_state(active, None, cx);
                                        shell.remeasure(turn_index);
                                        cx.notify();
                                    })),
                            );
                        }
                        for (offset, step) in slice.iter().enumerate().skip(hidden) {
                            let index = group.range.start + offset;
                            trail = trail.child(self.trail_row(
                                if id_prefix == "prior" { "prior" } else { "md" },
                                turn_index,
                                index,
                                step,
                                live,
                            ));
                        }
                    }
                    out.push(trail.into_any_element());
                }
            }
        }
        out
    }

    /// One turn of the active session: the transcript list's item `turn_index`. Only items in
    /// (or near) the viewport are rendered, so long sessions cost what is on screen.
    fn turn_el(&self, turn_index: usize) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let Some(turn) = session.conversation.turns.get(turn_index) else {
            return div().into_any_element();
        };
        let key = session.history.key.clone();
        let now = clock::now_ms();
        let turns_len = session.conversation.turns.len();
        let live = session.conversation.busy && turn_index + 1 == turns_len;
        let read_only = session.origin == SessionOrigin::LocalOnly;
        let is_replay = session.replay.is_some();
        let editing_this = session.editing_turn == Some(turn_index);
        let feedback_snapshot: HashMap<String, String> = self
            .action_feedback
            .iter()
            .filter(|(_, (_, at))| at.elapsed() < Duration::from_secs(2))
            .map(|(k, (label, _))| (k.clone(), label.clone()))
            .collect();
        let feedback_map = Rc::new(feedback_snapshot);
        let code_actions = {
            let map = Rc::clone(&feedback_map);
            let expanded_codes = session.expanded_code_blocks.clone();
            let code_session_key = key.to_owned();
            let code_session_key_toggle = key.to_owned();
            let weak_copy = self.weak.clone();
            let weak_export = self.weak.clone();
            let weak_fold = self.weak.clone();
            let weak_open = self.weak.clone();
            markdown::CodeBlockActions {
                feedback_label: Rc::new(move |k| map.get(k).cloned()),
                on_copy: Rc::new(move |fb_key, text, cx| {
                    let _ = weak_copy.update(cx, |shell, cx| {
                        shell.copy_with_feedback(fb_key, "Copied", text, cx);
                    });
                }),
                on_export: Rc::new(move |fb_key, lang, text, window, cx| {
                    let _ = weak_export.update(cx, |shell, cx| {
                        let name = crate::export::infer_code_filename(&lang, &text);
                        shell.export_markdown_file(fb_key, name, text, window, cx);
                    });
                }),
                is_code_expanded: Some(Rc::new(move |k| {
                    let rel = relative_code_block_key(turn_index, &code_session_key, k);
                    expanded_codes.contains(&rel)
                })),
                on_toggle_code_fold: Some(Rc::new(move |k, _, cx| {
                    let rel = relative_code_block_key(turn_index, &code_session_key_toggle, &k);
                    let _ = weak_fold.update(cx, |shell, cx| {
                        let active = shell.active;
                        shell.sessions[active].list.pause_following_tail();
                        let set = &mut shell.sessions[active].expanded_code_blocks;
                        if !set.remove(&rel) {
                            set.insert(rel);
                        }
                        shell.persist_viewport_state(active, None, cx);
                        shell.remeasure(turn_index);
                        cx.notify();
                    });
                })),
                on_open_file: Some(Rc::new(move |path, line, _, cx| {
                    let _ = weak_open.update(cx, |shell, cx| {
                        shell.open_file_preview(path, line, cx);
                    });
                })),
            }
        };

        let mut body = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(18.))
            .px(px(24.))
            .pt(px(if turn_index == 0 { 20. } else { 10. }))
            .pb(px(if turn_index + 1 == turns_len { 88. } else { 10. }));

        let user_group: SharedString = format!("user-turn-{turn_index}").into();
        let user_copy_key = format!("user-copy-{key}-{turn_index}");
        let user_copy_fb = self.feedback_label(&user_copy_key).map(str::to_owned);
        let user_prompt_for_copy = turn.prompt.clone();
        let user_prompt_for_reply = turn.prompt.clone();
        let user_edit_pending = session
            .pending_edit_submit
            .as_ref()
            .is_some_and(|(idx, _)| *idx == turn_index);

        let user_bubble = if editing_this {
            div()
                .w(relative_px(0.85))
                .p(px(10.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(radius::CARD))
                .bg(p.raised)
                .border_1()
                .border_color(p.border)
                .child(session.edit_input.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(6.))
                        .child(
                            div()
                                .id(ElementId::Name(format!("edit-cancel-{turn_index}").into()))
                                .h(px(26.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .rounded(px(radius::CHIP))
                                .text_size(px(text::SMALL))
                                .text_color(p.muted)
                                .hover(|b| b.bg(p.hover).text_color(p.fg))
                                .cursor_pointer()
                                .child("Cancel")
                                .on_click(self.on(|shell, _: &ClickEvent, window, cx| {
                                    shell.cancel_edit_turn(window, cx);
                                })),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("edit-submit-{turn_index}").into()))
                                .h(px(26.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .rounded(px(radius::CHIP))
                                .bg(p.fg)
                                .text_size(px(text::SMALL))
                                .text_color(p.surface)
                                .hover(|b| b.opacity(0.88))
                                .cursor_pointer()
                                .child(if live { "Stop & resend" } else { "Save & resend" })
                                .on_click(self.on(move |shell, _: &ClickEvent, window, cx| {
                                    let sid = shell.sessions[shell.active].id;
                                    shell.commit_edit_turn(sid, window, cx);
                                })),
                        ),
                )
        } else {
            div()
                .max_w(relative_px(0.8))
                .px(px(14.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .rounded(px(radius::CARD))
                .bg(p.bubble_user)
                .text_size(px(text::BODY))
                .line_height(px(23.))
                .when_some(turn.reply_to.clone(), |bubble, quoted| {
                    let target_turn = quoted.turn_index;
                    let sender = match quoted.sender {
                        crate::export::ReplySender::User => "You",
                        crate::export::ReplySender::Assistant => "Prime Agent",
                    };
                    bubble.child(
                        div()
                            .id(ElementId::Name(format!("user-quote-{turn_index}").into()))
                            .px(px(8.))
                            .py(px(4.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(6.))
                            .bg(p.surface)
                            .border_l_2()
                            .border_color(p.border)
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                let active = shell.active;
                                let session = &shell.sessions[active];
                                if target_turn < session.conversation.turns.len() {
                                    session.scroll_sync.invalidate();
                                    session.list.set_follow_mode(FollowMode::Tail);
                                    session.list.scroll_to(ListOffset {
                                        item_ix: target_turn,
                                        offset_in_item: px(0.),
                                    });
                                    shell.flush_viewport_anchor_now(active, cx);
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.fg)
                                            .child(sender),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(text::FOOTNOTE))
                                            .text_color(p.subtle)
                                            .child(quoted.snippet),
                                    ),
                            ),
                    )
                })
                .children(turn.prompt.lines().map(|line| {
                    div().child(if line.is_empty() {
                        " ".to_owned()
                    } else {
                        line.to_owned()
                    })
                }))
        };

        // User message + hover action bar (Copy, Edit, Reply).
        body = body.child(
            div()
                .id(ElementId::Name(user_group.clone()))
                .group(user_group.clone())
                .flex()
                .flex_col()
                .items_end()
                .gap(px(6.))
                .child(user_bubble)
                .when(!editing_this, |col| {
                    let show_bar = user_copy_fb.is_some() || user_edit_pending;
                    let copy_icon = if user_copy_fb.is_some() { "check" } else { "copy" };
                    let copy_fg = if user_copy_fb.is_some() { p.fg } else { p.subtle };
                    col.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when(!show_bar, |bar| {
                                bar.opacity(0.).group_hover(user_group, |bar| bar.opacity(1.))
                            })
                            .child(
                                div()
                                    .id(ElementId::Name(format!("user-copy-{turn_index}").into()))
                                    .h(px(24.))
                                    .when(user_copy_fb.is_some(), |b| b.px(px(7.)).gap(px(4.)))
                                    .when(user_copy_fb.is_none(), |b| b.w(px(24.)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .text_size(px(text::FOOTNOTE))
                                    .text_color(copy_fg)
                                    .hover(|b| b.bg(p.hover).text_color(p.fg))
                                    .cursor_pointer()
                                    .tooltip(tooltip(p, "Copy prompt"))
                                    .child(icon(copy_icon, 13., copy_fg))
                                    .when_some(user_copy_fb.clone(), |b, fb| b.child(fb))
                                    .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                        shell.copy_with_feedback(
                                            user_copy_key.clone(),
                                            "Copied",
                                            user_prompt_for_copy.clone(),
                                            cx,
                                        );
                                    })),
                            )
                            .when(!read_only && !is_replay, |bar| {
                                bar.child(
                                    div()
                                        .id(ElementId::Name(format!("user-edit-{turn_index}").into()))
                                        .h(px(24.))
                                        .when(user_edit_pending, |b| b.px(px(7.)).gap(px(4.)))
                                        .when(!user_edit_pending, |b| b.w(px(24.)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.subtle)
                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                        .cursor_pointer()
                                        .tooltip(tooltip(p, "Edit prompt"))
                                        .child(icon("pencil", 13., p.subtle))
                                        .when(user_edit_pending, |b| b.child("Editing…"))
                                        .on_click(self.on(move |shell, _: &ClickEvent, window, cx| {
                                            shell.start_edit_turn(turn_index, window, cx);
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id(ElementId::Name(format!("user-reply-{turn_index}").into()))
                                    .size(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .hover(|b| b.bg(p.hover))
                                    .cursor_pointer()
                                    .tooltip(tooltip(p, "Reply"))
                                    .child(icon("message-square", 13., p.subtle))
                                    .on_click(self.on(move |shell, _: &ClickEvent, window, cx| {
                                        shell.quote_reply(
                                            crate::export::ReplySender::User,
                                            turn_index,
                                            &user_prompt_for_reply,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                })
                .when(!turn.attachments.is_empty(), |c| {
                    c.child(
                        div().flex().flex_wrap().justify_end().gap(px(6.)).children(
                            turn.attachments.iter().map(|name| chip(p, "paperclip", name.clone())),
                        ),
                    )
                }),
        );

        // Run header: single authoritative elapsed time from RunState while live, Turn::worked_ms once settled.
        let elapsed = if live {
            session.run_state.elapsed_ms(now)
        } else {
            turn.worked_ms
        };
        if let Some(ms) = elapsed {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pb(px(6.))
                    .border_b_1()
                    .border_color(p.hairline)
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child(if live { "Working" } else { "Worked" })
                    .child(
                        TimerText::new(TimerView {
                            text: clock::format_elapsed(ms),
                            reserve: "00m 00s".into(),
                            paused: !session.permissions.is_empty() && live,
                            settled: !live,
                        })
                        .theme(p.theme)
                        .font_size(text::SMALL),
                    )
                    .when_some(
                        live.then_some(session.conversation.reconnecting).flatten(),
                        |row, (attempt, max_attempts)| {
                            row.child(div().flex_1()).child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(text::FOOTNOTE))
                                            .text_color(p.warning)
                                            .child(icon("refresh-cw", 12., p.warning))
                                            .child(format!("Reconnecting… ({attempt}/{max_attempts})")),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(
                                                format!("turn-reconnect-now-{turn_index}").into(),
                                            ))
                                            .h(px(22.))
                                            .px(px(8.))
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .rounded(px(radius::CHIP))
                                            .bg(p.raised)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_size(px(11.5))
                                            .text_color(p.fg)
                                            .hover(|b| b.bg(p.hover))
                                            .cursor_pointer()
                                            .child("Reconnect now")
                                            .on_click(self.on(move |shell, _, _, cx| {
                                                shell.reconnect_now(shell.active, cx);
                                            })),
                                    ),
                            )
                        },
                    ),
            );
        }

        if turn.edited {
            if !turn.prior_steps.is_empty() {
                body = body.children(self.render_steps(
                    &key,
                    "prior",
                    turn_index,
                    &turn.prior_steps,
                    false,
                    &code_actions,
                    None,
                ));
            }
            body = body.child(
                div()
                    .id(ElementId::Name(format!("prompt-edited-{turn_index}").into()))
                    .py(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().h(px(1.)).bg(p.hairline))
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(radius::CHIP))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.hairline)
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.subtle)
                            .child("Prompt edited"),
                    )
                    .child(div().flex_1().h(px(1.)).bg(p.hairline)),
            );
        }

        let mut answer = String::new();
        body = body.children(self.render_steps(
            &key,
            "md",
            turn_index,
            &turn.steps,
            live,
            &code_actions,
            Some(&mut answer),
        ));
        if live {
            let activity = session.conversation.activity();
            let paint = session.shimmer.paint(clock::now(), text::UI, motion::reduced());
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .child(splash::pulse(splash::pulse_frame(now, motion::reduced()), 14., p.fg))
                    .child(
                        ShimmerText::new(
                            activity,
                            paint,
                            session.shimmer.base_level(clock::now(), motion::reduced()),
                            session.shimmer.warn_level(clock::now()),
                        )
                        .theme(p.theme)
                        .font_size(text::UI),
                    ),
            );
        } else if let Some(outcome) = &turn.outcome {
            if outcome == "Stopped" {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(text::SMALL))
                        .text_color(p.muted)
                        .child(icon("ban", 14., p.subtle))
                        .child(outcome.clone()),
                );
            } else {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(radius::ROW))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(text::SMALL))
                                .text_color(p.danger)
                                .child(icon("circle-alert", 14., p.danger))
                                .child(div().min_w_0().child(outcome.clone())),
                        )
                        .child(retry_button(
                            ElementId::Name(format!("retry-turn-{turn_index}").into()),
                            p,
                            self.on(move |shell, _, window, cx| shell.retry_turn(turn_index, window, cx)),
                        )),
                );
            }
        }
        if !live
            && let Some(cp) = &turn.changes
            && (!cp.files.is_empty() || !cp.skipped.is_empty())
        {
            let file_count = cp.files.len();
            let total_add: u32 = cp.files.iter().map(|f| f.additions).sum();
            let total_del: u32 = cp.files.iter().map(|f| f.deletions).sum();
            let skipped_count = cp.skipped.len();
            let undone = cp.undone;
            let confirm_open = session.confirm_undo_turn == Some(turn_index);
            let conflicts = session
                .undo_conflicts
                .as_ref()
                .filter(|(t, _)| *t == turn_index)
                .map(|(_, files)| files.clone());
            let mut summary_text = if file_count == 0 {
                format!("{skipped_count} large file skipped (>10 MB)")
            } else {
                format!(
                    "Edited {file_count} {}",
                    if file_count == 1 { "file" } else { "files" }
                )
            };
            if file_count > 0 && skipped_count > 0 {
                summary_text.push_str(&format!(" · {skipped_count} skipped (>10 MB)"));
            }
            let mut cp_col = div().flex().flex_col().gap(px(6.)).child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .bg(p.strip)
                    .border_1()
                    .border_color(p.hairline)
                    .text_size(px(text::SMALL))
                    .child(icon("git-compare", 13., p.muted))
                    .child(div().text_color(if undone { p.subtle } else { p.fg }).child(summary_text))
                    .when(total_add > 0, |row| {
                        row.child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(p.add).child(format!("+{total_add}")))
                    })
                    .when(total_del > 0, |row| {
                        row.child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(p.del).child(format!("-{total_del}")))
                    })
                    .when(undone, |row| {
                        row.child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child("· Undone"))
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(ElementId::Name(format!("turn-cp-review-{turn_index}").into()))
                            .h(px(22.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.muted)
                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                            .cursor_pointer()
                            .child("Review")
                            .on_click(self.on(move |shell, _, _, cx| {
                                shell.open_turn_review(turn_index, cx);
                            })),
                    )
                    .when(!read_only && !is_replay && !cp.files.is_empty(), |row| {
                        row.child(
                            div()
                                .id(ElementId::Name(format!("turn-cp-undo-{turn_index}").into()))
                                .h(px(22.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .rounded(px(6.))
                                .bg(p.raised)
                                .border_1()
                                .border_color(p.border)
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.fg)
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .child(icon("undo", 11., p.muted))
                                .child(if undone { "Redo" } else { "Undo" })
                                .on_click(self.on(move |shell, _, _, cx| {
                                    if undone {
                                        shell.redo_turn(turn_index, cx);
                                    } else {
                                        let s = &mut shell.sessions[shell.active];
                                        s.list.pause_following_tail();
                                        s.confirm_undo_turn = if s.confirm_undo_turn == Some(turn_index) {
                                            None
                                        } else {
                                            Some(turn_index)
                                        };
                                        s.undo_conflicts = None;
                                        shell.remeasure(turn_index);
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            );
            if confirm_open && !undone {
                let shown_files: Vec<String> = cp.files.iter().take(5).map(|f| f.path.clone()).collect();
                let extra = cp.files.len().saturating_sub(shown_files.len());
                cp_col = cp_col.child(
                    div()
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .rounded(px(radius::ROW))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.fg)
                                .child(format!(
                                    "Restore {} {} to pre-turn state?",
                                    cp.files.len(),
                                    if cp.files.len() == 1 { "file" } else { "files" }
                                )),
                        )
                        .children(shown_files.into_iter().map(|path| {
                            div()
                                .font_family(theme::MONO)
                                .text_size(px(11.5))
                                .text_color(p.muted)
                                .truncate()
                                .child(path)
                        }))
                        .when(extra > 0, |box_div| {
                            box_div.child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(format!("… and {extra} more")))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("turn-undo-cancel-{turn_index}").into()))
                                        .h(px(24.))
                                        .px(px(10.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(radius::CHIP))
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.muted)
                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                        .cursor_pointer()
                                        .child("Cancel")
                                        .on_click(self.on(move |shell, _, _, cx| {
                                            shell.sessions[shell.active].confirm_undo_turn = None;
                                            shell.remeasure(turn_index);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("turn-undo-confirm-{turn_index}").into()))
                                        .h(px(24.))
                                        .px(px(10.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(radius::CHIP))
                                        .bg(p.fg)
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.surface)
                                        .hover(|b| b.opacity(0.88))
                                        .cursor_pointer()
                                        .child(format!("Undo {}", cp.files.len()))
                                        .on_click(self.on(move |shell, _, _, cx| {
                                            shell.undo_turn(turn_index, cx);
                                        })),
                                ),
                        ),
                );
            }
            if let Some(conflict_files) = conflicts {
                cp_col = cp_col.child(
                    div()
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .rounded(px(radius::ROW))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.warning)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(icon("circle-alert", 13., p.warning))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.warning)
                                        .child("Undo blocked: these files changed after the turn:"),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("turn-undo-conflict-x-{turn_index}").into()))
                                        .size(px(18.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .child(icon("x", 11., p.subtle))
                                        .on_click(self.on(move |shell, _, _, cx| {
                                            shell.sessions[shell.active].undo_conflicts = None;
                                            shell.remeasure(turn_index);
                                            cx.notify();
                                        })),
                                ),
                        )
                        .children(conflict_files.into_iter().map(|path| {
                            div()
                                .font_family(theme::MONO)
                                .text_size(px(11.5))
                                .text_color(p.fg)
                                .truncate()
                                .child(path)
                        })),
                );
            }
            body = body.child(cp_col);
        }
        if !live && !answer.is_empty() {
            let trimmed = answer.trim_end().to_owned();
            let copy_key = format!("ans-copy-{key}-{turn_index}");
            let md_key = format!("ans-md-{key}-{turn_index}");
            let export_key = format!("ans-export-{key}-{turn_index}");
            let copy_fb = self.feedback_label(&copy_key).map(str::to_owned);
            let menu_fb = self
                .feedback_label(&export_key)
                .or_else(|| self.feedback_label(&md_key))
                .map(str::to_owned);
            let copy_text = trimmed.clone();
            let copy_md = trimmed.clone();
            let reply_text = trimmed.clone();
            let export_text = format!("# {}\n\n{}\n", turn.prompt.trim(), trimmed);
            let export_name = crate::export::infer_response_filename(&turn.prompt);
            let more_open = self.open_turn_menu == Some(turn_index);
            let cp_info = turn
                .changes
                .as_ref()
                .filter(|c| !c.files.is_empty())
                .map(|c| c.undone);

            let menu_item = |id_name: String, glyph: &'static str, label: &'static str| {
                div()
                    .id(ElementId::Name(id_name.into()))
                    .h(px(30.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .text_size(px(text::SMALL))
                    .text_color(p.fg)
                    .hover(|b| b.bg(p.hover))
                    .cursor_pointer()
                    .child(icon(glyph, 14., p.muted))
                    .child(label)
            };

            let overflow = div()
                .relative()
                .child(
                    div()
                        .id(ElementId::Name(format!("ans-more-{turn_index}").into()))
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .when(more_open, |b| b.bg(p.hover))
                        .hover(|b| b.bg(p.hover))
                        .cursor_pointer()
                        .tooltip(tooltip(p, "More actions"))
                        .child(icon("ellipsis", 14., if more_open { p.fg } else { p.subtle }))
                        .on_click(self.on(move |shell, _, _, cx| {
                            if shell.open_turn_menu == Some(turn_index) {
                                shell.open_turn_menu = None;
                            } else if shell
                                .turn_menu_closed
                                .as_ref()
                                .is_some_and(|(t, at)| *t == turn_index && at.elapsed() < Duration::from_millis(250))
                            {
                                shell.turn_menu_closed = None;
                            } else {
                                shell.open_turn_menu = Some(turn_index);
                            }
                            cx.notify();
                        })),
                )
                .when(more_open, |wrap| {
                    wrap.child(
                        div().absolute().top(px(28.)).left_0().child(
                            deferred(
                                anchored()
                                    .anchor(gpui::Anchor::TopLeft)
                                    .snap_to_window_with_margin(px(glass::MARGIN))
                                    .child(
                                        glass::surface(p, radius::MENU)
                                            .id(ElementId::Name(format!("ans-menu-{turn_index}").into()))
                                            .occlude()
                                            .w(px(196.))
                                            .p(px(4.))
                                            .flex()
                                            .flex_col()
                                            .on_mouse_down_out(self.on(move |shell, _, _, cx| {
                                                if shell.open_turn_menu == Some(turn_index) {
                                                    shell.turn_menu_closed = Some((turn_index, Instant::now()));
                                                    shell.open_turn_menu = None;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                menu_item(
                                                    format!("copy-md-{turn_index}"),
                                                    "file-text",
                                                    "Copy as Markdown",
                                                )
                                                .on_click(self.on(move |shell, _, _, cx| {
                                                    shell.open_turn_menu = None;
                                                    shell.copy_with_feedback(
                                                        md_key.clone(),
                                                        "Copied",
                                                        copy_md.clone(),
                                                        cx,
                                                    );
                                                })),
                                            )
                                            .child(
                                                menu_item(
                                                    format!("export-md-{turn_index}"),
                                                    "download",
                                                    "Export as .md",
                                                )
                                                .on_click(self.on(move |shell, _, window, cx| {
                                                    shell.open_turn_menu = None;
                                                    shell.export_markdown_file(
                                                        export_key.clone(),
                                                        export_name.clone(),
                                                        export_text.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                })),
                                            )
                                            .when_some(cp_info, |menu, undone| {
                                                menu.child(div().my(px(4.)).h(px(1.)).bg(p.hairline))
                                                    .child(
                                                        menu_item(
                                                            format!("ans-review-{turn_index}"),
                                                            "git-compare",
                                                            "Review file changes",
                                                        )
                                                        .on_click(self.on(move |shell, _, _, cx| {
                                                            shell.open_turn_menu = None;
                                                            shell.open_turn_review(turn_index, cx);
                                                        })),
                                                    )
                                                    .when(!read_only && !is_replay, |m| {
                                                        m.child(
                                                            menu_item(
                                                                format!("ans-cp-undo-{turn_index}"),
                                                                "undo",
                                                                if undone {
                                                                    "Redo file changes"
                                                                } else {
                                                                    "Undo file changes"
                                                                },
                                                            )
                                                            .on_click(self.on(move |shell, _, _, cx| {
                                                                shell.open_turn_menu = None;
                                                                if undone {
                                                                    shell.redo_turn(turn_index, cx);
                                                                } else {
                                                                    let s = &mut shell.sessions[shell.active];
                                                                    s.confirm_undo_turn = Some(turn_index);
                                                                    s.undo_conflicts = None;
                                                                    shell.remeasure(turn_index);
                                                                    cx.notify();
                                                                }
                                                            })),
                                                        )
                                                    })
                                            }),
                                    ),
                            )
                            .with_priority(1),
                        ),
                    )
                });

            let copy_fg = if copy_fb.is_some() { p.fg } else { p.subtle };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .id(ElementId::Name(format!("copy-{turn_index}").into()))
                            .h(px(26.))
                            .when(copy_fb.is_some(), |b| b.px(px(8.)).gap(px(4.)))
                            .when(copy_fb.is_none(), |b| b.w(px(26.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .text_size(px(text::FOOTNOTE))
                            .text_color(copy_fg)
                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                            .cursor_pointer()
                            .tooltip(tooltip(p, "Copy answer"))
                            .child(icon(
                                if copy_fb.is_some() { "check" } else { "copy" },
                                14.,
                                copy_fg,
                            ))
                            .when_some(copy_fb, |b, fb| b.child(fb))
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                shell.copy_with_feedback(
                                    copy_key.clone(),
                                    "Copied",
                                    copy_text.clone(),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("reply-{turn_index}").into()))
                            .size(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .tooltip(tooltip(p, "Reply"))
                            .child(icon("message-square", 14., p.subtle))
                            .on_click(self.on(move |shell, _: &ClickEvent, window, cx| {
                                shell.quote_reply(
                                    crate::export::ReplySender::Assistant,
                                    turn_index,
                                    &reply_text,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .when(!read_only && !is_replay, |row| {
                        row.child(
                            div()
                                .id(ElementId::Name(format!("ans-retry-{turn_index}").into()))
                                .size(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .tooltip(tooltip(p, "Retry"))
                                .child(icon("rotate-ccw", 14., p.subtle))
                                .on_click(self.on(move |shell, _: &ClickEvent, window, cx| {
                                    shell.retry_turn(turn_index, window, cx);
                                })),
                        )
                    })
                    .child(overflow)
                    .when_some(menu_fb, |row, fb| {
                        row.child(
                            div()
                                .px(px(6.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.fg)
                                .child(icon("check", 12., p.fg))
                                .child(fb),
                        )
                    }),
            );
        }
        div().w_full().flex().justify_center().child(body).into_any_element()
    }

    fn trail_row(&self, id_prefix: &'static str, turn: usize, index: usize, step: &Step, live: bool) -> AnyElement {
        let p = self.palette;
        let is_prior = id_prefix == "prior";
        match step {
            Step::Thought(thought) => {
                let pres = thought_row_presentation(thought, live);
                let expandable = pres.expandable;
                let expanded_markdown = pres.expanded_markdown;
                let label = pres.label;
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id_prefix}-thought-{turn}-{index}").into()))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(text::UI))
                            .text_color(p.muted)
                            .when(expandable, |row| row.hover(|r| r.text_color(p.fg)).cursor_pointer())
                            .child(icon("brain", 15., p.subtle))
                            .child(label)
                            .when(expandable, |row| {
                                row.child(icon(if thought.expanded { "chevron-down" } else { "chevron-right" }, 13., p.subtle))
                                    .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                        let active = shell.active;
                                        let mut changed = false;
                                        let session = &mut shell.sessions[active];
                                        session.list.pause_following_tail();
                                        if let Some(t_obj) = session.conversation.turns.get_mut(turn) {
                                            let list = if is_prior { &mut t_obj.prior_steps } else { &mut t_obj.steps };
                                            if let Some(Step::Thought(t)) = list.get_mut(index)
                                                && thought_row_presentation(t, live).expandable
                                            {
                                                t.expanded = !t.expanded;
                                                changed = true;
                                            }
                                        }
                                        if changed {
                                            shell.save_session(active, cx);
                                        }
                                        shell.remeasure(turn);
                                        cx.notify();
                                    }))
                            }),
                    )
                    .when_some(expanded_markdown, |c, md| {
                        c.child(
                            div()
                                .ml(px(7.))
                                .pl(px(15.))
                                .py(px(4.))
                                .border_l_1()
                                .border_color(p.border)
                                .min_w_0()
                                .overflow_hidden()
                                .child(markdown::thought_markdown(
                                    &format!("{id_prefix}-th-{turn}-{index}"),
                                    &md,
                                    p,
                                )),
                        )
                    })
                    .into_any_element()
            }
            Step::Tool(tool) => {
                let expanded = tool.expanded;
                let failed = tool.failed();
                let has_more_output = !tool.output.is_empty()
                    && (tool.output.lines().count() > 1 || tool.output.chars().count() > 180);
                // The call a subagent's "Show in transcript" jumped to.
                let focused = !is_prior
                    && self.focused_tool.as_ref().is_some_and(|(key, t, id)| {
                        *t == turn && *id == tool.id && *key == self.session().history.key
                    });
                let key_id = format!("{}-{turn}-{index}", self.session().history.key);
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id_prefix}-tool-{turn}-{index}").into()))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .pr(px(8.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if focused { p.border } else { gpui::transparent_black() })
                            .when(focused || expanded, |row| row.bg(p.raised))
                            .hover(|row| row.bg(p.hover))
                            .cursor_pointer()
                            .child(
                                div()
                                    .h(px(32.))
                                    .pl(px(8.))
                                    .flex()
                                    .items_center()
                                    .child(icon(tool_icon(&tool.kind), 15., p.subtle)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(
                                        ToolCallRowEl::new(kit_call(tool), clock::now())
                                            .theme(p.theme)
                                            .hide_kind_dot(true),
                                    ),
                            )
                            .child(icon(
                                if expanded { "chevron-down" } else { "chevron-right" },
                                13.,
                                p.subtle,
                            ))
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                shell.toggle_tool_expanded(is_prior, turn, index, cx);
                            })),
                    )
                    .when(failed && !live, |c| {
                        c.child(
                            div()
                                .ml(px(55.))
                                .mt(px(4.))
                                .mb(px(2.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(retry_button(
                                    ElementId::Name(format!("{id_prefix}-retry-tool-{turn}-{index}").into()),
                                    p,
                                    self.on(move |shell, _, window, cx| shell.retry_turn(turn, window, cx)),
                                ))
                                .when(has_more_output, |row| {
                                    row.child(
                                        div()
                                            .id(ElementId::Name(format!("{id_prefix}-tool-details-{turn}-{index}").into()))
                                            .h(px(24.))
                                            .px(px(8.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(radius::CHIP))
                                            .text_size(px(text::FOOTNOTE))
                                            .text_color(p.muted)
                                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                                            .cursor_pointer()
                                            .child(if expanded { "Hide details" } else { "Show details" })
                                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                                shell.toggle_tool_expanded(is_prior, turn, index, cx);
                                            })),
                                    )
                                }),
                        )
                    })
                    .when(expanded, |c| {
                        let cmd_text = tool
                            .command
                            .clone()
                            .or_else(|| tool.code.clone())
                            .or_else(|| tool.target.clone())
                            .unwrap_or_else(|| tool.title.clone());
                        let out_text = if tool.output.trim().is_empty() {
                            if live && tool.live() {
                                "Running…".to_owned()
                            } else {
                                "No output captured.".to_owned()
                            }
                        } else {
                            tool.output.clone()
                        };
                        let cmd_copy = cmd_text.clone();
                        let out_copy = tool.output.clone();
                        let cmd_fb_key = format!("tool-cmd-{id_prefix}-{key_id}");
                        let out_fb_key = format!("tool-out-{id_prefix}-{key_id}");
                        let full_key = format!("{turn}:{id_prefix}:{index}");
                        let show_all = self.session().expanded_full_tools.contains(&full_key);
                        let cmd_fb = self.feedback_label(&cmd_fb_key).map(str::to_owned);
                        let out_fb = self.feedback_label(&out_fb_key).map(str::to_owned);
                        let is_code_cmd = tool.code.is_some();
                        let cmd_lines: Vec<&str> = cmd_text.lines().collect();
                        let cmd_limit = if show_all { cmd_lines.len() } else { TOOL_CMD_INLINE_LINES };
                        let out_lines: Vec<&str> = out_text.lines().collect();
                        let out_limit = if show_all { out_lines.len() } else { TOOL_OUT_INLINE_LINES };
                        let has_trunc = cmd_lines.len() > TOOL_CMD_INLINE_LINES
                            || out_lines.len() > TOOL_OUT_INLINE_LINES;
                        let stderr_lines: Vec<&str> = tool.stderr.lines().collect();
                        let total_lines = cmd_lines.len().max(out_lines.len());
                        c.child(
                            div()
                                .id(ElementId::Name(format!("{id_prefix}-tool-drawer-{turn}-{index}").into()))
                                .flex_none()
                                .min_w_0()
                                .overflow_hidden()
                                .ml(px(28.))
                                .my(px(4.))
                                .p(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .rounded(px(radius::ROW))
                                .bg(p.strip)
                                .border_1()
                                .border_color(p.hairline)
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.))
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.subtle)
                                                        .child("Command")
                                                        .when_some(tool.exit_code.filter(|c| *c != 0), |hdr, code| {
                                                            hdr.child(
                                                                div()
                                                                    .px(px(5.))
                                                                    .py(px(1.))
                                                                    .rounded(px(4.))
                                                                    .bg(p.raised)
                                                                    .text_size(px(10.))
                                                                    .text_color(p.danger)
                                                                    .child(format!("Exit {code}")),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id(ElementId::Name(format!("{id_prefix}-cmd-copy-{turn}-{index}").into()))
                                                        .h(px(20.))
                                                        .px(px(6.))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.))
                                                        .rounded(px(5.))
                                                        .text_size(px(11.))
                                                        .text_color(if cmd_fb.is_some() { p.fg } else { p.subtle })
                                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                                        .cursor_pointer()
                                                        .child(icon(if cmd_fb.is_some() { "check" } else { "copy" }, 11., p.subtle))
                                                        .child(cmd_fb.unwrap_or_else(|| "Copy".into()))
                                                        .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                                            shell.copy_with_feedback(
                                                                cmd_fb_key.clone(),
                                                                "Copied",
                                                                cmd_copy.clone(),
                                                                cx,
                                                            );
                                                        })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .p(px(8.))
                                                .rounded(px(6.))
                                                .bg(p.surface)
                                                .font_family(theme::MONO)
                                                .text_size(px(12.))
                                                .line_height(px(17.))
                                                .text_color(p.fg)
                                                .children(cmd_lines.into_iter().take(cmd_limit).map(|l| {
                                                    let clean = syntax::strip_ansi(l);
                                                    let styled = if is_code_cmd {
                                                        syntax::highlight_code("python", &clean, &p.syntax)
                                                    } else {
                                                        syntax::highlight_shell(&clean, &p.syntax)
                                                    };
                                                    div().min_w_0().child(styled)
                                                })),
                                        ),
                                )
                                .when(!tool.locations.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(4.))
                                            .children(tool.locations.iter().enumerate().map(|(li, loc)| {
                                                let open_loc = loc.clone();
                                                div()
                                                    .id(ElementId::Name(format!("{id_prefix}-loc-{turn}-{index}-{li}").into()))
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded(px(5.))
                                                    .bg(p.surface)
                                                    .font_family(theme::MONO)
                                                    .text_size(px(11.))
                                                    .text_color(p.muted)
                                                    .hover(|b| b.bg(p.hover).text_color(p.fg))
                                                    .cursor_pointer()
                                                    .tooltip(tooltip(p, "Open in File Preview"))
                                                    .child(loc.clone())
                                                    .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                                        shell.open_file_preview(open_loc.clone(), None, cx);
                                                    }))
                                            })),
                                    )
                                })
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.subtle)
                                                        .child("Output"),
                                                )
                                                .when(!out_copy.is_empty(), |hdr| {
                                                    hdr.child(
                                                        div()
                                                            .id(ElementId::Name(format!("{id_prefix}-out-copy-{turn}-{index}").into()))
                                                            .h(px(20.))
                                                            .px(px(6.))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(4.))
                                                            .rounded(px(5.))
                                                            .text_size(px(11.))
                                                            .text_color(if out_fb.is_some() { p.fg } else { p.subtle })
                                                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                                                            .cursor_pointer()
                                                            .child(icon(if out_fb.is_some() { "check" } else { "copy" }, 11., p.subtle))
                                                            .child(out_fb.unwrap_or_else(|| "Copy".into()))
                                                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                                                shell.copy_with_feedback(
                                                                    out_fb_key.clone(),
                                                                    "Copied",
                                                                    out_copy.clone(),
                                                                    cx,
                                                                );
                                                            })),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .p(px(8.))
                                                .rounded(px(6.))
                                                .bg(p.surface)
                                                .font_family(theme::MONO)
                                                .text_size(px(12.))
                                                .line_height(px(17.))
                                                .text_color(p.muted)
                                                .children(out_lines.into_iter().take(out_limit).map(|l| {
                                                    let clean = syntax::strip_ansi(l);
                                                    div().min_w_0().child(syntax::highlight_output_line(&clean, false, &p.syntax))
                                                })),
                                        ),
                                )
                                .when(!stderr_lines.is_empty(), |d| {
                                    let err_limit = if show_all { stderr_lines.len() } else { TOOL_OUT_INLINE_LINES };
                                    d.child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(p.danger)
                                                    .child("Stderr"),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .p(px(8.))
                                                    .rounded(px(6.))
                                                    .bg(p.surface)
                                                    .border_1()
                                                    .border_color(p.hairline)
                                                    .font_family(theme::MONO)
                                                    .text_size(px(12.))
                                                    .line_height(px(17.))
                                                    .children(stderr_lines.into_iter().take(err_limit).map(|l| {
                                                        let clean = syntax::strip_ansi(l);
                                                        div().min_w_0().child(syntax::highlight_output_line(&clean, true, &p.syntax))
                                                    })),
                                            ),
                                    )
                                })
                                .when(has_trunc, |d| {
                                    let toggle_k = full_key.clone();
                                    d.child(
                                        div()
                                            .id(ElementId::Name(format!("{id_prefix}-tool-more-{turn}-{index}").into()))
                                            .h(px(24.))
                                            .px(px(8.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(6.))
                                            .bg(p.surface)
                                            .text_size(px(text::FOOTNOTE))
                                            .text_color(p.muted)
                                            .hover(|b| b.bg(p.hover).text_color(p.fg))
                                            .cursor_pointer()
                                            .child(if show_all {
                                                "Show less".to_owned()
                                            } else {
                                                format!("Show all {total_lines} lines")
                                            })
                                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                                let active = shell.active;
                                                let s = &mut shell.sessions[active];
                                                s.list.pause_following_tail();
                                                if !s.expanded_full_tools.remove(&toggle_k) {
                                                    s.expanded_full_tools.insert(toggle_k.clone());
                                                }
                                                shell.persist_viewport_state(active, None, cx);
                                                shell.remeasure(turn);
                                                cx.notify();
                                            })),
                                    )
                                }),
                        )
                    })
                    .into_any_element()
            }
            Step::Text(_) => div().into_any_element(),
        }
    }

    fn right_pane(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let pane = &self.session().history.pane;
        let body = match pane.active {
            Some(TabKind::Review) => self.review_tab(cx).into_any_element(),
            Some(TabKind::Files) => self.files_view(cx),
            Some(TabKind::Subagents) => self.subagents_view(cx),
            Some(TabKind::Context) => self.context_view(cx),
            Some(TabKind::Preview) => self.preview_view(cx),
            // Coming-soon kinds never open (`PaneTabs::open` refuses them).
            Some(_) => div().into_any_element(),
            None => self.empty_pane_view(window, cx).into_any_element(),
        };
        // Its own column beside the conversation (reference layout): same surface, a hairline between,
        // the tab row level with the conversation's header, under the window's title strip.
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .border_l_1()
            .border_color(p.hairline)
            .child(self.tab_row(HEADER_H, window, cx))
            .child(div().flex_1().min_h_0().child(body))
    }

    fn empty_pane_view(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let menu_state = if self.menu.is_open(Menu::EmptyTabs) {
            Some((true, self.menu.opened_at()))
        } else {
            self.menu.closing().and_then(|(k, at)| {
                (k == Menu::EmptyTabs && !motion::reduced() && at.elapsed() < motion::GOOEY_CLOSE)
                    .then_some((false, at))
            })
        };
        let pills = TabKind::ALL
            .into_iter()
            .filter(|kind| kind.available())
            .enumerate()
            .map(|(i, kind)| {
                div()
                    .id(("pane-empty-pill", i))
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(radius::CHIP))
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.hairline)
                    .hover(|b| b.bg(p.hover).border_color(p.border))
                    .cursor_pointer()
                    .text_size(px(text::SMALL))
                    .text_color(p.fg)
                    .child(icon(kind.icon(), 13., p.muted))
                    .child(kind.label())
                    .on_click(cx.listener(move |shell, _, _, cx| shell.open_tab(kind, cx)))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .px(px(24.))
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("pane-empty-add")
                            .relative()
                            .size(px(40.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(p.raised)
                            .border_1()
                            .border_color(p.hairline)
                            .when(self.menu.is_open(Menu::EmptyTabs), |b| b.bg(p.hover).border_color(p.border))
                            .hover(|b| b.bg(p.hover).border_color(p.border))
                            .cursor_pointer()
                            .tooltip(tooltip(p, "Choose a tab to open"))
                            .child(icon("plus", 18., p.fg))
                            .child(self.triggers.track(Menu::EmptyTabs))
                            .on_click(cx.listener(|shell, _, _, cx| shell.toggle_menu(Menu::EmptyTabs, cx))),
                    )
                    .when_some(menu_state, |wrap, (opening, at)| {
                        let want = self.tabs_menu_height();
                        let room = (f32::from(window.viewport_size().height) - 160. - glass::MARGIN).max(120.);
                        let full_h = want.min(room);
                        let morph = if opening {
                            motion::gooey(at.elapsed(), motion::reduced())
                        } else {
                            motion::gooey_close(at.elapsed(), motion::reduced())
                        };
                        wrap.child(
                            div().absolute().top(px(44.)).left(px(-108.)).child(
                                deferred(
                                    anchored()
                                        .anchor(gpui::Anchor::TopLeft)
                                        .snap_to_window_with_margin(px(glass::MARGIN))
                                        .child(
                                            glass::surface(
                                                p,
                                                motion::lerp(GOOEY_START / 2., radius::MENU, morph.shape),
                                            )
                                            .id("empty-tabs-menu")
                                            .occlude()
                                            .w(px(motion::lerp(GOOEY_START, 256., morph.width)))
                                            .h(px(motion::lerp(GOOEY_START, full_h, morph.height)))
                                            .when(opening, |s| {
                                                s.on_mouse_down_out(cx.listener(
                                                    |shell, event: &MouseDownEvent, _, cx| {
                                                        shell.press_outside_menu(event.position, cx)
                                                    },
                                                ))
                                            })
                                            .child(
                                                div()
                                                    .id("empty-tabs-menu-rows")
                                                    .w(px(256.))
                                                    .h(px(full_h))
                                                    .overflow_y_scroll()
                                                    .opacity(morph.content)
                                                    .child(self.tabs_menu(cx)),
                                            ),
                                        ),
                                )
                                .with_priority(1),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(text::UI))
                            .text_color(p.fg)
                            .child("No tabs open"),
                    )
                    .child(
                        div()
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.subtle)
                            .text_center()
                            .child("Click + or pick a panel below to open it."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .children(pills),
            )
    }

    /// Tabs (icon + label, closable, drag to reorder), `+`, then expand and the pane toggle at
    /// the right, MiniMax's order.
    fn tab_row(&self, height: f32, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let pane = &session.history.pane;
        let running = session.conversation.roster.running();
        let roster = session.conversation.roster.agents.len();
        let change_count = session.git_change_count.unwrap_or(0);
        let tabs = pane.tabs.iter().copied().enumerate().map(|(index, kind)| {
            let selected = pane.active == Some(kind);
            let fg = if selected { p.fg } else { p.muted };
            let group: SharedString = format!("pane-tab-{index}").into();
            div()
                .id(("pane-tab", index))
                .group(group.clone())
                .flex_none()
                .h(px(28.))
                .pl(px(10.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .text_size(px(text::UI))
                .text_color(fg)
                .when(selected, |tab| tab.bg(p.raised))
                .when(!selected, |tab| tab.hover(|tab| tab.bg(p.hover).text_color(p.fg)))
                .cursor_pointer()
                .child(icon(kind.icon(), 14., fg))
                .child(div().whitespace_nowrap().child(kind.label()))
                .when(kind == TabKind::Review && change_count > 0, |tab| {
                    tab.child(
                        div()
                            .px(px(5.))
                            .rounded_full()
                            .bg(p.hover)
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(change_count.to_string()),
                    )
                })
                .when(kind == TabKind::Subagents && roster > 0, |tab| {
                    tab.child(
                        div()
                            .px(px(5.))
                            .rounded_full()
                            .bg(p.hover)
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(roster.to_string()),
                    )
                })
                .when(kind == TabKind::Subagents && running > 0, |tab| tab.child(live_dot(p, 6.)))
                .child(
                    div()
                        .id(("pane-tab-close", index))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .when(!selected, |x| x.opacity(0.).group_hover(group, |x| x.opacity(1.)))
                        .hover(|x| x.bg(p.hover))
                        .child(icon("x", 12., p.subtle))
                        .tooltip(tooltip(p, "Close tab"))
                        .on_click(cx.listener(move |shell, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            shell.update_pane(cx, |pane| pane.close(index));
                        })),
                )
                .on_click(cx.listener(move |shell, _: &ClickEvent, _, cx| {
                    shell.update_pane(cx, |pane| pane.select(index));
                }))
                .on_mouse_down(
                    gpui::MouseButton::Middle,
                    cx.listener(move |shell, _, _, cx| shell.update_pane(cx, |pane| pane.close(index))),
                )
                .on_drag(
                    TabDrag {
                        from: index,
                        kind,
                        palette: p,
                    },
                    |drag: &TabDrag, _, _, cx| cx.new(|_| drag.clone()),
                )
                .drag_over::<TabDrag>(move |style, _, _, _| style.bg(p.hover))
                .on_drop(cx.listener(move |shell, drag: &TabDrag, _, cx| {
                    let from = drag.from;
                    shell.update_pane(cx, |pane| pane.reorder(from, index));
                }))
        });
        let menu_open = self.menu.is_open(Menu::Tabs);
        let tabs_menu_state = if menu_open {
            Some((true, self.menu.opened_at()))
        } else {
            self.menu.closing().and_then(|(k, at)| {
                (k == Menu::Tabs && !motion::reduced() && at.elapsed() < motion::GOOEY_CLOSE)
                    .then_some((false, at))
            })
        };
        let add = div()
            .relative()
            .flex_none()
            .child(
                icon_button(
                    "pane-add",
                    p,
                    "plus",
                    "Open a tab",
                    cx.listener(|shell, _, _, cx| shell.toggle_menu(Menu::Tabs, cx)),
                )
                .relative()
                .child(self.triggers.track(Menu::Tabs))
                .when(menu_open, |b| b.bg(p.hover)),
            )
            .when_some(tabs_menu_state, |add, (opening, at)| {
                let want = self.tabs_menu_height();
                let room = (f32::from(window.viewport_size().height) - 80. - glass::MARGIN).max(120.);
                let full_h = want.min(room);
                let morph = if opening {
                    motion::gooey(at.elapsed(), motion::reduced())
                } else {
                    motion::gooey_close(at.elapsed(), motion::reduced())
                };
                add.child(
                    div().absolute().top(px(30. + glass::GAP)).left_0().child(
                        deferred(
                            anchored()
                                .anchor(gpui::Anchor::TopLeft)
                                .snap_to_window_with_margin(px(glass::MARGIN))
                                .child(
                                    glass::surface(
                                        p,
                                        motion::lerp(GOOEY_START / 2., radius::MENU, morph.shape),
                                    )
                                    .id("tabs-menu")
                                    .occlude()
                                    .w(px(motion::lerp(GOOEY_START, 256., morph.width)))
                                    .h(px(motion::lerp(GOOEY_START, full_h, morph.height)))
                                    .when(opening, |s| {
                                        s.on_mouse_down_out(cx.listener(
                                            |shell, event: &MouseDownEvent, _, cx| {
                                                shell.press_outside_menu(event.position, cx)
                                            },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .id("tabs-menu-rows")
                                            .w(px(256.))
                                            .h(px(full_h))
                                            .overflow_y_scroll()
                                            .opacity(morph.content)
                                            .child(self.tabs_menu(cx)),
                                    ),
                                ),
                        )
                        .with_priority(1),
                    ),
                )
            });
        div()
            .h(px(height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(8.))
            .pr(px(8.))
            .child(
                div()
                    .id("pane-tab-strip")
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .overflow_x_scroll()
                    .children(tabs),
            )
            .child(add)
            .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag))
            .child(
                icon_button(
                    "pane-wide",
                    p,
                    if pane.wide { "minimize-2" } else { "maximize-2" },
                    if pane.wide { "Normal width" } else { "Widen panel" },
                    cx.listener(|shell, _, _, cx| {
                        shell.update_pane(cx, |pane| {
                            pane.wide = !pane.wide;
                            true
                        })
                    }),
                )
                .when(pane.wide, |b| b.bg(p.hover)),
            )
            .child(
                icon_button(
                    "close-pane",
                    p,
                    "panel-right",
                    "Hide panel",
                    cx.listener(|shell, _, _, cx| shell.toggle_details(cx)),
                )
                .bg(p.hover),
            )
    }

    /// The `+` menu's height when nothing caps it: headings, a row per kind, a divider.
    fn tabs_menu_height(&self) -> f32 {
        let (pinned, _) = self.pins.groups();
        let note = if pinned.is_empty() { ROW_H } else { 0. };
        MENU_PAD + 2. + 2. * MENU_HEADING_H + TabKind::ALL.len() as f32 * ROW_H + note + 9.
    }

    /// "Commonly used" (the pins, with Edit / Done) and "More" (the rest). A row opens its tab;
    /// while editing, a row pins or unpins its kind instead. Tabs without content yet say
    /// "Coming soon" and do nothing.
    fn tabs_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let editing = self.pins_editing;
        let open = &self.session().history.pane.tabs;
        let (pinned, rest) = self.pins.groups();
        let row = |kind: TabKind, is_pinned: bool| {
            let enabled = if editing { kind.available() || is_pinned } else { kind.available() };
            let trailing: AnyElement = if editing {
                icon(if is_pinned { "pin-off" } else { "pin" }, 14., p.muted).into_any_element()
            } else if !kind.available() {
                div()
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child("Coming soon")
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            div()
                .id(ElementId::Name(format!("tabs-menu-{}", kind.value()).into()))
                .h(px(ROW_H))
                .flex_none()
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(7.))
                .when(!enabled, |row| row.opacity(0.5))
                .when(enabled, |row| row.hover(|row| row.bg(p.hover)).cursor_pointer())
                .child(icon(kind.icon(), 15., p.muted))
                .child(div().flex_1().min_w_0().truncate().child(kind.label()))
                .when(!editing && open.contains(&kind), |row| {
                    row.child(div().size(px(5.)).rounded_full().bg(p.muted))
                })
                .child(trailing)
                .when(enabled, |row| {
                    row.on_click(cx.listener(move |shell, _, _, cx| {
                        if shell.pins_editing {
                            shell.toggle_pin(kind, cx);
                        } else {
                            shell.menu.close();
                            shell.open_tab(kind, cx);
                        }
                    }))
                })
        };
        self.menu_shell()
            .child(
                div()
                    .h(px(MENU_HEADING_H))
                    .flex_none()
                    .px(px(8.))
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(div().flex_1().child("Commonly used"))
                    .child(
                        div()
                            .id("tabs-menu-edit")
                            .px(px(4.))
                            .rounded(px(4.))
                            .text_color(if editing { p.fg } else { p.muted })
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|b| b.text_color(p.fg))
                            .cursor_pointer()
                            .child(if editing { "Done" } else { "Edit" })
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.pins_editing = !shell.pins_editing;
                                cx.notify();
                            })),
                    ),
            )
            .when(pinned.is_empty(), |menu| {
                menu.child(
                    div()
                        .h(px(ROW_H))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child("Edit to pin the tabs you use most."),
                )
            })
            .children(pinned.into_iter().map(|kind| row(kind, true)))
            .child(div().my(px(4.)).h(px(1.)).bg(p.hairline))
            .child(menu_heading(p, "More".into()))
            .children(rest.into_iter().map(|kind| row(kind, false)))
    }

    /// The Files tab: filterable list, click a file to preview in the pane or `@` to mention it.
    fn files_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let root = session.history.workspace.clone();
        let index = match self.indexes.get(&root) {
            Some(IndexState::Ready(index, _)) => Some(index.clone()),
            Some(IndexState::Loading(previous)) => previous.clone(),
            None => None,
        };
        let Some(index) = index else {
            return pane_note(p, "loader-circle", "Listing this folder…").into_any_element();
        };
        if index.entries.is_empty() {
            return pane_note(p, "folder", "This folder is empty.").into_any_element();
        }
        let query = session.files_query.trim().to_owned();
        let filtered: Vec<mention::Entry> = if query.is_empty() {
            index.entries.clone()
        } else {
            mention::rank(&index.entries, &query, 400)
                .into_iter()
                .map(|m| index.entries[m.index].clone())
                .collect()
        };
        let total_count = index.entries.len();
        let count = filtered.len();
        let busy = session.conversation.busy;
        let weak = self.weak.clone();
        let entries_arc = Arc::new(filtered);
        let rows = {
            let entries = Arc::clone(&entries_arc);
            let index = index.clone();
            uniform_list("files-list", count, move |range, _, _| {
                range
                    .map(|row| {
                        let entry = entries[row].clone();
                        let glyph = if entry.is_dir { "folder" } else { file_glyph(entry.name()) };
                        let parent = entry.parent().trim_end_matches('/').to_owned();
                        let weak_open = weak.clone();
                        let weak_mention = weak.clone();
                        let root = index.root.clone();
                        let rel_preview = entry.rel.clone();
                        let is_dir = entry.is_dir;
                        let name = if entry.is_dir { format!("{}/", entry.name()) } else { entry.name().to_owned() };
                        let group: SharedString = format!("file-row-g-{row}").into();
                        let entry_for_dir = entry.clone();
                        div()
                            .id(("file-row", row))
                            .group(group.clone())
                            .h(px(FILE_ROW_H))
                            .mx(px(6.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(7.))
                            .text_size(px(text::UI))
                            .hover(|r| r.bg(p.hover))
                            .cursor_pointer()
                            .child(icon(glyph, 14., p.subtle))
                            .child(div().flex_none().max_w(px(220.)).truncate().child(name))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(text::FOOTNOTE))
                                    .text_color(p.subtle)
                                    .child(parent),
                            )
                            .when(!busy, |r| {
                                let root_m = root.clone();
                                r.child(
                                    div()
                                        .id(("file-mention-btn", row))
                                        .size(px(20.))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .opacity(0.)
                                        .group_hover(group, |b| b.opacity(1.))
                                        .hover(|b| b.bg(p.card))
                                        .child(icon("at-sign", 12., p.muted))
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            let entry = entry.clone();
                                            let root = root_m.clone();
                                            let _ = weak_mention.update(cx, |shell, cx| {
                                                shell.mention_from_files(entry, root, window, cx)
                                            });
                                        }),
                                )
                            })
                            .on_click(move |_, window, cx| {
                                if !is_dir {
                                    let path = rel_preview.clone();
                                    let _ = weak_open.update(cx, |shell, cx| {
                                        shell.open_file_preview(path, None, cx);
                                    });
                                } else if !busy {
                                    let entry = entry_for_dir.clone();
                                    let root = root.clone();
                                    let _ = weak_open.update(cx, |shell, cx| {
                                        shell.mention_from_files(entry, root, window, cx);
                                    });
                                }
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(&session.files_scroll)
            .flex_1()
            .min_h_0()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .flex_none()
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(div().flex_1().min_w_0().truncate().child(format!(
                        "{} · {}{} {}",
                        folder_name(&index.root),
                        if index.truncated && query.is_empty() { "first " } else { "" },
                        group_thousands(count as u64),
                        if query.is_empty() {
                            if total_count == 1 { "entry" } else { "entries" }
                        } else if count == 1 {
                            "match"
                        } else {
                            "matches"
                        }
                    )))
                    .child("Click to preview")
                    .child(icon_button(
                        "files-refresh",
                        p,
                        "refresh-cw",
                        "Refresh files",
                        cx.listener(|shell, _, _, cx| {
                            let root = shell.session().history.workspace.clone();
                            if let (Some(IndexState::Ready(_, at)), Some(stale)) =
                                (shell.indexes.get_mut(&root), Instant::now().checked_sub(INDEX_FRESH * 2))
                            {
                                *at = stale;
                            }
                            shell.mention_index(&root, cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .mx(px(10.))
                    .mb(px(6.))
                    .h(px(28.))
                    .px(px(8.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(7.))
                    .bg(p.strip)
                    .border_1()
                    .border_color(p.hairline)
                    .child(icon("search", 13., p.subtle))
                    .child(div().flex_1().min_w_0().child(session.files_filter_input.clone()))
                    .when(!query.is_empty(), |box_div| {
                        box_div.child(
                            div()
                                .id("files-filter-clear")
                                .size(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .child(icon("x", 11., p.subtle))
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    let input = shell.session().files_filter_input.clone();
                                    input.update(cx, |i, cx| i.set_text("", cx));
                                    shell.sessions[shell.active].files_query.clear();
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(rows)
            .into_any_element()
    }

    fn preview_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let Some(preview) = session.preview.clone() else {
            return pane_note(p, "file-text", "Select any file in Files, Review, or chat to preview it.").into_any_element();
        };
        let rel = preview.rel_path.clone();
        let copy_path = preview.full_path.display().to_string();
        let reveal_path = preview.full_path.clone();
        let fb_key = format!("preview-copy-{rel}");
        let copied = self.feedback_label(&fb_key).map(str::to_owned);
        let is_md = matches!(preview.state, PreviewState::Markdown { .. });
        let md_raw = matches!(preview.state, PreviewState::Markdown { raw: true, .. });
        let target_line = preview.line;

        let header = div()
            .h(px(34.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(p.hairline)
            .child(icon(file_glyph(&rel), 13., p.subtle))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::MONO)
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.fg)
                    .child(match target_line {
                        Some(l) => format!("{rel}:{l}"),
                        None => rel.clone(),
                    }),
            )
            .when(is_md, |bar| {
                bar.child(
                    div()
                        .id("preview-md-toggle")
                        .h(px(22.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .bg(p.raised)
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                        .cursor_pointer()
                        .child(if md_raw { "Rendered" } else { "Raw" })
                        .on_click(cx.listener(|shell, _, _, cx| {
                            let active = shell.active;
                            let mut next_raw = None;
                            if let Some(prev) = shell.sessions[active].preview.as_mut()
                                && let PreviewState::Markdown { raw, .. } = &mut prev.state
                            {
                                *raw = !*raw;
                                next_raw = Some(*raw);
                            }
                            if let Some(raw) = next_raw {
                                shell.sessions[active].saved_preview_raw = raw;
                                shell.persist_viewport_state(active, None, cx);
                            }
                            cx.notify();
                        })),
                )
            })
            .child(icon_button(
                "preview-copy-path",
                p,
                if copied.is_some() { "check" } else { "copy" },
                if copied.is_some() { "Copied path" } else { "Copy path" },
                cx.listener(move |shell, _, _, cx| {
                    shell.copy_with_feedback(fb_key.clone(), "Copied", copy_path.clone(), cx);
                }),
            ))
            .child(icon_button(
                "preview-reveal",
                p,
                "folder-open",
                "Reveal in Explorer",
                cx.listener(move |_, _, _, cx| {
                    cx.reveal_path(&reveal_path);
                }),
            ));

        let body: AnyElement = match preview.state {
            PreviewState::Loading => pane_note(p, "loader-circle", "Reading file…").into_any_element(),
            PreviewState::Error(msg) => pane_note(p, "circle-alert", &msg).into_any_element(),
            PreviewState::TooLarge(bytes) => pane_note(
                p,
                "file-text",
                &format!(
                    "File is {} — inline preview caps at 512 KB.",
                    context_info::human_bytes(bytes)
                ),
            )
            .into_any_element(),
            PreviewState::Image(img_path) => div()
                .flex_1()
                .min_h_0()
                .p(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(gpui::img(img_path).max_w_full().max_h_full())
                .into_any_element(),
            PreviewState::Markdown { text, raw: false } => {
                let weak_open = self.weak.clone();
                let doc = stream::StreamDoc::new(&text);
                div()
                    .id("preview-md-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&session.preview_scroll)
                    .p(px(14.))
                    .child(markdown::answer_with_actions(
                        p,
                        &format!("preview-md-{rel}"),
                        &doc,
                        Some(&markdown::CodeBlockActions {
                            feedback_label: Rc::new(|_| None),
                            on_copy: Rc::new(|_, _, _| {}),
                            on_export: Rc::new(|_, _, _, _, _| {}),
                            is_code_expanded: None,
                            on_toggle_code_fold: None,
                            on_open_file: Some(Rc::new(move |path, line, _, cx| {
                                let _ = weak_open.update(cx, |shell, cx| {
                                    shell.open_file_preview(path, line, cx);
                                });
                            })),
                        }),
                    ))
                    .into_any_element()
            }
            PreviewState::Markdown { ref text, raw: true }
            | PreviewState::Text { ref text, .. } => {
                let lang = match &preview.state {
                    PreviewState::Markdown { .. } => "md",
                    PreviewState::Text { lang, .. } => lang.as_str(),
                    _ => "",
                };
                div()
                    .id("preview-code-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&session.preview_scroll)
                    .p(px(8.))
                    .font_family(theme::MONO)
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .flex()
                    .flex_col()
                    .children(text.lines().enumerate().take(2000).map(|(i, line_str)| {
                        let line_no = i + 1;
                        let hit = target_line == Some(line_no);
                        div()
                            .px(px(6.))
                            .rounded(px(4.))
                            .when(hit, |r| r.bg(p.raised))
                            .flex()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(36.))
                                    .flex_none()
                                    .text_right()
                                    .text_color(if hit { p.fg } else { p.subtle })
                                    .child(line_no.to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(syntax::highlight_code(lang, line_str, &p.syntax)),
                            )
                    }))
                    .into_any_element()
            }
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn active_review_mode(&self) -> ReviewMode {
        let session = self.session();
        match session.review_mode {
            ReviewMode::TurnChanges(t) => ReviewMode::TurnChanges(t),
            ReviewMode::WorkingTree => {
                let outside_git = matches!(
                    self.workspace_review().and_then(|r| r.changes.as_ref()),
                    Some(Err(err)) if err.contains("outside a Git repository")
                );
                if outside_git {
                    let latest = session
                        .conversation
                        .turns
                        .iter()
                        .rposition(|t| t.changes.is_some())
                        .unwrap_or(0);
                    ReviewMode::TurnChanges(latest)
                } else {
                    ReviewMode::WorkingTree
                }
            }
        }
    }

    /// Review: Working tree (Git) or Turn changes (shadow-Git checkpoints), plus Undo/hunk revert.
    fn review_tab(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let mode = self.active_review_mode();
        let is_cp = matches!(mode, ReviewMode::TurnChanges(_));
        let pill = |id_name: &'static str, label: &'static str, active: bool| {
            div()
                .id(id_name)
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(text::FOOTNOTE))
                .when(active, |b| b.bg(p.raised).text_color(p.fg))
                .when(!active, |b| b.text_color(p.muted).hover(|h| h.bg(p.hover).text_color(p.fg)))
                .cursor_pointer()
                .child(label)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(34.))
                    .flex_none()
                    .px(px(10.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        pill("review-mode-wt", "Working tree", !is_cp)
                            .on_click(cx.listener(|shell, _, _, cx| {
                                let active = shell.active;
                                shell.sessions[active].review_mode = ReviewMode::WorkingTree;
                                shell.persist_viewport_state(active, None, cx);
                                shell.refresh_changes(cx);
                            })),
                    )
                    .child(
                        pill("review-mode-cp", "Turn changes", is_cp)
                            .on_click(cx.listener(|shell, _, _, cx| {
                                let turn = shell.sessions[shell.active]
                                    .conversation
                                    .turns
                                    .iter()
                                    .rposition(|t| t.changes.is_some())
                                    .unwrap_or(0);
                                shell.open_turn_review(turn, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(icon_button(
                        "refresh",
                        p,
                        "refresh-cw",
                        "Refresh changes",
                        cx.listener(|shell, _, _, cx| match shell.active_review_mode() {
                            ReviewMode::WorkingTree => shell.refresh_changes(cx),
                            ReviewMode::TurnChanges(t) => {
                                let sel = shell.sessions[shell.active]
                                    .cp_selected
                                    .as_ref()
                                    .map(|(_, path)| path.clone())
                                    .or_else(|| {
                                        shell.sessions[shell.active]
                                            .conversation
                                            .turns
                                            .get(t)
                                            .and_then(|turn| turn.changes.as_ref())
                                            .and_then(|c| c.files.first())
                                            .map(|f| f.path.clone())
                                    });
                                shell.refresh_changes(cx);
                                if let Some(path) = sel {
                                    shell.select_checkpoint_file(t, path, cx);
                                }
                            }
                        }),
                    )),
            )
            .child(div().flex_1().min_h_0().child(match mode {
                ReviewMode::WorkingTree => self.review(cx),
                ReviewMode::TurnChanges(t) => self.review_checkpoints(t, cx),
            }))
    }

    /// The Subagents tab: Prime Agent's RLM children for this session, one row each (status,
    /// name, client-observed elapsed time, the spawn task when the cell names it, the newest
    /// trail line), expandable to the trail of frames that mentioned it. Only what ACP sent is
    /// shown (src/subagents.rs says what that is).
    /// The Context tab: what fills the window, from what Prime Agent reports and nothing else
    /// (src/context_info.rs). Today the engine reports compactions but not usage, so the meter
    /// says so and the tab lists what the app knows for certain.
    fn context_view(&self, _cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let ledger = &session.ledger;
        let window_tokens = ledger.window(session.window);
        let ratio = ledger.ratio(session.window);
        let turns = session.conversation.turns.len();
        let tools: usize = session
            .conversation
            .turns
            .iter()
            .map(|turn| turn.steps.iter().filter(|step| matches!(step, Step::Tool(_))).count())
            .sum();
        let attached = session.attachments.len();
        let attached_bytes: u64 = session.attachments.iter().map(|file| file.size as u64).sum();
        let section = |label: &'static str| {
            div()
                .pt(px(6.))
                .px(px(4.))
                .text_size(px(text::FOOTNOTE))
                .text_color(p.subtle)
                .child(label)
        };
        let row = |label: &'static str, value: String| {
            div()
                .min_h(px(30.))
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(text::SMALL))
                .child(div().flex_none().text_color(p.muted).child(label))
                .child(div().flex_1().min_w_0().flex().justify_end().text_color(p.fg).child(div().truncate().child(value)))
        };
        let card = || {
            div()
                .w_full()
                .flex()
                .flex_col()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(radius::CARD))
                .bg(p.raised)
                .border_1()
                .border_color(p.hairline)
        };
        let bar = |fraction: f32, color: gpui::Hsla| {
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(p.strip)
                .child(div().h_full().w(relative_px(fraction.clamp(0., 1.))).rounded_full().bg(color))
        };

        // The window: the meter, the model and its window size.
        let (headline, detail) = match (ratio, window_tokens, ledger.usage) {
            (Some(r), Some(w), Some(usage)) => (
                format!("{}% full", (r * 100.).round() as u32),
                format!(
                    "{} of {} tokens, as Prime Agent reported after the last turn.",
                    context_info::tokens(usage.input),
                    context_info::tokens(w),
                ),
            ),
            (None, _, Some(usage)) => (
                format!("{} tokens in use", context_info::tokens(usage.input)),
                "The model's window size isn't stated, so there is no percentage to show.".to_owned(),
            ),
            _ => (
                "No token usage reported yet".to_owned(),
                "Context utilization fills once the active turn reports usage.".to_owned(),
            ),
        };
        let model = session.pickers.model().map(|m| split_provider(m.current_name()).0.to_owned());
        let meter = ledger.meter(session.window, prime_ui_core::ClockMs(clock::now_ms()));
        let mut window_card = card()
            .gap(px(4.))
            .child(
                div()
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(context_ring(p, ratio, 44.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(headline))
                            .child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(detail)),
                    ),
            )
            .when_some(meter, |c, usage| {
                // 20x5 cell grid (100 cells = 1% per cell) in monochrome/semantic shades.
                let cells = usage.grid(20, 5);
                c.child(div().flex().flex_wrap().gap(px(2.)).py(px(4.)).children(cells.into_iter().map(|category| {
                    let fill = if category == prime_ui_core::composer::context::ContextCategory::Free {
                        p.strip
                    } else {
                        theme::role(p.theme, category.color())
                    };
                    div().size(px(9.)).rounded(px(2.)).bg(fill)
                })))
            })
            .child(row("Model", model.unwrap_or_else(|| "Not connected".to_owned())))
            .child(row(
                "Window",
                match (window_tokens, session.window) {
                    (Some(w), Some(_)) => format!("{} tokens (provider's model list)", context_info::tokens(w)),
                    (Some(w), None) => format!("{} tokens", context_info::tokens(w)),
                    _ => "Not stated by the provider".to_owned(),
                },
            ));
        if let Some(u) = ledger.usage {
            if let Some(out_tok) = u.output {
                window_card = window_card.child(row("Output tokens", context_info::tokens(out_tok)));
            }
            if let Some(cr) = u.cache_read {
                window_card = window_card.child(row("Cache read", context_info::tokens(cr)));
            }
            if let Some(cw) = u.cache_write {
                window_card = window_card.child(row("Cache write", context_info::tokens(cw)));
            }
            if let Some(usd) = u.cost_usd() {
                window_card = window_card.child(row("Session cost", format!("${usd:.4}")));
            }
        }

        // The session so far.
        let mut session_card = card()
            .child(row("Turns", turns.to_string()))
            .child(row("Tool calls", tools.to_string()))
            .child(row(
                "Compactions",
                match ledger.compactions.len() {
                    0 => "None yet".to_owned(),
                    n => n.to_string(),
                },
            ));
        if let Some(last) = ledger.compactions.last() {
            session_card = session_card.child(
                div()
                    .mt(px(2.))
                    .mb(px(4.))
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .rounded(px(radius::ROW))
                    .bg(p.strip)
                    .text_size(px(text::FOOTNOTE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(p.muted)
                            .child(icon("layers", 13., p.muted))
                            .child(match last.tokens_before {
                                Some(before) => format!("Last compaction: {} tokens before it", context_info::tokens(before)),
                                None => "Last compaction".to_owned(),
                            }),
                    )
                    .when_some(last.summary.clone(), |note, summary| note.child(div().text_color(p.subtle).child(summary))),
            );
        }

        // What goes with the next prompt, against the per-prompt limits.
        let storage_card = card()
            .gap(px(4.))
            .child(row("Attached files", format!("{attached} of {MAX_ATTACHMENTS}")))
            .child(bar(attached as f32 / MAX_ATTACHMENTS as f32, p.fg))
            .child(row("Size", context_info::human_bytes(attached_bytes)))
            .child(row("Mentions", session.mentions.len().to_string()))
            .child(
                div()
                    .pb(px(4.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child("Each file: images up to 5 MB, text up to 256 KB."),
            );

        div()
            .id("context-view")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&session.context_scroll)
            .child(
                div()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .when_some(session.replay.clone(), |c, name| {
                        c.child(footnote(p, format!("Replay of {name}: frames from a test fixture.")))
                    })
                    .child(section("Context window"))
                    .child(window_card)
                    .child(section("This session"))
                    .child(session_card)
                    .child(section("Next prompt"))
                    .child(storage_card),
            )
            .into_any_element()
    }

    fn subagents_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let roster = &session.conversation.roster;
        let replay = session.replay.clone();
        if roster.is_empty() {
            let note = if replay.is_some() {
                "Replay: no subagent frames yet."
            } else {
                "No subagents yet. They appear here when Prime Agent spawns them."
            };
            return pane_note(p, "network", note).into_any_element();
        }
        let now = clock::now_ms();
        let key = session.history.key.clone();
        let running = roster.running();
        let count = roster.agents.len();
        let mut summary = format!("{count} {}", if count == 1 { "subagent" } else { "subagents" });
        if running > 0 {
            summary.push_str(&format!(" · {running} running"));
        }
        let header = div()
            .h(px(30.))
            .flex_none()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(text::FOOTNOTE))
            .text_color(p.subtle)
            .child(div().flex_1().child(summary))
            .when(replay.is_some(), |row| {
                row.child(
                    div()
                        .id("replay-label")
                        .px(px(6.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .rounded(px(radius::CHIP))
                        .border_1()
                        .border_color(p.border)
                        .text_color(p.muted)
                        .child("Replay")
                        .tooltip(tooltip(p, "Recorded ACP frames, not a live run")),
                )
            });
        let rows = roster
            .agents
            .iter()
            .map(|agent| self.subagent_row(agent, &key, now, cx));
        let mut list = div()
            .id("subagents")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(6.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows);
        if let Some(n) = roster.outstanding.filter(|n| *n > 0) {
            list = list.child(footnote(p, format!("{n} still running when the last turn settled")));
        }
        list = list.child(footnote(
            p,
            "A subagent's own tool calls stay inside Prime Agent; it doesn't send them over ACP.".into(),
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .into_any_element()
    }

    fn subagent_row(&self, agent: &Subagent, _key: &str, now: u64, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let expanded =
            self.session().expanded_subagents.contains(&agent.id) != self.subagents_expand_all;
        let elapsed = agent.elapsed_ms(now).filter(|ms| *ms >= 1000);
        let toggle_id = agent.id.clone();
        let head = div()
            .id(ElementId::Name(format!("subagent-{}", agent.id).into()))
            .px(px(8.))
            .py(px(7.))
            .flex()
            .gap(px(8.))
            .rounded(px(radius::ROW))
            .when(expanded, |row| row.bg(p.raised))
            .when(!expanded, |row| row.hover(|row| row.bg(p.hover)))
            .cursor_pointer()
            .child(
                div()
                    .w(px(14.))
                    .h(px(20.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(phase_mark(p, agent.phase)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(text::UI))
                                    .text_color(p.fg)
                                    .child(agent.title().to_owned()),
                            )
                            .when_some(elapsed, |row, ms| {
                                row.child(
                                    TimerText::new(TimerView {
                                        text: clock::format_elapsed(ms),
                                        reserve: "00m 00s".into(),
                                        paused: false,
                                        settled: !agent.phase.live(),
                                    })
                                    .theme(p.theme)
                                    .font_size(text::FOOTNOTE),
                                )
                            })
                            .child(icon(
                                if expanded { "chevron-down" } else { "chevron-right" },
                                13.,
                                p.subtle,
                            )),
                    )
                    // Open rows show the task and the trail in full below instead.
                    .when_some(agent.task.clone().filter(|_| !expanded), |col, task| {
                        col.child(
                            div()
                                .truncate()
                                .text_size(px(text::SMALL))
                                .text_color(p.muted)
                                .child(task.lines().next().unwrap_or_default().to_owned()),
                        )
                    })
                    .when_some(agent.last_activity().map(str::to_owned).filter(|_| !expanded), |col, line| {
                        col.child(
                            div()
                                .truncate()
                                .text_size(px(text::FOOTNOTE))
                                .text_color(if agent.phase == Phase::Failed { p.danger } else { p.subtle })
                                .child(line),
                        )
                    }),
            )
            .on_click(cx.listener(move |shell, _: &ClickEvent, _, cx| {
                let active = shell.active;
                if !shell.sessions[active].expanded_subagents.remove(&toggle_id) {
                    shell.sessions[active].expanded_subagents.insert(toggle_id.clone());
                }
                shell.persist_viewport_state(active, None, cx);
                cx.notify();
            }));
        let mut row = div().flex().flex_col().child(head);
        if expanded {
            row = row.child(self.subagent_details(agent, cx));
        }
        row
    }

    /// An open subagent row: its task in full, what it ran on, the cell that spawned it (a
    /// click shows that cell in the transcript) and its trail.
    fn subagent_details(&self, agent: &Subagent, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let mut facts: Vec<String> = Vec::new();
        if let Some(model) = &agent.model {
            facts.push(model.clone());
        }
        if let Some(tokens) = agent.tokens {
            facts.push(format!("{} tokens", group_thousands(tokens)));
        }
        facts.push(agent.id.clone());
        let first = agent.trail.first().map_or(0, |entry| entry.at_ms);
        let mut body = div()
            .ml(px(15.))
            .pl(px(15.))
            .pr(px(8.))
            .pt(px(4.))
            .pb(px(8.))
            .border_l_1()
            .border_color(p.hairline)
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(text::SMALL));
        if let Some(task) = &agent.task {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .line_height(px(18.))
                    .children(task.lines().map(|line| div().child(line.to_owned()))),
            );
        }
        body = body.child(
            div()
                .truncate()
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(p.subtle)
                .child(facts.join(" · ")),
        );
        if let Some(spawn) = agent.spawned_in.clone() {
            let label = format!("Spawned in {}", spawn.title);
            body = body.child(
                div()
                    .id(ElementId::Name(format!("subagent-spawn-{}", agent.id).into()))
                    .h(px(24.))
                    .px(px(6.))
                    .ml(px(-6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(radius::CHIP))
                    .text_color(p.muted)
                    .hover(|row| row.bg(p.hover).text_color(p.fg))
                    .cursor_pointer()
                    .child(icon("code", 13., p.subtle))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(icon("arrow-up-right", 13., p.subtle))
                    .tooltip(tooltip(p, "Show in transcript"))
                    .on_click(cx.listener(move |shell, _: &ClickEvent, _, cx| {
                        shell.focus_tool(spawn.turn, &spawn.tool_call_id, cx);
                    })),
            );
        }
        body = body.children(agent.trail.iter().map(|entry| {
            let (mark, color) = match entry.kind {
                EntryKind::Message => (icon("message-square", 12., p.subtle).into_any_element(), p.muted),
                EntryKind::Status(Phase::Failed) => (phase_mark(p, Phase::Failed), p.danger),
                EntryKind::Status(phase) => (phase_mark(p, phase), p.muted),
            };
            div()
                .min_h(px(20.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().w(px(12.)).flex_none().flex().justify_center().child(mark))
                .child(div().flex_1().min_w_0().text_color(color).child(entry.text.clone()))
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .text_size(px(11.))
                        .text_color(p.subtle)
                        .child(format!("+{}", clock::format_elapsed(entry.at_ms.saturating_sub(first)))),
                )
        }));
        body
    }

    /// "Show in transcript": opens the group holding tool call `id` in turn `turn`, expands the
    /// call, marks it and scrolls the transcript to its turn.
    fn focus_tool(&mut self, turn: usize, id: &str, cx: &mut Context<Self>) {
        let session = &self.sessions[self.active];
        let Some(index) = session.conversation.find_tool(turn, id) else {
            return;
        };
        let key = session.history.key.clone();
        let steps = &session.conversation.turns[turn].steps;
        if let Some(group) = groups(steps)
            .into_iter()
            .filter_map(Result::err)
            .find(|group| group.range.contains(&index))
        {
            let k = ExpansionState::group_key(turn, group.range.start);
            self.sessions[self.active].group_overrides.insert(k.clone(), true);
            self.sessions[self.active].full_groups.insert(k);
        }
        let active = self.active;
        let session = &mut self.sessions[active];
        if let Some(Step::Tool(tool)) = session.conversation.turns[turn].steps.get_mut(index) {
            tool.expanded = true;
        }
        session.list.set_follow_mode(FollowMode::Tail);
        session.list.scroll_to(ListOffset {
            item_ix: turn,
            offset_in_item: px(0.),
        });
        self.focused_tool = Some((key, turn, id.to_owned()));
        self.persist_viewport_state(active, None, cx);
        self.save_session(active, cx);
        self.remeasure(turn);
        cx.notify();
    }

    fn review(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let review = self.workspace_review();
        let changes = review.and_then(|r| r.changes.as_ref());
        let selected_change = review.and_then(|r| r.selected);
        let patch = review.and_then(|r| r.patch.as_ref());
        match changes {
            None => pane_note(p, "loader-circle", "Reading changes…"),
            Some(Err(error)) => pane_note(p, "circle-alert", error),
            Some(Ok(changes)) if changes.files.is_empty() => pane_note(p, "check", "No changes in this folder."),
            Some(Ok(changes)) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("change-list")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .px(px(6.))
                        .children(changes.files.iter().enumerate().map(|(index, change)| {
                            let selected = selected_change == Some(index);
                            let status = change.status.trim().to_owned();
                            let open_rel = change.path.display().to_string();
                            let group: SharedString = format!("wt-row-{index}").into();
                            div()
                                .id(("change", index))
                                .group(group.clone())
                                .h(px(30.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(8.))
                                .text_size(px(text::UI))
                                .when(selected, |row| row.bg(p.raised))
                                .when(!selected, |row| row.hover(|row| row.bg(p.hover)))
                                .cursor_pointer()
                                .child(icon("file", 14., p.subtle))
                                .child(div().flex_1().min_w_0().truncate().child(open_rel.clone()))
                                .child(
                                    div()
                                        .id(("wt-preview", index))
                                        .size(px(20.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(5.))
                                        .opacity(0.)
                                        .group_hover(group, |b| b.opacity(1.))
                                        .hover(|b| b.bg(p.card))
                                        .tooltip(tooltip(p, "Preview file"))
                                        .child(icon("file-text", 12., p.muted))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.open_file_preview(open_rel.clone(), None, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .font_family(theme::MONO)
                                        .text_size(px(11.))
                                        .text_color(match status.as_str() {
                                            "??" | "A" => p.add,
                                            "D" => p.del,
                                            _ => p.muted,
                                        })
                                        .child(if status == "??" { "U".to_owned() } else { status }),
                                )
                                .on_click(cx.listener(move |shell, _, _, cx| shell.select_change(index, cx)))
                        })),
                )
                .child(
                    div()
                        .id("patch")
                        .flex_1()
                        .min_h_0()
                        .mt(px(8.))
                        .mx(px(10.))
                        .mb(px(10.))
                        .p(px(10.))
                        .rounded(px(radius::ROW))
                        .bg(p.strip)
                        .overflow_y_scroll()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .child(match patch {
                            None if selected_change.is_none() => {
                                div().text_color(p.subtle).child("Select a file to see its diff.")
                            }
                            None => div().text_color(p.subtle).child("Reading diff…"),
                            Some(Err(error)) => div().text_color(p.danger).child(error.clone()),
                            Some(Ok(patch)) => div().children(patch.lines().map(|line| {
                                let (fg, bg) = if line.starts_with('+') && !line.starts_with("+++") {
                                    (p.add, Some(p.add_bg))
                                } else if line.starts_with('-') && !line.starts_with("---") {
                                    (p.del, Some(p.del_bg))
                                } else if line.starts_with("@@") {
                                    (p.subtle, None)
                                } else {
                                    (p.muted, None)
                                };
                                div()
                                    .px(px(4.))
                                    .text_color(fg)
                                    .when_some(bg, |d, bg| d.bg(bg))
                                    .child(if line.is_empty() { " ".to_owned() } else { line.to_owned() })
                            })),
                        }),
                ),
        }
    }

    fn review_checkpoints(&self, turn_index: usize, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let cp_turns: Vec<usize> = session
            .conversation
            .turns
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.changes.as_ref().map(|_| i))
            .collect();
        if cp_turns.is_empty() {
            return pane_note(
                p,
                "git-compare",
                "No turn file changes yet. Changes made during a turn appear here automatically.",
            );
        }
        let active_t = if cp_turns.contains(&turn_index) {
            turn_index
        } else {
            *cp_turns.last().unwrap()
        };
        let Some(rec) = session
            .conversation
            .turns
            .get(active_t)
            .and_then(|t| t.changes.as_ref())
        else {
            return pane_note(p, "git-compare", "Select a turn with changes.");
        };

        let selected_path = session
            .cp_selected
            .as_ref()
            .filter(|(t, _)| *t == active_t)
            .map(|(_, path)| path.clone());
        let selected_kind = selected_path
            .as_deref()
            .and_then(|sp| rec.files.iter().find(|f| f.path == sp))
            .map(|f| f.status);
        let patch = session.cp_patch.as_ref();
        let read_only = session.origin == SessionOrigin::LocalOnly || session.replay.is_some();
        let conflicts = session
            .undo_conflicts
            .as_ref()
            .filter(|(t, _)| *t == active_t)
            .map(|(_, files)| files.clone());
        let undone = rec.undone;
        let confirm_open = session.confirm_undo_turn == Some(active_t) && !undone;
        let hunk_feedback = self.feedback_label(&format!("cp-hunk-{active_t}")).map(str::to_owned);

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .children(cp_turns.iter().map(|&t| {
                        let chosen = t == active_t;
                        div()
                            .id(("cp-turn-pick", t))
                            .h(px(22.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .text_size(px(text::FOOTNOTE))
                            .when(chosen, |b| b.bg(p.raised).text_color(p.fg))
                            .when(!chosen, |b| b.text_color(p.muted).hover(|h| h.bg(p.hover)))
                            .cursor_pointer()
                            .child(format!("Turn {}", t + 1))
                            .on_click(cx.listener(move |shell, _, _, cx| shell.open_turn_review(t, cx)))
                    }))
                    .child(div().flex_1())
                    .when_some(hunk_feedback, |bar, label| {
                        bar.child(
                            div()
                                .h(px(22.))
                                .px(px(7.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .rounded(px(6.))
                                .bg(p.strip)
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.add)
                                .child(icon("check", 11., p.add))
                                .child(label),
                        )
                    })
                    .when(!read_only && !rec.files.is_empty(), |bar| {
                        bar.child(
                            div()
                                .id(("cp-tab-undo", active_t))
                                .h(px(22.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .rounded(px(6.))
                                .bg(p.raised)
                                .border_1()
                                .border_color(p.border)
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.fg)
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .child(icon(if undone { "history" } else { "undo" }, 11., p.muted))
                                .child(if undone { "Redo turn" } else { "Undo turn" })
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    if undone {
                                        shell.redo_turn(active_t, cx);
                                    } else {
                                        let s = &mut shell.sessions[shell.active];
                                        s.confirm_undo_turn = if s.confirm_undo_turn == Some(active_t) {
                                            None
                                        } else {
                                            Some(active_t)
                                        };
                                        s.undo_conflicts = None;
                                        shell.remeasure(active_t);
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .when(confirm_open, |col| {
                let shown_files: Vec<String> = rec.files.iter().take(4).map(|f| f.path.clone()).collect();
                let extra = rec.files.len().saturating_sub(shown_files.len());
                col.child(
                    div()
                        .mx(px(10.))
                        .mb(px(6.))
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .rounded(px(radius::ROW))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.fg)
                                .child(format!(
                                    "Restore {} {} to pre-turn state?",
                                    rec.files.len(),
                                    if rec.files.len() == 1 { "file" } else { "files" }
                                )),
                        )
                        .children(shown_files.into_iter().map(|path| {
                            div()
                                .font_family(theme::MONO)
                                .text_size(px(11.5))
                                .text_color(p.muted)
                                .truncate()
                                .child(path)
                        }))
                        .when(extra > 0, |box_div| {
                            box_div.child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(format!("… and {extra} more")))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .id(("cp-undo-cancel", active_t))
                                        .h(px(22.))
                                        .px(px(8.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(5.))
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.muted)
                                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                                        .cursor_pointer()
                                        .child("Cancel")
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.sessions[shell.active].confirm_undo_turn = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .id(("cp-undo-confirm", active_t))
                                        .h(px(22.))
                                        .px(px(9.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(5.))
                                        .bg(p.fg)
                                        .text_size(px(text::FOOTNOTE))
                                        .text_color(p.surface)
                                        .hover(|b| b.opacity(0.88))
                                        .cursor_pointer()
                                        .child(format!("Undo {}", rec.files.len()))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.undo_turn(active_t, cx);
                                        })),
                                ),
                        ),
                )
            })
            .when(!rec.skipped.is_empty(), |col| {
                col.child(
                    div()
                        .mx(px(10.))
                        .mb(px(4.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(p.strip)
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(format!(
                            "Skipped {} file(s) >10 MB: {}",
                            rec.skipped.len(),
                            rec.skipped.join(", ")
                        )),
                )
            })
            .when_some(conflicts, |col, conflict_files| {
                col.child(
                    div()
                        .mx(px(10.))
                        .mb(px(6.))
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(p.raised)
                        .border_1()
                        .border_color(p.warning)
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.warning)
                        .child(icon("circle-alert", 13., p.warning))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(format!("Conflict — modified after turn: {}", conflict_files.join(", "))),
                        )
                        .child(
                            div()
                                .id(("cp-conflict-x", active_t))
                                .size(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .hover(|b| b.bg(p.hover))
                                .cursor_pointer()
                                .child(icon("x", 11., p.subtle))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.sessions[shell.active].undo_conflicts = None;
                                    shell.remeasure(active_t);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id("cp-change-list")
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .px(px(6.))
                    .children(rec.files.iter().enumerate().map(|(index, file)| {
                        let selected = selected_path.as_deref() == Some(file.path.as_str());
                        let path_click = file.path.clone();
                        let path_revert = file.path.clone();
                        let row_feedback = self
                            .feedback_label(&format!("cp-file-{active_t}-{}", file.path))
                            .map(str::to_owned);
                        let group: SharedString = format!("cp-file-row-{index}").into();
                        let code = file.status.code();
                        div()
                            .id(("cp-change", index))
                            .group(group.clone())
                            .h(px(30.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(8.))
                            .text_size(px(text::UI))
                            .when(selected, |row| row.bg(p.raised))
                            .when(!selected, |row| row.hover(|row| row.bg(p.hover)))
                            .cursor_pointer()
                            .child(icon("file", 14., p.subtle))
                            .child(div().flex_1().min_w_0().truncate().child(file.path.clone()))
                            .child({
                                let path_preview = file.path.clone();
                                div()
                                    .id(("cp-preview-file", index))
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .opacity(0.)
                                    .group_hover(group.clone(), |b| b.opacity(1.))
                                    .hover(|b| b.bg(p.card))
                                    .tooltip(tooltip(p, "Preview file"))
                                    .child(icon("file-text", 12., p.muted))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        shell.open_file_preview(path_preview.clone(), None, cx);
                                    }))
                            })
                            .when(!file.binary && file.additions > 0, |row| {
                                row.child(div().font_family(theme::MONO).text_size(px(11.)).text_color(p.add).child(format!("+{}", file.additions)))
                            })
                            .when(!file.binary && file.deletions > 0, |row| {
                                row.child(div().font_family(theme::MONO).text_size(px(11.)).text_color(p.del).child(format!("-{}", file.deletions)))
                            })
                            .child(
                                div()
                                    .font_family(theme::MONO)
                                    .text_size(px(11.))
                                    .text_color(match code {
                                        "A" => p.add,
                                        "D" => p.del,
                                        _ => p.muted,
                                    })
                                    .child(code),
                            )
                            .when_some(row_feedback, |row, label| {
                                row.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .text_size(px(11.))
                                        .text_color(p.add)
                                        .child(icon("check", 11., p.add))
                                        .child(label),
                                )
                            })
                            .when(!read_only && !undone, |row| {
                                row.child(
                                    div()
                                        .id(("cp-revert-file", index))
                                        .h(px(20.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(5.))
                                        .opacity(0.)
                                        .group_hover(group, |b| b.opacity(1.))
                                        .bg(p.card)
                                        .hover(|b| b.bg(p.hover))
                                        .text_size(px(11.))
                                        .text_color(p.muted)
                                        .child("Revert")
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.revert_turn_file(active_t, path_revert.clone(), cx);
                                        })),
                                )
                            })
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.select_checkpoint_file(active_t, path_click.clone(), cx);
                            }))
                    })),
            )
            .child(
                div()
                    .id("cp-patch")
                    .flex_1()
                    .min_h_0()
                    .mt(px(8.))
                    .mx(px(10.))
                    .mb(px(10.))
                    .p(px(10.))
                    .rounded(px(radius::ROW))
                    .bg(p.strip)
                    .overflow_y_scroll()
                    .font_family(theme::MONO)
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(match patch {
                        None if selected_path.is_none() => {
                            div().text_color(p.subtle).child("Select a file to inspect its turn diff.")
                        }
                        None => div().text_color(p.subtle).child("Reading turn diff…"),
                        Some(Err(error)) => div().text_color(p.danger).child(error.clone()),
                        Some(Ok(diff_text)) => {
                            let hunks = checkpoints::parse_hunks(diff_text);
                            if hunks.is_empty() {
                                div().children(diff_text.lines().map(|line| {
                                    div().text_color(p.muted).child(line.to_owned())
                                }))
                            } else {
                                let file_path = selected_path.clone().unwrap_or_default();
                                div().flex().flex_col().gap(px(8.)).children(hunks.into_iter().map(move |hunk| {
                                    let hunk_idx = hunk.index;
                                    let hunk_header = hunk.header.clone();
                                    let path_for_hunk = file_path.clone();
                                    let hunk_for_btn = hunk.clone();
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .px(px(4.))
                                                .py(px(2.))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .bg(p.raised)
                                                .rounded(px(4.))
                                                .child(div().flex_1().truncate().text_color(p.subtle).child(hunk_header))
                                                .when(
                                                    !read_only
                                                        && !undone
                                                        && matches!(
                                                            selected_kind,
                                                            Some(
                                                                checkpoints::ChangeKind::Modified
                                                                    | checkpoints::ChangeKind::Renamed
                                                            )
                                                        ),
                                                    |hdr| {
                                                    hdr.child(
                                                        div()
                                                            .id(("cp-revert-hunk", hunk_idx))
                                                            .h(px(20.))
                                                            .px(px(6.))
                                                            .flex()
                                                            .items_center()
                                                            .rounded(px(4.))
                                                            .bg(p.card)
                                                            .hover(|b| b.bg(p.hover))
                                                            .cursor_pointer()
                                                            .text_size(px(11.))
                                                            .text_color(p.fg)
                                                            .child("Revert hunk")
                                                            .on_click(cx.listener(move |shell, _, _, cx| {
                                                                shell.revert_turn_hunk(
                                                                    active_t,
                                                                    path_for_hunk.clone(),
                                                                    hunk_for_btn.clone(),
                                                                    cx,
                                                                );
                                                            })),
                                                    )
                                                }),
                                        )
                                        .children(hunk.lines.into_iter().map(|hline| {
                                            let (prefix, text, fg, bg) = match hline {
                                                checkpoints::HunkLine::Added(s) => ("+", s, p.add, Some(p.add_bg)),
                                                checkpoints::HunkLine::Removed(s) => ("-", s, p.del, Some(p.del_bg)),
                                                checkpoints::HunkLine::Context(s) => (" ", s, p.muted, None),
                                            };
                                            div()
                                                .px(px(4.))
                                                .text_color(fg)
                                                .when_some(bg, |d, bg| d.bg(bg))
                                                .child(format!("{prefix}{text}"))
                                        }))
                                }))
                            }
                        }
                    }),
            )
    }

    /// Vertically centered right-edge navigation ticks showing each query in the active chat.
    fn turn_rail(&self, cx: &Context<Self>) -> Option<Div> {
        let p = self.palette;
        let session = self.session();
        let turns = &session.conversation.turns;
        if turns.is_empty() {
            return None;
        }
        let active_turn = active_turn_index(
            turns.len(),
            session.list.is_following_tail(),
            session.list.logical_scroll_top().item_ix,
        );
        let last_ix = turns.len() - 1;
        Some(
            div()
                .absolute()
                .right(px(8.))
                .top_0()
                .bottom_0()
                .flex()
                .items_center()
                .child(
                    div()
                        .id("turn-rail")
                        .occlude()
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .py(px(6.))
                        .px(px(5.))
                        .rounded(px(10.))
                        .hover(|r| r.bg(p.raised.opacity(0.65)))
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(2.))
                        .children(turns.iter().enumerate().map(|(i, turn)| {
                            let running = session.conversation.busy && i == last_ix;
                            let is_active = active_turn == Some(i);
                            let has_error = !running && turn_has_error(turn);
                            let preview = turn_tick_preview(turn, i, running);
                            let group_name: SharedString = format!("turn-tick-row-{i}").into();
                            let bar = if running || is_active {
                                div().w(px(18.)).h(px(3.)).rounded_full().bg(p.fg)
                            } else if has_error {
                                div()
                                    .w(px(12.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(p.danger.opacity(0.8))
                                    .group_hover(group_name.clone(), |b| b.w(px(18.)).bg(p.danger))
                            } else {
                                div()
                                    .w(px(10.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(p.muted.opacity(0.45))
                                    .group_hover(group_name.clone(), |b| b.w(px(16.)).bg(p.fg))
                            };
                            div()
                                .id(("turn-tick", i))
                                .group(group_name)
                                .h(px(12.))
                                .w(px(24.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_end()
                                .cursor_pointer()
                                .child(bar)
                                .tooltip(tooltip(p, preview))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    let active = shell.active;
                                    let session = &shell.sessions[active];
                                    let count = session.conversation.turns.len();
                                    if i + 1 == count {
                                        session.scroll_sync.invalidate();
                                        session.list.scroll_to_end();
                                        session.list.set_follow_mode(FollowMode::Tail);
                                    } else if i < count {
                                        session.scroll_sync.invalidate();
                                        session.list.set_follow_mode(FollowMode::Tail);
                                        session.list.scroll_to(ListOffset {
                                            item_ix: i,
                                            offset_in_item: px(0.),
                                        });
                                    }
                                    shell.flush_viewport_anchor_now(active, cx);
                                    cx.notify();
                                }))
                        })),
                ),
        )
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.last_system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        if !self.pending_engine_sessions.is_empty() {
            let pending = std::mem::take(&mut self.pending_engine_sessions);
            for hist in pending {
                if let Some(sid_str) = hist.resume.as_deref()
                    && self
                        .sessions
                        .iter()
                        .any(|s| !s.deleted && s.history.resume.as_deref() == Some(sid_str))
                {
                    continue;
                }
                let id = SessionId(self.next_session_id);
                self.next_session_id += 1;
                let mut session = Session::new(id, hist, self.palette, Some(&self.draft_store), Some(&self.viewport_store), window, cx);
                session.origin = SessionOrigin::Engine;
                self.sessions.push(session);
            }
        }
        let p = self.palette;
        let now = std::time::Instant::now();
        let (sidebar_width, sidebar_moving) = self.sidebar.width(now);
        // The pane's open width follows the session's normal / wide choice: a toggle animates,
        // a window resize just follows.
        let wide = self.session().history.pane.wide;
        let target = self.session().history.pane.width(
            f32::from(window.viewport_size().width),
            if self.sidebar.open { SIDEBAR_WIDTH } else { 0. },
        );
        if (self.details.open_width - target).abs() > 0.5 {
            self.details.resize(target, now, wide != self.details_wide);
        }
        self.details_wide = wide;
        let (details_width, details_moving) = self.details.width(now);
        if self.commands.is_some() && self.commands_reveal.gone(now) {
            self.commands = None;
        }
        if self.mention_popup.is_some() && self.mention_reveal.gone(now) {
            self.mention_popup = None;
        }
        if self.ctx.is_some() && self.ctx_reveal.gone(now) {
            self.ctx = None;
        }
        if self.settings.is_some() && self.settings_reveal.gone(now) {
            self.settings = None;
            if self.pending_settings_apply {
                self.pending_settings_apply = false;
                self.apply_closed_settings(cx);
            }
        }
        // Expire completed popover exit transitions once their close window finishes.
        let _ = self.menu.rendered(now, motion::reduced());
        // A pick the agent has confirmed (or answered otherwise) stops overriding the current one.
        if let Some(pending) = self.sessions[self.active].effort_pending
            && let Some(option) = self.sessions[self.active].pickers.effort()
            && option.options.get(pending).is_some_and(|(value, _)| *value == option.current)
        {
            self.sessions[self.active].effort_pending = None;
        }
        let overlay_moving = (self.commands.is_some() && self.commands_reveal.value(now).1)
            || (self.mention_popup.is_some() && self.mention_reveal.value(now).1)
            || (self.ctx.is_some() && self.ctx_reveal.value(now).1)
            || (self.settings.is_some() && self.settings_reveal.value(now).1)
            || self.gear.value(now).1
            || self.menu_morphing();
        if sidebar_moving || details_moving || overlay_moving {
            window.request_animation_frame();
        }
        if let Some(turn) = self.sessions[self.active].conversation.turns.last()
            && self.sessions[self.active].conversation.busy
        {
            let state = match turn.steps.last() {
                Some(Step::Thought(_)) => AgentState::Thinking { header: None },
                _ => AgentState::Streaming,
            };
            let activity = self.sessions[self.active].conversation.activity().to_owned();
            self.sessions[self.active].shimmer.update(&activity, &state, clock::now());
            // The shimmer sweeps per frame; everything else on a live turn ticks on the timer.
            if !motion::reduced() {
                window.request_animation_frame();
            }
        }
        let empty = self.session().conversation.turns.is_empty();
        // The butterfly flies only while the empty state is drawn and motion is allowed: advance
        // it by the real time since the last frame and ask for the next one.
        if empty && !motion::reduced() {
            let now = clock::now_ms();
            if let Some(last) = self.flight_ms {
                self.flight.advance_ms(now.saturating_sub(last));
            }
            self.flight_ms = Some(now);
            window.request_animation_frame();
        } else {
            self.flight_ms = None;
        }
        let observed_scroll = self.measure_scroll_state(self.session());
        self.session().scroll_sync.last_observed.set(Some(observed_scroll));
        let away = !empty && observed_scroll.away;
        let show_jump_pill = should_show_jump_pill(away, self.session().last_layout_size.get().1);
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.header(cx))
            .child(if empty {
                div().flex_1().min_h_0().child(self.empty_state(window, cx))
            } else {
                let weak = self.weak.clone();
                let transcript = list(self.session().list.clone(), move |index, _, cx| {
                    weak.upgrade()
                        .map(|shell| shell.read(cx).turn_el(index))
                        .unwrap_or_else(|| div().into_any_element())
                })
                .size_full();
                let probe_sid = self.session().id;
                let probe_size = Rc::clone(&self.session().last_layout_size);
                let probe_pending = Rc::clone(&self.session().layout_reconcile_pending);
                let probe_needs_restore = self.session().pending_restore_anchor.is_some();
                let probe_weak = self.weak.clone();
                let layout_probe = canvas(
                    move |bounds, window, cx| {
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let (prev_w, prev_h) = probe_size.get();
                        let size_changed = (w - prev_w).abs() > 0.5 || (h - prev_h).abs() > 0.5;
                        if (size_changed || probe_needs_restore) && !probe_pending.get() {
                            probe_pending.set(true);
                            let pending_clear = Rc::clone(&probe_pending);
                            let weak = probe_weak.clone();
                            window.defer(cx, move |window, cx| {
                                pending_clear.set(false);
                                let _ = weak.update(cx, |shell, cx| {
                                    shell.reconcile_viewport_after_layout(
                                        probe_sid, w, h, window, cx,
                                    );
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0();
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .child(transcript)
                    .child(layout_probe)
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .h(px(48.))
                            .bg(gpui::linear_gradient(
                                180.,
                                gpui::linear_color_stop(p.surface.opacity(0.), 0.),
                                gpui::linear_color_stop(p.surface, 1.),
                            )),
                    )
                    .children(self.turn_rail(cx))
                    .when(show_jump_pill, |area| {
                        area.child(
                            div()
                                .absolute()
                                .bottom(px(12.))
                                .left_0()
                                .right_0()
                                .pr(px(36.))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .id("jump-latest")
                                        .size(px(32.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .bg(p.raised)
                                        .border_1()
                                        .border_color(p.border)
                                        .hover(|b| b.bg(p.hover))
                                        .cursor_pointer()
                                        .tooltip(tooltip(p, "Jump to latest"))
                                        .child(icon("arrow-down", 16., p.fg))
                                        .on_click(cx.listener(|shell, _, _, cx| {
                                            let active = shell.active;
                                            let session = &shell.sessions[active];
                                            session.scroll_sync.invalidate();
                                            let list = &session.list;
                                            list.scroll_to_end();
                                            list.set_follow_mode(FollowMode::Tail);
                                            shell.flush_viewport_anchor_now(active, cx);
                                            cx.notify();
                                        })),
                                ),
                        )
                    })
            })
            .when(!empty, |m| {
                m.child(
                    div()
                        .flex_none()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .pt(px(8.))
                        .px(px(24.))
                        .pb(px(10.))
                        .child(div().w_full().max_w(px(COLUMN - 48.)).child(self.composer(window, cx)))
                        .child(
                            div()
                                .pt(px(6.))
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.subtle)
                                .child("Prime Agent can make mistakes. Check important changes."),
                        ),
                )
            });
        // Right of the sidebar: the title strip (caption buttons at its end), then the
        // conversation and the right pane side by side. Nothing is laid over anything.
        let pane = pane_slot(details_width, self.details.inner_width(now), self.right_pane(window, cx));
        let content = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.title_strip(false, window, cx))
            .child(div().flex_1().min_h_0().flex().child(main).child(pane));
        // Settings covers the window with its own title strip and caption buttons.
        // It fades in, rises 10 px and grows from 0.98 to 1 (its edges move in 1% of the window
        // each side), and closes the same way, faster.
        let (shown, _) = self.settings_reveal.value(now);
        let rest = 1. - shown;
        let rise = 10. * rest;
        let settings_open = self.settings_reveal.shown();
        let settings_screen = self.settings.clone().map(|settings| {
            div()
                .absolute()
                .inset_0()
                .top(px(rise))
                .bottom(px(-rise))
                .opacity(shown)
                .when(settings_open, |screen| screen.occlude())
                .flex()
                .flex_col()
                .bg(p.window)
                .child(self.title_strip(true, window, cx))
                .child(div().flex_1().min_h_0().child(settings))
        });
        div()
            .id("prime-desktop")
            .key_context("PrimeDesktop")
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &NewSession, window, cx| {
                let workspace = shell.session().history.workspace.clone();
                shell.new_session(workspace, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &OpenWorkspace, window, cx| shell.choose_paths(true, window, cx)))
            .on_action(cx.listener(|shell, _: &AttachFiles, window, cx| shell.choose_paths(false, window, cx)))
            .on_action(cx.listener(|shell, _: &ToggleSidebar, _, cx| {
                shell.sidebar.toggle(std::time::Instant::now());
                shell.save_prefs();
                cx.notify();
            }))
            .on_action(cx.listener(|shell, _: &ToggleRightPane, _, cx| shell.toggle_details(cx)))
            .on_action(cx.listener(|shell, _: &ShowFiles, _, cx| shell.open_tab(TabKind::Files, cx)))
            .on_action(cx.listener(|shell, _: &ShowReview, _, cx| shell.open_tab(TabKind::Review, cx)))
            .on_action(cx.listener(|shell, _: &StopRun, window, cx| {
                if shell.renaming.is_some() {
                    shell.finish_rename(false, window, cx);
                } else if shell.sessions[shell.active].editing_turn.is_some() {
                    shell.cancel_edit_turn(window, cx);
                } else if shell.open_turn_menu.take().is_some() {
                    cx.notify();
                } else if shell.ctx_reveal.shown() && shell.ctx.is_some() {
                    // Escape steps out of a submenu first, then closes.
                    let in_sub = shell.ctx.as_ref().is_some_and(|m| m.in_sub && m.sub.is_some());
                    if in_sub {
                        if let Some(menu) = shell.ctx.as_mut() {
                            menu.sub = None;
                            menu.in_sub = false;
                        }
                        cx.notify();
                    } else {
                        shell.close_ctx(true, window, cx);
                    }
                } else if shell.palette_live() {
                    shell.close_palette(window, cx);
                } else if shell.mention_popup.is_some() && shell.mention_reveal.shown() {
                    shell.close_mentions(cx);
                } else if shell.menu.escape() {
                    cx.notify();
                } else if shell.sessions[shell.active].reply_to.is_some() {
                    shell.clear_reply(cx);
                } else {
                    shell.stop(cx)
                }
            }))
            .on_action(cx.listener(|shell, _: &OpenPalette, window, cx| {
                if shell.palette_live() {
                    shell.close_palette(window, cx);
                } else {
                    shell.open_palette(window, cx);
                }
            }))
            .on_action(cx.listener(|shell, _: &ToggleTheme, _, cx| shell.toggle_theme(cx)))
            .on_action(cx.listener(|shell, _: &settings::OpenSettings, window, cx| shell.open_settings(window, cx)))
            // Left / Right step the effort while the model popover is open (ahead of the
            // composer's caret moves); the context menu takes arrows, Enter and Space.
            .capture_action(cx.listener(|shell, _: &crate::input::Left, _, cx| {
                if shell.effort_key(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|shell, _: &crate::input::Right, _, cx| {
                if shell.effort_key(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
                if shell.ctx.is_some() && shell.renaming.is_none() && shell.ctx_key(event.keystroke.key.as_str(), window, cx) {
                    cx.stop_propagation();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .bg(p.window)
            .text_color(p.fg)
            .text_size(px(text::UI))
            .child(pane_slot(sidebar_width, SIDEBAR_WIDTH, self.sidebar(cx)))
            .child(content)
            .children(self.palette_overlay(now, cx))
            .children(self.context_menu(cx))
            .children(settings_screen)
    }
}

// ── small parts ──

/// The palette the saved theme and accent draw with in `window` (System reads Windows' app
/// mode).
fn palette_for(prefs: &Prefs, window: &Window) -> Palette {
    let system_dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    let palette = if prefs.theme.is_dark(system_dark) { Palette::dark() } else { Palette::light() };
    palette.with_accent(prefs.accent)
}

fn active_turn_index(turn_count: usize, following_tail: bool, scroll_top_ix: usize) -> Option<usize> {
    if turn_count == 0 {
        return None;
    }
    if following_tail {
        Some(turn_count - 1)
    } else {
        Some(scroll_top_ix.min(turn_count - 1))
    }
}

fn permission_icon(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Ask => "shield-question",
        PermissionMode::AutoEdit => "shield-edit",
        PermissionMode::ReadOnly => "shield-lock",
        PermissionMode::FullAuto => "shield-zap",
    }
}

fn turn_has_error(turn: &crate::conversation::Turn) -> bool {
    let outcome_err = turn
        .outcome
        .as_deref()
        .is_some_and(|o| !matches!(o, "" | "end_turn" | "Stopped"));
    outcome_err
        || turn
            .steps
            .iter()
            .any(|step| matches!(step, Step::Tool(tool) if tool.failed()))
}

fn turn_tick_preview(turn: &crate::conversation::Turn, index: usize, running: bool) -> String {
    let raw = turn
        .prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .or_else(|| (!turn.attachments.is_empty()).then_some("Attached files"))
        .unwrap_or("Empty prompt");
    let snippet = if raw.chars().count() > 52 {
        let head: String = raw.chars().take(51).collect();
        format!("{head}…")
    } else {
        raw.to_owned()
    };
    let suffix = if running {
        " · Running"
    } else if turn_has_error(turn) {
        " · Error"
    } else {
        ""
    };
    format!("Query {} · {snippet}{suffix}", index + 1)
}

/// The current model's context window, from its provider's saved model list
/// (Settings › Providers), when the provider states one.
fn model_window(pickers: &Pickers) -> Option<u64> {
    let model = pickers.model()?;
    let (provider, id) = providers::parse_model_value(&model.current)?;
    Catalog::load(&provider)?.models.into_iter().find(|m| m.id == id)?.context
}

/// `42s`, `3m 05s`.
fn format_elapsed(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

/// The context meter's ring, `size` px across: a track, and an arc for the share in use when
/// Prime Agent reported it (amber from 70 %, red from 85 %, the kit's thresholds). With no report
/// the track is dashed: unknown, not empty.
fn context_ring(p: Palette, ratio: Option<f32>, size: f32) -> AnyElement {
    let thresholds = prime_ui_core::composer::context::Thresholds::default();
    let stroke = if size >= 32. { 4. } else { 2. };
    let color = match ratio {
        Some(r) if r >= thresholds.critical_at => p.danger,
        Some(r) if r >= thresholds.warn_at => p.warning,
        _ => p.fg,
    };
    let ring = div()
        .relative()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .map(|ring| if size >= 32. { ring.border_4() } else { ring.border_2() })
        .border_color(p.border)
        .when(ratio.is_none(), |ring| ring.border_dashed());
    let Some(fraction) = ratio.filter(|r| *r > 0.).map(|r| r.min(1.)) else {
        return ring.into_any_element();
    };
    ring.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let center = bounds.center();
                let radius = f32::from(bounds.size.width) / 2. - stroke / 2.;
                let steps = ((fraction * 72.).ceil() as usize).max(2);
                let mut path = gpui::PathBuilder::stroke(px(stroke));
                for i in 0..=steps {
                    let angle = -std::f32::consts::FRAC_PI_2 + fraction * std::f32::consts::TAU * i as f32 / steps as f32;
                    let point = gpui::point(center.x + px(radius * angle.cos()), center.y + px(radius * angle.sin()));
                    if i == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .absolute()
        .top(px(-stroke))
        .left(px(-stroke))
        .size(px(size)),
    )
    .into_any_element()
}

fn relative_px(fraction: f32) -> gpui::DefiniteLength {
    gpui::relative(fraction)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn group_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A model's maker logo: the official colour logo when the app ships it (`crate::brands`), else
/// The kit's mark in colour (`brand_mark`) when the name resolves there, else a CPU outline.
fn model_glyph(name: &str, p: Palette) -> AnyElement {
    crate::brands::for_model(name)
        .and_then(|id| crate::brands::logo(id, 14., p))
        .or_else(|| prime_ui::brand_mark(name, 14., p.fg))
        .unwrap_or_else(|| icon("cpu", 14., p.muted).into_any_element())
}

fn tool_icon(kind: &str) -> &'static str {
    match kind {
        "read" => "file-text",
        "edit" => "pencil",
        "delete" => "trash-2",
        "move" => "move",
        "search" => "search",
        "execute" => "terminal",
        "think" => "brain",
        "fetch" => "globe",
        _ => "wrench",
    }
}

/// An ACP tool call as the kit's `ToolCall` model, for `ToolCallRowEl`. Only fields the frames
/// carried are set; timings are when this app saw the events.
fn kit_call(tool: &Tool) -> ToolCall {
    let kind = match tool.kind.as_str() {
        "read" => ToolKind::Read,
        "edit" => ToolKind::Edit,
        "delete" | "move" => ToolKind::Delete,
        "search" => ToolKind::Search,
        "execute" => ToolKind::Shell,
        "fetch" => ToolKind::Fetch,
        "think" => ToolKind::Plan,
        _ => ToolKind::from_name(&tool.title),
    };
    let target = tool
        .locations
        .first()
        .cloned()
        .map(Target::Path)
        .or_else(|| {
            tool.target.clone().map(|t| match tool.kind.as_str() {
                "execute" => Target::Command(t),
                "search" => Target::Query(t),
                "fetch" => Target::Url(t),
                "read" | "edit" | "delete" | "move" => Target::Path(t),
                _ => Target::Label(t),
            })
        })
        .unwrap_or_else(|| Target::Label(tool.title.clone()));
    let state = match tool.status.as_str() {
        "pending" => ToolCallState::Pending,
        "in_progress" => ToolCallState::Running,
        "completed" => ToolCallState::Succeeded { summary: None },
        "failed" | "error" => ToolCallState::Failed {
            kind: ToolErrorKind::Tool,
            code: None,
            message: tool_error_summary(&tool.output),
        },
        "cancelled" => ToolCallState::Cancelled { by: CancelledBy::User },
        _ => ToolCallState::Cancelled {
            by: CancelledBy::RunStopped,
        },
    };
    let start = ClockMs(tool.started_at.unwrap_or(0));
    let mut call = ToolCall::new(tool.id.clone(), tool.title.clone(), start)
        .with_kind(kind)
        .with_target(target)
        .with_state(state);
    if tool.started_at.is_some() {
        call = call.timed(start, tool.ended_at.map(ClockMs));
    }
    call
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// A thread's key in the sidebar's gliding highlight.
fn thread_key(history_key: &str) -> SharedString {
    format!("s-{history_key}").into()
}

/// Opens a folder in File Explorer.
fn open_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

fn nav_row(id: impl Into<ElementId>, p: Palette, glyph: &'static str, label: String, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(px(radius::ROW))
        .text_size(px(text::UI))
        .text_color(if active { p.fg } else { p.muted })
        .when(active, |row| row.bg(p.raised))
        .hover(|row| row.bg(p.hover).text_color(p.fg))
        .cursor_pointer()
        .child(icon(glyph, 17., p.muted))
        .child(div().flex_1().min_w_0().truncate().child(label))
}

/// A file's icon by extension: the attachment strip's set (src/strip.rs).
fn file_glyph(name: &str) -> &'static str {
    strip::file_kind(name).0.glyph()
}

/// The colour of a file kind's icon and badge; code takes its language's colour when `ext` has
/// one. Text and unknown files stay neutral.
fn kind_color(kind: strip::FileKind, ext: Option<&str>, p: Palette) -> gpui::Hsla {
    let hex = match kind {
        strip::FileKind::Code => ext.and_then(strip::language_tint).or(kind.tint()),
        _ => kind.tint(),
    };
    hex.map_or(p.muted, |hex| gpui::rgb(hex).into())
}

fn chip(p: Palette, glyph: &'static str, label: String) -> Div {
    div()
        .h(px(26.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(radius::CHIP))
        .bg(p.hover)
        .text_size(px(text::SMALL))
        .text_color(p.muted)
        .child(icon(glyph, 13., p.subtle))
        .child(div().max_w(px(240.)).truncate().child(label))
}

/// A subagent's status mark: a softly pulsing dot while it runs (steady under reduced motion),
/// a check, an alert or a stop sign after.
fn phase_mark(p: Palette, phase: Phase) -> AnyElement {
    match phase {
        Phase::Running => live_dot(p, 7.).into_any_element(),
        Phase::Done => icon("check", 13., p.muted).into_any_element(),
        Phase::Failed => icon("circle-alert", 13., p.danger).into_any_element(),
        Phase::Cancelled => icon("ban", 13., p.subtle).into_any_element(),
        Phase::Other => div()
            .size(px(7.))
            .rounded_full()
            .border_1()
            .border_color(p.subtle)
            .into_any_element(),
    }
}

/// The running dot: ink-coloured, its opacity easing between 35 % and 100 % over
/// `LIVE_DOT_MS`. The shell's ticker redraws while anything runs.
fn live_dot(p: Palette, size: f32) -> Div {
    let level = if motion::reduced() {
        1.
    } else {
        let phase = (clock::now_ms() % LIVE_DOT_MS) as f32 / LIVE_DOT_MS as f32;
        0.675 + 0.325 * (phase * std::f32::consts::TAU).cos()
    };
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(p.fg)
        .opacity(level)
}

fn footnote(p: Palette, note: String) -> Div {
    div()
        .mt(px(8.))
        .px(px(8.))
        .text_size(px(text::FOOTNOTE))
        .line_height(px(17.))
        .text_color(p.subtle)
        .child(note)
}

fn pane_note(p: Palette, glyph: &'static str, note: &str) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .px(px(24.))
        .text_size(px(text::UI))
        .text_color(p.subtle)
        .child(icon(glyph, 20., p.subtle))
        .child(div().text_center().child(note.to_owned()))
}

fn menu_heading(p: Palette, label: String) -> Div {
    div()
        .h(px(MENU_HEADING_H))
        .flex_none()
        .px(px(8.))
        .pt(px(8.))
        .text_size(px(text::FOOTNOTE))
        .text_color(p.subtle)
        .child(label)
}

fn retry_button(
    id: impl Into<ElementId>,
    p: Palette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(24.))
        .px(px(9.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(px(radius::CHIP))
        .bg(p.raised)
        .border_1()
        .border_color(p.border)
        .text_size(px(text::FOOTNOTE))
        .text_color(p.fg)
        .hover(|b| b.bg(p.hover))
        .cursor_pointer()
        .child(icon("refresh-cw", 12., p.muted))
        .child("Retry")
        .on_click(on_click)
}

fn icon_button(
    id: impl Into<ElementId>,
    p: Palette,
    glyph: &'static str,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .hover(|b| b.bg(p.hover))
        .cursor_pointer()
        .child(icon(glyph, 18., p.muted))
        .tooltip(tooltip(p, label))
        .on_click(on_click)
}

struct Tooltip {
    palette: Palette,
    label: SharedString,
}

impl Render for Tooltip {
    /// The app's own tooltip in every build: the kit's `TooltipEl` draws a drop shadow
    /// (`shadow_lg`, no way to turn it off;), and popovers here have none.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        {
            let p = self.palette;
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .text_size(px(text::FOOTNOTE))
                .text_color(p.fg)
                .child(self.label.clone())
        }
    }
}

pub(crate) fn tooltip(p: Palette, label: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let label = label.into();
    move |_, cx| {
        cx.new(|_| Tooltip {
            palette: p,
            label: label.clone(),
        })
        .into()
    }
}

fn pane_slot(width: f32, open_width: f32, content: Div) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .h_full()
        .overflow_hidden()
        .child(div().w(px(open_width)).h_full().child(content))
}

/// A side pane sliding open and shut, and (the right pane) between its normal and wide widths.
/// Under reduced motion it jumps.
struct Pane {
    open_width: f32,
    open: bool,
    initial_width: f32,
    started: Option<std::time::Instant>,
    /// The running animation is a resize of an open pane (its content follows the width
    /// instead of sliding in at full width).
    resizing: bool,
    reduced: bool,
}

impl Pane {
    fn new(open_width: f32, open: bool) -> Self {
        Self::with_motion(open_width, open, motion::reduced())
    }

    fn with_motion(open_width: f32, open: bool, reduced: bool) -> Self {
        Self {
            open_width,
            open,
            initial_width: 0.,
            started: None,
            resizing: false,
            reduced,
        }
    }

    fn toggle(&mut self, now: std::time::Instant) {
        self.initial_width = self.width(now).0;
        self.open = !self.open;
        self.resizing = false;
        self.started = (!self.reduced).then_some(now);
    }

    /// Sets the open width; `animate` eases an open pane there from where it is now.
    fn resize(&mut self, open_width: f32, now: std::time::Instant, animate: bool) {
        if animate && self.open && !self.reduced {
            self.initial_width = self.width(now).0;
            self.resizing = true;
            self.started = Some(now);
        }
        self.open_width = open_width;
    }

    /// The width the pane's content is laid out at: the open width, or the current width while
    /// a resize runs.
    fn inner_width(&self, now: std::time::Instant) -> f32 {
        let (width, moving) = self.width(now);
        if moving && self.resizing { width } else { self.open_width }
    }

    fn width(&self, now: std::time::Instant) -> (f32, bool) {
        let target = if self.open { self.open_width } else { 0. };
        let Some(started) = self.started else {
            return (target, false);
        };
        let duration = if self.open { PANE_OPEN } else { PANE_CLOSE };
        let progress = now.duration_since(started).as_secs_f32() / duration.as_secs_f32();
        if progress >= 1. {
            return (target, false);
        }
        use prime_ui_core::ease::Ease;
        let eased = prime_ui_tokens::motion::ease::OUT.ease(progress);
        (
            self.initial_width + (target - self.initial_width) * eased,
            true,
        )
    }
}

#[derive(Clone, Debug)]
struct StartupRequest<'a> {
    saved_key: Option<&'a str>,
    prefer_new: bool,
    explicit_new: bool,
    fallback_dir: PathBuf,
    is_replay: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum StartupFallback {
    Replay,
    ExplicitNew,
    FirstLaunch,
    RestoredSaved,
    RestoredMostRecent,
    ArchivedSavedKey {
        key: String,
        restored_fallback: bool,
    },
    MissingSavedKey {
        key: String,
        restored_fallback: bool,
    },
}

struct StartupPlan {
    sessions: Vec<History>,
    active: usize,
    fallback: StartupFallback,
}

/// True when the Jump-to-latest overlay pill should render without clipping on ultra-short
/// transcript viewports. `viewport_h <= 0.0` means layout has not been measured yet.
fn should_show_jump_pill(away: bool, viewport_h: f32) -> bool {
    away && (viewport_h <= 0. || viewport_h >= 76.)
}

/// Resolves whether a tool/thought activity group is expanded using an explicit user override
/// when present, so collapsing a live group stays collapsed once it settles.
fn resolve_group_open(explicit: Option<bool>, live: bool, single_or_failed: bool) -> bool {
    explicit.unwrap_or(live || single_or_failed)
}

/// Converts a markdown code-block fold key into a session-relative `"{turn}:{suffix}"` key.
fn relative_code_block_key(turn_index: usize, session_key: &str, raw_key: &str) -> String {
    let needle = format!("-{session_key}-");
    if let Some((_, rest)) = raw_key.split_once(&needle) {
        format!("{turn_index}:{rest}")
    } else {
        format!("{turn_index}:{raw_key}")
    }
}

fn leading_turn_from_key(key: &str) -> Option<usize> {
    key.split(':').next()?.parse().ok()
}

impl Session {
    fn prune_expansions_from_turn(&mut self, turn_index: usize) {
        self.group_overrides
            .retain(|k, _| leading_turn_from_key(k).is_none_or(|t| t < turn_index));
        self.full_groups
            .retain(|k| leading_turn_from_key(k).is_none_or(|t| t < turn_index));
        self.expanded_full_tools
            .retain(|k| leading_turn_from_key(k).is_none_or(|t| t < turn_index));
        self.expanded_code_blocks
            .retain(|k| leading_turn_from_key(k).is_none_or(|t| t < turn_index));
    }
}

/// True only when an async send/steer acknowledgment matches the user's current draft revision,
/// preventing delayed acknowledgments from wiping newer follow-up edits.
fn should_clear_draft_on_ack(current_revision: u64, submitted_revision: u64) -> bool {
    current_revision == submitted_revision
}

/// True only when an async send failed before acceptance and the user has not typed a newer
/// follow-up draft since the composer was cleared on send.
fn should_restore_rejected_draft(current_revision: u64, post_clear_revision: u64) -> bool {
    current_revision == post_clear_revision
}

/// Computes `(last_active_session, prefer_new_on_launch)` for `Prefs` without mutating disk.
fn compute_saved_selection(
    active_restorable_key: Option<&str>,
    active_transient_blank: bool,
    has_other_restorable: bool,
) -> (Option<String>, bool) {
    if let Some(key) = active_restorable_key {
        (Some(key.to_owned()), false)
    } else if active_transient_blank && has_other_restorable {
        (None, true)
    } else {
        (None, false)
    }
}

/// Applies startup-selection fields to `prefs`, preserving the prior selection when closing
/// an untouched `PRIME_DESKTOP_NEW=1` one-launch override.
fn apply_saved_selection(
    prefs: &mut Prefs,
    active_restorable_key: Option<&str>,
    active_transient_blank: bool,
    has_other_restorable: bool,
    on_untouched_launch_override: bool,
    workspace: PathBuf,
) {
    if on_untouched_launch_override {
        return;
    }
    let (last_active_session, prefer_new_on_launch) = compute_saved_selection(
        active_restorable_key,
        active_transient_blank,
        has_other_restorable,
    );
    prefs.last_active_session = last_active_session;
    prefs.prefer_new_on_launch = prefer_new_on_launch;
    prefs.last_workspace = Some(workspace);
}

/// Prepares the initial session list for app startup: drops untouched 0-turn ghost files,
/// preserves all saved conversations for the sidebar, and deterministically selects which
/// conversation opens without starting a prompt or creating unwanted blank shells.
fn prepare_startup_sessions(mut loaded: Vec<History>, req: StartupRequest<'_>) -> StartupPlan {
    loaded.retain(|h| h.should_persist(&h.turns, &h.draft));
    let push_blank = |sessions: &mut Vec<History>, dir: PathBuf| {
        let active = sessions.len();
        sessions.push(History::new(dir));
        active
    };

    if req.is_replay {
        let start_dir = std::env::current_dir().unwrap_or(req.fallback_dir);
        let active = push_blank(&mut loaded, start_dir);
        return StartupPlan {
            sessions: loaded,
            active,
            fallback: StartupFallback::Replay,
        };
    }

    if req.explicit_new || req.prefer_new {
        let active = push_blank(&mut loaded, req.fallback_dir);
        return StartupPlan {
            sessions: loaded,
            active,
            fallback: StartupFallback::ExplicitNew,
        };
    }

    let most_recent_eligible = |sessions: &[History]| sessions.iter().rposition(|h| !h.meta.archived);

    if let Some(saved) = req.saved_key.map(str::trim).filter(|k| !k.is_empty()) {
        if let Some(idx) = loaded.iter().position(|h| h.key == saved) {
            if !loaded[idx].meta.archived {
                return StartupPlan {
                    sessions: loaded,
                    active: idx,
                    fallback: StartupFallback::RestoredSaved,
                };
            }
            let (active, restored_fallback) = match most_recent_eligible(&loaded) {
                Some(fallback_idx) => (fallback_idx, true),
                None => (push_blank(&mut loaded, req.fallback_dir), false),
            };
            return StartupPlan {
                sessions: loaded,
                active,
                fallback: StartupFallback::ArchivedSavedKey {
                    key: saved.to_owned(),
                    restored_fallback,
                },
            };
        }
        let (active, restored_fallback) = match most_recent_eligible(&loaded) {
            Some(fallback_idx) => (fallback_idx, true),
            None => (push_blank(&mut loaded, req.fallback_dir), false),
        };
        return StartupPlan {
            sessions: loaded,
            active,
            fallback: StartupFallback::MissingSavedKey {
                key: saved.to_owned(),
                restored_fallback,
            },
        };
    }

    match most_recent_eligible(&loaded) {
        Some(active) => StartupPlan {
            sessions: loaded,
            active,
            fallback: StartupFallback::RestoredMostRecent,
        },
        None => {
            let active = push_blank(&mut loaded, req.fallback_dir);
            StartupPlan {
                sessions: loaded,
                active,
                fallback: StartupFallback::FirstLaunch,
            }
        }
    }
}

fn startup_fallback_notice(fallback: &StartupFallback, missing_workspace: Option<&Path>) -> Option<String> {
    let mut parts = Vec::new();
    match fallback {
        StartupFallback::ArchivedSavedKey {
            restored_fallback: true,
            ..
        } => parts.push("Previous conversation is archived — opened most recent active session.".into()),
        StartupFallback::ArchivedSavedKey {
            restored_fallback: false,
            ..
        } => parts.push("Previous conversation is archived — started a new session.".into()),
        StartupFallback::MissingSavedKey {
            restored_fallback: true,
            ..
        } => parts.push("Previous conversation could not be found — opened most recent session.".into()),
        StartupFallback::MissingSavedKey {
            restored_fallback: false,
            ..
        } => parts.push("Previous conversation could not be found — started a new session.".into()),
        StartupFallback::Replay
        | StartupFallback::ExplicitNew
        | StartupFallback::FirstLaunch
        | StartupFallback::RestoredSaved
        | StartupFallback::RestoredMostRecent => {}
    }
    if let Some(path) = missing_workspace {
        parts.push(format!("Folder not found: {}", path.display()));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn wide_toggle_eases_between_widths_and_content_follows() {
        let start = Instant::now();
        let mut pane = Pane::with_motion(380., true, false);
        pane.resize(612., start, true);
        let mid = start + PANE_OPEN / 2;
        let (width, moving) = pane.width(mid);
        assert!(moving && width > 380. && width < 612.);
        assert_eq!(pane.inner_width(mid), width);
        assert_eq!(pane.width(start + PANE_OPEN), (612., false));
        assert_eq!(pane.inner_width(start + PANE_OPEN), 612.);
        // A window resize follows at once.
        pane.resize(700., start + PANE_OPEN, false);
        assert_eq!(pane.width(start + PANE_OPEN), (700., false));
    }

    #[test]
    fn reduced_motion_jumps() {
        let start = Instant::now();
        let mut pane = Pane::with_motion(380., false, true);
        pane.toggle(start);
        assert_eq!(pane.width(start), (380., false));
        pane.resize(612., start, true);
        assert_eq!(pane.width(start), (612., false));
    }

    #[test]
    fn pane_reverses_from_its_current_width() {
        let start = Instant::now();
        let mut pane = Pane::with_motion(254., false, false);
        pane.toggle(start);

        let reversal = start + PANE_OPEN / 2;
        let (width, animating) = pane.width(reversal);
        assert!(animating && width > 0. && width < 254.);

        pane.toggle(reversal);
        assert_eq!(pane.width(reversal), (width, true));
        assert_eq!(pane.width(reversal + PANE_CLOSE), (0., false));
    }

    #[test]
    fn closed_pane_stays_hidden_until_it_is_opened() {
        let start = Instant::now();
        let mut pane = Pane::with_motion(188., false, false);
        assert_eq!(pane.width(start), (0., false));

        pane.toggle(start);
        assert_eq!(pane.width(start + PANE_OPEN), (188., false));
    }

    #[test]
    fn acp_tool_maps_to_kit_row_model() {
        let tool = Tool {
            id: "t".into(),
            title: "cargo test".into(),
            status: "completed".into(),
            output: String::new(),
            stderr: String::new(),
            exit_code: None,
            expanded: false,
            kind: "execute".into(),
            target: Some("cargo test".into()),
            command: None,
            locations: Vec::new(),
            tool_locations: Vec::new(),
            terminals: Vec::new(),
            code: None,
            diff_count: None,
            diffs: Vec::new(),
            started_at: Some(1_000),
            ended_at: Some(1_400),
        };
        let call = kit_call(&tool);
        assert_eq!(call.kind, ToolKind::Shell);
        assert_eq!(call.target, Some(Target::Command("cargo test".into())));
        assert!(matches!(call.state, ToolCallState::Succeeded { .. }));
        assert_eq!(call.duration(ClockMs(5_000)), Some(Duration::from_millis(400)));
    }

    #[test]
    fn failed_acp_tool_maps_real_error_text_to_kit_row_model() {
        let tool = Tool {
            id: "call_1".into(),
            title: "Python cell".into(),
            status: "failed".into(),
            output: "kernel startup failed after 15997ms: uv pip install failed\ncause: SystemTime must be later than UNIX_EPOCH".into(),
            stderr: String::new(),
            exit_code: None,
            expanded: false,
            kind: "execute".into(),
            target: Some("import heapq".into()),
            command: None,
            locations: Vec::new(),
            tool_locations: Vec::new(),
            terminals: Vec::new(),
            code: None,
            diff_count: None,
            diffs: Vec::new(),
            started_at: Some(1_000),
            ended_at: Some(16_997),
        };
        let call = kit_call(&tool);
        assert!(matches!(
            call.state,
            ToolCallState::Failed {
                kind: ToolErrorKind::Tool,
                code: None,
                message: Some(ref msg),
            } if msg.contains("kernel startup failed") && msg.contains("SystemTime must be later than UNIX_EPOCH")
        ));
    }

    #[test]
    fn workspace_keys_normalize_trailing_separators() {
        let a = normalize_workspace_key(Path::new(r"D:\Prime Agent Dektop\app\"));
        let b = normalize_workspace_key(Path::new(r"D:\Prime Agent Dektop\app"));
        assert_eq!(a, b);
        #[cfg(windows)]
        assert_eq!(a, normalize_workspace_key(Path::new(r"d:\prime agent dektop\app/")));
    }

    #[test]
    fn turn_rail_tracks_active_errors_and_previews() {
        assert_eq!(active_turn_index(0, true, 0), None);
        assert_eq!(active_turn_index(4, true, 1), Some(3));
        assert_eq!(active_turn_index(4, false, 1), Some(1));
        assert_eq!(active_turn_index(4, false, 99), Some(3));

        let ok_turn = crate::conversation::Turn {
            prompt: "Write Johnson's algorithm in Python".into(),
            attachments: Vec::new(),
            reply_to: None,
            edited: false,
            prior_steps: Vec::new(),
            changes: None,
            steps: Vec::new(),
            outcome: Some("end_turn".into()),
            worked_ms: Some(1200),
            started_at: None,
        };
        assert!(!turn_has_error(&ok_turn));
        assert_eq!(
            turn_tick_preview(&ok_turn, 0, false),
            "Query 1 · Write Johnson's algorithm in Python"
        );
        assert_eq!(
            turn_tick_preview(&ok_turn, 1, true),
            "Query 2 · Write Johnson's algorithm in Python · Running"
        );

        let err_turn = crate::conversation::Turn {
            prompt: "Run failing cell".into(),
            attachments: Vec::new(),
            reply_to: None,
            edited: false,
            prior_steps: Vec::new(),
            changes: None,
            steps: vec![Step::Tool(Tool {
                id: "1".into(),
                title: "Python".into(),
                status: "failed".into(),
                output: "error".into(),
                stderr: String::new(),
                exit_code: None,
                expanded: false,
                kind: "execute".into(),
                target: None,
                command: None,
                locations: Vec::new(),
                tool_locations: Vec::new(),
                terminals: Vec::new(),
                code: None,
                diff_count: None,
                diffs: Vec::new(),
                started_at: None,
                ended_at: None,
            })],
            outcome: None,
            worked_ms: None,
            started_at: None,
        };
        assert!(turn_has_error(&err_turn));
        assert_eq!(
            turn_tick_preview(&err_turn, 2, false),
            "Query 3 · Run failing cell · Error"
        );
    }

    fn saved_turn_history(workspace: PathBuf, key: &str, prompt: &str) -> History {
        let mut h = History::new(workspace);
        h.key = key.into();
        h.turns.push(crate::conversation::Turn {
            prompt: prompt.into(),
            attachments: Vec::new(),
            reply_to: None,
            edited: false,
            prior_steps: Vec::new(),
            changes: None,
            steps: Vec::new(),
            outcome: Some("end_turn".into()),
            worked_ms: Some(100),
            started_at: None,
        });
        h
    }

    #[test]
    fn restore_saved_eligible_session_does_not_append_blank() {
        let workspace = PathBuf::from(r"d:\workspace-test");
        let h = saved_turn_history(workspace.clone(), "saved-eligible-key", "Saved chat");
        let plan = prepare_startup_sessions(
            vec![h],
            StartupRequest {
                saved_key: Some("saved-eligible-key"),
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace,
                is_replay: false,
            },
        );
        assert_eq!(plan.fallback, StartupFallback::RestoredSaved);
        assert_eq!(plan.sessions.len(), 1, "must not append unwanted blank session");
        assert_eq!(plan.active, 0);
        assert_eq!(plan.sessions[plan.active].key, "saved-eligible-key");
    }

    #[test]
    fn ten_open_close_cycles_restore_selected_key_with_zero_ghost_files() {
        let workspace = PathBuf::from(r"d:\workspace-test");
        let mut initial = vec![
            History::new(workspace.clone()),
            saved_turn_history(workspace.clone(), "sess-target", "Target chat"),
            saved_turn_history(workspace.clone(), "sess-newer", "Newer chat"),
        ];
        // Strip untouched ghost entry before persisting, just as runtime save_session does.
        initial.retain(|entry| entry.should_persist(&entry.turns, &entry.draft));
        let mut persisted_json = serde_json::to_string(&initial).expect("serialize sessions");
        let mut saved_key: Option<String> = Some("sess-target".into());
        let mut prefer_new = false;

        for cycle in 0..10 {
            let on_disk: Vec<History> =
                serde_json::from_str(&persisted_json).expect("deserialize sessions");
            let plan = prepare_startup_sessions(
                on_disk,
                StartupRequest {
                    saved_key: saved_key.as_deref(),
                    prefer_new,
                    explicit_new: false,
                    fallback_dir: workspace.clone(),
                    is_replay: false,
                },
            );
            assert_eq!(plan.fallback, StartupFallback::RestoredSaved, "cycle {cycle}");
            assert_eq!(plan.sessions.len(), 2, "cycle {cycle}: must not append blank shell");
            assert_eq!(plan.sessions[plan.active].key, "sess-target", "cycle {cycle}");
            let (next_key, next_prefer_new) = compute_saved_selection(
                Some(&plan.sessions[plan.active].key),
                false,
                true,
            );
            saved_key = next_key;
            prefer_new = next_prefer_new;
            assert!(!prefer_new);

            let persisted: Vec<History> = plan
                .sessions
                .into_iter()
                .filter(|h| h.should_persist(&h.turns, &h.draft))
                .collect();
            assert_eq!(persisted.len(), 2, "cycle {cycle}: zero history growth");
            persisted_json = serde_json::to_string(&persisted).expect("re-serialize sessions");
        }
    }

    #[test]
    fn first_launch_and_explicit_new_persist_zero_ghost_files() {
        let workspace = PathBuf::from(r"d:\workspace-test");
        // 10 empty first-launch cycles
        let mut persisted: Vec<History> = Vec::new();
        for _ in 0..10 {
            let plan = prepare_startup_sessions(
                persisted,
                StartupRequest {
                    saved_key: None,
                    prefer_new: false,
                    explicit_new: false,
                    fallback_dir: workspace.clone(),
                    is_replay: false,
                },
            );
            assert_eq!(plan.fallback, StartupFallback::FirstLaunch);
            assert_eq!(plan.sessions.len(), 1);
            assert!(plan.sessions[plan.active].turns.is_empty());
            let (k, pn) = compute_saved_selection(None, true, false);
            assert_eq!((k, pn), (None, false));
            persisted = plan
                .sessions
                .into_iter()
                .filter(|h| h.should_persist(&h.turns, &h.draft))
                .collect();
            assert!(persisted.is_empty());
        }

        // Explicit New / prefer_new_on_launch wins over saved key without creating ghost files.
        let saved = vec![saved_turn_history(workspace.clone(), "sess-a", "A")];
        let plan = prepare_startup_sessions(
            saved,
            StartupRequest {
                saved_key: Some("sess-a"),
                prefer_new: true,
                explicit_new: false,
                fallback_dir: workspace.clone(),
                is_replay: false,
            },
        );
        assert_eq!(plan.fallback, StartupFallback::ExplicitNew);
        assert_eq!(plan.sessions.len(), 2);
        assert_eq!(plan.active, 1);
        assert!(plan.sessions[plan.active].turns.is_empty());
        let (k, pn) = compute_saved_selection(None, true, true);
        assert_eq!((k, pn), (None, true));

        let env_new = prepare_startup_sessions(
            vec![saved_turn_history(workspace.clone(), "sess-a", "A")],
            StartupRequest {
                saved_key: Some("sess-a"),
                prefer_new: false,
                explicit_new: true,
                fallback_dir: workspace,
                is_replay: false,
            },
        );
        assert_eq!(env_new.fallback, StartupFallback::ExplicitNew);
        assert!(env_new.sessions[env_new.active].turns.is_empty());
    }

    #[test]
    fn prime_desktop_new_override_does_not_persist_when_closed_untouched() {
        let prior_ws = PathBuf::from(r"d:\prior-workspace");
        let override_ws = PathBuf::from(r"d:\override-workspace");
        let mut prefs = Prefs {
            last_active_session: Some("0001-target".into()),
            prefer_new_on_launch: false,
            last_workspace: Some(prior_ws.clone()),
            ..Prefs::default()
        };

        // Case (a): PRIME_DESKTOP_NEW=1 closed untouched preserves prior selection and workspace.
        apply_saved_selection(&mut prefs, None, true, true, true, override_ws.clone());
        assert_eq!(prefs.last_active_session.as_deref(), Some("0001-target"));
        assert!(!prefs.prefer_new_on_launch);
        assert_eq!(prefs.last_workspace.as_deref(), Some(prior_ws.as_path()));

        // Next launch without PRIME_DESKTOP_NEW still restores 0001-target.
        let next = prepare_startup_sessions(
            vec![
                saved_turn_history(prior_ws.clone(), "0001-target", "Target"),
                saved_turn_history(prior_ws.clone(), "0002-newer", "Newer"),
            ],
            StartupRequest {
                saved_key: prefs.last_active_session.as_deref(),
                prefer_new: prefs.prefer_new_on_launch,
                explicit_new: false,
                fallback_dir: prior_ws.clone(),
                is_replay: false,
            },
        );
        assert_eq!(next.fallback, StartupFallback::RestoredSaved);
        assert_eq!(next.sessions[next.active].key, "0001-target");

        // Case (b): typing/saving in the override session or switching clears the override and
        // persists the new active restorable key.
        apply_saved_selection(
            &mut prefs,
            Some("0003-new-chat"),
            false,
            true,
            false,
            override_ws.clone(),
        );
        assert_eq!(prefs.last_active_session.as_deref(), Some("0003-new-chat"));
        assert!(!prefs.prefer_new_on_launch);
        assert_eq!(prefs.last_workspace.as_deref(), Some(override_ws.as_path()));

        // Case (c): deliberate in-app New blank leave sets prefer_new_on_launch = true and clears
        // last_active_session.
        apply_saved_selection(&mut prefs, None, true, true, false, prior_ws.clone());
        assert_eq!(prefs.last_active_session, None);
        assert!(prefs.prefer_new_on_launch);
        assert_eq!(prefs.last_workspace.as_deref(), Some(prior_ws.as_path()));
    }

    #[test]
    fn draft_ack_clears_only_matching_submitted_revision() {
        assert!(should_clear_draft_on_ack(3, 3));
        assert!(!should_clear_draft_on_ack(4, 3));
        assert!(!should_clear_draft_on_ack(0, 1));
    }

    #[test]
    fn rejected_send_restores_only_if_composer_untouched_since_clear() {
        assert!(should_restore_rejected_draft(5, 5));
        assert!(!should_restore_rejected_draft(6, 5));
        assert!(!should_restore_rejected_draft(0, 1));
    }

    #[test]
    fn group_override_stays_closed_across_live_to_settled() {
        // Default: live multi-step opens; settled multi-step closes.
        assert!(resolve_group_open(None, true, false));
        assert!(!resolve_group_open(None, false, false));
        // User explicitly collapsed while live -> stays closed once settled!
        assert!(!resolve_group_open(Some(false), true, false));
        assert!(!resolve_group_open(Some(false), false, false));
        // User explicitly opened settled group -> stays open.
        assert!(resolve_group_open(Some(true), false, false));
    }

    #[test]
    fn relative_code_block_key_strips_session_key_and_prunes_by_turn() {
        let k = relative_code_block_key(2, "sess-abc", "md-sess-abc-2-0-0-code-fold");
        assert_eq!(k, "2:2-0-0-code-fold");
        assert_eq!(leading_turn_from_key(&k), Some(2));
        assert_eq!(leading_turn_from_key("0:md:3"), Some(0));
    }

    #[test]
    fn persisted_opaque_thought_with_expanded_true_never_expands() {
        use crate::conversation::Thought;
        for opaque in [
            "rt1.deadbeefcafebabe",
            "#1.0.opaque-envelope",
            "gAAAAABlXyZ1234567890abcdef1234567890abcdef",
        ] {
            let th = Thought {
                text: opaque.to_owned(),
                expanded: true,
                ..Thought::default()
            };
            let pres = thought_row_presentation(&th, false);
            assert!(!pres.expandable, "opaque payload must not be expandable: {opaque}");
            assert!(pres.expanded_markdown.is_none(), "opaque payload must not render markdown: {opaque}");
        }
    }

    #[test]
    fn startup_fallbacks_handle_archived_missing_upgrade_corrupt_and_replay() {
        let workspace = PathBuf::from(r"d:\workspace-test");

        // Upgrade from v1.3.7 (no saved key, prefer_new=false) restores most recent eligible.
        let upgrade = prepare_startup_sessions(
            vec![
                saved_turn_history(workspace.clone(), "sess-1", "One"),
                saved_turn_history(workspace.clone(), "sess-2", "Two"),
            ],
            StartupRequest {
                saved_key: None,
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace.clone(),
                is_replay: false,
            },
        );
        assert_eq!(upgrade.fallback, StartupFallback::RestoredMostRecent);
        assert_eq!(upgrade.sessions[upgrade.active].key, "sess-2");

        // Archived saved key falls back to most recent active eligible with visible notice.
        let mut archived = saved_turn_history(workspace.clone(), "sess-arch", "Archived");
        archived.meta.set_archived(true);
        let arch_plan = prepare_startup_sessions(
            vec![
                saved_turn_history(workspace.clone(), "sess-live", "Live"),
                archived,
            ],
            StartupRequest {
                saved_key: Some("sess-arch"),
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace.clone(),
                is_replay: false,
            },
        );
        assert_eq!(
            arch_plan.fallback,
            StartupFallback::ArchivedSavedKey {
                key: "sess-arch".into(),
                restored_fallback: true
            }
        );
        assert_eq!(arch_plan.sessions[arch_plan.active].key, "sess-live");
        assert!(
            startup_fallback_notice(&arch_plan.fallback, None)
                .unwrap()
                .contains("archived")
        );

        // Missing/deleted saved key when all remaining are archived starts a blank with notice.
        let mut only_arch = saved_turn_history(workspace.clone(), "sess-arch", "Archived");
        only_arch.meta.set_archived(true);
        let miss_blank = prepare_startup_sessions(
            vec![only_arch],
            StartupRequest {
                saved_key: Some("sess-gone"),
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace.clone(),
                is_replay: false,
            },
        );
        assert_eq!(
            miss_blank.fallback,
            StartupFallback::MissingSavedKey {
                key: "sess-gone".into(),
                restored_fallback: false
            }
        );
        assert!(miss_blank.sessions[miss_blank.active].turns.is_empty());
        assert!(
            startup_fallback_notice(&miss_blank.fallback, Some(Path::new(r"d:\missing-dir")))
                .unwrap()
                .contains("Folder not found")
        );

        // Corrupt sibling JSON on disk does not block restoring healthy saved key.
        let dir = std::env::temp_dir().join(format!("pad-d02-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut h_ok = saved_turn_history(workspace.clone(), "sess-healthy", "Healthy");
        let turns = std::mem::take(&mut h_ok.turns);
        let pickers = h_ok.pickers.clone();
        let ledger = h_ok.ledger.clone();
        h_ok.save_to(&dir, &turns, &pickers, &ledger, "")
            .unwrap();
        std::fs::write(dir.join("0000-broken.json"), b"{corrupt").unwrap();
        let (loaded, skipped) = History::read_all_from(&dir).unwrap();
        assert_eq!(skipped.len(), 1);
        let corrupt_plan = prepare_startup_sessions(
            loaded,
            StartupRequest {
                saved_key: Some("sess-healthy"),
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace.clone(),
                is_replay: false,
            },
        );
        assert_eq!(corrupt_plan.fallback, StartupFallback::RestoredSaved);
        assert_eq!(corrupt_plan.sessions[corrupt_plan.active].key, "sess-healthy");
        let _ = std::fs::remove_dir_all(&dir);

        // Replay mode keeps sidebar history intact and selects a transient replay session.
        let replay_plan = prepare_startup_sessions(
            vec![saved_turn_history(workspace.clone(), "sess-a", "A")],
            StartupRequest {
                saved_key: Some("sess-a"),
                prefer_new: false,
                explicit_new: false,
                fallback_dir: workspace,
                is_replay: true,
            },
        );
        assert_eq!(replay_plan.fallback, StartupFallback::Replay);
        assert_eq!(replay_plan.sessions.len(), 2);
        assert_eq!(replay_plan.active, 1);
        assert!(replay_plan.sessions[replay_plan.active].turns.is_empty());
    }

    fn load_tall_scroll_history(workspace: PathBuf, label: &str) -> History {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/tall-scroll.jsonl");
        let text = std::fs::read_to_string(&path).expect("read tall-scroll.jsonl");
        let prompt = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("// prompt:"))
            .map(|p| p.trim().to_owned())
            .unwrap_or_else(|| "Tall scroll report".into());
        let mut conv = Conversation::default();
        conv.submit(format!("{label}: {prompt}"), Vec::new(), false);
        for frame in crate::agent::fixture_frames(&text) {
            for event in acp::wire::replay_events(&frame) {
                conv.apply(event);
            }
        }
        assert!(!conv.busy, "tall-scroll fixture must terminate cleanly");
        assert_eq!(conv.turns.len(), 1);
        let mut h = History::new(workspace);
        h.turns = conv.turns;
        h
    }

    #[test]
    fn scroll_distance_and_72px_threshold_boundary() {
        assert_eq!(scroll_distance_from_bottom(0., 0.), 0.);
        assert_eq!(scroll_distance_from_bottom(-10., 0.), 0.);
        assert_eq!(scroll_distance_from_bottom(f32::NAN, 0.), 0.);
        assert_eq!(scroll_distance_from_bottom(1000., f32::INFINITY), 0.);
        // Overscroll clamping
        assert_eq!(scroll_distance_from_bottom(1000., -50.), 1000.);
        assert_eq!(scroll_distance_from_bottom(1000., 1080.), 0.);
        // Empty turns or following tail always false
        assert!(!away_from_latest_metrics(false, false, 1000., 0.));
        assert!(!away_from_latest_metrics(true, true, 1000., 0.));
        // Exact 71 / 72 / 73 px threshold
        assert!(!away_from_latest_metrics(true, false, 1000., 929.)); // 71 px away
        assert!(!away_from_latest_metrics(true, false, 1000., 928.)); // 72 px away
        assert!(away_from_latest_metrics(true, false, 1000., 927.));  // 73 px away
        assert!(away_from_latest_metrics(true, false, 1000., 927.01 - 0.5)); // > 72 px
    }

    #[test]
    fn scroll_handler_has_no_strong_list_state_cycle() {
        struct DropFlag(Rc<Cell<bool>>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }

        // Control: prove the old strong self-capture pattern leaks ListState & its closure.
        let old_dropped = Rc::new(Cell::new(false));
        {
            let list = ListState::new(1, ListAlignment::Top, px(800.));
            let captured = list.clone();
            let flag = DropFlag(Rc::clone(&old_dropped));
            list.set_scroll_handler(move |_, _, _| {
                let _ = (&captured, &flag);
            });
            drop(list);
        }
        assert!(
            !old_dropped.get(),
            "old self-capturing scroll handler must leak via Rc cycle"
        );

        // New cycle-free pattern: dropping ListState immediately drops the ScrollSync clone
        // held inside the handler closure (strong_count drops from 2 back to 1).
        let sync = ScrollSync::new(0);
        let new_dropped = Rc::new(Cell::new(false));
        {
            let list = ListState::new(1, ListAlignment::Top, px(800.));
            let flag = DropFlag(Rc::clone(&new_dropped));
            let sync_clone = Rc::clone(&sync);
            list.set_scroll_handler(move |_event, _window, _cx| {
                let _ = (&sync_clone, &flag);
            });
            assert_eq!(Rc::strong_count(&sync), 2);
            drop(list);
        }
        assert!(
            new_dropped.get(),
            "cycle-free scroll handler must drop immediately with ListState"
        );
        assert_eq!(Rc::strong_count(&sync), 1);
    }

    #[test]
    fn scroll_sync_coalescing_and_clear_on_drop() {
        let sync = ScrollSync::new(0);
        assert!(!sync.is_pending());
        sync.pending.set(Some(0));
        assert!(sync.is_pending());

        // Invalidating bumps generation and clears pending.
        sync.invalidate();
        assert_eq!(sync.generation.get(), 1);
        assert!(!sync.is_pending());

        // A new callback registered for generation 1 sets pending = Some(1).
        sync.pending.set(Some(1));
        assert!(sync.is_pending());

        // A stale gen-0 ClearPendingOnDrop must NOT wipe gen-1's pending flag.
        {
            let _stale = ClearPendingOnDrop {
                pending: &sync.pending,
                expected_gen: 0,
            };
        }
        assert_eq!(sync.pending.get(), Some(1));
        assert!(sync.is_pending());

        // Matching gen-1 ClearPendingOnDrop clears pending unconditionally on exit.
        {
            let _current = ClearPendingOnDrop {
                pending: &sync.pending,
                expected_gen: 1,
            };
        }
        assert_eq!(sync.pending.get(), None);
        assert!(!sync.is_pending());
    }

    #[test]
    fn gpui_scroll_input_path_regression() {
        use gpui::{
            Bounds, Modifiers, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase,
            WindowBounds, WindowOptions, point, size,
        };
        use std::sync::{Arc, Mutex};

        let result: Arc<Mutex<Option<Result<(), String>>>> = Arc::new(Mutex::new(None));
        let result_out = Arc::clone(&result);
        let ws = PathBuf::from(r"D:\synthetic-scroll-test");

        gpui_platform::application()
            .with_assets(crate::assets::Assets)
            .run(move |cx: &mut gpui::App| {
                let opened = cx.open_window(
                    WindowOptions {
                        show: true,
                        focus: false,
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(20.), px(20.)),
                            size(px(1280.), px(720.)),
                        ))),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let histories = vec![
                            load_tall_scroll_history(ws.clone(), "Session A"),
                            load_tall_scroll_history(ws.clone(), "Session B"),
                        ];
                        cx.new(|cx| Shell::new_for_scroll_test(histories, 0, window, cx))
                    },
                );

                let window_handle = match opened {
                    Ok(handle) => handle,
                    Err(err) => {
                        *result_out.lock().unwrap() = Some(Err(format!(
                            "open GPUI window for scroll regression failed: {err}"
                        )));
                        cx.quit();
                        return;
                    }
                };
                let any_win: gpui::AnyWindowHandle = window_handle.into();

                cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                    fn run_in_app<F: FnOnce(&mut gpui::App)>(
                        cx: &gpui::AsyncApp,
                        f: F,
                    ) -> Result<(), String> {
                        cx.update(|cx: &mut gpui::App| {
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(cx)))
                                .map_err(|payload| {
                                    payload
                                        .downcast_ref::<&str>()
                                        .map(|s| (*s).to_owned())
                                        .or_else(|| payload.downcast_ref::<String>().cloned())
                                        .unwrap_or_else(|| "unknown panic".into())
                                })
                        })
                    }

                    let outcome: Result<(), String> = (|| async {
                        // Let initial Win32 placement/WM_SIZE settle on the foreground executor.
                        cx.foreground_executor().spawn(async {}).await;

                        let pump_draw = move |cx: &mut gpui::App| {
                            any_win
                                .update(cx, |_view, window, cx| {
                                    let _ = window.draw(cx);
                                })
                                .expect("pump_draw");
                        };

                        let scroll_pos = move |cx: &mut gpui::App| -> gpui::Point<Pixels> {
                            window_handle
                                .update(cx, |shell, _window, _cx| {
                                    shell.session().list.viewport_bounds().center()
                                })
                                .expect("read list viewport center")
                        };

                        let send_wheel_px = move |dy: f32, cx: &mut gpui::App| {
                            let pos = scroll_pos(cx);
                            any_win
                                .update(cx, |_view, window, cx| {
                                    window.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position: pos,
                                            pressed_button: None,
                                            modifiers: Modifiers::default(),
                                        }),
                                        cx,
                                    );
                                    window.dispatch_event(
                                        PlatformInput::Scroll(ScrollEvent {
                                            position: pos,
                                            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                                            modifiers: Modifiers::default(),
                                            touch_phase: TouchPhase::Moved,
                                            source: ScrollSource::Pointer,
                                        }),
                                        cx,
                                    );
                                })
                                .expect("send_wheel_px");
                        };

                        let send_wheel_lines = move |dy: f32, cx: &mut gpui::App| {
                            let pos = scroll_pos(cx);
                            any_win
                                .update(cx, |_view, window, cx| {
                                    window.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position: pos,
                                            pressed_button: None,
                                            modifiers: Modifiers::default(),
                                        }),
                                        cx,
                                    );
                                    window.dispatch_event(
                                        PlatformInput::Scroll(ScrollEvent {
                                            position: pos,
                                            delta: ScrollDelta::Lines(point(0., dy)),
                                            modifiers: Modifiers::default(),
                                            touch_phase: TouchPhase::Moved,
                                            source: ScrollSource::Pointer,
                                        }),
                                        cx,
                                    );
                                })
                                .expect("send_wheel_lines");
                        };

                        // Scenarios 1-4 run synchronously on the settled 1280x720 window.
                        run_in_app(cx, move |cx: &mut gpui::App| {
                                // Initial draw to measure the tall single-turn conversation.
                                pump_draw(cx);

                                // Scenario 1: Single tall restored turn & exact 71 / 72 / 73 px boundary.
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        let bounds = shell.session().list.viewport_bounds();
                                        assert!(
                                            bounds.size.width > px(100.)
                                                && bounds.size.height > px(100.),
                                            "list viewport must have real size before scroll tests (got {bounds:?})"
                                        );
                                        let max_y = f32::from(
                                            shell.session().list.max_offset_for_scrollbar().y,
                                        );
                                        let cur_y = -f32::from(
                                            shell.session().list.scroll_px_offset_for_scrollbar().y,
                                        );
                                        assert!(
                                            max_y > 500.,
                                            "tall-scroll fixture must overflow viewport (got max_y={max_y}, cur_y={cur_y}, bounds={bounds:?})"
                                        );
                                        assert!(!shell.away_from_latest());
                                        assert!(shell.session().list.is_following_tail());
                                    })
                                    .expect("scenario 1 - init");

                                // Scroll up 71 px inside item 0 -> away must stay false.
                                send_wheel_px(71., cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        let bounds = shell.session().list.viewport_bounds();
                                        let max_y = f32::from(
                                            shell.session().list.max_offset_for_scrollbar().y,
                                        );
                                        let cur_y = -f32::from(
                                            shell.session().list.scroll_px_offset_for_scrollbar().y,
                                        );
                                        let following = shell.session().list.is_following_tail();
                                        assert!(
                                            !following,
                                            "scroll up 71px must stop following tail (max_y={max_y}, cur_y={cur_y}, bounds={bounds:?})"
                                        );
                                        assert!(
                                            !shell.away_from_latest(),
                                            "71 px from bottom must be false (max_y={max_y}, cur_y={cur_y})"
                                        );
                                    })
                                    .expect("scenario 1 - 71px");

                                pump_draw(cx);
                                send_wheel_px(1., cx); // 72 px away
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(
                                            !shell.away_from_latest(),
                                            "72 px from bottom must be false"
                                        );
                                    })
                                    .expect("scenario 1 - 72px");

                                pump_draw(cx);
                                send_wheel_px(1., cx); // 73 px away
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(
                                            shell.away_from_latest(),
                                            "73 px from bottom must be true"
                                        );
                                    })
                                    .expect("scenario 1 - 73px");

                                pump_draw(cx);
                                send_wheel_px(-1., cx); // back to 72 px
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(
                                            !shell.away_from_latest(),
                                            "back to 72 px must be false"
                                        );
                                    })
                                    .expect("scenario 1 - back to 72px");

                                pump_draw(cx);
                                send_wheel_px(-1., cx); // back to 71 px
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(
                                            !shell.away_from_latest(),
                                            "back to 71 px must be false"
                                        );
                                    })
                                    .expect("scenario 1 - back to 71px");

                                // Scenario 2: Burst coalescing + 100 continuous up/down wheel & line cycles.
                                pump_draw(cx);
                                let burst_pos = scroll_pos(cx);
                                any_win
                                    .update(cx, |view, window, cx| {
                                        let shell = view.downcast::<Shell>().expect("Shell root");
                                        // Dispatch 4 events inside one update window (before deferred flush runs):
                                        // pending must stay latched on the first event and coalesce the rest.
                                        for _ in 0..4 {
                                            window.dispatch_event(
                                                PlatformInput::Scroll(ScrollEvent {
                                                    position: burst_pos,
                                                    delta: ScrollDelta::Pixels(point(
                                                        px(0.),
                                                        px(30.),
                                                    )),
                                                    modifiers: Modifiers::default(),
                                                    touch_phase: TouchPhase::Moved,
                                                    source: ScrollSource::Pointer,
                                                }),
                                                cx,
                                            );
                                        }
                                        assert!(shell.read(cx).session().scroll_sync.is_pending());
                                    })
                                    .expect("scenario 2 - burst coalesce");
                        })?;

                        // Outer App::update exited; GPUI flushed deferred scroll callback cleanly.
                        run_in_app(cx, move |cx: &mut gpui::App| {
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(!shell.session().scroll_sync.is_pending());
                                        assert!(shell.away_from_latest());
                                    })
                                    .expect("scenario 2 - drained");

                                for cycle in 0..100 {
                                    pump_draw(cx);
                                    if cycle % 2 == 0 {
                                        send_wheel_px(95., cx);
                                        send_wheel_px(-40., cx);
                                    } else {
                                        send_wheel_lines(3., cx);
                                        send_wheel_lines(-3., cx);
                                    }
                                    window_handle
                                        .update(cx, |shell, _window, _cx| {
                                            let max_y = f32::from(
                                                shell.session().list.max_offset_for_scrollbar().y,
                                            );
                                            assert!(max_y.is_finite() && max_y > 0.);
                                        })
                                        .expect("scenario 2 - cycle");
                                }

                                // Scenario 3: Jump-to-latest re-engages follow_tail cleanly.
                                pump_draw(cx);
                                send_wheel_px(300., cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(shell.away_from_latest());
                                        assert!(!shell.session().list.is_following_tail());

                                        let session = shell.session();
                                        session.scroll_sync.invalidate();
                                        session.list.scroll_to_end();
                                        session.list.set_follow_mode(FollowMode::Tail);
                                    })
                                    .expect("scenario 3 - jump");
                                pump_draw(cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(!shell.away_from_latest());
                                        assert!(shell.session().list.is_following_tail());
                                    })
                                    .expect("scenario 3 - verify jump");

                                // Scenario 4: Streaming growth while following tail vs manually scrolled up.
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        let idx = shell.active;
                                        shell.sessions[idx].conversation.busy = true;
                                        if let Some(turn) =
                                            shell.sessions[idx].conversation.turns.last_mut()
                                        {
                                            turn.steps.push(Step::Text(
                                                crate::conversation::Answer::new(
                                                    "Streamed extra paragraph while following tail.\n\nLine 2.\n\nLine 3.\n".into(),
                                                ),
                                            ));
                                        }
                                        shell.remeasure(0);
                                    })
                                    .expect("scenario 4 - stream tail");
                                pump_draw(cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(shell.session().list.is_following_tail());
                                        assert!(!shell.away_from_latest());
                                    })
                                    .expect("scenario 4 - verify tail");

                                // Scroll up manually, then append more streamed text -> must stay up!
                                send_wheel_px(250., cx);
                                pump_draw(cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(!shell.session().list.is_following_tail());
                                        assert!(shell.away_from_latest());

                                        let idx = shell.active;
                                        if let Some(turn) =
                                            shell.sessions[idx].conversation.turns.last_mut()
                                        {
                                            turn.steps.push(Step::Text(
                                                crate::conversation::Answer::new(
                                                    "Additional streamed lines while user reads above.\n\nA\n\nB\n\nC\n\nD\n".into(),
                                                ),
                                            ));
                                        }
                                        shell.remeasure(0);
                                    })
                                    .expect("scenario 4 - stream while away");
                                pump_draw(cx);
                                window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        assert!(!shell.session().list.is_following_tail());
                                        assert!(shell.away_from_latest());
                                        let idx = shell.active;
                                        shell.sessions[idx].conversation.busy = false;
                                    })
                                    .expect("scenario 4 - verify stayed away");
                        })?;

                        // Scenario 5: Right-pane toggle & real Win32 window resize during scrolled state.
                        let w_initial_slot = std::sync::Arc::new(std::sync::Mutex::new(px(0.)));
                        let w_initial_write = std::sync::Arc::clone(&w_initial_slot);
                        run_in_app(cx, move |cx: &mut gpui::App| {
                            window_handle
                                .update(cx, |shell, _window, cx| {
                                    shell.open_tab(TabKind::Review, cx);
                                })
                                .expect("scenario 5 - open review");
                            pump_draw(cx);
                            let w_initial = window_handle
                                .update(cx, |shell, _window, _cx| {
                                    shell.session().list.viewport_bounds().size.width
                                })
                                .expect("scenario 5 - initial width");
                            *w_initial_write.lock().unwrap() = w_initial;
                            send_wheel_px(80., cx);
                            any_win
                                .update(cx, |_view, window, _cx| {
                                    window.resize(size(px(1024.), px(640.)));
                                })
                                .expect("scenario 5 - resize small");
                        })?;
                        // Flush FIFO foreground executor so WindowsWindow::resize's SetWindowPos runs.
                        cx.foreground_executor().spawn(async {}).await;
                        let w_initial = *w_initial_slot.lock().unwrap();
                        run_in_app(cx, move |cx: &mut gpui::App| {
                            pump_draw(cx);
                            let w_small = window_handle
                                .update(cx, |shell, _window, _cx| {
                                    shell.session().list.viewport_bounds().size.width
                                })
                                .expect("scenario 5 - small width");
                            assert!(
                                w_small < w_initial,
                                "resize 1280->1024 must shrink list viewport (initial={w_initial:?}, small={w_small:?})"
                            );
                            send_wheel_px(-60., cx);
                            any_win
                                .update(cx, |_view, window, _cx| {
                                    window.resize(size(px(1280.), px(720.)));
                                })
                                .expect("scenario 5 - resize restore");
                        })?;
                        cx.foreground_executor().spawn(async {}).await;
                        let sync_refs_slot = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
                        let sync_refs_write = std::sync::Arc::clone(&sync_refs_slot);
                        run_in_app(cx, move |cx: &mut gpui::App| {
                                pump_draw(cx);
                                let w_restored = window_handle
                                    .update(cx, |shell, _window, _cx| {
                                        shell.session().list.viewport_bounds().size.width
                                    })
                                    .expect("scenario 5 - restored width");
                                assert!(
                                    (f32::from(w_restored) - f32::from(w_initial)).abs() < 2.,
                                    "resize 1024->1280 must restore list viewport width (initial={w_initial:?}, restored={w_restored:?})"
                                );
                                window_handle
                                    .update(cx, |shell, _window, cx| {
                                        shell.update_pane(cx, |pane| {
                                            pane.shown = false;
                                            true
                                        });
                                    })
                                    .expect("scenario 5 - close review");
                                pump_draw(cx);

                                // Scenario 6: Rapid session switching while callbacks are pending.
                                for i in 0..20 {
                                    let target = (i + 1) % 2;
                                    let prev = i % 2;
                                    pump_draw(cx);
                                    let switch_pos = scroll_pos(cx);
                                    any_win
                                        .update(cx, |view, window, cx| {
                                            let shell = view.downcast::<Shell>().expect("Shell root");
                                            window.dispatch_event(
                                                PlatformInput::Scroll(ScrollEvent {
                                                    position: switch_pos,
                                                    delta: ScrollDelta::Pixels(point(
                                                        px(0.),
                                                        px(120.),
                                                    )),
                                                    modifiers: Modifiers::default(),
                                                    touch_phase: TouchPhase::Moved,
                                                    source: ScrollSource::Pointer,
                                                }),
                                                cx,
                                            );
                                            // Switch immediately before the deferred callback drains.
                                            shell.update(cx, |shell, cx| {
                                                shell.select(target, window, cx);
                                            });
                                        })
                                        .expect("scenario 6 - scroll + switch");
                                    window_handle
                                        .update(cx, |shell, _window, _cx| {
                                            assert_eq!(shell.active, target);
                                            assert!(!shell.sessions[prev].scroll_sync.is_pending());
                                            assert!(!shell.sessions[target].scroll_sync.is_pending());
                                        })
                                        .expect("scenario 6 - verify isolation");
                                    pump_draw(cx);
                                }

                                // Scenario 7: 30 open / draw / scroll / delete cycles with leak check.
                                let mut sync_refs = Vec::new();
                                for n in 0..30 {
                                    let new_idx = window_handle
                                        .update(cx, |shell, window, cx| {
                                            let h = load_tall_scroll_history(
                                                PathBuf::from(r"D:\synthetic-scroll-test"),
                                                &format!("Temp {n}"),
                                            );
                                            let id = SessionId(shell.next_session_id);
                                            shell.next_session_id += 1;
                                            let mut s = Session::new(id, h, shell.palette, None, None, window, cx);
                                            s.replay = Some("scroll-test.jsonl".into());
                                            s.origin = SessionOrigin::LocalOnly;
                                            sync_refs.push(Rc::downgrade(&s.scroll_sync));
                                            let idx = shell.sessions.len();
                                            shell.sessions.push(s);
                                            shell.select(idx, window, cx);
                                            idx
                                        })
                                        .expect("scenario 7 - open");
                                    pump_draw(cx);
                                    send_wheel_px(140., cx);
                                    window_handle
                                        .update(cx, |shell, window, cx| {
                                            shell.delete_thread(new_idx, window, cx);
                                            let tomb = &shell.sessions[new_idx];
                                            assert!(tomb.deleted);
                                            assert!(tomb.agent.is_none());
                                            assert!(tomb.conversation.turns.is_empty());
                                            assert!(tomb.history.turns.is_empty());
                                            assert!(tomb.history.draft.is_empty());
                                            assert!(tomb.sent.is_empty());
                                            assert!(tomb.attachments.is_empty());
                                            assert!(tomb.queued_prompts.is_empty());
                                        })
                                        .expect("scenario 7 - delete");
                                    pump_draw(cx);
                                }
                                *sync_refs_write.lock().unwrap() = sync_refs;
                        })?;

                        // Wait for outer App::update defer queue to drain, then confirm zero retained clones.
                        run_in_app(cx, move |_cx: &mut gpui::App| {
                                let sync_refs = sync_refs_slot.lock().unwrap();
                                for (n, w) in sync_refs.iter().enumerate() {
                                    let count = w.strong_count();
                                    assert!(
                                        count <= 1,
                                        "deleted session {n} scroll_sync retained extra strong refs (count={count})"
                                    );
                                }
                        })?;

                        // Scenario 8: DirectManipulation precision-touchpad gesture lifecycle
                        // (Started -> fractional Moved inertia -> zero-delta Ended, both directions).
                        run_in_app(cx, move |cx: &mut gpui::App| {
                            pump_draw(cx);
                            window_handle
                                .update(cx, |shell, _window, _cx| {
                                    let session = shell.session();
                                    session.scroll_sync.invalidate();
                                    session.list.scroll_to_end();
                                    session.list.set_follow_mode(FollowMode::Tail);
                                })
                                .expect("scenario 8 - reset to tail");
                            pump_draw(cx);
                            let pos = scroll_pos(cx);
                            let send_dm = |phase: TouchPhase, dx: f32, dy: f32, cx: &mut gpui::App| {
                                any_win
                                    .update(cx, |_view, window, cx| {
                                        window.dispatch_event(
                                            PlatformInput::Scroll(ScrollEvent {
                                                position: pos,
                                                delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                                                modifiers: Modifiers::default(),
                                                touch_phase: phase,
                                                source: ScrollSource::Pointer,
                                            }),
                                            cx,
                                        );
                                    })
                                    .expect("scenario 8 - dispatch dm");
                            };
                            send_dm(TouchPhase::Started, 2.5, 18.5, cx);
                            for _ in 0..8 {
                                send_dm(TouchPhase::Moved, -1.25, 14.75, cx);
                            }
                            send_dm(TouchPhase::Ended, 0.0, 0.0, cx);
                            window_handle
                                .update(cx, |shell, _window, _cx| {
                                    assert!(
                                        shell.away_from_latest(),
                                        "DirectManipulation scroll up past 72px must mark away_from_latest"
                                    );
                                })
                                .expect("scenario 8 - away");

                            pump_draw(cx);
                            send_dm(TouchPhase::Started, 0.5, -24.0, cx);
                            for _ in 0..10 {
                                send_dm(TouchPhase::Moved, 0.25, -22.5, cx);
                            }
                            send_dm(TouchPhase::Ended, 0.0, 0.0, cx);
                        })?;
                        run_in_app(cx, move |cx: &mut gpui::App| {
                            pump_draw(cx);
                            window_handle
                                .update(cx, |shell, _window, _cx| {
                                    assert!(!shell.session().scroll_sync.is_pending());
                                    assert!(
                                        !shell.away_from_latest(),
                                        "DirectManipulation scroll back down must clear away_from_latest"
                                    );
                                })
                                .expect("scenario 8 - returned");
                        })?;

                        Ok(())
                    })()
                    .await;

                    *result_out.lock().unwrap() = Some(outcome);
                    cx.update(|cx: &mut gpui::App| cx.quit());
                })
                .detach();
            });

        if let Some(Err(msg)) = result.lock().unwrap().take() {
            panic!("gpui_scroll_input_path_regression failed: {msg}");
        }
    }

    #[test]
    fn viewport_restore_and_jump_latest_clearance_regression() {
        assert!(!should_show_jump_pill(false, 500.));
        assert!(!should_show_jump_pill(true, 75.9));
        assert!(should_show_jump_pill(true, 76.0));
        assert!(should_show_jump_pill(true, 0.0));

        let dir = std::env::temp_dir().join(format!(
            "pad-viewport-shell-reg-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ViewportStore::new(dir.clone());
        let ws = PathBuf::from(r"D:\synthetic-viewport");
        let saved = ViewportAnchor {
            turn_index: 5,
            offset_in_item_px: 132.0,
            follow_tail: false,
        };
        assert!(matches!(
            store
                .save(
                    &ws,
                    "sess-vp",
                    Some(saved.clone()),
                    InspectorViewState::default(),
                    ExpansionState::default(),
                    0,
                    "win-test",
                )
                .unwrap(),
            ViewportSaveOutcome::Saved { revision: 1 }
        ));
        let loaded = store.load(&ws, "sess-vp").unwrap().unwrap();
        assert_eq!(loaded.anchor, Some(saved));
        // If transcript shrunk to 3 turns, clamping snaps safely to turn 2, offset 0.
        assert_eq!(
            loaded.anchor.unwrap().clamped_for_turns(3),
            Some(ViewportAnchor {
                turn_index: 2,
                offset_in_item_px: 0.0,
                follow_tail: false,
            })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_send_draft_matches_only_owning_attempt_id() {
        let pending = PendingSendDraft {
            attempt_id: 7,
            post_clear_rev: 2,
            submitted_text: "hello".into(),
            submitted_sel: 5..5,
            submitted_reversed: false,
            submitted_target: DraftTarget::NewChat,
        };
        assert!(pending_draft_matches_attempt(Some(&pending), Some(7), false));
        assert!(!pending_draft_matches_attempt(Some(&pending), Some(6), false));
        assert!(!pending_draft_matches_attempt(Some(&pending), None, false));
        assert!(pending_draft_matches_attempt(Some(&pending), None, true));
        assert!(!pending_draft_matches_attempt(None, Some(7), true));
    }

    #[test]
    fn mcp_unknown_session_never_routes_to_active_session() {
        let rows = [
            (false, "key-a", Some("remote-a"), 1),
            (false, "key-b", Some("remote-b"), 2),
            (true, "key-deleted", Some("remote-del"), 3),
        ];
        assert_eq!(resolve_mcp_session_index(&rows, "unknown-sid"), None);
        assert_eq!(resolve_mcp_session_index(&rows, "remote-del"), None);
        assert_eq!(resolve_mcp_session_index(&rows, "key-a"), Some(0));
        assert_eq!(resolve_mcp_session_index(&rows, "key-b"), Some(1));
        assert_eq!(resolve_mcp_session_index(&rows, "remote-b"), Some(1));
        assert_eq!(resolve_mcp_session_index(&rows, "2"), Some(1));
    }

    #[test]
    fn stale_empty_local_resume_clears_but_engine_and_busy_are_protected() {
        assert!(should_clear_stale_empty_resume(false, false, SessionOrigin::Local, 0, false, false, false));
        assert!(!should_clear_stale_empty_resume(false, false, SessionOrigin::Engine, 0, false, false, false));
        assert!(!should_clear_stale_empty_resume(false, false, SessionOrigin::Local, 1, false, false, false));
        assert!(!should_clear_stale_empty_resume(false, false, SessionOrigin::Local, 0, true, false, false));
        assert!(!should_clear_stale_empty_resume(false, false, SessionOrigin::Local, 0, false, true, false));
        assert!(!should_clear_stale_empty_resume(false, false, SessionOrigin::Local, 0, false, false, true));
        assert!(!should_clear_stale_empty_resume(false, true, SessionOrigin::Local, 0, false, false, false));
        assert!(!should_clear_stale_empty_resume(true, false, SessionOrigin::Local, 0, false, false, false));

        // Verify merge_sessions_checked also clears stale empty resume without LocalOnly.
        let local = vec![LocalSessionEntry {
            local_key: "pinned-empty".into(),
            session_id: Some("obsolete-sid".into()),
            cwd: PathBuf::from(r"D:\ws-empty"),
            title: Some("Pinned empty".into()),
            updated_at: None,
            has_turns: false,
            is_live: false,
        }];
        let merged = merge_sessions_checked(&local, &[], true);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, SessionOrigin::Local);
        assert_eq!(merged[0].session_id, None);
    }
}
