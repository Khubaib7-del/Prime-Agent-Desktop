//! The full component set part of `forms.rs`: the items only Pro components use.
#![allow(unused_imports)]

use super::*;

pub(crate) fn alpha(mut h: Hsla, a: f32) -> Hsla {
    h.a *= a;
    h
}

// ---------------------------------------------------------------------------------------------
// Password field / strength

/// `password-field`: masked or revealed value, the eye toggle, Caps Lock warning.
#[derive(IntoElement)]
pub struct PasswordFieldEl {
    label: SharedString,
    value: String,
    revealed: bool,
    caps: bool,
    description: Option<String>,
    on_toggle: Option<OnIndex>,
    theme: &'static Theme,
}

impl PasswordFieldEl {
    /// A field.
    pub fn new(label: impl Into<SharedString>, value: &str, revealed: bool) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            revealed,
            caps: false,
            description: None,
            on_toggle: None,
            theme: &Theme::DARK,
        }
    }
    /// Caps Lock is on (from `password::caps_lock_from`).
    pub fn caps(mut self, on: bool) -> Self {
        self.caps = on;
        self
    }
    /// Helper copy.
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = Some(d.into());
        self
    }
    /// The eye was clicked.
    pub fn on_toggle(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for PasswordFieldEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let shown = if self.revealed {
            self.value.clone()
        } else {
            "•".repeat(self.value.chars().count())
        };
        let f = self.on_toggle.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(label_row(t, self.label.clone()))
            .child(
                shell(t, false, false)
                    .id("pui-a11y")
                    .role(Role::PasswordInput)
                    .aria_label(self.label)
                    .child(div().flex_1().child(shown))
                    .child(
                        div()
                            .id("pw-eye")
                            .role(Role::Button)
                            .aria_label(if self.revealed {
                                "Hide password"
                            } else {
                                "Show password"
                            })
                            .text_color(c(t, ColorRole::FgMuted))
                            .child(if self.revealed { "◉" } else { "⊘" })
                            .when_some(f, |d, f| {
                                d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                            }),
                    ),
            )
            .children(if self.caps {
                Some(
                    div()
                        .text_size(px(12.))
                        .text_color(c(t, ColorRole::StatusWarningFg))
                        .child("↑ Caps Lock is on")
                        .into_any_element(),
                )
            } else {
                message(t, None, self.description)
            })
    }
}

/// `date-picker`: the trigger with the formatted date and, when open, the calendar.
#[derive(IntoElement)]
pub struct DatePickerEl {
    label: SharedString,
    model: DatePicker,
    on_pick: Option<OnDate>,
    theme: &'static Theme,
}

impl DatePickerEl {
    /// From the model.
    pub fn new(label: impl Into<SharedString>, model: DatePicker) -> Self {
        Self {
            label: label.into(),
            model,
            on_pick: None,
            theme: &Theme::DARK,
        }
    }
    /// A day was clicked (the host calls `pick`).
    pub fn on_pick(mut self, f: impl Fn(Date, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for DatePickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let txt = m.value().map(|v| m.format.apply(v));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(label_row(t, self.label.clone()))
            .child(
                shell(t, m.open, false)
                    .id("pui-a11y")
                    .role(Role::DateInput)
                    .aria_label(self.label)
                    .aria_expanded(m.open)
                    .child("▦")
                    .child(
                        div()
                            .when(txt.is_none(), |d| d.text_color(c(t, ColorRole::FgSubtle)))
                            .child(txt.unwrap_or("Select a date".into())),
                    ),
            )
            .when(m.open, |d| {
                d.child(
                    div()
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(c(t, ColorRole::SurfaceOverlay))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderDefault))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(cal_head(t, &m.cal))
                        .child(month_grid(t, &m.cal, None, self.on_pick)),
                )
            })
    }
}

/// `date-range-picker`: presets, one or two months with the band and comparison, the footer.
#[derive(IntoElement)]
pub struct RangePickerEl {
    model: RangePicker,
    on_pick: Option<OnDate>,
    on_preset: Option<OnIndex>,
    theme: &'static Theme,
}

impl RangePickerEl {
    /// From the model.
    pub fn new(model: RangePicker) -> Self {
        Self {
            model,
            on_pick: None,
            on_preset: None,
            theme: &Theme::DARK,
        }
    }
    /// A day was clicked (the host calls `pick`).
    pub fn on_pick(mut self, f: impl Fn(Date, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    /// A preset was clicked: its index in `presets`.
    pub fn on_preset(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_preset = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for RangePickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let active = m.active_preset();
        let pre = self.on_preset.clone();
        let pick = self.on_pick.clone();
        let trig = div()
            .id("pui-a11y")
            .role(Role::Button)
            .aria_expanded(m.open)
            .h(px(34.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .child("▦")
            .child(m.trigger_label("Select dates"));
        let months: Vec<Calendar> = (0..m.months)
            .map(|i| {
                let mut cal = m.cal.clone();
                cal.month = m.cal.month.add_months(i32::from(i));
                cal
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(trig)
            .when(m.open, |d| {
                d.child(
                    div()
                        .id("pui-a11y")
                        .role(Role::Dialog)
                        .flex()
                        .rounded(px(14.))
                        .bg(c(t, ColorRole::SurfaceOverlay))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderDefault))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .p(px(8.))
                                .gap(px(1.))
                                .border_r_1()
                                .border_color(c(t, ColorRole::BorderSubtle))
                                .children(m.presets.iter().enumerate().map(|(i, p)| {
                                    let on = active == Some(p.id);
                                    let f = pre.clone();
                                    div()
                                        .id(("drp-pre", i))
                                        .role(Role::ListBoxOption)
                                        .aria_selected(on)
                                        .h(px(28.))
                                        .px(px(10.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(7.))
                                        .text_color(if on {
                                            c(t, ColorRole::FgDefault)
                                        } else {
                                            c(t, ColorRole::FgMuted)
                                        })
                                        .when(on, |d| d.bg(c(t, ColorRole::SurfaceSelected)))
                                        .child(p.label)
                                        .when_some(f, |d, f| {
                                            d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                                        })
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().flex().gap(px(16.)).p(px(12.)).children(
                                    months.iter().map(|cal| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_center()
                                                    .child(cal.title()),
                                            )
                                            .child(month_grid(t, cal, Some(&m), pick.clone()))
                                    }),
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.))
                                        .p(px(12.))
                                        .border_t_1()
                                        .border_color(c(t, ColorRole::BorderSubtle))
                                        .child(div().flex_1().child(m.announce()))
                                        .child(
                                            div()
                                                .text_color(c(t, ColorRole::FgMuted))
                                                .child("Cancel"),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.))
                                                .rounded(px(6.))
                                                .bg(c(t, ColorRole::FgDefault))
                                                .text_color(c(t, ColorRole::BgBase))
                                                .child("Apply"),
                                        ),
                                ),
                        ),
                )
            })
    }
}

/// `time-picker`: the value and, when open, the list of times.
#[derive(IntoElement)]
pub struct TimePickerEl {
    label: SharedString,
    value: Option<TimeOfDay>,
    step: u32,
    cycle: HourCycle,
    open: bool,
    active: Option<usize>,
    on_pick: Option<OnIndex>,
    theme: &'static Theme,
}

impl TimePickerEl {
    /// A picker.
    pub fn new(label: impl Into<SharedString>, value: Option<TimeOfDay>, step: u32) -> Self {
        Self {
            label: label.into(),
            value,
            step,
            cycle: HourCycle::H12,
            open: false,
            active: None,
            on_pick: None,
            theme: &Theme::DARK,
        }
    }
    /// 24-hour.
    pub fn h24(mut self) -> Self {
        self.cycle = HourCycle::H24;
        self
    }
    /// Open with this row active.
    pub fn open(mut self, active: Option<usize>) -> Self {
        self.open = true;
        self.active = active;
        self
    }
    /// A time was clicked: its index in `time_options`.
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for TimePickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let opts = time_options(self.step, self.cycle, None);
        let cur = self.value.map(|v| v.hhmm());
        let f = self.on_pick.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(label_row(t, self.label.clone()))
            .child(
                shell(t, self.open, false)
                    .id("pui-a11y")
                    .role(Role::TimeInput)
                    .aria_label(self.label)
                    .aria_expanded(self.open)
                    .child("◷")
                    .child(
                        div().flex_1().child(
                            self.value
                                .map(|v| v.label(self.cycle))
                                .unwrap_or("Select a time".into()),
                        ),
                    )
                    .child("⌄"),
            )
            .when(self.open, |d| {
                d.child(
                    div()
                        .id("tp-list")
                        .role(Role::ListBox)
                        .flex()
                        .flex_col()
                        .p(px(4.))
                        .max_h(px(250.))
                        .overflow_y_scroll()
                        .rounded(px(10.))
                        .bg(c(t, ColorRole::SurfaceOverlay))
                        .border_1()
                        .border_color(c(t, ColorRole::BorderDefault))
                        .children(opts.into_iter().enumerate().map(|(i, (v, l))| {
                            let on = cur.as_deref() == Some(v.as_str());
                            let f = f.clone();
                            div()
                                .id(("tp", i))
                                .role(Role::ListBoxOption)
                                .aria_selected(on)
                                .h(px(30.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .when(self.active == Some(i), |d| {
                                    d.bg(c(t, ColorRole::SurfaceHover))
                                })
                                .child(div().flex_1().child(l))
                                .when(on, |d| d.child("✓"))
                                .when_some(f, |d, f| {
                                    d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                                })
                        })),
                )
            })
    }
}

/// `time-dial`: a 24-hour face drawn from positioned dots (working band, ticks, cities) with the
/// readout in the middle, and the city list.
#[derive(IntoElement)]
pub struct TimeDialEl {
    model: TimeDial,
    on_home: Option<OnIndex>,
    theme: &'static Theme,
}

impl TimeDialEl {
    /// From the model.
    pub fn new(model: TimeDial) -> Self {
        Self {
            model,
            on_home: None,
            theme: &Theme::DARK,
        }
    }
    /// A city row was clicked (the host calls `set_home`).
    pub fn on_home(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_home = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for TimeDialEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let (size, r) = (240.0f32, 104.0f32);
        let (cx, cy) = (size / 2.0, size / 2.0);
        let home = m.home;
        let (hm, _) = m.local(home);
        // Face in home-local time, home at the top: minute k sits at (k − hm + 720).
        let rel = |k: i32| (k - hm + 720).rem_euclid(1440);
        let mut face: Vec<AnyElement> = vec![];
        for q in 0..96 {
            let k = q * 15;
            let (x, y) = TimeDial::point(rel(k), cx, cy, r);
            let work = k >= m.working.0 && k < m.working.1;
            let s = if k % 360 == 0 {
                5.
            } else if work {
                4.
            } else {
                2.
            };
            face.push(
                div()
                    .absolute()
                    .left(px(x - s / 2.))
                    .top(px(y - s / 2.))
                    .size(px(s))
                    .rounded_full()
                    .bg(if work {
                        c(t, ColorRole::FgMuted)
                    } else {
                        c(t, ColorRole::BorderStrong)
                    })
                    .into_any_element(),
            );
        }
        for (i, city) in m.cities.iter().enumerate() {
            let (lm, _) = m.local(i);
            let (x, y) = TimeDial::point(rel(lm), cx, cy, r - 18.0);
            let s = if i == home { 22. } else { 9. };
            face.push(
                div()
                    .absolute()
                    .left(px(x - s / 2.))
                    .top(px(y - s / 2.))
                    .size(px(s))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(7.5))
                    .bg(if i == home {
                        c(t, ColorRole::FgDefault)
                    } else if m.at_work(i) {
                        c(t, ColorRole::FgMuted)
                    } else {
                        c(t, ColorRole::FgSubtle)
                    })
                    .text_color(c(t, ColorRole::BgBase))
                    .when(i == home, |d| d.child(city.code.clone()))
                    .into_any_element(),
            );
        }
        let f = self.on_home.clone();
        div()
            .flex()
            .gap(px(20.))
            .items_center()
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .id("pui-a11y")
                    .role(Role::Slider)
                    .aria_label("Time")
                    .aria_numeric_value(f64::from(hm))
                    .aria_min_numeric_value(0.0)
                    .aria_max_numeric_value(1439.0)
                    .aria_value(SharedString::from(m.valuetext()))
                    .relative()
                    .size(px(size))
                    .rounded_full()
                    .bg(c(t, ColorRole::SurfaceRaised))
                    .children(face)
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_color(c(t, ColorRole::FgMuted))
                                    .child(if m.daytime(home) { "☀" } else { "☾" }),
                            )
                            .child(
                                div()
                                    .text_size(px(26.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(m.time_label(home)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(c(t, ColorRole::FgSubtle))
                                    .child(format!(
                                        "{} · {}",
                                        m.home_weekday(),
                                        m.cities[home].name
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(220.))
                    .children(m.cities.iter().enumerate().map(|(i, city)| {
                        let f = f.clone();
                        div()
                            .id(("dial-city", i))
                            .role(Role::Button)
                            .flex()
                            .gap(px(10.))
                            .items_center()
                            .px(px(10.))
                            .py(px(7.))
                            .rounded(px(8.))
                            .when(i == home, |d| d.bg(c(t, ColorRole::SurfaceSelected)))
                            .child(div().size(px(8.)).rounded_full().bg(if m.at_work(i) {
                                c(t, ColorRole::StatusSuccessFg)
                            } else {
                                c(t, ColorRole::FgSubtle)
                            }))
                            .child(div().flex_1().child(city.name.clone()))
                            .children(m.day_note(i).map(|n| {
                                div()
                                    .text_size(px(11.))
                                    .text_color(c(t, ColorRole::FgSubtle))
                                    .child(n)
                            }))
                            .child(m.time_label(i))
                            .when_some(f, |d, f| {
                                d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                            })
                    })),
            )
    }
}

// ---------------------------------------------------------------------------------------------
// Flows

/// `filter-menu`: chips, group headers and options with the focus row.
#[derive(IntoElement)]
pub struct FilterMenuEl {
    model: FilterMenu,
    on_row: Option<OnIndex>,
    theme: &'static Theme,
}

impl FilterMenuEl {
    /// From the model.
    pub fn new(model: FilterMenu) -> Self {
        Self {
            model,
            on_row: None,
            theme: &Theme::DARK,
        }
    }
    /// A row was clicked: its index in `rows` (the host sets `focus` and calls `key(Activate)`).
    pub fn on_row(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_row = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for FilterMenuEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let f = self.on_row.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w(px(380.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .bg(c(t, ColorRole::SurfaceOverlay))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Filters"))
                    .when(m.count() > 0, |d| {
                        d.child(
                            div()
                                .text_color(c(t, ColorRole::FgMuted))
                                .child(m.count().to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(m.chips().into_iter().map(|(_, _, s)| {
                        chip(t, s, false).child(
                            div()
                                .px(px(3.))
                                .text_color(c(t, ColorRole::FgSubtle))
                                .child("×"),
                        )
                    })),
            )
            .child(
                div()
                    .id("pui-a11y")
                    .role(Role::Tree)
                    .flex()
                    .flex_col()
                    .children(m.rows().into_iter().enumerate().map(|(ri, r)| {
                        let f = f.clone();
                        let base = div()
                            .id(("fm", ri))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_h(px(32.))
                            .px(px(8.))
                            .rounded(px(7.))
                            .when(m.focus == ri, |d| d.bg(c(t, ColorRole::SurfaceHover)));
                        let el = match r {
                            FilterRow::Header(g) => base
                                .role(Role::TreeItem)
                                .aria_expanded(m.open[g])
                                .font_weight(FontWeight::MEDIUM)
                                .child(if m.open[g] { "⌄" } else { "›" })
                                .child(div().flex_1().child(m.groups[g].label.clone()))
                                .when(m.group_count(g) > 0, |d| {
                                    d.child(
                                        div()
                                            .text_color(c(t, ColorRole::FgSubtle))
                                            .child(m.group_count(g).to_string()),
                                    )
                                }),
                            FilterRow::Option(g, o) => {
                                let on = m.checked(g, o);
                                let opt = &m.groups[g].options[o];
                                base.role(Role::CheckBox)
                                    .pl(px(30.))
                                    .child(
                                        div()
                                            .size(px(15.))
                                            .rounded(px(4.))
                                            .border_1()
                                            .border_color(if on {
                                                c(t, ColorRole::FgDefault)
                                            } else {
                                                c(t, ColorRole::BorderStrong)
                                            })
                                            .when(on, |d| d.bg(c(t, ColorRole::FgDefault)))
                                            .text_color(c(t, ColorRole::BgBase))
                                            .text_size(px(10.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if on { "✓" } else { "" }),
                                    )
                                    .child(div().flex_1().child(opt.label.clone()))
                                    .children(opt.count.map(|n| {
                                        div()
                                            .text_color(c(t, ColorRole::FgSubtle))
                                            .child(n.to_string())
                                    }))
                            }
                        };
                        el.when_some(f, |d, f| {
                            d.cursor_pointer().on_click(move |_, w, cx| f(ri, w, cx))
                        })
                    })),
            )
    }
}

/// `stepper-form` / `multi-step-form`: the step list (or minimal header), the step's fields as
/// read-only rows, and Back / Continue.
#[derive(IntoElement)]
pub struct StepperEl {
    model: Stepper,
    on_next: Option<OnIndex>,
    on_back: Option<OnIndex>,
    theme: &'static Theme,
}

impl StepperEl {
    /// From the model.
    pub fn new(model: Stepper) -> Self {
        Self {
            model,
            on_next: None,
            on_back: None,
            theme: &Theme::DARK,
        }
    }
    /// Continue pressed (the host calls `next`).
    pub fn on_next(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_next = Some(Rc::new(f));
        self
    }
    /// Back pressed (the host calls `back`).
    pub fn on_back(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_back = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for StepperEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        if m.phase == StepperPhase::Success {
            return div()
                .id("pui-a11y")
                .role(Role::Status)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .p(px(28.))
                .rounded(px(14.))
                .border_1()
                .border_color(c(t, ColorRole::BorderDefault))
                .text_color(c(t, ColorRole::FgDefault))
                .child(
                    div()
                        .size(px(48.))
                        .rounded_full()
                        .bg(c(t, ColorRole::StatusSuccessBg))
                        .text_color(c(t, ColorRole::StatusSuccessFg))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child("✓"),
                )
                .child(div().font_weight(FontWeight::SEMIBOLD).child("All set"))
                .into_any_element();
        }
        let step = &m.steps[m.current];
        let (pos, total) = m.progress();
        let vis = m.visible();
        let header: AnyElement = if m.style == prime_ui_core::primitives::stepper::StepperStyle::Minimal
        {
            div()
                .text_size(px(12.5))
                .text_color(c(t, ColorRole::FgMuted))
                .child(format!("Step {pos} of {total}"))
                .into_any_element()
        } else {
            div()
                .flex()
                .gap(px(6.))
                .children(vis.iter().enumerate().map(|(k, &i)| {
                    let cur = i == m.current;
                    let done = m.done[i] && !cur;
                    div()
                        .flex_1()
                        .pt(px(8.))
                        .border_t_2()
                        .border_color(if cur {
                            c(t, ColorRole::FgDefault)
                        } else if done {
                            c(t, ColorRole::FgMuted)
                        } else {
                            c(t, ColorRole::BorderDefault)
                        })
                        .text_color(if cur {
                            c(t, ColorRole::FgDefault)
                        } else {
                            c(t, ColorRole::FgSubtle)
                        })
                        .text_size(px(12.5))
                        .child(format!(
                            "{} {}",
                            if done {
                                "✓".to_string()
                            } else {
                                (k + 1).to_string()
                            },
                            m.steps[i].title
                        ))
                }))
                .into_any_element()
        };
        let rows: Vec<AnyElement> = if step.review {
            m.review_rows()
                .into_iter()
                .map(|(l, v, _)| {
                    div()
                        .flex()
                        .gap(px(8.))
                        .py(px(6.))
                        .child(
                            div()
                                .w(px(120.))
                                .text_color(c(t, ColorRole::FgMuted))
                                .child(l),
                        )
                        .child(v)
                        .into_any_element()
                })
                .collect()
        } else {
            step.fields
                .iter()
                .map(|f| {
                    let v = match &f.kind {
                        FieldKind::Tags { .. } => m.list(&f.name).join(", "),
                        _ => m.text(&f.name),
                    };
                    let err = m.errors.get(&f.name).cloned();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label_row(t, f.label.clone()))
                        .child(shell(t, false, err.is_some()).child(v))
                        .children(message(t, err, f.hint.clone()))
                        .into_any_element()
                })
                .collect()
        };
        let next = self.on_next.clone();
        let back = self.on_back.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w(px(480.))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(header)
            .child(
                div()
                    .id("pui-a11y")
                    .role(Role::Form)
                    .p(px(18.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(c(t, ColorRole::BorderDefault))
                    .bg(c(t, ColorRole::SurfaceRaised))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(step.heading.clone()),
                    )
                    .children(rows),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .when(pos > 1, |d| {
                        d.child(
                            div()
                                .id("st-back")
                                .role(Role::Button)
                                .px(px(10.))
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .child("Back")
                                .when_some(back, |d, f| {
                                    d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                                }),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("st-next")
                            .role(Role::Button)
                            .px(px(12.))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(c(t, ColorRole::FgDefault))
                            .text_color(c(t, ColorRole::BgBase))
                            .when(!m.valid(), |d| d.opacity(0.55))
                            .child(m.primary_label().to_string())
                            .when_some(next, |d, f| {
                                d.cursor_pointer().on_click(move |_, w, cx| f(0, w, cx))
                            }),
                    ),
            )
            .into_any_element()
    }
}

pub(crate) fn deck_rows(
    t: &'static Theme,
    d: &QuestionDeck,
    choose: Option<OnIndex>,
) -> Vec<AnyElement> {
    let Some(q) = d.current() else { return vec![] };
    let picked: Vec<usize> = match d.answer() {
        Answer::Options(v) => v.clone(),
        _ => vec![],
    };
    if q.kind == QuestionKind::Approval {
        return ["Approve", "Decline"]
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                let f = choose.clone();
                div()
                    .id(("dk-ab", i))
                    .role(Role::ListBoxOption)
                    .aria_selected(d.focus == i)
                    .px(px(12.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if d.focus == i {
                        c(t, ColorRole::Focus)
                    } else {
                        c(t, ColorRole::BorderDefault)
                    })
                    .when(i == 0, |d| {
                        d.bg(c(t, ColorRole::FgDefault))
                            .text_color(c(t, ColorRole::BgBase))
                    })
                    .child(format!("{} {l}", i + 1))
                    .when_some(f, |d, f| {
                        d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                    })
                    .into_any_element()
            })
            .collect();
    }
    q.options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let f = choose.clone();
            let on = picked.contains(&i);
            div()
                .id(("dk-op", i))
                .role(
                    if d.mode == DeckMode::Paged && q.kind == QuestionKind::Multi {
                        Role::CheckBox
                    } else {
                        Role::ListBoxOption
                    },
                )
                .aria_selected(on || d.focus == i)
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(36.))
                .px(px(10.))
                .rounded(px(8.))
                .when(d.focus == i && d.mode == DeckMode::Decisions, |d| {
                    d.bg(c(t, ColorRole::SurfaceHover))
                })
                .when(d.mode == DeckMode::Paged, |d| {
                    d.border_1().border_color(if on {
                        c(t, ColorRole::FgDefault)
                    } else {
                        c(t, ColorRole::BorderDefault)
                    })
                })
                .child(
                    div()
                        .text_size(px(10.5))
                        .px(px(4.))
                        .rounded(px(4.))
                        .bg(alpha(c(t, ColorRole::FgDefault), 0.1))
                        .child(if d.mode == DeckMode::Paged {
                            if on {
                                "●".to_string()
                            } else {
                                "○".to_string()
                            }
                        } else {
                            (i + 1).to_string()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().flex().gap(px(6.)).child(o.title.clone()).when(
                            o.recommended,
                            |d| {
                                d.child(
                                    div()
                                        .text_size(px(10.5))
                                        .px(px(6.))
                                        .rounded_full()
                                        .bg(c(t, ColorRole::SurfaceSelected))
                                        .text_color(c(t, ColorRole::FgMuted))
                                        .child("Recommended"),
                                )
                            },
                        ))
                        .children(o.summary.clone().map(|s| {
                            div()
                                .text_size(px(12.))
                                .text_color(c(t, ColorRole::FgMuted))
                                .child(s)
                        })),
                )
                .when_some(f, |d, f| {
                    d.cursor_pointer().on_click(move |_, w, cx| f(i, w, cx))
                })
                .into_any_element()
        })
        .collect()
}

/// `decision-card`: the grey head (Needs you · pager · Later) and the white card of rows.
#[derive(IntoElement)]
pub struct DecisionCardEl {
    model: QuestionDeck,
    on_choose: Option<OnIndex>,
    theme: &'static Theme,
}

impl DecisionCardEl {
    /// From a deck in `DeckMode::Decisions`.
    pub fn new(model: QuestionDeck) -> Self {
        Self {
            model,
            on_choose: None,
            theme: &Theme::DARK,
        }
    }
    /// A row was clicked (the host calls `choose`).
    pub fn on_choose(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for DecisionCardEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let d = self.model;
        if d.phase == DeckPhase::Folded {
            return div()
                .px(px(14.))
                .py(px(8.))
                .rounded_full()
                .bg(c(t, ColorRole::SurfaceSunken))
                .text_color(c(t, ColorRole::FgDefault))
                .text_size(px(13.))
                .child(format!("{} · Show", d.waiting()))
                .into_any_element();
        }
        let Some(q) = d.current().cloned() else {
            return div().into_any_element();
        };
        let (pos, n) = d.position();
        div()
            .id("pui-a11y")
            .role(Role::Group)
            .aria_label(SharedString::from(q.prompt.clone()))
            .w(px(560.))
            .rounded(px(14.))
            .bg(c(t, ColorRole::SurfaceSunken))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(c(t, ColorRole::FgMuted))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(t, ColorRole::FgDefault))
                            .child("Needs you"),
                    )
                    .children(q.task.clone().map(|x| div().child(format!("· {x}"))))
                    .child(div().flex_1())
                    .when(n > 1, |d| d.child(format!("‹ {pos} of {n} ›")))
                    .child("Later  Esc"),
            )
            .child(
                div()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .rounded_t(px(12.))
                    .bg(c(t, ColorRole::SurfaceRaised))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(q.prompt.clone()),
                    )
                    .children(q.facts.iter().map(|(k, v)| {
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().text_color(c(t, ColorRole::FgSubtle)).child(k.clone()))
                            .child(v.clone())
                    }))
                    .child(
                        div()
                            .id("pui-a11y")
                            .role(Role::ListBox)
                            .flex()
                            .when(
                                q.kind == QuestionKind::Pick || q.kind == QuestionKind::Approval,
                                |d| d.flex_row().gap(px(8.)),
                            )
                            .when(
                                q.kind != QuestionKind::Pick && q.kind != QuestionKind::Approval,
                                |d| d.flex_col().gap(px(2.)),
                            )
                            .children(deck_rows(t, &d, self.on_choose)),
                    )
                    .when(q.allow_text, |d2| {
                        d2.child(
                            shell(t, d.in_text(), false).child(
                                div().text_color(c(t, ColorRole::FgSubtle)).child(
                                    d.text
                                        .get(d.index)
                                        .filter(|s| !s.is_empty())
                                        .cloned()
                                        .unwrap_or("Or tell it what to do…".into()),
                                ),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// `approval-questions` (after Beautiful UI's Approval Card, MIT, © 2026 Shane Levine): counter,
/// question, options, custom row, Skip / Continue; the sent pill.
#[derive(IntoElement)]
pub struct ApprovalQuestionsEl {
    model: QuestionDeck,
    on_choose: Option<OnIndex>,
    theme: &'static Theme,
}

impl ApprovalQuestionsEl {
    /// From a deck in `DeckMode::Paged`.
    pub fn new(model: QuestionDeck) -> Self {
        Self {
            model,
            on_choose: None,
            theme: &Theme::DARK,
        }
    }
    /// An option was clicked (the host calls `choose` and ticks for the auto-advance).
    pub fn on_choose(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(f));
        self
    }
    themed!();
}

impl RenderOnce for ApprovalQuestionsEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let d = self.model;
        if d.phase == DeckPhase::Done {
            return div()
                .flex()
                .gap(px(8.))
                .px(px(14.))
                .py(px(8.))
                .rounded_full()
                .border_1()
                .border_color(c(t, ColorRole::BorderDefault))
                .text_color(c(t, ColorRole::FgDefault))
                .child(
                    div()
                        .text_color(c(t, ColorRole::StatusSuccessFg))
                        .child("✓"),
                )
                .child("Answers sent")
                .child(
                    div()
                        .text_color(c(t, ColorRole::FgMuted))
                        .child("Start over"),
                )
                .into_any_element();
        }
        let Some(q) = d.current().cloned() else {
            return div().into_any_element();
        };
        let (pos, n) = d.position();
        let primary = if d.last() { "Send ⏎" } else { "Continue ⏎" };
        div()
            .id("pui-a11y")
            .role(Role::Group)
            .aria_label(SharedString::from(format!("Question {pos} of {n}")))
            .w(px(440.))
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(16.))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .bg(c(t, ColorRole::SurfaceRaised))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(c(t, ColorRole::FgMuted))
                            .child(format!("{pos} / {n}")),
                    )
                    .child(div().text_color(c(t, ColorRole::FgMuted)).child("‹  ›  ×")),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(q.prompt.clone()),
            )
            .child(
                div()
                    .id("pui-a11y")
                    .role(if q.kind == QuestionKind::Multi {
                        Role::Group
                    } else {
                        Role::RadioGroup
                    })
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(deck_rows(t, &d, self.on_choose))
                    .child(
                        shell(t, d.in_text(), false).child(
                            div().text_color(c(t, ColorRole::FgSubtle)).child(
                                d.text
                                    .get(d.index)
                                    .filter(|s| !s.is_empty())
                                    .cloned()
                                    .unwrap_or("Something else…".into()),
                            ),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(div().flex_1())
                    .child(
                        div()
                            .px(px(14.))
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .text_color(c(t, ColorRole::FgMuted))
                            .child("Skip"),
                    )
                    .child(
                        div()
                            .px(px(14.))
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .bg(c(t, ColorRole::FgDefault))
                            .text_color(c(t, ColorRole::BgBase))
                            .when(!d.has_answer(), |d| d.opacity(0.4))
                            .child(primary),
                    ),
            )
            .into_any_element()
    }
}

/// `smart-form-fill`: the pasted text with the source span, fields that fade in with their
/// confidence, review marks and the footer.
#[derive(IntoElement)]
pub struct SmartFillEl {
    model: SmartFill,
    now: ClockMs,
    theme: &'static Theme,
}

impl SmartFillEl {
    /// From the model at `now`.
    pub fn new(model: SmartFill, now: ClockMs) -> Self {
        Self {
            model,
            now,
            theme: &Theme::DARK,
        }
    }
    themed!();
}

impl RenderOnce for SmartFillEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let t = self.theme;
        let m = self.model;
        let now = self.now;
        let hl = m.highlight(now);
        let text = m.text.clone();
        let src: Vec<AnyElement> = match hl {
            Some((a, b))
                if b <= text.len() && text.is_char_boundary(a) && text.is_char_boundary(b) =>
            {
                vec![
                    div().child(text[..a].to_string()).into_any_element(),
                    div()
                        .bg(alpha(c(t, ColorRole::FgDefault), 0.16))
                        .text_color(c(t, ColorRole::FgDefault))
                        .child(text[a..b].to_string())
                        .into_any_element(),
                    div().child(text[b..].to_string()).into_any_element(),
                ]
            }
            _ => vec![div().child(text.clone()).into_any_element()],
        };
        let review = m.needs_review().len();
        div()
            .w(px(720.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .rounded(px(16.))
            .border_1()
            .border_color(c(t, ColorRole::BorderDefault))
            .bg(c(t, ColorRole::SurfaceRaised))
            .text_size(px(13.))
            .text_color(c(t, ColorRole::FgDefault))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("New contact"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(14.))
                    .child(
                        div()
                            .w(px(240.))
                            .p(px(10.))
                            .rounded(px(12.))
                            .bg(c(t, ColorRole::SurfaceSunken))
                            .text_size(px(12.5))
                            .text_color(c(t, ColorRole::FgMuted))
                            .children(src),
                    )
                    .child(div().flex_1().flex().flex_wrap().gap(px(10.)).children(
                        m.fields.iter().map(|f| {
                            let (fade, tint) = m.reveal(&f.id, now, false);
                            let mk = m.mark(&f.id);
                            let conf = m.confidence(&f.id);
                            div()
                                .w(px(200.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(6.))
                                        .text_size(px(12.))
                                        .child(f.label.clone())
                                        .child(div().flex_1())
                                        .children(conf.map(|cf| {
                                            div()
                                                .text_size(px(11.))
                                                .text_color(if mk == FieldMark::Review {
                                                    c(t, ColorRole::StatusWarningFg)
                                                } else {
                                                    c(t, ColorRole::FgSubtle)
                                                })
                                                .child(if mk.word().is_empty() {
                                                    format!("● {cf}%")
                                                } else {
                                                    format!("● {}", mk.word())
                                                })
                                        })),
                                )
                                .child(
                                    shell(t, false, false)
                                        .id(SharedString::from(format!("sff-{}", f.id)))
                                        .role(Role::TextInput)
                                        .aria_label(SharedString::from(f.label.clone()))
                                        .when(mk == FieldMark::Review, |d| {
                                            d.border_color(c(t, ColorRole::StatusWarningBorder))
                                        })
                                        .when(tint > 0.0, |d| {
                                            d.bg(alpha(c(t, ColorRole::FgDefault), 0.12 * tint))
                                        })
                                        .child(div().opacity(fade).child(
                                            m.values.get(&f.id).cloned().unwrap_or_default(),
                                        )),
                                )
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(c(t, ColorRole::FgMuted))
                    .child(if review > 0 {
                        format!("{review} to review")
                    } else {
                        m.announce.clone()
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .px(px(12.))
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(c(t, ColorRole::FgDefault))
                            .text_color(c(t, ColorRole::BgBase))
                            .child("Save contact"),
                    ),
            )
    }
}
