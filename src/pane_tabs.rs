//! The right pane's tabs (MiniMax Code's tab strip): which tabs a session has open and in what
//! order, which one is showing, whether the pane is open and wide, plus the app-wide "Commonly
//! used" pins of the `+` menu.
//!
//! Open / close / reorder go through the kit's `Tabs` model (`prime_ui_core::primitives::layout`), so
//! closing the showing tab picks its right neighbour (else the left one) the way the kit's editor
//! and terminal tabs do. A session's [`PaneTabs`] is stored in its history file
//! (src/session.rs); the pins live in `%LOCALAPPDATA%\Prime Agent Desktop\pane.json`.

use std::{env, fs, io, path::PathBuf};

use prime_ui_core::primitives::layout::{Tab, Tabs};
use serde::{Deserialize, Serialize};

/// The normal pane's narrowest and widest. Between them it takes [`NORMAL_SHARE`] of the room
/// right of the sidebar, MiniMax's proportion (about 540 of 1040 px in the reference frames).
pub const NORMAL_MIN: f32 = 340.;
pub const NORMAL_MAX: f32 = 560.;
const NORMAL_SHARE: f32 = 0.46;
/// The wide pane never grows past this.
pub const WIDE_MAX: f32 = 960.;
/// Share of the room right of the sidebar the wide pane takes.
const WIDE_SHARE: f32 = 0.6;
/// The chat column keeps at least this much beside the pane; the pane gives way first, down to
/// [`PANE_FLOOR`].
pub const MAIN_MIN: f32 = 420.;
const PANE_FLOOR: f32 = 280.;

/// A kind of tab the pane can hold. Each kind opens at most once per session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabKind {
    /// The workspace's git changes and their diffs.
    Review,
    /// The workspace's files; a click mentions one in the composer.
    Files,
    /// Prime Agent's subagent roster for this session (from ACP events).
    Subagents,
    /// What fills the context window, from what Prime Agent reports (src/context_info.rs).
    Context,
    /// Inline read-only file / image preview opened from Files, Review, chat links, or tools.
    Preview,
    Terminal,
    Browser,
}

impl TabKind {
    /// Launcher kinds shown in the `+` menu (excludes `Preview`, which opens on file click).
    pub const ALL: [TabKind; 6] = [
        TabKind::Review,
        TabKind::Files,
        TabKind::Terminal,
        TabKind::Subagents,
        TabKind::Context,
        TabKind::Browser,
    ];

    pub fn value(self) -> &'static str {
        match self {
            TabKind::Review => "review",
            TabKind::Files => "files",
            TabKind::Subagents => "subagents",
            TabKind::Context => "context",
            TabKind::Preview => "preview",
            TabKind::Terminal => "terminal",
            TabKind::Browser => "browser",
        }
    }

    pub fn from_value(value: &str) -> Option<TabKind> {
        if value == "preview" {
            return Some(TabKind::Preview);
        }
        TabKind::ALL.into_iter().find(|kind| kind.value() == value)
    }

    pub fn label(self) -> &'static str {
        match self {
            TabKind::Review => "Review",
            TabKind::Files => "Files",
            TabKind::Subagents => "Subagents",
            TabKind::Context => "Context",
            TabKind::Preview => "File",
            TabKind::Terminal => "Terminal",
            TabKind::Browser => "Browser",
        }
    }

    /// Hugeicons glyph (assets/icons).
    pub fn icon(self) -> &'static str {
        match self {
            TabKind::Review => "git-compare",
            TabKind::Files => "files",
            TabKind::Subagents => "network",
            TabKind::Context => "chart-ring",
            TabKind::Preview => "file-text",
            TabKind::Terminal => "terminal",
            TabKind::Browser => "globe",
        }
    }

    /// Whether the tab has real content yet. The others are listed as "Coming soon" and can't
    /// be opened: the pane never shows a stand-in terminal or browser.
    pub fn available(self) -> bool {
        matches!(
            self,
            TabKind::Review | TabKind::Files | TabKind::Subagents | TabKind::Context | TabKind::Preview
        )
    }
}

/// One session's pane: its tabs left to right, the showing one, and whether the pane is open
/// and wide.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneTabs {
    pub tabs: Vec<TabKind>,
    pub active: Option<TabKind>,
    pub shown: bool,
    pub wide: bool,
}

impl Default for PaneTabs {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            shown: false,
            wide: false,
        }
    }
}

impl PaneTabs {
    /// The tabs as the kit's model (every tab closable).
    pub fn model(&self) -> Tabs {
        let tabs = self
            .tabs
            .iter()
            .map(|kind| Tab::new(kind.value(), kind.label()).icon(kind.icon()).closable())
            .collect();
        Tabs::new(tabs, self.active.map(TabKind::value))
    }

    fn adopt(&mut self, model: &Tabs) {
        self.tabs = model.tabs.iter().filter_map(|tab| TabKind::from_value(&tab.value)).collect();
        self.active = TabKind::from_value(&model.value);
    }

    /// Opens `kind` (or shows it when it is already open) and opens the pane. Kinds that are
    /// not available are refused. Returns whether anything changed.
    pub fn open(&mut self, kind: TabKind) -> bool {
        if !kind.available() {
            return false;
        }
        let before = self.clone();
        let mut model = self.model();
        if model.select_value(kind.value()).is_none() && !self.tabs.contains(&kind) {
            model.push(Tab::new(kind.value(), kind.label()).icon(kind.icon()).closable());
        }
        self.adopt(&model);
        self.shown = true;
        *self != before
    }

    /// Shows tab `index`.
    pub fn select(&mut self, index: usize) -> bool {
        let mut model = self.model();
        let changed = model.select(index).is_some();
        self.adopt(&model);
        changed
    }

    /// Closes tab `index`; the showing tab passes to its right neighbour, else its left.
    pub fn close(&mut self, index: usize) -> bool {
        let mut model = self.model();
        let closed = model.close(index).is_some();
        self.adopt(&model);
        closed
    }

    /// Closes the tab of `kind` when it is open.
    pub fn close_kind(&mut self, kind: TabKind) -> bool {
        match self.tabs.iter().position(|tab| *tab == kind) {
            Some(index) => self.close(index),
            None => false,
        }
    }

    /// Moves tab `from` to `to` (drag to reorder), keeping the showing tab.
    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        let mut model = self.model();
        let before = model.version;
        model.reorder(from, to);
        self.adopt(&model);
        model.version != before
    }

    /// Ensures persisted tab state is valid on load: drops unavailable kinds and duplicates,
    /// repairs `active` to a remaining tab when invalid, and hides the pane if empty.
    pub fn sanitize(&mut self) -> bool {
        let before = self.clone();
        let mut clean = Vec::with_capacity(self.tabs.len());
        for kind in self.tabs.drain(..) {
            if kind.available() && !clean.contains(&kind) {
                clean.push(kind);
            }
        }
        self.tabs = clean;
        if self.tabs.is_empty() {
            self.active = None;
            self.shown = false;
        } else if !self.active.is_some_and(|a| self.tabs.contains(&a)) {
            self.active = Some(self.tabs[0]);
        }
        *self != before
    }

    /// The pane width this session wants in a window `viewport_w` px wide with a sidebar
    /// `sidebar_w` px wide.
    pub fn width(&self, viewport_w: f32, sidebar_w: f32) -> f32 {
        if self.wide { wide_width(viewport_w, sidebar_w) } else { normal_width(viewport_w, sidebar_w) }
    }
}

/// What the chat column must keep: the pane never takes more than the room less [`MAIN_MIN`]
/// (but never less than [`PANE_FLOOR`]).
fn room_cap(viewport_w: f32, sidebar_w: f32) -> f32 {
    (viewport_w - sidebar_w - MAIN_MIN).max(PANE_FLOOR)
}

/// The normal pane: [`NORMAL_SHARE`] of the room right of the sidebar, kept between
/// [`NORMAL_MIN`] and [`NORMAL_MAX`], and leaving the chat column [`MAIN_MIN`].
pub fn normal_width(viewport_w: f32, sidebar_w: f32) -> f32 {
    ((viewport_w - sidebar_w) * NORMAL_SHARE)
        .clamp(NORMAL_MIN, NORMAL_MAX)
        .min(room_cap(viewport_w, sidebar_w))
}

/// The wide pane: [`WIDE_SHARE`] of the room right of the sidebar, never narrower than the
/// normal pane nor wider than [`WIDE_MAX`], and leaving the chat column [`MAIN_MIN`].
pub fn wide_width(viewport_w: f32, sidebar_w: f32) -> f32 {
    let normal = normal_width(viewport_w, sidebar_w);
    ((viewport_w - sidebar_w) * WIDE_SHARE)
        .clamp(normal, WIDE_MAX)
        .min(room_cap(viewport_w, sidebar_w).max(normal))
}

/// The `+` menu's "Commonly used" kinds, app-wide, in pin order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pins {
    pub pinned: Vec<TabKind>,
}

impl Default for Pins {
    fn default() -> Self {
        Self {
            pinned: vec![TabKind::Review, TabKind::Files, TabKind::Subagents, TabKind::Context],
        }
    }
}

impl Pins {
    pub fn is_pinned(&self, kind: TabKind) -> bool {
        self.pinned.contains(&kind)
    }

    /// Pins `kind` at the end, or unpins it. Unbuilt placeholder tabs cannot be pinned.
    pub fn toggle(&mut self, kind: TabKind) {
        match self.pinned.iter().position(|k| *k == kind) {
            Some(index) => {
                self.pinned.remove(index);
            }
            None if kind.available() => self.pinned.push(kind),
            None => {}
        }
    }

    /// The menu's two groups: pinned available kinds in pin order, then the rest in [`TabKind::ALL`]
    /// order.
    pub fn groups(&self) -> (Vec<TabKind>, Vec<TabKind>) {
        let pinned: Vec<TabKind> = self
            .pinned
            .iter()
            .copied()
            .filter(|kind| kind.available())
            .collect();
        let rest = TabKind::ALL
            .into_iter()
            .filter(|kind| !pinned.contains(kind))
            .collect();
        (pinned, rest)
    }

    pub fn load() -> Self {
        file()
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| Self::parse(&data))
            .unwrap_or_default()
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let mut pins: Self = serde_json::from_slice(data).ok()?;
        let mut seen = Vec::new();
        pins.pinned.retain(|kind| {
            let fresh = !seen.contains(kind);
            seen.push(*kind);
            fresh
        });
        Some(pins)
    }

    pub fn save(&self) -> io::Result<()> {
        let path = file().ok_or_else(|| io::Error::other("Windows local application data is unavailable."))?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }
}

fn file() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Prime Agent Desktop").join("pane.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(tabs: &[TabKind], active: TabKind) -> PaneTabs {
        PaneTabs {
            tabs: tabs.to_vec(),
            active: Some(active),
            shown: true,
            wide: false,
        }
    }

    #[test]
    fn a_new_session_starts_empty_and_closed() {
        let p = PaneTabs::default();
        assert!(p.tabs.is_empty());
        assert_eq!(p.active, None);
        assert!(!p.shown && !p.wide);
    }

    #[test]
    fn open_adds_once_selects_and_shows_the_pane() {
        let mut p = PaneTabs::default();
        assert!(p.open(TabKind::Files));
        assert_eq!(p.tabs, [TabKind::Files]);
        assert_eq!(p.active, Some(TabKind::Files));
        assert!(p.shown);
        // Opening a second tab appends and selects it.
        assert!(p.open(TabKind::Review));
        assert_eq!(p.tabs, [TabKind::Files, TabKind::Review]);
        assert_eq!(p.active, Some(TabKind::Review));
        assert!(!p.open(TabKind::Review));
    }

    #[test]
    fn coming_soon_tabs_cannot_be_opened() {
        let mut p = PaneTabs::default();
        assert!(!p.open(TabKind::Terminal));
        assert!(!p.open(TabKind::Browser));
        assert!(p.tabs.is_empty());
        assert!(!p.shown);
    }

    #[test]
    fn closing_the_showing_tab_picks_its_right_then_left_neighbour() {
        let mut p = pane(&[TabKind::Review, TabKind::Files, TabKind::Subagents], TabKind::Files);
        assert!(p.close(1));
        assert_eq!(p.tabs, [TabKind::Review, TabKind::Subagents]);
        assert_eq!(p.active, Some(TabKind::Subagents));
        assert!(p.close(1));
        assert_eq!(p.active, Some(TabKind::Review));
        assert!(p.close_kind(TabKind::Review));
        assert!(p.tabs.is_empty());
        assert_eq!(p.active, None);
        assert!(p.open(TabKind::Preview));
        assert_eq!(p.active, Some(TabKind::Preview));
        assert!(!Pins::default().groups().1.contains(&TabKind::Preview));
        assert!(p.close_kind(TabKind::Preview));
        assert!(!p.close(0));
    }

    #[test]
    fn closing_another_tab_keeps_the_showing_one() {
        let mut p = pane(&[TabKind::Review, TabKind::Files, TabKind::Subagents], TabKind::Subagents);
        p.close(0);
        assert_eq!(p.active, Some(TabKind::Subagents));
        assert!(!p.close_kind(TabKind::Review));
    }

    #[test]
    fn reorder_moves_a_tab_and_keeps_the_selection() {
        let mut p = pane(&[TabKind::Review, TabKind::Files, TabKind::Subagents], TabKind::Review);
        assert!(p.reorder(0, 2));
        assert_eq!(p.tabs, [TabKind::Files, TabKind::Subagents, TabKind::Review]);
        assert_eq!(p.active, Some(TabKind::Review));
        assert!(!p.reorder(1, 1));
        assert!(!p.reorder(0, 9));
    }

    #[test]
    fn select_by_index() {
        let mut p = pane(&[TabKind::Review, TabKind::Files], TabKind::Review);
        assert!(p.select(1));
        assert_eq!(p.active, Some(TabKind::Files));
        assert!(!p.select(1));
        assert!(!p.select(7));
    }

    #[test]
    fn pins_toggle_and_split_the_menu() {
        let mut pins = Pins::default();
        let (pinned, rest) = pins.groups();
        assert_eq!(pinned, [TabKind::Review, TabKind::Files, TabKind::Subagents, TabKind::Context]);
        assert_eq!(rest, [TabKind::Terminal, TabKind::Browser]);
        pins.toggle(TabKind::Files);
        pins.toggle(TabKind::Browser);
        let (pinned, rest) = pins.groups();
        assert_eq!(pinned, [TabKind::Review, TabKind::Subagents, TabKind::Context]);
        assert_eq!(rest, [TabKind::Files, TabKind::Terminal, TabKind::Browser]);
        pins.toggle(TabKind::Files);
        let (pinned, _) = pins.groups();
        assert_eq!(pinned, [TabKind::Review, TabKind::Subagents, TabKind::Context, TabKind::Files]);
    }

    #[test]
    fn pane_state_round_trips_and_old_sessions_get_the_default() {
        let p = PaneTabs {
            tabs: vec![TabKind::Subagents, TabKind::Review],
            active: Some(TabKind::Review),
            shown: true,
            wide: true,
        };
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"subagents\""));
        assert_eq!(serde_json::from_str::<PaneTabs>(&json).unwrap(), p);
        // A history file from before tabs has no `pane`; a partial one keeps what it has.
        assert_eq!(serde_json::from_str::<PaneTabs>("{}").unwrap(), PaneTabs::default());
        let partial: PaneTabs = serde_json::from_str(r#"{"wide":true}"#).unwrap();
        assert!(partial.wide);
        assert!(partial.tabs.is_empty());
        assert_eq!(partial.active, None);
    }

    #[test]
    fn pins_parse_drops_duplicates_and_rejects_junk() {
        let pins = Pins::parse(br#"{"pinned":["files","files","terminal"]}"#).unwrap();
        assert_eq!(pins.pinned, [TabKind::Files, TabKind::Terminal]);
        assert!(Pins::parse(b"not json").is_none());
        assert!(Pins::parse(br#"{"pinned":["nope"]}"#).is_none());
    }

    #[test]
    fn wide_pane_takes_the_room_but_leaves_the_chat_column() {
        assert_eq!(wide_width(1280., 240.), 620.);
        // Never narrower than the normal pane, never wider than the cap.
        assert_eq!(wide_width(820., 240.), normal_width(820., 240.));
        assert_eq!(wide_width(3840., 0.), WIDE_MAX);
        let wide = PaneTabs { wide: true, ..PaneTabs::default() };
        assert_eq!(wide.width(1280., 0.), 768.);
    }

    #[test]
    fn sanitize_dedups_strips_unavailable_and_repairs_active() {
        let mut p = PaneTabs {
            tabs: vec![
                TabKind::Terminal,
                TabKind::Files,
                TabKind::Browser,
                TabKind::Files,
                TabKind::Review,
            ],
            active: Some(TabKind::Terminal),
            shown: true,
            wide: true,
        };
        assert!(p.sanitize());
        assert_eq!(p.tabs, vec![TabKind::Files, TabKind::Review]);
        assert_eq!(p.active, Some(TabKind::Files));
        assert!(p.shown);
        assert!(p.wide);

        let mut empty = PaneTabs {
            tabs: vec![TabKind::Terminal, TabKind::Browser],
            active: Some(TabKind::Browser),
            shown: true,
            wide: false,
        };
        assert!(empty.sanitize());
        assert!(empty.tabs.is_empty());
        assert_eq!(empty.active, None);
        assert!(!empty.shown);
    }

    #[test]
    fn normal_pane_sits_beside_the_chat_like_minimax() {
        // MiniMax's 1280 px window: about 480 px of pane beside a 560 px chat column.
        assert_eq!(normal_width(1280., 240.), 1040. * 0.46);
        assert_eq!(PaneTabs::default().width(1280., 240.), normal_width(1280., 240.));
        assert_eq!(normal_width(3840., 0.), NORMAL_MAX);
        // The CI screen (1024 px): the share still fits beside a MAIN_MIN chat column.
        assert_eq!(normal_width(1024., 240.), (1024. - 240.) * 0.46);
        assert!(1024. - 240. - normal_width(1024., 240.) >= MAIN_MIN);
        // The smallest window: the pane gives way to the chat column, down to the floor.
        assert_eq!(normal_width(820., 240.), PANE_FLOOR);
    }
}
