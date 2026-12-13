//! Full-window settings (Ctrl+,, the sidebar's Settings entry, or the palette), laid out like
//! MiniMax Code's: "Return to app", a search field and the page list on the left in MiniMax's
//! three groups, and a centred column of grouped rounded cards on the right.
//!
//! Every MiniMax page is here. Pages backed by something real in the app are wired (General,
//! Appearance, Keyboard shortcuts, Providers, Connection); the rest say plainly that they are
//! coming and show nothing pretend.
//!
//! Providers: every provider Prime Agent can run on with its official logo and key status. A
//! click opens the provider: Add key / Replace / Remove (Windows Credential Manager), a real
//! Test connection, the default model, and the provider's whole model list fetched from its own
//! API, grouped by category, searchable, each model switched on or off.
//!
//! Buttons are the kit's `ButtonEl`, text fields the kit's `ImeInput`; the key field is the app's
//! masked `SecretInput` (the kit has no masked input). The kit's settings screens are sample-data
//! screens and cannot be fed provider rows.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui::{
    AnimationExt, AnyElement, App, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, Render, SpringAnimation, SpringConfig, SpringPlayback, Stateful, Window,
    div, prelude::*, px,
};
use prime_ui_core::primitives::button::{ButtonSize, ButtonVariant};
use prime_ui::{ButtonEl, ImeEvent, ImeInput};

use crate::{
    agent,
    assets::icon,
    brands, clock, crash, doctor,
    glide::Glide,
    model_catalog::{self, Catalog, Category, Model, Source},
    motion::{self, Reveal},
    prefs::{Accent, ThemeChoice},
    provider_test::{self, Outcome},
    providers::{
        self, CUSTOM, DefaultModel, KeyState, PROVIDERS, ProviderSpec, ProvidersFile, SUBQ, Sync, TestStyle,
    },
    secret::{self, KeyStore, Secret},
    secret_input::{SecretEvent, SecretInput},
    theme::{MONO, Palette, radius, text},
    update::{self, Status, Updater},
};

gpui::actions!(settings, [OpenSettings, CloseSettings]);

pub const CONTEXT: &str = "Settings";
const COLUMN: f32 = 720.;
const NAV_WIDTH: f32 = 240.;

/// What the settings screen tells the shell.
pub enum SettingsEvent {
    Close,
    /// Appearance: the theme the user picked.
    Theme(ThemeChoice),
    /// Appearance: the accent colour the user picked.
    Accent(Accent),
    /// General: "Check for updates automatically" turned on or off.
    CheckUpdates(bool),
    /// Appearance: "Reduce motion" turned on or off.
    ReduceMotion(bool),
}

impl EventEmitter<SettingsEvent> for SettingsView {}

/// MiniMax's settings pages, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Appearance,
    Voice,
    Shortcuts,
    Personalization,
    Browser,
    Plugins,
    Skills,
    Mcp,
    Agents,
    Hooks,
    Providers,
    Usage,
    Connection,
    Account,
}

impl Page {
    pub const GROUPS: [(&'static str, &'static [Page]); 3] = [
        (
            "Preferences",
            &[Page::General, Page::Appearance, Page::Voice, Page::Shortcuts, Page::Personalization, Page::Browser],
        ),
        ("Plugins", &[Page::Plugins, Page::Skills, Page::Mcp, Page::Agents, Page::Hooks]),
        ("Management", &[Page::Providers, Page::Usage, Page::Connection, Page::Account]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::Voice => "Voice",
            Page::Shortcuts => "Keyboard shortcuts",
            Page::Personalization => "Personalization",
            Page::Browser => "Browser",
            Page::Plugins => "Plugins",
            Page::Skills => "Skills",
            Page::Mcp => "MCP",
            Page::Agents => "Agents",
            Page::Hooks => "Hooks",
            Page::Providers => "Providers",
            Page::Usage => "Usage",
            Page::Connection => "Connection",
            Page::Account => "Account",
        }
    }

    /// Its name in `PRIME_DESKTOP_OPEN=settings:<key>` (CI screenshots).
    pub fn key(self) -> &'static str {
        match self {
            Page::General => "general",
            Page::Appearance => "appearance",
            Page::Voice => "voice",
            Page::Shortcuts => "shortcuts",
            Page::Personalization => "personalization",
            Page::Browser => "browser",
            Page::Plugins => "plugins",
            Page::Skills => "skills",
            Page::Mcp => "mcp",
            Page::Agents => "agents",
            Page::Hooks => "hooks",
            Page::Providers => "providers",
            Page::Usage => "usage",
            Page::Connection => "connection",
            Page::Account => "account",
        }
    }

    pub fn all() -> impl Iterator<Item = Page> {
        Page::GROUPS.iter().flat_map(|(_, pages)| pages.iter().copied())
    }

    pub fn from_key(key: &str) -> Option<Page> {
        let key = key.trim().to_ascii_lowercase();
        Page::all().find(|page| page.key() == key)
    }

    fn icon(self) -> &'static str {
        match self {
            Page::General => "settings",
            Page::Appearance => "sun",
            Page::Voice => "mic",
            Page::Shortcuts => "command",
            Page::Personalization => "sparkles",
            Page::Browser => "globe",
            Page::Plugins => "plug",
            Page::Skills => "brain",
            Page::Mcp => "network",
            Page::Agents => "bot",
            Page::Hooks => "wrench",
            Page::Providers => "cpu",
            Page::Usage => "gauge",
            Page::Connection => "terminal",
            Page::Account => "user",
        }
    }

    /// One line under the page title.
    fn blurb(self) -> &'static str {
        match self {
            Page::General => "The app itself: language, motion, where it keeps its files, and its version.",
            Page::Appearance => "Theme and how the app looks.",
            Page::Voice => "Talk to Prime Agent instead of typing.",
            Page::Shortcuts => "Every keyboard shortcut the app answers.",
            Page::Personalization => "What Prime Agent should know about you, and what it remembers.",
            Page::Browser => "A browser Prime Agent can drive and the pages it opens.",
            Page::Plugins => "Add-ons that give Prime Agent new tools.",
            Page::Skills => "Reusable instructions Prime Agent can load for a task.",
            Page::Mcp => "Model Context Protocol servers Prime Agent can call.",
            Page::Agents => "The subagents Prime Agent can hand work to, their models and prompts.",
            Page::Hooks => "Commands that run when Prime Agent does something.",
            Page::Providers => {
                "Add a key to run Prime Agent on that provider's models. Keys never leave this machine except in requests to the provider."
            }
            Page::Usage => "Tokens and spend across sessions.",
            Page::Connection => "How the app reaches Prime Agent.",
            Page::Account => "Who is signed in.",
        }
    }

    /// What a page that is not built yet will hold (MiniMax's rows for it). Empty for built pages.
    fn planned(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Page::Voice => &[
                ("Voice input", "Dictate a message with the composer's microphone."),
                ("Input device", "Which microphone to use."),
                ("Language", "The language you speak."),
            ],
            Page::Personalization => &[
                ("About you", "A short note Prime Agent reads at the start of every session."),
                ("Memory", "Let Prime Agent remember things across sessions, and review what it keeps."),
            ],
            Page::Browser => &[
                ("Browser for Prime Agent", "Let Prime Agent open and read pages in a browser it controls."),
                ("Links", "Where web links and local previews open."),
                ("Browser data", "Import or clear cookies the agent's browser uses."),
            ],
            Page::Plugins => &[("Plugins", "Install, update and switch off plugins.")],
            Page::Skills => &[
                ("Skills", "Built-in and personal skills, each with a switch."),
                ("Market", "Find skills others have shared."),
            ],
            Page::Mcp => &[("MCP servers", "Add a server by command or URL, see its tools, switch it off.")],
            Page::Agents => &[
                ("Agents", "Explore, Worker, Verifier and your own."),
                ("Model and prompt", "Each agent's model and system prompt."),
            ],
            Page::Hooks => &[("Hooks", "Run a command on an event (before a tool runs, after a turn), with a matcher.")],
            Page::Usage => &[
                ("Token usage", "Input, output and cached tokens per day and per session."),
                ("Spend", "What those tokens cost at each provider's prices."),
            ],
            Page::Account => &[(
                "Account",
                "The desktop app has no Prime account today: provider keys stay in this PC's Credential Manager.",
            )],
            _ => &[],
        }
    }
}

/// Every keyboard shortcut the app answers, by where it works: the app-wide ones bound in
/// src/main.rs, the composer's (src/input.rs) and the ones inside the palette and pickers. The
/// rest of the UI shows no key hints; this page (Settings > Keyboard shortcuts) is where they
/// are listed. Entries are (section, action, keys).
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("App", "New session", "Ctrl+N"),
    ("App", "Open folder", "Ctrl+O"),
    ("App", "Attach files", "Ctrl+Shift+A"),
    ("App", "Command palette and search", "Ctrl+K"),
    ("App", "Settings", "Ctrl+,"),
    ("App", "Show or hide the sidebar", "Ctrl+B"),
    ("App", "Show or hide the right panel", "Ctrl+Alt+B"),
    ("App", "Files tab", "Ctrl+P"),
    ("App", "Review tab", "Ctrl+Shift+G"),
    ("App", "Light or dark theme", "Ctrl+Shift+L"),
    ("App", "Stop the run, close a menu or Settings", "Esc"),
    ("Composer", "Send", "Enter"),
    ("Composer", "New line", "Shift+Enter"),
    ("Composer", "Recall a previous message", "Up"),
    ("Composer", "Mention a file or folder", "@"),
    ("Palette and pickers", "Move through the list", "Up+Down"),
    ("Palette and pickers", "Run or insert the selected row", "Enter"),
    ("Palette and pickers", "Next group (palette), open a folder (mentions)", "Tab"),
    ("Palette and pickers", "Close", "Esc"),
];

enum TestState {
    Running,
    Done(Outcome),
}

/// A line under a row: what just happened.
struct Notice {
    ok: bool,
    text: String,
}

pub struct SettingsView {
    focus: FocusHandle,
    palette: Palette,
    theme: ThemeChoice,
    accent: Accent,
    page: Page,
    /// The provider whose page is open (Providers).
    selected: Option<&'static str>,
    store: &'static dyn KeyStore,
    file: ProvidersFile,
    file_error: Option<String>,
    states: HashMap<&'static str, Result<KeyState, String>>,
    /// The row whose key field is open.
    editing: Option<&'static str>,
    key_input: Entity<SecretInput>,
    nav_search: Entity<ImeInput>,
    search: Entity<ImeInput>,
    model_search: Entity<ImeInput>,
    custom_url: Entity<ImeInput>,
    custom_models: Entity<ImeInput>,
    tests: HashMap<&'static str, TestState>,
    /// The row whose default-model list is open.
    model_list: Option<&'static str>,
    notices: HashMap<&'static str, Notice>,
    /// `models.json` state worth telling (a foreign entry, a write error).
    sync_note: Option<(bool, String)>,
    /// Each provider's last fetched model list.
    catalogs: HashMap<&'static str, Catalog>,
    fetching: HashSet<&'static str>,
    fetch_errors: HashMap<&'static str, String>,
    /// Category groups opened or closed against their default (chat-capable ones start open).
    flipped: HashSet<(&'static str, Category)>,
    /// The app's updater (General > About).
    updater: Entity<Updater>,
    /// The page list's gliding hover highlight and active pill glide (src/glide.rs).
    nav_glide: Glide,
    nav_active: Glide,
    /// Cross-fade + slight slide when switching pages or toggling default-model list.
    page_reveal: Reveal,
    model_list_reveal: Reveal,
    /// Real local engine and Python kernel health check (Settings > Connection).
    doctor_report: Option<doctor::DoctorReport>,
    doctor_busy: bool,
    doctor_note: Option<(bool, String)>,
}

impl SettingsView {
    pub fn new(
        palette: Palette,
        theme: ThemeChoice,
        accent: Accent,
        page: Page,
        provider: Option<&'static str>,
        updater: Entity<Updater>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&updater, |_, _, cx| cx.notify()).detach();
        let key_input = cx.new(|cx| SecretInput::new(cx, "Paste the API key", palette));
        cx.subscribe_in(&key_input, window, |view, _, event: &SecretEvent, window, cx| match event {
            SecretEvent::Submit => {
                if let Some(id) = view.editing {
                    view.save_key(id, window, cx);
                }
            }
            SecretEvent::Cancel => view.close_editor(window, cx),
        })
        .detach();
        let text_field = |placeholder: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = ImeInput::new(cx, placeholder);
                input.set_theme(palette.theme, cx);
                input
            })
        };
        let nav_search = text_field("Search settings", cx);
        let search = text_field("Search providers", cx);
        let model_search = text_field("Search models", cx);
        for input in [&nav_search, &search, &model_search] {
            cx.subscribe(input, |_, _, event: &ImeEvent, cx| {
                if *event == ImeEvent::Changed {
                    cx.notify();
                }
            })
            .detach();
        }
        let custom_url = text_field("https://host:port/v1", cx);
        let custom_models = text_field("model-a, model-b", cx);
        let (file, file_error) = match ProvidersFile::load() {
            Ok(file) => (file, None),
            Err(error) => (ProvidersFile::default(), Some(format!("providers.json · {error}"))),
        };
        let settings = file.settings(CUSTOM);
        let url = settings.base_url.clone().unwrap_or_default();
        let models = settings.models.join(", ");
        custom_url.update(cx, |input, cx| input.set_text(&url, cx));
        custom_models.update(cx, |input, cx| input.set_text(&models, cx));
        let store = secret::store();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut page_reveal = Reveal::with_durations(
            motion::reduced(),
            Duration::from_millis(160),
            Duration::from_millis(100),
        );
        page_reveal.set(true, Instant::now());
        let model_list_reveal = Reveal::with_durations(
            motion::reduced(),
            Duration::from_millis(160),
            Duration::from_millis(120),
        );
        let mut view = Self {
            updater,
            nav_glide: Glide::new(),
            nav_active: Glide::new(),
            page_reveal,
            model_list_reveal,
            focus,
            palette,
            theme,
            accent,
            page,
            selected: None,
            store,
            file,
            file_error,
            states: HashMap::new(),
            editing: None,
            key_input,
            nav_search,
            search,
            model_search,
            custom_url,
            custom_models,
            tests: HashMap::new(),
            model_list: None,
            notices: HashMap::new(),
            sync_note: None,
            catalogs: HashMap::new(),
            fetching: HashSet::new(),
            fetch_errors: HashMap::new(),
            flipped: HashSet::new(),
            doctor_report: None,
            doctor_busy: false,
            doctor_note: None,
        };
        if let Some(id) = provider.and_then(providers::spec).map(|spec| spec.id) {
            view.page = Page::Providers;
            view.selected = Some(id);
        }
        let target_provider = view.selected;
        // Load cached catalogs & Windows Credential Manager states off the UI thread so Settings
        // opens immediately without frame-drop stalls.
        let bg = cx.background_executor().spawn(async move {
            let catalogs: HashMap<&'static str, Catalog> = PROVIDERS
                .iter()
                .filter_map(|spec| Catalog::load(spec.id).map(|catalog| (spec.id, catalog)))
                .collect();
            let states: HashMap<&'static str, Result<KeyState, String>> = PROVIDERS
                .iter()
                .map(|spec| (spec.id, providers::key_state(store, spec)))
                .collect();
            (catalogs, states)
        });
        cx.spawn(async move |view, cx| {
            let (catalogs, states) = bg.await;
            let _ = view.update(cx, |view, cx| {
                for (id, cat) in catalogs {
                    view.catalogs.entry(id).or_insert(cat);
                }
                view.states = states;
                if let Some(id) = target_provider {
                    view.open_provider(id, cx);
                }
                cx.notify();
            });
        })
        .detach();
        view
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        self.key_input.update(cx, |input, cx| input.set_palette(palette, cx));
        for input in [&self.nav_search, &self.search, &self.model_search, &self.custom_url, &self.custom_models] {
            input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
        }
        cx.notify();
    }

    pub fn set_theme_choice(&mut self, theme: ThemeChoice, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn set_accent(&mut self, accent: Accent, cx: &mut Context<Self>) {
        self.accent = accent;
        cx.notify();
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page || self.selected.is_some() {
            self.page_reveal = Reveal::with_durations(
                motion::reduced(),
                Duration::from_millis(160),
                Duration::from_millis(100),
            );
            self.page_reveal.set(true, Instant::now());
        }
        self.page = page;
        self.selected = None;
        self.model_list = None;
        self.model_list_reveal.set(false, Instant::now());
        cx.notify();
    }

    fn refresh_states(&mut self) {
        self.states = PROVIDERS
            .iter()
            .map(|spec| (spec.id, providers::key_state(self.store, spec)))
            .collect();
    }

    fn state(&self, id: &str) -> KeyState {
        match self.states.get(id) {
            Some(Ok(state)) => state.clone(),
            _ => KeyState::Missing,
        }
    }

    fn save_file(&mut self) {
        self.file_error = self.file.save().err().map(|error| format!("providers.json · {error}"));
    }

    /// Puts `models.json` in line with the keys (SubQ and the custom endpoint live there).
    fn sync_models_json(&mut self) {
        let Some(path) = providers::models_json_path() else {
            self.sync_note = Some((false, "Prime Agent's folder (~/.prime/agent) could not be located.".into()));
            return;
        };
        let states = self.states.clone();
        let connected = move |spec: &ProviderSpec| matches!(states.get(spec.id), Some(Ok(state)) if state.connected());
        let before = self.file.managed.clone();
        self.sync_note = match providers::sync_models_json(&path, &mut self.file, &connected) {
            Ok(notes) => notes.into_iter().find_map(|note| match note {
                Sync::Foreign(id) => Some((
                    false,
                    format!(
                        "{} already defines \"{id}\"; the app leaves that entry alone and Prime Agent uses it as written.",
                        path.display()
                    ),
                )),
                _ => None,
            }),
            Err(error) => Some((false, error)),
        };
        if self.file.managed != before {
            self.save_file();
        }
    }

    /// The key a request to `spec` carries: Credential Manager, else the app's environment.
    fn key_for(&self, spec: &ProviderSpec) -> Result<Option<Secret>, String> {
        match self.store.get(spec.id) {
            Ok(Some(key)) => Ok(Some(key)),
            Ok(None) => Ok(std::env::var(spec.env).ok().and_then(|raw| Secret::parse(&raw).ok())),
            Err(error) => Err(format!("Could not read the key: {error}")),
        }
    }

    // ── key editing ──

    fn open_editor(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = Some(id);
        self.notices.remove(id);
        self.key_input.update(cx, |input, cx| input.clear(cx));
        let handle = self.key_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.key_input.update(cx, |input, cx| input.clear(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn save_key(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let secret = match self.key_input.read(cx).secret() {
            Ok(secret) => secret,
            Err(problem) => {
                self.notices.insert(id, Notice { ok: false, text: problem.into() });
                cx.notify();
                return;
            }
        };
        if let Err(error) = self.store.set(id, &secret) {
            self.notices.insert(id, Notice { ok: false, text: format!("Could not save the key: {error}") });
            cx.notify();
            return;
        }
        drop(secret);
        self.refresh_states();
        self.sync_models_json();
        self.notices.insert(
            id,
            Notice {
                ok: true,
                text: format!("Saved to {}. New sessions start with it.", self.store.describe()),
            },
        );
        self.close_editor(window, cx);
        self.test(id, cx);
        self.fetch_models(id, cx);
    }

    fn remove_key(&mut self, id: &'static str, cx: &mut Context<Self>) {
        match self.store.delete(id) {
            Ok(()) => {
                self.refresh_states();
                self.tests.remove(id);
                if self.file.default_model.as_ref().is_some_and(|d| d.provider == id) {
                    self.file.default_model = None;
                    self.save_file();
                }
                self.sync_models_json();
                let text = if self.state(id) == KeyState::Environment {
                    "Removed from Credential Manager. The app's environment still sets this key.".to_owned()
                } else {
                    "Removed. New sessions start without it.".to_owned()
                };
                self.notices.insert(id, Notice { ok: true, text });
            }
            Err(error) => {
                self.notices.insert(id, Notice { ok: false, text: format!("Could not remove the key: {error}") });
            }
        }
        cx.notify();
    }

    fn save_custom(&mut self, cx: &mut Context<Self>) {
        let url = self.custom_url.read(cx).text().trim().to_owned();
        let models = providers::parse_model_list(self.custom_models.read(cx).text());
        if !providers::valid_base_url(&url) {
            self.notices.insert(CUSTOM, Notice { ok: false, text: "Enter the base URL with http:// or https://.".into() });
            cx.notify();
            return;
        }
        if models.is_empty() {
            self.notices.insert(CUSTOM, Notice { ok: false, text: "List at least one model id.".into() });
            cx.notify();
            return;
        }
        let settings = self.file.settings_mut(CUSTOM);
        settings.base_url = Some(url);
        settings.models = models;
        self.save_file();
        self.sync_models_json();
        self.notices.insert(CUSTOM, Notice { ok: true, text: "Endpoint saved.".into() });
        cx.notify();
    }

    // ── test connection ──

    fn test(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some(spec) = providers::spec(id) else { return };
        let Some(base_url) = self.file.base_url(spec) else {
            self.notices.insert(id, Notice { ok: false, text: "Set the endpoint's base URL first.".into() });
            cx.notify();
            return;
        };
        let key = match self.key_for(spec) {
            Ok(Some(key)) => key,
            Ok(None) => {
                self.notices.insert(id, Notice { ok: false, text: "Add a key to test the connection.".into() });
                cx.notify();
                return;
            }
            Err(error) => {
                self.notices.insert(id, Notice { ok: false, text: error });
                cx.notify();
                return;
            }
        };
        self.tests.insert(id, TestState::Running);
        self.notices.remove(id);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { provider_test::test(spec, &base_url, &key) })
                .await;
            let _ = view.update(cx, |view, cx| {
                // A fetched model list already decides the default-model choices.
                if outcome.ok && !outcome.models.is_empty() && !view.catalogs.contains_key(id) {
                    view.file.remember_models(id, outcome.models.clone());
                    view.save_file();
                }
                view.tests.insert(id, TestState::Done(outcome));
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_default(&mut self, choice: Option<DefaultModel>, cx: &mut Context<Self>) {
        self.file.default_model = choice;
        self.model_list_reveal.set(false, Instant::now());
        self.save_file();
        cx.notify();
    }

    // ── model lists ──

    /// Lists without a key are public (OpenRouter, SubQ) or the user's own server.
    fn lists_without_key(spec: &ProviderSpec) -> bool {
        matches!(spec.test, TestStyle::OpenRouter | TestStyle::Subq) || spec.id == CUSTOM
    }

    fn open_provider(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.page_reveal = Reveal::with_durations(
                motion::reduced(),
                Duration::from_millis(160),
                Duration::from_millis(100),
            );
            self.page_reveal.set(true, Instant::now());
        }
        self.selected = Some(id);
        self.model_list = None;
        self.model_list_reveal.set(false, Instant::now());
        self.model_search.update(cx, |input, cx| input.set_text("", cx));
        let Some(spec) = providers::spec(id) else { return };
        let has_key = matches!(self.key_for(spec), Ok(Some(_)));
        if !self.catalogs.contains_key(id) && (has_key || Self::lists_without_key(spec)) && self.file.base_url(spec).is_some() {
            self.fetch_models(id, cx);
        }
        cx.notify();
    }

    fn fetch_models(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some(spec) = providers::spec(id) else { return };
        if self.fetching.contains(id) {
            return;
        }
        let Some(base_url) = self.file.base_url(spec) else {
            self.fetch_errors.insert(id, "Set the endpoint's base URL first.".into());
            cx.notify();
            return;
        };
        let key = match self.key_for(spec) {
            Ok(key) => key,
            Err(error) => {
                self.fetch_errors.insert(id, error);
                cx.notify();
                return;
            }
        };
        if key.is_none() && !Self::lists_without_key(spec) {
            self.fetch_errors.insert(id, format!("Add a key to fetch {}'s model list.", spec.name));
            cx.notify();
            return;
        }
        self.fetching.insert(id);
        self.fetch_errors.remove(id);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { provider_test::list_models(spec, &base_url, key.as_ref()) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.fetching.remove(id);
                match result {
                    Ok(models) => {
                        let catalog = Catalog { fetched_at: model_catalog::now_s(), models };
                        if let Err(error) = catalog.save(id) {
                            view.fetch_errors.insert(id, format!("Fetched, but the list could not be kept for next time: {error}"));
                        }
                        view.catalogs.insert(id, catalog);
                        view.remember_enabled(id);
                    }
                    Err(error) => {
                        view.fetch_errors.insert(id, error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The default-model picker offers the switched-on chat models of the fetched list.
    fn remember_enabled(&mut self, id: &'static str) {
        let Some(catalog) = self.catalogs.get(id) else { return };
        let ids: Vec<String> = catalog
            .models
            .iter()
            .filter(|model| model.category.chat_capable() && self.file.model_enabled(id, model))
            .map(|model| model.id.clone())
            .collect();
        self.file.remember_models(id, ids);
        self.save_file();
    }

    fn toggle_model(&mut self, id: &'static str, model: &Model, cx: &mut Context<Self>) {
        let on = !self.file.model_enabled(id, model);
        self.file.set_model_enabled(id, model, on);
        if !on && self.file.default_model.as_ref().is_some_and(|d| d.provider == id && d.model == model.id) {
            self.file.default_model = None;
        }
        self.remember_enabled(id);
        cx.notify();
    }

    /// Switches a whole category on or off.
    fn set_group(&mut self, id: &'static str, category: Category, on: bool, cx: &mut Context<Self>) {
        let Some(catalog) = self.catalogs.get(id) else { return };
        let members: Vec<Model> = catalog.models.iter().filter(|m| m.category == category).cloned().collect();
        for model in &members {
            self.file.set_model_enabled(id, model, on);
        }
        if !on
            && self
                .file
                .default_model
                .as_ref()
                .is_some_and(|d| d.provider == id && members.iter().any(|m| m.id == d.model))
        {
            self.file.default_model = None;
        }
        self.remember_enabled(id);
        cx.notify();
    }

    fn group_open(&self, id: &'static str, category: Category) -> bool {
        category.chat_capable() != self.flipped.contains(&(id, category))
    }
}

// ── drawing ──

impl SettingsView {
    fn nav(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let query = self.nav_search.read(cx).text().trim().to_lowercase();
        let glide = &self.nav_glide;
        let active_glide = &self.nav_active;
        glide.select(None);
        active_glide.select(Some(format!("page-{}", self.page.key()).into()));
        let mut groups = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(glide.origin())
            .child(glide.layer(p.hover, p.hover, radius::ROW))
            .child(active_glide.origin())
            .child(active_glide.layer(p.raised, p.raised, radius::ROW));
        for (group, pages) in Page::GROUPS {
            let shown: Vec<Page> = pages
                .iter()
                .copied()
                .filter(|page| {
                    query.is_empty()
                        || page.label().to_lowercase().contains(&query)
                        || group.to_lowercase().contains(&query)
                        || page.blurb().to_lowercase().contains(&query)
                })
                .collect();
            if shown.is_empty() {
                continue;
            }
            groups = groups.child(
                div()
                    .px(px(10.))
                    .pt(px(10.))
                    .pb(px(2.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(group),
            );
            for page in shown {
                let active = self.page == page;
                let key: gpui::SharedString = format!("page-{}", page.key()).into();
                let lit = active || glide.is_hovered(&key);
                groups = groups.child(
                    div()
                        .id(ElementId::Name(key.clone()))
                        .relative()
                        .child(glide.row(key.clone()))
                        .child(active_glide.row(key.clone()))
                        .on_hover(glide.hover_listener(key))
                        // MiniMax's dense page list: all fifteen pages fit a 720 px window.
                        .h(px(30.))
                        .px(px(10.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(radius::ROW))
                        .text_color(if lit { p.fg } else { p.muted })
                        .cursor_pointer()
                        .child(icon(page.icon(), 16., if lit { p.fg } else { p.muted }))
                        .child(div().flex_1().min_w_0().truncate().child(page.label()))
                        .on_click(cx.listener(move |view, _, _, cx| view.go(page, cx))),
                );
            }
        }
        div()
            .w(px(NAV_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .px(px(10.))
            .pb(px(10.))
            .child(
                div()
                    .id("return-to-app")
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(radius::ROW))
                    .text_color(p.muted)
                    .hover(|row| row.bg(p.hover).text_color(p.fg))
                    .cursor_pointer()
                    .child(icon("arrow-left", 16., p.muted))
                    .child("Return to app")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
            .child(div().pt(px(8.)).pb(px(4.)).child(self.nav_search.clone()))
            .child(div().id("settings-nav").flex_1().min_h_0().overflow_y_scroll().child(groups))
            .child(
                div()
                    .px(px(10.))
                    .pt(px(8.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(concat!("Prime Agent Desktop ", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn page_title(&self, title: &'static str, blurb: &'static str) -> Div {
        let p = self.palette;
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pb(px(6.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_size(px(text::UI)).text_color(p.muted).child(blurb))
    }

    fn section(&self, label: &'static str) -> Div {
        div()
            .pt(px(10.))
            .text_size(px(text::FOOTNOTE))
            .text_color(self.palette.subtle)
            .child(label)
    }

    fn page_body(&self, window: &Window, cx: &Context<Self>) -> Div {
        let column = div().w_full().max_w(px(COLUMN)).flex().flex_col().gap(px(14.));
        match self.page {
            Page::Providers => match self.selected.and_then(providers::spec) {
                Some(spec) => column.child(self.provider_page(spec, window, cx)),
                None => column
                    .child(self.page_title("Providers", Page::Providers.blurb()))
                    .child(self.providers_list(cx)),
            },
            Page::General => column.child(self.page_title("General", Page::General.blurb())).child(self.general_page(cx)),
            Page::Appearance => {
                column.child(self.page_title("Appearance", Page::Appearance.blurb())).child(self.appearance_page(cx))
            }
            Page::Shortcuts => {
                column.child(self.page_title("Keyboard shortcuts", Page::Shortcuts.blurb())).child(self.shortcuts_page())
            }
            Page::Connection => {
                column.child(self.page_title("Connection", Page::Connection.blurb())).child(self.connection_page(cx))
            }
            page => column.child(self.page_title(page.label(), page.blurb())).child(self.coming_soon(page)),
        }
    }

    // ── pages that are not built yet ──

    fn coming_soon(&self, page: Page) -> Div {
        let p = self.palette;
        let mut list = card(p);
        for (i, (title, detail)) in page.planned().iter().enumerate() {
            list = list.child(setting_row(p, i == 0, *title, (*detail).to_owned(), badge(p, "Coming soon").into_any_element()));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .border_1()
                    .border_color(p.hairline)
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child(icon("clock", 14., p.muted))
                    .child("Not in the desktop app yet. Nothing on this page is active, and nothing here is saved."),
            )
            .child(list)
    }

    // ── General ──

    fn general_page(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let data_dir = ProvidersFile::path().ok().and_then(|path| path.parent().map(Path::to_path_buf));
        let log = crash::log_path();
        let reveal = |id: &'static str, path: Option<PathBuf>, cx: &Context<Self>| -> AnyElement {
            match path {
                Some(path) => self
                    .button(id.into(), "Show in Explorer", ButtonVariant::Secondary)
                    .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path)))
                    .into_any_element(),
                None => badge(p, "Unavailable").into_any_element(),
            }
        };
        let log_shown = log.exists().then(|| log.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                card(p)
                    .child(setting_row(
                        p,
                        true,
                        "Language",
                        "The app's language. English is the only one today.".into(),
                        value_text(p, "English").into_any_element(),
                    ))
                    .child(setting_row(
                        p,
                        false,
                        "Reduce motion",
                        "Follows Windows' \"Show animations in Windows\" (or PRIME_DESKTOP_REDUCED_MOTION=1). Read at start-up.".into(),
                        value_text(p, if motion::reduced() { "On" } else { "Off" }).into_any_element(),
                    )),
            )
            .child(self.section("Files"))
            .child(
                card(p)
                    .child(setting_row(
                        p,
                        true,
                        "App data",
                        data_dir
                            .as_ref()
                            .map(|dir| dir.display().to_string())
                            .unwrap_or_else(|| "%LOCALAPPDATA%\\Prime Agent Desktop".into()),
                        reveal("reveal-data", data_dir.clone(), cx),
                    ))
                    .child(setting_row(
                        p,
                        false,
                        "Start-up and crash log",
                        if log_shown.is_some() {
                            log.display().to_string()
                        } else {
                            format!("{} (nothing logged yet)", log.display())
                        },
                        reveal("reveal-log", log_shown, cx),
                    )),
            )
            .child(self.section("About"))
            .child(
                card(p)
                    .child(setting_row(
                        p,
                        true,
                        "Version",
                        "Prime Agent Desktop, a native Windows app for Prime Agent.".into(),
                        value_text(p, env!("CARGO_PKG_VERSION")).into_any_element(),
                    ))
                    .child(self.updates_row(cx))
                    .child({
                        let on = self.updater.read(cx).auto;
                        setting_row(
                            p,
                            false,
                            "Check for updates automatically",
                            "At start-up and every six hours, from the project's GitHub Releases.".into(),
                            sliding_switch(p, "auto-update".into(), on)
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::CheckUpdates(!on))))
                                .into_any_element(),
                        )
                    }),
            )
    }

    /// About > Updates: where the update is, when it was last checked, and Check for updates.
    fn updates_row(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let updater = self.updater.read(cx);
        let state = match &updater.status {
            _ if updater.checking => "Checking…".to_owned(),
            Status::Idle => "Not checked yet.".into(),
            Status::UpToDate => "Prime Agent Desktop is up to date.".into(),
            Status::CheckFailed(reason) => format!("Couldn't check: {reason}."),
            Status::Available(release) => format!("{} is available. Use Update in the title bar.", release.tag),
            Status::Downloading { release, .. } => format!("Downloading {}…", release.tag),
            Status::Ready { release, .. } => format!("{} is ready. Restart to update.", release.tag),
            Status::Failed { release, reason } => format!("{} failed: {reason}.", release.tag),
        };
        let checked = updater
            .last_checked
            .map(|at| format!(" Last checked {}.", update::checked_ago(at, std::time::SystemTime::now())))
            .unwrap_or_default();
        // A press while a check or download is running does nothing (Updater::check).
        let button = self.button("check-updates".into(), "Check for updates", ButtonVariant::Secondary);
        setting_row(
            p,
            false,
            "Updates",
            format!("{state}{checked}"),
            button
                .on_click(cx.listener(|view, _, _, cx| view.updater.update(cx, |updater, cx| updater.check(cx))))
                .into_any_element(),
        )
    }

    // ── Appearance ──

    fn theme_tile(&self, choice: ThemeChoice, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let selected = self.theme == choice;
        let pane = |window: u32, surface: u32, bar: u32| {
            div()
                .flex_1()
                .h_full()
                .flex()
                .bg(gpui::rgb(window))
                .child(div().w(px(22.)).h_full().p(px(4.)).flex().flex_col().gap(px(3.)).children(
                    (0..3).map(move |_| div().h(px(4.)).w_full().rounded(px(2.)).bg(gpui::rgb(bar))),
                ))
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .bg(gpui::rgb(surface))
                        .p(px(6.))
                        .flex()
                        .flex_col()
                        .justify_end()
                        .child(div().h(px(12.)).w_full().rounded(px(4.)).bg(gpui::rgb(bar))),
                )
        };
        let preview = match choice {
            ThemeChoice::Light => div().size_full().flex().child(pane(0xf9f9f9, 0xfdfdfd, 0xe4e4e4)),
            ThemeChoice::Dark => div().size_full().flex().child(pane(0x161616, 0x1a1a1a, 0x2e2e2e)),
            ThemeChoice::System => div()
                .size_full()
                .flex()
                .child(pane(0xf9f9f9, 0xfdfdfd, 0xe4e4e4))
                .child(pane(0x161616, 0x1a1a1a, 0x2e2e2e)),
        };
        div()
            .id(ElementId::Name(format!("theme-{}", choice.label()).into()))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .child(
                div()
                    .w(px(128.))
                    .h(px(80.))
                    .rounded(px(10.))
                    .border_2()
                    .border_color(if selected { p.fg } else { p.border })
                    .overflow_hidden()
                    .child(preview),
            )
            .child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(if selected { p.fg } else { p.muted })
                    .child(match choice {
                        ThemeChoice::Light => "Light mode",
                        ThemeChoice::Dark => "Dark mode",
                        ThemeChoice::System => "System",
                    }),
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.theme = choice;
                cx.emit(SettingsEvent::Theme(choice));
                cx.notify();
            }))
    }

    /// A theme the kit offers that Prime does not draw yet (`prime_ui_core::kit::themefid::swatches`):
    /// its mini window from the kit's colours, dimmed, not selectable.
    fn swatch_tile(&self, swatch: &prime_ui_core::kit::themefid::ThemeSwatch) -> Div {
        let p = self.palette;
        let hex = |h: &str| gpui::rgb(u32::from_str_radix(h, 16).unwrap_or(0));
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .opacity(0.55)
            .child(
                div()
                    .w(px(104.))
                    .h(px(66.))
                    .rounded(px(10.))
                    .border_2()
                    .border_color(p.border)
                    .overflow_hidden()
                    .flex()
                    .bg(hex(swatch.side))
                    .child(div().w(px(20.)).h_full().p(px(4.)).flex().flex_col().gap(px(3.)).children(
                        (0..3).map(|_| div().h(px(4.)).w_full().rounded(px(2.)).bg(hex(swatch.line))),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .bg(hex(swatch.pane))
                            .p(px(6.))
                            .flex()
                            .flex_col()
                            .justify_end()
                            .child(div().h(px(10.)).w_full().rounded(px(4.)).bg(hex(swatch.block))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child(swatch.label)
                    .child(div().text_size(px(10.5)).text_color(p.subtle).child("Soon")),
            )
    }

    fn appearance_page(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let soon = || badge(p, "Coming soon").into_any_element();
        // Theme grid: Prime's own light, dark and system, then the rest of the kit's grid.
        let prime_keys = ["system", "light", "dark"];
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(14.))
            .children(ThemeChoice::ALL.iter().map(|&choice| self.theme_tile(choice, cx)))
            .children(
                prime_ui_core::kit::themefid::swatches()
                    .iter()
                    .filter(|swatch| !prime_keys.contains(&swatch.key))
                    .map(|swatch| self.swatch_tile(swatch))
                    .collect::<Vec<_>>(),
            );
        // Accent: Prime's monochrome, then the kit's hues. Wired: the send button, primary buttons
        // and the approval card's main answer take it at once.
        let accents = div().flex().items_center().gap(px(8.)).children(Accent::ALL.iter().map(|&accent| {
            let selected = self.accent == accent;
            let fill = match accent.hex() {
                Some(hex) => gpui::rgb(hex).into(),
                None => self.palette.fg,
            };
            div()
                .id(ElementId::Name(format!("accent-{}", accent.key()).into()))
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if selected { p.fg } else { gpui::transparent_black() })
                .cursor_pointer()
                .child(div().size(px(18.)).rounded_full().bg(fill))
                .tooltip({
                    let label = accent.label();
                    move |_, cx| cx.new(|_| AccentTip { palette: p, label }).into()
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.accent = accent;
                    cx.emit(SettingsEvent::Accent(accent));
                    cx.notify();
                }))
        }));
        // Density: The kit's Compact / Cozy / Roomy. Not wired: the app's rows are fixed sizes and
        // The kit's tokens carry no density scale.
        let densities = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(p.strip)
            .opacity(0.55)
            .children(prime_ui_core::kit::themefid::densities().into_iter().map(|density| {
                div()
                    .h(px(24.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .when(density.key == "compact", |d| d.bg(p.card).text_color(p.fg))
                    .child(density.label)
            }));
        // Backgrounds: The kit's picker list. Only the plain default exists today.
        let backgrounds = div().flex().flex_wrap().gap(px(10.)).children(prime_ui_core::kit::themefid::backdrops().into_iter().map(|backdrop| {
            let current = backdrop.key == "default";
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .when(!current, |d| d.opacity(0.55))
                .child(
                    div()
                        .w(px(72.))
                        .h(px(46.))
                        .rounded(px(8.))
                        .border_2()
                        .border_color(if current { p.fg } else { p.border })
                        .bg(p.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(!current, |d| d.child(icon("image", 16., p.subtle))),
                )
                .child(
                    div()
                        .text_size(px(text::FOOTNOTE))
                        .text_color(if current { p.fg } else { p.subtle })
                        .child(if current { backdrop.label.to_owned() } else { format!("{} · Soon", backdrop.label) }),
                )
        }));
        // Display comfort: The kit's switches. Reduce motion is real: a switch of the app's own,
        // on by itself while Windows' "Show animations" is off; the rest are not built yet.
        let mut comfort = card(p);
        for (i, (key, label, what)) in prime_ui_core::kit::themefid::comfort_opts().into_iter().enumerate() {
            let control = if key == "motion" {
                if motion::system_reduced() {
                    value_text(p, "On · Windows animations are off").into_any_element()
                } else {
                    let on = motion::user_reduced();
                    sliding_switch(p, "reduce-motion".into(), on)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::ReduceMotion(!on));
                            cx.notify();
                        }))
                        .into_any_element()
                }
            } else {
                soon()
            };
            comfort = comfort.child(setting_row(p, i == 0, label, what.to_owned(), control));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.section("Theme"))
            .child(
                card(p).child(
                    div()
                        .px(px(16.))
                        .py(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(div().text_color(p.fg).child("Light / dark mode"))
                                .child(
                                    div()
                                        .text_size(px(text::SMALL))
                                        .text_color(p.subtle)
                                        .child("System follows Windows' app mode and changes with it. The dimmed themes come later."),
                                ),
                        )
                        .child(tiles),
                ),
            )
            .child(self.section("Accent and density"))
            .child(
                card(p)
                    .child(setting_row(p, true, "Accent", "The send button, primary buttons and the main answer on approval cards.".into(), accents.into_any_element()))
                    .child(setting_row(p, false, "Density", "Row spacing. The app's rows have fixed sizes today.".into(), div().flex().items_center().gap(px(8.)).child(densities).child(soon()).into_any_element())),
            )
            .child(self.section("Background"))
            .child(card(p).child(div().px(px(16.)).py(px(14.)).child(backgrounds)))
            .child(self.section("Display comfort"))
            .child(comfort)
            .child(self.section("Type"))
            .child(
                card(p)
                    .child(setting_row(p, true, "UI font", "The app uses Windows' UI font.".into(), soon()))
                    .child(setting_row(p, false, "Code font", format!("Code and diffs use {MONO}."), soon()))
                    .child(setting_row(p, false, "Conversation width", "How wide the conversation column runs.".into(), soon())),
            )
    }

    // ── Keyboard shortcuts ──

    fn shortcuts_page(&self) -> Div {
        let p = self.palette;
        let mut page = div().flex().flex_col().gap(px(8.));
        let mut sections: Vec<&str> = Vec::new();
        for (section, _, _) in SHORTCUTS {
            if !sections.contains(section) {
                sections.push(*section);
            }
        }
        for (n, section) in sections.into_iter().enumerate() {
            let mut list = card(p);
            for (i, (_, action, keys)) in SHORTCUTS.iter().filter(|(s, _, _)| *s == section).enumerate() {
                list = list.child(
                    div()
                        .h(px(44.))
                        .px(px(16.))
                        .flex()
                        .items_center()
                        .when(i > 0, |row| row.border_t_1().border_color(p.hairline))
                        .child(div().flex_1().min_w_0().text_color(p.fg).child(*action))
                        .child(keycaps(p, *keys)),
                );
            }
            page = page
                .child(
                    div()
                        .when(n > 0, |d| d.mt(px(10.)))
                        .px(px(4.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(section),
                )
                .child(list);
        }
        page
    }

    // ── Connection ──

    fn run_doctor(&mut self, cx: &mut Context<Self>) {
        if self.doctor_busy {
            return;
        }
        self.doctor_busy = true;
        self.doctor_note = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let report = cx.background_executor().spawn(async move { doctor::diagnose() }).await;
            let _ = view.update(cx, |view, cx| {
                view.doctor_busy = false;
                view.doctor_note = Some((
                    !report.needs_repair,
                    if report.needs_repair {
                        "Issues found below — click Repair kernel to fix them.".into()
                    } else {
                        "All engine and kernel checks passed.".into()
                    },
                ));
                view.doctor_report = Some(report);
                cx.notify();
            });
        })
        .detach();
    }

    fn repair_kernel(&mut self, cx: &mut Context<Self>) {
        if self.doctor_busy {
            return;
        }
        self.doctor_busy = true;
        self.doctor_note = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let repaired = cx
                .background_executor()
                .spawn(async move { doctor::repair(false) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.doctor_busy = false;
                let summary = if repaired.actions.is_empty() {
                    if repaired.doctor.needs_repair {
                        "No automatic fix applied; see details below.".into()
                    } else {
                        "Everything is already healthy.".into()
                    }
                } else {
                    repaired.actions.join(" ")
                };
                view.doctor_note = Some((!repaired.doctor.needs_repair, summary));
                view.doctor_report = Some(repaired.doctor);
                cx.notify();
            });
        })
        .detach();
    }

    fn connection_page(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let exe = agent::executable_path();
        let found = locate(&exe);
        let agent_dir = providers::agent_dir();
        let models_json = providers::models_json_path();
        let status = match &found {
            Some(path) => format!("Found · {}", path.display()),
            None => format!("Not found: {}. Install Prime Agent on PATH or set PRIME_AGENT_PATH.", exe.display()),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                card(p)
                    .child(setting_row(
                        p,
                        true,
                        "Prime Agent",
                        status,
                        match found.clone() {
                            Some(path) => self
                                .button("reveal-agent".into(), "Show in Explorer", ButtonVariant::Secondary)
                                .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path)))
                                .into_any_element(),
                            None => status_pill(p, p.danger, "Missing").into_any_element(),
                        },
                    ))
                    .child(setting_row(
                        p,
                        false,
                        "Protocol",
                        "Each session starts prime-agent --mode acp in its folder and talks Agent Client Protocol over stdio.".into(),
                        value_text(p, "ACP").into_any_element(),
                    ))
                    .child(setting_row(
                        p,
                        false,
                        "Agent folder",
                        agent_dir
                            .as_ref()
                            .map(|dir| dir.display().to_string())
                            .unwrap_or_else(|| "~/.prime/agent could not be located".into()),
                        match agent_dir.clone().filter(|dir| dir.exists()) {
                            Some(dir) => self
                                .button("reveal-agent-dir".into(), "Show in Explorer", ButtonVariant::Secondary)
                                .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&dir)))
                                .into_any_element(),
                            None => badge(p, "Not created yet").into_any_element(),
                        },
                    ))
                    .child(setting_row(
                        p,
                        false,
                        "Models file",
                        models_json
                            .map(|path| format!("{} (SubQ and the custom endpoint)", path.display()))
                            .unwrap_or_else(|| "~/.prime/agent/models.json".into()),
                        div().into_any_element(),
                    )),
            )
            .child(self.section("Engine & kernel tools"))
            .child({
                let summary = if self.doctor_busy {
                    "Checking Prime Agent, uv, skills timestamps, and Python kernel…".to_owned()
                } else if let Some((_, note)) = &self.doctor_note {
                    note.clone()
                } else {
                    "Verify Prime Agent, uv, built-in skills timestamps, and the Python kernel.".to_owned()
                };
                let check_label = if self.doctor_busy { "Checking…" } else { "Check tools" };
                let actions = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        self.button("check-tools".into(), check_label, ButtonVariant::Secondary)
                            .on_click(cx.listener(|view, _, _, cx| view.run_doctor(cx))),
                    )
                    .child(
                        self.button("repair-kernel".into(), "Repair kernel", ButtonVariant::Secondary)
                            .on_click(cx.listener(|view, _, _, cx| view.repair_kernel(cx))),
                    )
                    .into_any_element();
                let mut tools_card = card(p).child(setting_row(p, true, "Check tools", summary, actions));
                if let Some(report) = &self.doctor_report {
                    for item in &report.checks {
                        let (dot, pill_label) = match item.status {
                            doctor::CheckStatus::Ok => (p.success, "Ready"),
                            doctor::CheckStatus::Warn => (p.warning, "Needs repair"),
                            doctor::CheckStatus::Error => (p.danger, "Missing"),
                        };
                        tools_card = tools_card.child(setting_row(
                            p,
                            false,
                            item.label,
                            item.detail.clone(),
                            status_pill(p, dot, pill_label).into_any_element(),
                        ));
                    }
                }
                tools_card
            })
            .child(self.section("Remote"))
            .child(card(p).child(setting_row(
                p,
                true,
                "Remote and cloud sessions",
                "Run sessions on another machine and follow them here.".into(),
                badge(p, "Coming soon").into_any_element(),
            )))
    }
}

/// `path` if it is a file, or the file a bare name finds on PATH.
fn locate(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if path.components().count() != 1 {
        return None;
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(path)).find(|candidate| candidate.is_file())
}

fn card(p: Palette) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(radius::CARD))
        .bg(p.raised)
        .border_1()
        .border_color(p.hairline)
}

/// A settings row: title and muted description on the left, the control on the right.
fn setting_row(p: Palette, first: bool, title: &'static str, detail: String, control: AnyElement) -> Div {
    div()
        .min_h(px(56.))
        .px(px(16.))
        .py(px(10.))
        .flex()
        .items_center()
        .gap(px(16.))
        .when(!first, |row| row.border_t_1().border_color(p.hairline))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().text_color(p.fg).child(title))
                .child(div().text_size(px(text::SMALL)).text_color(p.subtle).child(detail)),
        )
        .child(div().flex_none().child(control))
}

fn badge(p: Palette, label: &'static str) -> Div {
    div()
        .h(px(22.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(p.border)
        .text_size(px(text::FOOTNOTE))
        .text_color(p.muted)
        .child(label)
}

/// The accent swatch's tooltip (no shadow, like every popover here).
struct AccentTip {
    palette: Palette,
    label: &'static str,
}

impl gpui::Render for AccentTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .text_size(px(text::FOOTNOTE))
            .text_color(p.fg)
            .child(self.label)
    }
}

fn value_text(p: Palette, value: &'static str) -> Div {
    div().text_size(px(text::SMALL)).text_color(p.muted).child(value)
}

fn status_pill(p: Palette, dot: gpui::Hsla, label: &'static str) -> Div {
    div()
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(p.card)
        .text_size(px(text::FOOTNOTE))
        .text_color(p.muted)
        .child(div().size(px(6.)).rounded_full().bg(dot))
        .child(label)
}

/// `Ctrl+Shift+L` as hairline keycaps.
fn keycaps(p: Palette, keys: &'static str) -> Div {
    div().flex().items_center().gap(px(4.)).children(keys.split('+').filter(|k| !k.is_empty()).map(move |key| {
        div()
            .min_w(px(22.))
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .text_size(px(text::FOOTNOTE))
            .text_color(p.muted)
            .child(key)
    }))
}

/// Monochrome rectangular sliding white-bar toggle driven by GPUI's `with_spring`.
fn sliding_switch(p: Palette, id: ElementId, on: bool) -> Stateful<Div> {
    let spring_id = ElementId::Name(format!("sw-bar-{id:?}").into());
    let track_bg = if on {
        if p.dark {
            gpui::rgb(0x3a3a3a).into()
        } else {
            gpui::rgb(0x1f1f1f).into()
        }
    } else {
        p.strip
    };
    let bar_bg: gpui::Hsla = if on || !p.dark {
        gpui::rgb(0xffffff).into()
    } else {
        p.muted
    };
    let thumb = div()
        .w(px(14.))
        .h(px(12.))
        .rounded(px(3.))
        .bg(bar_bg)
        .border_1()
        .border_color(if on {
            gpui::rgba(0x00000000).into()
        } else {
            p.border
        })
        .with_spring(
            spring_id,
            SpringAnimation::new(SpringConfig::new(520.0, 36.0, 1.0))
                .to(if on { 1.0_f32 } else { 0.0_f32 })
                .playback(if motion::reduced() {
                    SpringPlayback::Completed
                } else {
                    SpringPlayback::Running
                }),
            move |bar, t| bar.ml(px(3.0 + 18.0 * t)),
        );
    div()
        .id(id)
        .w(px(38.))
        .h(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(5.))
        .border_1()
        .border_color(if on { p.fg } else { p.border })
        .bg(track_bg)
        .cursor_pointer()
        .child(thumb)
}

/// `131072` → `131K`, `4000000` → `4M`.
pub fn context_label(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        let m = tokens as f64 / 1_000_000.;
        if (m - m.round()).abs() < 0.05 { format!("{}M", m.round() as u64) } else { format!("{m:.1}M") }
    } else if tokens >= 1000 {
        format!("{}K", tokens / 1000)
    } else {
        tokens.to_string()
    }
}

impl SettingsView {
    // ── Providers ──

    fn providers_list(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let query = self.search.read(cx).text().to_owned();
        let shown: Vec<&'static ProviderSpec> = PROVIDERS.iter().filter(|spec| matches(spec, &query)).collect();
        let mut list = card(p);
        for (i, spec) in shown.iter().copied().enumerate() {
            let id = spec.id;
            let models = self.catalogs.get(id).map(|catalog| {
                let on = catalog.models.iter().filter(|m| self.file.model_enabled(id, m)).count();
                format!("{} models · {on} on", catalog.models.len())
            });
            let detail = match (spec.id, self.file.base_url(spec)) {
                (CUSTOM, None) => spec.blurb.to_owned(),
                (_, Some(url)) => url,
                (_, None) => spec.blurb.to_owned(),
            };
            list = list.child(
                div()
                    .id(ElementId::Name(format!("provider-{id}").into()))
                    .px(px(16.))
                    .py(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .when(i > 0, |row| row.border_t_1().border_color(p.hairline))
                    .when(i == 0, |row| row.rounded_t(px(radius::CARD)))
                    .when(i + 1 == shown.len(), |row| row.rounded_b(px(radius::CARD)))
                    .hover(|row| row.bg(p.hover))
                    .cursor_pointer()
                    .child(self.logo(spec))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(spec.name))
                                    .child(self.status(spec)),
                            )
                            .child(div().text_size(px(text::SMALL)).text_color(p.subtle).truncate().child(detail)),
                    )
                    .when_some(models, |row, models| {
                        row.child(div().flex_none().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child(models))
                    })
                    .child(icon("chevron-right", 16., p.subtle))
                    .on_click(cx.listener(move |view, _, _, cx| view.open_provider(id, cx))),
            );
        }
        if shown.is_empty() {
            list = list.child(
                div()
                    .p(px(16.))
                    .text_size(px(text::SMALL))
                    .text_color(p.subtle)
                    .child(format!("No provider matches \"{}\".", query.trim())),
            );
        }
        let notes = [self.file_error.clone().map(|e| (false, e)), self.sync_note.clone()];
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().pt(px(4.)).child(self.search.clone()))
            .children(notes.into_iter().flatten().map(|(ok, text)| {
                div()
                    .text_size(px(text::SMALL))
                    .text_color(if ok { p.muted } else { p.warning })
                    .child(text)
            }))
            .child(list)
            .child(self.section("Storage"))
            .child(self.storage_card())
    }

    fn provider_page(&self, spec: &'static ProviderSpec, window: &Window, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .id("back-to-providers")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .hover(|row| row.text_color(p.fg))
                    .cursor_pointer()
                    .child(icon("chevron-left", 14., p.muted))
                    .child("Providers")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.page_reveal = Reveal::with_durations(
                            motion::reduced(),
                            Duration::from_millis(160),
                            Duration::from_millis(100),
                        );
                        view.page_reveal.set(true, Instant::now());
                        view.selected = None;
                        view.model_list = None;
                        view.model_list_reveal.set(false, Instant::now());
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.logo(spec))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(spec.name))
                            .child(div().text_size(px(text::SMALL)).text_color(p.muted).child(spec.blurb)),
                    ),
            )
            .child(card(p).child(self.row(spec, true, cx)))
            .child(self.models_section(spec, cx))
    }

    fn models_section(&self, spec: &'static ProviderSpec, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let id = spec.id;
        let fetching = self.fetching.contains(id);
        let catalog = self.catalogs.get(id);
        let query = self.model_search.read(cx).text().to_owned();
        let mut refresh = self.button(format!("refresh-{id}"), "Refresh list", ButtonVariant::Secondary);
        refresh = if fetching {
            refresh.loading(None, clock::now())
        } else {
            refresh.on_click(cx.listener(move |view, _, _, cx| view.fetch_models(id, cx)))
        };
        let summary = match catalog {
            Some(catalog) => {
                let on = catalog.models.iter().filter(|m| self.file.model_enabled(id, m)).count();
                format!(
                    "{} models from {} · {on} on · fetched {}",
                    catalog.models.len(),
                    spec.name,
                    model_catalog::age(catalog.fetched_at, model_catalog::now_s())
                )
            }
            None if fetching => format!("Fetching {}'s model list…", spec.name),
            None => "Not fetched yet.".to_owned(),
        };
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .pt(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Models"))
                            .child(div().text_size(px(text::SMALL)).text_color(p.subtle).child(summary)),
                    )
                    .child(refresh),
            );
        if let Some(error) = self.fetch_errors.get(id) {
            section = section.child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .rounded(px(radius::ROW))
                    .border_1()
                    .border_color(p.danger)
                    .text_size(px(text::SMALL))
                    .text_color(p.danger)
                    .child(icon("circle-alert", 14., p.danger))
                    .child(div().flex_1().min_w_0().child(error.clone())),
            );
        }
        let Some(catalog) = catalog else {
            if !fetching && !self.fetch_errors.contains_key(id) {
                let hint = if Self::lists_without_key(spec) {
                    format!("Refresh to list every model {} offers.", spec.name)
                } else {
                    format!("Add a key and the app lists every model {} offers on that key.", spec.name)
                };
                section = section.child(div().text_size(px(text::SMALL)).text_color(p.muted).child(hint));
            }
            return section;
        };
        if catalog.models.is_empty() {
            return section.child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child(format!("{} answered with an empty model list.", spec.name)),
            );
        }
        section = section.child(self.model_search.clone());
        let shown: Vec<&Model> = catalog.models.iter().filter(|m| model_catalog::matches(m, &query)).collect();
        if shown.is_empty() {
            return section.child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(p.subtle)
                    .child(format!("No model matches \"{}\".", query.trim())),
            );
        }
        let searching = !query.trim().is_empty();
        for (category, members) in model_catalog::group(shown) {
            let open = searching || self.group_open(id, category);
            let on = members.iter().filter(|m| self.file.model_enabled(id, m)).count();
            let guessed = members.iter().filter(|m| m.source == Source::Name).count();
            let provenance = if guessed == 0 {
                "from the API".to_owned()
            } else if guessed == members.len() {
                "guessed from model names".to_owned()
            } else {
                format!("{guessed} guessed from names")
            };
            let all_on = on == members.len();
            let header = div()
                .id(ElementId::Name(format!("group-{id}-{category:?}").into()))
                .h(px(44.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(icon(if open { "chevron-down" } else { "chevron-right" }, 14., p.muted))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(category.label()))
                .child(
                    div()
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(format!("{} · {on} on · {provenance}", members.len())),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id(ElementId::Name(format!("group-all-{id}-{category:?}").into()))
                        .px(px(8.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.muted)
                        .hover(|b| b.bg(p.hover).text_color(p.fg))
                        .child(if all_on { "Turn all off" } else { "Turn all on" })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            cx.stop_propagation();
                            view.set_group(id, category, !all_on, cx);
                        })),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if !view.flipped.remove(&(id, category)) {
                        view.flipped.insert((id, category));
                    }
                    cx.notify();
                }));
            let mut group = card(p).child(header);
            if open {
                for model in members {
                    group = group.child(self.model_line(id, model, cx));
                }
            }
            section = section.child(group);
        }
        section.child(
            div()
                .text_size(px(text::FOOTNOTE))
                .text_color(p.subtle)
                .child("Switched-off models stay out of the composer's model menu and the default-model list. Categories come from the provider's metadata where it gives any, otherwise from the model's name."),
        )
    }

    fn model_line(&self, id: &'static str, model: &Model, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let on = self.file.model_enabled(id, model);
        let owned = model.clone();
        div()
            .min_h(px(44.))
            .px(px(14.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_t_1()
            .border_color(p.hairline)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(div().truncate().text_color(if on { p.fg } else { p.muted }).child(model.label().to_owned()))
                    .when(model.name.is_some(), |col| {
                        col.child(
                            div()
                                .truncate()
                                .font_family(MONO)
                                .text_size(px(text::FOOTNOTE))
                                .text_color(p.subtle)
                                .child(model.id.clone()),
                        )
                    }),
            )
            .when_some(model.context, |row, tokens| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(px(text::FOOTNOTE))
                        .text_color(p.subtle)
                        .child(format!("{} context", context_label(tokens))),
                )
            })
            .child(
                sliding_switch(p, ElementId::Name(format!("toggle-{id}-{}", model.id).into()), on)
                    .on_click(cx.listener(move |view, _, _, cx| view.toggle_model(id, &owned, cx))),
            )
    }

    /// The provider's official logo, 20 px, on the row's neutral 36 px well (a plain surface
    /// behind the mark with clear space around it; the mark itself is never recoloured).
    fn logo(&self, spec: &ProviderSpec) -> Div {
        let p = self.palette;
        let tile = div()
            .size(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .bg(p.card);
        match brands::logo(spec.logo, 20., p) {
            Some(mark) => tile.child(mark),
            None => tile.child(icon("plug", 18., p.fg)),
        }
    }

    fn status(&self, spec: &ProviderSpec) -> Div {
        let p = self.palette;
        let (dot, label) = match self.states.get(spec.id) {
            Some(Err(_)) => (p.danger, "Can't read key".to_owned()),
            _ => match self.state(spec.id) {
                KeyState::Stored(hint) => (p.success, format!("Connected · {hint}")),
                KeyState::Environment => (p.success, format!("Connected · {}", spec.env)),
                KeyState::Missing => (p.subtle, "Not set".to_owned()),
            },
        };
        div()
            .h(px(22.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(p.card)
            .text_size(px(text::FOOTNOTE))
            .text_color(p.muted)
            .child(div().size(px(6.)).rounded_full().bg(dot))
            .child(label)
    }

    fn button(&self, id: String, label: &'static str, variant: ButtonVariant) -> ButtonEl {
        ButtonEl::new(ElementId::Name(id.into()), label)
            .variant(variant)
            .size(ButtonSize::Sm)
            .theme(self.palette.theme)
    }

    fn row(&self, spec: &'static ProviderSpec, first: bool, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let id = spec.id;
        let state = self.state(id);
        let connected = state.connected();
        let stored = matches!(state, KeyState::Stored(_));
        let editing = self.editing == Some(id);
        let testing = matches!(self.tests.get(id), Some(TestState::Running));
        let detail = match (spec.id, self.file.base_url(spec)) {
            (CUSTOM, None) => format!("{} · key in {}", spec.blurb, spec.env),
            (_, Some(url)) => format!("{url} · key in {}", spec.env),
            (_, None) => spec.blurb.to_owned(),
        };
        let mut actions = div().flex().items_center().gap(px(6.)).flex_none();
        if connected {
            let mut test = self.button(format!("test-{id}"), "Test connection", ButtonVariant::Secondary);
            test = if testing {
                test.loading(None, clock::now())
            } else {
                test.on_click(cx.listener(move |view, _, _, cx| view.test(id, cx)))
            };
            actions = actions.child(test);
        }
        if !editing {
            actions = actions.child(
                self.button(
                    format!("key-{id}"),
                    if stored { "Replace" } else { "Add key" },
                    if stored { ButtonVariant::Ghost } else { ButtonVariant::Primary },
                )
                .on_click(cx.listener(move |view, _, window, cx| view.open_editor(id, window, cx))),
            );
        }
        if stored && !editing {
            actions = actions.child(
                self.button(format!("remove-{id}"), "Remove", ButtonVariant::Ghost)
                    .on_click(cx.listener(move |view, _, _, cx| view.remove_key(id, cx))),
            );
        }
        let mut body = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(p.fg).child(spec.name))
                    .child(self.status(spec)),
            )
            .child(div().text_size(px(text::SMALL)).text_color(p.subtle).truncate().child(detail));
        if spec.id == SUBQ && !connected {
            body = body.child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(p.muted)
                    .child(spec.blurb),
            );
        }
        let mut row = div()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .when(!first, |row| row.border_t_1().border_color(p.hairline))
            .child(div().flex().items_start().gap(px(12.)).child(self.logo(spec)).child(body).child(actions));
        if editing {
            row = row.child(self.key_editor(spec, cx));
        }
        if spec.id == CUSTOM {
            row = row.child(self.custom_fields(cx));
        }
        if let Some(TestState::Done(outcome)) = self.tests.get(id) {
            row = row.child(self.test_line(outcome));
        }
        if let Some(notice) = self.notices.get(id) {
            row = row.child(
                div()
                    .pl(px(48.))
                    .text_size(px(text::SMALL))
                    .text_color(if notice.ok { p.muted } else { p.danger })
                    .child(notice.text.clone()),
            );
        }
        if connected {
            row = row.child(self.default_picker(spec, cx));
        }
        row
    }

    fn key_editor(&self, spec: &'static ProviderSpec, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let id = spec.id;
        div()
            .pl(px(48.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(self.key_input.clone())
                    .child(
                        self.button(format!("paste-{id}"), "Paste", ButtonVariant::Secondary).on_click(
                            cx.listener(|view, _, _, cx| view.key_input.update(cx, |input, cx| input.paste_clipboard(cx))),
                        ),
                    )
                    .child(
                        self.button(format!("save-{id}"), "Save", ButtonVariant::Primary)
                            .on_click(cx.listener(move |view, _, window, cx| view.save_key(id, window, cx))),
                    )
                    .child(
                        self.button(format!("cancel-{id}"), "Cancel", ButtonVariant::Ghost)
                            .on_click(cx.listener(|view, _, window, cx| view.close_editor(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child(if spec.keys_url.is_empty() {
                        format!("Stored in {}; passed to Prime Agent as {}.", self.store.describe(), spec.env)
                    } else {
                        format!(
                            "Create one at {}. Stored in {}; passed to Prime Agent as {}.",
                            spec.keys_url,
                            self.store.describe(),
                            spec.env
                        )
                    }),
            )
    }

    fn custom_fields(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let label = |text: &'static str| {
            div().w(px(84.)).flex_none().text_size(px(text::SMALL)).text_color(p.muted).child(text)
        };
        div()
            .pl(px(48.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().items_center().gap(px(8.)).child(label("Base URL")).child(self.custom_url.clone()))
            .child(div().flex().items_center().gap(px(8.)).child(label("Model ids")).child(self.custom_models.clone()))
            .child(
                div().flex().justify_end().child(
                    self.button("save-custom".into(), "Save endpoint", ButtonVariant::Secondary)
                        .on_click(cx.listener(|view, _, _, cx| view.save_custom(cx))),
                ),
            )
    }

    fn test_line(&self, outcome: &Outcome) -> Div {
        let p = self.palette;
        let latency = outcome
            .latency
            .map(|latency| format!("{} ms", latency.as_millis()))
            .unwrap_or_default();
        let mut line = div()
            .pl(px(48.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(text::SMALL))
                    .text_color(if outcome.ok { p.fg } else { p.danger })
                    .child(icon(if outcome.ok { "check" } else { "circle-alert" }, 14., if outcome.ok { p.success } else { p.danger }))
                    .child(div().min_w_0().child(outcome.message.clone()))
                    .when(!latency.is_empty(), |line| line.child(div().text_color(p.subtle).child(latency))),
            );
        if !outcome.models.is_empty() {
            const SHOWN: usize = 8;
            let mut names = outcome.models.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
            if outcome.models.len() > SHOWN {
                names.push_str(&format!(" and {} more", outcome.models.len() - SHOWN));
            }
            line = line.child(
                div()
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .font_family(crate::theme::MONO)
                    .child(names),
            );
        }
        line
    }

    fn default_picker(&self, spec: &'static ProviderSpec, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let id = spec.id;
        let models = self.file.models(spec);
        let current = self.file.default_model.as_ref().filter(|d| d.provider == id).map(|d| d.model.clone());
        let open = self.model_list == Some(id);
        let list_reveal = self.model_list_reveal.value(Instant::now()).0;
        let label = current.clone().unwrap_or_else(|| {
            if models.is_empty() { "Test the connection to list models".into() } else { "Not the default".into() }
        });
        let mut picker = div()
            .pl(px(48.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().text_size(px(text::SMALL)).text_color(p.muted).child("Default model"))
                    .child(
                        div()
                            .id(ElementId::Name(format!("default-{id}").into()))
                            .h(px(28.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(radius::CHIP))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .text_size(px(text::SMALL))
                            .text_color(if current.is_some() { p.fg } else { p.subtle })
                            .when(!models.is_empty(), |b| {
                                b.cursor_pointer().hover(|b| b.bg(p.hover)).on_click(cx.listener(move |view, _, _, cx| {
                                    let now = Instant::now();
                                    view.model_list_reveal.set_reduced(motion::reduced());
                                    if view.model_list == Some(id) && view.model_list_reveal.shown() {
                                        view.model_list_reveal.set(false, now);
                                    } else {
                                        view.model_list = Some(id);
                                        view.model_list_reveal.set(true, now);
                                    }
                                    cx.notify();
                                }))
                            })
                            .child(label)
                            .when(!models.is_empty(), |b| b.child(icon("chevron-down", 13., p.muted))),
                    )
                    .when(current.is_some(), |r| {
                        r.child(div().text_size(px(text::FOOTNOTE)).text_color(p.subtle).child("New sessions switch to it"))
                    }),
            );
        if open && list_reveal > 0. {
            let mut list = div()
                .id(ElementId::Name(format!("models-{id}").into()))
                .max_h(px(240. * list_reveal))
                .opacity(list_reveal)
                .overflow_y_scroll()
                .w(px(360.))
                .p(px(4.))
                .flex()
                .flex_col()
                .rounded(px(radius::MENU))
                .bg(p.raised)
                .border_1()
                .border_color(p.border)
                .child(model_row(p, format!("none-{id}"), "Use Prime Agent's choice", current.is_none(), true).on_click(
                    cx.listener(|view, _, _, cx| view.choose_default(None, cx)),
                ));
            for (i, model) in models.into_iter().enumerate() {
                let chosen = current.as_deref() == Some(model.as_str());
                let choice = DefaultModel { provider: id.to_owned(), model: model.clone() };
                list = list.child(
                    model_row(p, format!("model-{id}-{i}"), &model, chosen, false)
                        .on_click(cx.listener(move |view, _, _, cx| view.choose_default(Some(choice.clone()), cx))),
                );
            }
            picker = picker.child(list);
        }
        picker
    }

    fn storage_card(&self) -> Div {
        let p = self.palette;
        let models_json = providers::models_json_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "~/.prime/agent/models.json".into());
        let settings_path = ProvidersFile::path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "%LOCALAPPDATA%\\Prime Agent Desktop\\providers.json".into());
        let line = |label: &'static str, value: String| {
            div()
                .flex()
                .gap(px(12.))
                .child(div().w(px(120.)).flex_none().text_color(p.muted).child(label))
                .child(div().flex_1().min_w_0().text_color(p.subtle).child(value))
        };
        card(p).child(
            div()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .text_size(px(text::SMALL))
                .child(line(
                    "API keys",
                    format!("{} as \"{}/<provider>\"; given to Prime Agent as environment variables.", self.store.describe(), secret::SERVICE),
                ))
                .child(line("Settings", settings_path))
                .child(line("SubQ and custom", format!("{models_json} (the key's variable name only)"))),
        )
    }
}

fn model_row(p: Palette, id: String, label: &str, chosen: bool, quiet: bool) -> gpui::Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .h(px(30.))
        .px(px(8.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .hover(|row| row.bg(p.hover))
        .cursor_pointer()
        .text_size(px(text::SMALL))
        .text_color(if quiet { p.muted } else { p.fg })
        .child(div().flex_1().min_w_0().truncate().child(label.to_owned()))
        .child(div().w(px(16.)).when(chosen, |slot| slot.child(icon("check", 13., p.fg))))
}

/// Which providers a search shows (name, id, env var or blurb).
pub fn matches(spec: &ProviderSpec, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [spec.name, spec.id, spec.env, spec.blurb]
            .iter()
            .any(|field| field.to_lowercase().contains(&query))
}


impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let now = Instant::now();
        self.page_reveal.set_reduced(motion::reduced());
        self.model_list_reveal.set_reduced(motion::reduced());
        if self.model_list.is_some() && self.model_list_reveal.gone(now) {
            self.model_list = None;
        }
        let (page_k, page_moving) = self.page_reveal.value(now);
        let (_, list_moving) = self.model_list_reveal.value(now);
        if self.tests.values().any(|t| matches!(t, TestState::Running))
            || !self.fetching.is_empty()
            || page_moving
            || list_moving
        {
            window.request_animation_frame();
        }
        let body = self.page_body(window, cx).opacity(page_k).mt(px(6. * (1. - page_k)));
        div()
            .id("settings")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, _, cx| cx.emit(SettingsEvent::Close)))
            .size_full()
            .flex()
            .bg(p.window)
            .text_color(p.fg)
            .text_size(px(text::UI))
            .child(self.nav(cx))
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .bg(p.surface)
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(32.))
                    .pt(px(28.))
                    .pb(px(40.))
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_names_ids_and_env_vars() {
        let subq = providers::spec(SUBQ).unwrap();
        assert!(matches(subq, ""));
        assert!(matches(subq, "subq"));
        assert!(matches(subq, "SAVANT"));
        assert!(matches(subq, "SUBQ_API"));
        assert!(!matches(subq, "anthropic"));
        assert!(matches(providers::spec(CUSTOM).unwrap(), "openai-compatible"));
    }

    #[test]
    fn every_minimax_page_is_listed_once_and_opens_by_key() {
        let pages: Vec<Page> = Page::all().collect();
        assert_eq!(pages.len(), 15);
        for page in &pages {
            assert_eq!(Page::from_key(page.key()), Some(*page));
            assert_eq!(pages.iter().filter(|p| *p == page).count(), 1);
            assert!(crate::assets::has_icon(page.icon()), "{:?}", page);
        }
        assert_eq!(Page::from_key(" Providers "), Some(Page::Providers));
        assert_eq!(Page::from_key("nope"), None);
        // Built pages say nothing is planned; the rest list what is coming.
        for page in [Page::General, Page::Appearance, Page::Shortcuts, Page::Providers, Page::Connection] {
            assert!(page.planned().is_empty(), "{:?}", page);
        }
        for page in pages.iter().filter(|p| !matches!(p, Page::General | Page::Appearance | Page::Shortcuts | Page::Providers | Page::Connection)) {
            assert!(!page.planned().is_empty(), "{:?}", page);
        }
    }

    #[test]
    fn shortcuts_page_lists_real_keys() {
        assert!(SHORTCUTS.iter().any(|(_, _, keys)| *keys == "Ctrl+,"));
        assert!(SHORTCUTS.iter().all(|(section, action, keys)| !section.is_empty() && !action.is_empty() && !keys.is_empty()));
        // Every app-wide binding in src/main.rs is listed.
        for keys in ["Ctrl+N", "Ctrl+O", "Ctrl+Shift+A", "Ctrl+K", "Ctrl+B", "Ctrl+Alt+B", "Ctrl+P", "Ctrl+Shift+G", "Ctrl+Shift+L", "Esc"] {
            assert!(SHORTCUTS.iter().any(|(s, _, k)| *s == "App" && *k == keys), "{keys}");
        }
    }

    #[test]
    fn context_lengths_read_short() {
        assert_eq!(context_label(131_072), "131K");
        assert_eq!(context_label(4_000_000), "4M");
        assert_eq!(context_label(1_048_576), "1M");
        assert_eq!(context_label(2_500_000), "2.5M");
        assert_eq!(context_label(512), "512");
    }

    #[test]
    fn locate_finds_files_and_refuses_missing_paths() {
        assert!(locate(Path::new("definitely-not-a-prime-agent-binary.exe")).is_none());
        let here = std::env::current_exe().unwrap();
        assert_eq!(locate(&here), Some(here.clone()));
    }
}
