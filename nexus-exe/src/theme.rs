//! Unicorn desktop color themes.
//!
//! Palette values are runtime-switchable (like Discord's Nitro themes, but
//! every theme here is free): the active palette lives behind a RwLock and
//! the `theme::bg_main()`-style accessors read it on every render, so
//! switching themes in Settings → Appearance applies instantly. The active
//! theme id is persisted in settings.json by the root view.

use gpui::{Background, Hsla, linear_color_stop, linear_gradient, rgb, rgba};
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg_rail: u32,
    pub bg_sidebar: u32,
    pub bg_main: u32,
    pub bg_elevated: u32,
    pub bg_input: u32,
    pub bg_hover: u32,
    pub bg_active: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub horn_gold: u32,
    pub green: u32,
    pub green_hover: u32,
    pub red: u32,
    pub red_hover: u32,
    pub amber: u32,
    pub text_primary: u32,
    pub text_body: u32,
    pub text_muted: u32,
    pub text_faint: u32,
    pub text_placeholder: u32,
}

pub struct ThemeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub palette: Palette,
}

pub const FONT_FAMILY: &str = "Segoe UI";

/// Layout geometry (px), shared by rail/sidebar/page shells.
pub const RAIL_W: f32 = 70.0;
pub const SIDEBAR_W: f32 = 240.0;
pub const PAGE_X: f32 = RAIL_W + SIDEBAR_W;
pub const HEADER_H: f32 = 48.0;

pub const DEFAULT_THEME_ID: &str = "liquid-glass";

/// Built-in themes. The first entry is the default.
pub const THEMES: &[ThemeDef] = &[
    ThemeDef {
        id: DEFAULT_THEME_ID,
        name: "Glacier",
        palette: Palette {
            bg_rail: 0x101629,
            bg_sidebar: 0x151E33,
            bg_main: 0x131B2E,
            bg_elevated: 0x24334E,
            bg_input: 0x10192C,
            bg_hover: 0x293753,
            bg_active: 0x304365,
            accent: 0x485AD0,
            accent_hover: 0x5468DF,
            horn_gold: 0xAFC8FF,
            green: 0x5EDBB8,
            green_hover: 0x40BD9A,
            red: 0xFF7896,
            red_hover: 0xE96482,
            amber: 0xF6C77F,
            text_primary: 0xF6F8FF,
            text_body: 0xDBE5F7,
            text_muted: 0xA9B9D4,
            text_faint: 0x90A3C2,
            text_placeholder: 0x879AB8,
        },
    },
    ThemeDef {
        id: "unicorn",
        name: "Unicorn Night",
        palette: Palette {
            bg_rail: 0x150E2E,
            bg_sidebar: 0x1E153F,
            bg_main: 0x251C46,
            bg_elevated: 0x2E2260,
            bg_input: 0x1A1236,
            bg_hover: 0x352768,
            bg_active: 0x42308A,
            accent: 0x8A63FF,
            accent_hover: 0x7552E8,
            horn_gold: 0xF5C451,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D6D,
            red_hover: 0xE23A57,
            amber: 0xF5C451,
            text_primary: 0xFFFFFF,
            text_body: 0xE6E1F7,
            text_muted: 0xB3A8D9,
            text_faint: 0x8E84BC,
            text_placeholder: 0x7A6FA8,
        },
    },
    ThemeDef {
        id: "slate",
        name: "Classic Slate",
        palette: Palette {
            bg_rail: 0x1E1F22,
            bg_sidebar: 0x2B2D31,
            bg_main: 0x313338,
            bg_elevated: 0x2B2D31,
            bg_input: 0x1E1F22,
            bg_hover: 0x35373C,
            bg_active: 0x404249,
            accent: 0x5865F2,
            accent_hover: 0x4751BE,
            horn_gold: 0xFEE75C,
            green: 0x23A55A,
            green_hover: 0x1E8E4C,
            red: 0xF23F43,
            red_hover: 0xD83538,
            amber: 0xF0B232,
            text_primary: 0xFFFFFF,
            text_body: 0xDBDEE1,
            text_muted: 0xB5BAC1,
            text_faint: 0x949BA4,
            text_placeholder: 0x80848E,
        },
    },
    ThemeDef {
        id: "ocean",
        name: "Deep Ocean",
        palette: Palette {
            bg_rail: 0x081826,
            bg_sidebar: 0x0C2438,
            bg_main: 0x0F2F47,
            bg_elevated: 0x14344F,
            bg_input: 0x081C2C,
            bg_hover: 0x1B4563,
            bg_active: 0x225A82,
            accent: 0x00A8FC,
            accent_hover: 0x0090D8,
            horn_gold: 0xF5C451,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D6D,
            red_hover: 0xE23A57,
            amber: 0xF5C451,
            text_primary: 0xFFFFFF,
            text_body: 0xDFF2FF,
            text_muted: 0xA8C6DE,
            text_faint: 0x7FA3BE,
            text_placeholder: 0x6B8CA8,
        },
    },
    ThemeDef {
        id: "ember",
        name: "Ember Sunset",
        palette: Palette {
            bg_rail: 0x200F0D,
            bg_sidebar: 0x2E1712,
            bg_main: 0x381D16,
            bg_elevated: 0x46251B,
            bg_input: 0x241009,
            bg_hover: 0x54301F,
            bg_active: 0x6B3B24,
            accent: 0xFF7A45,
            accent_hover: 0xF06432,
            horn_gold: 0xFFD166,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D6D,
            red_hover: 0xE23A57,
            amber: 0xFFB703,
            text_primary: 0xFFFFFF,
            text_body: 0xF7E8DC,
            text_muted: 0xD9BBA6,
            text_faint: 0xBD9B84,
            text_placeholder: 0xA37F68,
        },
    },
    ThemeDef {
        id: "forest",
        name: "Forest",
        palette: Palette {
            bg_rail: 0x0A1F14,
            bg_sidebar: 0x10291B,
            bg_main: 0x143322,
            bg_elevated: 0x1A402A,
            bg_input: 0x0C2418,
            bg_hover: 0x1F4D34,
            bg_active: 0x276345,
            accent: 0x57F287,
            accent_hover: 0x3ECF72,
            horn_gold: 0xF5C451,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D6D,
            red_hover: 0xE23A57,
            amber: 0xF5C451,
            text_primary: 0xFFFFFF,
            text_body: 0xE2F5E9,
            text_muted: 0xA9CBB6,
            text_faint: 0x7FA892,
            text_placeholder: 0x6B8F7A,
        },
    },
    ThemeDef {
        id: "rose",
        name: "Rosé",
        palette: Palette {
            bg_rail: 0x210A17,
            bg_sidebar: 0x2E1222,
            bg_main: 0x381A2C,
            bg_elevated: 0x462136,
            bg_input: 0x230C19,
            bg_hover: 0x522741,
            bg_active: 0x6B3355,
            accent: 0xEF5DA8,
            accent_hover: 0xD94B96,
            horn_gold: 0xF5C451,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D4D,
            red_hover: 0xE23A3A,
            amber: 0xF5C451,
            text_primary: 0xFFFFFF,
            text_body: 0xF9E3EE,
            text_muted: 0xD8A9C2,
            text_faint: 0xB983A3,
            text_placeholder: 0x9E6F8A,
        },
    },
    ThemeDef {
        id: "oled",
        name: "OLED Mono",
        palette: Palette {
            bg_rail: 0x000000,
            bg_sidebar: 0x0A0A0A,
            bg_main: 0x121212,
            bg_elevated: 0x1C1C1C,
            bg_input: 0x050505,
            bg_hover: 0x262626,
            bg_active: 0x333333,
            accent: 0x8A8A8A,
            accent_hover: 0x737373,
            horn_gold: 0xD6D6D6,
            green: 0x2BD9A8,
            green_hover: 0x1FBF8F,
            red: 0xFB4D6D,
            red_hover: 0xE23A57,
            amber: 0xD6D6D6,
            text_primary: 0xFFFFFF,
            text_body: 0xEDEDED,
            text_muted: 0xA3A3A3,
            text_faint: 0x737373,
            text_placeholder: 0x595959,
        },
    },
    ThemeDef {
        id: "sakura",
        name: "Sakura",
        palette: Palette {
            bg_rail: 0x241430,
            bg_sidebar: 0x2E1B3D,
            bg_main: 0x38234A,
            bg_elevated: 0x452A5C,
            bg_input: 0x281A38,
            bg_hover: 0x4F3268,
            bg_active: 0x5F3D7D,
            accent: 0xEF9BD8,
            accent_hover: 0xE07FC0,
            horn_gold: 0xFFE08A,
            green: 0x7FE0B2,
            green_hover: 0x5CC894,
            red: 0xFB6B8A,
            red_hover: 0xE24E73,
            amber: 0xFFD166,
            text_primary: 0xFFFFFF,
            text_body: 0xFBEAF6,
            text_muted: 0xDCB4D8,
            text_faint: 0xBE93C9,
            text_placeholder: 0xA176AF,
        },
    },
];

fn active() -> &'static RwLock<(String, Palette)> {
    static ACTIVE: OnceLock<RwLock<(String, Palette)>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new((DEFAULT_THEME_ID.to_string(), THEMES[0].palette)))
}

pub fn theme_list() -> &'static [ThemeDef] {
    THEMES
}

pub fn current_theme_id() -> String {
    active().read().map(|g| g.0.clone()).unwrap_or_else(|_| DEFAULT_THEME_ID.to_string())
}

pub fn set_theme(id: &str) {
    let def = THEMES.iter().find(|t| t.id == id).unwrap_or(&THEMES[0]);
    if let Ok(mut g) = active().write() {
        *g = (def.id.to_string(), def.palette);
    }
}

fn pal() -> Palette {
    active().read().map(|g| g.1).unwrap_or(THEMES[0].palette)
}

pub fn bg_rail() -> u32 { pal().bg_rail }
pub fn bg_sidebar() -> u32 { pal().bg_sidebar }
pub fn bg_main() -> u32 { pal().bg_main }
pub fn bg_elevated() -> u32 { pal().bg_elevated }
pub fn bg_input() -> u32 { pal().bg_input }
pub fn bg_hover() -> u32 { pal().bg_hover }
pub fn bg_active() -> u32 { pal().bg_active }
pub fn accent() -> u32 { pal().accent }
pub fn accent_hover() -> u32 { pal().accent_hover }
pub fn horn_gold() -> u32 { pal().horn_gold }
pub fn green() -> u32 { pal().green }
pub fn green_hover() -> u32 { pal().green_hover }
pub fn red() -> u32 { pal().red }
pub fn red_hover() -> u32 { pal().red_hover }
pub fn amber() -> u32 { pal().amber }
pub fn text_primary() -> u32 { pal().text_primary }
pub fn text_body() -> u32 { pal().text_body }
pub fn text_muted() -> u32 { pal().text_muted }
pub fn text_faint() -> u32 { pal().text_faint }
pub fn text_placeholder() -> u32 { pal().text_placeholder }

fn mix(base: u32, tint: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        (((base >> shift) & 255) * (100 - percent) + ((tint >> shift) & 255) * percent) / 100
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub fn workspace_background() -> Background {
    let palette = pal();
    linear_gradient(
        135.0,
        linear_color_stop(rgb(mix(palette.bg_main, palette.accent, 16)), 0.0),
        linear_color_stop(rgb(palette.bg_rail), 1.0),
    )
}

pub fn pane_background(color: u32) -> Background {
    rgba((color << 8) | 0xB8).into()
}

pub fn raised_background() -> Background {
    let palette = pal();
    linear_gradient(
        155.0,
        linear_color_stop(rgba((mix(palette.bg_elevated, palette.text_primary, 13) << 8) | 0xF5), 0.0),
        linear_color_stop(rgba((palette.bg_elevated << 8) | 0xFC), 1.0),
    )
}

pub fn divider() -> Hsla {
    rgba((text_primary() << 8) | 0x22).into()
}

pub fn surface_edge() -> Hsla {
    rgba((text_primary() << 8) | 0x38).into()
}

#[cfg(windows)]
pub fn apply_window_chrome(window: &gpui::Window, color: u32) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DwmSetWindowAttribute,
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(handle.hwnd.get() as _);
    // DWM COLORREF uses BGR byte order.
    let caption = ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff);
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1u32),
        (DWMWA_CAPTION_COLOR, caption),
        (DWMWA_BORDER_COLOR, caption),
        (DWMWA_TEXT_COLOR, 0x00F8F5EE),
    ] {
        // Older Windows builds may reject individual color attributes.
        let _ = unsafe {
            DwmSetWindowAttribute(hwnd, attribute, (&value as *const u32).cast(), 4)
        };
    }
}

pub fn link_color() -> u32 {
    mix(accent(), text_primary(), 55)
}
