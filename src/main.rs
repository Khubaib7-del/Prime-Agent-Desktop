use gpui::{
    App, AppContext as _, Application, Bounds, KeyBinding, TitlebarOptions, WindowBounds,
    WindowOptions, px, rgb, size,
};
use gpui_component::{Root, Theme, ThemeMode};

mod agent;
mod conversation;
mod session;
mod shell;
mod workspace;

fn main() {
    Application::new().run(|cx: &mut App| {
        gpui_component::init(cx);
        cx.bind_keys([
            KeyBinding::new(
                "secondary-enter",
                shell::SendDraft,
                Some("PrimeComposer > Input"),
            ),
            KeyBinding::new("secondary-n", shell::NewSession, Some("PrimeDesktop")),
            KeyBinding::new("secondary-o", shell::OpenWorkspace, Some("PrimeDesktop")),
            KeyBinding::new(
                "secondary-shift-a",
                shell::AttachFiles,
                Some("PrimeDesktop"),
            ),
        ]);
        Theme::change(ThemeMode::Dark, None, cx);
        let colors = &mut Theme::global_mut(cx).colors;
        colors.ring = rgb(0xb1b1b1).into();
        colors.selection = rgb(0x585858).into();
        let preferred = size(px(1240.), px(800.));
        let window_size = cx.primary_display().map_or(preferred, |display| {
            let display_size = display.bounds().size;
            preferred.min(&size(display_size.width * 0.92, display_size.height * 0.88))
        });
        let bounds = Bounds::centered(None, window_size, cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Prime Agent Desktop".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(820.), px(520.)).min(&window_size)),
                ..Default::default()
            },
            |window, cx| {
                let shell = cx.new(|cx| shell::Shell::new(window, cx));
                cx.new(|cx| Root::new(shell, window, cx))
            },
        )
        .expect("open the Prime Agent Desktop window");
        cx.activate(true);
    });
}
