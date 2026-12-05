//! The effort selector's geometry: a segmented track of equal stops (Low / Medium / High, or
//! whatever `thought_level` choices the agent offers) with one thumb that slides to the chosen
//! stop, can be dragged (it follows the pointer, then snaps to the nearest stop on release) and
//! steps with the arrow keys. No GPUI here, so the snapping is unit tested.

/// Track: `count` stops, each `seg` px wide; the thumb is one stop wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub count: usize,
    pub seg: f32,
}

impl Track {
    pub fn width(&self) -> f32 {
        self.count as f32 * self.seg
    }

    /// The thumb's left edge resting on stop `i`.
    pub fn stop(&self, i: usize) -> f32 {
        i.min(self.count.saturating_sub(1)) as f32 * self.seg
    }

    /// A thumb left edge kept inside the track.
    pub fn clamp_left(&self, left: f32) -> f32 {
        left.clamp(0., self.stop(self.count.saturating_sub(1)))
    }

    /// The stop nearest a thumb at `left`.
    pub fn nearest(&self, left: f32) -> usize {
        if self.count == 0 {
            return 0;
        }
        ((self.clamp_left(left) / self.seg).round() as usize).min(self.count - 1)
    }

    /// The stop under a point `x` px from the track's left edge.
    pub fn index_at(&self, x: f32) -> usize {
        if self.count == 0 {
            return 0;
        }
        ((x / self.seg).floor().max(0.) as usize).min(self.count - 1)
    }

    /// One stop left (`-1`) or right (`+1`) of `i`, held at the ends.
    pub fn step(&self, i: usize, dir: i32) -> usize {
        if self.count == 0 {
            return 0;
        }
        (i as i64 + dir as i64).clamp(0, self.count as i64 - 1) as usize
    }
}

/// Past this many px a press becomes a drag (below it, it is a click on a stop).
pub const DRAG_SLOP: f32 = 3.;

/// A press on the track, from mouse-down to mouse-up. `x` values are px from the track's left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub press_x: f32,
    pub x: f32,
    /// Where on the thumb the pointer holds it: where it was pressed when the press landed on
    /// the thumb, else its middle (the thumb comes to the pointer).
    pub grab: f32,
}

impl Drag {
    pub fn begin(track: Track, current: usize, x: f32) -> Self {
        let left = track.stop(current);
        let grab = if x >= left && x < left + track.seg { x - left } else { track.seg / 2. };
        Self { press_x: x, x, grab }
    }

    pub fn moved(&self) -> bool {
        (self.x - self.press_x).abs() > DRAG_SLOP
    }

    /// The thumb's left edge while dragging (`None` until the press has become a drag).
    pub fn thumb_left(&self, track: Track) -> Option<f32> {
        self.moved().then(|| track.clamp_left(self.x - self.grab))
    }

    /// The stop chosen on release: the nearest to the thumb after a drag, else the one clicked.
    pub fn release(&self, track: Track) -> usize {
        match self.thumb_left(track) {
            Some(left) => track.nearest(left),
            None => track.index_at(self.press_x),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Track = Track { count: 3, seg: 56. };

    #[test]
    fn stops_and_nearest() {
        assert_eq!(T.width(), 168.);
        assert_eq!((T.stop(0), T.stop(1), T.stop(2), T.stop(9)), (0., 56., 112., 112.));
        assert_eq!(T.nearest(-40.), 0);
        assert_eq!(T.nearest(27.), 0);
        assert_eq!(T.nearest(29.), 1);
        assert_eq!(T.nearest(85.), 2);
        assert_eq!(T.nearest(500.), 2);
        assert_eq!(T.index_at(-3.), 0);
        assert_eq!(T.index_at(60.), 1);
        assert_eq!(T.index_at(167.), 2);
        assert_eq!(T.index_at(400.), 2);
    }

    #[test]
    fn keys_step_and_hold_at_the_ends() {
        assert_eq!(T.step(0, -1), 0);
        assert_eq!(T.step(0, 1), 1);
        assert_eq!(T.step(2, 1), 2);
        assert_eq!(Track { count: 0, seg: 56. }.step(0, 1), 0);
    }

    #[test]
    fn a_click_picks_the_stop_under_it() {
        let mut d = Drag::begin(T, 0, 130.);
        d.x = 131.;
        assert!(!d.moved());
        assert_eq!(d.thumb_left(T), None);
        assert_eq!(d.release(T), 2);
    }

    #[test]
    fn dragging_the_thumb_follows_and_snaps_to_the_nearest_stop() {
        // Pressed 10 px into the thumb resting on Low.
        let mut d = Drag::begin(T, 0, 10.);
        assert_eq!(d.grab, 10.);
        d.x = 60.;
        assert_eq!(d.thumb_left(T), Some(50.));
        assert_eq!(d.release(T), 1);
        // Past the end it is held inside the track and snaps to the last stop.
        d.x = 400.;
        assert_eq!(d.thumb_left(T), Some(112.));
        assert_eq!(d.release(T), 2);
        // Back left of the start.
        d.x = -50.;
        assert_eq!(d.thumb_left(T), Some(0.));
        assert_eq!(d.release(T), 0);
    }

    #[test]
    fn a_drag_starting_off_the_thumb_brings_the_thumb_to_the_pointer() {
        let mut d = Drag::begin(T, 0, 150.);
        assert_eq!(d.grab, 28.);
        d.x = 100.;
        assert_eq!(d.thumb_left(T), Some(72.));
        assert_eq!(d.release(T), 1);
    }
}
