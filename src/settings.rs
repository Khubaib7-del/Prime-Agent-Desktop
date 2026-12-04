//! Full-window settings (Ctrl+, or the palette), laid out like MiniMax Code's: a page list on the
//! left under "Return to app", a centred column of grouped rounded cards with a search field on
//! the right. One page today, Providers: every provider Prime Agent can run on with its logo, key
//! status (Credential Manager, the environment, or not set), Add key / Replace / Remove, a real
//! Test connection (latency and model list) and the model new sessions switch to.
//!
//! Buttons are Oxyn's `ButtonEl`, text fields Oxyn's `ImeInput`; the key field is the app's
//! masked `SecretInput` (Oxyn has no masked input). Oxyn's settings screens are sample-data
//! screens and cannot be fed provider rows (docs/oxyn-feedback.md).

use std::collections::HashMap;

use gpui::{
    App, Context, Div, ElementId, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    Render, SharedString, Window, div, prelude::*, px,
};
use oxyn_core::primitives::button::{ButtonSize, ButtonVariant};
use oxyn_gpui::{ButtonEl, ImeEvent, ImeInput};

use crate::{
    assets::{icon, prime_mark},
    clock,
    provider_test::{self, Outcome},
    providers::{
        self, CUSTOM, DefaultModel, KeyState, Logo, PROVIDERS, ProviderSpec, ProvidersFile, SUBQ, Sync,
    },
    secret::{self, KeyStore},
    secret_input::{SecretEvent, SecretInput},
    theme::{Palette, radius, text},
};

gpui::actions!(settings, [OpenSettings, CloseSettings]);

pub const CONTEXT: &str = "Settings";
const COLUMN: f32 = 720.;
const NAV_WIDTH: f32 = 232.;

/// What the settings screen tells the shell.
pub enum SettingsEvent {
    Close,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Providers,
}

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
    page: Page,
    store: &'static dyn KeyStore,
    file: ProvidersFile,
    file_error: Option<String>,
    states: HashMap<&'static str, Result<KeyState, String>>,
    /// The row whose key field is open.
    editing: Option<&'static str>,
    key_input: Entity<SecretInput>,
    search: Entity<ImeInput>,
    custom_url: Entity<ImeInput>,
    custom_models: Entity<ImeInput>,
    tests: HashMap<&'static str, TestState>,
    /// The row whose default-model list is open.
    model_list: Option<&'static str>,
    notices: HashMap<&'static str, Notice>,
    /// `models.json` state worth telling (a foreign entry, a write error).
    sync_note: Option<(bool, String)>,
}

impl SettingsView {
    pub fn new(palette: Palette, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let search = text_field("Search providers", cx);
        cx.subscribe(&search, |_, _, event: &ImeEvent, cx| {
            if *event == ImeEvent::Changed {
                cx.notify();
            }
        })
        .detach();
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
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut view = Self {
            focus,
            palette,
            page: Page::Providers,
            store: secret::store(),
            file,
            file_error,
            states: HashMap::new(),
            editing: None,
            key_input,
            search,
            custom_url,
            custom_models,
            tests: HashMap::new(),
            model_list: None,
            notices: HashMap::new(),
            sync_note: None,
        };
        view.refresh_states();
        view
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        self.palette = palette;
        self.key_input.update(cx, |input, cx| input.set_palette(palette, cx));
        for input in [&self.search, &self.custom_url, &self.custom_models] {
            input.update(cx, |input, cx| input.set_theme(palette.theme, cx));
        }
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
        let key = match self.store.get(id) {
            Ok(Some(key)) => key,
            Ok(None) => match std::env::var(spec.env).ok().and_then(|raw| secret::Secret::parse(&raw).ok()) {
                Some(key) => key,
                None => {
                    self.notices.insert(id, Notice { ok: false, text: "Add a key to test the connection.".into() });
                    cx.notify();
                    return;
                }
            },
            Err(error) => {
                self.notices.insert(id, Notice { ok: false, text: format!("Could not read the key: {error}") });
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
                if outcome.ok && !outcome.models.is_empty() {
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
        self.model_list = None;
        self.save_file();
        cx.notify();
    }

    // ── drawing ──

    fn nav(&self, cx: &Context<Self>) -> Div {
        let p = self.palette;
        div()
            .w(px(NAV_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .pt(px(14.))
            .child(
                div()
                    .id("return-to-app")
                    .h(px(34.))
                    .px(px(10.))
                    .mb(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(radius::ROW))
                    .text_color(p.muted)
                    .hover(|row| row.bg(p.hover).text_color(p.fg))
                    .cursor_pointer()
                    .child(icon("arrow-left", 17., p.muted))
                    .child("Return to app")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
            .child(
                div()
                    .px(px(10.))
                    .pb(px(6.))
                    .text_size(px(text::FOOTNOTE))
                    .text_color(p.subtle)
                    .child("Settings"),
            )
            .child(
                div()
                    .id("page-providers")
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(radius::ROW))
                    .when(self.page == Page::Providers, |row| row.bg(p.raised).text_color(p.fg))
                    .child(icon("plug", 17., p.muted))
                    .child("Providers"),
            )
    }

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
        match spec.logo {
            Logo::Brand(id) => match oxyn_gpui::brand_icon(id, 18., p.fg, true) {
                Some(mark) => tile.child(mark),
                None => tile.child(monogram(p, spec.name)),
            },
            Logo::Prime => tile.child(prime_mark(12., p.fg)),
            Logo::Monogram(letters) => tile.child(monogram(p, letters)),
            Logo::Icon(name) => tile.child(icon(name, 18., p.fg)),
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
                                    view.model_list = if view.model_list == Some(id) { None } else { Some(id) };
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
        if open {
            let mut list = div()
                .id(ElementId::Name(format!("models-{id}").into()))
                .max_h(px(240.))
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

fn monogram(p: Palette, letters: &str) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.fg)
        .child(SharedString::from(letters.to_owned()))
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
        if self.tests.values().any(|t| matches!(t, TestState::Running)) {
            window.request_animation_frame();
        }
        let query = self.search.read(cx).text().to_owned();
        let shown: Vec<&'static ProviderSpec> = PROVIDERS.iter().filter(|spec| matches(spec, &query)).collect();
        let mut list = card(p);
        for (i, spec) in shown.iter().enumerate() {
            list = list.child(self.row(spec, i == 0, cx));
        }
        if shown.is_empty() {
            list = list.child(
                div().p(px(16.)).text_size(px(text::SMALL)).text_color(p.subtle).child(format!("No provider matches \"{}\".", query.trim())),
            );
        }
        let notes = [self.file_error.clone().map(|e| (false, e)), self.sync_note.clone()];
        let column = div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Providers"))
            .child(div().text_size(px(text::UI)).text_color(p.muted).child(
                "Add a key to run Prime Agent on that provider's models. Keys never leave this machine except in requests to the provider.",
            ))
            .child(div().pt(px(4.)).child(self.search.clone()))
            .children(notes.into_iter().flatten().map(|(ok, text)| {
                div()
                    .text_size(px(text::SMALL))
                    .text_color(if ok { p.muted } else { p.warning })
                    .child(text)
            }))
            .child(list)
            .child(div().pt(px(8.)).text_size(px(text::FOOTNOTE)).text_color(p.subtle).child("Storage"))
            .child(self.storage_card())
            .child(div().h(px(40.)));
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
                    .rounded_tl(px(12.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(32.))
                    .pt(px(40.))
                    .child(column),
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
}
