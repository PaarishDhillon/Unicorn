//! Notifications (Phoenix §3.6): in-app toast list management + OS
//! system notifications when the window is inactive.
//!
//! Tray icon is deliberately deferred: GPUI 0.3 has no tray API, and a
//! raw Shell_NotifyIconW implementation fights the GPUI event loop for
//! marginal benefit today. TODO(tray): cfg(windows) NotifyIcon with
//! Open/Quit menu + balloon toasts, only if it doesn't destabilise the
//! main window lifecycle.

/// (title, body, expires_ms, channel_id)
pub type Toast = (String, String, i64, Option<String>);

/// Push a toast onto the in-app list (90-char body cap, 6s TTL, max 4).
/// Returns true for message toasts (channel-tagged), which beep.
pub fn push_toast(
    list: &mut Vec<Toast>,
    title: &str,
    body: &str,
    channel_id: Option<String>,
    now_ms: i64,
) -> bool {
    let is_message_toast = channel_id.is_some();
    list.retain(|(_, _, expires, _)| *expires > now_ms);
    let body: String = body.chars().take(90).collect();
    list.push((title.to_string(), body, now_ms + 6_000, channel_id));
    while list.len() > 4 {
        list.remove(0);
    }
    is_message_toast
}

/// MessageBeep on a detached thread (unchanged legacy behaviour).
pub fn beep_async() {
    std::thread::spawn(|| unsafe {
        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
            windows::Win32::UI::WindowsAndMessaging::MB_OK,
        );
    });
}

/// Post an OS notification (no-op on platforms without support).
pub fn show_os(cx: &gpui::App, title: &str, body: &str, tag: &str) {
    cx.show_system_notification(gpui::SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    });
}
