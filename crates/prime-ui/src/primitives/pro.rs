//! The full component set part of `primitives.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

/// `icon-button`: ghost / secondary / primary, a toggle state and a dot / count badge.
#[derive(IntoElement)]
pub struct IconButtonEl {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    variant: ButtonVariant,
    size: f32,
    pressed: Option<bool>,
    badge: Option<u64>,
    on_click: Option<Click>,
    theme: &'static Theme,
}

impl IconButtonEl {
    /// An icon button (`label` is its accessible name and tooltip text).
    pub fn new(id: impl Into<ElementId>, icon: &str, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: glyph(icon),
            label: label.into(),
            variant: ButtonVariant::Ghost,
            size: 32.0,
            pressed: None,
            badge: None,
            on_click: None,
            theme: &Theme::DARK,
        }
    }
    /// Variant (ghost, secondary, primary).
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }
    /// Size px (16–40).
    pub fn size(mut self, s: f32) -> Self {
        self.size = s;
        self
    }
    /// Toggle state.
    pub fn pressed(mut self, p: bool) -> Self {
        self.pressed = Some(p);
        self
    }
    /// Badge: 0 = dot.
    pub fn badge(mut self, n: u64) -> Self {
        self.badge = Some(n);
        self
    }
    /// Click listener.
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for IconButtonEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let (bg, fg, border) = variant_colors(t, self.variant);
        let on = self.pressed.unwrap_or(false);
        let bg = if on {
            c(t, ColorRole::SurfaceSelected)
        } else {
            bg
        };
        let fg = if self.variant == ButtonVariant::Ghost && !on {
            c(t, ColorRole::FgMuted)
        } else {
            fg
        };
        let f = self.on_click.clone();
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .relative()
            .size(px(self.size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(self.size * 0.25))
            .bg(bg)
            .text_color(fg)
            .text_size(px((self.size * 0.5).max(10.0)))
            .cursor_pointer()
            .hover(|s| s.bg(c(t, ColorRole::SurfaceHover)))
            .when_some(border, |d, b| d.border_1().border_color(b))
            .child(self.icon)
            .when_some(self.badge, |d, n| {
                let dot = n == 0;
                d.child(
                    div()
                        .absolute()
                        .top(px(if dot { 3. } else { -3. }))
                        .right(px(if dot { 3. } else { -3. }))
                        .h(px(if dot { 7. } else { 14. }))
                        .min_w(px(if dot { 7. } else { 14. }))
                        .px(px(if dot { 0. } else { 3. }))
                        .rounded_full()
                        .bg(if dot {
                            c(t, ColorRole::StatusInfoFg)
                        } else {
                            c(t, ColorRole::FgDefault)
                        })
                        .text_color(c(t, ColorRole::BgBase))
                        .text_size(px(9.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(!dot, |d| d.child(n.to_string())),
                )
            })
            .when_some(f, |d, f| d.on_click(move |e, w, cx| f(e, w, cx)))
    }
}

/// `action-button`: pending / success / error with retry back-off, from the core model.
#[derive(IntoElement)]
pub struct ActionButtonEl {
    model: ActionButton,
    now: ClockMs,
    theme: &'static Theme,
}

impl ActionButtonEl {
    /// From the model at `now`.
    pub fn new(model: ActionButton, now: ClockMs) -> Self {
        Self {
            model,
            now,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for ActionButtonEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let phase = self.model.phase(self.now);
        let (fg, lead) = match &phase {
            ActionPhase::Idle => (c(t, ColorRole::FgDefault), Some("↑")),
            ActionPhase::Pending => (c(t, ColorRole::FgMuted), None),
            ActionPhase::Success => (c(t, ColorRole::StatusSuccessFg), Some("✓")),
            ActionPhase::Error { .. } => (c(t, ColorRole::StatusDangerFg), Some("↻")),
        };
        let widest = self.model.widest().chars().count() as f32;
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .bg(c(t, ColorRole::SurfaceRaised))
            .text_color(fg)
            .text_size(px(13.))
            .when(phase == ActionPhase::Pending, |d| {
                d.child(
                    SpinnerEl::new(Spinner {
                        size: 13.0,
                        ..Default::default()
                    })
                    .now(self.now)
                    .color(fg),
                )
            })
            .when_some(lead, |d, g| d.child(g))
            // Reserve the widest label so the width never jumps.
            .child(
                div()
                    .min_w(px(widest * 7.0))
                    .child(self.model.text(self.now)),
            )
    }
}

/// `split-button`: main half + menu half; the menu renders below when open.
#[derive(IntoElement)]
pub struct SplitButtonEl {
    model: SplitButton,
    open: bool,
    primary: bool,
    theme: &'static Theme,
}

impl SplitButtonEl {
    /// From the model.
    pub fn new(model: SplitButton, open: bool) -> Self {
        Self {
            model,
            open,
            primary: true,
            theme: &Theme::DARK,
        }
    }
    /// Secondary look.
    pub fn secondary(mut self) -> Self {
        self.primary = false;
        self
    }
}

impl RenderOnce for SplitButtonEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let (bg, fg, border) = variant_colors(
            t,
            if self.primary {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            },
        );
        let (_, main) = self.model.main();
        let menu: Vec<String> = self
            .model
            .menu()
            .iter()
            .map(|(_, l)| l.to_string())
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .h(px(32.))
                    .rounded(px(8.))
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(13.))
                    .when_some(border, |d, b| d.border_1().border_color(b))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px(px(12.))
                            .child(main.to_string()),
                    )
                    .child(div().w(px(1.)).h_full().bg(alpha(fg, 0.25)))
                    .child(div().flex().items_center().px(px(8.)).child("⌄")),
            )
            .when(self.open, |d| {
                d.child(menu_rows(
                    t,
                    menu.into_iter().map(|l| (l, false, false)).collect(),
                    None,
                ))
            })
    }
}

pub(crate) fn menu_rows(
    t: &'static Theme,
    rows: Vec<(String, bool, bool)>,
    hl: Option<usize>,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .p(px(4.))
        .min_w(px(200.))
        .rounded(px(10.))
        .bg(c(t, ColorRole::SurfaceOverlay))
        .border_1()
        .border_color(c(t, ColorRole::BorderDefault))
        .shadow_lg()
        .text_size(px(13.))
        .children(
            rows.into_iter()
                .enumerate()
                .map(move |(i, (l, danger, disabled))| {
                    let on = hl == Some(i);
                    div()
                        .h(px(32.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .text_color(if danger {
                            c(t, ColorRole::StatusDangerFg)
                        } else if disabled {
                            c(t, ColorRole::FgDisabled)
                        } else {
                            c(t, ColorRole::FgDefault)
                        })
                        .when(on, |d| {
                            d.bg(if danger {
                                c(t, ColorRole::StatusDangerBg)
                            } else {
                                c(t, ColorRole::SurfaceHover)
                            })
                        })
                        .child(l)
                }),
        )
}

/// `expanding-button-group`: the open item shows its label (or its done label).
#[derive(IntoElement)]
pub struct ExpandingGroupEl {
    model: ExpandingGroup,
    now: ClockMs,
    theme: &'static Theme,
}

impl ExpandingGroupEl {
    /// From the model at `now`.
    pub fn new(model: ExpandingGroup, now: ClockMs) -> Self {
        Self {
            model,
            now,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for ExpandingGroupEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = &self.model;
        div()
            .flex()
            .gap(px(4.))
            .p(px(3.))
            .rounded_full()
            .bg(c(t, ColorRole::SurfaceSunken))
            .border_1()
            .border_color(c(t, ColorRole::BorderSubtle))
            .text_size(px(13.))
            .children(m.items.iter().enumerate().map(|(i, (_, label, done))| {
                let open = m.shows_label(i, self.now);
                let is_done = m.done(i, self.now);
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(9.))
                    .rounded_full()
                    .text_color(if is_done {
                        c(t, ColorRole::StatusSuccessFg)
                    } else if open {
                        c(t, ColorRole::FgDefault)
                    } else {
                        c(t, ColorRole::FgMuted)
                    })
                    .when(open, |d| d.bg(c(t, ColorRole::SurfaceRaised)))
                    .child(if is_done { "✓" } else { "•" })
                    .when(open, |d| {
                        d.child(div().min_w(px(m.slot(i) as f32 * 7.0)).child(if is_done {
                            done.clone()
                        } else {
                            label.clone()
                        }))
                    })
            }))
    }
}

/// `value-pill` (Beautiful UI): tone or a delta arrow.
#[derive(IntoElement)]
pub struct ValuePillEl {
    value: SharedString,
    tone: Tone,
    delta: Option<Delta>,
    theme: &'static Theme,
}

impl ValuePillEl {
    /// A pill.
    pub fn new(value: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            value: value.into(),
            tone,
            delta: None,
            theme: &Theme::DARK,
        }
    }
    /// Delta arrow; the tone follows `good_up`.
    pub fn delta(mut self, d: Delta, good_up: bool) -> Self {
        self.delta = Some(d);
        self.tone = d.tone(good_up);
        self
    }
}

impl RenderOnce for ValuePillEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let (fg, bg) = self.tone.roles();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(3.))
            .h(px(20.))
            .px(px(7.))
            .rounded(px(6.))
            .bg(c(t, bg))
            .text_color(c(t, fg))
            .text_size(px(12.))
            .font_family("JetBrains Mono")
            .when_some(self.delta, |d, x| {
                d.child(div().text_size(px(8.)).child(x.glyph()))
            })
            .child(self.value)
    }
}

/// `monogram`.
#[derive(IntoElement)]
pub struct MonogramEl {
    monogram: Monogram,
    size: f32,
    square: bool,
    theme: &'static Theme,
}

impl MonogramEl {
    /// A monogram.
    pub fn new(monogram: Monogram, size: f32) -> Self {
        Self {
            monogram,
            size,
            square: false,
            theme: &Theme::DARK,
        }
    }
    /// Rounded square.
    pub fn square(mut self) -> Self {
        self.square = true;
        self
    }
}

impl RenderOnce for MonogramEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        monogram(self.theme, &self.monogram, self.size, self.square)
    }
}

/// `entity-chip` (Beautiful UI) with status dot; the hover card renders below when `card_open`.
#[derive(IntoElement)]
pub struct EntityChipEl {
    entity: EntityChip,
    card_open: bool,
    theme: &'static Theme,
}

impl EntityChipEl {
    /// An entity chip.
    pub fn new(entity: EntityChip) -> Self {
        Self {
            entity,
            card_open: false,
            theme: &Theme::DARK,
        }
    }
    /// Show the hover card.
    pub fn card(mut self, open: bool) -> Self {
        self.card_open = open;
        self
    }
}

impl RenderOnce for EntityChipEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let e = &self.entity;
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(22.))
                    .pl(px(3.))
                    .pr(px(7.))
                    .rounded_full()
                    .bg(c(t, ColorRole::SurfaceHover))
                    .text_size(px(12.5))
                    .text_color(c(t, ColorRole::FgDefault))
                    .child(monogram(t, &e.monogram, 16.0, false))
                    .child(e.name.clone())
                    .when_some(e.status, |d, p| {
                        d.child(div().size(px(6.)).rounded_full().bg(c(t, p.role())))
                    }),
            )
            .when(self.card_open && !e.card.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(c(t, ColorRole::SurfaceOverlay))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderDefault))
                        .text_size(px(12.))
                        .children(e.card.iter().map(|(k, v)| {
                            div()
                                .flex()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .w(px(56.))
                                        .text_color(c(t, ColorRole::FgSubtle))
                                        .child(k.clone()),
                                )
                                .child(v.clone())
                        })),
                )
            })
    }
}

/// `kbd`: keycaps for a shortcut.
#[derive(IntoElement)]
pub struct KbdEl {
    keys: String,
    platform: Platform,
    theme: &'static Theme,
}

impl KbdEl {
    /// Keycaps for `"Mod+Shift+K"`.
    pub fn new(keys: &str, platform: Platform) -> Self {
        Self {
            keys: keys.into(),
            platform,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for KbdEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let chords = parse_shortcut(&self.keys, self.platform);
        div()
            .flex()
            .items_center()
            .gap(px(3.))
            .children(chords.into_iter().enumerate().map(move |(n, ch)| {
                div()
                    .flex()
                    .gap(px(3.))
                    .when(n > 0, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(c(t, ColorRole::FgSubtle))
                                .child("then"),
                        )
                    })
                    .children(ch.into_iter().map(move |k| {
                        div()
                            .min_w(px(20.))
                            .h(px(20.))
                            .px(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_b_2()
                            .border_color(c(t, ColorRole::BorderDefault))
                            .bg(c(t, ColorRole::SurfaceRaised))
                            .text_size(px(11.5))
                            .text_color(c(t, ColorRole::FgDefault))
                            .child(k.glyph)
                    }))
            }))
    }
}

/// `separator`.
#[derive(IntoElement)]
pub struct SeparatorEl {
    sep: Separator,
    theme: &'static Theme,
}

impl SeparatorEl {
    /// A separator.
    pub fn new(sep: Separator) -> Self {
        Self {
            sep,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for SeparatorEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let s = &self.sep;
        let line = c(t, ColorRole::BorderSubtle);
        let role = if s.decorative {
            Role::GenericContainer
        } else {
            Role::Splitter
        };
        if s.vertical {
            return div()
                .id("pui-a11y")
                .role(role)
                .w(px(1.))
                .h_full()
                .min_h(px(16.))
                .bg(line)
                .into_any_element();
        }
        match &s.label {
            Some(l) => div()
                .id("pui-a11y")
                .role(role)
                .flex()
                .items_center()
                .gap(px(10.))
                .w_full()
                .text_size(px(11.5))
                .text_color(c(t, ColorRole::FgSubtle))
                .child(div().flex_1().h(px(1.)).bg(line))
                .child(l.clone())
                .child(div().flex_1().h(px(1.)).bg(line))
                .into_any_element(),
            None => div()
                .id("pui-a11y")
                .role(role)
                .h(px(1.))
                .ml(px(s.inset))
                .w_full()
                .bg(line)
                .when(s.dashed, |d| d.border_dashed())
                .into_any_element(),
        }
    }
}

/// `empty-state`.
#[derive(IntoElement)]
pub struct EmptyStateEl {
    state: EmptyState,
    theme: &'static Theme,
}

impl EmptyStateEl {
    /// An empty state.
    pub fn new(state: EmptyState) -> Self {
        Self {
            state,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for EmptyStateEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let s = self.state;
        if s.layout == EmptyLayout::Inline {
            return div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(10.))
                .text_size(px(12.5))
                .text_color(c(t, ColorRole::FgMuted))
                .child(div().text_color(c(t, ColorRole::FgDefault)).child(s.title))
                .child(s.text)
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .p(px(if s.tall { 64. } else { 28. }))
            .when(s.layout == EmptyLayout::Framed, |d| {
                d.border_1()
                    .border_dashed()
                    .border_color(c(t, ColorRole::BorderDefault))
                    .rounded(px(12.))
            })
            .child(
                div()
                    .size(px(40.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(c(t, ColorRole::SurfaceHover))
                    .text_color(c(t, ColorRole::FgMuted))
                    .child(glyph(&s.icon)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(t, ColorRole::FgDefault))
                    .child(s.title),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(c(t, ColorRole::FgMuted))
                    .child(s.text),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(10.))
                    .when_some(s.action, |d, a| {
                        d.child(ButtonEl::new("es-a", a).size(ButtonSize::Sm).icon("plus"))
                    })
                    .when_some(s.secondary, |d, b| {
                        d.child(
                            ButtonEl::new("es-b", b)
                                .size(ButtonSize::Sm)
                                .variant(ButtonVariant::Ghost),
                        )
                    }),
            )
            .when(!s.prompts.is_empty(), |d| {
                d.child(
                    div().flex().flex_wrap().gap(px(6.)).mt(px(8.)).children(
                        s.prompts.into_iter().enumerate().map(|(i, p)| {
                            ChipEl::new(("es-p", i), Chip::new(&p, ChipKind::Toggle))
                        }),
                    ),
                )
            })
            .into_any_element()
    }
}

/// `reaction-bar`.
#[derive(IntoElement)]
pub struct ReactionBarEl {
    reactions: Vec<Reaction>,
    rule: CountRule,
    now: ClockMs,
    theme: &'static Theme,
}

impl ReactionBarEl {
    /// A bar at `now` (the pop scale reads it).
    pub fn new(reactions: Vec<Reaction>, now: ClockMs) -> Self {
        Self {
            reactions,
            rule: CountRule::default(),
            now,
            theme: &Theme::DARK,
        }
    }
    /// Count rule.
    pub fn rule(mut self, r: CountRule) -> Self {
        self.rule = r;
        self
    }
}

impl RenderOnce for ReactionBarEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let rule = self.rule;
        let now = self.now;
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .bg(c(t, ColorRole::SurfaceRaised))
            .text_size(px(12.5))
            .children(self.reactions.into_iter().map(move |r| {
                let n = rule.show(r.count);
                let fg = if r.active {
                    c(t, r.tint)
                } else {
                    c(t, ColorRole::FgMuted)
                };
                div()
                    .id("pui-a11y")
                    .role(Role::Button)
                    .aria_label(SharedString::from(r.aria(&rule)))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded_full()
                    .text_color(fg)
                    .child(
                        div()
                            .text_size(px(16. * r.pop(now, false)))
                            .child(glyph(&r.icon)),
                    )
                    .when(!n.is_empty(), |d| d.child(n))
            }))
    }
}

/// `number-ticker`: odometer columns from the core model.
#[derive(IntoElement)]
pub struct NumberTickerEl {
    ticker: NumberTicker,
    now: ClockMs,
    size: f32,
    theme: &'static Theme,
}

impl NumberTickerEl {
    /// A ticker at `now`.
    pub fn new(ticker: NumberTicker, now: ClockMs, size: f32) -> Self {
        Self {
            ticker,
            now,
            size,
            theme: &Theme::DARK,
        }
    }
}

impl RenderOnce for NumberTickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let fs = self.size;
        let cw = fs * 0.62;
        div()
            .flex()
            .id("pui-a11y")
            .role(Role::Label)
            .aria_label(SharedString::from(self.ticker.text()))
            .text_size(px(fs))
            .line_height(px(fs))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(t, ColorRole::FgDefault))
            .children(
                self.ticker
                    .columns(self.now, false)
                    .into_iter()
                    .map(move |col| match col {
                        Column::Digit { pos, .. } => {
                            let base = pos.floor() as u32 % 10;
                            div()
                                .relative()
                                .w(px(cw))
                                .h(px(fs))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(-pos.fract() * fs))
                                        .flex()
                                        .flex_col()
                                        .child(div().h(px(fs)).child(base.to_string()))
                                        .child(
                                            div().h(px(fs)).child(((base + 1) % 10).to_string()),
                                        ),
                                )
                                .into_any_element()
                        }
                        Column::Enter { ch, k } | Column::Exit { ch, k } => div()
                            .w(px(cw * k))
                            .h(px(fs))
                            .overflow_hidden()
                            .opacity(k)
                            .child(ch.to_string())
                            .into_any_element(),
                        Column::Static(ch) => div().child(ch.to_string()).into_any_element(),
                    }),
            )
    }
}

/// `radio-group`: rows with a dot; the picked row carries the highlight.
#[derive(IntoElement)]
pub struct RadioGroupEl {
    model: RadioGroup,
    cards: bool,
    theme: &'static Theme,
}

impl RadioGroupEl {
    /// From the model.
    pub fn new(model: RadioGroup) -> Self {
        Self {
            model,
            cards: false,
            theme: &Theme::DARK,
        }
    }
    /// Card layout.
    pub fn cards(mut self) -> Self {
        self.cards = true;
        self
    }
}

impl RenderOnce for RadioGroupEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let sel = self.model.selected();
        let cards = self.cards;
        div()
            .id("pui-a11y")
            .role(Role::RadioGroup)
            .flex()
            .flex_col()
            .gap(px(if cards { 8. } else { 2. }))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .children(
                self.model
                    .options
                    .into_iter()
                    .enumerate()
                    .map(move |(i, o)| {
                        let on = sel == Some(i);
                        div()
                            .id("pui-a11y")
                            .role(Role::RadioButton)
                            .aria_label(SharedString::from(o.label.clone()))
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .p(px(if cards { 12. } else { 8. }))
                            .rounded(px(8.))
                            .when(on && !cards, |d| d.bg(c(t, ColorRole::SurfaceHover)))
                            .when(cards, |d| {
                                d.border_1().border_color(if on {
                                    c(t, ColorRole::FgDefault)
                                } else {
                                    c(t, ColorRole::BorderDefault)
                                })
                            })
                            .when(o.disabled.is_some(), |d| d.opacity(0.45))
                            .child(
                                div()
                                    .size(px(16.))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if on {
                                        c(t, ColorRole::FgDefault)
                                    } else {
                                        c(t, ColorRole::BorderStrong)
                                    })
                                    .when(on, |d| {
                                        d.child(
                                            div()
                                                .size(px(8.))
                                                .rounded_full()
                                                .bg(c(t, ColorRole::FgDefault)),
                                        )
                                    }),
                            )
                            .child(div().flex().flex_col().child(o.label).when_some(
                                o.description,
                                |d, x| {
                                    d.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(c(t, ColorRole::FgMuted))
                                            .child(x),
                                    )
                                },
                            ))
                    }),
            )
    }
}

// ---------------------------------------------------------------------------------------------
// Overlays

/// `tooltip` surface (place it with `placement::place`; GPUI's own `.tooltip()` can host it).
#[derive(IntoElement)]
pub struct TooltipEl {
    text: SharedString,
    shortcut: Option<String>,
    title: Option<SharedString>,
    theme: &'static Theme,
}

impl TooltipEl {
    /// A tooltip.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            shortcut: None,
            title: None,
            theme: &Theme::DARK,
        }
    }
    /// Shortcut inside.
    pub fn shortcut(mut self, s: &str) -> Self {
        self.shortcut = Some(s.into());
        self
    }
    /// Rich title.
    pub fn title(mut self, s: impl Into<SharedString>) -> Self {
        self.title = Some(s.into());
        self
    }
}

impl RenderOnce for TooltipEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        div()
            .id("pui-a11y")
            .role(Role::Tooltip)
            .flex()
            .when(self.title.is_some(), |d| d.flex_col())
            .items_start()
            .gap(px(6.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(c(t, ColorRole::FgDefault))
            .text_color(c(t, ColorRole::BgBase))
            .text_size(px(12.))
            .when_some(self.title, |d, x| {
                d.child(div().font_weight(FontWeight::SEMIBOLD).child(x))
            })
            .child(self.text)
            .when_some(self.shortcut, |d, s| d.child(kbd(t, &s)))
    }
}

/// `popover` card (title, description, body).
#[derive(IntoElement)]
pub struct PopoverEl {
    title: Option<SharedString>,
    description: Option<SharedString>,
    body: Vec<AnyElement>,
    width: f32,
    theme: &'static Theme,
}

impl PopoverEl {
    /// A popover card.
    pub fn new(width: f32) -> Self {
        Self {
            title: None,
            description: None,
            body: vec![],
            width,
            theme: &Theme::DARK,
        }
    }
    /// Title.
    pub fn title(mut self, s: impl Into<SharedString>) -> Self {
        self.title = Some(s.into());
        self
    }
    /// Description.
    pub fn description(mut self, s: impl Into<SharedString>) -> Self {
        self.description = Some(s.into());
        self
    }
    /// Body element.
    pub fn child(mut self, e: impl IntoElement) -> Self {
        self.body.push(e.into_any_element());
        self
    }
}

impl RenderOnce for PopoverEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        div()
            .id("pui-a11y")
            .role(Role::Dialog)
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(self.width))
            .p(px(12.))
            .rounded(px(12.))
            .bg(c(t, ColorRole::SurfaceOverlay))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .shadow_lg()
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .when_some(self.title, |d, x| {
                d.child(div().font_weight(FontWeight::SEMIBOLD).child(x))
            })
            .when_some(self.description, |d, x| {
                d.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(c(t, ColorRole::FgMuted))
                        .child(x),
                )
            })
            .children(self.body)
    }
}
