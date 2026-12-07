//! The gliding hover highlight every menu, picker and list shares (the composer's `+` menu and
//! model picker, the context menus, the sidebar's thread list, Settings' page list): one hover
//! layer that slides smoothly (~140 ms, `ease.out`) between rows without detaching or flashing any
//! active selection.
//!
//! Use: put the rows in a `relative()` container whose first children are [`Glide::origin`] and
//! [`Glide::layer`]; give each row `relative()`, a [`Glide::row`] child and
//! `on_hover(glide.hover_listener(key))`, and give active/selected rows their own steady fill.
//! Because `origin()` and `row()` record bounds during GPUI prepaint and `layer()` draws inside
//! canvas paint, the highlight uses this frame's exact geometry with zero frame lag.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Hsla, IntoElement, Pixels, Point, SharedString, Styled, Window, canvas, fill,
    point, px, size,
};

use crate::motion::{self, Curve, Tween};

/// How long the highlight takes to glide to a new row.
pub const GLIDE: Duration = Duration::from_millis(140);
/// How long a left hover is bridged (1 px gaps, headings, indents, and mouse-down click jitter).
pub const LINGER: Duration = Duration::from_millis(75);
/// How long the hover highlight fades out once the cursor leaves the list.
pub const FADE: Duration = Duration::from_millis(80);

struct Inner {
    origin: Option<Point<Pixels>>,
    rows: HashMap<SharedString, Bounds<Pixels>>,
    hover: Option<SharedString>,
    selected: Option<SharedString>,
    last_key: Option<SharedString>,
    last_hover: Option<SharedString>,
    hover_lost_at: Option<Instant>,
    fade_started: Option<Instant>,
    tween: Tween,
}

#[derive(Clone)]
pub struct Glide(Rc<RefCell<Inner>>);

impl Default for Glide {
    fn default() -> Self {
        Self::new()
    }
}

impl Glide {
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(Inner {
            origin: None,
            rows: HashMap::new(),
            hover: None,
            selected: None,
            last_key: None,
            last_hover: None,
            hover_lost_at: None,
            fade_started: None,
            tween: Tween::new(GLIDE, Curve::Out),
        })))
    }

    pub fn hovered(&self) -> Option<SharedString> {
        self.0.borrow().hover.clone()
    }

    pub fn is_hovered(&self, key: &str) -> bool {
        let inner = self.0.borrow();
        if inner.hover.as_deref() == Some(key) {
            return true;
        }
        inner.hover.is_none()
            && inner.last_hover.as_deref() == Some(key)
            && inner
                .hover_lost_at
                .is_some_and(|at| Instant::now().saturating_duration_since(at) < LINGER)
    }

    /// Optional resting key when nothing is hovered (used by parent context menu rows while
    /// a submenu is open). Sidebar, Settings and Model picker leave this `None` and paint their
    /// steady active row background directly.
    pub fn select(&self, key: Option<SharedString>) {
        self.0.borrow_mut().selected = key;
    }

    /// Moves the highlight by keyboard.
    pub fn set_hover(&self, key: Option<SharedString>) {
        let mut inner = self.0.borrow_mut();
        inner.hover_lost_at = None;
        inner.fade_started = None;
        if let Some(k) = &key {
            inner.last_hover = Some(k.clone());
        }
        inner.hover = key;
    }

    /// A menu opening: no hover, and the first target is taken where it is.
    pub fn reset(&self) {
        let mut inner = self.0.borrow_mut();
        inner.hover = None;
        inner.last_key = None;
        inner.last_hover = None;
        inner.hover_lost_at = None;
        inner.fade_started = None;
        inner.tween.reset();
    }

    /// Where `key`'s row was painted (window coordinates).
    pub fn bounds(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.0.borrow().rows.get(key).copied()
    }

    /// For a row's `on_hover`.
    pub fn hover_listener(&self, key: impl Into<SharedString>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let cell = self.0.clone();
        let key = key.into();
        move |hovered, window, _| {
            let mut inner = cell.borrow_mut();
            let changed = if *hovered {
                inner.hover_lost_at = None;
                inner.fade_started = None;
                inner.last_hover = Some(key.clone());
                inner.hover.replace(key.clone()).as_ref() != Some(&key)
            } else if inner.hover.as_ref() == Some(&key) {
                inner.hover = None;
                inner.hover_lost_at = Some(Instant::now());
                true
            } else {
                false
            };
            drop(inner);
            if changed {
                window.refresh();
            }
        }
    }

    /// The container's first child: records its origin and clears the previous frame's rows.
    pub fn origin(&self) -> impl IntoElement {
        let cell = self.0.clone();
        canvas(
            move |bounds, _, _| {
                let mut inner = cell.borrow_mut();
                inner.origin = Some(bounds.origin);
                inner.rows.clear();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// A row's child: records this frame's row bounds during prepaint so [`Self::layer`] paints
    /// in the same frame with zero lag.
    pub fn row(&self, key: impl Into<SharedString>) -> impl IntoElement {
        let cell = self.0.clone();
        let key = key.into();
        canvas(
            move |bounds, _, _| {
                cell.borrow_mut().rows.insert(key.clone(), bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The highlight itself, painted behind the rows in GPUI's paint pass after all prepaint bounds
    /// have settled.
    pub fn layer(&self, hover: Hsla, selected: Hsla, radius: f32) -> impl IntoElement {
        let cell = self.0.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let now = Instant::now();
                let mut inner = cell.borrow_mut();
                let Some(origin) = inner.origin else {
                    return;
                };

                let lingering_hover = inner.hover.is_none()
                    && inner
                        .hover_lost_at
                        .is_some_and(|at| now.saturating_duration_since(at) < LINGER);
                let effective_hover = inner.hover.clone().or_else(|| {
                    lingering_hover
                        .then(|| inner.last_hover.clone())
                        .flatten()
                });
                let target = effective_hover.clone().or_else(|| inner.selected.clone());
                let found = target
                    .as_ref()
                    .and_then(|key| inner.rows.get(key).map(|b| (key.clone(), *b)));

                let mut alpha = 1.0_f32;
                let mut needs_frame = lingering_hover;
                let mut on_selected = false;

                match found {
                    Some((key, b)) => {
                        let rect = [
                            f32::from(b.origin.x - origin.x),
                            f32::from(b.origin.y - origin.y),
                            f32::from(b.size.width),
                            f32::from(b.size.height),
                        ];
                        // Glide only when moving to a different row key; snap cleanly on same-key
                        // layout shifts (collapse/expand/filter/resize).
                        let key_changed = inner.last_key.as_ref().is_some_and(|prev| prev != &key);
                        let animate = key_changed && !motion::reduced();
                        inner.tween.retarget(rect, now, animate);
                        inner.last_key = Some(key.clone());
                        inner.fade_started = None;
                        on_selected =
                            inner.selected.as_ref() == Some(&key) && effective_hover.is_none();
                    }
                    None => {
                        if inner.tween.target().is_none() {
                            inner.last_key = None;
                            return;
                        }
                        if motion::reduced() {
                            inner.tween.reset();
                            inner.last_key = None;
                            inner.fade_started = None;
                            return;
                        }
                        let started = *inner.fade_started.get_or_insert(now);
                        let t = now.saturating_duration_since(started).as_secs_f32()
                            / FADE.as_secs_f32();
                        if t >= 1.0 {
                            inner.tween.reset();
                            inner.last_key = None;
                            inner.fade_started = None;
                            return;
                        }
                        alpha = 1.0 - t;
                        needs_frame = true;
                    }
                }

                let ([x, y, w, h], moving) = inner.tween.value(now);
                needs_frame |= moving;
                let mut color = if on_selected && !moving { selected } else { hover };
                color.a *= alpha;
                let paint_bounds = Bounds::new(
                    point(origin.x + px(x), origin.y + px(y)),
                    size(px(w), px(h)),
                );
                window.paint_quad(fill(paint_bounds, color).corner_radii(px(radius)));
                if needs_frame {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .size_0()
    }
}

/// An invisible element that asks for the next frame while `moving`.
pub fn frames_while(moving: bool) -> impl IntoElement {
    canvas(
        move |_, window, _| {
            if moving {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}
