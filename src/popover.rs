//! One open/close state machine for every popover a button opens (the composer's `+` menu and
//! model picker, the right pane's `+` tab menu), so they all behave the same way:
//!
//! - a click on the trigger opens its popover, and a second click on the same trigger closes it;
//! - a press anywhere outside the popover closes it, and that press never reopens it: the press
//!   that lands on the open popover's own trigger is left to the trigger's click (which closes),
//!   instead of closing on mouse-down and reopening on the click that follows;
//! - a press on another popover's trigger closes this one, and its click opens the other;
//! - Escape closes; opening one popover closes any other (only one is ever open).
//!
//! Triggers record where they were painted ([`Triggers::track`]) so a press outside can tell
//! whether it landed on a trigger. The state itself ([`Popovers`]) has no GPUI in it and is
//! unit tested below.

use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui::{Bounds, IntoElement, Pixels, Point, Styled, canvas};

/// Which popover is open, if any, when it opened, and any popover currently animating closed.
#[derive(Clone, Copy, Debug)]
pub struct Popovers<K> {
    open: Option<K>,
    opened_at: Instant,
    closing: Option<(K, Instant)>,
}

impl<K: Copy + PartialEq> Default for Popovers<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + PartialEq> Popovers<K> {
    pub fn new() -> Self {
        Self { open: None, opened_at: Instant::now(), closing: None }
    }

    pub fn open(&self) -> Option<K> {
        self.open
    }

    pub fn is_open(&self, key: K) -> bool {
        self.open == Some(key)
    }

    pub fn opened_at(&self) -> Instant {
        self.opened_at
    }

    /// If no popover is open, returns any popover still animating closed and when its close began.
    pub fn closing(&self) -> Option<(K, Instant)> {
        self.closing
    }

    /// Returns `(key, is_opening, started_at)` for rendering either the open popover or its
    /// reverse closing motion, dropping expired closing state cleanly when elapsed exceeds `GOOEY_CLOSE`.
    pub fn rendered(&mut self, now: Instant, reduced: bool) -> Option<(K, bool, Instant)> {
        if let Some(key) = self.open {
            return Some((key, true, self.opened_at));
        }
        if let Some((key, at)) = self.closing {
            if !reduced && now.saturating_duration_since(at) < crate::motion::GOOEY_CLOSE {
                return Some((key, false, at));
            }
            self.closing = None;
        }
        None
    }

    /// A click on `key`'s trigger: closes it when it is open, else opens it (closing any other).
    /// Returns whether `key` is open afterwards.
    pub fn toggle(&mut self, key: K) -> bool {
        if self.is_open(key) {
            self.close();
            false
        } else {
            self.show(key);
            true
        }
    }

    /// Opens `key` (closing any other). Opening the one already open keeps its opening time.
    pub fn show(&mut self, key: K) {
        if !self.is_open(key) {
            self.open = Some(key);
            self.opened_at = Instant::now();
            self.closing = None;
        }
    }

    /// Closes whatever is open and starts its reverse closing animation; returns whether something was open.
    pub fn close(&mut self) -> bool {
        if let Some(prev) = self.open.take() {
            self.closing = Some((prev, Instant::now()));
            true
        } else {
            false
        }
    }

    /// Escape: closes whatever is open; returns whether something was (so Escape can fall
    /// through to the next thing it does when nothing was).
    pub fn escape(&mut self) -> bool {
        self.close()
    }

    /// A mouse-down outside the open popover. `on_trigger` is the trigger it landed on, if any.
    /// On the open popover's own trigger nothing happens here: that trigger's click closes it.
    /// Anywhere else the popover closes. Returns whether the state changed.
    pub fn press_outside(&mut self, on_trigger: Option<K>) -> bool {
        match (self.open, on_trigger) {
            (Some(open), Some(trigger)) if open == trigger => false,
            (Some(_), _) => {
                self.close();
                true
            }
            (None, _) => false,
        }
    }
}

/// Where each popover's trigger was last painted.
#[derive(Clone)]
pub struct Triggers<K>(Rc<RefCell<Vec<(K, Bounds<Pixels>)>>>);

impl<K: Copy + PartialEq + 'static> Default for Triggers<K> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<K: Copy + PartialEq + 'static> Triggers<K> {
    /// The trigger under `at`, if any.
    pub fn at(&self, at: Point<Pixels>) -> Option<K> {
        trigger_at(&self.0.borrow(), at)
    }

    /// An invisible layer filling the trigger it is a child of, recording its bounds.
    pub fn track(&self, key: K) -> impl IntoElement {
        let cell = self.0.clone();
        canvas(
            move |bounds, _, _| {
                let mut all = cell.borrow_mut();
                match all.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = bounds,
                    None => all.push((key, bounds)),
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

fn trigger_at<K: Copy>(triggers: &[(K, Bounds<Pixels>)], at: Point<Pixels>) -> Option<K> {
    triggers.iter().find(|(_, b)| b.contains(&at)).map(|(k, _)| *k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum M {
        Plus,
        Model,
    }

    #[test]
    fn click_opens_and_the_same_trigger_closes() {
        let mut p = Popovers::new();
        assert!(p.toggle(M::Plus));
        assert!(p.is_open(M::Plus));
        // Second click on `+`: its mouse-down lands on the trigger (no close)...
        assert!(!p.press_outside(Some(M::Plus)));
        assert!(p.is_open(M::Plus));
        // ...and its click closes; it does not reopen.
        assert!(!p.toggle(M::Plus));
        assert_eq!(p.open(), None);
    }

    #[test]
    fn a_press_outside_closes_and_does_not_reopen() {
        let mut p = Popovers::new();
        p.toggle(M::Model);
        assert!(p.press_outside(None));
        assert_eq!(p.open(), None);
        // A later stray press changes nothing.
        assert!(!p.press_outside(None));
        assert_eq!(p.open(), None);
    }

    #[test]
    fn another_trigger_switches_popovers() {
        let mut p = Popovers::new();
        p.toggle(M::Plus);
        // Press on the model pill: `+` closes on mouse-down, the click opens the model picker.
        assert!(p.press_outside(Some(M::Model)));
        assert_eq!(p.open(), None);
        assert!(p.toggle(M::Model));
        assert_eq!(p.open(), Some(M::Model));
        // Opening by code also closes the other.
        p.show(M::Plus);
        assert_eq!(p.open(), Some(M::Plus));
    }

    #[test]
    fn escape_closes_once() {
        let mut p = Popovers::new();
        assert!(!p.escape());
        p.toggle(M::Plus);
        assert!(p.escape());
        assert!(!p.escape());
        assert_eq!(p.open(), None);
    }

    #[test]
    fn showing_the_open_one_keeps_its_opening_time() {
        let mut p = Popovers::new();
        p.show(M::Plus);
        let at = p.opened_at();
        p.show(M::Plus);
        assert_eq!(p.opened_at(), at);
    }

    #[test]
    fn finds_the_trigger_under_a_point() {
        let plus = Bounds::new(point(px(10.), px(10.)), size(px(30.), px(30.)));
        let model = Bounds::new(point(px(200.), px(10.)), size(px(120.), px(30.)));
        let all = [(M::Plus, plus), (M::Model, model)];
        assert_eq!(trigger_at(&all, point(px(20.), px(20.))), Some(M::Plus));
        assert_eq!(trigger_at(&all, point(px(250.), px(30.))), Some(M::Model));
        assert_eq!(trigger_at(&all, point(px(100.), px(20.))), None);
    }

    #[test]
    fn closing_records_reverse_animation_and_expires() {
        let mut p = Popovers::new();
        p.show(M::Plus);
        assert!(p.close());
        assert_eq!(p.open(), None);
        let (k, at) = p.closing().expect("closing state kept for exit animation");
        assert_eq!(k, M::Plus);
        assert_eq!(p.rendered(at, false), Some((M::Plus, false, at)));
        assert_eq!(
            p.rendered(at + crate::motion::GOOEY_CLOSE, false),
            None,
            "expired closing clears after duration"
        );
    }
}
