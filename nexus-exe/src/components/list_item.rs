//! List row shell (Rediscord §4.5): the workhorse sidebar/DM row.
//! Trailing hover actions must be siblings of this row (group hover),
//! never nested clickables inside it.

use gpui::prelude::*;
use gpui::{div, rgb};

use crate::theme;

/// Row container: rounded, padded, active/hover backgrounds.
/// `pad_y_px` is the vertical padding (6 for compact DM rows, 10 default).
pub fn row(id: String, active: bool, pad_y_px: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .rounded_md()
        .pl(gpui::px(12.0))
        .pr(gpui::px(8.0))
        .pt(gpui::px(pad_y_px))
        .pb(gpui::px(pad_y_px))
        .cursor_pointer()
        .when(active, |d| {
            d.bg(rgb(theme::bg_active()))
        })
        .when(!active, |d| {
            d.hover(|s| s.bg(rgb(theme::bg_hover())))
        })
}
