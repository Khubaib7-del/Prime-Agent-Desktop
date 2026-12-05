//! The full component set part of `review.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

/// `change-summary`: "4 files changed +58 −21" with a block bar and a row per file.
#[derive(IntoElement)]
pub struct ChangeSummaryEl {
    files: Vec<FileDiff>,
    open: bool,
    act: Option<Act>,
    theme: &'static Theme,
}

impl ChangeSummaryEl {
    /// Over a change set.
    pub fn new(files: Vec<FileDiff>) -> Self {
        Self {
            files,
            open: true,
            act: None,
            theme: &Theme::DARK,
        }
    }
    /// Rows shown.
    pub fn open(mut self, on: bool) -> Self {
        self.open = on;
        self
    }
    /// Reports `toggle`.
    pub fn on_act(mut self, f: Act) -> Self {
        self.act = Some(f);
        self
    }
}

pub(crate) fn blocks(t: &'static Theme, a: usize, r: usize) -> gpui::Div {
    let (ba, br, bn) = stat_blocks(a, r, 5);
    let sq = |col: Hsla| div().size(px(8.)).rounded(px(2.)).bg(col);
    let mut row = div().flex().gap(px(2.));
    for _ in 0..ba {
        row = row.child(sq(c(t, ColorRole::DiffAddStripe)));
    }
    for _ in 0..br {
        row = row.child(sq(c(t, ColorRole::DiffDelStripe)));
    }
    for _ in 0..bn {
        row = row.child(sq(c(t, ColorRole::BorderDefault)));
    }
    row
}

impl RenderOnce for ChangeSummaryEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let (n, a, r) = change_totals(&self.files);
        let act = self.act.clone();
        let mut root = card(t).max_w(px(560.)).child(
            div()
                .id("chs-head")
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(files_changed(n)),
                )
                .child(stat(t, a, r))
                .child(blocks(t, a, r))
                .when_some(act, |d, f| d.on_click(move |_, w, cx| f("toggle", w, cx))),
        );
        if self.open {
            for f in &self.files {
                root = root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(26.))
                        .child(status_badge(t, f))
                        .child(mono().flex_1().child(f.path.clone()))
                        .child(muted(t, stat_label(f.added, f.removed)))
                        .child(blocks(t, f.added, f.removed)),
                );
            }
        }
        root
    }
}

/// `diff-table`: keyed rows added, removed and changed, with before → after.
#[derive(IntoElement)]
pub struct DiffTableEl {
    rows: Vec<RowChange>,
    changed_only: bool,
    theme: &'static Theme,
}

impl DiffTableEl {
    /// Over rows from `table_diff`.
    pub fn new(rows: Vec<RowChange>) -> Self {
        Self {
            rows,
            changed_only: true,
            theme: &Theme::DARK,
        }
    }
    /// Hide unchanged rows.
    pub fn changed_only(mut self, on: bool) -> Self {
        self.changed_only = on;
        self
    }
}

impl RenderOnce for DiffTableEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let mut root = card(t)
            .p(px(0.))
            .gap(px(0.))
            .max_w(px(680.))
            .overflow_hidden();
        for r in self
            .rows
            .iter()
            .filter(|r| !self.changed_only || r.kind != RowKind::Same)
        {
            let bg = match r.kind {
                RowKind::Added => Some(c(t, ColorRole::DiffAddBg)),
                RowKind::Removed => Some(c(t, ColorRole::DiffDelBg)),
                _ => None,
            };
            root = root.child(
                mono()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .h(px(30.))
                    .border_b_1()
                    .border_color(c(t, ColorRole::BorderSubtle))
                    .when_some(bg, |d, b| d.bg(b))
                    .child(
                        div()
                            .w(px(14.))
                            .text_color(c(t, ColorRole::FgMuted))
                            .child(r.kind.sign()),
                    )
                    .child(
                        div()
                            .w(px(140.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(r.key.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(c(t, ColorRole::DiffDelFg))
                            .when(r.kind == RowKind::Removed, |d| d.line_through())
                            .child(r.before.clone().unwrap_or_else(|| "—".into())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(c(t, ColorRole::DiffAddFg))
                            .child(r.after.clone().unwrap_or_else(|| "—".into())),
                    ),
            );
        }
        root
    }
}

/// `ai-inline-edit`: a paragraph with a rewrite shown as accepted / rejected / pending changes.
#[derive(IntoElement)]
pub struct AiInlineEditEl {
    title: SharedString,
    before: String,
    after: String,
    decisions: BTreeMap<usize, bool>,
    act: Option<Act>,
    theme: &'static Theme,
}

impl AiInlineEditEl {
    /// A selection and its rewrite.
    pub fn new(
        title: impl Into<SharedString>,
        before: impl Into<String>,
        after: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            before: before.into(),
            after: after.into(),
            decisions: BTreeMap::new(),
            act: None,
            theme: &Theme::DARK,
        }
    }
    /// Decisions by change id.
    pub fn decisions(mut self, d: BTreeMap<usize, bool>) -> Self {
        self.decisions = d;
        self
    }
    /// Reports `accept-all`, `reject-all`.
    pub fn on_act(mut self, f: Act) -> Self {
        self.act = Some(f);
        self
    }
}

impl RenderOnce for AiInlineEditEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let ch = rewrite_chunks(&self.before, &self.after);
        let n = ch
            .iter()
            .filter(|c| matches!(c, Chunk::Change { .. }))
            .count();
        let (a1, a2) = (self.act.clone(), self.act.clone());
        card(t)
            .max_w(px(680.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .child(chunks_row(t, &ch, &self.decisions))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(6.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c(t, ColorRole::BorderDefault))
                    .bg(c(t, ColorRole::SurfaceOverlay))
                    .child(muted(t, format!("{n} changes")))
                    .child(div().flex_1())
                    .child(button(
                        t,
                        "ie-rej",
                        "Reject all",
                        Weight::Quiet,
                        "reject-all",
                        a1,
                    ))
                    .child(button(
                        t,
                        "ie-acc",
                        "Accept all",
                        Weight::Primary,
                        "accept-all",
                        a2,
                    )),
            )
    }
}

/// `image-compare`: two elements under a divider at `position` percent.
#[derive(IntoElement)]
pub struct ImageCompareEl {
    before: AnyElement,
    after: AnyElement,
    position: f32,
    width: f32,
    height: f32,
    theme: &'static Theme,
}

impl ImageCompareEl {
    /// Before and after, `width` × `height` px.
    pub fn new(before: impl IntoElement, after: impl IntoElement, width: f32, height: f32) -> Self {
        Self {
            before: before.into_any_element(),
            after: after.into_any_element(),
            position: 50.,
            width,
            height,
            theme: &Theme::DARK,
        }
    }
    /// Divider position, percent.
    pub fn position(mut self, p: f32) -> Self {
        self.position = p.clamp(0., 100.);
        self
    }
}

impl RenderOnce for ImageCompareEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let p = self.position / 100.;
        div()
            .relative()
            .w(px(self.width))
            .h(px(self.height))
            .rounded(px(12.))
            .overflow_hidden()
            .bg(c(t, ColorRole::SurfaceSunken))
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .size_full()
                    .child(self.after),
            )
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .h_full()
                    .w(relative(p))
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(self.width))
                            .h(px(self.height))
                            .child(self.before),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(relative(p))
                    .h_full()
                    .w(px(2.))
                    .bg(gpui::white()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(self.height / 2. - 14.))
                    .left(px(self.width * p - 14.))
                    .size(px(28.))
                    .rounded_full()
                    .bg(gpui::white()),
            )
    }
}

/// `comment-thread`: a thread with replies, reactions and a resolved state.
#[derive(IntoElement)]
pub struct CommentThreadEl {
    thread: Thread,
    title: SharedString,
    act: Option<Act>,
    theme: &'static Theme,
}

impl CommentThreadEl {
    /// A thread.
    pub fn new(thread: Thread) -> Self {
        Self {
            thread,
            title: "Comments".into(),
            act: None,
            theme: &Theme::DARK,
        }
    }
    /// Header title.
    pub fn title(mut self, s: impl Into<SharedString>) -> Self {
        self.title = s.into();
        self
    }
    /// Reports `resolve`.
    pub fn on_act(mut self, f: Act) -> Self {
        self.act = Some(f);
        self
    }
}

pub(crate) fn comment_el(
    t: &'static Theme,
    cm: &Comment,
    people: &[prime_ui_core::kit::diff::Person],
    depth: usize,
) -> gpui::Div {
    let mut body = div().flex().flex_wrap().text_size(px(13.5));
    for (s, m) in mention_spans(&cm.body, people) {
        body = body.child(
            div()
                .when(m, |d| {
                    d.font_weight(FontWeight::SEMIBOLD)
                        .bg(c(t, ColorRole::SurfaceSelected))
                        .rounded(px(4.))
                })
                .child(s.replace(' ', "\u{a0}")),
        );
    }
    let mut reacts = div().flex().gap(px(4.));
    for (e, users) in &cm.reactions {
        reacts = reacts.child(tag(t, format!("{e} {}", users.len()), None));
    }
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .when(depth > 0, |d| {
            d.ml(px(30.))
                .pl(px(12.))
                .border_l_1()
                .border_color(c(t, ColorRole::BorderSubtle))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .size(px(22.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(9.5))
                        .bg(if cm.author.agent {
                            c(t, ColorRole::FgDefault)
                        } else {
                            c(t, ColorRole::SurfaceSunken)
                        })
                        .text_color(if cm.author.agent {
                            c(t, ColorRole::BgBase)
                        } else {
                            c(t, ColorRole::FgDefault)
                        })
                        .child(cm.author.initials()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if cm.deleted {
                            "Deleted comment".to_string()
                        } else {
                            cm.author.name.clone()
                        }),
                )
                .child(muted(t, cm.at.clone())),
        )
        .when(!cm.deleted, |d| d.child(body).child(reacts));
    for r in &cm.replies {
        col = col.child(comment_el(t, r, people, depth + 1));
    }
    col
}

impl RenderOnce for CommentThreadEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let people = self.thread.people();
        let n = self.thread.count();
        let act = self.act.clone();
        let mut root = card(t).max_w(px(560.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.title.clone()),
                )
                .child(muted(t, format!("{n} comments")))
                .child(div().flex_1())
                .child(button(
                    t,
                    "cmt-res",
                    if self.thread.resolved {
                        "Reopen"
                    } else {
                        "Resolve"
                    },
                    Weight::Plain,
                    "resolve",
                    act,
                )),
        );
        if self.thread.resolved {
            root = root.child(tag(
                t,
                format!("Resolved · {n} comments"),
                Some(ColorRole::FgMuted),
            ));
        } else {
            for cm in &self.thread.comments {
                root = root.child(comment_el(t, cm, &people, 0));
            }
        }
        root
    }
}

/// `review-center`: the queue on the left, the current item with Approve / Edit / Reject / Skip.
#[derive(IntoElement)]
pub struct ReviewCenterEl {
    center: Center,
    now: ClockMs,
    sla: u64,
    on_item: Option<IdAct>,
    act: Option<Act>,
    theme: &'static Theme,
}

impl ReviewCenterEl {
    /// Over a queue model.
    pub fn new(center: Center, now: ClockMs) -> Self {
        Self {
            center,
            now,
            sla: 1_800_000,
            on_item: None,
            act: None,
            theme: &Theme::DARK,
        }
    }
    /// Service level, ms.
    pub fn sla(mut self, ms: u64) -> Self {
        self.sla = ms;
        self
    }
    /// Reports `(item id, "select")`.
    pub fn on_item(mut self, f: IdAct) -> Self {
        self.on_item = Some(f);
        self
    }
    /// Reports `approve`, `edit`, `reject`, `skip`, `undo`.
    pub fn on_act(mut self, f: Act) -> Self {
        self.act = Some(f);
        self
    }
}

impl RenderOnce for ReviewCenterEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let cv = &self.center;
        let (done, total) = cv.progress();
        let mut queue = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .w(px(250.))
            .p(px(6.))
            .bg(c(t, ColorRole::SurfaceSunken));
        for it in cv.queue() {
            let on = cv.current.as_deref() == Some(it.id.as_str());
            let tone = match cv.sla(it, self.now, self.sla) {
                Sla::Ok => ColorRole::FgMuted,
                Sla::Warn => ColorRole::StatusWarningFg,
                Sla::Late => ColorRole::StatusDangerFg,
            };
            let cb = self.on_item.clone();
            let id = it.id.clone();
            queue = queue.child(
                div()
                    .id(SharedString::from(format!("q-{}", it.id)))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(c(t, ColorRole::SurfaceRaised)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(it.title.clone()),
                            )
                            .child(muted(t, it.kind.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(c(t, tone))
                            .child(waited_label(it.created, self.now)),
                    )
                    .when_some(cb, move |d, f| {
                        d.on_click(move |_, w, cx| f(id.clone(), "select", w, cx))
                    }),
            );
        }
        let mut item = div().flex().flex_col().gap(px(10.)).flex_1().p(px(16.));
        if let Some(it) = cv.current_item() {
            let risk_role = match it.risk {
                prime_ui_core::kit::diff::Risk::High => ColorRole::StatusDangerFg,
                prime_ui_core::kit::diff::Risk::Medium => ColorRole::StatusWarningFg,
                prime_ui_core::kit::diff::Risk::Low => ColorRole::FgMuted,
            };
            item = item
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(it.agent.clone()),
                        )
                        .child(tag(t, it.risk.label(), Some(risk_role)))
                        .child(muted(
                            t,
                            format!("{}% sure", (it.confidence * 100.).round()),
                        )),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(it.title.clone()),
                )
                .when_some(it.reasoning.clone(), |d, r| d.child(muted(t, r)));
            for (l, v) in &it.fields {
                item = item.child(
                    div()
                        .flex()
                        .gap(px(14.))
                        .child(
                            div()
                                .w(px(80.))
                                .text_color(c(t, ColorRole::FgMuted))
                                .child(l.clone()),
                        )
                        .child(prime_ui_core::kit::diff::spans_text(v)),
                );
            }
            if !it.body.is_empty() {
                item = item.child(
                    div()
                        .p(px(10.))
                        .rounded(px(9.))
                        .bg(c(t, ColorRole::SurfaceBase))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderSubtle))
                        .child(prime_ui_core::kit::diff::spans_text(&it.body)),
                );
            }
            let mut acts = div().flex().gap(px(6.));
            for (id, label, w) in [
                ("approve", "Approve  A", Weight::Primary),
                ("edit", "Edit  E", Weight::Plain),
                ("reject", "Reject  R", Weight::Danger),
                ("skip", "Skip  S", Weight::Quiet),
            ] {
                acts = acts.child(button(t, id, label, w, id, self.act.clone()));
            }
            item = item.child(acts);
        } else {
            item = item.child(muted(t, "All caught up"));
        }
        card(t)
            .p(px(0.))
            .gap(px(0.))
            .overflow_hidden()
            .w(px(900.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .h(px(44.))
                    .border_b_1()
                    .border_color(c(t, ColorRole::BorderSubtle))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Review center"),
                    )
                    .child(muted(t, format!("{done} of {total} reviewed"))),
            )
            .child(div().flex().h(px(460.)).child(queue).child(item))
    }
}

/// `review-card`: an agent's code review with a verdict and findings.
#[derive(IntoElement)]
pub struct ReviewCardEl {
    findings: Vec<Finding>,
    reviewer: SharedString,
    on_finding: Option<IdAct>,
    theme: &'static Theme,
}

impl ReviewCardEl {
    /// Over findings.
    pub fn new(findings: Vec<Finding>) -> Self {
        Self {
            findings,
            reviewer: "Review agent".into(),
            on_finding: None,
            theme: &Theme::DARK,
        }
    }
    /// Reports `(finding id, "apply" | "dismiss" | "reopen")`.
    pub fn on_finding(mut self, f: IdAct) -> Self {
        self.on_finding = Some(f);
        self
    }
}

impl RenderOnce for ReviewCardEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let v = review_verdict(&self.findings);
        let vrole = match v.id() {
            "approve" => ColorRole::StatusSuccessFg,
            "comment" => ColorRole::StatusWarningFg,
            _ => ColorRole::StatusDangerFg,
        };
        let mut counts = div().flex().gap(px(6.));
        for (s, n) in severity_counts(&self.findings) {
            counts = counts.child(tag(t, format!("{n} {}", s.label()), None));
        }
        let mut root = card(t)
            .max_w(px(600.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.reviewer.clone()),
                    )
                    .child(div().flex_1())
                    .child(tag(t, v.label(), Some(vrole))),
            )
            .child(counts);
        for f in &self.findings {
            let cb = self.on_finding.clone();
            let id = f.id.clone();
            let action: &'static str = if f.state == FindingState::Open {
                if f.fix.is_some() { "apply" } else { "dismiss" }
            } else {
                "reopen"
            };
            let label = match action {
                "apply" => "Apply fix",
                "dismiss" => "Dismiss",
                _ => "Reopen",
            };
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(c(t, ColorRole::BorderSubtle))
                    .when(f.state != FindingState::Open, |d| d.opacity(0.65))
                    .child(tag(t, f.severity.label(), None))
                    .child(div().flex_1().text_size(px(13.)).child(f.title.clone()))
                    .child(
                        mono()
                            .text_color(c(t, ColorRole::FgMuted))
                            .child(format!("{}:{}", f.file, f.line)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("f-{}", f.id)))
                            .text_size(px(12.))
                            .text_color(c(t, ColorRole::FgMuted))
                            .cursor_pointer()
                            .child(label)
                            .when_some(cb, move |d, g| {
                                d.on_click(move |_, w, cx| g(id.clone(), action, w, cx))
                            }),
                    ),
            );
        }
        root
    }
}
