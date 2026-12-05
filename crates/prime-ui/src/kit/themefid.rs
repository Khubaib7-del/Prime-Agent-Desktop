//! Theme Selector family (variants 3) for GPUI over `prime_ui_core::kit::themefid`: **Background
//! picker** ([`BackgroundPickerEl`]), **Theme grid** ([`ThemeGridEl`]), **Theme split**
//! ([`ThemeSplitEl`]), **Accent and density** ([`AccentDensityEl`]), **Theme schedule**
//! ([`ThemeScheduleEl`]), **Type scale** ([`TypeScaleEl`]), **Light playground**
//! ([`LightPlaygroundEl`]), **App icon** ([`AppIconPickerEl`]) and **Display comfort**
//! ([`DisplayComfortEl`]). `RenderOnce` snapshots:
//! the host keeps the state and routes [`Act`] ids back (`bg-<i>`, `own`, `tex-<i>`, `theme-<i>`,
//! `font`, `cand-<i>`, `apply`, `acc-<i>`, `den-<i>`, `cor-<i>`, `mode-<i>`, `fam-<i>`, `smaller`,
//! `larger`, `sp-<i>`, `icon-<i>`, `style-<i>`, `comfort-<i>`). The drawn pictures are shown as
//! their main colours in GPUI.

use gpui::{
    App, FontWeight, Hsla, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::*, px, relative,
};
use prime_ui_core::kit::themefid::{
    SUN, TYPE_STEPS, Texture, ThemeSwatch, accents, backdrops, chars_per_line, corners, densities,
    fmt_hm, font_sizes, sched_light, sched_modes, split_clamp, swatch_for, swatches, type_families,
    type_spacing,
};
use prime_ui_core::kit::themefid::{
    app_icons, comfort_opts, comfort_said, icon_styles, lamp_clamp, lamp_shadow,
};
use prime_ui_tokens::Theme;

use super::Act;
use super::ctxvisfid::hex;
use super::rulerfid::{fire, th_pal};

const BG_ID: [&str; 5] = ["bg-0", "bg-1", "bg-2", "bg-3", "bg-4"];
const TEX_ID: [&str; 3] = ["tex-0", "tex-1", "tex-2"];
const TH_ID: [&str; 8] = [
    "theme-0", "theme-1", "theme-2", "theme-3", "theme-4", "theme-5", "theme-6", "theme-7",
];
const CAND_ID: [&str; 8] = [
    "cand-0", "cand-1", "cand-2", "cand-3", "cand-4", "cand-5", "cand-6", "cand-7",
];
const ACC_ID: [&str; 6] = ["acc-0", "acc-1", "acc-2", "acc-3", "acc-4", "acc-5"];
const DEN_ID: [&str; 3] = ["den-0", "den-1", "den-2"];
const COR_ID: [&str; 3] = ["cor-0", "cor-1", "cor-2"];
const MODE_ID: [&str; 4] = ["mode-0", "mode-1", "mode-2", "mode-3"];
const FAM_ID: [&str; 3] = ["fam-0", "fam-1", "fam-2"];
const SP_ID: [&str; 3] = ["sp-0", "sp-1", "sp-2"];
const ICON_ID: [&str; 6] = ["icon-0", "icon-1", "icon-2", "icon-3", "icon-4", "icon-5"];
const STYLE_ID: [&str; 3] = ["style-0", "style-1", "style-2"];
const COMFORT_ID: [&str; 4] = ["comfort-0", "comfort-1", "comfort-2", "comfort-3"];

fn card(theme: &Theme, w: f32) -> gpui::Div {
    let p = th_pal(theme);
    div()
        .w(px(w))
        .rounded(px(20.))
        .bg(p.card)
        .border_1()
        .border_color(p.line)
        .text_color(p.fg)
        .text_size(px(14.))
        .overflow_hidden()
}

/// The two main colours of one of our pictures (sky and detail).
fn art_cols(key: &str) -> (Hsla, Hsla) {
    match key {
        "canopy" => (hex("7DB2CC"), hex("D9472F")),
        "orbit" => (hex("030305"), hex("3E8EE6")),
        "neon" => (hex("D23CB4"), hex("FFD9F6")),
        "tide" => (hex("12407A"), hex("7FC8F8")),
        _ => (hex("141316"), hex("2A2A2E")),
    }
}

/// `background-picker` (Theme Selector – Background picker): tiles, Your own, texture segments.
#[derive(IntoElement)]
pub struct BackgroundPickerEl {
    pick: usize,
    texture: Texture,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for BackgroundPickerEl {
    fn default() -> Self {
        Self {
            pick: 0,
            texture: Texture::None,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl BackgroundPickerEl {
    /// The picked tile (index into `backdrops()`).
    pub fn pick(mut self, i: usize) -> Self {
        self.pick = i;
        self
    }
    /// The texture.
    pub fn texture(mut self, t: Texture) -> Self {
        self.texture = t;
        self
    }
    /// Light or dark.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `bg-<i>`, `own`, `tex-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for BackgroundPickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let mut grid = div().flex().flex_wrap().gap(px(10.)).mt(px(12.));
        for (i, b) in backdrops().iter().enumerate() {
            let (a, d) = art_cols(b.key);
            let f = fire(&self.act, BG_ID[i.min(4)]);
            let mut t = div()
                .id(SharedString::from(format!("oxbgk-{i}")))
                .relative()
                .w(px(166.))
                .h(px(94.))
                .rounded(px(12.))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .bg(a)
                .border_1()
                .border_color(p.line)
                .on_click(move |_, w, cx| f(w, cx));
            if i == 0 {
                t = t.bg(p.inset).child(b.label);
            } else {
                t = t.child(div().size(px(28.)).rounded(px(14.)).bg(d));
            }
            if i == self.pick {
                t = t.border_2().border_color(p.fg).child(
                    div()
                        .absolute()
                        .top(px(7.))
                        .right(px(7.))
                        .size(px(20.))
                        .rounded(px(10.))
                        .bg(hex("FFFFFF"))
                        .text_color(hex("111113"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .child("✓"),
                );
            }
            grid = grid.child(t);
        }
        let fo = fire(&self.act, "own");
        grid = grid.child(
            div()
                .id("oxbgk-own")
                .w(px(166.))
                .h(px(94.))
                .rounded(px(12.))
                .bg(p.inset)
                .border_1()
                .border_color(p.line)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .child("+")
                .child("Your own")
                .on_click(move |_, w, cx| fo(w, cx)),
        );
        let mut seg = div()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(p.inset);
        for (i, x) in Texture::ALL.iter().enumerate() {
            let f = fire(&self.act, TEX_ID[i]);
            let on = *x == self.texture;
            seg = seg.child(
                div()
                    .id(SharedString::from(format!("oxbgk-tex-{i}")))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .text_color(if on { p.fg } else { p.mute })
                    .when(on, |d| d.bg(p.sel))
                    .child(x.label())
                    .on_click(move |_, w, cx| f(w, cx)),
            );
        }
        card(self.theme, 560.)
            .child(
                div()
                    .p(px(18.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Background"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.mute)
                            .child("Sits behind the home screen. Moving pictures play too."),
                    )
                    .child(grid),
            )
            .child(
                div()
                    .px(px(18.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(p.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Texture"))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.mute)
                                    .child("Grain drawn over the picture."),
                            ),
                    )
                    .child(seg),
            )
    }
}

/// A mini window in one theme.
fn mini(s: &ThemeSwatch, w: f32) -> gpui::Div {
    let h = w * 9. / 16.;
    let mut side = div().w(relative(0.34)).flex().flex_col().gap(px(4.));
    for k in 0..4 {
        side = side.child(
            div()
                .h(px(4.))
                .w(relative(if k == 0 { 0.95 } else { 0.7 }))
                .rounded(px(2.))
                .bg(hex(s.line)),
        );
    }
    let mut pane = div()
        .flex_1()
        .rounded(px(6.))
        .bg(hex(s.pane))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(relative(0.62))
                .h(px(h * 0.16))
                .rounded(px(4.))
                .bg(hex(s.block)),
        );
    if s.key == "contrast" {
        pane = pane.border_1().border_color(hex(s.line));
    }
    div()
        .w(px(w))
        .h(px(h))
        .p(px(7.))
        .flex()
        .gap(px(8.))
        .rounded(px(10.))
        .bg(hex(s.side))
        .child(side)
        .child(pane)
}

/// `theme-grid` (Theme Selector – Theme grid): eight swatches, the font size row and a sample.
#[derive(IntoElement)]
pub struct ThemeGridEl {
    pick: usize,
    font: usize,
    device_dark: bool,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for ThemeGridEl {
    fn default() -> Self {
        Self {
            pick: 0,
            font: 1,
            device_dark: true,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl ThemeGridEl {
    /// The picked swatch (index into `swatches()`).
    pub fn pick(mut self, i: usize) -> Self {
        self.pick = i;
        self
    }
    /// The font size (index into `font_sizes()`).
    pub fn font(mut self, i: usize) -> Self {
        self.font = i;
        self
    }
    /// What System follows.
    pub fn device_dark(mut self, d: bool) -> Self {
        self.device_dark = d;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `theme-<i>`, `font` (the host opens its menu).
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for ThemeGridEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let sws = swatches();
        let fonts = font_sizes();
        let fi = self.font.min(fonts.len() - 1);
        let mut grid = div().flex().flex_wrap().gap(px(10.)).mt(px(12.));
        for (i, s) in sws.iter().enumerate() {
            let f = fire(&self.act, TH_ID[i.min(7)]);
            let shown = if s.key == "system" {
                swatch_for("system", self.device_dark)
            } else {
                s.clone()
            };
            let mut fr = div()
                .rounded(px(10.))
                .border_1()
                .border_color(p.line)
                .child(mini(&shown, 128.));
            if i == self.pick {
                fr = fr.border_2().border_color(p.fg);
            }
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("oxtsg-{i}")))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(if i == self.pick { p.fg } else { p.mute })
                    .child(fr)
                    .child(s.label)
                    .on_click(move |_, w, cx| f(w, cx)),
            );
        }
        let s = swatch_for(sws[self.pick.min(7)].key, self.device_dark);
        let ff = fire(&self.act, "font");
        card(self.theme, 600.)
            .child(
                div()
                    .p(px(18.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Theme"))
                    .child(grid),
            )
            .child(
                div()
                    .px(px(18.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(p.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Font size"))
                    .child(
                        div()
                            .id("oxtsg-font")
                            .w(px(220.))
                            .h(px(38.))
                            .px(px(12.))
                            .rounded(px(10.))
                            .bg(p.card2)
                            .border_1()
                            .border_color(p.line)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(fonts[fi].label)
                            .child("⌄")
                            .on_click(move |_, w, cx| ff(w, cx)),
                    ),
            )
            .child(
                div()
                    .mx(px(18.))
                    .mb(px(16.))
                    .p(px(8.))
                    .rounded(px(12.))
                    .bg(hex(s.side))
                    .text_color(hex(s.fg))
                    .text_size(px(fonts[fi].px as f32))
                    .flex()
                    .gap(px(8.))
                    .child(div().w(px(110.)).text_color(hex(s.mute)).child("Today"))
                    .child(
                        div()
                            .flex_1()
                            .p(px(12.))
                            .rounded(px(9.))
                            .bg(hex(s.pane))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(s.label))
                            .child(
                                div()
                                    .text_color(hex(s.mute))
                                    .child("Three runs finished while you were away."),
                            ),
                    ),
            )
    }
}

/// `theme-split` (Theme Selector – Theme split): two themes over one window, a divider at `split`.
#[derive(IntoElement)]
pub struct ThemeSplitEl {
    current: &'static str,
    candidate: &'static str,
    split: f64,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for ThemeSplitEl {
    fn default() -> Self {
        Self {
            current: "light",
            candidate: "midnight",
            split: 50.,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl ThemeSplitEl {
    /// The two themes (keys).
    pub fn themes(mut self, current: &'static str, candidate: &'static str) -> Self {
        self.current = current;
        self.candidate = candidate;
        self
    }
    /// Divider position in %.
    pub fn split(mut self, v: f64) -> Self {
        self.split = split_clamp(v);
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `cand-<i>`, `apply`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for ThemeSplitEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let a = swatch_for(self.current, false);
        let b = swatch_for(self.candidate, true);
        let w: f32 = 526.;
        let left = w * (self.split as f32) / 100.;
        let half = |s: &ThemeSwatch, wd: f32| {
            div()
                .w(px(wd))
                .h_full()
                .bg(hex(s.pane))
                .text_color(hex(s.fg))
                .p(px(14.))
                .overflow_hidden()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(s.label))
                .child(div().text_color(hex(s.mute)).child("Release notes"))
        };
        let mut dots = div().flex().gap(px(6.));
        for (i, s) in swatches().iter().skip(1).enumerate() {
            let f = fire(&self.act, CAND_ID[i.min(7)]);
            let mut d = div()
                .id(SharedString::from(format!("oxtpv-{i}")))
                .size(px(22.))
                .rounded(px(11.))
                .bg(hex(s.pane))
                .border_1()
                .border_color(p.line)
                .on_click(move |_, w, cx| f(w, cx));
            if s.key == b.key {
                d = d.border_2().border_color(p.fg);
            }
            dots = dots.child(d);
        }
        let fa = fire(&self.act, "apply");
        card(self.theme, 560.)
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Compare themes"),
                    )
                    .child(dots),
            )
            .child(
                div()
                    .mt(px(10.))
                    .h(px(220.))
                    .rounded(px(12.))
                    .overflow_hidden()
                    .flex()
                    .child(half(&a, left))
                    .child(div().w(px(2.)).h_full().bg(hex("FFFFFF")))
                    .child(half(&b, w - left)),
            )
            .child(
                div().flex().justify_end().mt(px(12.)).child(
                    div()
                        .id("oxtpv-apply")
                        .h(px(32.))
                        .px(px(14.))
                        .rounded(px(16.))
                        .bg(p.fg)
                        .text_color(p.card)
                        .flex()
                        .items_center()
                        .child(format!("Use {}", b.label))
                        .on_click(move |_, w, cx| fa(w, cx)),
                ),
            )
    }
}

/// `accent-density` (Theme Selector – Accent and density): accent, density and corners beside a
/// settings sample.
#[derive(IntoElement)]
pub struct AccentDensityEl {
    accent: usize,
    density: usize,
    corner: usize,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for AccentDensityEl {
    fn default() -> Self {
        Self {
            accent: 1,
            density: 1,
            corner: 1,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl AccentDensityEl {
    /// The choices (indices into `accents()`, `densities()`, `corners()`).
    pub fn picks(mut self, accent: usize, density: usize, corner: usize) -> Self {
        self.accent = accent;
        self.density = density;
        self.corner = corner;
        self
    }
    /// Light or dark.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `acc-<i>`, `den-<i>`, `cor-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for AccentDensityEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let acs = accents();
        let ds = densities();
        let cs = corners();
        let ac = hex(acs[self.accent.min(5)].hex);
        let d = ds[self.density.min(2)].clone();
        let r = cs[self.corner.min(2)].2 as f32;
        let mut dots = div().flex().gap(px(8.));
        for (i, a) in acs.iter().enumerate() {
            let f = fire(&self.act, ACC_ID[i]);
            let mut x = div()
                .id(SharedString::from(format!("oxadn-a{i}")))
                .size(px(24.))
                .rounded(px(12.))
                .bg(hex(a.hex))
                .on_click(move |_, w, cx| f(w, cx));
            if i == self.accent {
                x = x.border_2().border_color(p.fg);
            }
            dots = dots.child(x);
        }
        let seg = |labels: Vec<&'static str>, on: usize, ids: &[&'static str; 3], tag: &str| {
            let mut s = div()
                .flex()
                .gap(px(2.))
                .p(px(3.))
                .rounded(px(10.))
                .bg(p.inset);
            for (i, l) in labels.into_iter().enumerate() {
                let f = fire(&self.act, ids[i]);
                s = s.child(
                    div()
                        .id(SharedString::from(format!("oxadn-{tag}{i}")))
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .text_size(px(12.))
                        .text_color(if i == on { p.fg } else { p.mute })
                        .when(i == on, |x| x.bg(p.sel))
                        .child(l)
                        .on_click(move |_, w, cx| f(w, cx)),
                );
            }
            s
        };
        let mut pv = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(d.gap as f32))
            .p(px(12.))
            .rounded(px(r + 4.))
            .bg(p.inset);
        for (i, t) in ["Notifications", "Sounds", "Auto-save"].iter().enumerate() {
            let on = i != 1;
            pv = pv.child(
                div()
                    .h(px(d.row as f32))
                    .px(px(d.pad as f32))
                    .rounded(px(r))
                    .bg(p.card)
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(i == 0, |x| x.border_1().border_color(ac))
                    .child(*t)
                    .child(div().w(px(34.)).h(px(20.)).rounded(px(10.)).bg(if on {
                        ac
                    } else {
                        p.off
                    })),
            );
        }
        pv = pv.child(
            div().flex().justify_end().child(
                div()
                    .h(px(30.))
                    .px(px(14.))
                    .rounded(px(r))
                    .bg(ac)
                    .text_color(hex("FFFFFF"))
                    .flex()
                    .items_center()
                    .child("Save"),
            ),
        );
        card(self.theme, 600.)
            .p(px(18.))
            .flex()
            .gap(px(18.))
            .child(
                div()
                    .w(px(200.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child("Accent")
                    .child(dots)
                    .child("Density")
                    .child(seg(
                        ds.iter().map(|x| x.label).collect(),
                        self.density,
                        &DEN_ID,
                        "d",
                    ))
                    .child("Corners")
                    .child(seg(
                        cs.iter().map(|x| x.1).collect(),
                        self.corner,
                        &COR_ID,
                        "c",
                    )),
            )
            .child(pv)
    }
}

fn seg3(
    theme: &Theme,
    act: &Option<Act>,
    labels: &[&'static str],
    on: usize,
    ids: &[&'static str],
    tag: &str,
) -> gpui::Stateful<gpui::Div> {
    let p = th_pal(theme);
    let mut s = div()
        .id(SharedString::from(format!("oxseg-{tag}")))
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(11.))
        .bg(p.inset);
    for (i, l) in labels.iter().enumerate() {
        let f = fire(act, ids[i.min(ids.len() - 1)]);
        s = s.child(
            div()
                .id(SharedString::from(format!("oxseg-{tag}{i}")))
                .h(px(28.))
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .text_size(px(13.))
                .text_color(if i == on { p.fg } else { p.mute })
                .when(i == on, |x| x.bg(p.sel))
                .child(*l)
                .on_click(move |_, w, cx| f(w, cx)),
        );
    }
    s
}

/// `theme-schedule` (Theme Selector – Theme schedule): mode, a 24-hour strip and a sample.
#[derive(IntoElement)]
pub struct ThemeScheduleEl {
    mode: usize,
    from: u32,
    to: u32,
    at: u32,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for ThemeScheduleEl {
    fn default() -> Self {
        Self {
            mode: 3,
            from: 420,
            to: 1140,
            at: 1080,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl ThemeScheduleEl {
    /// Mode (index into `sched_modes()`).
    pub fn mode(mut self, i: usize) -> Self {
        self.mode = i;
        self
    }
    /// Light window and previewed time, in minutes after midnight.
    pub fn hours(mut self, from: u32, to: u32, at: u32) -> Self {
        self.from = from;
        self.to = to;
        self.at = at;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `mode-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for ThemeScheduleEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let modes = sched_modes();
        let mi = self.mode.min(modes.len() - 1);
        let mk = modes[mi].0;
        let (f, t) = if mk == "sun" {
            SUN
        } else {
            (self.from, self.to)
        };
        let light = sched_light(mk, self.at, f, t);
        let s = if light {
            swatch_for("light", false)
        } else {
            swatch_for("dark", true)
        };
        let labels: Vec<&'static str> = modes.iter().map(|m| m.1).collect();
        let w: f32 = 522.;
        let x = |m: u32| w * m as f32 / 1440.;
        let mut strip = div()
            .relative()
            .w(px(w))
            .h(px(34.))
            .rounded(px(9.))
            .bg(p.inset)
            .border_1()
            .border_color(p.line)
            .overflow_hidden();
        if mk != "dark" {
            let (a, b) = if mk == "light" { (0, 1440) } else { (f, t) };
            if a <= b {
                strip = strip.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(x(a)))
                        .w(px(x(b - a)))
                        .bg(p.sel),
                );
            } else {
                strip = strip
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(x(b)))
                            .bg(p.sel),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(x(a)))
                            .w(px(w - x(a)))
                            .bg(p.sel),
                    );
            }
        }
        strip = strip.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(x(self.at)))
                .w(px(2.))
                .bg(p.fg),
        );
        card(self.theme, 560.)
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Light and dark"),
                    )
                    .child(seg3(self.theme, &self.act, &labels, mi, &MODE_ID, "m")),
            )
            .child(div().text_size(px(13.)).text_color(p.fg2).child(format!(
                "Light {}–{}",
                fmt_hm(f),
                fmt_hm(t)
            )))
            .child(strip)
            .child(
                div()
                    .w(px(180.))
                    .h(px(100.))
                    .p(px(8.))
                    .rounded(px(12.))
                    .bg(hex(s.side))
                    .text_color(hex(s.fg))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(hex(s.mute))
                            .child(fmt_hm(self.at)),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .p(px(10.))
                            .rounded(px(8.))
                            .bg(hex(s.pane))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if light { "Light" } else { "Dark" }),
                    ),
            )
    }
}

/// `type-scale` (Theme Selector – Type scale): family, size steps, spacing and a reading sample.
#[derive(IntoElement)]
pub struct TypeScaleEl {
    family: usize,
    step: usize,
    spacing: usize,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for TypeScaleEl {
    fn default() -> Self {
        Self {
            family: 0,
            step: 3,
            spacing: 1,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl TypeScaleEl {
    /// Family, size step and spacing (indices).
    pub fn picks(mut self, family: usize, step: usize, spacing: usize) -> Self {
        self.family = family;
        self.step = step;
        self.spacing = spacing;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `fam-<i>`, `smaller`, `larger`, `sp-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for TypeScaleEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let fams = type_families();
        let sps = type_spacing();
        let fi = self.family.min(fams.len() - 1);
        let si = self.spacing.min(sps.len() - 1);
        let px_ = TYPE_STEPS[self.step.min(TYPE_STEPS.len() - 1)];
        let lh = sps[si].2 as f32;
        let cpl = chars_per_line(520., px_, fams[fi].0);
        let fl: Vec<&'static str> = fams.iter().map(|f| f.1).collect();
        let sl: Vec<&'static str> = sps.iter().map(|f| f.1).collect();
        let fs = fire(&self.act, "smaller");
        let fb = fire(&self.act, "larger");
        let btn = |id: &'static str, t: &'static str| {
            div()
                .id(id)
                .size(px(30.))
                .rounded(px(9.))
                .border_1()
                .border_color(p.line)
                .bg(p.card2)
                .flex()
                .items_center()
                .justify_center()
                .child(t)
        };
        card(self.theme, 560.)
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .items_center()
                    .child(seg3(self.theme, &self.act, &fl, fi, &FAM_ID, "f"))
                    .child(btn("oxtys-smaller", "A").on_click(move |_, w, cx| fs(w, cx)))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(format!("{px_} px")),
                    )
                    .child(btn("oxtys-larger", "A").on_click(move |_, w, cx| fb(w, cx)))
                    .child(seg3(self.theme, &self.act, &sl, si, &SP_ID, "s")),
            )
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(p.inset)
                    .text_size(px(px_ as f32))
                    .line_height(relative(lh))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("After hours"))
                    .child(div().text_color(p.fg2).child(
                        "Evening reading should feel easy. Pick a family, nudge the size until a line sits comfortably under your eye, and give the lines a little room to breathe.",
                    )),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.mute)
                    .child(format!("About {cpl} characters a line")),
            )
    }
}

/// `light-playground` (Theme Selector – Light playground): a lamp and the shadows it casts.
#[derive(IntoElement)]
pub struct LightPlaygroundEl {
    x: f64,
    y: f64,
    strength: f64,
    theme: &'static Theme,
}

impl Default for LightPlaygroundEl {
    fn default() -> Self {
        Self {
            x: 26.,
            y: 18.,
            strength: 60.,
            theme: &Theme::DARK,
        }
    }
}

impl LightPlaygroundEl {
    /// Lamp position in % and shadow strength (0–100).
    pub fn lamp(mut self, x: f64, y: f64, strength: f64) -> Self {
        self.x = lamp_clamp(x);
        self.y = lamp_clamp(y);
        self.strength = strength;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
}

impl RenderOnce for LightPlaygroundEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let (w, h) = (522f32, 240f32);
        let (dx, dy, bl) = lamp_shadow(self.x, self.y, 34., 58., self.strength);
        let shadow = gpui::BoxShadow {
            color: gpui::hsla(0., 0., 0., 0.12 + self.strength as f32 / 100. * 0.3),
            offset: gpui::point(px(dx as f32), px(dy as f32)),
            blur_radius: px(bl as f32),
            spread_radius: px(0.),
            inset: false,
        };
        let lx = w * self.x as f32 / 100.;
        let ly = h * self.y as f32 / 100.;
        card(self.theme, 560.)
            .p(px(18.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Light playground"),
            )
            .child(
                div()
                    .relative()
                    .mt(px(12.))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(14.))
                    .bg(p.inset)
                    .border_1()
                    .border_color(p.line)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left(px(w * 0.08))
                            .top(px(h * 0.3))
                            .w(px(w * 0.52))
                            .p(px(14.))
                            .rounded(px(14.))
                            .bg(p.card)
                            .border_1()
                            .border_color(p.line)
                            .shadow(vec![shadow])
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Morning run"))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child("Four checks passed, one waits for you."),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(lx - 15.))
                            .top(px(ly - 15.))
                            .size(px(30.))
                            .rounded(px(15.))
                            .bg(p.fg),
                    ),
            )
    }
}

/// `app-icon-picker` (Theme Selector – App icon): six icons and the style row.
#[derive(IntoElement)]
pub struct AppIconPickerEl {
    pick: usize,
    style: usize,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for AppIconPickerEl {
    fn default() -> Self {
        Self {
            pick: 0,
            style: 0,
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl AppIconPickerEl {
    /// The icon and style (indices into `app_icons()` and `icon_styles()`).
    pub fn picks(mut self, icon: usize, style: usize) -> Self {
        self.pick = icon;
        self.style = style;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `icon-<i>`, `style-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for AppIconPickerEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let styles = icon_styles();
        let si = self.style.min(styles.len() - 1);
        let dark = styles[si].0 != "color";
        let mut grid = div().flex().gap(px(8.)).mt(px(14.));
        for (i, ic) in app_icons().iter().enumerate() {
            let f = fire(&self.act, ICON_ID[i.min(5)]);
            let (ground, mark) = if dark {
                (hex("111113"), hex(ic.from))
            } else {
                (hex(ic.from), hex(ic.mark))
            };
            let mut t = div()
                .id(SharedString::from(format!("oxaip-{i}")))
                .w(px(80.))
                .p(px(8.))
                .rounded(px(14.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(p.mute)
                .child(
                    div()
                        .size(px(52.))
                        .rounded(px(13.))
                        .bg(ground)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .size(px(24.))
                                .rounded(px(12.))
                                .border_2()
                                .border_color(mark),
                        ),
                )
                .child(ic.label)
                .on_click(move |_, w, cx| f(w, cx));
            if i == self.pick {
                t = t.bg(p.sel).text_color(p.fg);
            }
            grid = grid.child(t);
        }
        let labels: Vec<&'static str> = styles.iter().map(|s| s.1).collect();
        card(self.theme, 560.)
            .p(px(18.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("App icon"))
                    .child(seg3(self.theme, &self.act, &labels, si, &STYLE_ID, "st")),
            )
            .child(grid)
    }
}

/// `display-comfort` (Theme Selector – Display comfort): four switches beside a sample.
#[derive(IntoElement)]
pub struct DisplayComfortEl {
    on: Vec<bool>,
    act: Option<Act>,
    theme: &'static Theme,
}

impl Default for DisplayComfortEl {
    fn default() -> Self {
        Self {
            on: vec![false; 4],
            act: None,
            theme: &Theme::DARK,
        }
    }
}

impl DisplayComfortEl {
    /// The switches, in `comfort_opts()` order.
    pub fn on(mut self, v: Vec<bool>) -> Self {
        self.on = v;
        self
    }
    /// Light or dark chrome.
    pub fn theme(mut self, t: &'static Theme) -> Self {
        self.theme = t;
        self
    }
    /// `comfort-<i>`.
    pub fn on_act(mut self, a: Act) -> Self {
        self.act = Some(a);
        self
    }
}

impl RenderOnce for DisplayComfortEl {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let p = th_pal(self.theme);
        let mut on = self.on.clone();
        on.resize(4, false);
        let mut list = div().flex_1().flex().flex_col().child(
            div()
                .flex()
                .justify_between()
                .pb(px(6.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Comfort"))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.mute)
                        .child(comfort_said(&on)),
                ),
        );
        for (i, (_, l, d)) in comfort_opts().into_iter().enumerate() {
            let f = fire(&self.act, COMFORT_ID[i]);
            list = list.child(
                div()
                    .id(SharedString::from(format!("oxdcf-{i}")))
                    .flex()
                    .justify_between()
                    .items_center()
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.line)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(l)
                            .child(div().text_size(px(12.)).text_color(p.mute).child(d)),
                    )
                    .child(div().w(px(34.)).h(px(20.)).rounded(px(10.)).bg(if on[i] {
                        p.fg
                    } else {
                        p.off
                    }))
                    .on_click(move |_, w, cx| f(w, cx)),
            );
        }
        let bold = on[3];
        card(self.theme, 600.)
            .p(px(18.))
            .flex()
            .gap(px(16.))
            .child(list)
            .child(
                div()
                    .w(px(240.))
                    .p(px(12.))
                    .rounded(px(14.))
                    .bg(p.inset)
                    .border_1()
                    .border_color(if on[0] { p.fg } else { p.line })
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(
                        div()
                            .p(px(12.))
                            .rounded(px(12.))
                            .bg(p.card)
                            .child(
                                div()
                                    .font_weight(if bold {
                                        FontWeight::EXTRA_BOLD
                                    } else {
                                        FontWeight::SEMIBOLD
                                    })
                                    .child("Deploy preview"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(if on[0] { p.fg } else { p.mute })
                                    .child("Building the site, step 3 of 5."),
                            ),
                    ),
            )
    }
}
