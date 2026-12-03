//! The empty state's flying butterfly, and the working pulse.
//!
//! - **Butterfly.** The official Prime Agent mark, drawn as its two original paths (body and
//!   forewings, hindwing) in two layers with the same box, each transformed by
//!   [`crate::flight`]: the wings fold toward the body axis and snap open, the hindwing a beat
//!   behind, while the whole mark bobs on its wingbeats and tilts with its vertical speed. The
//!   caller passes [`Pose::REST`] under reduced motion, which draws the static mark.
//! - **Working pulse** (Prime Agent's TUI, `crates/pa-tui/src/chat.rs`, `WORKING_ICON_FRAMES`):
//!   ◇ ◈ ◆ ◈ every 250 ms, the shared "still working" marker on running agents, tools and
//!   subagents. With reduced motion it stays on ◆.

use gpui::{Hsla, IntoElement, ParentElement, Styled, Transformation, div, point, px, radians, size, svg};

use crate::{
    assets::MARK_ASPECT,
    flight::{self, LIFT_LIMIT, Pose},
};

/// The TUI's working-icon interval.
pub const PULSE_MS: u64 = 250;
/// How often the shell redraws for the pulse and run timers (half a pulse frame).
pub const TICK_MS: u64 = 125;

/// The body axis in the mark's box, as fractions of its width and height: the narrow waist where
/// the forewings meet, which the wings fold toward.
pub const BODY_AXIS: (f32, f32) = (0.41, 0.47);

/// The working pulse frame at `ms`: 0 ◇, 1 ◈, 2 ◆, 3 ◈.
pub fn pulse_frame(ms: u64, reduced_motion: bool) -> usize {
    if reduced_motion {
        2
    } else {
        ((ms / PULSE_MS) % 4) as usize
    }
}

fn layer(path: &'static str, w: f32, h: f32, fold: f32, pose: Pose, color: Hsla) -> impl IntoElement {
    let pivot = ((BODY_AXIS.0 - 0.5) * w, (BODY_AXIS.1 - 0.5) * h);
    let placed = flight::place(pose, fold, pivot);
    svg()
        .path(path)
        .absolute()
        .left(px(LIFT_LIMIT))
        .top(px(LIFT_LIMIT))
        .w(px(w))
        .h(px(h))
        .text_color(color)
        .with_transformation(
            Transformation::scale(size(placed.scale.0, placed.scale.1))
                .with_rotation(radians(placed.rotate))
                .with_translation(point(px(placed.translate.0), px(placed.translate.1))),
        )
}

/// The butterfly `height` px tall in `pose`, inside a box with [`LIFT_LIMIT`] px of room on
/// every side so the bob and tilt never shift the layout.
pub fn butterfly(height: f32, pose: Pose, color: Hsla) -> gpui::Div {
    let w = height * MARK_ASPECT;
    div()
        .relative()
        .flex_none()
        .w(px(w + 2. * LIFT_LIMIT))
        .h(px(height + 2. * LIFT_LIMIT))
        .child(layer("brand/prime-mark-hind.svg", w, height, pose.hind, pose, color))
        .child(layer("brand/prime-mark-fore.svg", w, height, pose.fore, pose, color))
}

/// The working pulse (◇ ◈ ◆ ◈) as a vector diamond, `size` px.
pub fn pulse(frame: usize, size: f32, color: Hsla) -> impl IntoElement {
    let path = match frame {
        0 => "brand/diamond-outline.svg",
        2 => "brand/diamond.svg",
        _ => "brand/diamond-dot.svg",
    };
    svg().path(path).size(px(size)).flex_none().text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_cycles_and_reduced_motion_holds_still() {
        assert_eq!(pulse_frame(999, true), 2);
        let frames: Vec<_> = (0..4).map(|i| pulse_frame(i * PULSE_MS, false)).collect();
        assert_eq!(frames, [0, 1, 2, 3]);
        assert!(TICK_MS <= PULSE_MS / 2);
    }

    #[test]
    fn body_axis_is_inside_the_mark() {
        assert!((0.2..0.8).contains(&BODY_AXIS.0) && (0.2..0.8).contains(&BODY_AXIS.1));
    }
}
