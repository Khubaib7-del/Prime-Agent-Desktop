//! The Prime theme in prime-ui-tokens terms: The kit's dark and light themes with the surface ladder
//! sampled from the MiniMax reference (docs/plan/M1-pui-minimax-shell.md §1). Monochrome: the
//! only colour left is diff green / red and status tones, which stay the kit's.

use gpui::Hsla;
use prime_ui_tokens::{Color, ColorRole, Theme};

const fn with(mut theme: Theme, overrides: &[(ColorRole, Color)]) -> Theme {
    let mut i = 0;
    while i < overrides.len() {
        theme.colors[overrides[i].0 as usize] = overrides[i].1;
        i += 1;
    }
    theme
}

/// Prime dark (default). Window and sidebar `#161616`, conversation `#1a1a1a`, raised `#252525`,
/// card / hover `#2e2e2e`, the strip below the composer `#131313`.
pub static PRIME_DARK: Theme = {
    let mut t = with(
        Theme::DARK,
        &[
            (ColorRole::BgBase, Color::rgb(0x16, 0x16, 0x16)),
            (ColorRole::SurfaceSunken, Color::rgb(0x13, 0x13, 0x13)),
            (ColorRole::SurfaceBase, Color::rgb(0x1a, 0x1a, 0x1a)),
            (ColorRole::SurfaceRaised, Color::rgb(0x25, 0x25, 0x25)),
            (ColorRole::SurfaceOverlay, Color::rgb(0x2e, 0x2e, 0x2e)),
            (ColorRole::SurfaceHover, Color::rgba(255, 255, 255, 0.055)),
            (ColorRole::SurfacePressed, Color::rgba(255, 255, 255, 0.09)),
            (ColorRole::SurfaceSelected, Color::rgb(0x25, 0x25, 0x25)),
            (ColorRole::FgDefault, Color::rgb(0xec, 0xec, 0xec)),
            (ColorRole::FgMuted, Color::rgba(236, 236, 236, 0.62)),
            (ColorRole::FgSubtle, Color::rgba(236, 236, 236, 0.42)),
            (ColorRole::BorderSubtle, Color::rgba(255, 255, 255, 0.06)),
            (ColorRole::BorderDefault, Color::rgba(255, 255, 255, 0.1)),
            (ColorRole::CodeInlineBg, Color::rgb(0x25, 0x25, 0x25)),
            (ColorRole::BubbleUser, Color::rgb(0x25, 0x25, 0x25)),
        ],
    );
    t.name = "prime-dark";
    t
};

/// Prime light. Window `#f9f9f9`, conversation `#fdfdfd`, raised white with a hairline,
/// card / hover `#f2f2f2`.
pub static PRIME_LIGHT: Theme = {
    let mut t = with(
        Theme::LIGHT,
        &[
            (ColorRole::BgBase, Color::rgb(0xf9, 0xf9, 0xf9)),
            (ColorRole::SurfaceSunken, Color::rgb(0xf4, 0xf4, 0xf4)),
            (ColorRole::SurfaceBase, Color::rgb(0xfd, 0xfd, 0xfd)),
            (ColorRole::SurfaceRaised, Color::rgb(0xff, 0xff, 0xff)),
            (ColorRole::SurfaceOverlay, Color::rgb(0xf2, 0xf2, 0xf2)),
            (ColorRole::SurfaceHover, Color::rgba(0, 0, 0, 0.04)),
            (ColorRole::SurfacePressed, Color::rgba(0, 0, 0, 0.07)),
            (ColorRole::SurfaceSelected, Color::rgb(0xee, 0xee, 0xee)),
            (ColorRole::FgDefault, Color::rgb(0x16, 0x16, 0x16)),
            (ColorRole::FgMuted, Color::rgba(22, 22, 22, 0.62)),
            (ColorRole::FgSubtle, Color::rgba(22, 22, 22, 0.42)),
            (ColorRole::BorderSubtle, Color::rgba(0, 0, 0, 0.06)),
            (ColorRole::BorderDefault, Color::rgba(0, 0, 0, 0.1)),
            (ColorRole::CodeInlineBg, Color::rgb(0xf2, 0xf2, 0xf2)),
            (ColorRole::BubbleUser, Color::rgb(0xf2, 0xf2, 0xf2)),
        ],
    );
    t.name = "prime-light";
    t
};

/// A token colour as GPUI's colour.
pub fn role(theme: &'static Theme, role: ColorRole) -> Hsla {
    prime_ui::hsla(theme.color(role))
}

/// The colours the shell reads every frame, resolved once per theme.
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub theme: &'static Theme,
    pub dark: bool,
    pub window: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub card: Hsla,
    pub strip: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub hairline: Hsla,
    pub border: Hsla,
    pub selection: Hsla,
    pub link: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub bubble_user: Hsla,
    pub code_inline_bg: Hsla,
    pub add: Hsla,
    pub del: Hsla,
    pub add_bg: Hsla,
    pub del_bg: Hsla,
}

impl Palette {
    /// Resolve `theme`.
    pub fn new(theme: &'static Theme) -> Self {
        let r = |x| role(theme, x);
        Self {
            theme,
            dark: theme.name != "prime-light",
            window: r(ColorRole::BgBase),
            surface: r(ColorRole::SurfaceBase),
            raised: r(ColorRole::SurfaceRaised),
            card: r(ColorRole::SurfaceOverlay),
            strip: r(ColorRole::SurfaceSunken),
            hover: r(ColorRole::SurfaceHover),
            pressed: r(ColorRole::SurfacePressed),
            fg: r(ColorRole::FgDefault),
            muted: r(ColorRole::FgMuted),
            subtle: r(ColorRole::FgSubtle),
            hairline: r(ColorRole::BorderSubtle),
            border: r(ColorRole::BorderDefault),
            selection: r(ColorRole::Selection),
            link: r(ColorRole::Link),
            accent: r(ColorRole::AccentSolid),
            on_accent: r(ColorRole::FgOnAccent),
            success: r(ColorRole::StatusSuccessFg),
            danger: r(ColorRole::StatusDangerFg),
            danger_bg: r(ColorRole::StatusDangerBg),
            warning: r(ColorRole::StatusWarningFg),
            warning_bg: r(ColorRole::StatusWarningBg),
            bubble_user: r(ColorRole::BubbleUser),
            code_inline_bg: r(ColorRole::CodeInlineBg),
            add: r(ColorRole::DiffAddFg),
            del: r(ColorRole::DiffDelFg),
            add_bg: r(ColorRole::DiffAddBg),
            del_bg: r(ColorRole::DiffDelBg),
        }
    }

    /// This palette with `accent` (Settings › Appearance) in place of the theme's own.
    pub fn with_accent(mut self, accent: crate::prefs::Accent) -> Self {
        if let Some(hex) = accent.hex() {
            self.accent = gpui::rgb(hex).into();
            self.on_accent = gpui::rgb(if accent.dark_text() { 0x161616 } else { 0xffffff }).into();
        }
        self
    }

    /// Prime dark.
    pub fn dark() -> Self {
        Self::new(&PRIME_DARK)
    }

    /// Prime light.
    pub fn light() -> Self {
        Self::new(&PRIME_LIGHT)
    }
}

/// Monospace family present on every Windows install (JetBrains Mono, which the kit parts ask
/// for, is not).
pub const MONO: &str = "Consolas";

/// Radii (px), estimated from the reference frames.
pub mod radius {
    pub const COMPOSER: f32 = 16.;
    pub const CARD: f32 = 14.;
    pub const MENU: f32 = 12.;
    pub const ROW: f32 = 10.;
    pub const CHIP: f32 = 8.;
}

/// Type sizes (px).
pub mod text {
    pub const BODY: f32 = 15.;
    pub const UI: f32 = 13.5;
    pub const SMALL: f32 = 12.5;
    pub const FOOTNOTE: f32 = 12.;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_step_in_lightness_without_borders() {
        let d = &PRIME_DARK;
        assert_eq!(d.color(ColorRole::BgBase).hex(), *b"#161616");
        assert_eq!(d.color(ColorRole::SurfaceBase).hex(), *b"#1A1A1A");
        assert_eq!(d.color(ColorRole::SurfaceRaised).hex(), *b"#252525");
        assert_eq!(PRIME_LIGHT.color(ColorRole::BgBase).hex(), *b"#F9F9F9");
        // Status and diff colours stay the kit's.
        assert_eq!(
            d.color(ColorRole::DiffAddFg),
            Theme::DARK.color(ColorRole::DiffAddFg)
        );
    }
}
