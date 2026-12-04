//! Ctrl+K command palette. Filtering, fuzzy ranking, sections and keyboard movement come from
//! Oxyn's command model (`oxyn_core::primitives::command::Palette`); the shell draws it with the
//! app's Hugeicons (Oxyn's `CommandPaletteEl` draws Unicode glyphs and ⌘ hints) and takes the
//! query from Oxyn's `ImeInput`. Only commands the app can run right now are listed, plus the
//! other sessions to jump to.

use oxyn_core::{
    ClockMs,
    primitives::command::{Command, Palette as Model, PaletteKey, PaletteOutcome, Section},
};

/// Sessions shown before anything is typed (the rest are found by searching).
const SUGGESTED_SESSIONS: usize = 5;

/// Something the palette can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    NewSession,
    OpenFolder,
    AttachFiles,
    MentionFile,
    ToggleSidebar,
    TogglePane,
    ShowReview,
    ShowFiles,
    ShowSubagents,
    RevealFolder,
    ToggleTheme,
    Settings,
    Stop,
    Session(usize),
}

impl Run {
    fn id(&self) -> String {
        match self {
            Run::NewSession => "new-session".into(),
            Run::OpenFolder => "open-folder".into(),
            Run::AttachFiles => "attach".into(),
            Run::MentionFile => "mention".into(),
            Run::ToggleSidebar => "sidebar".into(),
            Run::TogglePane => "pane".into(),
            Run::ShowReview => "review".into(),
            Run::ShowFiles => "files".into(),
            Run::ShowSubagents => "subagents".into(),
            Run::RevealFolder => "reveal".into(),
            Run::ToggleTheme => "theme".into(),
            Run::Settings => "settings".into(),
            Run::Stop => "stop".into(),
            Run::Session(i) => format!("session:{i}"),
        }
    }

    fn parse(id: &str) -> Option<Run> {
        Some(match id {
            "new-session" => Run::NewSession,
            "open-folder" => Run::OpenFolder,
            "attach" => Run::AttachFiles,
            "mention" => Run::MentionFile,
            "sidebar" => Run::ToggleSidebar,
            "pane" => Run::TogglePane,
            "review" => Run::ShowReview,
            "files" => Run::ShowFiles,
            "subagents" => Run::ShowSubagents,
            "reveal" => Run::RevealFolder,
            "theme" => Run::ToggleTheme,
            "settings" => Run::Settings,
            "stop" => Run::Stop,
            other => Run::Session(other.strip_prefix("session:")?.parse().ok()?),
        })
    }
}

/// What the shell knows when the palette opens.
pub struct Context<'a> {
    pub busy: bool,
    pub can_attach: bool,
    pub dark: bool,
    pub sidebar_open: bool,
    pub pane_open: bool,
    /// (index, title, folder) of every session but the active one, most recent first.
    pub sessions: Vec<(usize, String, &'a str)>,
}

fn command(run: Run, label: &str, icon: &str, group: &str) -> Command {
    Command::new(&run.id(), label).icon(icon).group(group)
}

/// What a key or click did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Stay open (the selection or query moved).
    Stay,
    /// Close without running anything.
    Close,
    /// Close and run this.
    Run(Run),
}

pub struct CommandPalette {
    pub model: Model,
}

impl CommandPalette {
    pub fn new(cx: Context) -> Self {
        let mut items = vec![
            command(Run::NewSession, "New session", "add-circle", "Actions")
                .shortcut("Ctrl+N")
                .keywords(&["chat", "start"])
                .suggested(),
            command(Run::OpenFolder, "Open folder…", "folder-plus", "Actions")
                .shortcut("Ctrl+O")
                .keywords(&["workspace", "project"])
                .suggested(),
        ];
        if cx.can_attach {
            items.push(
                command(Run::AttachFiles, "Attach files…", "paperclip", "Actions")
                    .shortcut("Ctrl+Shift+A")
                    .keywords(&["add", "file", "photo", "image"])
                    .suggested(),
            );
        }
        if !cx.busy {
            items.push(
                command(Run::MentionFile, "Mention a file or folder", "at-sign", "Actions")
                    .shortcut("@")
                    .keywords(&["reference", "context", "file", "folder"]),
            );
        }
        if cx.busy {
            items.push(command(Run::Stop, "Stop the run", "square", "Actions").shortcut("Esc").suggested());
        }
        items.extend([
            command(
                Run::ToggleSidebar,
                if cx.sidebar_open { "Hide sidebar" } else { "Show sidebar" },
                "panel-left",
                "View",
            )
            .shortcut("Ctrl+B")
            .suggested(),
            command(
                Run::TogglePane,
                if cx.pane_open { "Hide right panel" } else { "Show right panel" },
                "panel-right",
                "View",
            )
            .shortcut("Ctrl+Alt+B"),
            command(Run::ShowReview, "Review changes", "git-compare", "View")
                .shortcut("Ctrl+Shift+G")
                .keywords(&["diff", "git"]),
            command(Run::ShowFiles, "Browse files", "files", "View")
                .shortcut("Ctrl+P")
                .keywords(&["tree", "explorer", "open"]),
            command(Run::ShowSubagents, "Show subagents", "network", "View"),
            command(Run::RevealFolder, "Show folder in Explorer", "folder-open", "View").keywords(&["reveal", "finder"]),
            command(
                Run::ToggleTheme,
                if cx.dark { "Light theme" } else { "Dark theme" },
                if cx.dark { "sun" } else { "moon" },
                "View",
            )
            .shortcut("Ctrl+Shift+L")
            .keywords(&["theme", "appearance", "dark", "light"]),
            command(Run::Settings, "Providers and API keys", "settings", "View")
                .shortcut("Ctrl+,")
                .keywords(&["settings", "preferences", "provider", "api key", "model", "subq", "savant"]),
        ]);
        for (n, (index, title, folder)) in cx.sessions.into_iter().enumerate() {
            let mut session = Command::new(&Run::Session(index).id(), &title)
                .icon("message-square")
                .group("Sessions")
                .hint(folder);
            if n < SUGGESTED_SESSIONS {
                session = session.suggested();
            }
            items.push(session);
        }
        let mut model = Model::new(items);
        // No assistant fallback row and no scope prefixes: nothing here would act on them.
        model.ask_fallback = false;
        model.scopes = false;
        Self { model }
    }

    /// The query changed (typing, IME commit, paste).
    pub fn set_query(&mut self, query: &str) {
        if query != self.model.query {
            self.model.set_query(query);
        }
    }

    /// Sections and rows as drawn.
    pub fn sections(&self) -> Vec<Section> {
        self.model.sections()
    }

    /// A navigation key. Escape always closes (one press, whatever is typed).
    pub fn key(&mut self, key: PaletteKey, now: ClockMs) -> Outcome {
        if key == PaletteKey::Escape {
            return Outcome::Close;
        }
        let outcome = self.model.key(key, now);
        Self::outcome(outcome)
    }

    /// Row `item` (an index into the items) was clicked.
    pub fn click(&mut self, item: usize, now: ClockMs) -> Outcome {
        let outcome = self.model.run(item, now);
        Self::outcome(outcome)
    }

    fn outcome(outcome: PaletteOutcome) -> Outcome {
        match outcome {
            PaletteOutcome::Run(id, _) => Run::parse(&id).map_or(Outcome::Close, Outcome::Run),
            PaletteOutcome::Close => Outcome::Close,
            PaletteOutcome::Ask(_) | PaletteOutcome::None => Outcome::Stay,
        }
    }
}

/// Converts Oxyn's char ranges into byte ranges of `text` (for `StyledText` highlights).
pub fn byte_ranges(text: &str, ranges: &[(usize, usize)]) -> Vec<std::ops::Range<usize>> {
    let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for &(start, end) in ranges {
        let (Some(&a), Some(&b)) = (offsets.get(start), offsets.get(end.min(offsets.len() - 1))) else {
            continue;
        };
        if a >= b {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.end >= a => last.end = last.end.max(b),
            _ => out.push(a..b),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(busy: bool) -> CommandPalette {
        CommandPalette::new(Context {
            busy,
            can_attach: !busy,
            dark: true,
            sidebar_open: true,
            pane_open: false,
            sessions: vec![
                (3, "Fix the cache".into(), "tern"),
                (2, "Port the shell".into(), "prime"),
                (1, "Old one".into(), "prime"),
                (0, "Older".into(), "prime"),
                (7, "Six".into(), "prime"),
                (8, "Seven".into(), "prime"),
            ],
        })
    }

    fn first(p: &CommandPalette) -> Option<Run> {
        let item = p.model.active_item()?;
        Run::parse(&p.model.items[item].id)
    }

    fn ids(p: &CommandPalette) -> Vec<String> {
        p.model.items.iter().map(|c| c.id.clone()).collect()
    }

    #[test]
    fn fuzzy_ranking_puts_the_best_match_first() {
        let mut p = palette(false);
        p.set_query("theme");
        assert_eq!(first(&p), Some(Run::ToggleTheme));
        // Letters in order across a label.
        p.set_query("rvw");
        assert_eq!(first(&p), Some(Run::ShowReview));
        // Keywords count.
        p.set_query("diff");
        assert_eq!(first(&p), Some(Run::ShowReview));
        // A label prefix beats a later word.
        p.set_query("new");
        assert_eq!(first(&p), Some(Run::NewSession));
        p.set_query("cache");
        assert_eq!(first(&p), Some(Run::Session(3)));
        p.set_query("qqq");
        assert!(p.sections().is_empty());
    }

    #[test]
    fn enter_runs_the_active_row_and_arrows_move() {
        let mut p = palette(false);
        p.set_query("shell");
        assert_eq!(p.key(PaletteKey::Enter, ClockMs(0)), Outcome::Run(Run::Session(2)));
        let mut p = palette(false);
        assert_eq!(first(&p), Some(Run::NewSession));
        p.key(PaletteKey::Down, ClockMs(0));
        assert_eq!(first(&p), Some(Run::OpenFolder));
        p.key(PaletteKey::Up, ClockMs(0));
        p.key(PaletteKey::Up, ClockMs(0));
        // Wraps to the last row.
        let last = *p.model.flat().last().unwrap();
        assert_eq!(p.model.active_item(), Some(last));
    }

    #[test]
    fn empty_query_shows_suggestions_and_recent_sessions() {
        let p = palette(false);
        let sections = p.sections();
        let labels: Vec<&str> = sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Actions", "View", "Sessions"]);
        let sessions = sections.last().unwrap();
        assert_eq!(sessions.rows.len(), SUGGESTED_SESSIONS);
        // The sixth session is still found by searching.
        let mut p = palette(false);
        p.set_query("seven");
        assert_eq!(first(&p), Some(Run::Session(8)));
    }

    #[test]
    fn settings_are_found_by_provider_words() {
        for query in ["settings", "api key", "subq", "providers"] {
            let mut p = palette(false);
            p.set_query(query);
            assert_eq!(first(&p), Some(Run::Settings), "{query}");
        }
    }

    #[test]
    fn only_runnable_commands_are_listed() {
        assert!(!ids(&palette(false)).contains(&"stop".into()));
        assert!(ids(&palette(true)).contains(&"stop".into()));
        assert!(!ids(&palette(true)).contains(&"attach".into()));
        assert!(!ids(&palette(true)).contains(&"mention".into()));
        for id in ids(&palette(true)).iter().chain(ids(&palette(false)).iter()) {
            assert!(Run::parse(id).is_some(), "{id} does not run");
        }
    }

    #[test]
    fn escape_closes_at_once_and_clicks_run() {
        let mut p = palette(false);
        p.set_query("x");
        assert_eq!(p.key(PaletteKey::Escape, ClockMs(0)), Outcome::Close);
        let theme = p.model.items.iter().position(|c| c.id == "theme").unwrap();
        assert_eq!(p.click(theme, ClockMs(0)), Outcome::Run(Run::ToggleTheme));
    }

    #[test]
    fn highlight_ranges_become_byte_ranges() {
        assert_eq!(byte_ranges("Open folder…", &[(0, 4), (5, 6)]), [0..4, 5..6]);
        assert_eq!(byte_ranges("é théme", &[(2, 3), (3, 4), (4, 5)]), [3..7]);
        assert_eq!(byte_ranges("ab", &[(0, 9)]), [0..2]);
    }
}
