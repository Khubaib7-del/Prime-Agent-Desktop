//! The gliding highlight every menu, picker and list shares (the composer's `+` menu and model
//! picker, the context menus, the sidebar's thread list, Settings' page list): one background
//! that slides between rows (~140 ms, `ease.out`) instead of each row lighting up on its own.
//!
//! Use: put the rows in a `relative()` container whose first children are [`Glide::origin`] and
//! [`Glide::layer`]; give each row `relative()`, a [`Glide::row`] child and
//! `on_hover(glide.hover_listener(key))`, and no hover background of its own. The highlight sits
//! on the hovered row, else on the selected one ([`Glide::select`]). Rows record where they were
//! painted, so rows of any height (group headings in between) work, and so does scrolling.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{App, Bounds, Div, Hsla, IntoElement, ParentElement, Pixels, Point, SharedString, Styled, Window, canvas, div, px};

use crate::motion::{self, Curve, Tween};

/// How long the highlight takes to glide to a new row.
pub const GLIDE: Duration = Duration::from_millis(140);
/// How long the highlight lingers after the pointer leaves every row (a 1 px gap between rows
/// is crossed without a flicker, and the next row glides from here).
pub const LINGER: Duration = Duration::from_millis(90);

struct Inner {
    origin: Option<Point<Pixels>>,
    rows: HashMap<SharedString, Bounds<Pixels>>,
    previous: HashMap<SharedString, Bounds<Pixels>>,
    hover: Option<SharedString>,
    selected: Option<SharedString>,
    tween: Tween,
    /// When the highlight lost its target (it lingers, then hides).
    lost_at: Option<Instant>,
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
            previous: HashMap::new(),
            hover: None,
            selected: None,
            tween: Tween::new(GLIDE, Curve::Out),
            lost_at: None,
        })))
    }

    pub fn hovered(&self) -> Option<SharedString> {
        self.0.borrow().hover.clone()
    }

    pub fn is_hovered(&self, key: &str) -> bool {
        self.0.borrow().hover.as_deref() == Some(key)
    }

    /// The row the highlight rests on when nothing is hovered (the active session, the open
    /// page, the chosen model).
    pub fn select(&self, key: Option<SharedString>) {
        self.0.borrow_mut().selected = key;
    }

    /// Moves the highlight by keyboard.
    pub fn set_hover(&self, key: Option<SharedString>) {
        self.0.borrow_mut().hover = key;
    }

    /// A menu opening: no hover, and the first target is taken where it is.
    pub fn reset(&self) {
        let mut inner = self.0.borrow_mut();
        inner.hover = None;
        inner.tween.reset();
        inner.lost_at = None;
    }

    /// Where `key`'s row was last painted (window coordinates).
    pub fn bounds(&self, key: &str) -> Option<Bounds<Pixels>> {
        let inner = self.0.borrow();
        let key = SharedString::from(key.to_owned());
        inner.rows.get(&key).or_else(|| inner.previous.get(&key)).copied()
    }

    /// For a row's `on_hover`.
    pub fn hover_listener(&self, key: impl Into<SharedString>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let cell = self.0.clone();
        let key = key.into();
        move |hovered, window, _| {
            let mut inner = cell.borrow_mut();
            if *hovered {
                inner.hover = Some(key.clone());
            } else if inner.hover.as_ref() == Some(&key) {
                inner.hover = None;
            }
            drop(inner);
            window.refresh();
        }
    }

    /// The container's first child: records its origin (and starts this frame's row record).
    pub fn origin(&self) -> impl IntoElement {
        let cell = self.0.clone();
        canvas(
            move |bounds, _, _| {
                let mut inner = cell.borrow_mut();
                inner.origin = Some(bounds.origin);
                let rows = std::mem::take(&mut inner.rows);
                inner.previous = rows;
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// A row's child: records where the row was painted (asks for one more frame when it moved,
    /// so the highlight catches up).
    pub fn row(&self, key: impl Into<SharedString>) -> impl IntoElement {
        let cell = self.0.clone();
        let key = key.into();
        canvas(
            move |bounds, window, _| {
                let mut inner = cell.borrow_mut();
                if inner.previous.get(&key) != Some(&bounds) {
                    window.request_animation_frame();
                }
                inner.rows.insert(key.clone(), bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The highlight itself, behind the rows: `selected` colour on the selected row, `hover`
    /// elsewhere.
    pub fn layer(&self, hover: Hsla, selected: Hsla, radius: f32) -> Div {
        let now = Instant::now();
        let mut inner = self.0.borrow_mut();
        let Some(origin) = inner.origin else { return div().absolute() };
        let target = inner.hover.clone().or_else(|| inner.selected.clone());
        let found = target.as_ref().and_then(|key| {
            inner.rows.get(key).or_else(|| inner.previous.get(key)).map(|b| (key.clone(), *b))
        });
        let mut on_selected = false;
        match found {
            Some((key, b)) => {
                let rect = [
                    f32::from(b.origin.x - origin.x),
                    f32::from(b.origin.y - origin.y),
                    f32::from(b.size.width),
                    f32::from(b.size.height),
                ];
                // Glide when it was showing (or only just lost its row); appear in place when it
                // had been hidden a while.
                let recent = inner.lost_at.is_none_or(|at| now.saturating_duration_since(at) < LINGER * 3);
                let animate = recent && !motion::reduced();
                inner.tween.retarget(rect, now, animate);
                inner.lost_at = None;
                on_selected = inner.selected.as_ref() == Some(&key);
            }
            None => {
                let lost = *inner.lost_at.get_or_insert(now);
                if inner.tween.target().is_none() || now.saturating_duration_since(lost) >= LINGER {
                    if now.saturating_duration_since(lost) >= LINGER * 3 {
                        inner.tween.reset();
                    }
                    return div().absolute();
                }
            }
        }
        let ([x, y, w, h], moving) = inner.tween.value(now);
        let lingering = inner.lost_at.is_some();
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .rounded(px(radius))
            .bg(if on_selected { selected } else { hover })
            .child(frames_while(moving || lingering))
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
