#![cfg_attr(not(test), windows_subsystem = "windows")]

use gpui::{App, AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, px, size};

pub(crate) use pad_core::{
    acp, agent, app_mcp, approval, checkpoints, config, context_info, crash, doctor, export,
    mention, model_catalog, project, secret, session_link, session_merge, settings_store,
    subagents, workspace,
};

mod assets;
mod brands;
mod caption;
mod clock;
mod conversation;
mod effort;
mod flight;
mod glass;
mod glide;
mod input;
mod markdown;
mod menu;
mod motion;
mod palette;
mod pane_tabs;
mod placeholder;
mod popover;
mod provider_test;
mod prefs;
mod providers;
mod secret_input;
mod session;
mod settings;
mod shell;
mod splash;
mod stream;
mod strip;
mod syntax;
mod theme;
mod threads;
mod update;

fn main() {
    crash::install();
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            input::bind_keys(cx);
            prime_ui::bind_ime_keys(cx);
            secret_input::bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-n", shell::NewSession, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-o", shell::OpenWorkspace, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-shift-a", shell::AttachFiles, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-b", shell::ToggleSidebar, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-alt-b", shell::ToggleRightPane, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-p", shell::ShowFiles, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-shift-g", shell::ShowReview, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-shift-l", shell::ToggleTheme, Some("PrimeDesktop")),
                KeyBinding::new("escape", shell::StopRun, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-k", shell::OpenPalette, Some("PrimeDesktop")),
                KeyBinding::new("ctrl-,", settings::OpenSettings, Some("PrimeDesktop")),
                KeyBinding::new("escape", settings::CloseSettings, Some(settings::CONTEXT)),
                KeyBinding::new("up", shell::PaletteUp, Some("CommandPalette")),
                KeyBinding::new("down", shell::PaletteDown, Some("CommandPalette")),
                KeyBinding::new("tab", shell::PaletteNextGroup, Some("CommandPalette")),
                KeyBinding::new("shift-tab", shell::PalettePreviousGroup, Some("CommandPalette")),
                KeyBinding::new("escape", shell::ClosePalette, Some("CommandPalette")),
            ]);
            let preferred = size(px(1280.), px(820.));
            let window_size = cx.primary_display().map_or(preferred, |display| {
                let display_size = display.bounds().size;
                preferred.min(&size(display_size.width * 0.92, display_size.height * 0.88))
            });
            let bounds = Bounds::centered(None, window_size, cx);
            let opened = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Prime Agent Desktop".into()),
                        // Windows: no OS caption strip; the shell draws its own caption buttons
                        // in its top bar (src/caption.rs).
                        appears_transparent: caption::custom(),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(820.), px(520.)).min(&window_size)),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| shell::Shell::new(window, cx)),
            );
            match opened {
                Ok(_) => {
                    crash::append("window opened");
                    cx.activate(true);
                }
                Err(error) => {
                    let text = format!("The window could not be opened: {error:#}");
                    crash::append(&text);
                    crash::alert(&format!(
                        "{text}\n\nThis usually means the graphics driver doesn't support DirectX 11. Updating it often fixes this."
                    ));
                    cx.quit();
                }
            }
        });
}
