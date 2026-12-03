use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    Context, Div, Entity, ExternalPaths, FocusHandle, Focusable, IntoElement, MouseButton,
    PathPromptOptions, ScrollHandle, SharedString, Stateful, Window, div, prelude::*, px, rgb,
};
use gpui_component::{
    input::{Input, InputEvent, InputState},
    text::TextView,
};

use crate::{
    agent::{Agent, Event, Permission},
    conversation::{Conversation, Step},
    session::History,
    workspace::{Attachment, Changes, MAX_ATTACHMENTS},
};

gpui::actions!(
    prime_desktop,
    [SendDraft, NewSession, OpenWorkspace, AttachFiles]
);

const BACKGROUND: u32 = 0x0b0b0b;
const CONVERSATION: u32 = 0x141414;
const DETAIL: u32 = 0x111111;
const BORDER: u32 = 0x292929;
const COMPOSER: u32 = 0x1a1a1a;
const HOVER: u32 = 0x252525;
const PRESSED: u32 = 0x363636;
const TEXT: u32 = 0xf1f1f1;
const MUTED: u32 = 0xababab;
const PANE_OPEN: Duration = Duration::from_millis(320);
const PANE_CLOSE: Duration = Duration::from_millis(240);

pub struct Shell {
    sidebar: Pane,
    details: Pane,
    sidebar_control: FocusHandle,
    details_control: FocusHandle,
    send_control: FocusHandle,
    draft: Entity<InputState>,
    sessions: Vec<Session>,
    active: usize,
    picker_open: bool,
    change_request: u64,
    changes: Option<Result<Arc<Changes>, String>>,
    selected_change: Option<usize>,
    patch: Option<Result<String, String>>,
    storage_error: Option<String>,
}

struct Session {
    history: History,
    agent: Option<Agent>,
    conversation: Conversation,
    scroll: ScrollHandle,
    draft: String,
    attachments: Vec<Attachment>,
    attachment_status: Option<String>,
    permissions: Vec<Permission>,
    started: Option<Instant>,
}

impl Session {
    fn new(mut history: History) -> Self {
        let turns = std::mem::take(&mut history.turns);
        Self {
            history,
            agent: None,
            conversation: Conversation {
                turns,
                ..Conversation::default()
            },
            scroll: ScrollHandle::new(),
            draft: String::new(),
            attachments: Vec::new(),
            attachment_status: None,
            permissions: Vec::new(),
            started: None,
        }
    }

    fn title(&self) -> &str {
        self.conversation
            .turns
            .first()
            .and_then(|turn| {
                turn.prompt
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .map(str::trim)
                    .or_else(|| turn.attachments.first().map(String::as_str))
            })
            .unwrap_or("New session")
    }
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder("Write a prompt…")
        });
        window.focus(&draft.read(cx).focus_handle(cx));
        cx.subscribe(&draft, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let (mut history, storage_error) = match History::read_all() {
            Ok(history) => (history, None),
            Err(error) => (Vec::new(), Some(format!("History · {error}"))),
        };
        let active = history.len();
        history.push(History::new(std::env::current_dir().unwrap_or_default()));

        Self {
            sidebar: Pane::new(206., true),
            details: Pane::new(304., false),
            sidebar_control: cx.focus_handle().tab_stop(true),
            details_control: cx.focus_handle().tab_stop(true),
            send_control: cx.focus_handle().tab_stop(true),
            draft,
            sessions: history.into_iter().map(Session::new).collect(),
            active,
            picker_open: false,
            change_request: 0,
            changes: None,
            selected_change: None,
            patch: None,
            storage_error,
        }
    }

    fn session(&self) -> &Session {
        &self.sessions[self.active]
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active || self.picker_open {
            return;
        }
        self.sessions[self.active].draft = self.draft.read(cx).value().to_string();
        self.active = index;
        let next = self.session();
        let draft = next.draft.clone();
        let placeholder = if next.conversation.turns.is_empty() {
            "Write a prompt…"
        } else {
            "Write a follow-up…"
        };
        if !next.conversation.turns.is_empty() && next.scroll.max_offset().height == px(0.) {
            next.scroll.scroll_to_bottom();
        }
        self.draft.update(cx, |input, cx| {
            input.set_value(draft, window, cx);
            input.set_placeholder(placeholder, window, cx);
            input.focus(window, cx);
        });
        self.refresh_changes(cx);
        cx.notify();
    }

    fn new_session(&mut self, workspace: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker_open {
            return;
        }
        let index = self.sessions.len();
        self.sessions.push(Session::new(History::new(workspace)));
        self.select(index, window, cx);
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.active;
        let session = &mut self.sessions[index];
        if session.conversation.busy || self.picker_open {
            return;
        }
        let prompt = self.draft.read(cx).value().to_string();
        if prompt.trim().is_empty() && session.attachments.is_empty() {
            return;
        }
        if !session.conversation.turns.is_empty()
            && session.agent.is_none()
            && session.history.resume.is_none()
        {
            session.attachment_status =
                Some("Start a new session to reconnect to Prime Agent.".into());
            cx.notify();
            return;
        }
        let connecting = session.agent.is_none();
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
        session.conversation.submit(prompt, names, connecting);
        let started = Instant::now();
        session.started = Some(started);
        if connecting {
            match Agent::start(
                session.history.workspace.clone(),
                session.history.resume.clone(),
            ) {
                Ok((agent, events)) => {
                    session.agent = Some(agent);
                    cx.spawn(async move |shell, cx| {
                        while let Ok(event) = events.recv().await {
                            if shell
                                .update(cx, |shell, cx| shell.agent_event(index, event, cx))
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                }
                Err(error) => {
                    self.agent_event(index, Event::Disconnected(error.to_string()), cx);
                    return;
                }
            }
        }
        if session
            .agent
            .as_ref()
            .is_some_and(|agent| agent.prompt(content))
        {
            session.attachments.clear();
            session.attachment_status = None;
            self.draft.update(cx, |draft, cx| {
                draft.set_value("", window, cx);
                draft.set_placeholder("Write a follow-up…", window, cx);
                draft.focus(window, cx);
            });
        } else {
            self.agent_event(
                index,
                Event::Disconnected("Prime Agent disconnected.".into()),
                cx,
            );
        }
        self.session().scroll.scroll_to_bottom();
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = shell.update(cx, |shell, cx| {
                    let busy = shell.sessions[index].started == Some(started);
                    if busy && index == shell.active {
                        cx.notify();
                    }
                    busy
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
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

    fn away_from_latest(&self) -> bool {
        let scroll = &self.session().scroll;
        scroll.max_offset().height + scroll.offset().y > px(32.)
    }

    fn agent_event(&mut self, index: usize, event: Event, cx: &mut Context<Self>) {
        let follow = index == self.active && !self.away_from_latest();
        let session = &mut self.sessions[index];
        let event = match event {
            Event::Permission(permission) if !session.conversation.stopping => {
                session.permissions.push(permission);
                cx.notify();
                return;
            }
            event => event,
        };
        if matches!(&event, Event::Disconnected(_)) {
            session.agent = None;
        }
        if let Event::Ready(id) = &event {
            session.history.resume = Some(id.clone());
        }
        if follow {
            session.scroll.scroll_to_bottom();
        }
        let was_busy = session.conversation.busy;
        session.conversation.apply(event);
        if was_busy && !session.conversation.busy {
            session.started = None;
            session.permissions.clear();
            if session.history.resume.is_some() {
                self.storage_error = session
                    .history
                    .save(&session.conversation.turns)
                    .err()
                    .map(|error| format!("History · {error}"));
            }
            if index == self.active && self.details.open {
                self.refresh_changes(cx);
            }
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
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !directories,
            prompt: Some(
                if directories {
                    "Open workspace"
                } else {
                    "Attach files"
                }
                .into(),
            ),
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
                            shell.sessions[shell.active].attachment_status = Some(error.to_string())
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
        self.sessions[index].attachment_status = Some("Reading attachments…".into());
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
                session.attachment_status = (!errors.is_empty()).then(|| errors.join("\n"));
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
        if !self.details.open {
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

    fn composer(&self, window: &Window, cx: &Context<Self>) -> Div {
        let session = self.session();
        let enabled = if session.conversation.busy {
            !session.conversation.stopping
        } else {
            !self.picker_open
                && (!self.draft.read(cx).value().trim().is_empty()
                    || !session.attachments.is_empty())
        };
        let can_attach = !self.picker_open
            && !session.conversation.busy
            && session.attachments.len() < MAX_ATTACHMENTS;
        let label = if session.conversation.stopping {
            "Stopping…"
        } else if session.conversation.busy {
            "Stop"
        } else {
            "Send"
        };
        div()
            .key_context("PrimeComposer")
            .on_drop(cx.listener(|shell, paths: &ExternalPaths, _, cx| {
                shell.attach_paths(paths.paths().to_vec(), cx);
            }))
            .on_action(cx.listener(|shell, _: &SendDraft, window, cx| {
                cx.stop_propagation();
                shell.send(window, cx);
            }))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(COMPOSER))
            .p_2()
            .when(!session.attachments.is_empty(), |composer| {
                composer.child(div().flex().flex_wrap().gap_1().px_1().pt_1().children(
                    session.attachments.iter().enumerate().map(|(index, file)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .px_2()
                            .py_1()
                            .text_size(px(12.))
                            .child(div().max_w(px(140.)).truncate().child(file.name.clone()))
                            .child(
                                div()
                                    .text_color(rgb(MUTED))
                                    .child(format!("{} KB", file.size.div_ceil(1024))),
                            )
                            .child(
                                div()
                                    .id(("remove-attachment", index))
                                    .px_1()
                                    .cursor_pointer()
                                    .hover(|control| control.bg(rgb(PRESSED)))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        if !shell.picker_open {
                                            shell.sessions[shell.active].attachments.remove(index);
                                            cx.notify();
                                        }
                                    }))
                                    .child("×"),
                            )
                    }),
                ))
            })
            .when_some(session.attachment_status.clone(), |composer, message| {
                composer.child(
                    div()
                        .px_2()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(message),
                )
            })
            .child(Input::new(&self.draft).appearance(false))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .child(
                        text_control("attach-files", "+ Attach")
                            .when(can_attach, |button| {
                                button
                                    .cursor_pointer()
                                    .hover(|button| button.bg(rgb(PRESSED)))
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        shell.choose_paths(false, window, cx)
                                    }))
                            })
                            .when(!can_attach, |button| button.text_color(rgb(0x737373))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(folder_name(&session.history.workspace)),
                    )
                    .child(
                        text_control("composer-action", label)
                            .flex_none()
                            .when(enabled, |button| {
                                button
                                    .bg(rgb(TEXT))
                                    .text_color(rgb(BACKGROUND))
                                    .track_focus(&self.send_control)
                                    .when(self.send_control.is_focused(window), |button| {
                                        button.border_color(rgb(MUTED))
                                    })
                                    .cursor_pointer()
                                    .hover(|button| button.bg(rgb(0xd4d4d4)))
                                    .active(|button| button.bg(rgb(0xb9b9b9)))
                                    .on_click(cx.listener(|shell, _, window, cx| {
                                        if shell.session().conversation.busy {
                                            shell.stop(cx);
                                            let focus = shell.draft.read(cx).focus_handle(cx);
                                            window.focus(&focus);
                                        } else {
                                            shell.send(window, cx);
                                        }
                                    }))
                            })
                            .when(!enabled, |button| button.text_color(rgb(0x737373))),
                    ),
            )
    }

    fn conversation(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let session = self.session();
        let elapsed = session.started.map_or(0, |start| start.elapsed().as_secs());
        let composer = self.composer(window, cx);
        let mut surface = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .rounded(px(20.))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(CONVERSATION));
        if session.conversation.turns.is_empty() {
            return surface.justify_center().px_5().child(
                column()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(25.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child("New session"),
                    )
                    .child(composer),
            );
        }

        let transcript = self.transcript(window, cx);
        surface = surface.child(
            div()
                .id("transcript-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&session.scroll)
                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .px_5()
                        .py_5()
                        .child(transcript),
                ),
        );
        surface.child(
            div()
                .w_full()
                .flex_none()
                .flex()
                .justify_center()
                .px_5()
                .pb_4()
                .child(
                    column()
                        .gap_2()
                        .when_some(session.permissions.first(), |footer, permission| {
                            footer.child(self.permission_card(permission, cx))
                        })
                        .when(session.conversation.busy, |footer| {
                            footer.child(
                                div()
                                    .px_2()
                                    .text_size(px(12.))
                                    .text_color(rgb(MUTED))
                                    .child(format!(
                                        "{}   ·   {elapsed}s",
                                        if session.conversation.stopping {
                                            "Stopping…"
                                        } else {
                                            if session.permissions.is_empty() {
                                                session.conversation.activity
                                            } else {
                                                "Waiting for approval…"
                                            }
                                        }
                                    )),
                            )
                        })
                        .when(self.away_from_latest(), |footer| {
                            footer.child(
                                text_control("jump-to-latest", "Jump to latest")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|shell, _, _, cx| {
                                        shell.session().scroll.scroll_to_bottom();
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(composer),
                ),
        )
    }

    fn permission_card(&self, permission: &Permission, cx: &Context<Self>) -> Div {
        let cancel = permission.id.clone();
        div()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(DETAIL))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(format!("Approve tool call · {}", permission.title)),
            )
            .when(!permission.details.is_empty(), |card| {
                card.child(
                    div()
                        .id("permission-details")
                        .max_h(px(96.))
                        .overflow_scroll()
                        .font_family("Consolas")
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .child(permission.details.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        text_control("cancel-permission", "Cancel")
                            .cursor_pointer()
                            .hover(|button| button.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.respond_to_permission(cancel.clone(), None, cx)
                            })),
                    )
                    .children(permission.options.iter().enumerate().map(
                        |(index, (option, label))| {
                            let id = permission.id.clone();
                            let option = option.clone();
                            list_control(("permission-option", index), label.clone())
                                .border_1()
                                .border_color(rgb(BORDER))
                                .cursor_pointer()
                                .hover(|button| button.bg(rgb(HOVER)))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    shell.respond_to_permission(
                                        id.clone(),
                                        Some(option.clone()),
                                        cx,
                                    )
                                }))
                        },
                    )),
            )
    }

    fn transcript(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let session = self.session();
        let mut transcript = column().gap_5();
        for (turn_index, turn) in session.conversation.turns.iter().enumerate() {
            transcript = transcript.child(
                div().flex().justify_end().child(
                    div()
                        .max_w(px(540.))
                        .rounded(px(12.))
                        .bg(rgb(COMPOSER))
                        .px_3()
                        .py_2()
                        .when(!turn.prompt.trim().is_empty(), |bubble| {
                            bubble.child(turn.prompt.clone())
                        })
                        .when(!turn.attachments.is_empty(), |bubble| {
                            bubble.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .text_size(px(12.))
                                    .text_color(rgb(MUTED))
                                    .children(
                                        turn.attachments
                                            .iter()
                                            .map(|name| div().child(name.clone())),
                                    ),
                            )
                        }),
                ),
            );
            for (step_index, step) in turn.steps.iter().enumerate() {
                let id = SharedString::from(format!(
                    "session-{}-turn-{turn_index}-step-{step_index}",
                    self.active
                ));
                transcript = match step {
                    Step::Text(text) => transcript
                        .child(TextView::markdown(id, text.clone(), window, cx).selectable(true)),
                    Step::Tool(tool) => {
                        let status = match tool.status.as_str() {
                            "pending" => "Pending",
                            "in_progress" => "Running",
                            "completed" => "Done",
                            "failed" => "Failed",
                            "cancelled" => "Stopped",
                            "interrupted" => "Interrupted",
                            "incomplete" => "Incomplete",
                            _ => "Updated",
                        };
                        let row = div()
                            .flex()
                            .gap_3()
                            .items_center()
                            .when(!tool.output.is_empty(), |row| {
                                row.child(div().text_color(rgb(MUTED)).child(if tool.expanded {
                                    "⌄"
                                } else {
                                    "›"
                                }))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(tool.title.clone()),
                            )
                            .child(div().text_color(rgb(MUTED)).child(status));
                        transcript.child(
                            div()
                                .text_size(px(13.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .child(
                                    div()
                                        .id(id)
                                        .px_3()
                                        .py_2()
                                        .when(!tool.output.is_empty(), |button| {
                                            button
                                                .cursor_pointer()
                                                .hover(|button| button.bg(rgb(HOVER)))
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    if let Step::Tool(tool) = &mut shell.sessions
                                                        [shell.active]
                                                        .conversation
                                                        .turns[turn_index]
                                                        .steps[step_index]
                                                    {
                                                        tool.expanded = !tool.expanded;
                                                    }
                                                    cx.notify();
                                                }))
                                        })
                                        .child(row),
                                )
                                .when(tool.expanded, |card| {
                                    card.child(
                                        div()
                                            .px_3()
                                            .pb_3()
                                            .text_color(rgb(MUTED))
                                            .child(tool.output.clone()),
                                    )
                                }),
                        )
                    }
                };
            }
            if let Some(outcome) = &turn.outcome {
                transcript = transcript.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(MUTED))
                        .child(outcome.clone()),
                );
            }
        }
        transcript
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let workspace = self.session().history.workspace.clone();
        div()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .pr_3()
            .pb_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .rounded(px(6.))
                            .bg(rgb(COMPOSER))
                            .px_2()
                            .py_1()
                            .child("◈"),
                    )
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Prime Agent"),
                    ),
            )
            .child(
                text_control("new-session", "+ New session")
                    .cursor_pointer()
                    .hover(|button| button.bg(rgb(HOVER)))
                    .on_click(cx.listener(|shell, _, window, cx| {
                        let workspace = shell.session().history.workspace.clone();
                        shell.new_session(workspace, window, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child("Workspace"),
                    )
                    .child(
                        list_control("workspace-picker", folder_name(&workspace))
                            .cursor_pointer()
                            .hover(|button| button.bg(rgb(HOVER)))
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.choose_paths(true, window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child("Sessions"),
            )
            .child(
                div()
                    .id("session-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(
                        self.sessions
                            .iter()
                            .enumerate()
                            .rev()
                            .map(|(index, session)| {
                                list_control(("session", index), session.title().to_owned())
                                    .cursor_pointer()
                                    .hover(|row| row.bg(rgb(HOVER)))
                                    .when(self.active == index, |row| row.bg(rgb(HOVER)))
                                    .when(session.conversation.busy, |row| {
                                        row.text_color(rgb(0xffffff))
                                    })
                                    .on_click(cx.listener(move |shell, _, window, cx| {
                                        shell.select(index, window, cx)
                                    }))
                            }),
                    ),
            )
            .when_some(self.storage_error.clone(), |sidebar, error| {
                sidebar.child(div().text_size(px(12.)).text_color(rgb(MUTED)).child(error))
            })
    }

    fn details(&self, cx: &Context<Self>) -> Div {
        let mut pane = div()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(DETAIL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(gpui::FontWeight::MEDIUM).child("Changes"))
                    .child(
                        text_control("refresh-changes", "Refresh")
                            .cursor_pointer()
                            .hover(|button| button.bg(rgb(HOVER)))
                            .on_click(cx.listener(|shell, _, _, cx| shell.refresh_changes(cx))),
                    ),
            );
        let changes = match &self.changes {
            Some(Ok(changes)) if !changes.files.is_empty() => changes,
            state => {
                let message = match state {
                    None => "Reading workspace…",
                    Some(Ok(_)) => "No working tree changes",
                    Some(Err(message)) => message,
                };
                return pane.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(message.to_owned()),
                );
            }
        };
        pane = pane.child(
            div()
                .id("change-list")
                .max_h(px(154.))
                .flex_none()
                .overflow_y_scroll()
                .children(changes.files.iter().enumerate().map(|(index, change)| {
                    list_control(("change", index), change.path.display().to_string())
                        .when(self.selected_change == Some(index), |row| {
                            row.bg(rgb(HOVER))
                        })
                        .cursor_pointer()
                        .hover(|row| row.bg(rgb(HOVER)))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED))
                                .child(change.status.clone()),
                        )
                        .on_click(
                            cx.listener(move |shell, _, _, cx| shell.select_change(index, cx)),
                        )
                })),
        );
        if let Some(index) = self.selected_change {
            let patch = match &self.patch {
                None => "Reading patch…",
                Some(Ok(patch)) if patch.is_empty() => "No text changes",
                Some(Ok(patch)) | Some(Err(patch)) => patch,
            };
            pane = pane.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .child(changes.files[index].path.display().to_string()),
                    )
                    .child(
                        div()
                            .id(("patch-scroll", index))
                            .flex_1()
                            .min_h_0()
                            .overflow_scroll()
                            .font_family("Consolas")
                            .text_size(px(11.))
                            .line_height(px(18.))
                            .child(patch.to_owned()),
                    ),
            );
        }
        pane
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let conversation = self.conversation(window, cx);
        let now = Instant::now();
        let (sidebar_width, sidebar_animating) = self.sidebar.width(now);
        let (details_width, details_animating) = self.details.width(now);
        if sidebar_animating || details_animating {
            window.request_animation_frame();
        }

        let sidebar_label = if self.sidebar.open {
            "Hide sidebar"
        } else {
            "Show sidebar"
        };
        let details_label = if self.details.open {
            "Hide details"
        } else {
            "Show details"
        };

        div()
            .size_full()
            .key_context("PrimeDesktop")
            .on_action(cx.listener(|shell, _: &NewSession, window, cx| {
                shell.new_session(shell.session().history.workspace.clone(), window, cx);
            }))
            .on_action(cx.listener(|shell, _: &OpenWorkspace, window, cx| {
                shell.choose_paths(true, window, cx);
            }))
            .on_action(cx.listener(|shell, _: &AttachFiles, window, cx| {
                shell.choose_paths(false, window, cx);
            }))
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .child(
                div()
                    .h(px(48.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .child(pane_control(
                        "sidebar-toggle",
                        sidebar_label,
                        &self.sidebar_control,
                        |shell| &mut shell.sidebar,
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.session().title().to_owned()),
                    )
                    .child(pane_control(
                        "details-toggle",
                        details_label,
                        &self.details_control,
                        |shell| &mut shell.details,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .px_3()
                    .pb_3()
                    .when(sidebar_width > 0., |row| {
                        row.child(pane_slot(
                            sidebar_width,
                            self.sidebar.open_width,
                            self.sidebar(cx),
                            false,
                        ))
                    })
                    .child(conversation)
                    .when(details_width > 0., |row| {
                        row.child(pane_slot(
                            details_width,
                            self.details.open_width,
                            self.details(cx),
                            true,
                        ))
                    }),
            )
    }
}

fn text_control(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(7.))
        .px_2()
        .py_1()
        .text_size(px(13.))
        .text_color(rgb(TEXT))
        .child(label)
}

fn column() -> Div {
    div().w_full().max_w(px(660.)).flex().flex_col()
}

fn pane_control(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    pane: fn(&mut Shell) -> &mut Pane,
    window: &Window,
    cx: &Context<Shell>,
) -> Stateful<Div> {
    div()
        .id(id)
        .track_focus(focus)
        .flex_none()
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(BACKGROUND))
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .cursor_pointer()
        .when(focus.is_focused(window), |control| {
            control.border_color(rgb(MUTED)).text_color(rgb(TEXT))
        })
        .hover(|control| control.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .active(|control| control.bg(rgb(PRESSED)))
        .on_click(cx.listener(move |shell, _, _, cx| {
            pane(shell).toggle(Instant::now());
            if id == "details-toggle" && shell.details.open && shell.changes.is_none() {
                shell.refresh_changes(cx);
            }
            cx.notify();
        }))
        .child(
            div()
                .id("label")
                .px_2()
                .py_1()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, _, window, cx| {
                        if shell.draft.read(cx).focus_handle(cx).is_focused(window) {
                            window.prevent_default();
                        }
                    }),
                )
                .child(label),
        )
}

fn pane_slot(width: f32, open_width: f32, content: Div, inset_left: bool) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .h_full()
        .overflow_hidden()
        .child(
            div()
                .w(px(open_width))
                .h_full()
                .when(inset_left, |pane| pane.pl_3())
                .child(content),
        )
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .filter(|name| !name.is_empty())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn list_control(id: impl Into<gpui::ElementId>, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(7.))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_size(px(13.))
        .child(div().flex_1().min_w_0().truncate().child(label))
}

struct Pane {
    open_width: f32,
    open: bool,
    initial_width: f32,
    started: Option<Instant>,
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

    fn toggle(&mut self, now: Instant) {
        self.initial_width = self.width(now).0;
        self.open = !self.open;
        self.started = Some(now);
    }

    fn width(&self, now: Instant) -> (f32, bool) {
        let target = if self.open { self.open_width } else { 0. };
        let Some(started) = self.started else {
            return (target, false);
        };
        let duration = if self.open { PANE_OPEN } else { PANE_CLOSE };
        let progress = now.duration_since(started).as_secs_f32() / duration.as_secs_f32();
        if progress >= 1. {
            return (target, false);
        }
        let eased = 1. - (1. - progress).powi(3);
        (
            self.initial_width + (target - self.initial_width) * eased,
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
