//! Popover surfaces and where they open.
//!
//! **Surface.** Every popover and menu (command palette, `@` mentions, model and `+` menus, the
//! pane's `+` menu) is one flat sheet: an opaque surface a step above the composer (#2a2a2a dark,
//! white light) inside a 1 px border. No drop shadow, no inner highlight: the user asked for
//! MiniMax's look without its shadow (2026-12-04), so the border alone separates the sheet from
//! what is under it. (The earlier frosted version approximated a blur with translucency and
//! grain; without a shadow that read as muddy, so it went too.)
//!
//! **Placement.** [`place`] puts a popover above its target (the composer) when it fits, below
//! when only that fits, and otherwise on the roomier side with its height capped to that room,
//! so a menu never covers the composer it belongs to on a small window.

use gpui::{Div, Hsla, Styled, div, px};

use crate::theme::Palette;

/// Gap between a popover and its target.
pub const GAP: f32 = 8.;
/// Least distance a popover keeps from the window edges.
pub const MARGIN: f32 = 8.;

/// The colours a popover is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// The sheet: opaque.
    pub fill: Hsla,
    /// The 1 px border.
    pub edge: Hsla,
}

/// `hex` (0xRRGGBB) at `alpha`.
fn rgba(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = gpui::rgb(hex).into();
    c.a = alpha;
    c
}

/// The popover colours for `p`'s theme.
pub fn tint(p: Palette) -> Tint {
    if p.dark {
        // #2e2e32, one step above raised #27272a so floating popovers read clearly over the composer.
        Tint { fill: rgba(0x2e2e32, 1.), edge: gpui::white().opacity(0.13) }
    } else {
        Tint { fill: gpui::white(), edge: gpui::black().opacity(0.14) }
    }
}

/// A popover surface with `radius` px corners: fill, 1 px border, no shadow. Add the popover's
/// content as children.
pub fn surface(p: Palette, radius: f32) -> Div {
    let t = tint(p);
    div()
        .relative()
        .rounded(px(radius))
        .bg(t.fill)
        .border_1()
        .border_color(t.edge)
        .overflow_hidden()
}

/// Where a popover opens relative to its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// Above the target (else below).
    pub above: bool,
    /// The popover's height cap: what it wants when that fits, else the room on that side.
    pub max_h: f32,
}

/// Places a popover that wants `want` px of height next to a target spanning `top..bottom` in a
/// window `viewport_h` px tall: above when it fits there, below when it fits only there, else on
/// the roomier side capped to the room it has. It never overlaps the target.
pub fn place(top: f32, bottom: f32, viewport_h: f32, want: f32) -> Room {
    let above = (top - GAP - MARGIN).max(0.);
    let below = (viewport_h - bottom - GAP - MARGIN).max(0.);
    if want <= above {
        Room { above: true, max_h: want }
    } else if want <= below {
        Room { above: false, max_h: want }
    } else if above >= below {
        Room { above: true, max_h: above }
    } else {
        Room { above: false, max_h: below }
    }
}

/// The y a popover's near edge sits at for `room`: [`GAP`] above `top` or below `bottom`.
pub fn edge_y(room: Room, top: f32, bottom: f32) -> f32 {
    if room.above { top - GAP } else { bottom + GAP }
}

/// The x a popover `width` px wide starts at when it opens at `x` (the `@` sign), kept inside
/// `left..right` (the composer) and then inside the window.
pub fn clamp_x(x: f32, width: f32, left: f32, right: f32, viewport_w: f32) -> f32 {
    let x = x.min(right - width).max(left);
    x.min(viewport_w - MARGIN - width).max(MARGIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_above_when_it_fits() {
        // Composer at the bottom of an 800 px window.
        let room = place(600., 720., 800., 300.);
        assert_eq!(room, Room { above: true, max_h: 300. });
        assert_eq!(edge_y(room, 600., 720.), 592.);
    }

    #[test]
    fn flips_below_instead_of_covering_the_composer() {
        // Empty state on a short window: the composer sits high, little room above.
        let room = place(150., 260., 700., 300.);
        assert!(!room.above);
        assert_eq!(room.max_h, 300.);
        assert_eq!(edge_y(room, 150., 260.), 268.);
    }

    #[test]
    fn caps_height_on_the_roomier_side_when_neither_fits() {
        let room = place(200., 330., 520., 400.);
        // 184 px above, 174 below: above wins and the popover scrolls inside 184 px.
        assert!(room.above);
        assert_eq!(room.max_h, 184.);
        // The capped popover ends GAP above the composer: it never overlaps it.
        assert!(edge_y(room, 200., 330.) - room.max_h >= MARGIN);
        assert!(edge_y(room, 200., 330.) <= 200.);
    }

    #[test]
    fn no_room_means_zero_not_negative() {
        let room = place(4., 796., 800., 100.);
        assert!(room.max_h >= 0.);
    }

    #[test]
    fn mention_x_follows_the_at_sign_inside_the_composer() {
        assert_eq!(clamp_x(400., 380., 300., 1100., 1400.), 400.);
        // Near the composer's right edge it slides left to stay inside.
        assert_eq!(clamp_x(1000., 380., 300., 1100., 1400.), 720.);
        // A composer wider than the window still keeps the popover on screen.
        assert_eq!(clamp_x(900., 380., 0., 1200., 1000.), 612.);
    }

    #[test]
    fn popovers_are_opaque_with_a_border_and_no_shadow() {
        for p in [Palette::dark(), Palette::light()] {
            let t = tint(p);
            assert_eq!(t.fill.a, 1.);
            assert!(t.edge.a > 0.05 && t.edge.a < 0.2, "edge alpha {}", t.edge.a);
        }
    }
}
