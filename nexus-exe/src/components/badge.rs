//! Count badges (Rediscord §4.3): red pill, "99+" cap, hidden at zero.
//! The bordered variant sits on rail icons with the rail colour as border.

use gpui::prelude::*;
use gpui::{div, rgb};

use crate::theme;

/// Badge label for a count: None at 0, "99+" above 99.
pub fn badge_text(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".to_string()),
    }
}

/// Bordered count pill. Renders nothing when `count == 0`.
/// `border` is the surface colour behind the badge (e.g. rail bg).
pub fn count_badge(count: u32, border: u32) -> gpui::AnyElement {
    match badge_text(count) {
        None => div().into_any(),
        Some(label) => div()
            .min_w(gpui::px(18.0))
            .h(gpui::px(18.0))
            .px_1()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgb(theme::red()))
            .border_2()
            .border_color(gpui::rgb(border))
            .text_color(gpui::white())
            .text_xs()
            .font_weight(gpui::FontWeight::BOLD)
            .child(label)
            .into_any(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_caps_at_99_plus() {
        assert_eq!(badge_text(0), None);
        assert_eq!(badge_text(1).as_deref(), Some("1"));
        assert_eq!(badge_text(42).as_deref(), Some("42"));
        assert_eq!(badge_text(99).as_deref(), Some("99"));
        assert_eq!(badge_text(100).as_deref(), Some("99+"));
        assert_eq!(badge_text(432).as_deref(), Some("99+"));
    }
}
