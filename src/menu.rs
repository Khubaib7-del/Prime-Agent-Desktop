//! The context menu the sidebar's ⋯ button and right-clicks open, with hover submenus (rows
//! with a ›): what the menu holds and how the pointer moves between a menu and its submenu.
//! The shell draws it (src/shell.rs `context_menu`); the decisions here have no GPUI in them and
//! are unit tested.
//!
//! - A row with a submenu opens it after a short intent delay ([`INTENT`]), or at once on click
//!   or Right arrow.
//! - While a submenu is open, moving diagonally from its parent row toward it (inside the "safe
//!   triangle" from the pointer to the submenu's near corners) does not switch rows: the switch
//!   waits [`GRACE`], and is dropped if the pointer reaches the submenu.

use std::time::Duration;

/// Hover intent before a submenu opens.
pub const INTENT: Duration = Duration::from_millis(100);
/// How long a row crossed on the way to an open submenu waits before it takes over.
pub const GRACE: Duration = Duration::from_millis(300);

/// What a menu row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Rename,
    Pin,
    Unpin,
    MarkUnread,
    MarkRead,
    OpenInExplorer,
    /// Parent of the Copy submenu.
    Copy,
    CopySessionId,
    CopyWorkdir,
    CopyMarkdown,
    Archive,
    Unarchive,
    Delete,
    /// Open a new clean session linked to this session.
    ContinueLinked,
    /// Project rows: a new session in this folder, or save defaults.
    NewSessionHere,
    SaveProjectDefaults,
    Collapse,
    Expand,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub act: Act,
    pub label: &'static str,
    pub icon: &'static str,
    pub danger: bool,
    pub sub: Vec<Item>,
}

impl Item {
    pub fn new(act: Act, label: &'static str, icon: &'static str) -> Self {
        Self { act, label, icon, danger: false, sub: Vec::new() }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn sub(mut self, sub: Vec<Item>) -> Self {
        self.sub = sub;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Row(Item),
    Separator,
}

impl Entry {
    pub fn item(&self) -> Option<&Item> {
        match self {
            Entry::Row(item) => Some(item),
            Entry::Separator => None,
        }
    }
}

/// What the sidebar knows about a thread when its menu opens.
#[derive(Clone, Copy, Debug, Default)]
pub struct ThreadFacts {
    pub pinned: bool,
    pub archived: bool,
    pub unread: bool,
    /// Prime Agent gave it a session id (it has run at least once).
    pub has_session_id: bool,
    pub has_turns: bool,
}

/// A thread row's menu, in MiniMax's order, holding only what works here.
pub fn thread_menu(f: ThreadFacts) -> Vec<Entry> {
    let mut out = vec![Entry::Row(Item::new(Act::Rename, "Rename", "pencil"))];
    if !f.archived {
        out.push(Entry::Row(if f.pinned {
            Item::new(Act::Unpin, "Unpin", "pin-off")
        } else {
            Item::new(Act::Pin, "Pin", "pin")
        }));
    }
    out.push(Entry::Row(if f.unread {
        Item::new(Act::MarkRead, "Mark as read", "message-square")
    } else {
        Item::new(Act::MarkUnread, "Mark as unread", "message-unread")
    }));
    out.push(Entry::Row(Item::new(Act::ContinueLinked, "Continue in linked session", "link")));
    out.push(Entry::Row(Item::new(Act::OpenInExplorer, "Open in File Explorer", "folder-open")));
    let mut copy = Vec::new();
    if f.has_session_id {
        copy.push(Item::new(Act::CopySessionId, "Session ID", "copy"));
    }
    copy.push(Item::new(Act::CopyWorkdir, "Working directory", "folder"));
    if f.has_turns {
        copy.push(Item::new(Act::CopyMarkdown, "Markdown", "file-text"));
    }
    out.push(Entry::Row(Item::new(Act::Copy, "Copy", "copy").sub(copy)));
    out.push(Entry::Row(if f.archived {
        Item::new(Act::Unarchive, "Unarchive", "unarchive")
    } else {
        Item::new(Act::Archive, "Archive", "archive")
    }));
    out.push(Entry::Separator);
    out.push(Entry::Row(Item::new(Act::Delete, "Delete", "trash-2").danger()));
    out
}

/// A project (folder) row's menu.
pub fn project_menu(collapsed: bool) -> Vec<Entry> {
    vec![
        Entry::Row(Item::new(Act::NewSessionHere, "New session here", "add-circle")),
        Entry::Row(Item::new(Act::SaveProjectDefaults, "Save current settings as project defaults", "settings")),
        Entry::Row(Item::new(Act::OpenInExplorer, "Open in File Explorer", "folder-open")),
        Entry::Row(Item::new(Act::CopyWorkdir, "Copy path", "copy")),
        Entry::Separator,
        Entry::Row(if collapsed {
            Item::new(Act::Expand, "Expand", "chevron-down")
        } else {
            Item::new(Act::Collapse, "Collapse", "chevron-right")
        }),
    ]
}

/// The next row from `from` in direction `dir` (+1 down, -1 up), skipping separators and
/// wrapping around; from nothing, Down starts at the top and Up at the bottom.
pub fn next_row(entries: &[Entry], from: Option<usize>, dir: i32) -> Option<usize> {
    let rows: Vec<usize> = entries.iter().enumerate().filter(|(_, e)| e.item().is_some()).map(|(i, _)| i).collect();
    if rows.is_empty() {
        return None;
    }
    let pos = from.and_then(|f| rows.iter().position(|&r| r == f));
    let n = rows.len() as i64;
    let next = match pos {
        None if dir >= 0 => 0,
        None => n - 1,
        Some(p) => (p as i64 + dir as i64).rem_euclid(n),
    };
    Some(rows[next as usize])
}

/// Whether `p` is inside the triangle `a b c` (either winding).
pub fn in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let cross = |o: (f32, f32), u: (f32, f32), v: (f32, f32)| (u.0 - o.0) * (v.1 - o.1) - (u.1 - o.1) * (v.0 - o.0);
    let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
    let neg = d1 < 0. || d2 < 0. || d3 < 0.;
    let pos = d1 > 0. || d2 > 0. || d3 > 0.;
    !(neg && pos)
}

/// The pointer moved from `prev` to `cur` while a submenu is open at `sub` (x, y, w, h). It is
/// heading for the submenu when `cur` lies in the triangle from `prev` to the submenu's near
/// edge (its left edge when it opened to the right, else its right edge).
pub fn heading_to_submenu(prev: (f32, f32), cur: (f32, f32), sub: (f32, f32, f32, f32)) -> bool {
    let (x, y, w, h) = sub;
    let near_x = if x >= prev.0 { x } else { x + w };
    // A little slack above and below the submenu.
    in_triangle(cur, prev, (near_x, y - 8.), (near_x, y + h + 8.))
}

/// What hovering row `row` should do to the submenus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intent {
    /// Leave things as they are.
    Keep,
    /// After `Duration`, show the submenu of `Option<usize>` (`None` closes the open one).
    Switch(Option<usize>, Duration),
}

pub fn on_hover_row(open_sub: Option<usize>, row: usize, row_has_sub: bool, heading_to_sub: bool) -> Intent {
    if open_sub == Some(row) {
        return Intent::Keep;
    }
    let target = row_has_sub.then_some(row);
    if open_sub.is_some() && heading_to_sub {
        return Intent::Switch(target, GRACE);
    }
    match (open_sub, target) {
        (None, None) => Intent::Keep,
        (_, Some(_)) => Intent::Switch(target, INTENT),
        (Some(_), None) => Intent::Switch(None, Duration::ZERO),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_menu_holds_only_real_actions_in_order() {
        let acts = |entries: &[Entry]| entries.iter().map(|e| e.item().map(|i| i.act)).collect::<Vec<_>>();
        let fresh = thread_menu(ThreadFacts { has_session_id: true, has_turns: true, ..Default::default() });
        assert_eq!(
            acts(&fresh),
            vec![
                Some(Act::Rename),
                Some(Act::Pin),
                Some(Act::MarkUnread),
                Some(Act::ContinueLinked),
                Some(Act::OpenInExplorer),
                Some(Act::Copy),
                Some(Act::Archive),
                None,
                Some(Act::Delete),
            ]
        );
        let copy = &fresh[5].item().unwrap().sub;
        assert_eq!(copy.iter().map(|i| i.act).collect::<Vec<_>>(), vec![Act::CopySessionId, Act::CopyWorkdir, Act::CopyMarkdown]);
        assert!(fresh.last().unwrap().item().unwrap().danger);
        // Archived: no pin, Unarchive instead; no session id yet: Copy has no Session ID.
        let archived = thread_menu(ThreadFacts { archived: true, unread: true, ..Default::default() });
        let a = acts(&archived);
        assert!(!a.contains(&Some(Act::Pin)) && a.contains(&Some(Act::Unarchive)) && a.contains(&Some(Act::MarkRead)));
        let copy = &archived.iter().find_map(|e| e.item().filter(|i| i.act == Act::Copy)).unwrap().sub;
        assert_eq!(copy.iter().map(|i| i.act).collect::<Vec<_>>(), vec![Act::CopyWorkdir]);
        let pinned = thread_menu(ThreadFacts { pinned: true, ..Default::default() });
        assert!(acts(&pinned).contains(&Some(Act::Unpin)));
    }

    #[test]
    fn keyboard_skips_separators_and_wraps() {
        let m = project_menu(false);
        assert_eq!(next_row(&m, None, 1), Some(0));
        assert_eq!(next_row(&m, None, -1), Some(5));
        assert_eq!(next_row(&m, Some(3), 1), Some(5), "skips the separator");
        assert_eq!(next_row(&m, Some(5), 1), Some(0), "wraps");
        assert_eq!(next_row(&m, Some(0), -1), Some(5));
        assert_eq!(next_row(&[Entry::Separator], None, 1), None);
    }

    #[test]
    fn safe_triangle() {
        // Submenu to the right: x 200..380, y 100..260. Pointer was at (150, 120) on the parent.
        let sub = (200., 100., 180., 160.);
        assert!(heading_to_submenu((150., 120.), (170., 140.), sub), "diagonal toward it");
        assert!(heading_to_submenu((150., 120.), (160., 118.), sub));
        assert!(!heading_to_submenu((150., 120.), (140., 150.), sub), "moving away (left)");
        assert!(!heading_to_submenu((150., 120.), (170., 300.), sub), "straight down past it");
        // Submenu flipped to the left.
        let left = (0., 100., 180., 160.);
        assert!(heading_to_submenu((220., 120.), (200., 140.), left));
        assert!(!heading_to_submenu((220., 120.), (240., 140.), left));
        assert!(in_triangle((1., 1.), (0., 0.), (4., 0.), (0., 4.)));
        assert!(!in_triangle((3., 3.), (0., 0.), (4., 0.), (0., 4.)));
    }

    #[test]
    fn hover_intent() {
        // Nothing open: a › row opens after the intent delay, a plain row does nothing.
        assert_eq!(on_hover_row(None, 4, true, false), Intent::Switch(Some(4), INTENT));
        assert_eq!(on_hover_row(None, 2, false, false), Intent::Keep);
        // Its own row keeps it.
        assert_eq!(on_hover_row(Some(4), 4, true, false), Intent::Keep);
        // Another row: closes at once, unless the pointer is heading into the submenu.
        assert_eq!(on_hover_row(Some(4), 5, false, false), Intent::Switch(None, Duration::ZERO));
        assert_eq!(on_hover_row(Some(4), 5, false, true), Intent::Switch(None, GRACE));
        assert_eq!(on_hover_row(Some(4), 6, true, false), Intent::Switch(Some(6), INTENT));
    }
}
