//! Button primitives (Rediscord §4.4): primary, circular icon button,
//! and the 32px footer voice button. All colours via theme accessors;
//! callers chain `.on_click(...)` / `.tooltip(...)` on the returned
//! stateful div (ids are required by the caller).

use gpui::prelude::*;
use gpui::{div, rgb};

use crate::components::icon::icon;
use crate::theme;

/// Primary action button: accent bg, white text, hover darkens.
pub fn primary_btn(id: &str, label: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.to_string())
        .rounded_md()
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(rgb(theme::accent()))
        .text_color(gpui::white())
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .hover(|s| s.bg(rgb(theme::accent_hover())))
        .active(|s| s.opacity(0.84))
        .child(label.to_string())
}

/// Circular icon button (friends row actions, header cluster).
/// `box_px` = button diameter, `icon_px` = glyph size. Friend rows use
/// 40/20; pending accept/decline use the tighter 32/18.
pub fn rounded_icon_btn(
    id: &str,
    icon_name: &str,
    color: u32,
    box_px: f32,
    icon_px: f32,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.to_string())
        .size(gpui::px(box_px))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(rgb(theme::bg_sidebar()))
        .hover(|s| s.bg(rgb(theme::bg_hover())))
        .active(|s| s.bg(rgb(theme::bg_active())))
        .child(icon(icon_name, icon_px, color))
}

/// 32px footer voice button (mic / headphones / gear). Caller sets the
/// active-state background/text colours via `.when(...)` chaining.
pub fn voice_btn(id: &str, icon_name: &str, color: u32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.to_string())
        .size(gpui::px(32.0))
        .flex_none()
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(rgb(color))
        .hover(|s| {
            s.bg(rgb(theme::bg_hover()))
                .text_color(rgb(theme::text_body()))
        })
        .child(icon(icon_name, 20.0, color))
}
