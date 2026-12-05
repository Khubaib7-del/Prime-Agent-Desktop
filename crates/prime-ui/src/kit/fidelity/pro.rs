//! The full component set part of `fidelity.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

/// A round avatar: a portrait photo of a fictional person (`seed` picks one of six), or the
/// agent's orb for `None`.
pub(crate) fn avatar(seed: Option<u8>, size: f32) -> AnyElement {
    match seed {
        Some(s) => {
            let image = gpui::Image::from_bytes(
                gpui::ImageFormat::Webp,
                prime_ui_core::kit::fidelity::avatar_webp(s).to_vec(),
            );
            gpui::img(gpui::ImageSource::Image(std::sync::Arc::new(image)))
                .flex_none()
                .size(px(size))
                .rounded_full()
                .into_any_element()
        }
        None => div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(rgb(0x4C7DFF))
            .into_any_element(),
    }
}

/// One message of [`AgentCommentThreadEl`]: author, portrait seed (`None` = the agent's orb),
/// minutes ago, text, and the agent's status line with its details.
pub type ThreadMsg = (
    String,
    Option<u8>,
    u32,
    String,
    Option<(String, Vec<String>)>,
);

/// `comment-thread` (affectUI Comment Thread): portraits, greyed `/Edit` commands, the agent's
/// orb and its foldable "✓ Edit completed" line, and the reply field. Acts: `close`, `reply`;
/// the status line folds through [`Pick`] (message index).
#[derive(IntoElement)]
pub struct AgentCommentThreadEl {
    msgs: Vec<ThreadMsg>,
    unfolded: Vec<usize>,
    draft: SharedString,
    agent: SharedString,
    thinking: bool,
    act: Option<Act>,
    pick: Option<Pick>,
    theme: &'static Theme,
}

impl AgentCommentThreadEl {
    /// A thread.
    pub fn new(msgs: Vec<ThreadMsg>, agent: impl Into<SharedString>) -> Self {
        Self {
            msgs,
            unfolded: vec![],
            draft: SharedString::default(),
            agent: agent.into(),
            thinking: false,
            act: None,
            pick: None,
            theme: &Theme::DARK,
        }
    }
    /// Unfolded status lines, the reply draft and whether the agent is thinking.
    pub fn state(
        mut self,
        unfolded: Vec<usize>,
        draft: impl Into<SharedString>,
        thinking: bool,
    ) -> Self {
        self.unfolded = unfolded;
        self.draft = draft.into();
        self.thinking = thinking;
        self
    }
    /// Light or dark.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `close` and `reply`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
    /// Status line folds (message index).
    pub fn on_pick(mut self, p: Pick) -> Self {
        self.pick = Some(p);
        self
    }
}

impl RenderOnce for AgentCommentThreadEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = pal(self.theme);
        let n = self.msgs.len();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(14.))
            .rounded(px(15.))
            .bg(p.card);
        for (i, (who, seed, mins, text, status)) in self.msgs.into_iter().enumerate() {
            let mut m = div().flex().flex_col().gap(px(7.)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(avatar(seed, 24.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(who))
                    .child(div().flex_1())
                    .child(div().text_size(px(13.)).text_color(p.ph).child(ago(mins))),
            );
            if !text.is_empty() {
                let (cmd, rest) = split_command(&text);
                m = m.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .when_some(cmd.map(str::to_string), |d, c| {
                            d.child(div().text_color(p.ph).child(c))
                        })
                        .child(rest.to_string()),
                );
            }
            if let Some((st, det)) = status {
                let open = self.unfolded.contains(&i);
                let pk = self.pick.clone();
                m = m.child(
                    div()
                        .id(SharedString::from(format!("ct-st{i}")))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(16.))
                                .rounded_full()
                                .bg(p.ok)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(gpui::white())
                                .text_size(px(10.))
                                .child("✓"),
                        )
                        .child(st)
                        .child(
                            div()
                                .text_color(p.label)
                                .child(if open { "⌃" } else { "⌄" }),
                        )
                        .on_click(move |_, w, cx| {
                            if let Some(f) = &pk {
                                f(i, w, cx)
                            }
                        }),
                );
                if open {
                    m = m.child(
                        div().flex().flex_col().pl(px(20.)).children(
                            det.into_iter().map(|d| {
                                div().text_color(p.label).py(px(3.)).child(format!("└ {d}"))
                            }),
                        ),
                    );
                }
            }
            body = body.child(m);
        }
        if self.thinking {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(avatar(None, 24.))
                    .child(div().text_color(p.ph).child("Thinking…")),
            );
        }
        let a = self.act.clone();
        let has = !self.draft.is_empty();
        div()
            .w(px(420.))
            .flex()
            .flex_col()
            .p(px(4.))
            .rounded(px(18.))
            .border_1()
            .border_color(p.line)
            .bg(p.outer)
            .text_color(p.fg)
            .text_size(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(40.))
                    .px(px(12.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Comment"))
                    .child(div().text_color(p.ph).text_size(px(13.)).child(format!(
                        "{n} {}",
                        if n == 1 { "message" } else { "messages" }
                    )))
                    .child(div().flex_1())
                    .child(ibtn("close", "✕", p, a.clone())),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(50.))
                    .px(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(if has { p.fg } else { p.ph })
                            .child(if has {
                                self.draft.clone()
                            } else {
                                format!("Reply, or ask @{}…", self.agent).into()
                            }),
                    )
                    .child(
                        div()
                            .id("reply")
                            .size(px(30.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if has { p.send } else { p.off })
                            .text_color(if has { p.send_fg } else { p.off_fg })
                            .child("↑")
                            .when_some(a.filter(|_| has), |d, f| {
                                d.cursor_pointer()
                                    .on_click(move |_, w, cx| f("reply", w, cx))
                            }),
                    ),
            )
    }
}

/// `comments-panel` (affectUI Comments Panel): All / Questions / Edits tabs with the open-edit
/// count, sort, Resolve toggles, runnable `/edit` comments (Run edit → Running… → Edit applied +
/// Undo) and the composer. Acts: `tab:all|questions|edits`, `sort`, `add`, `close`; per-comment
/// picks arrive through [`Pick`] as `id * 10 + 1` (resolve), `+ 2` (run edit), `+ 3` (undo).
#[derive(IntoElement)]
pub struct CommentsPanelEl {
    comments: Vec<PanelComment>,
    filter: PanelFilter,
    oldest_first: bool,
    draft: SharedString,
    act: Option<Act>,
    pick: Option<Pick>,
    theme: &'static Theme,
}

impl CommentsPanelEl {
    /// A panel over the comments (their `run` field carries Running / Applied).
    pub fn new(comments: Vec<PanelComment>) -> Self {
        Self {
            comments,
            filter: PanelFilter::All,
            oldest_first: false,
            draft: SharedString::default(),
            act: None,
            pick: None,
            theme: &Theme::DARK,
        }
    }
    /// Tab, order and the composer draft.
    pub fn state(
        mut self,
        filter: PanelFilter,
        oldest_first: bool,
        draft: impl Into<SharedString>,
    ) -> Self {
        self.filter = filter;
        self.oldest_first = oldest_first;
        self.draft = draft.into();
        self
    }
    /// Light or dark.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// Tab, sort, add and close acts.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
    /// Per-comment picks.
    pub fn on_pick(mut self, p: Pick) -> Self {
        self.pick = Some(p);
        self
    }
}

impl RenderOnce for CommentsPanelEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = pal(self.theme);
        let view = panel_view(&self.comments, self.filter, self.oldest_first);
        let edits = open_edits(&self.comments);
        let a = self.act.clone();
        let tab = |f: PanelFilter, id: &'static str, l: &'static str| {
            let on = self.filter == f;
            let a = a.clone();
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(28.))
                .px(px(10.))
                .rounded(px(8.))
                .text_size(px(13.))
                .text_color(if on { p.fg } else { p.ph })
                .when(on, |d| d.bg(p.off))
                .cursor_pointer()
                .child(l)
                .when(f == PanelFilter::Edits && edits > 0, |d| {
                    d.child(
                        div()
                            .px(px(5.))
                            .rounded_full()
                            .bg(p.fg)
                            .text_color(p.card)
                            .text_size(px(10.5))
                            .child(edits.to_string()),
                    )
                })
                .when_some(a, move |d, f| d.on_click(move |_, w, cx| f(id, w, cx)))
        };
        // The list scrolls inside a 330 px cap (header, tabs and composer stay put).
        let mut list = div()
            .id("cp-list")
            .flex()
            .flex_col()
            .max_h(px(330.))
            .overflow_y_scroll();
        for i in view {
            let cm = &self.comments[i];
            let (cmd, rest) = split_command(&cm.text);
            let id = cm.id as usize;
            let pk = self.pick.clone();
            let send = move |k: usize| {
                let pk = pk.clone();
                move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| {
                    if let Some(f) = &pk {
                        f(id * 10 + k, w, cx)
                    }
                }
            };
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .py(px(12.))
                .pl(px(16.))
                .pr(px(12.))
                .border_b_1()
                .border_color(p.line)
                .when(cm.resolved, |d| d.opacity(0.5))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(avatar(Some(cm.avatar), 24.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(cm.author.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.ph)
                                .child(ago(cm.minutes)),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .id(SharedString::from(format!("cp-r{id}")))
                                .size(px(26.))
                                .rounded(px(7.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(if cm.resolved { p.ok } else { p.label })
                                .cursor_pointer()
                                .child("◯")
                                .on_click(send(1)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .when(cm.resolved, |d| d.line_through())
                        .when_some(cmd.map(str::to_string), |d, c| {
                            d.child(div().text_color(p.ph).child(c))
                        })
                        .child(rest.to_string()),
                );
            if is_edit(&cm.text) && !cm.resolved {
                row = row.child(match cm.run {
                    EditRun::Running => div()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .text_color(p.label)
                        .child("Running…")
                        .into_any_element(),
                    EditRun::Applied => div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .px(px(9.))
                                .rounded_full()
                                .bg(gpui::Hsla { a: 0.15, ..p.ok })
                                .text_color(p.ok)
                                .child("✓ Edit applied"),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("cp-u{id}")))
                                .text_color(p.label)
                                .cursor_pointer()
                                .child("Undo")
                                .on_click(send(3)),
                        )
                        .into_any_element(),
                    EditRun::Idle => div()
                        .id(SharedString::from(format!("cp-e{id}")))
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.line)
                        .cursor_pointer()
                        .child("▶ Run edit")
                        .on_click(send(2))
                        .into_any_element(),
                });
            }
            list = list.child(row);
        }
        let has = !self.draft.is_empty();
        div()
            .w(px(400.))
            .flex()
            .flex_col()
            .rounded(px(18.))
            .border_1()
            .border_color(p.line)
            .bg(p.card)
            .text_color(p.fg)
            .text_size(px(13.5))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(44.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Comments"))
                    .child(div().flex_1())
                    .child(ibtn("close", "✕", p, a.clone())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .pb(px(8.))
                    .pl(px(12.))
                    .pr(px(10.))
                    .border_b_1()
                    .border_color(p.line)
                    .child(tab(PanelFilter::All, "tab:all", "All"))
                    .child(tab(PanelFilter::Questions, "tab:questions", "Questions"))
                    .child(tab(PanelFilter::Edits, "tab:edits", "Edits"))
                    .child(div().flex_1())
                    .child(ibtn("sort", "☰", p, a.clone())),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(10.))
                    .pl(px(14.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(if has { p.fg } else { p.ph })
                            .child(if has {
                                self.draft.clone()
                            } else {
                                "Add a comment or /edit…".into()
                            }),
                    )
                    .child(
                        div()
                            .id("add")
                            .size(px(28.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if has { p.send } else { p.off })
                            .text_color(if has { p.send_fg } else { p.off_fg })
                            .child("↑")
                            .when_some(a.filter(|_| has), |d, f| {
                                d.cursor_pointer().on_click(move |_, w, cx| f("add", w, cx))
                            }),
                    ),
            )
    }
}
