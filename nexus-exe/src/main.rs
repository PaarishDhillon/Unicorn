#![cfg_attr(windows, windows_subsystem = "windows")]

use gpui::{
    App, AppContext, Bounds, Focusable, QuitMode, TaskExt, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use gpui_platform::application;

use unicorn_desktop::views::root::RootView;

/// Embedded asset source: the Unicorn icon set ships inside the exe
/// (assets/icons/*.svg, see assets/README.md for licensing).
struct UnicornAssets;

const ICON_PATHS: &[&str] = &[
    "icons/chat.svg",
    "icons/check.svg",
    "icons/chevron-down.svg",
    "icons/chevron-right.svg",
    "icons/dots.svg",
    "icons/gear.svg",
    "icons/hash.svg",
    "icons/headphones-off.svg",
    "icons/headphones.svg",
    "icons/horn.svg",
    "icons/inbox.svg",
    "icons/mic-off.svg",
    "icons/mic.svg",
    "icons/monitor.svg",
    "icons/paperclip.svg",
    "icons/phone-off.svg",
    "icons/phone.svg",
    "icons/pin.svg",
    "icons/plus.svg",
    "icons/search.svg",
    "icons/smile.svg",
    "icons/users.svg",
    "icons/video-off.svg",
    "icons/video.svg",
    "icons/volume-2.svg",
    "icons/volume-x.svg",
    "icons/x.svg",
];

impl gpui::AssetSource for UnicornAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let bytes: &[u8] = match path {
            "icons/chat.svg" => include_bytes!("../assets/icons/chat.svg"),
            "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
            "icons/chevron-down.svg" => include_bytes!("../assets/icons/chevron-down.svg"),
            "icons/chevron-right.svg" => include_bytes!("../assets/icons/chevron-right.svg"),
            "icons/dots.svg" => include_bytes!("../assets/icons/dots.svg"),
            "icons/gear.svg" => include_bytes!("../assets/icons/gear.svg"),
            "icons/hash.svg" => include_bytes!("../assets/icons/hash.svg"),
            "icons/headphones-off.svg" => include_bytes!("../assets/icons/headphones-off.svg"),
            "icons/headphones.svg" => include_bytes!("../assets/icons/headphones.svg"),
            "icons/horn.svg" => include_bytes!("../assets/icons/horn.svg"),
            "icons/inbox.svg" => include_bytes!("../assets/icons/inbox.svg"),
            "icons/mic-off.svg" => include_bytes!("../assets/icons/mic-off.svg"),
            "icons/mic.svg" => include_bytes!("../assets/icons/mic.svg"),
            "icons/monitor.svg" => include_bytes!("../assets/icons/monitor.svg"),
            "icons/paperclip.svg" => include_bytes!("../assets/icons/paperclip.svg"),
            "icons/phone-off.svg" => include_bytes!("../assets/icons/phone-off.svg"),
            "icons/phone.svg" => include_bytes!("../assets/icons/phone.svg"),
            "icons/pin.svg" => include_bytes!("../assets/icons/pin.svg"),
            "icons/plus.svg" => include_bytes!("../assets/icons/plus.svg"),
            "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
            "icons/smile.svg" => include_bytes!("../assets/icons/smile.svg"),
            "icons/users.svg" => include_bytes!("../assets/icons/users.svg"),
            "icons/video-off.svg" => include_bytes!("../assets/icons/video-off.svg"),
            "icons/video.svg" => include_bytes!("../assets/icons/video.svg"),
            "icons/volume-2.svg" => include_bytes!("../assets/icons/volume-2.svg"),
            "icons/volume-x.svg" => include_bytes!("../assets/icons/volume-x.svg"),
            "icons/x.svg" => include_bytes!("../assets/icons/x.svg"),
            _ => return Ok(None),
        };
        Ok(Some(std::borrow::Cow::Borrowed(bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        Ok(ICON_PATHS
            .iter()
            .filter(|p| path.is_empty() || p.starts_with(path))
            .map(|p| gpui::SharedString::from(*p))
            .collect())
    }
}

fn main() {
    // Single-instance guard: a second launch would create a second
    // window whose stale GPUI surface state confuses diagnostics (and
    // users). If another instance is running, activate its window
    // and exit.
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::core::w;
        unsafe {
            match CreateMutexW(None, false, w!("Local\\UnicornDesktopSingleton")) {
                Ok(handle) => {
                    if windows::Win32::Foundation::GetLastError()
                        == windows::Win32::Foundation::ERROR_ALREADY_EXISTS
                    {
                        // Another instance is already running; exit so
                        // there is always exactly one window/process.
                        let _ = windows::Win32::Foundation::CloseHandle(handle);
                        std::process::exit(0);
                    }
                    // Keep the handle alive for the process lifetime by
                    // leaking it intentionally.
                    std::mem::forget(handle);
                }
                Err(_) => {}
            }
        }
    }
    application()
        .with_assets(UnicornAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            unicorn_desktop::components::text_field::bind_text_field_keys(cx);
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
