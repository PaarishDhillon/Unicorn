//! Single source of truth for Unicorn desktop colors.
//! Mirrors the web client's palette (`client/src/index.css` CSS variables
//! plus the Tailwind hex values used across components).

pub const BG_RAIL: u32 = 0x1E1F22;
pub const BG_SIDEBAR: u32 = 0x2B2D31;
pub const BG_MAIN: u32 = 0x313338;
pub const BG_ELEVATED: u32 = 0x232428;
pub const BG_INPUT: u32 = 0x1E1F22;
pub const BG_HOVER: u32 = 0x35373C;
pub const BG_ACTIVE: u32 = 0x404249;

pub const ACCENT: u32 = 0x5865F2;
pub const ACCENT_HOVER: u32 = 0x4752C4;
pub const GREEN: u32 = 0x23A55A;
pub const GREEN_HOVER: u32 = 0x1E8E4C;
pub const RED: u32 = 0xF23F43;
pub const RED_HOVER: u32 = 0xD83538;
pub const AMBER: u32 = 0xF0B232;

pub const TEXT_PRIMARY: u32 = 0xFFFFFF;
pub const TEXT_BODY: u32 = 0xDBDEE1;
pub const TEXT_MUTED: u32 = 0xB5BAC1;
pub const TEXT_FAINT: u32 = 0x949BA4;
pub const TEXT_PLACEHOLDER: u32 = 0x80848E;

pub const FONT_FAMILY: &str = "Segoe UI";
