//! The full component set part of `chat.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

pub(crate) fn chip(t: &'static Theme, label: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .h(px(22.))
        .px(px(8.))
        .rounded(px(99.))
        .border_1()
        .border_color(c(t, ColorRole::BorderDefault))
        .text_size(px(11.5))
        .text_color(c(t, ColorRole::FgMuted))
        .child(label.into())
}

/// Beautiful UI thinking trace: a header summary and rows that move pending → active → done.
#[derive(IntoElement)]
pub struct TraceEl {
    model: Trace,
    elapsed: Option<(Duration, Duration)>,
    on_toggle: Option<OnIndex>,
    theme: &'static Theme,
}

impl TraceEl {
    /// From the model (rows as given).
    pub fn new(model: Trace) -> Self {
        Self {
            model,
            elapsed: None,
            on_toggle: None,
            theme: &Theme::DARK,
        }
    }
    /// Plays the rows back: one per `step`, `elapsed` after the start.
    pub fn playback(mut self, elapsed: Duration, step: Duration) -> Self {
        self.elapsed = Some((elapsed, step));
        self
    }
    on_index!(on_toggle, "The header was pressed.");
    themed!();
}

impl RenderOnce for TraceEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let rows = match self.elapsed {
            Some((e, s)) => self.model.playback(e, s),
            None => self.model.rows.clone(),
        };
        let summary = self.model.summary(&rows);
        let open = self.model.open;
        let f = self.on_toggle.clone();
        div()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .id("pui-trace-h")
                    .role(Role::Button)
                    .aria_expanded(open)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .child(div().text_color(c(t, ColorRole::FgMuted)).child(if open {
                        "⌄"
                    } else {
                        "›"
                    }))
                    .child(summary)
                    .when_some(f, |d, f| {
                        d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                    }),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pl(px(8.))
                        .border_l_1()
                        .border_color(c(t, ColorRole::BorderSubtle))
                        .children(rows.into_iter().map(|r| {
                            let (mark, role) = match r.status {
                                RowStatus::Done => ("✓", ColorRole::StatusSuccessFg),
                                RowStatus::Active => ("◌", ColorRole::FgDefault),
                                RowStatus::Failed => ("×", ColorRole::StatusDangerFg),
                                RowStatus::Pending => ("·", ColorRole::FgSubtle),
                            };
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(div().w(px(14.)).text_color(c(t, role)).child(mark))
                                .child(div().flex().flex_col().child(r.label).when_some(
                                    r.detail,
                                    |d, x| {
                                        d.child(
                                            div()
                                                .font_family("monospace")
                                                .text_size(px(11.5))
                                                .text_color(c(t, ColorRole::FgSubtle))
                                                .child(x),
                                        )
                                    },
                                ))
                        })),
                )
            })
    }
}

// ──────────────────────────────────────── Sources ──

/// Source cards with skeletons while searching, a favicon stack after `max`, and highlight.
#[derive(IntoElement)]
pub struct SourceCardsEl {
    model: SourceCards,
    now: ClockMs,
    duration_ms: Option<u64>,
    on_open: Option<OnIndex>,
    on_expand: Option<OnIndex>,
    on_retry: Option<OnIndex>,
    theme: &'static Theme,
}

impl SourceCardsEl {
    /// From the model at `now`.
    pub fn new(model: SourceCards, now: ClockMs) -> Self {
        Self {
            model,
            now,
            duration_ms: None,
            on_open: None,
            on_expand: None,
            on_retry: None,
            theme: &Theme::DARK,
        }
    }
    /// Search duration for the status line.
    pub fn duration_ms(mut self, d: u64) -> Self {
        self.duration_ms = Some(d);
        self
    }
    on_index!(
        on_open,
        "A card was pressed (0-based source); the host opens its URL."
    );
    on_index!(on_expand, "The stack was pressed.");
    on_index!(on_retry, "Retry was pressed after a failed search.");
    themed!();
}

impl RenderOnce for SourceCardsEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let hl = m.highlight_at(self.now);
        let status = m.status_line(self.duration_ms);
        let fo = self.on_open.clone();
        let fe = self.on_expand.clone();
        let fr = self.on_retry.clone();
        let card = |d: gpui::Stateful<gpui::Div>| {
            d.flex()
                .flex_col()
                .gap(px(4.))
                .w(px(168.))
                .h(px(76.))
                .p(px(10.))
                .rounded(px(10.))
                .border_1()
                .bg(c(t, ColorRole::SurfaceRaised))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(c(
                        t,
                        if m.status == SearchStatus::Error {
                            ColorRole::StatusDangerFg
                        } else {
                            ColorRole::FgMuted
                        },
                    ))
                    .child(status)
                    .when(m.status == SearchStatus::Error, |d| {
                        d.child(
                            div()
                                .id("pui-src-retry")
                                .role(Role::Button)
                                .underline()
                                .child("Retry")
                                .when_some(fr, |d, f| {
                                    d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id("pui-src")
                    .role(Role::List)
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(m.slots().into_iter().enumerate().map(|(k, s)| {
                        match s {
                            Slot::Card(i) => {
                                let src = &m.sources[i];
                                let on = hl == Some(i + 1);
                                let f = fo.clone();
                                card(div().id(("src", i)))
                                    .role(Role::ListItem)
                                    .aria_label(SharedString::from(src.card_label(i + 1)))
                                    .border_color(c(
                                        t,
                                        if on {
                                            ColorRole::FgDefault
                                        } else {
                                            ColorRole::BorderDefault
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(c(t, ColorRole::FgSubtle))
                                            .child(format!("{} · {}", i + 1, src.domain())),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_clamp(2)
                                            .child(src.title.clone()),
                                    )
                                    .when_some(f, |d, f| {
                                        d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                                    })
                                    .into_any_element()
                            }
                            Slot::Skeleton => card(div().id(("src-sk", k)))
                                .border_color(c(t, ColorRole::BorderSubtle))
                                .child(
                                    div()
                                        .h(px(8.))
                                        .w(px(60.))
                                        .rounded(px(4.))
                                        .bg(c(t, ColorRole::SurfaceSunken)),
                                )
                                .child(
                                    div()
                                        .h(px(10.))
                                        .w(px(130.))
                                        .rounded(px(4.))
                                        .bg(c(t, ColorRole::SurfaceSunken)),
                                )
                                .into_any_element(),
                            Slot::Stack(from) => {
                                let f = fe.clone();
                                let rest = m.sources.len() - from;
                                card(div().id("src-stack"))
                                    .role(Role::Button)
                                    .aria_label(SharedString::from(format!(
                                        "Show {rest} more sources"
                                    )))
                                    .border_color(c(t, ColorRole::BorderDefault))
                                    .justify_center()
                                    .child(div().flex().gap(px(2.)).children(
                                        m.sources[from..].iter().take(4).map(|s| {
                                            div()
                                                .size(px(18.))
                                                .rounded(px(9.))
                                                .bg(c(t, ColorRole::SurfaceSelected))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_size(px(9.))
                                                .child(
                                                    s.domain()
                                                        .chars()
                                                        .next()
                                                        .unwrap_or('·')
                                                        .to_uppercase()
                                                        .to_string(),
                                                )
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .text_color(c(t, ColorRole::FgMuted))
                                            .child(format!("+{rest} more")),
                                    )
                                    .when_some(f, |d, f| {
                                        d.cursor_pointer().on_click(move |_, w, cx| f(from, w, cx))
                                    })
                                    .into_any_element()
                            }
                        }
                    })),
            )
    }
}

/// Starter prompts: category tabs over a grid of cards and a Shuffle button.
#[derive(IntoElement)]
pub struct StartersEl {
    starters: Vec<Starter>,
    categories: Vec<String>,
    category: String,
    on_category: Option<OnText>,
    on_pick: Option<OnText>,
    on_shuffle: Option<OnIndex>,
    theme: &'static Theme,
}

impl StartersEl {
    /// The starters to show (from `starters_for`), category ids and the selected one.
    pub fn new(
        starters: Vec<Starter>,
        categories: Vec<String>,
        category: impl Into<String>,
    ) -> Self {
        Self {
            starters,
            categories,
            category: category.into(),
            on_category: None,
            on_pick: None,
            on_shuffle: None,
            theme: &Theme::DARK,
        }
    }
    on_text!(on_category, "A category tab was pressed.");
    on_text!(on_pick, "A card was pressed: its full prompt.");
    on_index!(on_shuffle, "Shuffle was pressed.");
    themed!();
}

impl RenderOnce for StartersEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let fc = self.on_category.clone();
        let fp = self.on_pick.clone();
        let fs = self.on_shuffle.clone();
        let cur = self.category;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .id("st-tabs")
                    .role(Role::TabList)
                    .children(self.categories.into_iter().enumerate().map(|(i, k)| {
                        let on = k == cur;
                        let f = fc.clone();
                        let ks = k.clone();
                        let mut label = k.clone();
                        if let Some(ch) = label.get_mut(0..1) {
                            ch.make_ascii_uppercase();
                        }
                        div()
                            .id(("st-cat", i))
                            .role(Role::Tab)
                            .px(px(10.))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded(px(99.))
                            .when(on, |d| d.bg(c(t, ColorRole::SurfaceSelected)))
                            .text_color(c(
                                t,
                                if on {
                                    ColorRole::FgDefault
                                } else {
                                    ColorRole::FgMuted
                                },
                            ))
                            .child(label)
                            .when_some(f, |d, f| {
                                d.cursor_pointer()
                                    .on_click(move |_, w, cx| f(ks.clone(), w, cx))
                            })
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("st-shuffle")
                            .role(Role::Button)
                            .px(px(10.))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(c(t, ColorRole::BorderDefault))
                            .child("↻ Shuffle")
                            .when_some(fs, |d, f| {
                                d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                            }),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(8.)).children(
                self.starters.into_iter().enumerate().map(|(i, s)| {
                    let f = fp.clone();
                    let p = s.prompt.clone();
                    div()
                        .id(("st", i))
                        .role(Role::Button)
                        .aria_label(SharedString::from(s.title.clone()))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .w(px(220.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderDefault))
                        .child(div().font_weight(FontWeight::MEDIUM).child(s.title))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(c(t, ColorRole::FgMuted))
                                .line_clamp(2)
                                .child(s.prompt),
                        )
                        .when_some(s.app, |d, a| d.child(chip(t, a)))
                        .when_some(f, |d, f| {
                            d.cursor_pointer()
                                .on_click(move |_, w, cx| f(p.clone(), w, cx))
                        })
                }),
            ))
    }
}

impl RenderOnce for AnswerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let cited = !self.claims.is_empty();
        let g = grounding(&self.claims);
        let fc = self.on_cite.clone();
        let ff = self.on_follow_up.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(14.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.question),
            )
            .when(!cited, |d| {
                d.child(blocks_el(t, parse(&self.answer), fc.clone()))
            })
            .when(cited, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(c(t, ColorRole::FgMuted))
                        .child(format!("Grounded {}%", (g * 100.0).round() as u32))
                        .child(
                            div()
                                .w(px(120.))
                                .h(px(4.))
                                .rounded(px(2.))
                                .bg(c(t, ColorRole::SurfaceSunken))
                                .child(
                                    div()
                                        .h_full()
                                        .w(px(120. * g))
                                        .rounded(px(2.))
                                        .bg(c(t, ColorRole::FgDefault)),
                                ),
                        ),
                )
                .children(self.claims.iter().enumerate().map(|(i, cl)| {
                    let role = match cl.provenance {
                        Provenance::Sourced(_) => ColorRole::FgMuted,
                        Provenance::Inferred => ColorRole::StatusInfoFg,
                        Provenance::Unverified => ColorRole::StatusWarningFg,
                    };
                    let cites = match &cl.provenance {
                        Provenance::Sourced(v) => v.clone(),
                        _ => vec![],
                    };
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .child(cl.text.clone())
                        .children(cites.into_iter().map(|n| {
                            let f = fc.clone();
                            div()
                                .id(("claim-cite", i * 100 + n))
                                .role(Role::Button)
                                .aria_label(SharedString::from(format!("Source {n}")))
                                .px(px(5.))
                                .rounded(px(5.))
                                .bg(c(t, ColorRole::SurfaceSelected))
                                .text_size(px(10.5))
                                .child(n.to_string())
                                .when_some(f, |d, f| {
                                    d.cursor_pointer().on_click(move |_, w, cx| f(n, w, cx))
                                })
                        }))
                        .child(chip(t, cl.provenance.label()).text_color(c(t, role)))
                }))
            })
            .when(!self.follow_ups.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .border_t_1()
                        .border_color(c(t, ColorRole::BorderSubtle))
                        .children(self.follow_ups.into_iter().enumerate().map(|(i, q)| {
                            let f = ff.clone();
                            let qs = q.to_string();
                            div()
                                .id(("follow", i))
                                .role(Role::Button)
                                .flex()
                                .justify_between()
                                .py(px(8.))
                                .border_b_1()
                                .border_color(c(t, ColorRole::BorderSubtle))
                                .child(q)
                                .child(div().text_color(c(t, ColorRole::FgSubtle)).child("+"))
                                .when_some(f, |d, f| {
                                    d.cursor_pointer()
                                        .on_click(move |_, w, cx| f(qs.clone(), w, cx))
                                })
                        })),
                )
            })
    }
}

/// AI answer (question, answer markdown, follow-ups) and the cited variant with claim provenance
/// and a grounding meter.
#[derive(IntoElement)]
pub struct AnswerEl {
    question: SharedString,
    answer: String,
    claims: Vec<Claim>,
    follow_ups: Vec<SharedString>,
    on_follow_up: Option<OnText>,
    on_cite: Option<OnIndex>,
    theme: &'static Theme,
}

impl AnswerEl {
    /// An answer.
    pub fn new(question: impl Into<SharedString>, answer: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            answer: answer.into(),
            claims: vec![],
            follow_ups: vec![],
            on_follow_up: None,
            on_cite: None,
            theme: &Theme::DARK,
        }
    }
    /// Cited variant: claims with provenance replace the prose.
    pub fn claims(mut self, c: Vec<Claim>) -> Self {
        self.claims = c;
        self
    }
    /// Follow-up questions.
    pub fn follow_ups(mut self, v: Vec<SharedString>) -> Self {
        self.follow_ups = v;
        self
    }
    on_text!(on_follow_up, "A follow-up was pressed.");
    on_index!(on_cite, "A citation was pressed (1-based).");
    themed!();
}
