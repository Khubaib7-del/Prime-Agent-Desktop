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

/// Prime graphite dark (default). Sidebar `#171718`, conversation `#1E1E1E`, raised `#27272A`,
/// card/overlay `#2E2E32`, sunken well `#111112`.
pub static PRIME_DARK: Theme = {
    let mut t = with(
        Theme::DARK,
        &[
            (ColorRole::BgBase, Color::rgb(0x17, 0x17, 0x18)),
            (ColorRole::SurfaceSunken, Color::rgb(0x11, 0x11, 0x12)),
            (ColorRole::SurfaceBase, Color::rgb(0x1e, 0x1e, 0x1e)),
            (ColorRole::SurfaceRaised, Color::rgb(0x27, 0x27, 0x2a)),
            (ColorRole::SurfaceOverlay, Color::rgb(0x2e, 0x2e, 0x32)),
            (ColorRole::SurfaceHover, Color::rgba(255, 255, 255, 0.06)),
            (ColorRole::SurfacePressed, Color::rgba(255, 255, 255, 0.10)),
            (ColorRole::SurfaceSelected, Color::rgb(0x27, 0x27, 0x2a)),
            (ColorRole::FgDefault, Color::rgb(0xd8, 0xd8, 0xdc)),
            (ColorRole::FgMuted, Color::rgb(0xae, 0xae, 0xb8)),
            (ColorRole::FgSubtle, Color::rgb(0x96, 0x96, 0x9e)),
            (ColorRole::BorderSubtle, Color::rgba(255, 255, 255, 0.07)),
            (ColorRole::BorderDefault, Color::rgba(255, 255, 255, 0.11)),
            (ColorRole::CodeInlineBg, Color::rgb(0x2b, 0x2b, 0x2e)),
            (ColorRole::BubbleUser, Color::rgb(0x2b, 0x2b, 0x2e)),
        ],
    );
    t.name = "prime-dark";
    t
};

/// Prime light. Window `#F5F5F6`, conversation `#FFFFFF`, raised `#FFFFFF` with hairline,
/// user bubble / inline code `#F2F2F4`.
pub static PRIME_LIGHT: Theme = {
    let mut t = with(
        Theme::LIGHT,
        &[
            (ColorRole::BgBase, Color::rgb(0xf5, 0xf5, 0xf6)),
            (ColorRole::SurfaceSunken, Color::rgb(0xf0, 0xf0, 0xf2)),
            (ColorRole::SurfaceBase, Color::rgb(0xff, 0xff, 0xff)),
            (ColorRole::SurfaceRaised, Color::rgb(0xff, 0xff, 0xff)),
            (ColorRole::SurfaceOverlay, Color::rgb(0xff, 0xff, 0xff)),
            (ColorRole::SurfaceHover, Color::rgba(0, 0, 0, 0.045)),
            (ColorRole::SurfacePressed, Color::rgba(0, 0, 0, 0.08)),
            (ColorRole::SurfaceSelected, Color::rgb(0xee, 0xee, 0xf0)),
            (ColorRole::FgDefault, Color::rgb(0x18, 0x18, 0x1b)),
            (ColorRole::FgMuted, Color::rgb(0x52, 0x52, 0x5b)),
            (ColorRole::FgSubtle, Color::rgb(0x69, 0x69, 0x73)),
            (ColorRole::BorderSubtle, Color::rgba(0, 0, 0, 0.07)),
            (ColorRole::BorderDefault, Color::rgba(0, 0, 0, 0.13)),
            (ColorRole::CodeInlineBg, Color::rgb(0xf2, 0xf2, 0xf4)),
            (ColorRole::BubbleUser, Color::rgb(0xf2, 0xf2, 0xf4)),
        ],
    );
    t.name = "prime-light";
    t
};

/// A token colour as GPUI's colour.
pub fn role(theme: &'static Theme, role: ColorRole) -> Hsla {
    prime_ui::hsla(theme.color(role))
}

/// Semantic syntax-highlighting colours derived from `prime-ui-tokens` WCAG-calibrated roles.
#[derive(Clone, Copy)]
pub struct SyntaxColors {
    pub fg: Hsla,
    pub muted: Hsla,
    pub comment: Hsla,
    pub keyword: Hsla,
    pub command: Hsla,
    pub string: Hsla,
    pub flag: Hsla,
    pub number: Hsla,
    pub path: Hsla,
    pub error: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
}

impl SyntaxColors {
    pub fn from_theme(theme: &'static Theme) -> Self {
        let r = |x| role(theme, x);
        Self {
            fg: r(ColorRole::FgDefault),
            muted: r(ColorRole::FgMuted),
            comment: r(ColorRole::FgSubtle),
            keyword: r(ColorRole::AgentViolet),
            command: r(ColorRole::AgentBlue),
            string: r(ColorRole::AgentGreen),
            flag: r(ColorRole::AgentCyan),
            number: r(ColorRole::AgentOrange),
            path: r(ColorRole::AgentYellow),
            error: r(ColorRole::StatusDangerFg),
            warning: r(ColorRole::StatusWarningFg),
            success: r(ColorRole::StatusSuccessFg),
        }
    }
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
    pub syntax: SyntaxColors,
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
            syntax: SyntaxColors::from_theme(theme),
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
        assert_eq!(d.color(ColorRole::BgBase).hex(), *b"#171718");
        assert_eq!(d.color(ColorRole::SurfaceBase).hex(), *b"#1E1E1E");
        assert_eq!(d.color(ColorRole::SurfaceRaised).hex(), *b"#27272A");
        assert_eq!(d.color(ColorRole::SurfaceOverlay).hex(), *b"#2E2E32");
        assert_eq!(PRIME_LIGHT.color(ColorRole::BgBase).hex(), *b"#F5F5F6");
        // Status and diff colours stay the token defaults.
        assert_eq!(
            d.color(ColorRole::DiffAddFg),
            Theme::DARK.color(ColorRole::DiffAddFg)
        );
    }

    #[test]
    fn foregrounds_meet_wcag_aa_on_all_primary_surfaces() {
        for theme in [&PRIME_DARK, &PRIME_LIGHT] {
            for bg_role in [
                ColorRole::SurfaceBase,
                ColorRole::SurfaceRaised,
                ColorRole::SurfaceOverlay,
            ] {
                let bg = theme.color(bg_role);
                for fg_role in [ColorRole::FgDefault, ColorRole::FgMuted, ColorRole::FgSubtle] {
                    let ratio = theme.color(fg_role).contrast_over(bg);
                    assert!(
                        ratio >= 4.5,
                        "contrast failed for {} ({:?} on {:?}): {:.2}",
                        theme.name,
                        fg_role,
                        bg_role,
                        ratio
                    );
                }
            }
        }
    }
}
