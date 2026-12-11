#![cfg_attr(windows, windows_subsystem = "windows")]

mod components;
mod services;
mod theme;
mod views;

use gpui::{
    App, AppContext, Bounds, Focusable, QuitMode, TaskExt, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use gpui_platform::application;

use views::root::RootView;

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            components::text_field::bind_text_field_keys(cx);
            let bounds = Bounds::centered(None, size(px(1280.0), px(780.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(900.0), px(560.0))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Unicorn".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let view = cx.new(|cx| RootView::new(cx));
                    let connect_entity = view.read(cx).connect.clone();
                    let server_url_handle =
                        connect_entity.read(cx).server_url.focus_handle(cx);
                    window.focus(&server_url_handle, cx);
                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
