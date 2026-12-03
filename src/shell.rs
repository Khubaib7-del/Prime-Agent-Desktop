//! The window: sidebar (projects with their sessions), conversation (run header, agent trail,
//! streaming answer, composer) and a tabbed right pane (Review, Subagents). Layout and density
//! follow the MiniMax reference; colours, motion values and most parts come from Oxyn. Every
//! visible agent state comes from an ACP event (`crate::agent::Event`).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui::{
    AnyElement, AnyView, App, ClickEvent, Context, Div, ElementId, Entity, ExternalPaths,
    FocusHandle, Focusable, FollowMode, FontWeight, IntoElement, ListAlignment, ListState,
    PathPromptOptions, Render, Stateful, WeakEntity, Window, anchored, deferred, div, list,
    prelude::*, px,
};
use oxyn_core::{
    AgentState, ClockMs,
    primitives::layout::{Tab, Tabs},
    run::{AgentNode, CancelledBy, RunGraph, Target, ToolCall, ToolCallState, ToolErrorKind, ToolKind, TreeVariant},
    text::{Shimmer, ShimmerVariant, TimerView},
};
use oxyn_gpui::{ShimmerText, SubagentTreeEl, TabsEl, TimerText, ToolCallRowEl};

use crate::{
    agent::{Agent, Event, Permission},
    assets::{icon, prime_mark},
    clock,
    config::{Pickers, split_provider},
    conversation::{Conversation, Step, Tool, groups, summary},
    input::{PromptEvent, PromptInput},
    flight::{self, Flight, Pose},
    markdown, motion,
    session::History,
    splash, stream,
    theme::{self, Palette, radius, text},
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
        StopRun,
        ToggleTheme
    ]
);

const PANE_OPEN: Duration = Duration::from_millis(320);
const PANE_CLOSE: Duration = Duration::from_millis(240);
const SIDEBAR_WIDTH: f32 = 260.;
const RIGHT_WIDTH: f32 = 380.;
const COLUMN: f32 = 768.;
/// The butterfly's flight is the same every launch (any seed flies; this one opens well).
const FLIGHT_SEED: u64 = 0x5052_494D_4501;
/// Rows an open activity group shows before the rest fold behind "Show N earlier steps".
const TRAIL_TAIL: usize = 40;
/// Most ACP events applied in one update (one redraw); the rest wait for the next.
const EVENT_BATCH: usize = 512;

const PLACEHOLDER_NEW: &str = "Ask Prime Agent to work on this folder";
const PLACEHOLDER_FOLLOW: &str = "Press ↑ to recall previous messages";

#[derive(Clone, Copy, PartialEq, Eq)]
enum RightTab {
    Review,
    Subagents,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Model,
    Plus,
}

pub struct Shell {
    weak: WeakEntity<Shell>,
    focus: FocusHandle,
    palette: Palette,
    sidebar: Pane,
    details: Pane,
    right_tab: RightTab,
    draft: Entity<PromptInput>,
    sessions: Vec<Session>,
    active: usize,
    picker_open: bool,
    menu: Option<Menu>,
    change_request: u64,
    changes: Option<Result<Arc<Changes>, String>>,
    selected_change: Option<usize>,
    patch: Option<Result<String, String>>,
    storage_error: Option<String>,
    /// Activity groups the user opened or closed, by (session key, turn, first step).
    toggled_groups: BTreeSet<(String, usize, usize)>,
    collapsed_projects: BTreeSet<PathBuf>,
    /// Long activity groups the user unfolded completely.
    full_groups: BTreeSet<(String, usize, usize)>,
    shimmer: Shimmer,
    /// Last time the ticker redrew for a second-resolution timer (reduced motion only).
    last_tick_s: u64,
    /// The empty state's butterfly, and the clock reading it was last advanced to (`None` while
    /// the empty state is off screen, so it resumes without a jump).
    flight: Flight,
    flight_ms: Option<u64>,
}

struct Session {
    history: History,
    agent: Option<Agent>,
    connection: Connection,
    conversation: Conversation,
    pickers: Pickers,
    /// The transcript: one list item per turn, virtualised, following the tail unless the user
    /// scrolls up.
    list: ListState,
    draft: String,
    sent: Vec<String>,
    recall: Option<usize>,
    attachments: Vec<Attachment>,
    status: Option<String>,
    permissions: Vec<Permission>,
}

#[derive(Clone, PartialEq)]
enum Connection {
    Idle,
    Connecting,
    Ready,
    Failed(String),
}

impl Session {
    fn new(mut history: History) -> Self {
        let turns = std::mem::take(&mut history.turns);
        let sent = turns.iter().map(|turn| turn.prompt.clone()).collect();
        let list = ListState::new(turns.len(), ListAlignment::Top, px(800.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            history,
            agent: None,
            connection: Connection::Idle,
            conversation: Conversation {
                turns,
                ..Conversation::default()
            },
            pickers: Pickers::default(),
            list,
            draft: String::new(),
            sent,
            recall: None,
            attachments: Vec::new(),
            status: None,
            permissions: Vec::new(),
        }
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

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let palette = Palette::dark();
        let draft = cx.new(|cx| PromptInput::new(cx, PLACEHOLDER_NEW, palette));
        let handle = draft.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        cx.subscribe_in(&draft, window, Self::prompt_event).detach();
        let (mut history, storage_error) = match History::read_all() {
            Ok(history) => (history, None),
            Err(error) => (Vec::new(), Some(format!("History · {error}"))),
        };
        let active = history.len();
        history.push(History::new(std::env::current_dir().unwrap_or_default()));
        let mut shell = Self {
            weak: cx.weak_entity(),
            focus: cx.focus_handle(),
            palette,
            sidebar: Pane::new(SIDEBAR_WIDTH, true),
            details: Pane::new(RIGHT_WIDTH, false),
            right_tab: RightTab::Review,
            draft,
            sessions: history.into_iter().map(Session::new).collect(),
            active,
            picker_open: false,
            menu: None,
            change_request: 0,
            changes: None,
            selected_change: None,
            patch: None,
            storage_error,
            toggled_groups: BTreeSet::new(),
            collapsed_projects: BTreeSet::new(),
            full_groups: BTreeSet::new(),
            shimmer: Shimmer::new(ShimmerVariant::default()),
            last_tick_s: 0,
            flight: Flight::new(FLIGHT_SEED),
            flight_ms: None,
        };
        shell.connect(active, cx);
        Self::start_ticker(cx);
        shell
    }

    fn session(&self) -> &Session {
        &self.sessions[self.active]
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
                    let busy = shell.sessions.iter().any(|s| s.conversation.busy);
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

    // ── agent connection ──

    /// Starts Prime Agent for a session that has none. New sessions connect at once so the model
    /// and effort pickers come from the agent's own `session/new` options.
    fn connect(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let session = &mut self.sessions[index];
        if session.agent.is_some() {
            return true;
        }
        match Agent::start(
            session.history.workspace.clone(),
            session.history.resume.clone(),
        ) {
            Ok((agent, events)) => {
                session.agent = Some(agent);
                session.connection = Connection::Connecting;
                cx.spawn(async move |shell, cx| {
                    // Everything that queued while the UI was busy is applied in one update:
                    // chunks coalesce, the answer is re-parsed once, and the window redraws once.
                    while let Ok(first) = events.recv().await {
                        let mut batch = vec![first];
                        while batch.len() < EVENT_BATCH
                            && let Ok(next) = events.try_recv()
                        {
                            batch.push(next);
                        }
                        let applied = shell.update(cx, |shell, cx| {
                            for event in stream::coalesce(batch) {
                                shell.agent_event(index, event, cx);
                            }
                        });
                        if applied.is_err() {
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

    fn agent_event(&mut self, index: usize, event: Event, cx: &mut Context<Self>) {
        let session = &mut self.sessions[index];
        let event = match event {
            Event::Permission(permission) if !session.conversation.stopping => {
                session.permissions.push(permission);
                cx.notify();
                return;
            }
            Event::Ready(id, options) => {
                session.history.resume = Some(id.clone());
                session.connection = Connection::Ready;
                session.pickers.options = options;
                Event::Ready(id, Vec::new())
            }
            Event::Config(options) => {
                session.pickers.options = options;
                cx.notify();
                return;
            }
            Event::ConfigError(message) => {
                session.status = Some(message);
                cx.notify();
                return;
            }
            event => event,
        };
        if let Event::Disconnected(message) = &event {
            session.agent = None;
            session.connection = Connection::Failed(message.clone());
        }
        let was_busy = session.conversation.busy;
        session.conversation.apply(event);
        if was_busy && !session.conversation.busy {
            session.permissions.clear();
            if session.history.resume.is_some() {
                self.storage_error = session
                    .history
                    .save(&session.conversation.turns)
                    .err()
                    .map(|error| format!("History · {error}"));
            }
            if index == self.active && self.details.open && self.right_tab == RightTab::Review {
                self.refresh_changes(cx);
            }
        }
        cx.notify();
    }

    // ── sessions ──

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active || self.picker_open {
            return;
        }
        self.sessions[self.active].draft = self.draft.read(cx).text().to_owned();
        self.active = index;
        self.menu = None;
        let next = self.session();
        let draft = next.draft.clone();
        let placeholder = if next.conversation.turns.is_empty() {
            PLACEHOLDER_NEW
        } else {
            PLACEHOLDER_FOLLOW
        };
        next.list.set_follow_mode(FollowMode::Tail);
        self.draft.update(cx, |input, cx| {
            input.set_text(&draft, cx);
            input.set_placeholder(placeholder, cx);
        });
        let handle = self.draft.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        if self.session().conversation.turns.is_empty() {
            self.connect(index, cx);
        }
        self.refresh_changes(cx);
        cx.notify();
    }

    fn new_session(&mut self, workspace: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker_open {
            return;
        }
        // Reuse an untouched new session in the same folder instead of stacking empty ones.
        if let Some(index) = self.sessions.iter().position(|session| {
            session.conversation.turns.is_empty() && session.history.workspace == workspace
        }) {
            self.select(index, window, cx);
            return;
        }
        let index = self.sessions.len();
        self.sessions.push(Session::new(History::new(workspace)));
        self.select(index, window, cx);
    }

    fn prompt_event(
        &mut self,
        _: &Entity<PromptInput>,
        event: &PromptEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PromptEvent::Submit => self.send(window, cx),
            PromptEvent::Changed => cx.notify(),
            PromptEvent::RecallPrevious | PromptEvent::RecallNext => {
                let previous = *event == PromptEvent::RecallPrevious;
                let session = &mut self.sessions[self.active];
                if session.sent.is_empty() {
                    return;
                }
                let current = self.draft.read(cx).text().to_owned();
                // Only recall over an empty draft or one that is itself a recalled message.
                if !current.trim().is_empty() && session.recall.is_none() {
                    return;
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
                let text = next.map(|i| session.sent[i].clone()).unwrap_or_default();
                self.draft.update(cx, |input, cx| input.set_text(&text, cx));
            }
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        if self.sessions[index].conversation.busy || self.picker_open {
            return;
        }
        let prompt = self.draft.read(cx).text().to_owned();
        let session = &self.sessions[index];
        if prompt.trim().is_empty() && session.attachments.is_empty() {
            return;
        }
        if !session.conversation.turns.is_empty()
            && session.agent.is_none()
            && session.history.resume.is_none()
        {
            self.sessions[index].status =
                Some("Start a new session to reconnect to Prime Agent.".into());
            cx.notify();
            return;
        }
        if !self.connect(index, cx) {
            let session = &mut self.sessions[index];
            if let Connection::Failed(message) = &session.connection {
                session.status = Some(message.clone());
            }
            cx.notify();
            return;
        }
        let session = &mut self.sessions[index];
        let connecting = session.connection != Connection::Ready;
        let mut content = vec![serde_json::json!({"type":"text","text":prompt})];
        content.extend(
            session
                .attachments
                .iter()
                .map(|attachment| attachment.content.clone()),
        );
        let names = session
            .attachments
            .iter()
            .map(|attachment| attachment.name.clone())
            .collect();
        let turns = session.conversation.turns.len();
        session.conversation.submit(prompt.clone(), names, connecting);
        session.list.splice(turns..turns, 1);
        // Sending jumps back to the latest turn and follows it again.
        session.list.set_follow_mode(FollowMode::Tail);
        session.sent.push(prompt);
        session.recall = None;
        if session
            .agent
            .as_ref()
            .is_some_and(|agent| agent.prompt(content))
        {
            session.attachments.clear();
            session.status = None;
            self.draft.update(cx, |draft, cx| {
                draft.set_text("", cx);
                draft.set_placeholder(PLACEHOLDER_FOLLOW, cx);
            });
            let handle = self.draft.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
        } else {
            self.agent_event(
                index,
                Event::Disconnected("Prime Agent disconnected.".into()),
                cx,
            );
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if !session.conversation.busy || session.conversation.stopping {
            return;
        }
        if session.agent.as_ref().is_some_and(Agent::cancel) {
            session.conversation.stopping = true;
            cx.notify();
        } else {
            self.agent_event(
                self.active,
                Event::Disconnected("Prime Agent disconnected.".into()),
                cx,
            );
        }
    }

    fn set_config(&mut self, config_id: String, value: String, cx: &mut Context<Self>) {
        let session = &mut self.sessions[self.active];
        if let Some(agent) = &session.agent
            && agent.set_config(config_id.clone(), value.clone())
        {
            // The agent answers with the refreshed options (and republishes them).
            session.pickers.select(&config_id, &value);
        }
        self.menu = None;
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
            if session
                .agent
                .as_ref()
                .is_some_and(|agent| agent.permission(request, option))
            {
                session.permissions.remove(index);
                cx.notify();
            } else {
                self.agent_event(
                    self.active,
                    Event::Disconnected("Prime Agent disconnected.".into()),
                    cx,
                );
            }
        }
    }

    fn away_from_latest(&self) -> bool {
        !self.session().list.is_following_tail()
    }

    // ── files ──

    fn choose_paths(&mut self, directories: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker_open {
            return;
        }
        let session = self.session();
        if !directories
            && (session.conversation.busy || session.attachments.len() >= MAX_ATTACHMENTS)
        {
            return;
        }
        self.menu = None;
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !directories,
            prompt: Some(if directories { "Open folder" } else { "Attach files" }.into()),
        });
        self.picker_open = true;
        cx.spawn_in(window, async move |shell, cx| {
            let selection = result.await;
            let _ = cx.update(|window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.picker_open = false;
                    match selection {
                        Ok(Ok(Some(paths))) if directories => {
                            if let Some(path) = paths.into_iter().next() {
                                shell.new_session(path, window, cx);
                            }
                        }
                        Ok(Ok(Some(paths))) => shell.attach_paths(paths, cx),
                        Ok(Err(error)) => {
                            shell.sessions[shell.active].status = Some(error.to_string())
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

    fn attach_paths(&mut self, mut paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.picker_open || self.session().conversation.busy {
            return;
        }
        let index = self.active;
        let session = self.session();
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
        self.picker_open = true;
        self.sessions[index].status = Some("Reading attachments…".into());
        let results = cx
            .background_executor()
            .spawn(async move { paths.into_iter().map(Attachment::read).collect::<Vec<_>>() });
        cx.spawn(async move |shell, cx| {
            let results = results.await;
            let _ = shell.update(cx, |shell, cx| {
                shell.picker_open = false;
                let session = &mut shell.sessions[index];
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

    fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        self.change_request += 1;
        self.changes = None;
        self.selected_change = None;
        self.patch = None;
        if !self.details.open || self.right_tab != RightTab::Review {
            return;
        }
        let request = self.change_request;
        let workspace = self.session().history.workspace.clone();
        let result = cx
            .background_executor()
            .spawn(async move { Changes::read(&workspace).map(Arc::new) });
        cx.spawn(async move |shell, cx| {
            let changes = result.await;
            let _ = shell.update(cx, |shell, cx| {
                if shell.change_request == request {
                    shell.changes = Some(changes);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn select_change(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(Ok(changes)) = &self.changes else {
            return;
        };
        let changes = Arc::clone(changes);
        let change = changes.files[index].clone();
        self.change_request += 1;
        let request = self.change_request;
        self.selected_change = Some(index);
        self.patch = None;
        let task = cx
            .background_executor()
            .spawn(async move { changes.diff(&change) });
        cx.spawn(async move |shell, cx| {
            let patch = task.await;
            let _ = shell.update(cx, |shell, cx| {
                if shell.change_request == request {
                    shell.patch = Some(patch);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_details(&mut self, cx: &mut Context<Self>) {
        self.details.toggle(std::time::Instant::now());
        if self.details.open {
            self.refresh_changes(cx);
        }
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.palette = if self.palette.dark {
            Palette::light()
        } else {
            Palette::dark()
        };
        let palette = self.palette;
        self.draft.update(cx, |input, cx| input.set_palette(palette, cx));
        cx.notify();
    }

    // ── drawing ──

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let mut projects: Vec<PathBuf> = Vec::new();
        for session in &self.sessions {
            if !projects.contains(&session.history.workspace) {
                projects.push(session.history.workspace.clone());
            }
        }
        let mut list = div().flex().flex_col().gap(px(1.));
        for project in projects {
            let collapsed = self.collapsed_projects.contains(&project);
            let key = project.clone();
            list = list.child(
                nav_row(
                    ElementId::Name(format!("project-{}", project.display()).into()),
                    p,
                    if collapsed { "folder" } else { "folder-open" },
                    folder_name(&project),
                    false,
                )
                .child(icon(
                    if collapsed { "chevron-right" } else { "chevron-down" },
                    14.,
                    p.subtle,
                ))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if !shell.collapsed_projects.remove(&key) {
                        shell.collapsed_projects.insert(key.clone());
                    }
                    cx.notify();
                })),
            );
            if collapsed {
                continue;
            }
            for (index, session) in self.sessions.iter().enumerate().rev() {
                if session.history.workspace != project {
                    continue;
                }
                let active = index == self.active;
                let busy = session.conversation.busy;
                list = list.child(
                    div()
                        .id(("session", index))
                        .ml(px(14.))
                        .h(px(30.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(radius::ROW))
                        .text_size(px(text::UI))
                        .text_color(if active { p.fg } else { p.muted })
                        .when(active, |row| row.bg(p.raised))
                        .when(!active, |row| row.hover(|row| row.bg(p.hover)))
                        .cursor_pointer()
                        .child(div().flex_1().min_w_0().truncate().child(session.title()))
                        .when(busy, |row| {
                            row.child(splash::pulse(
                                splash::pulse_frame(clock::now_ms(), motion::reduced()),
                                11.,
                                p.muted,
                            ))
                        })
                        .on_click(cx.listener(move |shell, _, window, cx| {
                            shell.select(index, window, cx)
                        })),
                );
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .px(px(10.))
            .pb(px(10.))
            .child(
                div()
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .child(prime_mark(15., p.fg))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Prime Agent"),
                    )
                    .child(icon_button(
                        "sidebar-hide",
                        p,
                        "panel-left",
                        "Hide sidebar",
                        Some("Ctrl+B"),
                        cx.listener(|shell, _, _, cx| {
                            shell.sidebar.toggle(std::time::Instant::now());
                            cx.notify();
                        }),
                    )),
            )
            .child(
                nav_row("new-session", p, "add-circle", "New session".into(), false)
                    .child(shortcut(p, "Ctrl+N"))
                    .on_click(cx.listener(|shell, _, window, cx| {
                        let workspace = shell.session().history.workspace.clone();
                        shell.new_session(workspace, window, cx)
                    })),
            )
            .child(
                nav_row("open-folder", p, "folder-plus", "Open folder".into(), false)
                    .child(shortcut(p, "Ctrl+O"))
                    .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(true, window, cx))),
            )
            .child(
                div()
                    .mt(px(18.))
                    .mb(px(4.))
                    .px(px(10.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child("Projects"),
            )
            .child(
                div()
                    .id("projects")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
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
                div()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .px(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .px(px(6.))
                            .text_size(px(text::FOOTNOTE))
                            .text_color(p.subtle)
                            .child(concat!("Prime Agent Desktop ", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(icon_button(
                        "theme",
                        p,
                        if p.dark { "sun" } else { "moon" },
                        if p.dark { "Light theme" } else { "Dark theme" },
                        None,
                        cx.listener(|shell, _, _, cx| shell.toggle_theme(cx)),
                    )),
            )
    }

    fn header(&self, sidebar_open: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let has_turns = !session.conversation.turns.is_empty();
        div()
            .h(px(48.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .when(!sidebar_open, |bar| {
                bar.child(icon_button(
                    "sidebar-show",
                    p,
                    "panel-left",
                    "Show sidebar",
                    Some("Ctrl+B"),
                    cx.listener(|shell, _, _, cx| {
                        shell.sidebar.toggle(std::time::Instant::now());
                        cx.notify();
                    }),
                ))
                .child(prime_mark(13., p.fg))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(has_turns, |title| {
                        title.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(session.title()),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(text::SMALL))
                            .text_color(p.subtle)
                            .child(folder_name(&session.history.workspace)),
                    ),
            )
            .child(icon_button(
                "reveal",
                p,
                "external-link",
                "Show folder in Explorer",
                None,
                cx.listener(|shell, _, _, cx| {
                    let folder = shell.session().history.workspace.clone();
                    cx.reveal_path(&folder);
                }),
            ))
            .child(
                icon_button(
                    "right-pane",
                    p,
                    "panel-right",
                    if self.details.open { "Hide panel" } else { "Show panel" },
                    Some("Ctrl+Alt+B"),
                    cx.listener(|shell, _, _, cx| shell.toggle_details(cx)),
                )
                .when(self.details.open, |button| button.bg(p.hover)),
            )
    }

    fn composer(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let busy = session.conversation.busy;
        let can_send = !self.picker_open
            && (!self.draft.read(cx).text().trim().is_empty() || !session.attachments.is_empty());
        let enabled = if busy {
            !session.conversation.stopping
        } else {
            can_send
        };
        let model = session.pickers.model();
        let effort = session.pickers.effort();
        let model_label = model.map(|m| split_provider(m.current_name()).0.to_owned());
        let effort_label = effort.map(|e| e.current_name().to_owned());
        let menu_open = self.menu;
        let _ = window;

        let attachments = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(session.attachments.iter().enumerate().map(|(index, file)| {
                div()
                    .id(("attachment", index))
                    .h(px(28.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(radius::CHIP))
                    .bg(p.card)
                    .text_size(px(text::SMALL))
                    .child(icon("paperclip", 13., p.muted))
                    .child(div().max_w(px(220.)).truncate().child(file.name.clone()))
                    .child(
                        div()
                            .id(("attachment-remove", index))
                            .size(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .hover(|b| b.bg(p.hover))
                            .cursor_pointer()
                            .child(icon("x", 12., p.muted))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                let session = &mut shell.sessions[shell.active];
                                if index < session.attachments.len() && !session.conversation.busy {
                                    session.attachments.remove(index);
                                    cx.notify();
                                }
                            })),
                    )
            }));

        let picker = (model_label.is_some() || effort_label.is_some()).then(|| {
            div()
                .id("model-picker")
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(radius::CHIP))
                .text_size(px(text::SMALL))
                .text_color(p.muted)
                .hover(|b| b.bg(p.hover).text_color(p.fg))
                .when(menu_open == Some(Menu::Model), |b| b.bg(p.hover).text_color(p.fg))
                .cursor_pointer()
                .when_some(model_label.clone(), |b, label| {
                    b.child(model_glyph(&label, p)).child(div().max_w(px(180.)).truncate().child(label))
                })
                .when_some(effort_label.clone(), |b, label| {
                    b.child(div().text_color(p.subtle).child("·")).child(label)
                })
                .child(icon("chevron-down", 13., p.subtle))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.menu = if shell.menu == Some(Menu::Model) { None } else { Some(Menu::Model) };
                    cx.notify();
                }))
        });

        let connection_note = match &session.connection {
            Connection::Connecting if model_label.is_none() => Some(("loader-circle", "Connecting to Prime Agent…".to_owned(), p.subtle)),
            Connection::Failed(message) if !busy => Some(("circle-alert", message.clone(), p.warning)),
            _ => None,
        };

        let send = div()
            .id("send")
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(if enabled { p.accent } else { p.card })
            .when(enabled, |b| b.cursor_pointer().hover(|b| b.opacity(0.88)))
            .child(icon(
                if busy { "square" } else { "arrow-up" },
                if busy { 13. } else { 17. },
                if enabled { p.on_accent } else { p.subtle },
            ))
            .tooltip(tooltip(p, if busy { "Stop" } else { "Send" }, Some(if busy { "Esc" } else { "Enter" })))
            .on_click(cx.listener(|shell, _, window, cx| {
                if shell.session().conversation.busy {
                    shell.stop(cx)
                } else {
                    shell.send(window, cx)
                }
            }));

        let mut composer = div()
            .id("composer")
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
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.card))
            .when(!session.attachments.is_empty(), |c| c.child(attachments))
            .child(div().px(px(4.)).child(self.draft.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        icon_button(
                            "plus",
                            p,
                            "plus",
                            "Add files",
                            Some("Ctrl+Shift+A"),
                            cx.listener(|shell, _, _, cx| {
                                shell.menu = if shell.menu == Some(Menu::Plus) { None } else { Some(Menu::Plus) };
                                cx.notify();
                            }),
                        )
                        .when(menu_open == Some(Menu::Plus), |b| b.bg(p.hover)),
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
                                .child(div().min_w_0().truncate().child(note)),
                        )
                    })
                    .child(div().flex_1())
                    .children(picker)
                    .child(send),
            );

        if let Some(menu) = menu_open {
            let body = match menu {
                Menu::Model => self.model_menu(cx),
                Menu::Plus => self.plus_menu(cx),
            };
            composer = composer.child(
                deferred(
                    anchored()
                        .anchor(if menu == Menu::Model { gpui::Anchor::BottomRight } else { gpui::Anchor::BottomLeft })
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .occlude()
                                .mb(px(6.))
                                .on_mouse_down_out(cx.listener(|shell, _, _, cx| {
                                    shell.menu = None;
                                    cx.notify();
                                }))
                                .child(body),
                        ),
                )
                .with_priority(1),
            );
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(composer)
            .when_some(session.status.clone(), |c, status| {
                c.child(
                    div()
                        .px(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.warning)
                        .child(status),
                )
            })
    }

    fn menu_shell(&self) -> Div {
        let p = self.palette;
        div()
            .min_w(px(240.))
            .max_w(px(340.))
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .rounded(px(radius::MENU))
            .bg(p.raised)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .text_size(px(text::UI))
    }

    fn model_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let mut menu = self.menu_shell();
        for option in [session.pickers.model(), session.pickers.effort()].into_iter().flatten() {
            menu = menu.child(menu_heading(p, option.name.clone()));
            for (i, (value, name)) in option.options.iter().enumerate() {
                let chosen = *value == option.current;
                let config_id = option.id.clone();
                let value = value.clone();
                let (label, provider) = split_provider(name);
                menu = menu.child(
                    div()
                        .id(ElementId::Name(format!("{}-{i}", option.id).into()))
                        .h(px(32.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .hover(|row| row.bg(p.hover))
                        .cursor_pointer()
                        .when(option.category == "model", |row| row.child(model_glyph(label, p)))
                        .child(div().flex_1().min_w_0().truncate().child(capitalize(label)))
                        .when_some(provider, |row, provider| {
                            row.child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(provider.to_owned()))
                        })
                        .child(div().w(px(16.)).when(chosen, |slot| slot.child(icon("check", 14., p.fg))))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.set_config(config_id.clone(), value.clone(), cx)
                        })),
                );
            }
        }
        menu
    }

    fn plus_menu(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        self.menu_shell().child(
            div()
                .id("attach")
                .h(px(32.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .hover(|row| row.bg(p.hover))
                .cursor_pointer()
                .child(icon("paperclip", 15., p.muted))
                .child(div().flex_1().child("Add files or photos"))
                .child(shortcut(p, "Ctrl+Shift+A"))
                .on_click(cx.listener(|shell, _, window, cx| shell.choose_paths(false, window, cx))),
        )
    }

    fn empty_state(&self, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let folder = folder_name(&self.session().history.workspace);
        let suggestions = [
            ("search", "Explain how this codebase is organised"),
            ("circle-alert", "Find a bug and propose a fix"),
            ("list-checks", "Write tests for the recent changes"),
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
                        // The Prime Agent butterfly in flight over the welcome line, its wings
                        // lined up with the text (the box leaves room for the bob and tilt).
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .mb(px(10.))
                            .child(div().ml(px(4. - flight::LIFT_LIMIT)).child(splash::butterfly(
                                72.,
                                if motion::reduced() { Pose::REST } else { self.flight.pose() },
                                p.fg,
                            )))
                            .child(
                                div()
                                    .px(px(4.))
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
                                        shell.draft.update(cx, |input, cx| input.set_text(label, cx));
                                        let handle = shell.draft.read(cx).focus_handle().clone();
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
        let mut body = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(18.))
            .px(px(24.))
            .pt(px(if turn_index == 0 { 20. } else { 10. }))
            .pb(px(if turn_index + 1 == turns_len { 24. } else { 10. }));
        // User message.
        body = body.child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(6.))
                .child(
                    div()
                        .max_w(relative_px(0.8))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(radius::CARD))
                        .bg(p.raised)
                        .text_size(px(text::BODY))
                        .line_height(px(23.))
                        .children(turn.prompt.lines().map(|line| div().child(if line.is_empty() { " ".to_owned() } else { line.to_owned() }))),
                )
                .when(!turn.attachments.is_empty(), |c| {
                    c.child(
                        div().flex().flex_wrap().justify_end().gap(px(6.)).children(
                            turn.attachments.iter().map(|name| chip(p, "paperclip", name.clone())),
                        ),
                    )
                }),
        );
        // Run header: only real elapsed time (no token figures without usage events).
        let elapsed = if live {
            turn.started_at.map(|start| now.saturating_sub(start))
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
                    ),
            );
        }
        let mut answer = String::new();
        for part in groups(&turn.steps) {
            match part {
                Ok(index) => {
                    if let Step::Text(text) = &turn.steps[index] {
                        answer.push_str(&text.text);
                        answer.push('\n');
                        body = body.child(markdown::answer(p, &format!("md-{key}-{turn_index}-{index}"), &text.doc));
                    }
                }
                Err(group) => {
                    let toggle_key = (key.clone(), turn_index, group.range.start);
                    let toggled = self.toggled_groups.contains(&toggle_key);
                    let steps = &turn.steps[group.range.clone()];
                    // Live groups start open, settled multi-step groups start folded.
                    let open = if live || steps.len() == 1 { !toggled } else { toggled };
                    let mut trail = div().flex().flex_col().gap(px(2.));
                    if steps.len() > 1 {
                        let k = toggle_key.clone();
                        trail = trail.child(
                            div()
                                .id(ElementId::Name(format!("group-{turn_index}-{}", group.range.start).into()))
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(text::UI))
                                .text_color(p.muted)
                                .hover(|row| row.text_color(p.fg))
                                .cursor_pointer()
                                .child(summary(steps))
                                .child(icon(if open { "chevron-down" } else { "chevron-right" }, 14., p.subtle))
                                .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                    if !shell.toggled_groups.remove(&k) {
                                        shell.toggled_groups.insert(k.clone());
                                    }
                                    shell.remeasure(turn_index);
                                    cx.notify();
                                })),
                        );
                    }
                    if open {
                        // Long runs show their latest rows; the rest sit behind one row.
                        let full = self.full_groups.contains(&toggle_key);
                        let hidden = if full { 0 } else { steps.len().saturating_sub(TRAIL_TAIL) };
                        if hidden > 0 {
                            let k = toggle_key.clone();
                            trail = trail.child(
                                div()
                                    .id(ElementId::Name(format!("earlier-{turn_index}-{}", group.range.start).into()))
                                    .h(px(26.))
                                    .pl(px(6.))
                                    .flex()
                                    .items_center()
                                    .text_size(px(text::SMALL))
                                    .text_color(p.subtle)
                                    .hover(|row| row.text_color(p.fg))
                                    .cursor_pointer()
                                    .child(format!("Show {hidden} earlier {}", if hidden == 1 { "step" } else { "steps" }))
                                    .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                        shell.full_groups.insert(k.clone());
                                        shell.remeasure(turn_index);
                                        cx.notify();
                                    })),
                            );
                        }
                        for (offset, step) in steps.iter().enumerate().skip(hidden) {
                            let index = group.range.start + offset;
                            trail = trail.child(self.trail_row(turn_index, index, step, live));
                        }
                    }
                    body = body.child(trail);
                }
            }
        }
        if live {
            for permission in &session.permissions {
                body = body.child(self.permission_card(permission));
            }
            let activity = session.conversation.activity();
            let paint = self.shimmer.paint(clock::now(), text::UI, motion::reduced());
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
                            self.shimmer.base_level(clock::now(), motion::reduced()),
                            self.shimmer.warn_level(clock::now()),
                        )
                        .theme(p.theme)
                        .font_size(text::UI),
                    ),
            );
        } else if let Some(outcome) = &turn.outcome {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(text::SMALL))
                    .text_color(if outcome == "Stopped" { p.muted } else { p.danger })
                    .child(icon(if outcome == "Stopped" { "ban" } else { "circle-alert" }, 14., p.subtle))
                    .child(outcome.clone()),
            );
        }
        if !live && !answer.is_empty() {
            let copy = answer.trim_end().to_owned();
            body = body.child(
                div().flex().gap(px(2.)).child(icon_button(
                    ElementId::Name(format!("copy-{turn_index}").into()),
                    p,
                    "copy",
                    "Copy answer",
                    None,
                    move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone())),
                )),
            );
        }
        div().w_full().flex().justify_center().child(body).into_any_element()
    }

    fn trail_row(&self, turn: usize, index: usize, step: &Step, live: bool) -> AnyElement {
        let p = self.palette;
        match step {
            Step::Thought(thought) => {
                let thinking = live && thought.seconds.is_none();
                let label = match thought.seconds {
                    Some(s) => format!("Thought for {s}s"),
                    None if thinking => "Thinking".into(),
                    None => "Thought".into(),
                };
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(ElementId::Name(format!("thought-{turn}-{index}").into()))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(text::UI))
                            .text_color(p.muted)
                            .hover(|row| row.text_color(p.fg))
                            .cursor_pointer()
                            .child(icon("brain", 15., p.subtle))
                            .child(label)
                            .child(icon(if thought.expanded { "chevron-down" } else { "chevron-right" }, 13., p.subtle))
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                let session = &mut shell.sessions[shell.active];
                                if let Some(Step::Thought(t)) = session
                                    .conversation
                                    .turns
                                    .get_mut(turn)
                                    .and_then(|t| t.steps.get_mut(index))
                                {
                                    t.expanded = !t.expanded;
                                }
                                shell.remeasure(turn);
                                cx.notify();
                            })),
                    )
                    .when(thought.expanded, |c| {
                        c.child(
                            div()
                                .ml(px(7.))
                                .pl(px(15.))
                                .py(px(4.))
                                .border_l_1()
                                .border_color(p.border)
                                .text_size(px(text::SMALL))
                                .line_height(px(20.))
                                .text_color(p.muted)
                                .children(thought.text.lines().map(|l| div().child(l.to_owned()))),
                        )
                    })
                    .into_any_element()
            }
            Step::Tool(tool) => {
                let expanded = tool.expanded;
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(ElementId::Name(format!("tool-{turn}-{index}").into()))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(8.))
                            .hover(|row| row.bg(p.hover))
                            .cursor_pointer()
                            .child(div().pl(px(6.)).child(icon(tool_icon(&tool.kind), 15., p.subtle)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(ToolCallRowEl::new(oxyn_call(tool), clock::now()).theme(p.theme)),
                            )
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                let session = &mut shell.sessions[shell.active];
                                if let Some(Step::Tool(t)) = session
                                    .conversation
                                    .turns
                                    .get_mut(turn)
                                    .and_then(|t| t.steps.get_mut(index))
                                {
                                    t.expanded = !t.expanded;
                                }
                                shell.remeasure(turn);
                                cx.notify();
                            })),
                    )
                    .when(expanded, |c| {
                        let body = if tool.output.is_empty() {
                            tool.target.clone().unwrap_or_else(|| tool.title.clone())
                        } else {
                            tool.output.clone()
                        };
                        c.child(
                            div()
                                .ml(px(30.))
                                .my(px(4.))
                                .p(px(10.))
                                .max_h(px(260.))
                                .overflow_hidden()
                                .rounded(px(radius::ROW))
                                .bg(p.strip)
                                .font_family(theme::MONO)
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(p.muted)
                                .children(body.lines().take(80).map(|l| div().child(l.to_owned()))),
                        )
                    })
                    .into_any_element()
            }
            Step::Text(_) => div().into_any_element(),
        }
    }

    fn permission_card(&self, permission: &Permission) -> Div {
        let p = self.palette;
        let stopping = self.session().conversation.stopping;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(radius::CARD))
            .bg(p.raised)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("shield", 16., p.warning))
                    .child(div().font_weight(FontWeight::MEDIUM).child(permission.title.clone())),
            )
            .when(!permission.details.is_empty(), |card| {
                card.child(
                    div()
                        .max_h(px(180.))
                        .overflow_hidden()
                        .p(px(10.))
                        .rounded(px(radius::ROW))
                        .bg(p.strip)
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .children(permission.details.lines().take(14).map(|l| div().child(l.to_owned()))),
                )
            })
            .child(
                div().flex().flex_wrap().gap(px(6.)).children(
                    permission.options.iter().enumerate().map(|(i, (option, name))| {
                        let request = permission.id.clone();
                        let option = option.clone();
                        div()
                            .id(ElementId::Name(format!("permission-{i}-{}", permission.id).into()))
                            .h(px(30.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(radius::CHIP))
                            .text_size(px(text::UI))
                            .when(i == 0, |b| b.bg(p.accent).text_color(p.on_accent))
                            .when(i != 0, |b| b.bg(p.card).hover(|b| b.bg(p.hover)))
                            .when(!stopping, |b| b.cursor_pointer())
                            .child(name.clone())
                            .on_click(self.on(move |shell, _: &ClickEvent, _, cx| {
                                shell.respond_to_permission(request.clone(), Some(option.clone()), cx)
                            }))
                    }),
                ),
            )
    }

    fn right_pane(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let session = self.session();
        let running = session.conversation.subagents.iter().filter(|s| s.running()).count();
        let mut review = Tab::new("review", "Review");
        review.icon = Some("diff".into());
        let mut subagents = Tab::new("subagents", "Subagents");
        if !session.conversation.subagents.is_empty() {
            subagents = subagents.count(session.conversation.subagents.len() as u32);
        }
        subagents.busy = running > 0;
        let tabs = Tabs::new(
            vec![review, subagents],
            Some(match self.right_tab {
                RightTab::Review => "review",
                RightTab::Subagents => "subagents",
            }),
        );
        let body = match self.right_tab {
            RightTab::Review => self.review(cx).into_any_element(),
            RightTab::Subagents => self.subagents_view().into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .child(
                div()
                    .h(px(48.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .child(
                        div().flex_1().child(
                            TabsEl::new(tabs)
                                .theme(p.theme)
                                .on_select({
                                    let this = cx.entity().downgrade();
                                    move |index, _, cx| {
                                        let _ = this.update(cx, |shell, cx| {
                                            shell.right_tab = if index == 0 { RightTab::Review } else { RightTab::Subagents };
                                            if shell.right_tab == RightTab::Review {
                                                shell.refresh_changes(cx);
                                            }
                                            cx.notify();
                                        });
                                    }
                                }),
                        ),
                    )
                    .when(self.right_tab == RightTab::Review, |bar| {
                        bar.child(icon_button(
                            "refresh",
                            p,
                            "refresh-cw",
                            "Refresh changes",
                            None,
                            cx.listener(|shell, _, _, cx| shell.refresh_changes(cx)),
                        ))
                    })
                    .child(icon_button(
                        "close-pane",
                        p,
                        "x",
                        "Close panel",
                        Some("Ctrl+Alt+B"),
                        cx.listener(|shell, _, _, cx| shell.toggle_details(cx)),
                    )),
            )
            .child(div().flex_1().min_h_0().child(body))
    }

    fn subagents_view(&self) -> AnyElement {
        let p = self.palette;
        let session = self.session();
        let roster = &session.conversation.subagents;
        if roster.is_empty() {
            return pane_note(p, "network", "No subagents in this session yet.").into_any_element();
        }
        let nodes = roster
            .iter()
            .enumerate()
            .map(|(i, agent)| {
                let state = match agent.status.as_str() {
                    s if agent.running() && s == "pending" => AgentState::Submitted,
                    _ if agent.running() => AgentState::Streaming,
                    "completed" | "done" | "succeeded" => AgentState::Done {
                        elapsed: Duration::ZERO,
                        waited: Duration::ZERO,
                    },
                    other => AgentState::Error {
                        kind: oxyn_core::state::ErrorKind::Other(
                            agent.error.clone().unwrap_or_else(|| other.to_owned()),
                        ),
                    },
                };
                let mut node = AgentNode::new(
                    &agent.id,
                    None,
                    agent.name.as_deref().unwrap_or(&agent.id),
                    (i % 8) as u8,
                    state,
                );
                node.summary = agent.model.clone().filter(|_| agent.running());
                node.result = agent.tokens.map(|t| format!("{} tokens", group_thousands(t)));
                node
            })
            .collect();
        div()
            .id("subagents")
            .size_full()
            .overflow_y_scroll()
            .p(px(10.))
            .child(SubagentTreeEl::new(RunGraph { nodes }, clock::now(), TreeVariant::Indented))
            .when_some(session.conversation.outstanding, |c, n| {
                c.child(
                    div()
                        .mt(px(8.))
                        .px(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(format!("{n} still running when the last turn settled")),
                )
            })
            .into_any_element()
    }

    fn review(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        match &self.changes {
            None => pane_note(p, "loader-circle", "Reading changes…"),
            Some(Err(error)) => pane_note(p, "circle-alert", error),
            Some(Ok(changes)) if changes.files.is_empty() => pane_note(p, "check", "No changes in this folder."),
            Some(Ok(changes)) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(14.))
                        .py(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(format!(
                            "{} {}",
                            changes.files.len(),
                            if changes.files.len() == 1 { "file changed" } else { "files changed" }
                        )),
                )
                .child(
                    div()
                        .id("change-list")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .px(px(6.))
                        .children(changes.files.iter().enumerate().map(|(index, change)| {
                            let selected = self.selected_change == Some(index);
                            let status = change.status.trim().to_owned();
                            div()
                                .id(("change", index))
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
                                .child(div().flex_1().min_w_0().truncate().child(change.path.display().to_string()))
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
                        .child(match &self.patch {
                            None if self.selected_change.is_none() => {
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
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let now = std::time::Instant::now();
        let (sidebar_width, sidebar_moving) = self.sidebar.width(now);
        let (details_width, details_moving) = self.details.width(now);
        if sidebar_moving || details_moving {
            window.request_animation_frame();
        }
        if let Some(turn) = self.session().conversation.turns.last()
            && self.session().conversation.busy
        {
            let state = match turn.steps.last() {
                Some(Step::Thought(_)) => AgentState::Thinking { header: None },
                _ => AgentState::Streaming,
            };
            self.shimmer.update(self.session().conversation.activity(), &state, clock::now());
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
        let away = !empty && self.away_from_latest();
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .when(sidebar_width > 1., |m| m.rounded_tl(px(12.)))
            .child(self.header(sidebar_width > 1., cx))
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
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(transcript)
                    .when(away, |area| {
                        area.child(
                            div().absolute().bottom(px(12.)).w_full().flex().justify_center().child(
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
                                    .shadow_md()
                                    .cursor_pointer()
                                    .child(icon("arrow-down", 16., p.fg))
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        let list = &shell.session().list;
                                        list.scroll_to_end();
                                        list.set_follow_mode(FollowMode::Tail);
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
                cx.notify();
            }))
            .on_action(cx.listener(|shell, _: &ToggleRightPane, _, cx| shell.toggle_details(cx)))
            .on_action(cx.listener(|shell, _: &StopRun, _, cx| {
                if shell.menu.take().is_some() {
                    cx.notify();
                } else {
                    shell.stop(cx)
                }
            }))
            .on_action(cx.listener(|shell, _: &ToggleTheme, _, cx| shell.toggle_theme(cx)))
            .size_full()
            .flex()
            .bg(p.window)
            .text_color(p.fg)
            .text_size(px(text::UI))
            .child(pane_slot(sidebar_width, SIDEBAR_WIDTH, self.sidebar(cx)))
            .child(main)
            .child(pane_slot(details_width, RIGHT_WIDTH, self.right_pane(cx)))
    }
}

// ── small parts ──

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

/// A model's brand mark from Oxyn's brand set when its name resolves, else a CPU outline.
fn model_glyph(name: &str, p: Palette) -> AnyElement {
    oxyn_gpui::brand_icon(name, 14., p.fg, false)
        .map(IntoElement::into_any_element)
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

/// An ACP tool call as Oxyn's `ToolCall` model, for `ToolCallRowEl`. Only fields the frames
/// carried are set; timings are when this app saw the events.
fn oxyn_call(tool: &Tool) -> ToolCall {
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
        "failed" => ToolCallState::Failed {
            kind: ToolErrorKind::Tool,
            code: None,
            message: None,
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
        .px(px(8.))
        .pt(px(6.))
        .pb(px(2.))
        .text_size(px(text::FOOTNOTE))
        .text_color(p.subtle)
        .child(label)
}

fn icon_button(
    id: impl Into<ElementId>,
    p: Palette,
    glyph: &'static str,
    label: &'static str,
    keys: Option<&'static str>,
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
        .tooltip(tooltip(p, label, keys))
        .on_click(on_click)
}

/// Keyboard shortcut chip: Oxyn Pro's `KbdEl` keycaps when available.
fn shortcut(p: Palette, keys: &'static str) -> AnyElement {
    #[cfg(oxyn_pro)]
    {
        let _ = p;
        oxyn_gpui::KbdEl::new(&keys.replace("Ctrl", "Mod"), oxyn_core::primitives::display::Platform::Other)
            .into_any_element()
    }
    #[cfg(not(oxyn_pro))]
    {
        div()
            .text_size(px(text::FOOTNOTE))
            .text_color(p.subtle)
            .child(keys)
            .into_any_element()
    }
}

struct Tooltip {
    #[cfg_attr(oxyn_pro, allow(dead_code))]
    palette: Palette,
    label: &'static str,
    keys: Option<&'static str>,
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(oxyn_pro)]
        {
            let mut tip = oxyn_gpui::TooltipEl::new(self.label);
            if let Some(keys) = self.keys {
                tip = tip.shortcut(keys);
            }
            div().child(tip)
        }
        #[cfg(not(oxyn_pro))]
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
                .child(self.label)
                .when_some(self.keys, |d, k| d.child(div().text_color(p.subtle).child(k)))
        }
    }
}

fn tooltip(p: Palette, label: &'static str, keys: Option<&'static str>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| {
        cx.new(|_| Tooltip {
            palette: p,
            label,
            keys,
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

struct Pane {
    open_width: f32,
    open: bool,
    initial_width: f32,
    started: Option<std::time::Instant>,
}

impl Pane {
    fn new(open_width: f32, open: bool) -> Self {
        Self {
            open_width,
            open,
            initial_width: 0.,
            started: None,
        }
    }

    fn toggle(&mut self, now: std::time::Instant) {
        self.initial_width = self.width(now).0;
        self.open = !self.open;
        self.started = Some(now);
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
        use oxyn_core::ease::Ease;
        let eased = oxyn_tokens::motion::ease::OUT.ease(progress);
        (
            self.initial_width + (target - self.initial_width) * eased,
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn pane_reverses_from_its_current_width() {
        let start = Instant::now();
        let mut pane = Pane::new(254., false);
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
        let mut pane = Pane::new(188., false);
        assert_eq!(pane.width(start), (0., false));

        pane.toggle(start);
        assert_eq!(pane.width(start + PANE_OPEN), (188., false));
    }

    #[test]
    fn acp_tool_maps_to_oxyn_row_model() {
        let tool = Tool {
            id: "t".into(),
            title: "cargo test".into(),
            status: "completed".into(),
            output: String::new(),
            expanded: false,
            kind: "execute".into(),
            target: Some("cargo test".into()),
            locations: Vec::new(),
            started_at: Some(1_000),
            ended_at: Some(1_400),
        };
        let call = oxyn_call(&tool);
        assert_eq!(call.kind, ToolKind::Shell);
        assert_eq!(call.target, Some(Target::Command("cargo test".into())));
        assert!(matches!(call.state, ToolCallState::Succeeded { .. }));
        assert_eq!(call.duration(ClockMs(5_000)), Some(Duration::from_millis(400)));
    }
}
