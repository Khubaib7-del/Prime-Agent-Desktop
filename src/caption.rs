//! The window's own caption buttons (minimise, maximise / restore, close), drawn in the app's
//! top bar instead of an OS caption strip, the way MiniMax Code does it.
//!
//! On Windows the window opens with `TitlebarOptions::appears_transparent`, so GPUI drops the
//! system caption and answers `WM_NCHITTEST` from the app's [`WindowControlArea`]s: these
//! buttons report `HTMINBUTTON` / `HTMAXBUTTON` / `HTCLOSE` (Windows itself runs them, and
//! hovering maximise shows the Windows 11 snap layouts), and the top bar's empty space reports
//! `HTCAPTION` (drag, double-click to maximise or restore, Aero snap). GPUI also keeps the
//! client area on screen when maximised. Elsewhere the OS keeps its own decorations and nothing
//! is drawn here.

use gpui::{
    Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement as _, Styled,
    Window, WindowControlArea, div, prelude::FluentBuilder as _, px, svg,
};

use crate::theme::Palette;

/// One button's hit area: Windows 11's 46 px width, as tall as the app's title strip (MiniMax's
/// buttons fill its strip, about 40 px).
pub const BUTTON_W: f32 = 46.;
pub const BUTTON_H: f32 = 40.;
/// The three buttons side by side: the room the top bar keeps free at its right end.
pub const WIDTH: f32 = 3. * BUTTON_W;
/// Glyph size: a 10 px line drawing, 1 px stroke.
const GLYPH: f32 = 10.;

/// The Windows 11 close-button hover red (#C42B1C) and its pressed tone.
const CLOSE_HOVER: u32 = 0xC42B1C;
const CLOSE_PRESSED: u32 = 0xB0281A;

/// True where the app draws its own caption (the OS caption is hidden).
pub const fn custom() -> bool {
    cfg!(target_os = "windows")
}

/// A caption button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl Caption {
    /// The row left to right; the middle button restores when the window is maximised.
    pub fn row(maximized: bool) -> [Caption; 3] {
        [
            Caption::Minimize,
            if maximized { Caption::Restore } else { Caption::Maximize },
            Caption::Close,
        ]
    }

    /// What the OS does with a press on it.
    pub fn area(self) -> WindowControlArea {
        match self {
            Caption::Minimize => WindowControlArea::Min,
            Caption::Maximize | Caption::Restore => WindowControlArea::Max,
            Caption::Close => WindowControlArea::Close,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Caption::Minimize => "caption-minimize",
            Caption::Maximize => "caption-maximize",
            Caption::Restore => "caption-restore",
            Caption::Close => "caption-close",
        }
    }

    /// The glyph asset (assets/chrome/).
    pub fn glyph(self) -> &'static str {
        match self {
            Caption::Minimize => "chrome/caption-minimize.svg",
            Caption::Maximize => "chrome/caption-maximize.svg",
            Caption::Restore => "chrome/caption-restore.svg",
            Caption::Close => "chrome/caption-close.svg",
        }
    }

    /// Hover and pressed fills: the Windows red for close, the shell's quiet hover otherwise.
    pub fn fills(self, p: Palette) -> (Hsla, Hsla) {
        match self {
            Caption::Close => (gpui::rgb(CLOSE_HOVER).into(), gpui::rgb(CLOSE_PRESSED).into()),
            _ => (p.hover, p.pressed),
        }
    }
}

/// The three buttons, `WIDTH` x `BUTTON_H`, transparent over whatever bar they sit on. Place it
/// at the window's top-right corner.
pub fn controls(window: &Window, p: Palette) -> impl IntoElement {
    let mut row = div().flex().flex_none().h(px(BUTTON_H)).w(px(WIDTH));
    for caption in Caption::row(window.is_maximized()) {
        let (hover, pressed) = caption.fills(p);
        let close = caption == Caption::Close;
        let glyph = |color: Hsla| svg().path(caption.glyph()).size(px(GLYPH)).flex_none().text_color(color);
        row = row.child(
            div()
                .id(caption.id())
                .group(caption.id())
                .w(px(BUTTON_W))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                // Blocks the drag area behind it, so the hit test sees the button.
                .occlude()
                .window_control_area(caption.area())
                .hover(move |b| b.bg(hover))
                .active(move |b| b.bg(pressed))
                .child(
                    div()
                        .relative()
                        .size(px(GLYPH))
                        .child(glyph(p.muted).absolute())
                        // Close turns its glyph white on red; the others keep theirs.
                        .when(close, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .size_full()
                                    .invisible()
                                    .group_hover(caption.id(), |s| s.visible())
                                    .child(glyph(gpui::white())),
                            )
                        }),
                ),
        );
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn middle_button_restores_when_maximised() {
        assert_eq!(Caption::row(false)[1], Caption::Maximize);
        assert_eq!(Caption::row(true)[1], Caption::Restore);
        assert_eq!(Caption::row(true)[0], Caption::Minimize);
        assert_eq!(Caption::row(true)[2], Caption::Close);
    }

    #[test]
    fn buttons_map_to_the_os_hit_areas() {
        // Maximise and restore are both HTMAXBUTTON, which is what brings up snap layouts.
        assert_eq!(Caption::Maximize.area(), WindowControlArea::Max);
        assert_eq!(Caption::Restore.area(), WindowControlArea::Max);
        assert_eq!(Caption::Minimize.area(), WindowControlArea::Min);
        assert_eq!(Caption::Close.area(), WindowControlArea::Close);
    }

    #[test]
    fn close_hovers_red_and_the_rest_stay_quiet() {
        let p = Palette::dark();
        let (hover, _) = Caption::Close.fills(p);
        let red = hover.to_rgb();
        assert!(red.r > 0.7 && red.g < 0.25 && red.b < 0.2);
        assert_eq!(Caption::Minimize.fills(p).0, p.hover);
    }

    #[test]
    fn glyphs_ship_with_the_app() {
        use gpui::AssetSource;
        for caption in [Caption::Minimize, Caption::Maximize, Caption::Restore, Caption::Close] {
            assert!(crate::assets::Assets.load(caption.glyph()).unwrap().is_some());
        }
        assert_eq!(WIDTH, 138.);
    }
}
