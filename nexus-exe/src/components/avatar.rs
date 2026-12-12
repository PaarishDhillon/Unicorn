//! Avatar + presence status badge (Rediscord §4.2, Unicorn-adapted).
//! Colours come from theme accessors only; the badge border matches the
//! surface behind the avatar so it reads as a cut-out dot.

use gpui::prelude::*;
use gpui::{div, rgb};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceKind {
    Online,
    Idle,
    Dnd,
    Offline,
}

/// Map a server presence string to a badge kind. Unknown/empty = offline
/// (no "mobile" source exists on the server — never invent one).
pub fn presence_kind(presence: &str) -> PresenceKind {
    match presence {
        "online" => PresenceKind::Online,
        "idle" => PresenceKind::Idle,
        "dnd" => PresenceKind::Dnd,
        _ => PresenceKind::Offline,
    }
}

/// Solid badge colour for a presence kind (theme semantics).
pub fn status_color(kind: PresenceKind) -> u32 {
    match kind {
        PresenceKind::Online => theme::green(),
        PresenceKind::Idle => theme::amber(),
        PresenceKind::Dnd => theme::red(),
        PresenceKind::Offline => theme::text_faint(),
    }
}

/// Small presence dot rendered at the avatar's bottom-right.
/// `surface` is the colour behind the avatar (border + inner marks).
pub fn status_badge(presence: &str, surface: u32, badge_px: f32) -> impl IntoElement {
    let kind = presence_kind(presence);
    let inner = badge_px * 0.42;
    div()
        .size(gpui::px(badge_px))
        .flex_none()
        .rounded_full()
        .border_2()
        .border_color(gpui::rgb(surface))
        .bg(gpui::rgb(status_color(kind)))
        .flex()
        .items_center()
        .justify_center()
        .child(match kind {
            PresenceKind::Online => div(),
            PresenceKind::Offline => div()
                .size(gpui::px(inner))
                .rounded_full()
                .bg(gpui::rgb(surface)),
            PresenceKind::Dnd => div()
                .w(gpui::px(inner))
                .h(gpui::px((inner * 0.45).max(2.0)))
                .rounded_sm()
                .bg(gpui::rgb(surface)),
            PresenceKind::Idle => div()
                .relative()
                .size_full()
                .child(
                    div()
                        .absolute()
                        .top(gpui::px(badge_px * 0.08))
                        .left(gpui::px(badge_px * 0.08))
                        .size(gpui::px(inner * 0.8))
                        .rounded_full()
                        .bg(gpui::rgb(surface)),
                ),
        })
}

/// Circular avatar (`size` px) with fallback initial, plus a presence
/// badge pinned bottom-right. `url` is the already-concatenated avatar
/// URL (base + path), `bg` the user's avatar colour.
pub fn avatar_with_status(
    url: Option<String>,
    name: &str,
    bg: u32,
    size: f32,
    surface: u32,
    presence: &str,
) -> impl IntoElement {
    let badge_px = (size * 0.47).clamp(11.0, 20.0);
    let initial = name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".to_string());
    div()
        .relative()
        .size(gpui::px(size))
        .flex_none()
        .child(
            div()
                .size_full()
                .rounded_full()
                .overflow_hidden()
                .bg(gpui::rgb(bg))
                .flex()
                .items_center()
                .justify_center()
                .text_color(gpui::white())
                .font_weight(gpui::FontWeight::BOLD)
                .child(match url {
                    Some(u) if !u.is_empty() => gpui::img(u).size_full().into_any(),
                    _ => div().child(initial).into_any(),
                }),
        )
        .child(
            div()
                .absolute()
                .bottom(gpui::px(-2.0))
                .right(gpui::px(-2.0))
                .child(status_badge(presence, surface, badge_px)),
        )
}

/// Circular avatar with NO presence badge (pending-request rows must not
/// show presence, per brief §4.11).
pub fn avatar_plain(url: Option<String>, name: &str, bg: u32, size: f32) -> impl IntoElement {
    let initial = name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".to_string());
    div()
        .size(gpui::px(size))
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .bg(gpui::rgb(bg))
        .flex()
        .items_center()
        .justify_center()
        .text_color(gpui::white())
        .font_weight(gpui::FontWeight::BOLD)
        .child(match url {
            Some(u) if !u.is_empty() => gpui::img(u).size_full().into_any(),
            _ => div().child(initial).into_any(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_mapping() {
        assert_eq!(presence_kind("online"), PresenceKind::Online);
        assert_eq!(presence_kind("idle"), PresenceKind::Idle);
        assert_eq!(presence_kind("dnd"), PresenceKind::Dnd);
        assert_eq!(presence_kind("offline"), PresenceKind::Offline);
        assert_eq!(presence_kind(""), PresenceKind::Offline);
        assert_eq!(presence_kind("mobile"), PresenceKind::Offline);
        assert_eq!(presence_kind("whatever"), PresenceKind::Offline);
    }

    #[test]
    fn status_colours_are_theme_semantics() {
        assert_eq!(status_color(PresenceKind::Online), theme::green());
        assert_eq!(status_color(PresenceKind::Idle), theme::amber());
        assert_eq!(status_color(PresenceKind::Dnd), theme::red());
        assert_eq!(status_color(PresenceKind::Offline), theme::text_faint());
    }
}
