//! SVG icon helper. Icons live in assets/icons/*.svg (embedded in the
//! exe via `UnicornAssets` in main.rs) and are tinted by `text_color`,
//! so callers pass a theme accessor colour — never a hardcoded hex.

use gpui::prelude::*;

/// Render icon `name` (without extension) at `size` px in `color`.
pub fn icon(name: &str, size: f32, color: u32) -> gpui::Svg {
    gpui::svg()
        .path(format!("icons/{name}.svg"))
        .size(gpui::px(size))
        .text_color(gpui::rgb(color))
}
