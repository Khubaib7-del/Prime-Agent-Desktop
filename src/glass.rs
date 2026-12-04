//! Glass popovers and where they open.
//!
//! **Surface.** Every popover and menu (command palette, `@` mentions, model and `+` menus) is a
//! translucent raised surface: the raised colour at [`Tint::fill`] alpha with a faint top sheen,
//! a 1 px outer hairline, a 1 px inner highlight drawn as inset shadows (brighter along the top
//! edge, the way light catches the lip of a glass sheet), a two-layer soft shadow and a fine
//! grain tile over it.
//!
//! GPUI at the pinned Zed revision has no backdrop blur for elements: Oxyn's `semantic.blur.lg`
//! ("glass surfaces") has nothing to bind to, and the window-level backdrops
//! (`WindowBackgroundAppearance::Blurred`, Mica, Mica Alt) blur the desktop behind the window,
//! not the app's own content under a popover. So the blur is approximated: the fill stays opaque
//! enough (≈ 88 % dark, 84 % light) that text behind reads as a soft ghost rather than as
//! detail, and the grain breaks up what shows through. Logged in docs/oxyn-feedback.md.
//!
//! **Placement.** [`place`] puts a popover above its target (the composer) when it fits, below
//! when only that fits, and otherwise on the roomier side with its height capped to that room,
//! so a menu never covers the composer it belongs to on a small window.

use gpui::{
    AnyElement, BoxShadow, Div, Hsla, IntoElement, ParentElement, Styled, div, linear_color_stop,
    linear_gradient, point, px, svg,
};

use crate::theme::Palette;

/// Gap between a popover and its target.
pub const GAP: f32 = 6.;
/// Least distance a popover keeps from the window edges.
pub const MARGIN: f32 = 8.;
/// Side of the grain tile (assets/chrome/glass-noise.svg).
const GRAIN_TILE: f32 = 128.;
/// Most grain tiles laid along one side; popovers are never wider or taller than this covers.
const GRAIN_MAX: usize = 6;

/// The colours one glass surface is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// The body: the raised colour, translucent.
    pub fill: Hsla,
    /// Top of the sheen gradient (it fades to clear 45 % down).
    pub sheen: Hsla,
    /// The 1 px outer hairline.
    pub edge: Hsla,
    /// The 1 px inner highlight, all round.
    pub rim: Hsla,
    /// The brighter inner highlight along the top edge.
    pub lip: Hsla,
    /// The grain colour (drawn through the tile's alpha).
    pub grain: Hsla,
    /// The wide ambient shadow and the tight contact shadow.
    pub shadow: (Hsla, Hsla),
}

/// `hex` (0xRRGGBB) at `alpha`.
fn rgba(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = gpui::rgb(hex).into();
    c.a = alpha;
    c
}

/// The glass colours for `p`'s theme.
pub fn tint(p: Palette) -> Tint {
    let white = gpui::white();
    let black = gpui::black();
    if p.dark {
        Tint {
            // #2a2a2a, a step above the raised #252525 so the sheet reads over the composer.
            fill: rgba(0x2a2a2a, 0.88),
            sheen: white.opacity(0.045),
            edge: black.opacity(0.55),
            rim: white.opacity(0.05),
            lip: white.opacity(0.09),
            grain: white.opacity(0.035),
            shadow: (black.opacity(0.42), black.opacity(0.3)),
        }
    } else {
        Tint {
            fill: white.opacity(0.84),
            sheen: white.opacity(0.6),
            edge: black.opacity(0.09),
            rim: white.opacity(0.7),
            lip: white.opacity(0.95),
            grain: black.opacity(0.025),
            shadow: (black.opacity(0.14), black.opacity(0.08)),
        }
    }
}

/// The shadows a glass surface casts and the inner highlight it carries.
pub fn shadows(t: Tint) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: t.shadow.0,
            offset: point(px(0.), px(16.)),
            blur_radius: px(40.),
            spread_radius: px(-6.),
            inset: false,
        },
        BoxShadow {
            color: t.shadow.1,
            offset: point(px(0.), px(2.)),
            blur_radius: px(6.),
            spread_radius: px(0.),
            inset: false,
        },
        // Inner rim: an inset 1 px ring all round, then the brighter lip along the top.
        BoxShadow {
            color: t.rim,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(1.),
            inset: true,
        },
        BoxShadow {
            color: t.lip,
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        },
    ]
}

/// A glass surface with `radius` px corners. Add the popover's content as children; the grain
/// layer is already its first (absolutely placed) child, so content paints over it.
pub fn surface(p: Palette, radius: f32) -> Div {
    let t = tint(p);
    div()
        .relative()
        .rounded(px(radius))
        .bg(linear_gradient(
            180.,
            linear_color_stop(blend(t.fill, t.sheen), 0.),
            linear_color_stop(t.fill, 0.45),
        ))
        .border_1()
        .border_color(t.edge)
        .shadow(shadows(t))
        .overflow_hidden()
        .child(grain(t.grain))
}

/// `over` laid on `under` (both straight alpha), the way the sheen sits on the fill.
pub fn blend(under: Hsla, over: Hsla) -> Hsla {
    let (u, o) = (under.to_rgb(), over.to_rgb());
    let a = o.a + u.a * (1. - o.a);
    if a <= 0. {
        return gpui::transparent_black();
    }
    let mix = |uc: f32, oc: f32| (oc * o.a + uc * u.a * (1. - o.a)) / a;
    gpui::Rgba {
        r: mix(u.r, o.r),
        g: mix(u.g, o.g),
        b: mix(u.b, o.b),
        a,
    }
    .into()
}

/// The grain: [`GRAIN_TILE`] px tiles of the speck texture over the whole surface (clipped by
/// the surface's rounded overflow). One texture size, so GPUI rasterises it once.
fn grain(color: Hsla) -> AnyElement {
    let mut rows = div().absolute().top_0().left_0().flex().flex_col();
    for _ in 0..GRAIN_MAX {
        let mut row = div().flex().flex_none();
        for _ in 0..GRAIN_MAX {
            row = row.child(
                svg()
                    .path("chrome/glass-noise.svg")
                    .flex_none()
                    .size(px(GRAIN_TILE))
                    .text_color(color),
            );
        }
        rows = rows.child(row);
    }
    rows.into_any_element()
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
        assert_eq!(edge_y(room, 600., 720.), 594.);
    }

    #[test]
    fn flips_below_instead_of_covering_the_composer() {
        // Empty state on a short window: the composer sits high, little room above.
        let room = place(150., 260., 700., 300.);
        assert!(!room.above);
        assert_eq!(room.max_h, 300.);
        assert_eq!(edge_y(room, 150., 260.), 266.);
    }

    #[test]
    fn caps_height_on_the_roomier_side_when_neither_fits() {
        let room = place(200., 330., 520., 400.);
        // 186 px above, 176 below: above wins and the popover scrolls inside 186 px.
        assert!(room.above);
        assert_eq!(room.max_h, 186.);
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
    fn glass_is_translucent_with_a_brighter_lip() {
        for p in [Palette::dark(), Palette::light()] {
            let t = tint(p);
            assert!(t.fill.a > 0.8 && t.fill.a < 0.95, "fill alpha {}", t.fill.a);
            assert!(t.lip.a > t.rim.a);
            let s = shadows(t);
            assert_eq!(s.iter().filter(|s| s.inset).count(), 2);
            assert!(s.iter().any(|s| !s.inset && s.blur_radius > px(20.)));
        }
    }

    #[test]
    fn sheen_brightens_the_fill_and_keeps_it_translucent() {
        let t = tint(Palette::dark());
        let top = blend(t.fill, t.sheen);
        assert!(top.l > t.fill.l);
        assert!(top.a < 1.);
        assert_eq!(blend(gpui::transparent_black(), gpui::transparent_black()).a, 0.);
    }
}
