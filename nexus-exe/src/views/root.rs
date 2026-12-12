use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnimationExt as _, Context, Entity, FontWeight, ScrollHandle, SharedString, Subscription,
    TaskExt, Window, div, px, rgb,
};

use serde_json::{Value, json};

use crate::components::avatar::{avatar_plain, avatar_with_status};
use crate::components::buttons::rounded_icon_btn;
use crate::components::icon::icon;
use crate::components::badge::count_badge;
use crate::components::buttons::voice_btn;
use crate::components::text_field::{TextField, TextFieldEvent};
use crate::services::api::{
    ApiClient, ChannelDto, DirectCallDto, DmThreadDto, FriendEntryDto, MessageDto, RoleDto,
    ServerDetailDto, ServerUrlDto, UserDto, VoiceParticipantDto, run_blocking,
};
use crate::services::voice::{
    VoiceCommand, VoiceEvent, build_ice_servers, connect_voice, list_audio_devices,
};
use crate::services::ws::{WsCommand, connect_ws};
use crate::theme;

use super::connect::{ConnectView, LoginSuccess};

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// GPUI updates the logical client size on native resize and DPI events.
fn logical_client_size(window: &Window) -> (gpui::Pixels, gpui::Pixels) {
    let viewport = window.viewport_size();
    (viewport.width, viewport.height)
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Connect,
    Workspace,
}

#[derive(Clone, Copy, PartialEq)]
enum PrefToggle {
    EchoCancellation,
    NoiseSuppression,
    AutoGain,
    SoundEffects,
    Notifications,
    PublicStun,
}

/// Drag payload for moving a voice participant between channels.
#[derive(Clone)]
struct DragParticipant {
    user_id: String,
    user_name: String,
}

struct DragPreview {
    name: String,
}

/// Simple text tooltip view (GPUI `.tooltip()` builder target).
struct TextTip {
    label: String,
}

impl gpui::Render for TextTip {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::bg_active()))
            .bg(rgb(theme::bg_elevated()))
            .px_2()
            .py_1()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(gpui::white())
            .shadow_lg()
            .child(self.label.clone())
    }
}

impl gpui::Render for DragPreview {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .rounded_md()
            .bg(rgb(theme::accent()))
            .px_2()
            .py_1()
            .text_xs()
            .text_color(gpui::white())
            .child(format!("👤 {}", self.name))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Modal {
    None,
    CreateServer,
    JoinServer,
    CreateChannel,
    Settings,
    Profile,
    Search,
    ConfirmDelete,
    Roles,
    CreateCategory,
    GoLive,
    Lightbox,
    Invite,
    QuickSwitch,
    Pins,
    Shortcuts,
    ServerSettings,
}

#[derive(Clone)]
struct QuickEntry {
    title: String,
    subtitle: String,
    server_idx: Option<usize>,
    channel_id: Option<String>,
    dm_peer_id: Option<String>,
}

pub struct RootView {
    pub connect: Entity<ConnectView>,
    screen: Screen,
    _subscription: Subscription,
    token: Option<String>,
    base_url: String,
    user: Option<UserDto>,
    servers: Vec<ServerDetailDto>,
    active_server: Option<usize>,
    active_channel: Option<String>,
    messages: Vec<MessageDto>,
    status: SharedString,
    scroll: ScrollHandle,
    ws_commands: Option<tokio::sync::mpsc::UnboundedSender<WsCommand>>,
    voice_tx: Option<tokio::sync::mpsc::UnboundedSender<VoiceCommand>>,
    voice_channel_id: Option<String>,
    pending_voice_channel: Option<String>,
    voice_participants: Vec<VoiceParticipantDto>,
    voice_muted: bool,
    voice_deafened: bool,
    composer: Entity<TextField>,
    _composer_subscription: Subscription,
    typing: Vec<(String, String, i64)>,
    last_typing_sent_ms: i64,
    show_friends: bool,
    /// (channel_id, peer_id, peer display name) for the open DM, if any.
    active_dm: Option<(String, String, String)>,
    friends: Vec<FriendEntryDto>,
    dm_threads: Vec<DmThreadDto>,
    dm_create_open: bool,
    blocked_users: Vec<UserDto>,
    friend_input: Entity<TextField>,
    _friend_subscription: Subscription,
    friend_search_input: Entity<TextField>,
    _friend_search_subscription: Subscription,
    friend_add_result: Option<(String, bool)>,
    modal: Modal,
    server_name_input: Entity<TextField>,
    server_settings_name: Entity<TextField>,
    _server_settings_subscription: Subscription,
    server_settings_color: String,
    server_delete_armed: bool,
    server_settings_tab: &'static str,
    server_menu: Option<gpui::Point<gpui::Pixels>>,
    _server_name_subscription: Subscription,
    invite_input: Entity<TextField>,
    _invite_subscription: Subscription,
    channel_name_input: Entity<TextField>,
    _channel_name_subscription: Subscription,
    settings_name_input: Entity<TextField>,
    settings_status_input: Entity<TextField>,
    settings_banner_input: Entity<TextField>,
    settings_avatar_input: Entity<TextField>,
    settings_turn_url_input: Entity<TextField>,
    settings_turn_user_input: Entity<TextField>,
    settings_turn_cred_input: Entity<TextField>,
    settings_custom_stun_input: Entity<TextField>,
    settings_presence: String,
    settings_avatar_color: String,
    local_settings: LocalSettings,
    settings_tab: String,
    audio_inputs: Vec<String>,
    audio_outputs: Vec<String>,
    ptt_capturing: bool,
    server_urls: Vec<ServerUrlDto>,
    copied_url: Option<String>,
    replying_to: Option<(String, String, String)>,
    local_speaking: bool,
    search_input: Entity<TextField>,
    quick_input: Entity<TextField>,
    quick_selected: usize,
    _quick_subscription: Subscription,
    _search_subscription: Subscription,
    search_results: Vec<MessageDto>,
    search_selected: usize,
    notifications_enabled: bool,
    members_online_only: bool,
    show_members: bool,
    show_dm_profile: bool,
    window_title_cache: String,
    #[cfg(windows)]
    caption_color: Option<u32>,
    confirm_delete_message: Option<String>,
    confirm_delete_channel: Option<String>,
    watching_user: Option<String>,
    watching_name: String,
    watched_users: Vec<String>,
    screen_images: HashMap<String, Arc<gpui::RenderImage>>,
    camera_images: HashMap<String, Arc<gpui::RenderImage>>,
    self_preview_image: Option<Arc<gpui::RenderImage>>,
    peer_transports: HashMap<String, String>,
    arena_open: bool,
    hud_visible: bool,
    stream_frame_stamps: HashMap<String, VecDeque<i64>>,
    stream_bitrate_acc: HashMap<String, (u64, i64)>,
    stream_bitrates: HashMap<String, u32>,
    peer_rtts: HashMap<String, u32>,
    ws_reconnecting: bool,
    ws_reconnect_attempt: u32,
    ws_voice_channel_restore: Option<String>,
    loading_older: bool,
    servers_loaded: bool,
    has_more_history: bool,
    server_ice: Vec<crate::services::api::ServerIceDto>,
    server_ice_checked: bool,
    mention_suggestions: Vec<(String, String)>,
    mention_range: Option<std::ops::Range<usize>>,
    mention_selected: usize,
    mention_last_query: String,
    mention_counts: HashMap<String, u32>,
    input_devices_open: bool,
    vad_dragging: bool,
    output_devices_open: bool,
    pins_list: Vec<MessageDto>,
    pending_jump: Option<(String, i64, u32)>,
    composer_drafts: HashMap<String, String>,
    highlight_message: Option<(String, i64)>,
    channel_participants: HashMap<String, Vec<VoiceParticipantDto>>,
    emoji_open: bool,
    create_icon_color: String,
    slowmode_input: Entity<TextField>,
    channel_topic_input: Entity<TextField>,
    create_category_id: Option<String>,
    collapsed_categories: HashSet<String>,
    editing_role_id: Option<String>,
    editing_channel: Option<String>,
    create_is_stage: bool,
    create_locked: bool,
    role_name_input: Entity<TextField>,
    category_name_input: Entity<TextField>,
    _category_subscription: Subscription,
    role_color: String,
    role_perms: i64,
    screen_image: Option<Arc<gpui::RenderImage>>,
    new_channel_kind: String,
    user_volumes: HashMap<String, f32>,
    /// (title, body, expires_at_ms, open_channel_id) toast notifications.
    notifications: Vec<(String, String, i64, Option<String>)>,
    /// Last rendered window-active state (drives OS notifications).
    window_is_active: bool,
    sharing_screen: bool,
    sharing_camera: bool,
    recording: bool,
    camera_devices: Vec<String>,
    golive_windows: Vec<String>,
    golive_monitors: Vec<(usize, String, u32, u32)>,
    golive_thumbnails: HashMap<String, Arc<gpui::RenderImage>>,
    golive_source: Option<crate::services::screen::CaptureSource>,
    golive_system_audio: bool,
    encoder_probe_running: bool,
    unread_counts: HashMap<String, u32>,
    last_read_ids: HashMap<String, String>,
    voice_counts: HashMap<String, usize>,
    editing_message: Option<String>,
    profile_user: Option<UserDto>,
    channel_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    context_menu: Option<(UserDto, gpui::Point<gpui::Pixels>)>,
    message_menu: Option<(MessageDto, gpui::Point<gpui::Pixels>)>,
    context_menu_servers: bool,
    friends_tab: String,
    profile_invite_open: bool,
    pending_attachments: Vec<crate::services::api::AttachmentDto>,
    lightbox_url: Option<String>,
    lightbox_name: String,
    incoming_call: Option<DirectCallDto>,
    outgoing_call: Option<DirectCallDto>,
    active_call_id: Option<String>,
    reaction_picker_for: Option<String>,
    last_frame_notify_ms: i64,
    drag_over_channel: Option<String>,
    file_drag_over: bool,
    relay_requested: HashSet<String>,
    relay_codec_by_user: HashMap<String, String>,
    watch_started_ms: HashMap<String, i64>,
    relay_rx_counts: HashMap<String, u64>,
    editing_category_id: Option<String>,
    confirm_friend_action: Option<(String, String)>,
    last_send_ms: HashMap<String, i64>,
    ring_gen: Arc<std::sync::atomic::AtomicU32>,
}

fn parse_hex_color(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(theme::accent())
}

/// Top assigned role (name, color hex) for a member, if any.
fn top_role<'a>(detail: &'a ServerDetailDto, user_id: &str) -> Option<&'a RoleDto> {
    let role_ids = detail.member_roles.get(user_id)?;
    detail
        .roles
        .iter()
        .filter(|r| role_ids.contains(&r.id))
        .max_by_key(|r| r.position)
}

/// Mirrors shared/src/permissions.ts getEffectivePermissions.
fn effective_perms(detail: &ServerDetailDto, user_id: &str, channel_id: Option<&str>) -> i64 {
    if detail.server.owner_id == user_id {
        return 127;
    }
    let assigned: std::collections::HashSet<&str> = detail
        .member_roles
        .get(user_id)
        .map(|v| v.iter().map(|i| i.as_str()).collect())
        .unwrap_or_default();
    let applicable: Vec<&RoleDto> = detail
        .roles
        .iter()
        .filter(|r| r.is_default || assigned.contains(r.id.as_str()))
        .collect();
    let mut base: i64 = 0;
    for r in &applicable {
        base |= r.permissions;
    }
    let Some(cid) = channel_id else {
        return base;
    };
    let app_ids: std::collections::HashSet<&str> =
        applicable.iter().map(|r| r.id.as_str()).collect();
    let (mut deny, mut allow) = (0i64, 0i64);
    for o in &detail.channel_overrides {
        if o.channel_id == cid && app_ids.contains(o.role_id.as_str()) {
            if o.allowed {
                allow |= o.permission;
            } else {
                deny |= o.permission;
            }
        }
    }
    (base & !deny) | allow
}

fn can_view_channel(detail: &ServerDetailDto, user_id: &str, channel_id: &str) -> bool {
    effective_perms(detail, user_id, Some(channel_id)) & 1 == 1
}

fn volumes_path() -> std::path::PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Unicorn")
        .join("volumes.json")
}

fn load_volumes() -> HashMap<String, f32> {
    let mut out = HashMap::new();
    if let Ok(text) = std::fs::read_to_string(volumes_path()) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
        {
            for (k, v) in map {
                if let Some(f) = v.as_f64() {
                    out.insert(k, (f as f32).clamp(0.0, 2.0));
                }
            }
        }
    }
    out
}

fn save_volumes(volumes: &HashMap<String, f32>) {
    let path = volumes_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let map: HashMap<String, f32> = volumes.clone();
    if let Ok(text) = serde_json::to_string(&map) {
        let _ = std::fs::write(&path, text);
    }
}

/// Local (per-install) preferences mirrored from the web client's
/// SettingsModal tabs, persisted to %APPDATA%\Unicorn\settings.json.
#[derive(Clone, Debug)]
struct LocalSettings {
    input_device: String,
    input_device_id: String,
    output_device: String,
    output_device_id: String,
    /// Noise gate as a percentage (web scale 2..60); RMS = pct * 0.002.
    vad_percent: f32,
    ptt_enabled: bool,
    ptt_key: String,
    echo_cancellation: bool,
    noise_suppression: bool,
    auto_gain: bool,
    sound_effects: bool,
    stream_resolution: String,
    stream_fps: u32,
    stream_bitrate_kbps: u32,
    system_audio: bool,
    use_public_stun: bool,
    turn_url: String,
    turn_username: String,
    turn_credential: String,
    custom_stun: String,
    notifications_enabled: bool,
    theme: String,
    /// H.264 encoder preference: "auto" | "hardware" | "software".
    encoder_preference: String,
    /// Last encoder-probe one-line summary (Settings → Stream).
    encoder_probe_summary: String,
    /// Selected webcam by display name (empty = first camera).
    camera_device: String,
    /// Mirror the camera preview horizontally.
    camera_mirror: bool,
    /// Last server URL used for login (keychain credential key); see
    /// services::api::normalize_server_url. Session restore reads with
    /// exactly this normalised key.
    server_url: String,
}

impl Default for LocalSettings {
    fn default() -> Self {
        Self {
            input_device: String::new(),
            input_device_id: String::new(),
            output_device: String::new(),
            output_device_id: String::new(),
            vad_percent: 10.0,
            ptt_enabled: false,
            ptt_key: "v".to_string(),
            // Echo cancellation via Windows communications endpoints.
            echo_cancellation: false,
            noise_suppression: true,
            auto_gain: true,
            sound_effects: true,
            stream_resolution: "source".to_string(),
            stream_fps: 60,
            stream_bitrate_kbps: 25000,
            system_audio: true,
            use_public_stun: true,
            turn_url: String::new(),
            turn_username: String::new(),
            turn_credential: String::new(),
            custom_stun: String::new(),
            notifications_enabled: true,
            theme: theme::DEFAULT_THEME_ID.to_string(),
            encoder_preference: "auto".to_string(),
            encoder_probe_summary: String::new(),
            camera_device: String::new(),
            camera_mirror: true,
            server_url: "http://127.0.0.1:3001".to_string(),
        }
    }
}

impl LocalSettings {
    fn vad_rms(&self) -> f32 {
        (self.vad_percent * 0.002).clamp(0.001, 0.5)
    }

    fn stream_dims(&self) -> (u32, u32, bool) {
        match self.stream_resolution.as_str() {
            // Source/native: encoder is sized to the first captured frame
            // (voice.rs source_native path); dims here are only a cap.
            "source" => (3840, 2160, true),
            "2160p" => (3840, 2160, false),
            "1440p" => (2560, 1440, false),
            "1080p" => (1920, 1080, false),
            _ => (1280, 720, false),
        }
    }

    fn ice_servers(&self) -> Vec<crate::services::voice::RTCIceServer> {
        build_ice_servers(
            self.use_public_stun,
            &self.turn_url,
            &self.turn_username,
            &self.turn_credential,
            &self.custom_stun,
        )
    }
}

fn settings_path() -> std::path::PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Unicorn")
        .join("settings.json")
}

fn load_settings() -> LocalSettings {
    let mut s = LocalSettings::default();
    let Ok(text) = std::fs::read_to_string(settings_path()) else {
        return s;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return s;
    };
    let get_str = |k: &str| map.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let get_bool = |k: &str, d: bool| map.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    s.input_device = get_str("inputDevice");
    s.input_device_id = get_str("inputDeviceId");
    s.output_device_id = get_str("outputDeviceId");
    s.output_device = get_str("outputDevice");
    if let Some(f) = map.get("vadPercent").and_then(|v| v.as_f64()) {
        s.vad_percent = (f as f32).clamp(0.0, 100.0);
    }
    s.ptt_enabled = get_bool("pttEnabled", false);
    let key = get_str("pttKey");
    if !key.is_empty() {
        s.ptt_key = key;
    }
    // EC = prefer Windows communications endpoints (system AEC/AGC).
    // Default OFF; honoured when the user enables it in Voice settings.
    s.echo_cancellation = get_bool("echoCancellation", false);
    s.noise_suppression = get_bool("noiseSuppression", true);
    s.auto_gain = get_bool("autoGain", true);
    s.sound_effects = get_bool("soundEffects", true);
    let res = get_str("streamResolution");
    if !res.is_empty() {
        s.stream_resolution = res;
    }
    if let Some(n) = map.get("streamFps").and_then(|v| v.as_u64()) {
        s.stream_fps = (n as u32).clamp(1, 120);
    }
    if let Some(n) = map.get("streamBitrateKbps").and_then(|v| v.as_u64()) {
        s.stream_bitrate_kbps = n as u32;
    }
    s.use_public_stun = get_bool("usePublicStun", true);
    s.turn_url = get_str("turnUrl");
    s.turn_username = get_str("turnUsername");
    s.turn_credential = get_str("turnCredential");
    s.custom_stun = get_str("customStun");
    s.notifications_enabled = get_bool("notificationsEnabled", true);
    s.system_audio = get_bool("streamSystemAudio", true);
    let theme_id = get_str("theme");
    if !theme_id.is_empty() {
        s.theme = theme_id;
    }
    let server_url = get_str("serverUrl");
    if !server_url.is_empty() {
        s.server_url = crate::services::api::normalize_server_url(&server_url);
    }
    let enc_pref = get_str("encoderPreference");
    if !enc_pref.is_empty() {
        s.encoder_preference = enc_pref;
    }
    s.encoder_probe_summary = get_str("encoderProbeSummary");
    s.camera_device = get_str("cameraDevice");
    s.camera_mirror = get_bool("cameraMirror", true);
    // One-time quality upgrade: installs saved before the native/highest
    // defaults existed get bumped from the old 720p30/2.5Mbps defaults.
    if map.get("qualityV2").and_then(|v| v.as_bool()) != Some(true) {
        if s.stream_resolution == "720p" {
            s.stream_resolution = "source".to_string();
        }
        if s.stream_fps == 30 {
            s.stream_fps = 60;
        }
        if s.stream_bitrate_kbps == 2500 {
            s.stream_bitrate_kbps = 25000;
        }
    }
    s
}

fn save_settings(s: &LocalSettings) {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = json!({
        "schemaVersion": 1,
        "inputDevice": s.input_device,
        "inputDeviceId": s.input_device_id,
        "outputDevice": s.output_device,
        "outputDeviceId": s.output_device_id,
        "vadPercent": s.vad_percent,
        "pttEnabled": s.ptt_enabled,
        "pttKey": s.ptt_key,
        "echoCancellation": s.echo_cancellation,
        "noiseSuppression": s.noise_suppression,
        "autoGain": s.auto_gain,
        "soundEffects": s.sound_effects,
        "streamResolution": s.stream_resolution,
        "streamFps": s.stream_fps,
        "streamBitrateKbps": s.stream_bitrate_kbps,
        "usePublicStun": s.use_public_stun,
        "turnUrl": s.turn_url,
        "turnUsername": s.turn_username,
        "turnCredential": s.turn_credential,
        "customStun": s.custom_stun,
        "notificationsEnabled": s.notifications_enabled,
        "streamSystemAudio": s.system_audio,
        "theme": s.theme,
        "encoderPreference": s.encoder_preference,
        "encoderProbeSummary": s.encoder_probe_summary,
        "cameraDevice": s.camera_device,
        "cameraMirror": s.camera_mirror,
        "serverUrl": s.server_url,
        "qualityV2": true,
    });
    if let Ok(text) = serde_json::to_string(&text) {
        let _ = std::fs::write(&path, text);
    }
}

fn drafts_path() -> std::path::PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("Unicorn")
        .join("drafts.json")
}

fn load_drafts() -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    if let Ok(text) = std::fs::read_to_string(drafts_path()) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
            for (k, v) in map {
                if let Some(s) = v.as_str() {
                    out.insert(k, s.to_string());
                }
            }
        }
    }
    out
}

fn save_drafts(drafts: &std::collections::HashMap<String, String>) {
    let path = drafts_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let obj: serde_json::Map<String, Value> = drafts
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    if let Ok(text) = serde_json::to_string(&Value::Object(obj)) {
        let _ = std::fs::write(&path, text);
    }
}

fn fmt_bytes(n: i64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

enum MdSeg {
    Text(
        String,
        Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
        Vec<(std::ops::Range<usize>, String)>,
    ),
    Code(String),
}

fn md_inline(src: &str) -> (
    String,
    Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
    Vec<(std::ops::Range<usize>, String)>,
) {
    let mut out = String::new();
    let mut styles: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> = Vec::new();
    let mut links: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut i = 0usize;
    while i < src.len() {
        let rest = &src[i..];
        // [label](url) link
        if rest.starts_with('[') {
            if let Some(close) = rest.find("](") {
                if let Some(end_rel) = rest[close + 2..].find(')') {
                    let label = &rest[1..close];
                    let url = &rest[close + 2..close + 2 + end_rel];
                    let start = out.len();
                    out.push_str(label);
                    links.push((
                        start..out.len(),
                        normalize_url(url),
                    ));
                    styles.push((
                        start..out.len(),
                        gpui::HighlightStyle {
                            color: Some(rgb(theme::link_color()).into()),
                            underline: Some(gpui::UnderlineStyle {
                                color: Some(rgb(theme::link_color()).into()),
                                thickness: px(1.0),
                                wavy: false,
                            }),
                            ..Default::default()
                        },
                    ));
                    i += close + 2 + end_rel + 1;
                    continue;
                }
            }
        }
        // bare URL
        if rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with("www.") {
            let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
            let url = &rest[..end];
            let start = out.len();
            out.push_str(url);
            links.push((start..out.len(), normalize_url(url)));
            styles.push((
                start..out.len(),
                gpui::HighlightStyle {
                    color: Some(rgb(theme::link_color()).into()),
                    underline: Some(gpui::UnderlineStyle {
                        color: Some(rgb(theme::link_color()).into()),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            ));
            i += end;
            continue;
        }
        // @mention (at a word boundary)
        if rest.starts_with('@')
            && (i == 0 || src[..i].ends_with(|c: char| c.is_whitespace() || c == '('))
        {
            let name_len = rest[1..]
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-'))
                .unwrap_or(rest.len() - 1);
            if name_len > 0 {
                let start = out.len();
                out.push_str(&rest[..1 + name_len]);
                styles.push((
                    start..out.len(),
                    gpui::HighlightStyle {
                        color: Some(rgb(theme::text_primary()).into()),
                        background_color: Some(rgb(theme::bg_active()).into()),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
                i += 1 + name_len;
                continue;
            }
        }
        // **bold**
        if rest.starts_with("**") {
            if let Some(end_rel) = rest[2..].find("**") {
                let inner = &rest[2..2 + end_rel];
                if !inner.is_empty() {
                    let start = out.len();
                    out.push_str(inner);
                    styles.push((
                        start..out.len(),
                        gpui::HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            ..Default::default()
                        },
                    ));
                    i += 2 + end_rel + 2;
                    continue;
                }
            }
        }
        // `code`
        if rest.starts_with('`') && !rest.starts_with("``") {
            if let Some(end_rel) = rest[1..].find('`') {
                let inner = &rest[1..1 + end_rel];
                let start = out.len();
                out.push_str(inner);
                styles.push((
                    start..out.len(),
                    gpui::HighlightStyle {
                        color: Some(rgb(0xE8B4B8).into()),
                        background_color: Some(rgb(theme::bg_rail()).into()),
                        ..Default::default()
                    },
                ));
                i += 1 + end_rel + 1;
                continue;
            }
        }
        // *italic*
        if rest.starts_with('*') && !rest.starts_with("**") {
            if let Some(end_rel) = rest[1..].find('*') {
                let inner = &rest[1..1 + end_rel];
                if !inner.is_empty() && !inner.contains('\n') {
                    let start = out.len();
                    out.push_str(inner);
                    styles.push((
                        start..out.len(),
                        gpui::HighlightStyle {
                            font_style: Some(gpui::FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                    i += 1 + end_rel + 1;
                    continue;
                }
            }
        }
        let ch_len = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&rest[..ch_len]);
        i += ch_len;
    }
    (out, styles, links)
}

fn normalize_url(url: &str) -> String {
    if url.starts_with("www.") {
        format!("https://{url}")
    } else {
        url.to_string()
    }
}

fn parse_markdown(content: &str) -> Vec<MdSeg> {
    let mut segs = Vec::new();
    let mut parts = content.split("```");
    let mut is_code = false;
    for part in parts.by_ref() {
        if is_code {
            // Strip an optional language tag on the first line.
            let body = match part.find('\n') {
                Some(nl) if nl <= 20 && !part[..nl].contains(' ') => &part[nl + 1..],
                _ => part,
            };
            segs.push(MdSeg::Code(body.trim_end_matches('\n').to_string()));
        } else if !part.is_empty() {
            let (text, styles, links) = md_inline(part);
            segs.push(MdSeg::Text(text, styles, links));
        }
        is_code = !is_code;
    }
    if segs.is_empty() {
        segs.push(MdSeg::Text(String::new(), Vec::new(), Vec::new()));
    }
    segs
}

fn b64_decode(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut i = 0;
    while i + 4 <= bytes.len() {
        let chunk = &bytes[i..i + 4];
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        let mut v = [0u8; 4];
        for j in 0..4 {
            v[j] = if chunk[j] == b'=' { 0 } else { val(chunk[j])? };
        }
        let n = ((v[0] as u32) << 18) | ((v[1] as u32) << 12) | ((v[2] as u32) << 6) | (v[3] as u32);
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
        i += 4;
    }
    Some(out)
}

fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Build the WebCodecs codec string (`avc1.PPCCLL`) from the first SPS in
/// an Annex B access unit. GPUI's MF encoder emits High Profile level 5.2
/// (`640034`); mislabelling relay frames made Chrome's relay VideoDecoder
/// reject them (black video on relay fallback). Delta frames carry no
/// SPS — callers cache the last parsed value per streamer.
fn h264_codec_from_annexb(data: &[u8]) -> Option<String> {
    let mut i = 0usize;
    while i + 4 < data.len() {
        let (sc_len, nal_at) = if data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            (4usize, i + 4)
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            (3usize, i + 3)
        } else {
            i += 1;
            continue;
        };
        let _ = sc_len;
        if nal_at + 3 < data.len() && data[nal_at] & 0x1f == 7 {
            return Some(format!(
                "avc1.{:02x}{:02x}{:02x}",
                data[nal_at + 1],
                data[nal_at + 2],
                data[nal_at + 3]
            ));
        }
        i = nal_at + 1;
    }
    None
}

fn presence_color(presence: &str) -> u32 {
    match presence {
        "online" => theme::green(),
        "idle" => theme::amber(),
        "dnd" => theme::red(),
        _ => theme::text_faint(),
    }
}

fn presence_label(presence: &str) -> &'static str {
    match presence {
        "online" => "Online",
        "idle" => "Idle",
        "dnd" => "Do Not Disturb",
        _ => "Offline",
    }
}

/// Minutes to add to UTC to get local time (best-effort, incl. DST).
fn local_offset_minutes() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let result = unsafe { GetTimeZoneInformation(&mut tzi) };
    if result == u32::MAX {
        return 0;
    }
    let bias = tzi.Bias as i64;
    // TIME_ZONE_ID_DAYLIGHT == 2
    if result == 2 {
        -(bias + tzi.DaylightBias as i64)
    } else {
        -bias
    }
}

fn fmt_time(ms: i64) -> String {
    let local_secs = ms / 1000 + local_offset_minutes() * 60;
    let day_secs = local_secs.rem_euclid(86_400);
    format!("{:02}:{:02}", (day_secs / 3600) % 24, (day_secs / 60) % 60)
}

/// YYYY-MM-DD for a millisecond epoch timestamp (UTC).
fn fmt_date(ms: i64) -> String {
    let days = ((ms + local_offset_minutes() * 60_000) / 86_400_000).max(0);
    // Civil-from-days algorithm (Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

impl RootView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let connect = cx.new(|cx| ConnectView::new(cx));
        let subscription = cx.subscribe(
            &connect,
            |this, _emitter, event: &LoginSuccess, cx| {
                this.token = Some(event.token.clone());
                this.base_url =
                    crate::services::api::normalize_server_url(&event.server_url);
                this.local_settings.server_url = this.base_url.clone();
                this.persist_local_settings();
                this.user = Some(event.user.clone());
                this.screen = Screen::Workspace;
                this.start_ws(cx);
                this.load_servers(cx);
                this.load_social(cx);
            },
        );
        let composer = cx.new(|cx| {
            TextField::new(cx, "composer", "", "Message…", false)
        });
        let composer_subscription = cx.subscribe(
            &composer,
            |this, _emitter, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::EnterPressed => this.send_message(cx),
                TextFieldEvent::Changed => {
                    this.maybe_typing(cx);
                    this.update_mention_suggestions(cx);
                }
            },
        );
        let friend_input = cx.new(|cx| {
            TextField::new(cx, "friend-username", "", "Username or display name…", false)
        });
        let friend_subscription = cx.subscribe(
            &friend_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.send_friend_request_from_input(cx);
                }
            },
        );
        let friend_search_input = cx.new(|cx| {
            TextField::new(cx, "friend-search", "", "Search", false)
        });
        let friend_search_subscription = cx.subscribe(
            &friend_search_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::Changed) {
                    cx.notify();
                }
            },
        );
        let server_name_input = cx.new(|cx| {
            TextField::new(cx, "server-name", "", "Server name", false)
        });
        let server_name_subscription = cx.subscribe(
            &server_name_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_create_server(cx);
                }
            },
        );
        let server_settings_name =
            cx.new(|cx| TextField::new(cx, "server-settings-name", "", "Server name", false));
        let server_settings_subscription = cx.subscribe(
            &server_settings_name,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_server_settings(cx);
                }
            },
        );
        let invite_input =
            cx.new(|cx| TextField::new(cx, "invite-code", "", "Invite code", false));
        let invite_subscription = cx.subscribe(
            &invite_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_join_server(cx);
                }
            },
        );
        let channel_name_input =
            cx.new(|cx| TextField::new(cx, "channel-name", "", "Channel name", false));
        let channel_name_subscription = cx.subscribe(
            &channel_name_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_create_channel(cx);
                }
            },
        );
        let settings_name_input =
            cx.new(|cx| TextField::new(cx, "settings-name", "", "Display name", false));
        let settings_status_input =
            cx.new(|cx| TextField::new(cx, "settings-status", "", "Status text", false));
        let settings_banner_input =
            cx.new(|cx| TextField::new(cx, "settings-banner", "", "Banner URL (leave empty to clear)", false));
        let settings_avatar_input =
            cx.new(|cx| TextField::new(cx, "settings-avatar", "", "Avatar URL (leave empty for initial)", false));
        let settings_turn_url_input =
            cx.new(|cx| TextField::new(cx, "settings-turn-url", "", "turn:your-turn-server.com:3478", false));
        let settings_turn_user_input =
            cx.new(|cx| TextField::new(cx, "settings-turn-user", "", "TURN username", false));
        let settings_turn_cred_input =
            cx.new(|cx| TextField::new(cx, "settings-turn-cred", "", "TURN password / credential", true));
        let settings_custom_stun_input =
            cx.new(|cx| TextField::new(cx, "settings-custom-stun", "", "stun:stun.example.com:3478", false));
        let slowmode_input =
            cx.new(|cx| TextField::new(cx, "slowmode", "", "Slowmode seconds (0 = off)", false));
        let channel_topic_input =
            cx.new(|cx| TextField::new(cx, "channel-topic", "", "Channel topic (optional)", false));
        let role_name_input =
            cx.new(|cx| TextField::new(cx, "role-name", "", "Role name", false));
        let category_name_input =
            cx.new(|cx| TextField::new(cx, "category-name", "", "Category name", false));
        let category_subscription = cx.subscribe(
            &category_name_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_create_category(cx);
                }
            },
        );
        let search_input =
            cx.new(|cx| TextField::new(cx, "search-query", "", "Search messages…", false));
        let search_subscription = cx.subscribe(
            &search_input,
            |this, _emitter, event: &TextFieldEvent, cx| {
                if matches!(event, TextFieldEvent::EnterPressed) {
                    this.submit_search(cx);
                }
            },
        );
        let quick_input =
            cx.new(|cx| TextField::new(cx, "quick-switch", "", "Where you want me to take you?", false));
        let quick_subscription = cx.subscribe(
            &quick_input,
            |this, _emitter, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::EnterPressed => this.activate_first_quick_entry(cx),
                TextFieldEvent::Changed => {
                    this.quick_selected = 0;
                    cx.notify();
                }
            },
        );
        let local_settings = load_settings();
        theme::set_theme(&local_settings.theme);
        let mut view = Self {
            connect,
            screen: Screen::Connect,
            _subscription: subscription,
            token: None,
            base_url: "http://127.0.0.1:3001".into(),
            user: None,
            servers: Vec::new(),
            active_server: None,
            active_channel: None,
            messages: Vec::new(),
            status: SharedString::default(),
            scroll: ScrollHandle::new(),
            ws_commands: None,
            voice_tx: None,
            voice_channel_id: None,
            pending_voice_channel: None,
            voice_participants: Vec::new(),
            voice_muted: false,
            voice_deafened: false,
            composer,
            _composer_subscription: composer_subscription,
            typing: Vec::new(),
            last_typing_sent_ms: 0,
            show_friends: false,
            active_dm: None,
            friends: Vec::new(),
            dm_threads: Vec::new(),
            dm_create_open: false,
            blocked_users: Vec::new(),
            friend_input,
            _friend_subscription: friend_subscription,
            friend_search_input,
            _friend_search_subscription: friend_search_subscription,
            friend_add_result: None,
            modal: Modal::None,
            server_name_input,
            _server_name_subscription: server_name_subscription,
            server_settings_name,
            _server_settings_subscription: server_settings_subscription,
            server_settings_color: "#5865F2".to_string(),
            server_delete_armed: false,
            server_settings_tab: "overview",
            server_menu: None,
            invite_input,
            _invite_subscription: invite_subscription,
            channel_name_input,
            _channel_name_subscription: channel_name_subscription,
            settings_name_input,
            settings_status_input,
            settings_banner_input,
            settings_avatar_input,
            settings_turn_url_input,
            settings_turn_user_input,
            settings_turn_cred_input,
            settings_custom_stun_input,
            settings_presence: "online".to_string(),
            settings_avatar_color: "#5865F2".to_string(),
            local_settings: local_settings.clone(),
            settings_tab: "profile".to_string(),
            audio_inputs: Vec::new(),
            audio_outputs: Vec::new(),
            ptt_capturing: false,
            server_urls: Vec::new(),
            copied_url: None,
            replying_to: None,
            local_speaking: false,
            search_input,
            _search_subscription: search_subscription,
            quick_input,
            quick_selected: 0,
            _quick_subscription: quick_subscription,
            search_results: Vec::new(),
            search_selected: 0,
            notifications_enabled: local_settings.notifications_enabled,
            members_online_only: false,
            show_members: true,
            show_dm_profile: true,
            window_title_cache: String::new(),
            #[cfg(windows)]
            caption_color: None,
            confirm_delete_message: None,
            confirm_delete_channel: None,
            watching_user: None,
            watching_name: String::new(),
            watched_users: Vec::new(),
            screen_images: HashMap::new(),
            camera_images: HashMap::new(),
            self_preview_image: None,
            peer_transports: HashMap::new(),
            arena_open: false,
            hud_visible: false,
            stream_frame_stamps: HashMap::new(),
            stream_bitrate_acc: HashMap::new(),
            stream_bitrates: HashMap::new(),
            peer_rtts: HashMap::new(),
            ws_reconnecting: false,
            ws_reconnect_attempt: 0,
            ws_voice_channel_restore: None,
            loading_older: false,
            servers_loaded: false,
            has_more_history: false,
            server_ice: Vec::new(),
            server_ice_checked: false,
            mention_suggestions: Vec::new(),
            mention_range: None,
            mention_selected: 0,
            mention_last_query: String::new(),
            mention_counts: HashMap::new(),
            input_devices_open: false,
            vad_dragging: false,
            output_devices_open: false,
            pins_list: Vec::new(),
            pending_jump: None,
            composer_drafts: load_drafts(),
            highlight_message: None,
            channel_participants: HashMap::new(),
            emoji_open: false,
            create_icon_color: "#5865F2".to_string(),
            slowmode_input,
            channel_topic_input,
            create_category_id: None,
            collapsed_categories: HashSet::new(),
            editing_role_id: None,
            editing_channel: None,
            create_is_stage: false,
            create_locked: false,
            role_name_input,
            category_name_input,
            _category_subscription: category_subscription,
            role_color: "#5865F2".to_string(),
            role_perms: 0,
            screen_image: None,
            new_channel_kind: "text".to_string(),
            user_volumes: load_volumes(),
            notifications: Vec::new(),
            window_is_active: true,
            sharing_screen: false,
            sharing_camera: false,
            recording: false,
            camera_devices: Vec::new(),
            golive_windows: Vec::new(),
            golive_monitors: Vec::new(),
            golive_thumbnails: HashMap::new(),
            golive_source: None,
            golive_system_audio: true,
            encoder_probe_running: false,
            unread_counts: HashMap::new(),
            last_read_ids: HashMap::new(),
            voice_counts: HashMap::new(),
            editing_message: None,
            profile_user: None,
            channel_menu: None,
            context_menu: None,
            message_menu: None,
            context_menu_servers: false,
            friends_tab: "online".to_string(),
            profile_invite_open: false,
            pending_attachments: Vec::new(),
            lightbox_url: None,
            lightbox_name: String::new(),
            incoming_call: None,
            outgoing_call: None,
            active_call_id: None,
            reaction_picker_for: None,
            last_frame_notify_ms: 0,
            drag_over_channel: None,
            file_drag_over: false,
            relay_requested: HashSet::new(),
            relay_codec_by_user: HashMap::new(),
            watch_started_ms: HashMap::new(),
            relay_rx_counts: HashMap::new(),
            editing_category_id: None,
            confirm_friend_action: None,
            last_send_ms: HashMap::new(),
            ring_gen: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        };
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.slowmode_remaining_ms() > 0 {
                        cx.notify();
                    }
                    // Relay fallback: watched stream with no fresh frames
                    // after 6s and no P2P connection -> request relay.
                    let now = now_ms();
                    let mut to_request: Vec<(String, String)> = Vec::new();
                    for uid in view.watched_users.clone() {
                        if view.relay_requested.contains(&uid) {
                            continue;
                        }
                        if view
                            .peer_transports
                            .get(&format!("screen:{uid}"))
                            .map(|s| s.as_str())
                            == Some("p2p")
                        {
                            continue;
                        }
                        let last = view
                            .stream_frame_stamps
                            .get(&uid)
                            .and_then(|stamps| stamps.back().copied());
                        let started = view.watch_started_ms.get(&uid).copied();
                        let stale = match last {
                            Some(t) => now - t > 6_000,
                            None => started.map(|t| now - t > 6_000).unwrap_or(false),
                        };
                        if stale {
                            if let Some(cid) = view.voice_channel_id.clone() {
                                to_request.push((uid, cid));
                            }
                        }
                    }
                    for (uid, cid) in to_request {
                        view.relay_requested.insert(uid.clone());
                        view.send_ws(
                            "relay:screen-request",
                            json!({ "streamerUserId": uid, "channelId": cid, "active": true }),
                            None,
                        );
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        view.restore_session(cx);
        view
    }

    fn slowmode_remaining_ms(&self) -> i64 {
        let Some(cid) = &self.active_channel else {
            return 0;
        };
        let slow = self
            .servers
            .iter()
            .flat_map(|srv| srv.channels.iter())
            .find(|c| &c.id == cid)
            .map(|c| c.slowmode_seconds)
            .unwrap_or(0);
        if slow <= 0 {
            return 0;
        }
        match self.last_send_ms.get(cid) {
            Some(ts) => (slow * 1000 - (now_ms() - ts)).max(0),
            None => 0,
        }
    }

    fn start_ws(&mut self, cx: &mut Context<Self>) {
        let (Some(token), base_url) = (self.token.clone(), self.base_url.clone()) else {
            return;
        };
        let (events_tx, events_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
        self.ws_commands = Some(connect_ws(&base_url, &token, events_tx));
        cx.spawn(async move |this, cx| {
            let mut rx = events_rx;
            while let Some(frame) = rx.recv().await {
                let _ = this.update(cx, |view, cx| view.handle_ws_frame(frame, cx));
            }
        })
        .detach();
    }

    fn send_ws(&mut self, event: &str, payload: Value, ack_id: Option<String>) {
        if let Some(tx) = &self.ws_commands {
            let _ = tx.send(WsCommand::Send {
                event: event.to_string(),
                payload,
                ack_id,
            });
        }
    }

    fn pick_attachments(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose files to attach".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                _ => return,
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update(cx, |view, cx| view.upload_paths(paths, cx));
        })
        .detach();
    }

    fn upload_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let base = self.base_url.clone();
        cx.spawn(async move |this, cx| {
            let client = ApiClient::new(base, Some(token));
            let rx2 = run_blocking(move || {
                let mut uploaded = Vec::new();
                let mut errs: Vec<String> = Vec::new();
                for p in &paths {
                    match client.upload_file(p) {
                        Ok(a) => uploaded.push(a),
                        Err(e) => errs.push(e),
                    }
                }
                Ok::<_, String>((uploaded, errs))
            });
            let result = rx2
                .await
                .unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((uploaded, errs)) => {
                        view.pending_attachments.extend(uploaded);
                        if let Some(e) = errs.into_iter().next() {
                            view.status = SharedString::from(e);
                        }
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn update_mention_suggestions(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().to_string();
        let cursor = self.composer.read(cx).cursor().min(text.len());
        // Scan backwards over the current @token.
        let bytes = text.as_bytes();
        let mut start = cursor;
        while start > 0 {
            let c = bytes[start - 1] as char;
            if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-' {
                start -= 1;
            } else {
                break;
            }
        }
        let at_ok = start > 0
            && bytes[start - 1] == b'@'
            && (start - 1 == 0
                || (bytes[start - 2] as char).is_whitespace()
                || bytes[start - 2] == b'(');
        if !at_ok {
            self.mention_suggestions.clear();
            self.mention_range = None;
            return;
        }
        let query = text[start..cursor].to_lowercase();
        let at_pos = start - 1;
        let mut out: Vec<(String, String)> = Vec::new();
        if self.active_dm.is_none() && "everyone".starts_with(&query) {
            out.push(("everyone".to_string(), "@everyone".to_string()));
        }
        let my_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        if let Some(server) = self
            .active_server
            .and_then(|i| self.servers.get(i))
        {
            for m in &server.members {
                if m.id == my_id {
                    continue;
                }
                if query.is_empty()
                    || m.username.to_lowercase().contains(&query)
                    || m.display_name.to_lowercase().contains(&query)
                {
                    out.push((
                        m.display_name.clone(),
                        format!("@{}", m.username),
                    ));
                }
                if out.len() >= 8 {
                    break;
                }
            }
        }
        out.truncate(8);
        if query != self.mention_last_query {
            self.mention_last_query = query.clone();
            self.mention_selected = 0;
        }
        if self.mention_selected >= out.len() {
            self.mention_selected = 0;
        }
        self.mention_suggestions = out;
        self.mention_range = Some(at_pos..cursor);
        cx.notify();
    }

    fn apply_mention(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((_, insert)) = self.mention_suggestions.get(ix).cloned() else {
            return;
        };
        let Some(range) = self.mention_range.clone() else {
            return;
        };
        self.mention_suggestions.clear();
        self.mention_range = None;
        let replacement = format!("{insert} ");
        self.composer
            .update(cx, |field, cx| field.replace_range(cx, range, &replacement));
        cx.notify();
    }

    fn send_message(&mut self, cx: &mut Context<Self>) {
        if !self.mention_suggestions.is_empty() {
            let ix = self
                .mention_selected
                .min(self.mention_suggestions.len() - 1);
            self.apply_mention(ix, cx);
            return;
        }
        let Some(channel_id) = self.active_channel.clone() else {
            return;
        };
        let text = self.composer.read(cx).text().trim().to_string();
        if text.is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        if self.editing_message.is_none() {
            let remaining = self.slowmode_remaining_ms();
            if remaining > 0 {
                let secs = (remaining + 999) / 1000;
                self.status = format!("Slowmode — wait {secs}s between messages").into();
                cx.notify();
                return;
            }
        }
        self.composer.update(cx, |field, cx| field.clear(cx));
        if let Some(message_id) = self.editing_message.take() {
            self.pending_attachments.clear();
            self.send_ws(
                "message:edit",
                json!({ "messageId": message_id, "content": text }),
                None,
            );
            cx.notify();
            return;
        }
        self.last_send_ms.insert(channel_id.clone(), now_ms());
        let ack_id = format!("msg-{}", now_ms());
        let mut payload = json!({ "channelId": channel_id, "content": text });
        if !self.pending_attachments.is_empty() {
            payload["attachments"] = json!(
                self.pending_attachments
                    .iter()
                    .map(|a| json!({
                        "id": a.id,
                        "filename": a.filename,
                        "mimeType": a.mime_type,
                        "size": a.size,
                        "url": a.url,
                    }))
                    .collect::<Vec<_>>()
            );
            self.pending_attachments.clear();
        }
        if let Some((reply_id, _, _)) = self.replying_to.take() {
            payload["replyToId"] = json!(reply_id);
        }
        self.send_ws("message:send", payload, Some(ack_id));
    }

    fn start_edit_message(&mut self, message_id: String, content: String, cx: &mut Context<Self>) {
        self.editing_message = Some(message_id);
        self.composer
            .update(cx, |field, cx| field.set_text(cx, &content));
        cx.notify();
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.editing_message = None;
        self.composer.update(cx, |field, cx| field.clear(cx));
        cx.notify();
    }

    fn start_reply(
        &mut self,
        message_id: String,
        author_name: String,
        snippet: String,
        cx: &mut Context<Self>,
    ) {
        self.replying_to = Some((message_id, author_name, snippet));
        self.editing_message = None;
        cx.notify();
    }

    fn cancel_reply(&mut self, cx: &mut Context<Self>) {
        self.replying_to = None;
        cx.notify();
    }

    fn current_text_channel_id(&self) -> Option<String> {
        if self.show_friends {
            self.active_dm.as_ref().map(|(c, _, _)| c.clone())
        } else {
            self.active_channel.clone()
        }
    }

    /// Stash the composer text under the channel it belongs to (called
    /// just before switching text targets; edits are never drafted).
    fn stash_draft(&mut self, cx: &mut Context<Self>) {
        if self.editing_message.is_some() {
            return;
        }
        let Some(cid) = self.current_text_channel_id() else {
            return;
        };
        let text = self.composer.read(cx).text().to_string();
        if text.trim().is_empty() {
            self.composer_drafts.remove(&cid);
        } else {
            self.composer_drafts.insert(cid, text);
        }
        save_drafts(&self.composer_drafts);
    }

    fn reset_composer(&mut self, placeholder: &str, cx: &mut Context<Self>) {
        self.composer =
            cx.new(|cx| TextField::new(cx, "composer", "", placeholder, false));
        self._composer_subscription = cx.subscribe(
            &self.composer,
            |this, _emitter, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::EnterPressed => this.send_message(cx),
                TextFieldEvent::Changed => {
                    this.maybe_typing(cx);
                    this.update_mention_suggestions(cx);
                }
            },
        );
        self.replying_to = None;
        self.editing_message = None;
        if let Some(cid) = self.current_text_channel_id() {
            if let Some(draft) = self.composer_drafts.remove(&cid) {
                self.composer.update(cx, |field, cx| field.set_text(cx, &draft));
                save_drafts(&self.composer_drafts);
            }
        }
    }

    fn open_create_category(&mut self, cx: &mut Context<Self>) {
        self.editing_category_id = None;
        self.category_name_input.update(cx, |field, cx| field.clear(cx));
        self.modal = Modal::CreateCategory;
        cx.notify();
    }

    fn submit_create_category(&mut self, cx: &mut Context<Self>) {
        let name = self.category_name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.status = "Category name is required".into();
            cx.notify();
            return;
        }
        let Some(server_id) = self.active_server_id() else {
            return;
        };
        if let Some(category_id) = self.editing_category_id.clone() {
            self.mutation_task(
                cx,
                move |client| client.rename_category(&server_id, &category_id, &name),
                |view, cx| {
                    view.editing_category_id = None;
                    view.modal = Modal::None;
                    view.status = "Category renamed".into();
                    view.load_servers(cx);
                },
            );
            return;
        }
        self.mutation_task(
            cx,
            move |client| client.create_category(&server_id, &name),
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Category created".into();
                view.load_servers(cx);
            },
        );
    }

    fn toggle_channel_lock(&mut self, channel_id: String, locked: bool, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.update_channel_lock(&channel_id, locked));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => view.load_servers(cx),
                    Err(e) => view.status = SharedString::from(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        self.confirm_delete_channel = Some(channel_id);
        self.modal = Modal::ConfirmDelete;
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(channel_id) = self.confirm_delete_channel.take() {
            self.modal = Modal::None;
            self.run_social_action(cx, move |client| {
                client.delete_channel(&channel_id)
            });
            self.status = "Channel deleted".into();
            self.load_servers(cx);
            return;
        }
        if let Some(message_id) = self.confirm_delete_message.take() {
            self.modal = Modal::None;
            self.delete_message(message_id, cx);
        }
    }

    fn start_delete_message_confirm(&mut self, message_id: String, cx: &mut Context<Self>) {
        self.confirm_delete_message = Some(message_id);
        self.modal = Modal::ConfirmDelete;
        cx.notify();
    }

    fn regenerate_invite(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.active_server_id() else {
            return;
        };
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.regenerate_invite(&server_id));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(_) => {
                        view.status = "Invite code regenerated".into();
                        view.load_servers(cx);
                    }
                    Err(e) => view.status = SharedString::from(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_message(&mut self, message_id: String, cx: &mut Context<Self>) {
        self.send_ws("message:delete", json!({ "messageId": message_id }), None);
        cx.notify();
    }

    fn react_message(
        &mut self,
        channel_id: String,
        message_id: String,
        emoji: String,
        cx: &mut Context<Self>,
    ) {
        self.send_ws(
            "message:react",
            json!({ "channelId": channel_id, "messageId": message_id, "emoji": emoji }),
            None,
        );
        cx.notify();
    }

    fn open_profile(&mut self, user: UserDto, cx: &mut Context<Self>) {
        self.profile_invite_open = false;
        self.profile_user = Some(user);
        self.modal = Modal::Profile;
        cx.notify();
    }

    fn maybe_typing(&mut self, _cx: &mut Context<Self>) {
        let Some(channel_id) = self.active_channel.clone() else {
            return;
        };
        let now = now_ms();
        if now - self.last_typing_sent_ms < 2000 {
            return;
        }
        self.last_typing_sent_ms = now;
        self.send_ws("typing:start", json!(channel_id), None);
    }

    fn handle_ws_frame(&mut self, frame: Value, cx: &mut Context<Self>) {
        if self.ws_reconnect_attempt > 0 {
            self.ws_reconnect_attempt = 0;
        }
        let event = frame.get("event").and_then(|v| v.as_str()).unwrap_or("");
        let payload = frame.get("payload").cloned().unwrap_or(Value::Null);
        match event {
            "message:new" => {
                if let Ok(message) = serde_json::from_value::<MessageDto>(payload) {
                    let is_active = self.active_channel.as_deref() == Some(message.channel_id.as_str());
                    let is_self = self
                        .user
                        .as_ref()
                        .map(|u| u.id == message.author.id)
                        .unwrap_or(false);
                    if !is_self && !is_active {
                        let lower = message.content.to_lowercase();
                        let mentions_me = self.user.as_ref().is_some_and(|u| {
                            lower.contains(&format!("@{}", u.username.to_lowercase()))
                                || lower.contains("@everyone")
                                || lower
                                    .contains(&format!("@{}", u.display_name.to_lowercase()))
                        });
                        let title = if mentions_me {
                            format!("{} mentioned you", message.author.display_name)
                        } else {
                            message.author.display_name.clone()
                        };
                        self.push_notification(cx, 
                            &title,
                            &message.content,
                            Some(message.channel_id.clone()),
                        );
                        *self
                            .unread_counts
                            .entry(message.channel_id.clone())
                            .or_insert(0) += 1;
                    }
                    {
                        let m2 = message.clone();
                        let rx = run_blocking(move || {
                            crate::services::store::upsert_message(&m2)
                        });
                        cx.spawn(async move |_, _| {
                            let _ = rx.await;
                        })
                        .detach();
                    }
                    if is_active && !self.messages.iter().any(|m| m.id == message.id) {
                        self.messages.push(message);
                        self.scroll.scroll_to_bottom();
                    }
                }
            }
            "message:mention" => {
                let channel_id = payload
                    .get("channelId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let content = payload
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let author_name = payload
                    .get("authorName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Someone")
                    .to_string();
                let is_active = self.active_channel.as_deref() == Some(channel_id.as_str());
                let covered_by_message_toast = self.user.as_ref().is_some_and(|u| {
                    content
                        .to_lowercase()
                        .contains(&format!("@{}", u.username.to_lowercase()))
                });
                if !is_active && !channel_id.is_empty() {
                    *self.mention_counts.entry(channel_id.clone()).or_insert(0) += 1;
                }
                if !is_active && !covered_by_message_toast && !channel_id.is_empty() {
                    self.push_notification(cx, 
                        &format!("{author_name} mentioned you"),
                        &content,
                        Some(channel_id),
                    );
                }
            }
            "message:pinned" => {
                if let Ok(pinned_msg) = serde_json::from_value::<MessageDto>(payload) {
                    for m in &mut self.messages {
                        if m.id == pinned_msg.id {
                            m.pinned = true;
                        }
                    }
                    if self.modal == Modal::Pins {
                        self.open_pins(cx);
                    }
                }
            }
            "message:unpinned" => {
                let message_id = payload
                    .get("messageId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                for m in &mut self.messages {
                    if m.id == message_id {
                        m.pinned = false;
                    }
                }
                self.pins_list.retain(|m| m.id != message_id);
            }
            "message:updated" => {
                if let Ok(updated) = serde_json::from_value::<MessageDto>(payload) {
                    for m in &mut self.messages {
                        if m.id == updated.id {
                            *m = updated.clone();
                        }
                    }
                }
            }
            "message:deleted" => {
                if let Some(message_id) = payload.get("messageId").and_then(|v| v.as_str()) {
                    self.messages.retain(|m| m.id != message_id);
                }
            }
            "typing:user" => {
                let channel_id = payload.get("channelId").and_then(|v| v.as_str()).unwrap_or("");
                if self.active_channel.as_deref() == Some(channel_id) {
                    if let (Some(user_id), Some(display_name)) = (
                        payload.get("userId").and_then(|v| v.as_str()),
                        payload.get("displayName").and_then(|v| v.as_str()),
                    ) {
                        self.typing.retain(|(id, _, _)| id != user_id);
                        self.typing.push((
                            user_id.to_string(),
                            display_name.to_string(),
                            now_ms() + 3000,
                        ));
                    }
                }
            }
            "user:updated" => {
                if let Ok(updated_user) = serde_json::from_value::<UserDto>(payload) {
                    if self.user.as_ref().map(|u| u.id == updated_user.id).unwrap_or(false) {
                        self.user = Some(updated_user.clone());
                    }
                    for server in &mut self.servers {
                        for member in &mut server.members {
                            if member.id == updated_user.id {
                                *member = updated_user.clone();
                            }
                        }
                    }
                }
            }
            "voice:user-joined" => {
                if let Ok(participant) =
                    serde_json::from_value::<VoiceParticipantDto>(payload.clone())
                {
                    let is_self = self
                        .user
                        .as_ref()
                        .map(|u| u.id == participant.user_id)
                        .unwrap_or(false);
                    let mut found = false;
                    for p in &mut self.voice_participants {
                        if p.user_id == participant.user_id {
                            *p = participant.clone();
                            found = true;
                        }
                    }
                    if !found {
                        self.voice_participants.push(participant.clone());
                    }
                    if !participant.channel_id.is_empty() {
                        let entry = self
                            .channel_participants
                            .entry(participant.channel_id.clone())
                            .or_default();
                        if let Some(existing) =
                            entry.iter_mut().find(|p| p.user_id == participant.user_id)
                        {
                            *existing = participant.clone();
                        } else {
                            entry.push(participant.clone());
                        }
                    }
                    if !is_self {
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::PeerJoined {
                                user_id: participant.user_id.clone(),
                            });
                        }
                    }
                }
            }
            "voice:user-left" => {
                if let Some(user_id) = payload.get("userId").and_then(|v| v.as_str()) {
                    self.voice_participants.retain(|p| p.user_id != user_id);
                    if let Some(cid) = payload.get("channelId").and_then(|v| v.as_str()) {
                        if let Some(list) = self.channel_participants.get_mut(cid) {
                            list.retain(|p| p.user_id != user_id);
                        }
                    }
                    if let Some(tx) = &self.voice_tx {
                        let _ = tx.send(VoiceCommand::PeerLeft {
                            user_id: user_id.to_string(),
                        });
                    }
                }
            }
            "voice:user-updated" => {
                if let Ok(updated) = serde_json::from_value::<VoiceParticipantDto>(payload.clone())
                {
                    for p in &mut self.voice_participants {
                        if p.user_id == updated.user_id {
                            *p = updated.clone();
                        }
                    }
                    if !updated.channel_id.is_empty() {
                        if let Some(list) =
                            self.channel_participants.get_mut(&updated.channel_id)
                        {
                            for p in list.iter_mut() {
                                if p.user_id == updated.user_id {
                                    *p = updated.clone();
                                }
                            }
                        }
                    }
                    self.sync_stage_mute();
                }
            }
            "voice:channel-state" => {
                let channel_id = payload.get("channelId").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(arr) = payload.get("participants").and_then(|v| v.as_array()) {
                    if !channel_id.is_empty() {
                        self.voice_counts.insert(channel_id.to_string(), arr.len());
                    }
                }
                let parsed = serde_json::from_value::<Vec<VoiceParticipantDto>>(
                    payload.get("participants").cloned().unwrap_or(Value::Null),
                )
                .ok();
                if let Some(participants) = &parsed {
                    if !channel_id.is_empty() {
                        self.channel_participants
                            .insert(channel_id.to_string(), participants.clone());
                    }
                }
                if self.voice_channel_id.as_deref() == Some(channel_id) {
                    if let Some(participants) = parsed {
                        self.voice_participants = participants;
                        self.sync_stage_mute();
                        let self_id = self
                            .user
                            .as_ref()
                            .map(|u| u.id.clone())
                            .unwrap_or_default();
                        let peer_ids: Vec<String> = self
                            .voice_participants
                            .iter()
                            .map(|p| p.user_id.clone())
                            .filter(|id| *id != self_id)
                            .collect();
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::SyncPeers { peer_ids });
                        }
                    }
                }
            }
            "relay:screen-request" => {
                let from = payload
                    .get("fromUserId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let active = payload
                    .get("active")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !from.is_empty() {
                    if let Some(tx) = &self.voice_tx {
                        let _ = tx.send(if active {
                            VoiceCommand::RelayWatcherJoined { user_id: from }
                        } else {
                            VoiceCommand::RelayWatcherLeft { user_id: from }
                        });
                    }
                }
            }
            "relay:screen-ack" => {
                let needs_keyframe = payload
                    .get("needsKeyframe")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if needs_keyframe {
                    if let Some(tx) = &self.voice_tx {
                        let _ = tx.send(VoiceCommand::ForceScreenKeyframe);
                    }
                }
            }
            "relay:screen-audio" => {
                let from = payload
                    .get("fromUserId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if !from.is_empty() && self.watched_users.iter().any(|u| u == &from) {
                    let p2p = self
                        .peer_transports
                        .get(&format!("screen:{from}"))
                        .map(|s| s.as_str())
                        == Some("p2p");
                    if !p2p {
                        let bytes = match payload.get("pcm") {
                            Some(Value::String(b64)) => b64_decode(b64),
                            Some(Value::Array(nums)) => Some(
                                nums.iter()
                                    .map(|n| n.as_u64().unwrap_or(0) as u8)
                                    .collect::<Vec<u8>>(),
                            ),
                            _ => None,
                        };
                        if let Some(bytes) = bytes {
                            let codec = payload
                                .get("codec")
                                .and_then(|v| v.as_str())
                                .unwrap_or("opus");
                            let sample_rate = payload
                                .get("sampleRate")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(48_000) as u32;
                            let channels = payload
                                .get("channels")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(2) as u16;
                            if let Some(tx) = &self.voice_tx {
                                let _ = tx.send(VoiceCommand::RelayScreenAudio {
                                    user_id: from.clone(),
                                    data: bytes,
                                    codec_opus: codec != "pcm",
                                    sample_rate,
                                    channels,
                                });
                            }
                        }
                    }
                }
            }
            "relay:screen-frame" => {
                let from = payload
                    .get("fromUserId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let relay_kind =
                    if payload.get("streamKind").and_then(|v| v.as_str()) == Some("camera") {
                        "camera"
                    } else {
                        "screen"
                    };
                if !from.is_empty() && self.watched_users.iter().any(|u| u == &from) {
                    let p2p = self
                        .peer_transports
                        .get(&format!("{relay_kind}:{from}"))
                        .map(|s| s.as_str())
                        == Some("p2p");
                    if !p2p {
                        let codec = payload
                            .get("codec")
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let is_h264 = codec.contains("avc")
                            || codec.to_ascii_lowercase().contains("h264")
                            || codec.contains("6400");
                        if is_h264 {
                            if let Some(b64) = payload.get("data").and_then(|v| v.as_str()) {
                                if let Some(bytes) = b64_decode(b64) {
                                    self.note_stream_bytes(&from, bytes.len() as u32);
                                    if let Some(tx) = &self.voice_tx {
                                        let _ = tx.send(VoiceCommand::RelayScreenFrame {
                                            user_id: from.clone(),
                                            kind: relay_kind.to_string(),
                                            data: bytes,
                                        });
                                    }
                                }
                            }
                        }
                        let count = {
                            let e = self.relay_rx_counts.entry(from.clone()).or_insert(0);
                            *e += 1;
                            *e
                        };
                        let kind = payload.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                        if count <= 4 || kind == "key" || count % 2 == 0 {
                            let cid = payload
                                .get("channelId")
                                .and_then(|v| v.as_str())
                                .map(|s| s.to_string())
                                .or_else(|| self.voice_channel_id.clone());
                            if let Some(cid) = cid {
                                self.send_ws(
                                    "relay:screen-ack",
                                    json!({
                                        "toUserId": from,
                                        "channelId": cid,
                                        "streamKind": relay_kind,
                                        "seq": payload.get("seq").cloned().unwrap_or(Value::Null),
                                        "timestamp": payload.get("timestamp").cloned().unwrap_or(Value::Null),
                                    }),
                                    None,
                                );
                            }
                        }
                    }
                }
            }
            "relay:voice" => {
                let from = payload
                    .get("fromUserId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let bytes: Vec<u8> = match payload.get("pcm") {
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter_map(|v| v.as_u64())
                        .map(|n| n as u8)
                        .collect(),
                    Some(Value::Object(o)) => o
                        .get("data")
                        .and_then(|d| d.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_u64())
                                .map(|n| n as u8)
                                .collect()
                        })
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                if !from.is_empty() && !bytes.is_empty() {
                    // Only relay audio sent for our current voice channel.
                    let channel_ok = payload
                        .get("channelId")
                        .and_then(|v| v.as_str())
                        .map(|cid| {
                            self.voice_channel_id.as_deref() == Some(cid)
                        })
                        .unwrap_or(true);
                    if channel_ok {
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::RelayAudio {
                                user_id: from,
                                data: bytes,
                                sample_rate: payload
                                    .get("sampleRate")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(48_000) as u32,
                                channels: payload
                                    .get("channels")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(1) as u16,
                            });
                        }
                    }
                }
            }
            "rtc:offer" | "rtc:answer" | "rtc:ice-candidate" => {
                if let Some(tx) = &self.voice_tx {
                    let _ = tx.send(VoiceCommand::Signal {
                        event: event.to_string(),
                        payload: payload.clone(),
                    });
                } else if event == "rtc:offer"
                    && payload.get("streamKind").and_then(|v| v.as_str()) == Some("voice")
                {
                    self.push_notification(cx, 
                        "Incoming call",
                        "Tap to open the conversation and answer",
                        payload
                            .get("channelId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                    );
                }
            }
            "voice:moved" => {
                if let Some(cid) = payload.get("channelId").and_then(|v| v.as_str()) {
                    let cid = cid.to_string();
                    self.join_voice(cid, cx);
                }
            }
            "friend:updated" => {
                self.load_social(cx);
                self.push_notification(cx, 
                    "Friends",
                    "Your friends list changed",
                    Some("__friends__".to_string()),
                );
            }
            "stream:watcher-joined" => {
                if payload.get("streamerUserId").and_then(|v| v.as_str())
                    == self.user.as_ref().map(|u| u.id.as_str())
                {
                    if let Some(watcher) = payload.get("watcherUserId").and_then(|v| v.as_str()) {
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::ScreenWatcherJoined {
                                user_id: watcher.to_string(),
                            });
                        }
                    }
                }
            }
            "stream:watcher-left" => {
                if payload.get("streamerUserId").and_then(|v| v.as_str())
                    == self.user.as_ref().map(|u| u.id.as_str())
                {
                    if let Some(watcher) = payload.get("watcherUserId").and_then(|v| v.as_str()) {
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::ScreenWatcherLeft {
                                user_id: watcher.to_string(),
                            });
                        }
                    }
                }
            }
            "stream:started" => {
                let is_self = payload.get("userId").and_then(|v| v.as_str())
                    == self.user.as_ref().map(|u| u.id.as_str());
                if !is_self {
                    // A (re)started stream gets a fresh relay-request slot.
                    if let Some(uid) = payload.get("userId").and_then(|v| v.as_str()) {
                        self.relay_requested.remove(uid);
                    }
                    let streamer_name = payload
                        .get("userId")
                        .and_then(|v| v.as_str())
                        .and_then(|uid| {
                            self.voice_participants
                                .iter()
                                .find(|p| p.user_id == uid)
                                .map(|p| p.user.display_name.clone())
                                .or_else(|| {
                                    self.servers
                                        .iter()
                                        .flat_map(|s| s.members.iter())
                                        .find(|m| m.id == uid)
                                        .map(|m| m.display_name.clone())
                                })
                        })
                        .unwrap_or_else(|| "Someone".to_string());
                    self.push_notification(cx, 
                        &format!("{streamer_name} is live"),
                        "Started sharing their screen — click to join",
                        payload
                            .get("channelId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                    );
                }
            }
            "stream:stopped" => {
                let stopped_user = payload
                    .get("userId")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(uid) = &stopped_user {
                    let was_watched = self.watched_users.iter().any(|u| u == uid);
                    if was_watched {
                        self.screen_images.remove(uid);
                        self.stream_frame_stamps.remove(uid);
                        self.stream_bitrate_acc.remove(uid);
                        self.stream_bitrates.remove(uid);
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::CloseScreenPeer {
                                user_id: uid.clone(),
                            });
                        }
                        self.stop_watching_user(uid, cx);
                    }
                }
                let is_self = payload.get("userId").and_then(|v| v.as_str())
                    == self.user.as_ref().map(|u| u.id.as_str());
                if is_self && self.sharing_screen {
                    self.sharing_screen = false;
                    if let Some(tx) = &self.voice_tx {
                        let _ = tx.send(VoiceCommand::StopScreenShare);
                    }
                    self.push_notification(cx, "Screen share", "Your screen share ended", None);
                }
            }
            "server:deleted" => {
                let deleted_id = payload
                    .get("serverId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if !deleted_id.is_empty() {
                    // Leave voice if we were in one of its channels.
                    let in_deleted = self.voice_channel_id.as_ref().is_some_and(|vcid| {
                        self.servers
                            .iter()
                            .find(|s| s.server.id == deleted_id)
                            .map(|s| s.channels.iter().any(|c| &c.id == vcid))
                            .unwrap_or(false)
                    });
                    if in_deleted {
                        self.leave_voice(cx);
                    }
                    if self
                        .active_server
                        .and_then(|i| self.servers.get(i))
                        .map(|s| s.server.id == deleted_id)
                        .unwrap_or(false)
                    {
                        self.active_server = None;
                        self.active_channel = None;
                        self.messages.clear();
                    }
                    self.load_servers(cx);
                }
            }
            "server:updated" => {
                self.load_servers(cx);
            }
            "call:incoming" => {
                if let Ok(call) = serde_json::from_value::<DirectCallDto>(payload.clone()) {
                    self.incoming_call = Some(call);
                    self.start_ring();
                    cx.notify();
                }
            }
            "call:accepted" => {
                if let Ok(call) = serde_json::from_value::<DirectCallDto>(payload.clone()) {
                    self.stop_ring();
                    self.incoming_call = None;
                    self.outgoing_call = None;
                    self.active_call_id = Some(call.call_id.clone());
                    let my_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                    let (other_id, other_name) = if call.caller.id == my_id {
                        let name = self
                            .friends
                            .iter()
                            .find(|f| f.user.id == call.callee_id)
                            .map(|f| f.user.display_name.clone())
                            .or_else(|| {
                                self.dm_threads
                                    .iter()
                                    .find(|t| t.peer.id == call.callee_id)
                                    .map(|t| t.peer.display_name.clone())
                            })
                            .unwrap_or_else(|| "Friend".to_string());
                        (call.callee_id.clone(), name)
                    } else {
                        (call.caller.id.clone(), call.caller.display_name.clone())
                    };
                    self.open_dm_channel(call.channel_id.clone(), other_id, other_name, cx);
                    self.join_voice(call.channel_id.clone(), cx);
                }
            }
            "call:declined" => {
                self.stop_ring();
                self.outgoing_call = None;
                self.push_notification(cx, "Call declined", "", None);
            }
            "call:ended" => {
                self.stop_ring();
                let call_channel = self
                    .incoming_call
                    .as_ref()
                    .map(|c| c.channel_id.clone())
                    .or_else(|| self.outgoing_call.as_ref().map(|c| c.channel_id.clone()))
                    .or_else(|| {
                        payload
                            .get("channelId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    });
                let was_active = self.active_call_id.is_some();
                self.incoming_call = None;
                self.outgoing_call = None;
                self.active_call_id = None;
                if was_active
                    && self.voice_channel_id.is_some()
                    && (call_channel.is_none()
                        || self.voice_channel_id == call_channel)
                {
                    self.leave_voice(cx);
                }
                if let Some(reason) = payload.get("reason").and_then(|v| v.as_str()) {
                    if reason == "timeout" {
                        self.status = "Call timed out".into();
                    }
                }
            }
            "__ack" => {
                let ack_id = frame.get("ackId").and_then(|v| v.as_str()).unwrap_or("");
                if ack_id == "voice-join" {
                    if payload.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                        match serde_json::from_value::<Vec<VoiceParticipantDto>>(
                            payload.get("participants").cloned().unwrap_or(Value::Null),
                        ) {
                            Ok(participants) => {
                                if let Some(channel_id) = self.pending_voice_channel.take() {
                                    self.status = SharedString::default();
                                    self.begin_voice(channel_id, participants, cx);
                                } else {
                                    self.status = "Voice join ack but no pending channel".into();
                                }
                            }
                            Err(e) => {
                                self.status = format!("Voice join parse failed: {e}").into();
                            }
                        }
                    } else if let Some(error) = payload.get("error").and_then(|v| v.as_str()) {
                        self.pending_voice_channel = None;
                        self.status = SharedString::from(error.to_string());
                    }
                } else if ack_id.starts_with("call-ring") {
                    if payload.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                        if let Ok(call) = serde_json::from_value::<DirectCallDto>(
                            payload.get("call").cloned().unwrap_or(Value::Null),
                        ) {
                            self.outgoing_call = Some(call);
                            self.start_ring();
                        }
                    } else if let Some(error) = payload.get("error").and_then(|v| v.as_str()) {
                        self.status = SharedString::from(error.to_string());
                    }
                } else if payload.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                    if let Some(error) = payload.get("error").and_then(|v| v.as_str()) {
                        self.status = SharedString::from(error.to_string());
                    }
                }
            }
            "__closed" => {
                if payload.get("reason").and_then(|v| v.as_str()) == Some("auth") {
                    // Stored token rejected: drop to login (logout clears
                    // credentials) instead of reconnect-looping forever.
                    self.logout(cx);
                } else if self.screen != Screen::Connect
                    && self.token.is_some()
                    && !self.ws_reconnecting
                {
                    // The server dropped our socket (restart/blip): it also
                    // removed us from voice server-side. Tear voice down
                    // locally, remember the channel, and reconnect with
                    // backoff, then resync servers/messages and rejoin.
                    if let Some(vcid) = self.voice_channel_id.take() {
                        self.ws_voice_channel_restore = Some(vcid);
                        if let Some(tx) = &self.voice_tx {
                            let _ = tx.send(VoiceCommand::Leave);
                        }
                        self.pending_voice_channel = None;
                        self.voice_participants.clear();
                        self.sharing_screen = false;
                        self.watching_user = None;
                        self.watched_users.clear();
                        self.screen_images.clear();
                        self.screen_image = None;
                        self.self_preview_image = None;
                        self.peer_transports.clear();
                        self.arena_open = false;
                        self.stream_frame_stamps.clear();
                        self.stream_bitrate_acc.clear();
                        self.stream_bitrates.clear();
                        self.peer_rtts.clear();
                        self.relay_requested.clear();
                        self.watch_started_ms.clear();
                    }
                    // Reconnect loop lives in services::ws (backoff +
                    // `__reconnected`); root only tears down + resyncs.
                    self.ws_reconnecting = true;
                    self.ws_reconnect_attempt = self.ws_reconnect_attempt.saturating_add(1);
                    self.status = "Connection lost — reconnecting…".into();
                }
            }
            "__reconnected" => {
                self.ws_reconnecting = false;
                self.ws_reconnect_attempt = 0;
                if self.token.is_some() && self.screen != Screen::Connect {
                    self.load_servers(cx);
                    if self.active_channel.is_some() {
                        self.load_messages(cx);
                    }
                    if let Some(vcid) = self.ws_voice_channel_restore.take() {
                        self.join_voice(vcid, cx);
                    }
                    self.status = "Reconnected".into();
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Restore a keychain-stored session for the last used server
    /// (persisted in settings.json `serverUrl`, normalised identically
    /// to the write side in connect.rs — the old hard-coded default URL
    /// silently broke restore for any non-default server).
    fn restore_session(&mut self, cx: &mut Context<Self>) {
        let server = crate::services::api::normalize_server_url(
            &self.local_settings.server_url,
        );
        cx.spawn(async move |this, cx| {
            let creds = cx
                .update(|cx| cx.read_credentials(&server))
                .await;
            let token = match creds {
                Ok(Some((_username, token_bytes))) => {
                    String::from_utf8_lossy(&token_bytes).to_string()
                }
                _ => return,
            };
            let client = ApiClient::new(server.clone(), Some(token.clone()));
            let rx = run_blocking(move || client.me());
            if let Ok(Ok(user)) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.token = Some(token.clone());
                    view.base_url = server.clone();
                    view.user = Some(user);
                    view.screen = Screen::Workspace;
                    view.start_ws(cx);
                    view.load_servers(cx);
                    view.load_social(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn join_voice(&mut self, channel_id: String, cx: &mut Context<Self>) {
        if self.voice_channel_id.as_deref() == Some(channel_id.as_str()) {
            return;
        }
        self.pending_voice_channel = Some(channel_id.clone());
        self.send_ws("voice:join", json!(channel_id), Some("voice-join".to_string()));
        cx.notify();
    }

    fn leave_voice(&mut self, cx: &mut Context<Self>) {
        self.send_ws("voice:leave", Value::Null, None);
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::Leave);
        }
        self.voice_channel_id = None;
        self.pending_voice_channel = None;
        self.voice_participants.clear();
        self.sharing_screen = false;
        self.watching_user = None;
        self.watched_users.clear();
        self.screen_images.clear();
        self.screen_image = None;
        self.self_preview_image = None;
        self.peer_transports.clear();
        self.arena_open = false;
        self.stream_frame_stamps.clear();
        self.stream_bitrate_acc.clear();
        self.stream_bitrates.clear();
        cx.notify();
    }

    fn begin_voice(
        &mut self,
        channel_id: String,
        participants: Vec<VoiceParticipantDto>,
        cx: &mut Context<Self>,
    ) {
        let (events_tx, events_rx) = tokio::sync::mpsc::unbounded_channel::<VoiceEvent>();
        let tx = connect_voice(events_tx);
        let self_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let peer_ids: Vec<String> = participants
            .iter()
            .map(|p| p.user_id.clone())
            .filter(|id| *id != self_id)
            .collect();
        let _ = tx.send(VoiceCommand::Join {
            channel_id: channel_id.clone(),
            self_id,
            peer_ids,
        });
        if self.voice_muted {
            let _ = tx.send(VoiceCommand::SetMuted(true));
        }
        if self.voice_deafened {
            let _ = tx.send(VoiceCommand::SetDeafened(true));
        }
        for (uid, vol) in self.user_volumes.clone() {
            let _ = tx.send(VoiceCommand::SetUserVolume(uid, vol));
        }
        self.voice_tx = Some(tx);
        self.apply_voice_settings();
        self.voice_channel_id = Some(channel_id);
        self.voice_participants = participants;
        self.sync_stage_mute();
        cx.spawn(async move |this, cx| {
            let mut rx = events_rx;
            while let Some(ev) = rx.recv().await {
                let _ = this.update(cx, |view, cx| view.handle_voice_event(ev, cx));
            }
        })
        .detach();
    }

    /// Accumulate encoded bytes per streamer; rolls a kbps estimate once
    /// per second into `stream_bitrates`.
    fn note_stream_bytes(&mut self, user_id: &str, n: u32) {
        if n == 0 {
            return;
        }
        let now = now_ms();
        let e = self
            .stream_bitrate_acc
            .entry(user_id.to_string())
            .or_insert((0, now));
        e.0 += n as u64;
        let elapsed = now - e.1;
        if elapsed >= 1_000 {
            let kbps = ((e.0 * 8) / elapsed.max(1) as u64) as u32;
            self.stream_bitrates.insert(user_id.to_string(), kbps);
            *e = (0, now);
        }
    }

    fn handle_voice_event(&mut self, event: VoiceEvent, cx: &mut Context<Self>) {
        match event {
            VoiceEvent::SignalOut { event, payload } => {
                self.send_ws(&event, payload, None);
            }
            VoiceEvent::LocalLevel(_) => {}
            VoiceEvent::LocalSpeaking(speaking) => {
                self.local_speaking = speaking;
                if self.voice_channel_id.is_some() {
                    self.send_ws(
                        "voice:state",
                        json!({
                            "muted": self.voice_muted,
                            "deafened": self.voice_deafened,
                            "speaking": speaking
                        }),
                        None,
                    );
                }
            }
            VoiceEvent::ScreenFrame {
                user_id,
                kind,
                image,
                bytes,
            } => {
                if kind == "camera" {
                    self.camera_images.insert(user_id.clone(), image);
                    let now = now_ms();
                    if now - self.last_frame_notify_ms < 33 {
                        return;
                    }
                    self.last_frame_notify_ms = now;
                } else if user_id == "__self__" {
                    self.self_preview_image = Some(image);
                } else {
                    self.note_stream_bytes(&user_id, bytes);
                    let now = now_ms();
                    let stamps = self.stream_frame_stamps.entry(user_id.clone()).or_default();
                    stamps.push_back(now);
                    while stamps.front().map(|t| now - *t > 1_000).unwrap_or(false) {
                        stamps.pop_front();
                    }
                    let is_focused = self.watching_user.as_deref() == Some(user_id.as_str());
                    self.screen_images.insert(user_id.clone(), image.clone());
                    if is_focused {
                        self.screen_image = Some(image);
                    }
                    // Coalesce redraws: a full workspace re-render per video
                    // frame starves the UI thread at high frame rates.
                    if now - self.last_frame_notify_ms < 33 {
                        return;
                    }
                    self.last_frame_notify_ms = now;
                }
            }
            VoiceEvent::PeerRtt { user_id, rtt_ms } => {
                let changed = self.peer_rtts.get(&user_id).copied() != Some(rtt_ms);
                self.peer_rtts.insert(user_id, rtt_ms);
                if changed && self.arena_open && self.hud_visible {
                    cx.notify();
                }
            }
            VoiceEvent::RelayScreenAudioOut {
                to_user_id,
                data,
                sample_rate,
                channels,
            } => {
                if let Some(cid) = self.voice_channel_id.clone() {
                    self.send_ws(
                        "relay:screen-audio",
                        json!({
                            "toUserId": to_user_id,
                            "channelId": cid,
                            "pcm": b64_encode(&data),
                            "sampleRate": sample_rate,
                            "channels": channels,
                            "codec": "opus",
                            "timestamp": now_ms()
                        }),
                        None,
                    );
                }
            }
            VoiceEvent::RelayFrameOut {
                to_user_id,
                stream_kind,
                kind,
                seq,
                width,
                height,
                data,
            } => {
                // Codec string must stay stable across key/delta frames
                // (the web receiver reconfigures its decoder on change);
                // delta AUs have no SPS, so reuse the last parsed one.
                let codec = match h264_codec_from_annexb(&data) {
                    Some(c) => {
                        self.relay_codec_by_user
                            .insert(to_user_id.clone(), c.clone());
                        c
                    }
                    None => self
                        .relay_codec_by_user
                        .get(&to_user_id)
                        .cloned()
                        .unwrap_or_else(|| "avc1.640034".to_string()),
                };
                if let Some(cid) = self.voice_channel_id.clone() {
                    self.send_ws(
                        "relay:screen-frame",
                        json!({
                            "toUserId": to_user_id,
                            "channelId": cid,
                            "streamKind": stream_kind,
                            "kind": kind,
                            "seq": seq,
                            "codec": codec,
                            "width": width,
                            "height": height,
                            "timestamp": now_ms() * 1000,
                            "data": b64_encode(&data),
                        }),
                        None,
                    );
                }
            }
            VoiceEvent::PeerTransport {
                user_id,
                stream_kind,
                transport,
            } => {
                let is_p2p_screen = transport == "p2p" && stream_kind == "screen";
                self.peer_transports
                    .insert(format!("{stream_kind}:{user_id}"), transport);
                if is_p2p_screen && self.relay_requested.remove(&user_id) {
                    if let Some(cid) = self.voice_channel_id.clone() {
                        self.send_ws(
                            "relay:screen-request",
                            json!({ "streamerUserId": user_id, "channelId": cid, "active": false }),
                            None,
                        );
                    }
                }
            }
            VoiceEvent::RemoteSpeaking { user_id, speaking } => {
                for p in &mut self.voice_participants {
                    if p.user_id == user_id {
                        p.speaking = speaking;
                    }
                }
            }
            VoiceEvent::Error(message) => {
                self.status = SharedString::from(message);
            }
            VoiceEvent::Left => {
                self.voice_channel_id = None;
                self.voice_participants.clear();
                self.voice_tx = None;
                self.watched_users.clear();
                self.watching_user = None;
                self.screen_images.clear();
                self.screen_image = None;
                self.self_preview_image = None;
                self.peer_transports.clear();
                self.arena_open = false;
                self.stream_frame_stamps.clear();
                self.stream_bitrate_acc.clear();
                self.stream_bitrates.clear();
            }
        }
        cx.notify();
    }

    fn sync_stage_mute(&mut self) {
        let is_audience = self
            .voice_participants
            .iter()
            .find(|p| self.user.as_ref().map(|u| u.id == p.user_id).unwrap_or(false))
            .and_then(|p| p.stage_role.as_deref())
            == Some("audience");
        if is_audience && !self.voice_muted {
            self.voice_muted = true;
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::SetMuted(true));
            }
        }
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let is_audience = self
            .voice_participants
            .iter()
            .find(|p| self.user.as_ref().map(|u| u.id == p.user_id).unwrap_or(false))
            .and_then(|p| p.stage_role.as_deref())
            == Some("audience");
        if is_audience {
            return;
        }
        self.voice_muted = !self.voice_muted;
        if !self.voice_muted {
            self.voice_deafened = false;
        }
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::SetMuted(self.voice_muted));
            let _ = tx.send(VoiceCommand::SetDeafened(self.voice_deafened));
        }
        self.send_ws(
            "voice:state",
            json!({
                "muted": self.voice_muted,
                "deafened": self.voice_deafened,
                "speaking": false
            }),
            None,
        );
        cx.notify();
    }

    fn toggle_deafen(&mut self, cx: &mut Context<Self>) {
        self.voice_deafened = !self.voice_deafened;
        if self.voice_deafened {
            self.voice_muted = true;
        }
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::SetMuted(self.voice_muted));
            let _ = tx.send(VoiceCommand::SetDeafened(self.voice_deafened));
        }
        self.send_ws(
            "voice:state",
            json!({
                "muted": self.voice_muted,
                "deafened": self.voice_deafened,
                "speaking": false
            }),
            None,
        );
        cx.notify();
    }

    fn load_social(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || {
            let friends = client.friends()?;
            let blocked = client.blocked_users()?;
            let threads = client.dm_threads()?;
            Ok::<_, String>((friends, blocked, threads))
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((friends, blocked, threads)) => {
                        view.friends = friends;
                        view.blocked_users = blocked;
                        view.dm_threads = threads;
                    }
                    Err(e) => {
                        view.status = format!("Could not load friends: {e}").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_social_action<F>(&mut self, cx: &mut Context<Self>, action: F)
    where
        F: FnOnce(ApiClient) -> Result<(), String> + Send + 'static,
    {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || action(client));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => view.load_social(cx),
                    Err(e) => {
                        view.status = SharedString::from(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn send_friend_request_from_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.friend_input.read(cx).text().to_string();
        let self_username = self
            .user
            .as_ref()
            .map(|u| u.username.clone())
            .unwrap_or_default();
        let known: Vec<(String, String)> = self
            .friends
            .iter()
            .map(|f| {
                (
                    crate::services::friend_validation::normalize_username(&f.user.username),
                    f.status.clone(),
                )
            })
            .collect();
        match crate::services::friend_validation::validate_friend_request(
            &raw,
            &self_username,
            &known,
        ) {
            Err(msg) => {
                self.friend_add_result = Some((msg, false));
                cx.notify();
            }
            Ok(username) => {
                self.friend_input.update(cx, |field, cx| field.clear(cx));
                self.friend_add_result = Some((
                    format!("Success! Your friend request to {username} was sent."),
                    true,
                ));
                self.run_social_action(cx, move |client| {
                    client.send_friend_request(&username)
                });
            }
        }
    }

    fn open_dm_with_peer(&mut self, peer_id: String, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.open_dm(&peer_id));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((channel, peer)) => {
                        let cid = channel.id.clone();
                        let pid = peer.id.clone();
                        let pname = peer.display_name.clone();
                        view.open_dm_channel(cid, pid, pname, cx);
                        view.load_social(cx);
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn open_dm_channel(
        &mut self,
        channel_id: String,
        peer_id: String,
        peer_name: String,
        cx: &mut Context<Self>,
    ) {
        self.stash_draft(cx);
        self.record_last_read(cx);
        let prev_channel = self.active_channel.clone();
        if let Some(prev) = prev_channel {
            if prev != channel_id {
                self.send_ws("channel:leave", json!(prev), None);
            }
        }
        self.show_friends = true;
        self.active_channel = Some(channel_id.clone());
        let placeholder = format!("Message @{peer_name}");
        self.active_dm = Some((channel_id.clone(), peer_id, peer_name));
        self.unread_counts.remove(&channel_id);
        self.reset_composer(&placeholder, cx);
        self.messages.clear();
        self.typing.clear();
        self.pending_attachments.clear();
        self.send_ws("channel:join", json!(channel_id), None);
        self.load_messages(cx);
        cx.notify();
    }

    fn show_friends_view(&mut self, cx: &mut Context<Self>) {
        self.show_friends = true;
        self.friends_tab = "online".to_string();
        self.active_dm = None;
        self.scroll.set_offset(gpui::Point::new(px(0.0), px(0.0)));
        self.load_social(cx);
        cx.notify();
    }

    fn push_notification(
        &mut self,
        cx: &mut Context<Self>,
        title: &str,
        body: &str,
        channel_id: Option<String>,
    ) {
        if !self.notifications_enabled {
            return;
        }
        let now = now_ms();
        let is_message_toast = crate::services::notify::push_toast(
            &mut self.notifications,
            title,
            body,
            channel_id,
            now,
        );
        if is_message_toast && self.local_settings.sound_effects {
            crate::services::notify::beep_async();
        }
        if !self.window_is_active {
            crate::services::notify::show_os(cx, title, body, &format!("unicorn-{now}"));
        }
    }

    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        self.input_devices_open = false;
        self.output_devices_open = false;
        self.lightbox_url = None;
        cx.notify();
    }

    fn open_create_server(&mut self, cx: &mut Context<Self>) {
        self.server_name_input.update(cx, |field, cx| field.clear(cx));
        self.create_icon_color = "#5865F2".to_string();
        self.modal = Modal::CreateServer;
        cx.notify();
    }

    fn open_join_server(&mut self, cx: &mut Context<Self>) {
        self.invite_input.update(cx, |field, cx| field.clear(cx));
        self.modal = Modal::JoinServer;
        cx.notify();
    }

    fn open_create_channel(&mut self, cx: &mut Context<Self>) {
        self.editing_channel = None;
        self.create_is_stage = false;
        self.create_locked = false;
        self.channel_name_input.update(cx, |field, cx| field.clear(cx));
        self.channel_topic_input.update(cx, |field, cx| field.clear(cx));
        self.create_category_id = None;
        self.slowmode_input.update(cx, |field, cx| field.set_text(cx, "0"));
        self.new_channel_kind = "text".to_string();
        self.modal = Modal::CreateChannel;
        cx.notify();
    }

    fn open_rename_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let found = self
            .servers
            .iter()
            .flat_map(|s| s.channels.iter())
            .find(|c| c.id == channel_id)
            .cloned();
        let Some(channel) = found else {
            return;
        };
        self.editing_channel = Some(channel_id);
        self.new_channel_kind = channel.kind.clone();
        self.channel_name_input
            .update(cx, |field, cx| field.set_text(cx, &channel.name));
        self.channel_topic_input
            .update(cx, |field, cx| field.set_text(cx, &channel.topic));
        self.slowmode_input
            .update(cx, |field, cx| field.set_text(cx, &channel.slowmode_seconds.to_string()));
        self.create_category_id = channel.category_id.clone();
        self.create_is_stage = channel.is_stage;
        self.create_locked = channel.is_locked;
        self.modal = Modal::CreateChannel;
        cx.notify();
    }

    /// Run the H.264 encoder probe off-thread (Settings → Stream) and
    /// cache its one-line verdict in local settings.
    fn run_encoder_probe(&mut self, cx: &mut Context<Self>) {
        if self.encoder_probe_running {
            return;
        }
        self.encoder_probe_running = true;
        let rx = crate::services::api::run_blocking(|| {
            Ok::<String, String>(crate::services::encoder_probe::probe_summary())
        });
        cx.spawn(async move |this, cx| {
            let summary = rx.await.unwrap_or_else(|_| Err("probe cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                view.encoder_probe_running = false;
                match summary {
                    Ok(s) => {
                        view.local_settings.encoder_probe_summary = s;
                    }
                    Err(e) => {
                        view.local_settings.encoder_probe_summary = format!("probe failed: {e}");
                    }
                }
                view.persist_local_settings();
                cx.notify();
            });
        })
        .detach();
    }

    fn persist_local_settings(&mut self) {
        self.local_settings.notifications_enabled = self.notifications_enabled;
        save_settings(&self.local_settings);
    }

    /// Push the persisted local settings into the voice service (ICE list,
    /// VAD threshold, devices, stream defaults, PTT gate). No-op when not
    /// connected to voice; values also apply on the next join.
    fn apply_voice_settings(&self) {
        if let Some(tx) = &self.voice_tx {
            let mut ice = self.local_settings.ice_servers();
            for srv in &self.server_ice {
                ice.push(crate::services::voice::RTCIceServer {
                    urls: srv.urls.clone(),
                    username: srv.username.clone().unwrap_or_default(),
                    credential: srv.credential.clone().unwrap_or_default(),
                    ..Default::default()
                });
            }
            let _ = tx.send(VoiceCommand::SetIceServers(ice));
            let _ = tx.send(VoiceCommand::SetVadThreshold(self.local_settings.vad_rms()));
            let _ = tx.send(VoiceCommand::SetDevices {
                input: self.local_settings.input_device.clone(),
                output: self.local_settings.output_device.clone(),
                input_id: self.local_settings.input_device_id.clone(),
                output_id: self.local_settings.output_device_id.clone(),
            });
            let (w, h, source) = self.local_settings.stream_dims();
            let _ = tx.send(VoiceCommand::SetStreamSettings {
                width: w,
                height: h,
                fps: self.local_settings.stream_fps,
                bitrate_kbps: self.local_settings.stream_bitrate_kbps,
                source,
            });
            let _ = tx.send(VoiceCommand::SetPttBlocked(
                self.local_settings.ptt_enabled,
            ));
            let _ = tx.send(VoiceCommand::SetPttGlobalHook {
                enabled: self.local_settings.ptt_enabled,
                key: self.local_settings.ptt_key.clone(),
            });
            let _ = tx.send(VoiceCommand::SetCommsDevices(
                self.local_settings.echo_cancellation,
            ));
            let _ = tx.send(VoiceCommand::SetDenoiseEnabled(
                self.local_settings.noise_suppression,
            ));
            let _ = tx.send(VoiceCommand::SetAgcEnabled(self.local_settings.auto_gain));
            let _ = tx.send(VoiceCommand::SetEncoderPreference(
                self.local_settings.encoder_preference.clone(),
            ));
        }
    }

    fn settings_toggle_row(
        &self,
        cx: &Context<Self>,
        id: &'static str,
        title: &str,
        desc: &str,
        kind: PrefToggle,
    ) -> impl IntoElement {
        let on = match kind {
            PrefToggle::EchoCancellation => self.local_settings.echo_cancellation,
            PrefToggle::NoiseSuppression => self.local_settings.noise_suppression,
            PrefToggle::AutoGain => self.local_settings.auto_gain,
            PrefToggle::SoundEffects => self.local_settings.sound_effects,
            PrefToggle::Notifications => self.notifications_enabled,
            PrefToggle::PublicStun => self.local_settings.use_public_stun,
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .rounded_lg()
            .bg(rgb(theme::bg_sidebar()))
            .px_3()
            .py_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text_body()))
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child(desc.to_string()),
                    ),
            )
            .child(
                div()
                    .id(id)
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .when(on, |b| b.bg(rgb(theme::accent())).text_color(gpui::white()))
                    .when(!on, |b| {
                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match kind {
                            PrefToggle::EchoCancellation => {
                                this.local_settings.echo_cancellation =
                                    !this.local_settings.echo_cancellation;
                                this.apply_voice_settings();
                            }
                            PrefToggle::NoiseSuppression => {
                                this.local_settings.noise_suppression =
                                    !this.local_settings.noise_suppression;
                                this.apply_voice_settings();
                            }
                            PrefToggle::AutoGain => {
                                this.local_settings.auto_gain = !this.local_settings.auto_gain;
                                this.apply_voice_settings();
                            }
                            PrefToggle::SoundEffects => {
                                this.local_settings.sound_effects =
                                    !this.local_settings.sound_effects;
                            }
                            PrefToggle::Notifications => {
                                this.notifications_enabled = !this.notifications_enabled;
                            }
                            PrefToggle::PublicStun => {
                                this.local_settings.use_public_stun =
                                    !this.local_settings.use_public_stun;
                                this.apply_voice_settings();
                            }
                        }
                        this.persist_local_settings();
                        cx.notify();
                    }))
                    .child(if on { "On" } else { "Off" }),
            )
    }

    fn settings_device_list(
        &self,
        cx: &Context<Self>,
        input: bool,
        devices: &[String],
        selected: &str,
    ) -> impl IntoElement {
        let mut rows: Vec<(String, String)> =
            vec![(String::new(), "System Default".to_string())];
        rows.extend(devices.iter().map(|d| (d.clone(), d.clone())));
        let is_open = if input {
            self.input_devices_open
        } else {
            self.output_devices_open
        };
        let selected_label = rows
            .iter()
            .find(|(v, _)| v == selected)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| "System Default".to_string());
        div()
            .relative()
            .child(
                div()
                    .id(if input {
                        "input-device-dropdown"
                    } else {
                        "output-device-dropdown"
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(theme::bg_active()))
                    .bg(rgb(theme::bg_main()))
                    .px_3()
                    .h(px(38.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if input {
                            this.input_devices_open = !this.input_devices_open;
                            this.output_devices_open = false;
                        } else {
                            this.output_devices_open = !this.output_devices_open;
                            this.input_devices_open = false;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(theme::text_body()))
                            .child(selected_label),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child(icon("chevron-down", 14.0, theme::text_muted())),
                    ),
            )
            .when(is_open, |d| {
                d.child(div().absolute().top(px(42.0)).left_0().right_0().child(
                    gpui::deferred(div().w_full()
                        .id(if input {
                            "input-devices-list"
                        } else {
                            "output-devices-list"
                        })
                        .flex()
                        .flex_col()
                        .max_h(px(164.0))
                        .overflow_y_scroll()
                        .rounded_xl()
                        .border_1()
                        .border_color(theme::surface_edge())
                        .bg(theme::raised_background())
                        .shadow_md()
                        .p_1()
                        .children(rows.into_iter().enumerate().map(|(i, (value, label))| {
                            let is_selected = value == selected;
                            let value2 = value.clone();
                            div()
                                .id(format!(
                                    "{}-device-{i}",
                                    if input { "input" } else { "output" }
                                ))
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_md()
                                .px_3()
                                .h(px(34.0))
                                .text_sm()
                                .cursor_pointer()
                                .text_color(rgb(theme::text_body()))
                                .when(is_selected, |row| row.bg(rgb(theme::bg_active())))
                                .hover(|style| style.bg(rgb(theme::bg_hover())))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if input {
                                        this.local_settings.input_device_id =
                                            crate::services::voice::device_id_for_name(
                                                &value2, true,
                                            );
                                        this.local_settings.input_device = value2.clone();
                                        this.input_devices_open = false;
                                    } else {
                                        this.local_settings.output_device_id =
                                            crate::services::voice::device_id_for_name(
                                                &value2, false,
                                            );
                                        this.local_settings.output_device = value2.clone();
                                        this.output_devices_open = false;
                                    }
                                    this.persist_local_settings();
                                    this.apply_voice_settings();
                                    cx.notify();
                                }))
                                .child(div().flex_1().min_w_0().truncate().child(label))
                                .when(is_selected, |row| row.child(icon("check", 14.0, theme::text_primary())))
                        }))).with_priority(2),
                ))
            })
    }

    fn set_vad_from_pointer(
        &mut self,
        x: gpui::Pixels,
        bounds: gpui::Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let track_width = (bounds.size.width - px(16.0)).max(px(1.0));
        let fraction = ((x - bounds.origin.x - px(8.0)) / track_width).clamp(0.0, 1.0);
        let percent = (2.0 + fraction * 58.0).round();
        if self.local_settings.vad_percent != percent {
            self.local_settings.vad_percent = percent;
            self.apply_voice_settings();
            cx.notify();
        }
    }

    fn noise_gate_slider(&self, cx: &Context<Self>) -> impl IntoElement {
        let bounds = std::rc::Rc::new(std::cell::Cell::new(None));
        let pointer_down = bounds.clone();
        let pointer_move = bounds.clone();
        let fraction = ((self.local_settings.vad_percent - 2.0) / 58.0).clamp(0.0, 1.0);
        div()
            .id("noise-gate-slider")
            .relative()
            .h(px(24.0))
            .w_full()
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                if let Some(bounds) = pointer_down.get() {
                    this.vad_dragging = true;
                    this.set_vad_from_pointer(event.position.x, bounds, cx);
                }
            }))
            .on_mouse_move(cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.vad_dragging && event.dragging() {
                    if let Some(bounds) = pointer_move.get() {
                        this.set_vad_from_pointer(event.position.x, bounds, cx);
                    }
                }
            }))
            .child(gpui::canvas(move |area, _, _| bounds.set(Some(area)), |_, _, _, _| {}).absolute().inset_0())
            .child(
                div().absolute().left(px(8.0)).right(px(8.0)).top(px(10.0))
                    .h(px(4.0)).rounded_full().bg(rgb(theme::bg_input()))
                    .child(div().h_full().w(gpui::relative(fraction)).rounded_full().bg(rgb(theme::accent_hover())))
                    .child(div().absolute().top(px(-5.0)).left(gpui::relative(fraction)).ml(px(-7.0))
                        .size(px(14.0)).rounded_full().border_2().border_color(rgb(theme::accent()))
                        .bg(rgb(theme::text_primary()))),
            )
    }

    fn save_ice_settings(&mut self, cx: &mut Context<Self>) {
        self.local_settings.turn_url = self
            .settings_turn_url_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        self.local_settings.turn_username = self
            .settings_turn_user_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        self.local_settings.turn_credential = self
            .settings_turn_cred_input
            .read(cx)
            .text()
            .to_string();
        self.local_settings.custom_stun = self
            .settings_custom_stun_input
            .read(cx)
            .text()
            .trim()
            .to_string();
        self.persist_local_settings();
        self.apply_voice_settings();
        self.status = "ICE / TURN settings updated".into();
        cx.notify();
    }

    /// File-picker upload for banner/avatar: uploads the file, patches the
    /// profile field immediately (like web), and mirrors the URL into the
    /// corresponding settings text field.
    fn pick_and_upload(&mut self, cx: &mut Context<Self>, banner: bool) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let base = self.base_url.clone();
        let (dname, stext, presence, color, cur_banner, cur_avatar) = self
            .user
            .as_ref()
            .map(|u| {
                (
                    u.display_name.clone(),
                    u.status_text.clone(),
                    u.presence.clone(),
                    u.avatar_color.clone(),
                    u.banner_url.clone().unwrap_or_default(),
                    u.avatar_url.clone().unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let banner_input = self.settings_banner_input.clone();
        let avatar_input = self.settings_avatar_input.clone();
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an image".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            };
            let Some(path) = path else { return };
            let client = ApiClient::new(base, Some(token));
            let (dname2, stext2, presence2, color2) =
                (dname.clone(), stext.clone(), presence.clone(), color.clone());
            let (cur_banner2, cur_avatar2) = (cur_banner.clone(), cur_avatar.clone());
            let rx2 = run_blocking(move || -> Result<(UserDto, String), String> {
                let att = client.upload_file(&path)?;
                let url = att.url.clone();
                let user = client.update_profile(
                    &dname2,
                    &stext2,
                    &presence2,
                    &color2,
                    if banner {
                        if cur_avatar2.is_empty() {
                            None
                        } else {
                            Some(cur_avatar2.as_str())
                        }
                    } else {
                        Some(url.as_str())
                    },
                    if banner {
                        Some(url.as_str())
                    } else if cur_banner2.is_empty() {
                        None
                    } else {
                        Some(cur_banner2.as_str())
                    },
                )?;
                Ok((user, url))
            });
            let result = rx2
                .await
                .unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((user, url)) => {
                        view.user = Some(user);
                        if banner {
                            banner_input.update(cx, |f, cx| f.set_text(cx, &url));
                            view.status = "Banner updated".into();
                        } else {
                            avatar_input.update(cx, |f, cx| f.set_text(cx, &url));
                            view.status = "Avatar updated".into();
                        }
                        view.load_servers(cx);
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn settings_tab_button(
        &self,
        cx: &Context<Self>,
        key: &'static str,
        text: &str,
    ) -> impl IntoElement {
        let selected = self.settings_tab == key;
        div()
            .id(format!("settings-tab-{key}"))
            .rounded_md()
            .px_3()
            .py_2()
            .text_sm()
            .cursor_pointer()
            .when(selected, |b| {
                b.bg(rgb(theme::bg_active())).text_color(gpui::white())
            })
            .when(!selected, |b| {
                b.text_color(rgb(theme::text_muted()))
                    .hover(|s| s.bg(rgb(theme::bg_hover())))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings_tab = key.to_string();
                this.input_devices_open = false;
                this.output_devices_open = false;
                if key == "stream" {
                    this.run_encoder_probe(cx);
                }
                if key == "voice" {
                    this.camera_devices = crate::services::camera::list_cameras()
                        .into_iter()
                        .map(|(_, n)| n)
                        .collect();
                }
                cx.notify();
            }))
            .child(text.to_string())
    }

    fn settings_small_btn<F>(
        &self,
        cx: &Context<Self>,
        id: &'static str,
        text: &str,
        primary: bool,
        act: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        div()
            .id(id)
            .rounded_md()
            .px_3()
            .py_1()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .when(primary, |b| {
                b.bg(rgb(theme::accent())).text_color(gpui::white())
            })
            .when(!primary, |b| {
                b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
            })
            .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
            .child(text.to_string())
    }

    fn settings_chip<F>(
        &self,
        cx: &Context<Self>,
        id: String,
        text: String,
        selected: bool,
        act: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        div()
            .id(id)
            .rounded_md()
            .px_3()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .when(selected, |b| {
                b.bg(rgb(theme::accent())).text_color(gpui::white())
            })
            .when(!selected, |b| {
                b.bg(rgb(theme::bg_main()))
                    .text_color(rgb(theme::text_muted()))
                    .hover(|s| s.bg(rgb(theme::bg_hover())))
            })
            .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
            .child(text)
    }

    fn open_user_menu(&mut self, user: UserDto, pos: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.context_menu = Some((user, pos));
        self.context_menu_servers = false;
        cx.notify();
    }

    fn close_user_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    fn user_menu_item<F>(
        &self,
        cx: &Context<Self>,
        id: String,
        text: String,
        danger: bool,
        act: F,
    ) -> impl IntoElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        div()
            .id(id)
            .rounded_md()
            .px_2()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .text_color(rgb(if danger { theme::red() } else { theme::text_body() }))
            .hover(move |s| {
                s.bg(rgb(if danger { theme::red() } else { theme::accent() }))
                    .text_color(gpui::white())
            })
            .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
            .child(text)
    }

    fn ctx_open_dm_call(&mut self, peer_id: String, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.open_dm(&peer_id));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((channel, peer)) => {
                        let cid = channel.id.clone();
                        let pname = peer.display_name.clone();
                        let peer_id = peer.id.clone();
                        view.open_dm_channel(cid.clone(), peer_id.clone(), pname, cx);
                        view.load_social(cx);
                        view.start_direct_call(peer_id, cid, cx);
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn ctx_invite_to_server(
        &mut self,
        server_id: String,
        server_name: String,
        user_id: String,
        user_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let (sid, uid) = (server_id.clone(), user_id.clone());
        let rx = run_blocking(move || client.add_member_to_server(&sid, &uid));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => {
                        view.status = format!("Added {user_name} to {server_name}").into();
                        view.load_servers(cx);
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_server_menu(&self, cx: &Context<Self>, window: &Window) -> impl IntoElement {
        let Some(position) = self.server_menu else {
            return div().into_any();
        };
        let Some(server) = self.active_server.and_then(|index| self.servers.get(index)) else {
            return div().into_any();
        };
        let permissions = self
            .user
            .as_ref()
            .map_or(0, |user| effective_perms(server, &user.id, None));
        let invite = server.server.invite_code.clone();
        let (width, height) = logical_client_size(window);
        let close = cx.listener(|this, _, _, cx| {
            this.server_menu = None;
            cx.notify();
        });
        div()
            .id("server-menu-overlay")
            .absolute()
            .inset_0()
            .on_mouse_down(gpui::MouseButton::Left, close)
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.server_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("server-menu")
                    .absolute()
                    .left(position.x.min((width - px(230.0)).max(px(8.0))))
                    .top(position.y.min((height - px(170.0)).max(px(8.0))))
                    .w(px(222.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(theme::surface_edge())
                    .bg(theme::raised_background())
                    .shadow_lg()
                    .p_2()
                    .flex()
                    .flex_col()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .truncate()
                            .text_color(rgb(theme::text_muted()))
                            .child(server.server.name.clone()),
                    )
                    .when(!invite.is_empty(), |menu| {
                        menu.child(self.user_menu_item(
                            cx,
                            "server-menu-copy".into(),
                            "Copy invite code".into(),
                            false,
                            move |this, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    invite.clone(),
                                ));
                                this.server_menu = None;
                                this.status = "Invite code copied".into();
                                cx.notify();
                            },
                        ))
                    })
                    .when(permissions & 32 != 0, |menu| {
                        menu.child(self.user_menu_item(
                            cx,
                            "server-menu-roles".into(),
                            "Roles & permissions".into(),
                            false,
                            |this, cx| {
                                this.server_menu = None;
                                this.open_roles(cx);
                            },
                        ))
                        .child(
                            div()
                                .id("server-menu-settings")
                                .rounded_md()
                                .px_2()
                                .py_1()
                                .text_sm()
                                .text_color(rgb(theme::text_body()))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::bg_hover())))
                                .child("Server settings")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.server_menu = None;
                                    this.open_server_settings(window, cx);
                                })),
                        )
                    })
                    .when(permissions & 16 != 0, |menu| {
                        menu.child(self.user_menu_item(
                            cx,
                            "server-menu-create".into(),
                            "Create channel".into(),
                            false,
                            |this, cx| {
                                this.server_menu = None;
                                this.open_create_channel(cx);
                            },
                        ))
                    }),
            )
            .into_any()
    }

    fn render_channel_menu(&self, cx: &Context<Self>, window: &Window) -> impl IntoElement {
        let Some((id, position)) = &self.channel_menu else {
            return div().into_any();
        };
        let channel = self.active_server.and_then(|index| self.servers.get(index))
            .filter(|server| self.user.as_ref().is_some_and(|user| user.id == server.server.owner_id))
            .and_then(|server| server.channels.iter().find(|channel| channel.id == *id));
        let Some(channel) = channel else {
            return div().into_any();
        };
        let (width, height) = logical_client_size(window);
        let rename_id = id.clone();
        let lock_id = id.clone();
        let lock = !channel.is_locked;
        let action = |id: &'static str, label: &'static str| {
            div().id(id).rounded_md().px_3().py_2().text_sm().cursor_pointer()
                .text_color(rgb(theme::text_body()))
                .hover(|style| style.bg(rgb(theme::bg_hover())))
                .child(label)
        };
        div()
            .id("channel-menu-overlay")
            .absolute().inset_0()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.channel_menu = None;
                cx.notify();
            }))
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                this.channel_menu = None;
                cx.notify();
            }))
            .child(
                div().id("channel-menu")
                    .absolute()
                    .left(position.x.clamp(px(8.0), (width - px(222.0)).max(px(8.0))))
                    .top(position.y.clamp(px(8.0), (height - px(125.0)).max(px(8.0))))
                    .w(px(214.0)).rounded_xl().border_1().border_color(theme::surface_edge())
                    .bg(theme::raised_background()).shadow_lg().p_1()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(div().px_3().py_1().text_xs().truncate()
                        .text_color(rgb(theme::text_muted())).child(channel.name.clone()))
                    .child(action("channel-menu-rename", "Edit channel")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.channel_menu = None;
                            this.open_rename_channel(rename_id.clone(), cx);
                        })))
                    .child(action("channel-menu-lock", if lock { "Lock channel" } else { "Unlock channel" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.channel_menu = None;
                            this.toggle_channel_lock(lock_id.clone(), lock, cx);
                            cx.notify();
                        })))
            ).into_any()
    }

    fn render_user_menu(&mut self, cx: &mut Context<Self>, window: &Window) -> impl IntoElement {
        let Some((user, pos)) = self.context_menu.clone() else {
            return div().into_any();
        };
        let (vw, vh) = logical_client_size(window);
        let left = pos.x.min((vw - px(232.0)).max(px(8.0)));
        let top = pos.y.min((vh - px(440.0)).max(px(8.0)));
        let self_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let is_self = user.id == self_id;
        let friendship = self.friends.iter().find(|f| f.user.id == user.id).cloned();
        let fstatus = friendship.as_ref().map(|f| f.status.clone());
        let in_my_voice = self.voice_participants.iter().any(|p| p.user_id == user.id);
        let vol_pct = (self.user_volumes.get(&user.id).copied().unwrap_or(1.0) * 100.0) as i32;
        let manageable: Vec<ServerDetailDto> = self
            .servers
            .iter()
            .filter(|s| {
                if s.members.iter().any(|m| m.id == user.id) {
                    return false;
                }
                if s.server.owner_id == self_id {
                    return true;
                }
                let my_roles: Vec<&str> = s
                    .member_roles
                    .get(&self_id)
                    .map(|ids| ids.iter().map(|i| i.as_str()).collect())
                    .unwrap_or_default();
                s.roles
                    .iter()
                    .any(|r| my_roles.contains(&r.id.as_str()) && (r.permissions & 32) != 0)
            })
            .cloned()
            .collect();

        let mut menu = div()
            .id("user-menu")
            .absolute()
            .left(left)
            .top(top)
            .w(px(224.0))
            .rounded_xl()
            .bg(theme::raised_background())
            .border_1()
            .border_color(theme::surface_edge())
            .shadow_lg()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(
                div()
                    .px_2()
                    .pt_1()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .child(user.display_name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child(format!("@{}", user.username)),
                    ),
            )
            .child(div().h(px(1.0)).bg(rgb(theme::bg_active())));
        let uid = user.id.clone();
        menu = menu.child({
            let u = user.clone();
            self.user_menu_item(cx, "ctx-profile".into(), "👤 View Profile".into(), false, move |this, cx| {
                this.context_menu = None;
                this.open_profile(u.clone(), cx);
            })
        });
        if !is_self && fstatus.as_deref() == Some("accepted") {
            menu = menu
                .child({
                    let id = uid.clone();
                    self.user_menu_item(cx, "ctx-message".into(), "💬 Message".into(), false, move |this, cx| {
                        this.context_menu = None;
                        this.open_dm_with_peer(id.clone(), cx);
                    })
                })
                .child({
                    let id = uid.clone();
                    self.user_menu_item(cx, "ctx-call".into(), "📞 Voice Call".into(), false, move |this, cx| {
                        this.context_menu = None;
                        this.ctx_open_dm_call(id.clone(), cx);
                    })
                })
                .child(
                    self.user_menu_item(cx, "ctx-invite-toggle".into(), "➕ Invite to Server".into(), false, move |this, cx| {
                        this.context_menu_servers = !this.context_menu_servers;
                        cx.notify();
                    }),
                );
            if self.context_menu_servers {
                if manageable.is_empty() {
                    menu = menu.child(
                        div()
                            .px_2()
                            .py_1()
                            .pl_6()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child("No servers you manage where they aren't already a member"),
                    );
                }
                for s in &manageable {
                    let sid = s.server.id.clone();
                    let sname = s.server.name.clone();
                    let target_id = uid.clone();
                    let target_name = user.display_name.clone();
                    menu = menu.child(self.user_menu_item(
                        cx,
                        format!("ctx-invite-{}", s.server.id),
                        format!("+ {}", s.server.name),
                        false,
                        move |this, cx| {
                            this.context_menu = None;
                            this.ctx_invite_to_server(
                                sid.clone(),
                                sname.clone(),
                                target_id.clone(),
                                target_name.clone(),
                                cx,
                            );
                        },
                    ));
                }
            }
            menu = menu.child({
                let id = uid.clone();
                self.user_menu_item(cx, "ctx-remove-friend".into(), "👤➖ Remove Friend".into(), true, move |this, cx| {
                    this.context_menu = None;
                    let id = id.clone();
                    this.run_social_action(cx, move |client| client.remove_friend(&id));
                })
            });
        }
        if in_my_voice && !is_self {
            let minus_id = uid.clone();
            let plus_id = uid.clone();
            menu = menu
                .child(div().h(px(1.0)).bg(rgb(theme::bg_active())))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(rgb(theme::text_muted()))
                                .child("User Volume"),
                        )
                        .child(
                            div()
                                .id("ctx-vol-minus")
                                .rounded_md()
                                .px_2()
                                .py_0()
                                .text_xs()
                                .cursor_pointer()
                                .bg(rgb(theme::bg_main()))
                                .text_color(rgb(theme::text_muted()))
                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.adjust_user_volume(minus_id.clone(), -0.25, cx);
                                }))
                                .child("−"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::text_body()))
                                .child(format!("{vol_pct}%")),
                        )
                        .child(
                            div()
                                .id("ctx-vol-plus")
                                .rounded_md()
                                .px_2()
                                .py_0()
                                .text_xs()
                                .cursor_pointer()
                                .bg(rgb(theme::bg_main()))
                                .text_color(rgb(theme::text_muted()))
                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.adjust_user_volume(plus_id.clone(), 0.25, cx);
                                }))
                                .child("+"),
                        ),
                );
        }
        match fstatus.as_deref() {
            Some("pending_incoming") => {
                let fid = friendship.as_ref().map(|f| f.id.clone()).unwrap_or_default();
                menu = menu.child(self.user_menu_item(
                    cx,
                    "ctx-accept".into(),
                    "✓ Accept Friend Request".into(),
                    false,
                    move |this, cx| {
                        this.context_menu = None;
                        let fid = fid.clone();
                        this.run_social_action(cx, move |client| client.respond_friend(&fid, true));
                    },
                ));
            }
            Some("pending_outgoing") => {
                menu = menu.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_sm()
                        .text_color(rgb(theme::text_faint()))
                        .child("Friend Request Sent"),
                );
            }
            None if !is_self => {
                let uname = user.username.clone();
                menu = menu.child(self.user_menu_item(
                    cx,
                    "ctx-add-friend".into(),
                    "👤➕ Add Friend".into(),
                    false,
                    move |this, cx| {
                        this.context_menu = None;
                        let uname = uname.clone();
                        this.run_social_action(cx, move |client| client.send_friend_request(&uname));
                    },
                ));
            }
            _ => {}
        }
        if !is_self {
            let id = uid.clone();
            menu = menu
                .child(div().h(px(1.0)).bg(rgb(theme::bg_active())))
                .child(self.user_menu_item(
                    cx,
                    "ctx-block".into(),
                    "🚫 Block User".into(),
                    true,
                    move |this, cx| {
                        this.context_menu = None;
                        let id = id.clone();
                        this.run_social_action(cx, move |client| client.block_user(&id));
                    },
                ));
        }

        div()
            .id("user-menu-overlay")
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_full()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_user_menu(cx)),
            )
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, _, cx| {
                this.close_user_menu(cx);
            }))
            .child(menu)
            .into_any()
    }

    fn render_message_menu(&mut self, cx: &mut Context<Self>, window: &Window) -> impl IntoElement {
        let Some((msg, pos)) = self.message_menu.clone() else {
            return div().into_any();
        };
        let (vw, vh) = logical_client_size(window);
        let left = pos.x.min((vw - px(232.0)).max(px(8.0)));
        let top = pos.y.min((vh - px(300.0)).max(px(8.0)));
        let is_own = self.user.as_ref().map(|u| u.id == msg.author.id).unwrap_or(false);
        let mid = msg.id.clone();
        let cid = msg.channel_id.clone();
        let content = msg.content.clone();
        let author_name = msg.author.display_name.clone();
        let snippet: String = content.chars().take(80).collect();
        let pinned = msg.pinned;
        let content_copy = content.clone();
        let mid_copy = mid.clone();
        let mid_reply = mid.clone();
        let mut menu = div()
            .id("message-menu")
            .absolute()
            .left(left)
            .top(top)
            .w(px(224.0))
            .rounded_xl()
            .bg(theme::raised_background())
            .border_1()
            .border_color(theme::surface_edge())
            .shadow_lg()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(self.user_menu_item(
                cx,
                "msg-menu-copy".to_string(),
                "Copy Text".to_string(),
                false,
                move |this, cx| {
                    this.message_menu = None;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(content_copy.clone()));
                    this.status = "Copied".into();
                    cx.notify();
                },
            ))
            .child(self.user_menu_item(
                cx,
                "msg-menu-reply".to_string(),
                "Reply".to_string(),
                false,
                move |this, cx| {
                    this.message_menu = None;
                    this.start_reply(mid_reply.clone(), author_name.clone(), snippet.clone(), cx);
                },
            ))
            .child(self.user_menu_item(
                cx,
                "msg-menu-pin".to_string(),
                if pinned { "Unpin" } else { "Pin" }.to_string(),
                false,
                move |this, cx| {
                    this.message_menu = None;
                    this.toggle_pin_message(cid.clone(), mid_copy.clone(), pinned, cx);
                },
            ));
        if is_own {
            let mid_edit = mid.clone();
            let content_edit = content.clone();
            menu = menu.child(self.user_menu_item(
                cx,
                "msg-menu-edit".to_string(),
                "Edit".to_string(),
                false,
                move |this, cx| {
                    this.message_menu = None;
                    this.start_edit_message(mid_edit.clone(), content_edit.clone(), cx);
                },
            ));
            menu = menu.child(self.user_menu_item(
                cx,
                "msg-menu-delete".to_string(),
                "Delete".to_string(),
                true,
                move |this, cx| {
                    this.message_menu = None;
                    this.delete_message(mid.clone(), cx);
                },
            ));
        }
        div()
            .id("message-menu-overlay")
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h_full()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.message_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.message_menu = None;
                    cx.notify();
                }),
            )
            .child(menu)
            .into_any()
    }

    fn start_ring(&mut self) {
        use std::sync::atomic::Ordering;
        let generation = self.ring_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let ring_gen = self.ring_gen.clone();
        std::thread::spawn(move || {
            while ring_gen.load(Ordering::Relaxed) == generation {
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                        windows::Win32::UI::WindowsAndMessaging::MB_OK,
                    );
                }
                for _ in 0..16 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if ring_gen.load(Ordering::Relaxed) != generation {
                        return;
                    }
                }
            }
        });
    }

    fn stop_ring(&self) {
        use std::sync::atomic::Ordering;
        self.ring_gen.fetch_add(1, Ordering::Relaxed);
    }

    fn start_direct_call(&mut self, callee_id: String, channel_id: String, cx: &mut Context<Self>) {
        let ack_id = format!("call-ring-{}", now_ms());
        self.send_ws(
            "call:ring",
            json!({ "calleeId": callee_id, "channelId": channel_id }),
            Some(ack_id),
        );
        cx.notify();
    }

    fn accept_incoming_call(&mut self, cx: &mut Context<Self>) {
        let Some(call) = self.incoming_call.take() else {
            return;
        };
        self.stop_ring();
        self.send_ws("call:accept", json!(call.call_id), None);
        self.active_call_id = Some(call.call_id);
        cx.notify();
    }

    fn decline_incoming_call(&mut self, cx: &mut Context<Self>) {
        let Some(call) = self.incoming_call.take() else {
            return;
        };
        self.stop_ring();
        self.send_ws("call:decline", json!(call.call_id), None);
        cx.notify();
    }

    fn hangup_call(&mut self, cx: &mut Context<Self>) {
        let call_id = self
            .active_call_id
            .clone()
            .or_else(|| self.outgoing_call.as_ref().map(|c| c.call_id.clone()));
        if let Some(id) = call_id {
            self.send_ws("call:hangup", json!(id), None);
        }
        self.stop_ring();
        self.outgoing_call = None;
        self.active_call_id = None;
        if self.voice_channel_id.is_some() {
            self.leave_voice(cx);
        }
        cx.notify();
    }

    fn render_call_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(call) = self.incoming_call.clone() {
            let caller = call.caller.clone();
            let display = caller.display_name.clone();
            return div()
                .id("call-overlay-incoming")
                .absolute()
                .right(px(16.0))
                .bottom(px(16.0))
                .w(px(320.0))
                .rounded_2xl()
                .border_1()
                .border_color(rgb(theme::green()))
                .bg(rgb(theme::bg_rail()))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .size(px(48.0))
                                .flex_none()
                                .rounded_2xl()
                                .overflow_hidden()
                                .border_2()
                                .border_color(rgb(theme::green()))
                                .bg(rgb(parse_hex_color(&caller.avatar_color)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_weight(FontWeight::BOLD)
                                .text_color(gpui::white())
                                .child(
                                    if let Some(url) =
                                        caller.avatar_url.as_ref().filter(|u| !u.is_empty())
                                    {
                                        gpui::img(format!(
                                            "{}{}",
                                            self.base_url.trim_end_matches('/'),
                                            url
                                        ))
                                        .size_full()
                                        .into_any()
                                    } else {
                                        div()
                                            .child(
                                                display
                                                    .chars()
                                                    .next()
                                                    .map(|c| c.to_string())
                                                    .unwrap_or_else(|| "?".to_string()),
                                            )
                                            .into_any()
                                    },
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::green()))
                                        .child("INCOMING CALL"),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::text_primary()))
                                        .child(display.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("Direct Voice & Stream Call"),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("call-decline")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_xl()
                                .py_2()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .bg(rgb(theme::red()))
                                .text_color(gpui::white())
                                .hover(|s| s.bg(rgb(theme::red_hover())))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.decline_incoming_call(cx);
                                }))
                                .child("📵 Decline"),
                        )
                        .child(
                            div()
                                .id("call-accept")
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_xl()
                                .py_2()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .bg(rgb(theme::green()))
                                .text_color(gpui::white())
                                .hover(|s| s.bg(rgb(theme::green_hover())))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.accept_incoming_call(cx);
                                }))
                                .child("📞 Accept"),
                        ),
                )
                .into_any();
        }
        if let Some(call) = self.outgoing_call.clone() {
            if call.status == "ringing" {
                return div()
                    .id("call-overlay-outgoing")
                    .absolute()
                    .right(px(16.0))
                    .bottom(px(16.0))
                    .w(px(288.0))
                    .rounded_2xl()
                    .border_1()
                    .border_color(rgb(theme::bg_active()))
                    .bg(rgb(theme::bg_rail()))
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::accent()))
                                    .child("Calling Friend..."),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_faint()))
                                    .child("Waiting for answer"),
                            ),
                    )
                    .child(
                        div()
                            .id("call-cancel")
                            .size(px(36.0))
                            .flex_none()
                            .rounded_2xl()
                            .bg(rgb(theme::red()))
                            .text_color(gpui::white())
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::red_hover())))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hangup_call(cx);
                            }))
                            .child("📵"),
                    )
                    .into_any();
            }
        }
        div().into_any()
    }

    fn open_invite(&mut self, cx: &mut Context<Self>) {
        self.modal = Modal::Invite;
        if let Some(token) = self.token.clone() {
            let client = ApiClient::new(self.base_url.clone(), Some(token));
            let rx = run_blocking(move || client.server_info());
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(urls)) = rx.await {
                    let _ = this.update(cx, |view, cx| {
                        view.server_urls = urls;
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        let (name, status, presence, color, banner, avatar) = self
            .user
            .as_ref()
            .map(|u| {
                (
                    u.display_name.clone(),
                    u.status_text.clone(),
                    if u.presence.is_empty() {
                        "online".to_string()
                    } else {
                        u.presence.clone()
                    },
                    u.avatar_color.clone(),
                    u.banner_url.clone().unwrap_or_default(),
                    u.avatar_url.clone().unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        self.settings_presence = presence;
        self.settings_avatar_color = if color.is_empty() {
            "#5865F2".to_string()
        } else {
            color
        };
        self.settings_name_input =
            cx.new(|cx| TextField::new(cx, "settings-name", &name, "Display name", false));
        self.settings_status_input =
            cx.new(|cx| TextField::new(cx, "settings-status", &status, "Status text", false));
        self.settings_banner_input = cx
            .new(|cx| TextField::new(cx, "settings-banner", &banner, "Banner URL (leave empty to clear)", false));
        self.settings_avatar_input = cx
            .new(|cx| TextField::new(cx, "settings-avatar", &avatar, "Avatar URL (leave empty for initial)", false));
        let ls = self.local_settings.clone();
        self.settings_turn_url_input = cx.new(|cx| {
            TextField::new(cx, "settings-turn-url", &ls.turn_url, "turn:your-turn-server.com:3478", false)
        });
        self.settings_turn_user_input = cx.new(|cx| {
            TextField::new(cx, "settings-turn-user", &ls.turn_username, "TURN username", false)
        });
        self.settings_turn_cred_input = cx.new(|cx| {
            TextField::new(cx, "settings-turn-cred", &ls.turn_credential, "TURN password / credential", true)
        });
        self.settings_custom_stun_input = cx.new(|cx| {
            TextField::new(cx, "settings-custom-stun", &ls.custom_stun, "stun:stun.example.com:3478", false)
        });
        self.modal = Modal::Settings;
        // Enumerate audio devices off-thread (WASAPI enum can be slow).
        let rx = run_blocking(move || Ok(list_audio_devices()));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok((inputs, outputs))) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.audio_inputs = inputs;
                    view.audio_outputs = outputs;
                    cx.notify();
                });
            }
        })
        .detach();
        // Fetch shareable host addresses for the Network tab.
        if let Some(token) = self.token.clone() {
            let client = ApiClient::new(self.base_url.clone(), Some(token));
            let rx = run_blocking(move || client.server_info());
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(urls)) = rx.await {
                    let _ = this.update(cx, |view, cx| {
                        view.server_urls = urls;
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    fn mutation_task<F>(
        &mut self,
        cx: &mut Context<Self>,
        action: F,
        on_done: fn(&mut Self, &mut Context<Self>),
    ) where
        F: FnOnce(ApiClient) -> Result<(), String> + Send + 'static,
    {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || action(client));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => on_done(view, cx),
                    Err(e) => {
                        view.status = SharedString::from(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn submit_create_server(&mut self, cx: &mut Context<Self>) {
        let name = self.server_name_input.read(cx).text().trim().to_string();
        if name.len() < 2 {
            self.status = "Server name must be 2–48 characters".into();
            cx.notify();
            return;
        }
        let icon_color = self.create_icon_color.clone();
        self.mutation_task(
            cx,
            move |client| client.create_server(&name, &icon_color).map(|_| ()),
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Server created".into();
                view.load_servers(cx);
            },
        );
    }

    fn submit_join_server(&mut self, cx: &mut Context<Self>) {
        let code = self.invite_input.read(cx).text().trim().to_string();
        if code.is_empty() {
            self.status = "Invite code is required".into();
            cx.notify();
            return;
        }
        self.mutation_task(
            cx,
            move |client| client.join_server(&code).map(|_| ()),
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Joined server".into();
                view.load_servers(cx);
            },
        );
    }

    fn submit_create_channel(&mut self, cx: &mut Context<Self>) {
        let name = self.channel_name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.status = "Channel name is required".into();
            cx.notify();
            return;
        }
        let slowmode: i64 = self
            .slowmode_input
            .read(cx)
            .text()
            .trim()
            .parse::<i64>()
            .unwrap_or(0)
            .clamp(0, 21_600);
        let topic = self.channel_topic_input.read(cx).text().trim().to_string();
        if let Some(channel_id) = self.editing_channel.clone() {
            let category_id = self.create_category_id.clone();
            let is_stage = self.create_is_stage;
            let is_locked = self.create_locked;
            self.mutation_task(
                cx,
                move |client| {
                    client
                        .update_channel_full(
                            &channel_id,
                            &name,
                            &topic,
                            category_id.as_deref(),
                            slowmode,
                            is_stage,
                            is_locked,
                        )
                        .map(|_| ())
                },
                |view, cx| {
                    view.modal = Modal::None;
                    view.editing_channel = None;
                    view.status = "Channel updated".into();
                    view.load_servers(cx);
                },
            );
            return;
        }
        let Some(server_id) = self.active_server_id() else {
            self.status = "Select a server first".into();
            cx.notify();
            return;
        };
        let kind = self.new_channel_kind.clone();
        let is_stage = kind == "voice" && self.create_is_stage;
        let is_locked = self.create_locked;
        let category_id = self.create_category_id.clone();
        self.mutation_task(
            cx,
            move |client| {
                client
                    .create_channel(
                        &server_id,
                        &name,
                        if topic.is_empty() { None } else { Some(topic.as_str()) },
                        &kind,
                        category_id.as_deref(),
                        slowmode,
                        is_stage,
                        is_locked,
                    )
                    .map(|_| ())
            },
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Channel created".into();
                view.load_servers(cx);
            },
        );
    }

    fn submit_settings(&mut self, cx: &mut Context<Self>) {
        let display = self.settings_name_input.read(cx).text().trim().to_string();
        let status_text = self.settings_status_input.read(cx).text().trim().to_string();
        let presence = self.settings_presence.clone();
        let avatar_color = self.settings_avatar_color.clone();
        let banner_raw = self.settings_banner_input.read(cx).text().trim().to_string();
        let banner_url: Option<String> = if banner_raw.is_empty() {
            None
        } else {
            Some(banner_raw)
        };
        let avatar_raw = self.settings_avatar_input.read(cx).text().trim().to_string();
        let avatar_url: Option<String> = if avatar_raw.is_empty() {
            None
        } else {
            Some(avatar_raw)
        };
        if display.is_empty() {
            self.status = "Display name cannot be empty".into();
            cx.notify();
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || {
            client.update_profile(
                &display,
                &status_text,
                &presence,
                &avatar_color,
                avatar_url.as_deref(),
                banner_url.as_deref(),
            )
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(user) => {
                        view.user = Some(user);
                        view.modal = Modal::None;
                        view.status = "Profile saved".into();
                        view.load_servers(cx);
                    }
                    Err(e) => {
                        view.status = SharedString::from(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn active_server_id(&self) -> Option<String> {
        self.active_server
            .and_then(|i| self.servers.get(i))
            .map(|s| s.server.id.clone())
    }

    fn adjust_user_volume(&mut self, user_id: String, delta: f32, cx: &mut Context<Self>) {
        let entry = self.user_volumes.entry(user_id.clone()).or_insert(1.0);
        *entry = (*entry + delta).clamp(0.0, 2.0);
        let volume = *entry;
        save_volumes(&self.user_volumes.clone());
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::SetUserVolume(user_id, volume));
        }
        cx.notify();
    }

    fn move_participant(&mut self, target_user_id: String, to_channel_id: String, cx: &mut Context<Self>) {
        self.send_ws(
            "voice:move",
            json!({ "targetUserId": target_user_id, "toChannelId": to_channel_id }),
            Some("voice-move".to_string()),
        );
        cx.notify();
    }

    fn toggle_stage_speaker(&mut self, target_user_id: String, speaker: bool, cx: &mut Context<Self>) {
        self.send_ws(
            "stage:promote",
            json!({ "targetUserId": target_user_id, "speaker": speaker }),
            None,
        );
        cx.notify();
    }

    fn is_stage_audience(&self) -> bool {
        self.voice_participants
            .iter()
            .find(|p| self.user.as_ref().map(|u| u.id == p.user_id).unwrap_or(false))
            .and_then(|p| p.stage_role.as_deref())
            == Some("audience")
    }

    /// Broadcast current stream quality settings to watchers
    /// (`stream:update` → server `stream:updated`).
    fn send_stream_update(&mut self) {
        self.send_ws(
            "stream:update",
            json!({
                "resolution": self.local_settings.stream_resolution,
                "fps": self.local_settings.stream_fps,
                "maxBitrateKbps": self.local_settings.stream_bitrate_kbps,
                "codec": "H264",
                "degradationPreference": "maintain-framerate",
                "includeSystemAudio": self.local_settings.system_audio,
            }),
            None,
        );
    }

    fn toggle_share_screen(&mut self, cx: &mut Context<Self>) {
        if self.sharing_screen {
            self.send_ws("stream:stop", Value::Null, None);
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::StopScreenShare);
            }
            self.sharing_screen = false;
            self.self_preview_image = None;
            self.status = "Screen share stopped".into();
        } else if self.voice_channel_id.is_none() {
            self.status = "Join a voice channel before sharing your screen".into();
        } else if self.is_stage_audience() {
            self.status = "Audience members can't stream — ask the host to promote you".into();
        } else {
            // Open the GoLive picker (defaults from Settings → Stream).
            // Enumerate capturable monitors + windows (exclude our own
            // Unicorn windows). Default selection: first monitor.
            self.golive_monitors = crate::services::screen::list_monitors();
            self.golive_windows = windows_capture::window::Window::enumerate()
                .map(|wins| {
                    let mut seen: std::collections::HashSet<String> =
                        std::collections::HashSet::new();
                    wins.iter()
                        .filter_map(|w| w.title().ok())
                        .filter(|t| {
                            !t.is_empty() && !t.contains("Unicorn") && seen.insert(t.clone())
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            self.golive_source = self
                .golive_monitors
                .first()
                .map(|(i, _, _, _)| crate::services::screen::CaptureSource::Display(*i));
            self.golive_system_audio = self.local_settings.system_audio;
            // Best-effort picker thumbnails, captured off-thread.
            self.golive_thumbnails.clear();
            let thumb_sources: Vec<(String, crate::services::screen::CaptureSource)> = self
                .golive_monitors
                .iter()
                .map(|(i, _, _, _)| {
                    (
                        format!("display:{i}"),
                        crate::services::screen::CaptureSource::Display(*i),
                    )
                })
                .chain(self.golive_windows.iter().take(12).map(|t| {
                    (
                        format!("window:{t}"),
                        crate::services::screen::CaptureSource::Window(t.clone()),
                    )
                }))
                .collect();
            let rx = run_blocking(move || {
                let mut out: Vec<(String, u32, u32, Vec<u8>)> = Vec::new();
                for (key, src) in thumb_sources {
                    if let Some(f) = crate::services::screen::capture_thumbnail(&src) {
                        out.push((key, f.width, f.height, f.rgba));
                    }
                }
                Ok(out)
            });
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(thumbs)) = rx.await {
                    let _ = this.update(cx, |view, cx| {
                        for (key, w, h, rgba) in thumbs {
                            let tw = 160u32.min(w);
                            let th = ((h as u64 * tw as u64) / w.max(1) as u64).max(1) as u32;
                            let small = crate::services::screen::downscale_rgba_nearest(
                                &rgba, w, h, tw,
                            );
                            if let Some(img) = image::ImageBuffer::from_raw(tw, th, small) {
                                view.golive_thumbnails.insert(
                                    key,
                                    Arc::new(gpui::RenderImage::new(vec![image::Frame::new(img)])),
                                );
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
            self.modal = Modal::GoLive;
        }
        cx.notify();
    }

    fn begin_share(&mut self, cx: &mut Context<Self>) {
        if self.voice_channel_id.is_none() || self.sharing_screen {
            return;
        }
        self.apply_voice_settings();
        self.send_ws(
            "stream:start",
            json!({
                "resolution": self.local_settings.stream_resolution,
                "fps": self.local_settings.stream_fps,
                "maxBitrateKbps": self.local_settings.stream_bitrate_kbps,
                "codec": "H264",
                "degradationPreference": "maintain-framerate",
                "includeSystemAudio": self.golive_system_audio,
                "sourceName": match &self.golive_source {
                    Some(crate::services::screen::CaptureSource::Window(t)) => t.clone(),
                    Some(crate::services::screen::CaptureSource::Display(i)) => self
                        .golive_monitors
                        .iter()
                        .find(|(idx, _, _, _)| idx == i)
                        .map(|(_, name, _, _)| name.clone())
                        .unwrap_or_else(|| format!("Display {}", i + 1)),
                    None => "Primary Display".to_string(),
                }
            }),
            None,
        );
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::StartScreenShare {
                source: self.golive_source.clone(),
                system_audio: self.golive_system_audio,
            });
        }
        self.sharing_screen = true;
        self.modal = Modal::None;
        self.status = match &self.golive_source {
            Some(crate::services::screen::CaptureSource::Window(t)) => {
                format!("Sharing window: {t}").into()
            }
            Some(crate::services::screen::CaptureSource::Display(i)) => {
                format!("Sharing display {}", i + 1).into()
            }
            None => "Sharing your screen".into(),
        };
        cx.notify();
    }

    /// Toggle webcam publishing (720p30 H.264 direct peers; see
    /// services::camera + voice StartCamera). Server holds one
    /// streamMeta per user, so this replaces the screen meta.
    fn toggle_camera(&mut self, cx: &mut Context<Self>) {
        if self.sharing_camera {
            self.send_ws("stream:stop", Value::Null, None);
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::StopCamera);
            }
            self.sharing_camera = false;
            self.status = "Camera stopped".into();
        } else if self.voice_channel_id.is_none() {
            self.status = "Join a voice channel before using the camera".into();
        } else if self.is_stage_audience() {
            self.status = "Audience members can't use camera — ask the host to promote you".into();
        } else {
            self.apply_voice_settings();
            self.send_ws(
                "stream:start",
                json!({
                    "kind": "camera",
                    "resolution": "720p",
                    "fps": 30,
                    "maxBitrateKbps": 2500,
                    "codec": "H264",
                    "degradationPreference": "maintain-framerate",
                    "includeSystemAudio": false,
                    "sourceName": "Camera"
                }),
                None,
            );
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::StartCamera {
                    device: self.local_settings.camera_device.clone(),
                    mirror: self.local_settings.camera_mirror,
                });
            }
            self.sharing_camera = true;
            self.status = "Camera on".into();
        }
        cx.notify();
    }

    /// Toggle local MP4 clip recording of the outgoing screen share
    /// (video-only v1; saved under %APPDATA%\Unicorn\clips).
    fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        if !self.sharing_screen {
            self.status = "Start a screen share before recording a clip".into();
            cx.notify();
            return;
        }
        if let Some(tx) = &self.voice_tx {
            if self.recording {
                let _ = tx.send(VoiceCommand::StopRecording);
                self.recording = false;
                self.status = "Recording stopped — saved to clips folder".into();
            } else {
                let _ = tx.send(VoiceCommand::StartRecording);
                self.recording = true;
                self.status = "Recording…".into();
            }
        }
        cx.notify();
    }

    fn toggle_pin_message(
        &mut self,
        channel_id: String,
        message_id: String,
        pinned_now: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let target = !pinned_now;
        let mid_for_rx = message_id.clone();
        let rx = run_blocking(move || client.set_pin(&channel_id, &mid_for_rx, target));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(()) => {
                        for m in view.messages.iter_mut() {
                            if m.id == message_id {
                                m.pinned = target;
                            }
                        }
                        if !target {
                            view.pins_list.retain(|m| m.id != message_id);
                        }
                        cx.notify();
                    }
                    Err(e) => {
                        view.status = format!("Could not update pin: {e}").into();
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn open_pins(&mut self, cx: &mut Context<Self>) {
        let (Some(token), Some(channel_id)) = (self.token.clone(), self.active_channel.clone())
        else {
            return;
        };
        self.modal = Modal::Pins;
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.pins(&channel_id));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(pins) => view.pins_list = pins,
                    Err(e) => {
                        view.status = format!("Could not load pins: {e}").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_quick_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable as _;
        self.quick_selected = 0;
        self.quick_input.update(cx, |field, cx| field.clear(cx));
        self.modal = Modal::QuickSwitch;
        let handle = self.quick_input.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn quick_entries(&self, query: &str) -> Vec<QuickEntry> {
        // Prefix filters (brief §4.8): '@' people, '#' channels,
        // '*' servers. '!' is intentionally unused (reserved).
        let raw = query.trim().to_lowercase();
        let (mode, q) = match raw.chars().next() {
            Some('@') => (1u8, raw.trim_start_matches('@').to_string()),
            Some('#') => (2u8, raw.trim_start_matches('#').to_string()),
            Some('*') => (3u8, raw.trim_start_matches('*').to_string()),
            _ => (0u8, raw.clone()),
        };
        let my_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let mut out: Vec<QuickEntry> = Vec::new();
        let mut push = |out: &mut Vec<QuickEntry>, e: QuickEntry| {
            if q.is_empty()
                || e.title.to_lowercase().contains(&q)
                || e.subtitle.to_lowercase().contains(&q)
            {
                out.push(e);
            }
        };
        // Channels (default + '#' mode), active server first.
        if mode == 0 || mode == 2 {
            let mut order: Vec<usize> = Vec::new();
            if let Some(active) = self.active_server {
                if active < self.servers.len() {
                    order.push(active);
                }
            }
            for i in 0..self.servers.len() {
                if !order.contains(&i) {
                    order.push(i);
                }
            }
            'outer: for idx in order {
                let srv = &self.servers[idx];
                for c in &srv.channels {
                    if c.kind == "text" && can_view_channel(srv, &my_id, &c.id) {
                        push(
                            &mut out,
                            QuickEntry {
                                title: format!("#{}", c.name),
                                subtitle: srv.server.name.clone(),
                                server_idx: Some(idx),
                                channel_id: Some(c.id.clone()),
                                dm_peer_id: None,
                            },
                        );
                        if out.len() >= 12 {
                            break 'outer;
                        }
                    }
                }
            }
        }
        // Servers ('*' mode).
        if mode == 3 {
            for (idx, srv) in self.servers.iter().enumerate() {
                push(
                    &mut out,
                    QuickEntry {
                        title: srv.server.name.clone(),
                        subtitle: format!("{} members", srv.members.len()),
                        server_idx: Some(idx),
                        channel_id: None,
                        dm_peer_id: None,
                    },
                );
                if out.len() >= 12 {
                    break;
                }
            }
        }
        // People (default + '@' mode): DM threads, then friends not
        // already listed.
        if mode == 0 || mode == 1 {
            let mut seen: Vec<String> = Vec::new();
            if out.len() < 12 {
                for t in &self.dm_threads {
                    if seen.contains(&t.peer.id) {
                        continue;
                    }
                    seen.push(t.peer.id.clone());
                    push(
                        &mut out,
                        QuickEntry {
                            title: format!("@{}", t.peer.display_name),
                            subtitle: "Direct Message".to_string(),
                            server_idx: None,
                            channel_id: None,
                            dm_peer_id: Some(t.peer.id.clone()),
                        },
                    );
                    if out.len() >= 12 {
                        break;
                    }
                }
            }
            if out.len() < 12 {
                for f in self.friends.iter().filter(|f| f.status == "accepted") {
                    if seen.contains(&f.user.id) {
                        continue;
                    }
                    seen.push(f.user.id.clone());
                    push(
                        &mut out,
                        QuickEntry {
                            title: format!("@{}", f.user.display_name),
                            subtitle: "Direct Message".to_string(),
                            server_idx: None,
                            channel_id: None,
                            dm_peer_id: Some(f.user.id.clone()),
                        },
                    );
                    if out.len() >= 12 {
                        break;
                    }
                }
            }
        }
        out
    }

    fn activate_quick_entry(&mut self, entry: QuickEntry, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        if let Some(peer_id) = entry.dm_peer_id {
            self.open_dm_with_peer(peer_id, cx);
            return;
        }
        if entry.channel_id.is_none() {
            if let Some(idx) = entry.server_idx {
                self.select_server(idx, cx);
            }
            cx.notify();
            return;
        }
        if let (Some(idx), Some(channel_id)) = (entry.server_idx, entry.channel_id) {
            if self.active_server != Some(idx) {
                self.select_server(idx, cx);
            }
            self.select_channel(channel_id, cx);
        }
        cx.notify();
    }

    fn activate_first_quick_entry(&mut self, cx: &mut Context<Self>) {
        let query = self.quick_input.read(cx).text().to_string();
        let entries = self.quick_entries(&query);
        let ix = self.quick_selected.min(entries.len().saturating_sub(1));
        if let Some(entry) = entries.into_iter().nth(ix) {
            self.activate_quick_entry(entry, cx);
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable as _;
        self.search_input.update(cx, |field, cx| field.clear(cx));
        self.search_results.clear();
        self.search_selected = 0;
        self.modal = Modal::Search;
        let handle = self.search_input.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn submit_search(&mut self, cx: &mut Context<Self>) {
        if !self.search_results.is_empty() {
            let ix = self
                .search_selected
                .min(self.search_results.len() - 1);
            let picked = self.search_results[ix].clone();
            self.open_search_result(picked, cx);
            return;
        }
        let query = self.search_input.read(cx).text().trim().to_string();
        if query.is_empty() {
            self.search_results.clear();
            cx.notify();
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.search_messages(&query));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(results) => {
                        view.search_results = results;
                        view.search_selected = 0;
                    }
                    Err(e) => view.status = SharedString::from(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn navigate_to_channel(&mut self, channel_id: &str, cx: &mut Context<Self>) {
        // DM channel?
        if let Some(thread) = self
            .dm_threads
            .iter()
            .find(|t| t.channel_id == channel_id)
            .cloned()
        {
            self.open_dm_channel(
                thread.channel_id.clone(),
                thread.peer.id.clone(),
                thread.peer.display_name.clone(),
                cx,
            );
            return;
        }
        // Server channel: switch server first, then select.
        if let Some(idx) = self
            .servers
            .iter()
            .position(|s| s.channels.iter().any(|c| c.id == channel_id))
        {
            self.show_friends = false;
            self.active_dm = None;
            self.active_server = Some(idx);
            self.select_channel(channel_id.to_string(), cx);
        } else {
            self.status = "That channel is no longer available".into();
            cx.notify();
        }
    }

    fn open_search_result(&mut self, message: MessageDto, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        self.navigate_to_channel(&message.channel_id.clone(), cx);
        self.pending_jump = Some((message.id.clone(), message.created_at, 0));
        self.check_jump(cx);
    }

    /// Drive a pending jump-to-message: wait for loads, page older history
    /// until the target is present, then scroll it to the top + highlight.
    fn check_jump(&mut self, cx: &mut Context<Self>) {
        let Some((mid, _ts, attempts)) = self.pending_jump.clone() else {
            return;
        };
        if let Some(mi) = self.messages.iter().position(|m| m.id == mid) {
            // Child index in the scroll div: [load-older button?] + per-message
            // (date divider? + row) children before message mi.
            let mut child_ix: usize = if self.has_more_history || self.loading_older {
                1
            } else {
                0
            };
            for j in 0..mi {
                let divider = j == 0
                    || fmt_date(self.messages[j].created_at)
                        != fmt_date(self.messages[j - 1].created_at);
                child_ix += 1 + if divider { 1 } else { 0 };
            }
            self.scroll.scroll_to_top_of_item(child_ix);
            self.highlight_message = Some((mid.clone(), now_ms() + 3000));
            self.pending_jump = None;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(3100))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view
                        .highlight_message
                        .as_ref()
                        .map(|(id, _)| id == &mid)
                        .unwrap_or(false)
                    {
                        view.highlight_message = None;
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        }
        if self.loading_older {
            return; // load_older completion re-checks
        }
        if !self.messages.is_empty() && self.has_more_history && attempts < 40 {
            self.pending_jump = Some((mid, _ts, attempts + 1));
            self.load_older_messages(cx);
            return;
        }
        if self.messages.is_empty() && attempts < 40 {
            // Initial channel load still in flight; retry shortly.
            self.pending_jump = Some((mid, _ts, attempts + 1));
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                let _ = this.update(cx, |view, cx| view.check_jump(cx));
            })
            .detach();
        }
    }

    fn start_watching(&mut self, streamer_id: String, streamer_name: String, channel_id: String, cx: &mut Context<Self>) {
        self.watch_started_ms
            .entry(streamer_id.clone())
            .or_insert_with(now_ms);
        if !self.watched_users.iter().any(|u| u == &streamer_id) {
            self.send_ws(
                "stream:watch",
                json!({ "channelId": channel_id, "streamerUserId": streamer_id }),
                None,
            );
            self.watched_users.push(streamer_id.clone());
        }
        self.watching_user = Some(streamer_id.clone());
        self.watching_name = streamer_name;
        self.screen_image = self.screen_images.get(&streamer_id).cloned();
        cx.notify();
    }

    /// Remove a user from the watch list and refocus the theater. Does not
    /// send signaling — callers handle stream:unwatch / CloseScreenPeer.
    fn stop_watching_user(&mut self, uid: &str, cx: &mut Context<Self>) {
        if let Some(tx) = &self.voice_tx {
            let _ = tx.send(VoiceCommand::DropRelayScreenAudio {
                user_id: uid.to_string(),
            });
        }
        self.watch_started_ms.remove(uid);
        self.relay_rx_counts.remove(uid);
        if self.relay_requested.remove(uid) {
            if let Some(cid) = self.voice_channel_id.clone() {
                self.send_ws(
                    "relay:screen-request",
                    json!({ "streamerUserId": uid, "channelId": cid, "active": false }),
                    None,
                );
            }
        }
        self.watched_users.retain(|u| u != uid);
        self.screen_images.remove(uid);
        self.stream_frame_stamps.remove(uid);
        self.stream_bitrate_acc.remove(uid);
        self.stream_bitrates.remove(uid);
        self.peer_rtts.remove(&format!("screen:{uid}"));
        self.peer_rtts.remove(uid);
        if self.watching_user.as_deref() == Some(uid) {
            match self.watched_users.first().cloned() {
                Some(next) => {
                    self.watching_user = Some(next.clone());
                    self.watching_name = self
                        .voice_participants
                        .iter()
                        .find(|p| p.user_id == next)
                        .map(|p| p.user.display_name.clone())
                        .unwrap_or_default();
                    self.screen_image = self.screen_images.get(&next).cloned();
                }
                None => {
                    self.watching_user = None;
                    self.watching_name = String::new();
                    self.screen_image = None;
                }
            }
        }
        cx.notify();
    }

    /// User-initiated stop for the currently focused stream.
    fn stop_watching(&mut self, cx: &mut Context<Self>) {
        if let Some(uid) = self.watching_user.clone() {
            if let Some(cid) = self.voice_channel_id.clone() {
                self.send_ws(
                    "stream:unwatch",
                    json!({ "channelId": cid, "streamerUserId": uid.clone() }),
                    None,
                );
            }
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::CloseScreenPeer { user_id: uid.clone() });
            }
            self.stop_watching_user(&uid, cx);
        }
        cx.notify();
    }

    fn toggle_watch(
        &mut self,
        streamer_id: String,
        streamer_name: String,
        channel_id: String,
        cx: &mut Context<Self>,
    ) {
        if self.watched_users.iter().any(|u| u == &streamer_id) {
            self.send_ws(
                "stream:unwatch",
                json!({ "channelId": channel_id, "streamerUserId": streamer_id.clone() }),
                None,
            );
            if let Some(tx) = &self.voice_tx {
                let _ = tx.send(VoiceCommand::CloseScreenPeer {
                    user_id: streamer_id.clone(),
                });
            }
            self.stop_watching_user(&streamer_id, cx);
        } else {
            self.start_watching(streamer_id, streamer_name, channel_id, cx);
        }
    }

    fn open_server_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable as _;
        let Some(server) = self
            .active_server
            .and_then(|i| self.servers.get(i).cloned())
        else {
            return;
        };
        self.server_settings_name
            .update(cx, |field, cx| field.set_text(cx, &server.server.name));
        self.server_settings_color = server.server.icon_color.clone();
        self.server_delete_armed = false;
        self.server_settings_tab = "overview";
        self.modal = Modal::ServerSettings;
        let handle = self.server_settings_name.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn submit_server_settings(&mut self, cx: &mut Context<Self>) {
        let name = self
            .server_settings_name
            .read(cx)
            .text()
            .trim()
            .to_string();
        if !(2..=48).contains(&name.chars().count()) {
            self.status = "Server name must be 2–48 characters".into();
            cx.notify();
            return;
        }
        let Some(server_id) = self
            .active_server
            .and_then(|i| self.servers.get(i))
            .map(|s| s.server.id.clone())
        else {
            return;
        };
        let color = self.server_settings_color.clone();
        self.mutation_task(
            cx,
            move |client| client.update_server(&server_id, &name, &color),
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Server updated".into();
                view.load_servers(cx);
            },
        );
    }

    fn submit_delete_server(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self
            .active_server
            .and_then(|i| self.servers.get(i))
            .map(|s| s.server.id.clone())
        else {
            return;
        };
        // Leave voice first if we're in one of this server's channels.
        let in_this_server = self.voice_channel_id.as_ref().is_some_and(|vcid| {
            self.servers
                .iter()
                .find(|s| s.server.id == server_id)
                .map(|s| s.channels.iter().any(|c| &c.id == vcid))
                .unwrap_or(false)
        });
        if in_this_server {
            self.leave_voice(cx);
        }
        self.server_delete_armed = false;
        self.mutation_task(
            cx,
            move |client| client.delete_server(&server_id),
            |view, cx| {
                view.modal = Modal::None;
                view.status = "Server deleted".into();
                view.load_servers(cx);
            },
        );
    }

    fn open_roles(&mut self, cx: &mut Context<Self>) {
        self.editing_role_id = None;
        self.role_name_input.update(cx, |field, cx| field.clear(cx));
        self.role_color = "#5865F2".to_string();
        self.role_perms = 3;
        self.modal = Modal::Roles;
        cx.notify();
    }

    fn submit_create_role(&mut self, cx: &mut Context<Self>) {
        let name = self.role_name_input.read(cx).text().trim().to_string();
        if name.is_empty() {
            self.status = "Role name is required".into();
            cx.notify();
            return;
        }
        let Some(server_id) = self.active_server_id() else {
            return;
        };
        let color = self.role_color.clone();
        let perms = self.role_perms;
        if let Some(role_id) = self.editing_role_id.clone() {
            self.mutation_task(
                cx,
                move |client| {
                    client
                        .update_role(&server_id, &role_id, &name, &color, perms)
                        .map(|_| ())
                },
                |view, cx| {
                    view.editing_role_id = None;
                    view.role_name_input.update(cx, |field, cx| field.clear(cx));
                    view.status = "Role updated".into();
                    view.load_servers(cx);
                },
            );
            return;
        }
        self.mutation_task(
            cx,
            move |client| {
                client
                    .create_role(&server_id, &name, &color, perms)
                    .map(|_| ())
            },
            |view, cx| {
                view.role_name_input.update(cx, |field, cx| field.clear(cx));
                view.status = "Role created".into();
                view.load_servers(cx);
            },
        );
    }

    fn delete_role(&mut self, role_id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.active_server_id() else {
            return;
        };
        self.mutation_task(
            cx,
            move |client| client.delete_role(&server_id, &role_id),
            |view, cx| {
                view.status = "Role deleted".into();
                view.load_servers(cx);
            },
        );
    }

    fn toggle_member_role(&mut self, user_id: String, role_id: String, cx: &mut Context<Self>) {
        let Some(server_id) = self.active_server_id() else {
            return;
        };
        let mut current: Vec<String> = self
            .active_server
            .and_then(|i| self.servers.get(i))
            .and_then(|s| s.member_roles.get(&user_id).cloned())
            .unwrap_or_default();
        if let Some(pos) = current.iter().position(|id| *id == role_id) {
            current.remove(pos);
        } else {
            current.push(role_id);
        }
        self.mutation_task(
            cx,
            move |client| client.set_member_roles(&server_id, &user_id, &current),
            |view, cx| {
                view.load_servers(cx);
            },
        );
    }

    fn load_servers(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        // Stale-while-revalidate: paint cached servers instantly when we
        // have none yet; the REST response below overwrites them.
        if self.servers.is_empty() {
            let rx = run_blocking(move || Ok(crate::services::store::load_servers()));
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(cached)) = rx.await {
                    if !cached.is_empty() {
                        let _ = this.update(cx, |view, cx| {
                            if view.servers.is_empty() {
                                view.servers = cached;
                                if view.active_server.is_none() {
                                    view.active_server = Some(0);
                                }
                                cx.notify();
                            }
                        });
                    }
                }
            })
            .detach();
        }
        if !self.server_ice_checked {
            self.server_ice_checked = true;
            let ice_client = ApiClient::new(self.base_url.clone(), Some(token.clone()));
            let ice_rx = run_blocking(move || ice_client.server_ice());
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(servers)) = ice_rx.await {
                    if !servers.is_empty() {
                        let _ = this.update(cx, |view, cx| {
                            view.server_ice = servers;
                            view.apply_voice_settings();
                            cx.notify();
                        });
                    }
                }
            })
            .detach();
        }
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.servers());
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok((servers, counts, voices)) => {
                        let status_text = view.status.to_string();
                        if status_text.starts_with("Could not load servers")
                            || status_text.starts_with("Connection lost")
                        {
                            view.status = "Reconnected".into();
                        }
                        view.voice_counts = counts;
                        view.channel_participants = voices;
                        {
                            let cache_list = servers.clone();
                            let crx = run_blocking(move || {
                                crate::services::store::cache_servers(&cache_list)
                            });
                            cx.spawn(async move |_, _| {
                                let _ = crx.await;
                            })
                            .detach();
                        }
                        let prev_server_id = view
                            .active_server
                            .and_then(|i| view.servers.get(i))
                            .map(|s| s.server.id.clone());
                        let prev_channel = view.active_channel.clone();
                        view.servers_loaded = true;
                        view.servers = servers;
                        view.active_server = prev_server_id
                            .and_then(|id| {
                                view.servers.iter().position(|s| s.server.id == id)
                            })
                            .or(if view.servers.is_empty() {
                                None
                            } else {
                                Some(0)
                            });
                        // Keep the open DM untouched; otherwise preserve the
                        // active text channel when it still exists.
                        if view.active_dm.is_none() {
                            let my_id = view
                                .user
                                .as_ref()
                                .map(|u| u.id.clone())
                                .unwrap_or_default();
                            let next_channel = view
                                .active_server
                                .and_then(|i| view.servers.get(i))
                                .and_then(|s| {
                                    prev_channel
                                        .as_ref()
                                        .filter(|id| {
                                            s.channels.iter().any(|c| {
                                                &c.id == *id
                                                    && can_view_channel(s, &my_id, &c.id)
                                            })
                                        })
                                        .cloned()
                                        .or_else(|| {
                                            s.channels
                                                .iter()
                                                .find(|c| {
                                                    c.kind == "text"
                                                        && can_view_channel(s, &my_id, &c.id)
                                                })
                                                .map(|c| c.id.clone())
                                        })
                                });
                            if next_channel != prev_channel {
                                if let Some(cid) = next_channel {
                                    view.active_channel = Some(cid.clone());
                                    view.send_ws("channel:join", json!(cid), None);
                                    view.load_messages(cx);
                                }
                            } else if let Some(cid) = &next_channel {
                                view.unread_counts.remove(cid);
                            }
                        }
                    }
                    Err(e) => {
                        view.servers_loaded = true;
                        view.status = format!("Could not load servers: {e}").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_messages(&mut self, cx: &mut Context<Self>) {
        let (Some(token), Some(channel_id)) = (self.token.clone(), self.active_channel.clone())
        else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.messages(&channel_id));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(messages) => {
                        view.has_more_history = messages.len() >= 80;
                        view.loading_older = false;
                        {
                            let cache_list = messages.clone();
                            let crx = run_blocking(move || {
                                crate::services::store::cache_messages(&cache_list)
                            });
                            cx.spawn(async move |_, _| {
                                let _ = crx.await;
                            })
                            .detach();
                        }
                        view.messages = messages;
                        if view.pending_jump.is_some() {
                            view.check_jump(cx);
                        } else {
                            view.scroll.scroll_to_bottom();
                        }
                    }
                    Err(e) => {
                        view.status = format!("Could not load messages: {e}").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_older_messages(&mut self, cx: &mut Context<Self>) {
        if self.loading_older || !self.has_more_history {
            return;
        }
        let (Some(token), Some(channel_id), Some(first)) = (
            self.token.clone(),
            self.active_channel.clone(),
            self.messages.first().cloned(),
        ) else {
            return;
        };
        self.loading_older = true;
        // +1 so a same-timestamp boundary message is re-fetched and deduped
        // rather than skipped by the server's strict < cursor.
        let before_ts = first.created_at + 1;
        let old_offset_y = self.scroll.offset().y;
        let old_max_y = self.scroll.max_offset().y;
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.messages_before(&channel_id, before_ts, 50));
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                view.loading_older = false;
                match result {
                    Ok(older) => {
                        if older.is_empty() {
                            view.has_more_history = false;
                        } else {
                            let existing: std::collections::HashSet<&str> =
                                view.messages.iter().map(|m| m.id.as_str()).collect();
                            let fresh: Vec<_> = older
                                .into_iter()
                                .filter(|m| !existing.contains(m.id.as_str()))
                                .collect();
                            if fresh.is_empty() {
                                view.has_more_history = false;
                            } else {
                                let fetched = fresh.len();
                                let mut merged = fresh;
                                merged.extend(view.messages.drain(..));
                                view.messages = merged;
                                view.has_more_history = fetched >= 50;
                                if view.pending_jump.is_some() {
                                    view.check_jump(cx);
                                }
                                // Compensate the prepend so the reading
                                // position stays put (offset grows negative
                                // downwards; added height pushes it further).
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(300))
                                        .await;
                                    let _ = this.update(cx, |view, cx| {
                                        let delta = view.scroll.max_offset().y - old_max_y;
                                        let cur = view.scroll.offset();
                                        // Only adjust if the user hasn't scrolled
                                        // away from where the fetch started.
                                        if delta > px(0.0)
                                            && view.pending_jump.is_none()
                                            && (cur.y - old_offset_y).abs() < px(250.0)
                                        {
                                            view.scroll.set_offset(gpui::point(
                                                cur.x,
                                                old_offset_y - delta,
                                            ));
                                        }
                                        cx.notify();
                                    });
                                })
                                .detach();
                            }
                        }
                    }
                    Err(e) => {
                        view.status = format!("Could not load older messages: {e}").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_server(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.show_friends = false;
        self.active_dm = None;
        self.active_server = Some(idx);
        let my_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let channel_id = self.servers.get(idx).and_then(|server| {
            server.channels.iter()
                .find(|channel| channel.kind == "text" && can_view_channel(server, &my_id, &channel.id))
                .map(|channel| channel.id.clone())
        });
        if let Some(channel_id) = channel_id {
            self.select_channel(channel_id, cx);
        } else {
            self.stash_draft(cx);
            self.record_last_read(cx);
            if let Some(previous) = self.active_channel.take() {
                self.send_ws("channel:leave", json!(previous), None);
            }
            self.messages.clear();
            self.typing.clear();
            self.pending_attachments.clear();
            self.pending_jump = None;
            self.reset_composer("Select a channel", cx);
            cx.notify();
        }
    }

    fn record_last_read(&mut self, cx: &mut Context<Self>) {
        if let Some(cid) = self.active_channel.clone() {
            if let Some(last) = self.messages.last() {
                let last_id = last.id.clone();
                let last_ts = last.created_at;
                self.last_read_ids.insert(cid.clone(), last_id);
                let rx = run_blocking(move || {
                    crate::services::store::set_read_state(&cid, last_ts)
                });
                cx.spawn(async move |_, _| {
                    let _ = rx.await;
                })
                .detach();
            }
        }
    }

    fn select_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        self.stash_draft(cx);
        self.pending_jump = None;
        self.record_last_read(cx);
        let prev_channel = self.active_channel.clone();
        if let Some(prev) = prev_channel {
            if prev != channel_id {
                self.send_ws("channel:leave", json!(prev), None);
            }
        }
        self.active_channel = Some(channel_id.clone());
        self.unread_counts.remove(&channel_id);
        self.mention_counts.remove(&channel_id);
        let placeholder = self
            .servers
            .iter()
            .flat_map(|s| s.channels.iter())
            .find(|c| c.id == channel_id)
            .map(|c| format!("Message #{}", c.name))
            .unwrap_or_else(|| "Message…".to_string());
        self.reset_composer(&placeholder, cx);
        self.messages.clear();
        self.typing.clear();
        self.pending_attachments.clear();
        self.send_ws("channel:join", json!(channel_id), None);
        self.load_messages(cx);
        cx.notify();
    }

    fn logout(&mut self, cx: &mut Context<Self>) {
        if let Some(tx) = self.voice_tx.take() {
            let _ = tx.send(VoiceCommand::Close);
        }
        self.voice_channel_id = None;
        self.pending_voice_channel = None;
        self.voice_participants.clear();
        if let Some(tx) = self.ws_commands.take() {
            let _ = tx.send(WsCommand::Close);
        }
        self.typing.clear();
        cx.delete_credentials(&self.base_url).detach_and_log_err(cx);
        self.token = None;
        self.user = None;
        self.servers.clear();
        self.messages.clear();
        self.active_server = None;
        self.active_channel = None;
        self.screen = Screen::Connect;
        cx.notify();
    }

    fn modal_primary_button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        handler: fn(&mut Self, &mut Context<Self>),
    ) -> impl IntoElement {
        div()
            .id(id)
            .rounded_md()
            .px_4()
            .py_2()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .bg(rgb(theme::accent()))
            .text_color(gpui::white())
            .hover(|s| s.bg(rgb(theme::accent_hover())))
            .on_click(cx.listener(move |this, _, _, cx| handler(this, cx)))
            .child(label)
    }

    fn modal_cancel_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("modal-cancel")
            .rounded_md()
            .px_4()
            .py_2()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .text_color(rgb(theme::text_muted()))
            .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(rgb(theme::text_body())))
            .on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))
            .child("Cancel")
    }

    fn profile_card(&self, user: &UserDto) -> impl IntoElement {
        let color = parse_hex_color(&user.avatar_color);
        let media_url = |value: &str| {
            if value.starts_with("http://") || value.starts_with("https://") {
                value.to_string()
            } else {
                format!("{}{}", self.base_url.trim_end_matches('/'), value)
            }
        };
        let avatar = user.avatar_url.as_deref().filter(|url| !url.is_empty()).map(media_url);
        let banner = user.banner_url.as_deref().filter(|url| !url.is_empty()).map(media_url);
        let mutual = self.servers.iter().filter(|server| {
            server.members.iter().any(|member| member.id == user.id)
                && self.user.as_ref().is_some_and(|me| server.members.iter().any(|member| member.id == me.id))
        }).count();
        let role = self.servers.iter().find_map(|server| top_role(server, &user.id));
        let voice = self.servers.iter().flat_map(|server| {
            server.channels.iter().filter(|channel| {
                self.user.as_ref().is_some_and(|me| can_view_channel(server, &me.id, &channel.id))
            })
        }).find(|channel| {
            let occupants = if self.voice_channel_id.as_ref() == Some(&channel.id) {
                Some(&self.voice_participants)
            } else {
                self.channel_participants.get(&channel.id)
            };
            occupants.is_some_and(|members| members.iter().any(|member| member.user_id == user.id))
        });
        div().flex().flex_col().overflow_hidden().rounded_xl()
            .border_1().border_color(theme::surface_edge()).bg(theme::raised_background())
            .child(div().h(px(96.0)).flex_none().overflow_hidden()
                .bg(gpui::linear_gradient(
                    135.0,
                    gpui::linear_color_stop(gpui::rgba((color << 8) | 0xD0), 0.0),
                    gpui::linear_color_stop(rgb(theme::bg_rail()), 1.0),
                ))
                .when_some(banner, |surface, url| {
                    surface.child(gpui::img(url).size_full().object_fit(gpui::ObjectFit::Cover))
                }))
            .child(div().relative().flex().flex_col().gap_3().px_4().pb_4().mt(px(-29.0))
                .child(div().flex().items_end().gap_2()
                    .child(div().size(px(68.0)).flex_none().rounded_full().border_2()
                        .border_color(theme::surface_edge()).bg(rgb(theme::bg_rail()))
                        .flex().items_center().justify_center()
                        .child(avatar_with_status(avatar, &user.display_name, color, 60.0, theme::bg_rail(), &user.presence)))
                    .child(div().mb_1().rounded_full().px_2().py_1().text_xs()
                        .bg(theme::pane_background(theme::bg_input()))
                        .text_color(rgb(presence_color(&user.presence)))
                        .child(presence_label(&user.presence))))
                .child(div().flex().flex_col().gap_1()
                    .child(div().text_xl().font_weight(FontWeight::BOLD)
                        .text_color(rgb(theme::text_primary())).child(user.display_name.clone()))
                    .child(div().text_sm().text_color(rgb(theme::text_muted())).child(format!("@{}", user.username))))
                .when(!user.status_text.is_empty() || voice.is_some(), |card| {
                    card.child(div().flex().flex_col().gap_1().rounded_lg().p_3()
                        .bg(theme::pane_background(theme::bg_input()))
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text_muted())).child("Activity"))
                        .when(!user.status_text.is_empty(), |activity| {
                            activity.child(div().text_sm().text_color(rgb(theme::text_body())).child(user.status_text.clone()))
                        })
                        .when_some(voice, |activity, channel| {
                            activity.child(div().text_sm().text_color(rgb(theme::text_body()))
                                .child(format!("In voice · {}", channel.name)))
                        }))
                })
                .child(div().flex().flex_col().gap_1().border_t_1().border_color(theme::divider()).pt_3()
                    .text_xs().text_color(rgb(theme::text_muted()))
                    .when(user.created_at > 0, |details| details.child(format!("Member since {}", fmt_date(user.created_at))))
                    .when(mutual > 0, |details| {
                        details.child(if mutual == 1 { "1 mutual server".to_string() } else { format!("{mutual} mutual servers") })
                    })
                    .when_some(role, |details, role| {
                        details.child(div().text_color(rgb(theme::link_color())).child(role.name.clone()))
                    })))
    }

    fn render_server_settings(&self, cx: &mut Context<Self>, window: &Window) -> gpui::Div {
        let Some(server) = self.active_server.and_then(|index| self.servers.get(index)) else {
            return div();
        };
        let owner = self
            .user
            .as_ref()
            .is_some_and(|user| user.id == server.server.owner_id);
        let permissions = self
            .user
            .as_ref()
            .map_or(0, |user| effective_perms(server, &user.id, None));
        let heading = |title: &'static str| {
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text_primary()))
                .child(title)
        };
        let description = |text: &'static str| {
            div()
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(text)
        };
        let row = || {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(theme::pane_background(theme::bg_input()))
        };
        let action = |id: &'static str, label: &'static str| {
            crate::components::buttons::primary_btn(id, label)
                .text_sm()
                .flex_none()
        };
        let content = match self.server_settings_tab {
            "channels" => div().flex().flex_col().gap_2()
                .child(heading("Channels"))
                .child(description("Edit channel details, slowmode, access, and permissions."))
                .when(permissions & 16 != 0, |pane| pane.child(
                    action("server-settings-create-channel", "Create channel")
                        .on_click(cx.listener(|this, _, _, cx| this.open_create_channel(cx)))))
                .children(server.channels.iter().filter(|channel| {
                    self.user.as_ref().is_some_and(|user| can_view_channel(server, &user.id, &channel.id))
                }).map(|channel| {
                    let id = channel.id.clone();
                    let text = channel.kind == "text";
                    row().child(icon(if text { "hash" } else { "volume-2" }, 16.0, theme::text_muted()))
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(channel.name.clone()))
                        .when(channel.is_locked, |item| item.child(div().text_xs().text_color(rgb(theme::text_muted())).child("Locked")))
                        .when(owner || (text && permissions & 16 != 0), |item| item.child(
                            crate::components::buttons::primary_btn(&format!("server-settings-channel-{id}"), "Edit")
                                .text_xs().on_click(cx.listener(move |this, _, _, cx| this.open_rename_channel(id.clone(), cx)))))
                })),
            "members" => div().flex().flex_col().gap_2()
                .child(heading("Members & roles"))
                .child(description("Manage permission groups and open member profiles to review their roles."))
                .child(action("server-settings-roles", "Manage roles")
                    .on_click(cx.listener(|this, _, _, cx| this.open_roles(cx))))
                .children(server.members.iter().map(|member| {
                    let user = member.clone();
                    let role = top_role(server, &member.id);
                    row().child(div().flex_1().min_w_0().truncate().text_sm().child(member.display_name.clone()))
                        .when_some(role, |item, role| item.child(div().text_xs().text_color(rgb(theme::text_muted())).child(role.name.clone())))
                        .child(crate::components::buttons::primary_btn(&format!("server-settings-member-{}", member.id), "Profile")
                            .text_xs().on_click(cx.listener(move |this, _, _, cx| this.open_profile(user.clone(), cx))))
                })),
            "invites" => {
                let code = server.server.invite_code.clone();
                div().flex().flex_col().gap_3()
                    .child(heading("Invites"))
                    .child(description("Share the current invite code or open the invite panel for connection links."))
                    .when(!code.is_empty(), |pane| pane.child(row()
                        .child(div().flex_1().min_w_0().truncate().font_family("Consolas").child(code.clone()))
                        .child(action("server-settings-invite-copy", "Copy code")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.clone()));
                                this.status = "Invite code copied".into();
                                cx.notify();
                            })))))
                    .child(action("server-settings-invite-open", "Open invite panel")
                        .on_click(cx.listener(|this, _, _, cx| this.open_invite(cx))))
            }
            "danger" if owner =>                         div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(theme::red()))
                            .bg(rgb(theme::bg_sidebar()))
                            .p_3()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::red()))
                                    .child("DANGER ZONE"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child("Deleting this server permanently removes every channel, message, and member role. This cannot be undone."),
                            )
                            .child(
                                div()
                                    .id("server-delete-btn")
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .bg(rgb(theme::red()))
                                    .text_color(gpui::white())
                                    .hover(|s| s.bg(rgb(theme::red_hover())))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.server_delete_armed {
                                            this.submit_delete_server(cx);
                                        } else {
                                            this.server_delete_armed = true;
                                            cx.notify();
                                        }
                                    }))
                                    .child(if self.server_delete_armed {
                                        "Confirm delete permanently"
                                    } else {
                                        "Delete Server"
                                    }),
                            ),
            _ => div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("SERVER NAME"),
                    )
                    .child(self.server_settings_name.clone())
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("ICON COLOR"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children(
                                ["#5865F2", "#EB459E", "#FEE75C", "#57F287", "#ED4245", "#FAA61A", "#9B59B6", "#1ABC9C"]
                                    .iter()
                                    .map(|c| {
                                        let c = *c;
                                        let selected = self.server_settings_color == c;
                                        div()
                                            .id(format!("srvset-swatch-{c}"))
                                            .size(px(28.0))
                                            .rounded_2xl()
                                            .cursor_pointer()
                                            .bg(rgb(parse_hex_color(c)))
                                            .when(selected, |b| {
                                                b.border_3().border_color(gpui::white())
                                            })
                                            .when(!selected, |b| {
                                                b.border_3().border_color(rgb(theme::bg_elevated()))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.server_settings_color = c.to_string();
                                                cx.notify();
                                            }))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-server-settings-save",
                                "Save Server",
                                cx,
                                Self::submit_server_settings,
                            )),
                    ),
        };
        div()
            .flex()
            .gap_4()
            .text_color(rgb(theme::text_body()))
            .child(
                div()
                    .w(px(156.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pr_3()
                    .border_r_1()
                    .border_color(theme::divider())
                    .child(
                        div()
                            .mb_2()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text_primary()))
                            .child(server.server.name.clone()),
                    )
                    .children(
                        [
                            ("overview", "Overview"),
                            ("channels", "Channels"),
                            ("members", "Members & roles"),
                            ("invites", "Invites"),
                            ("danger", "Danger zone"),
                        ]
                        .into_iter()
                        .filter(|(key, _)| *key != "danger" || owner)
                        .map(|(key, label)| {
                            div()
                                .id(format!("server-settings-tab-{key}"))
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .text_sm()
                                .cursor_pointer()
                                .when(self.server_settings_tab == key, |tab| {
                                    tab.bg(rgb(theme::bg_active()))
                                })
                                .hover(|style| style.bg(rgb(theme::bg_hover())))
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.server_settings_tab = key;
                                    this.server_delete_armed = false;
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .id("server-settings-content")
                    .flex_1()
                    .min_w_0()
                    .h((window.viewport_size().height - px(118.0)).clamp(px(280.0), px(450.0)))
                    .overflow_y_scroll()
                    .pr_2()
                    .child(content),
            )
    }

    fn render_modal(&mut self, cx: &mut Context<Self>, window: &Window) -> impl IntoElement {
        let (title, body): (&str, gpui::Div) = match self.modal {
            Modal::CreateServer => (
                "Create a server",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.server_name_input.clone())
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("ICON COLOR"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children(
                                ["#5865F2", "#EB459E", "#FEE75C", "#57F287", "#ED4245", "#FAA61A", "#9B59B6", "#1ABC9C"]
                                    .iter()
                                    .map(|c| {
                                        let c = *c;
                                        let selected = self.create_icon_color == c;
                                        div()
                                            .id(format!("srv-swatch-{c}"))
                                            .size(px(28.0))
                                            .rounded_2xl()
                                            .cursor_pointer()
                                            .bg(rgb(parse_hex_color(c)))
                                            .when(selected, |b| {
                                                b.border_3().border_color(gpui::white())
                                            })
                                            .when(!selected, |b| {
                                                b.border_3().border_color(rgb(theme::bg_elevated()))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.create_icon_color = c.to_string();
                                                cx.notify();
                                            }))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-create-server-confirm",
                                "Create",
                                cx,
                                Self::submit_create_server,
                            )),
                    ),
            ),
            Modal::JoinServer => (
                "Join a server",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.invite_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-join-server-confirm",
                                "Join",
                                cx,
                                Self::submit_join_server,
                            )),
                    ),
            ),
            Modal::CreateChannel => (
                if self.editing_channel.is_some() {
                    "Channel Settings"
                } else {
                    "New channel"
                },
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.channel_name_input.clone())
                    .when(self.editing_channel.is_none(), |d| {
                        d.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                div()
                                    .id("channel-kind-text")
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .when(self.new_channel_kind == "text", |b| {
                                        b.bg(rgb(theme::accent())).text_color(gpui::white())
                                    })
                                    .when(self.new_channel_kind != "text", |b| {
                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_channel_kind = "text".to_string();
                                        cx.notify();
                                    }))
                                    .child("# Text"),
                            )
                            .child(
                                div()
                                    .id("channel-kind-voice")
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .when(self.new_channel_kind == "voice", |b| {
                                        b.bg(rgb(theme::accent())).text_color(gpui::white())
                                    })
                                    .when(self.new_channel_kind != "voice", |b| {
                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_channel_kind = "voice".to_string();
                                        cx.notify();
                                    }))
                                    .child("🔊 Voice"),
                            ),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("SLOWMODE"),
                    )
                    .child(self.slowmode_input.clone())
                    .when(
                        self.editing_channel.is_some() || self.new_channel_kind == "text",
                        |d| {
                            d.child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::text_faint()))
                                    .child("TOPIC"),
                            )
                            .child(self.channel_topic_input.clone())
                        },
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("CATEGORY"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(
                                std::iter::once({
                                    let selected_none = self.create_category_id.is_none();
                                    div()
                                        .id("chan-cat-none")
                                        .rounded_md()
                                        .px_3()
                                        .py_1()
                                        .text_sm()
                                        .cursor_pointer()
                                        .when(selected_none, |b| {
                                            b.bg(rgb(theme::accent())).text_color(gpui::white())
                                        })
                                        .when(!selected_none, |b| {
                                            b.bg(rgb(theme::bg_main()))
                                                .text_color(rgb(theme::text_muted()))
                                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.create_category_id = None;
                                            cx.notify();
                                        }))
                                        .child("None")
                                })
                                .chain(
                                    self.active_server
                                        .and_then(|i| self.servers.get(i))
                                        .map(|srv| srv.categories.clone())
                                        .unwrap_or_default()
                                        .iter()
                                        .map(|cat| {
                                            let cid = cat.id.clone();
                                            let cname = cat.name.clone();
                                            let selected = self.create_category_id.as_deref()
                                                == Some(cid.as_str());
                                            div()
                                                .id(format!("chan-cat-{cid}"))
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .text_sm()
                                                .cursor_pointer()
                                                .when(selected, |b| {
                                                    b.bg(rgb(theme::accent()))
                                                        .text_color(gpui::white())
                                                })
                                                .when(!selected, |b| {
                                                    b.bg(rgb(theme::bg_main()))
                                                        .text_color(rgb(theme::text_muted()))
                                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.create_category_id = Some(cid.clone());
                                                    cx.notify();
                                                }))
                                                .child(cname)
                                        }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                div()
                                    .id("create-stage-toggle")
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .when(self.create_is_stage, |b| {
                                        b.bg(rgb(theme::accent())).text_color(gpui::white())
                                    })
                                    .when(!self.create_is_stage, |b| {
                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.create_is_stage = !this.create_is_stage;
                                        cx.notify();
                                    }))
                                    .child("🎤 Stage (voice)"),
                            )
                            .child(
                                div()
                                    .id("create-lock-toggle")
                                    .rounded_md()
                                    .px_3()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .when(self.create_locked, |b| {
                                        b.bg(rgb(theme::red())).text_color(gpui::white())
                                    })
                                    .when(!self.create_locked, |b| {
                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.create_locked = !this.create_locked;
                                        cx.notify();
                                    }))
                                    .child("🔒 Locked"),
                            ),
                    )
                    .when(self.editing_channel.is_some(), |d| {
                        let detail = self
                            .active_server
                            .and_then(|i| self.servers.get(i))
                            .cloned();
                        let channel_id = self.editing_channel.clone().unwrap_or_default();
                        let overrides: Vec<crate::services::api::ChannelOverrideDto> = detail
                            .as_ref()
                            .map(|srv| srv.channel_overrides.clone())
                            .unwrap_or_default();
                        let roles: Vec<RoleDto> = detail
                            .as_ref()
                            .map(|srv| srv.roles.clone())
                            .unwrap_or_default();
                        let bits: [(i64, &str); 6] =
                            [(1, "V"), (2, "S"), (4, "C"), (8, "St"), (16, "MC"), (32, "MS")];
                        d.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(theme::text_faint()))
                                .child("PERMISSIONS BY ROLE — click a cell: inherit → allow → deny"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(div().w(px(96.0)).flex_none())
                                .children(bits.iter().map(|(_, label)| {
                                    div()
                                        .w(px(30.0))
                                        .flex_none()
                                        .text_center()
                                        .text_xs()
                                        .text_color(rgb(theme::text_faint()))
                                        .child(*label)
                                })),
                        )
                        .children(roles.iter().map(|role| {
                            let rid = role.id.clone();
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .w(px(96.0))
                                        .flex_none()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(theme::text_body()))
                                        .child(role.name.clone()),
                                )
                                .children(bits.iter().map(|(bit, _)| {
                                    let bit = *bit;
                                    let current = overrides
                                        .iter()
                                        .find(|o| {
                                            o.channel_id == channel_id
                                                && o.role_id == rid
                                                && o.permission == bit
                                        })
                                        .map(|o| o.allowed);
                                    let (bg, fg, sym) = match current {
                                        None => (theme::bg_main(), theme::text_faint(), "—"),
                                        Some(true) => (theme::green(), 0xFFFFFF, "✓"),
                                        Some(false) => (theme::red(), 0xFFFFFF, "✕"),
                                    };
                                    let cid_cell = channel_id.clone();
                                    let rid_cell = rid.clone();
                                    div()
                                        .id(format!("ovr-{rid}-{bit}"))
                                        .w(px(30.0))
                                        .flex_none()
                                        .text_center()
                                        .rounded_sm()
                                        .py_0()
                                        .text_xs()
                                        .font_weight(FontWeight::BOLD)
                                        .cursor_pointer()
                                        .bg(rgb(bg))
                                        .text_color(rgb(fg))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let next: Option<bool> = match current {
                                                None => Some(true),
                                                Some(true) => Some(false),
                                                Some(false) => None,
                                            };
                                            let cid2 = cid_cell.clone();
                                            let rid2 = rid_cell.clone();
                                            this.mutation_task(
                                                cx,
                                                move |client| {
                                                    client.set_channel_permission(
                                                        &cid2,
                                                        &rid2,
                                                        bit,
                                                        next,
                                                    )
                                                },
                                                |view, cx| view.load_servers(cx),
                                            );
                                        }))
                                        .child(sym)
                                }))
                        }))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-create-channel-confirm",
                                if self.editing_channel.is_some() {
                                    "Save"
                                } else {
                                    "Create Channel"
                                },
                                cx,
                                Self::submit_create_channel,
                            )),
                    ),
            ),
            Modal::Settings => (
                match self.settings_tab.as_str() {
                    "appearance" => "Appearance",
                    "voice" => "Voice & Audio",
                    "stream" => "Streaming Defaults (Free & Unlocked)",
                    "network" => "Local Host & P2P Network",
                    _ => "My Profile",
                },
                {
                    let label = |text: &str| {
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child(text.to_string())
                    };
                    let banner_text = self
                        .settings_banner_input
                        .read(cx)
                        .text()
                        .trim()
                        .to_string();
                    let avatar_text = self
                        .settings_avatar_input
                        .read(cx)
                        .text()
                        .trim()
                        .to_string();
                    let media_url = |u: &str| {
                        if u.starts_with("http") {
                            u.to_string()
                        } else {
                            format!("{}{}", self.base_url.trim_end_matches('/'), u)
                        }
                    };
                    let banner_preview = if banner_text.is_empty() {
                        div()
                            .flex_none()
                            .h(px(84.0))
                            .w_full()
                            .rounded_lg()
                            .overflow_hidden()
                            .bg(rgb(theme::bg_main()))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child("No banner set")
                            .into_any()
                    } else {
                        div()
                            .flex_none()
                            .h(px(84.0))
                            .w_full()
                            .rounded_lg()
                            .overflow_hidden()
                            .bg(rgb(theme::bg_main()))
                            .child(gpui::img(media_url(&banner_text)).size_full())
                            .into_any()
                    };
                    let avatar_preview_url = if !avatar_text.is_empty() {
                        avatar_text.clone()
                    } else {
                        self.user
                            .as_ref()
                            .and_then(|u| u.avatar_url.clone())
                            .unwrap_or_default()
                    };
                    let avatar_preview = div()
                        .size(px(56.0))
                        .flex_none()
                        .rounded_2xl()
                        .overflow_hidden()
                        .bg(rgb(parse_hex_color(
                            &self.settings_avatar_color,
                        )))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(gpui::white())
                        .child(
                            if avatar_preview_url.is_empty() {
                                div()
                                    .child(
                                        self.user
                                            .as_ref()
                                            .map(|u| {
                                                u.display_name
                                                    .chars()
                                                    .next()
                                                    .map(|c| c.to_string())
                                                    .unwrap_or_else(|| "?".to_string())
                                            })
                                            .unwrap_or_else(|| "?".to_string()),
                                    )
                                    .into_any()
                            } else {
                                gpui::img(media_url(&avatar_preview_url))
                                    .size_full()
                                    .into_any()
                            },
                        );
                    let mut content = div()
                        .id("settings-scroll")
                        .flex_1()
                        .min_w_0()
                        .h((window.viewport_size().height - px(108.0)).clamp(px(280.0), px(540.0)))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .pr_2();
                    if self.settings_tab == "profile" {
                        content = content
                            .child(label("PROFILE BANNER"))
                            .child(banner_preview)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(self.settings_small_btn(cx, "settings-upload-banner", "Upload Banner", true, |this, cx| {
                                        this.pick_and_upload(cx, true);
                                    }))
                                    .when(!banner_text.is_empty(), |d| {
                                        d.child(self.settings_small_btn(cx, "settings-remove-banner", "Remove", false, |this, cx| {
                                            let input = this.settings_banner_input.clone();
                                            input.update(cx, |f, cx| f.set_text(cx, ""));
                                            cx.notify();
                                        }))
                                    }),
                            )
                            .child(label("AVATAR"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(avatar_preview)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(self.settings_small_btn(cx, "settings-upload-avatar", "Upload Avatar", true, |this, cx| {
                                                this.pick_and_upload(cx, false);
                                            }))
                                            .when(!avatar_text.is_empty(), |d| {
                                                d.child(self.settings_small_btn(cx, "settings-remove-avatar", "Remove", false, |this, cx| {
                                                    let input = this.settings_avatar_input.clone();
                                                    input.update(cx, |f, cx| f.set_text(cx, ""));
                                                    cx.notify();
                                                }))
                                            }),
                                    ),
                            )
                            .child(label("DISPLAY NAME"))
                            .child(self.settings_name_input.clone())
                            .child(label("STATUS TEXT"))
                            .child(self.settings_status_input.clone())
                            .child(label("AVATAR COLOR"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .children(
                                        ["#5865F2", "#EB459E", "#FEE75C", "#57F287", "#ED4245", "#FAA61A", "#9B59B6", "#1ABC9C"]
                                            .iter()
                                            .map(|c| {
                                                let c = *c;
                                                let selected = self.settings_avatar_color == c;
                                                div()
                                                    .id(format!("swatch-{c}"))
                                                    .size(px(28.0))
                                                    .rounded_2xl()
                                                    .cursor_pointer()
                                                    .bg(rgb(parse_hex_color(c)))
                                                    .when(selected, |b| {
                                                        b.border_3().border_color(gpui::white())
                                                    })
                                                    .when(!selected, |b| {
                                                        b.border_3().border_color(rgb(theme::bg_elevated()))
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.settings_avatar_color = c.to_string();
                                                        cx.notify();
                                                    }))
                                            }),
                                    ),
                            )
                            .child(label("AVATAR URL"))
                            .child(self.settings_avatar_input.clone())
                            .child(label("BANNER URL"))
                            .child(self.settings_banner_input.clone())
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-notif",
                                    "In-App Notifications",
                                    "Toast popups for new messages and calls",
                                    PrefToggle::Notifications,
                                ),
                            )
                            .child(label("PRESENCE"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .children(["online", "idle", "dnd", "invisible"].iter().map(|p| {
                                        let selected = self.settings_presence == *p;
                                        let value = p.to_string();
                                        div()
                                            .id(format!("presence-{p}"))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .rounded_md()
                                            .px_3()
                                            .py_2()
                                            .text_sm()
                                            .cursor_pointer()
                                            .when(selected, |b| {
                                                b.bg(rgb(theme::accent())).text_color(gpui::white())
                                            })
                                            .when(!selected, |b| {
                                                b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings_presence = value.clone();
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .size(px(8.0))
                                                    .rounded_2xl()
                                                    .bg(rgb(presence_color(p))),
                                            )
                                            .child(match *p {
                                                "online" => "Online",
                                                "idle" => "Idle",
                                                "dnd" => "Do Not Disturb",
                                                _ => "Invisible",
                                            })
                                    }))
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_end()
                                    .items_center()
                                    .gap_2()
                                    .child(self.modal_cancel_button(cx))
                                    .child(self.modal_primary_button(
                                        "modal-settings-save",
                                        "Save Profile",
                                        cx,
                                        Self::submit_settings,
                                    )),
                            );
                    } else if self.settings_tab == "voice" {
                        let ptt_on = self.local_settings.ptt_enabled;
                        let vad_pct = self.local_settings.vad_percent;

                        content = content
                            .child(label("INPUT DEVICE (MICROPHONE)"))
                            .child(self.settings_device_list(
                                cx,
                                true,
                                &self.audio_inputs.clone(),
                                &self.local_settings.input_device.clone(),
                            ))
                            .child(label("OUTPUT DEVICE (SPEAKERS)"))
                            .child(self.settings_device_list(
                                cx,
                                false,
                                &self.audio_outputs.clone(),
                                &self.local_settings.output_device.clone(),
                            ))
                            .child(label("CAMERA"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(self.settings_chip(
                                        cx,
                                        "camera-device-default".to_string(),
                                        "Default camera".to_string(),
                                        self.local_settings.camera_device.is_empty(),
                                        |this, cx| {
                                            this.local_settings.camera_device.clear();
                                            this.persist_local_settings();
                                            cx.notify();
                                        },
                                    ))
                                    .children(self.camera_devices.iter().map(|name| {
                                        let name = name.clone();
                                        self.settings_chip(
                                            cx,
                                            format!("camera-device-{name}"),
                                            name.clone(),
                                            self.local_settings.camera_device == name,
                                            move |this, cx| {
                                                this.local_settings.camera_device =
                                                    name.clone();
                                                this.persist_local_settings();
                                                cx.notify();
                                            },
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_sm().text_color(rgb(theme::text_body())).child("Mirror camera preview"))
                                    .child(self.settings_chip(
                                        cx,
                                        "camera-mirror-on".to_string(),
                                        "On".to_string(),
                                        self.local_settings.camera_mirror,
                                        |this, cx| {
                                            this.local_settings.camera_mirror = true;
                                            this.persist_local_settings();
                                            cx.notify();
                                        },
                                    ))
                                    .child(self.settings_chip(
                                        cx,
                                        "camera-mirror-off".to_string(),
                                        "Off".to_string(),
                                        !self.local_settings.camera_mirror,
                                        |this, cx| {
                                            this.local_settings.camera_mirror = false;
                                            this.persist_local_settings();
                                            cx.notify();
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(theme::bg_active()))
                                    .bg(rgb(theme::bg_sidebar()))
                                    .p_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::text_body()))
                                                    .child("Voice Activity Mode"),
                                            )
                                            .child(
                                                div()
                                                    .id("settings-ptt-toggle")
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_1()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .when(ptt_on, |b| {
                                                        b.bg(rgb(theme::accent())).text_color(gpui::white())
                                                    })
                                                    .when(!ptt_on, |b| {
                                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.local_settings.ptt_enabled =
                                                            !this.local_settings.ptt_enabled;
                                                        if this.local_settings.ptt_enabled {
                                                            this.ptt_capturing = false;
                                                        }
                                                        this.persist_local_settings();
                                                        this.apply_voice_settings();
                                                        cx.notify();
                                                    }))
                                                    .child(if ptt_on {
                                                        "Push-to-Talk: On"
                                                    } else {
                                                        "Push-to-Talk: Off"
                                                    }),
                                            ),
                                    ),
                            )
                            .when(ptt_on, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_3()
                                        .rounded_md()
                                        .bg(rgb(theme::bg_main()))
                                        .px_3()
                                        .py_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(rgb(theme::text_muted()))
                                                .child("Push-to-Talk Keybind"),
                                        )
                                        .child(
                                            div()
                                                .id("settings-ptt-key")
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .bg(rgb(theme::accent()))
                                                .text_color(gpui::white())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.ptt_capturing = true;
                                                    cx.notify();
                                                }))
                                                .child(if self.ptt_capturing {
                                                    "Press any key…".to_string()
                                                } else {
                                                    self.local_settings.ptt_key.to_uppercase()
                                                }),
                                        ),
                                )
                            })
                            .when(!ptt_on, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(rgb(theme::text_muted()))
                                                        .child("Noise Gate Threshold"),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(theme::text_body()))
                                                        .child(format!("{}%", vad_pct.round() as i64)),
                                                ),
                                        )
                                        .child(self.noise_gate_slider(cx))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .child(self.settings_small_btn(cx, "vad-minus", "−", false, |this, cx| {
                                                    this.local_settings.vad_percent =
                                                        (this.local_settings.vad_percent - 1.0).clamp(2.0, 60.0);
                                                    this.persist_local_settings();
                                                    this.apply_voice_settings();
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .child("Lower values pick up quieter sounds."),
                                                )
                                                .child(self.settings_small_btn(cx, "vad-plus", "+", false, |this, cx| {
                                                    this.local_settings.vad_percent =
                                                        (this.local_settings.vad_percent + 1.0).clamp(2.0, 60.0);
                                                    this.persist_local_settings();
                                                    this.apply_voice_settings();
                                                    cx.notify();
                                                })),
                                        )
                                )
                            })
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-echo",
                                    "Echo Cancellation",
                                    "Use Windows communications devices (system echo cancellation)",
                                    PrefToggle::EchoCancellation,
                                ),
                            )
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-noise",
                                    "Noise Suppression",
                                    "RNNoise filtering of fan/keyboard noise on your mic",
                                    PrefToggle::NoiseSuppression,
                                ),
                            )
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-agc",
                                    "Automatic Gain Control",
                                    "Normalises mic loudness toward -18 dBFS",
                                    PrefToggle::AutoGain,
                                ),
                            )
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-sound",
                                    "Voice & Call Sound Cues",
                                    "Beep on new message notifications",
                                    PrefToggle::SoundEffects,
                                ),
                            );
                    } else if self.settings_tab == "stream" {
                        let chip = |cx: &mut Context<Self>,
                                    id: String,
                                    text: String,
                                    selected: bool,
                                    act: fn(&mut Self, &mut Context<Self>)| {
                            div()
                                .id(id)
                                .rounded_md()
                                .px_3()
                                .py_1()
                                .text_sm()
                                .cursor_pointer()
                                .when(selected, |b| {
                                    b.bg(rgb(theme::accent())).text_color(gpui::white())
                                })
                                .when(!selected, |b| {
                                    b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
                                .child(text)
                        };
                        content = content
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child("Configure your default Go Live settings. Applied to your next screen share; all options are processed locally on your machine."),
                            )
                            .child(label("DEFAULT RESOLUTION"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .children(
                                        [
                                            ("source", "Source (Native)"),
                                            ("2160p", "2160p 4K"),
                                            ("1440p", "1440p QHD"),
                                            ("1080p", "1080p FHD"),
                                            ("720p", "720p HD"),
                                        ]
                                        .iter()
                                        .map(|(value, text)| {
                                            let value = *value;
                                            self.settings_chip(
                                                cx,
                                                format!("stream-res-{value}"),
                                                text.to_string(),
                                                self.local_settings.stream_resolution == value,
                                                move |this, cx| {
                                                    this.local_settings.stream_resolution = value.to_string();
                                                    this.persist_local_settings();
                                                    this.apply_voice_settings();
                                                    cx.notify();
                                                },
                                            )
                                        }),
                                    ),
                            )
                            .child(label("DEFAULT FPS"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .children([30u32, 60].iter().map(|fps| {
                                        let fps = *fps;
                                        self.settings_chip(
                                            cx,
                                            format!("stream-fps-{fps}"),
                                            format!("{fps} FPS"),
                                            self.local_settings.stream_fps == fps,
                                            move |this, cx| {
                                                this.local_settings.stream_fps = fps;
                                                this.persist_local_settings();
                                                this.apply_voice_settings();
                                                cx.notify();
                                            },
                                        )
                                    })),
                            )
                            .child(label("MAX BITRATE"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .children(
                                        [
                                            (8000u32, "8 Mbps"),
                                            (15000, "15 Mbps"),
                                            (25000, "25 Mbps"),
                                            (35000, "35 Mbps"),
                                            (50000, "50 Mbps"),
                                        ]
                                        .iter()
                                        .map(|(kbps, text)| {
                                            let kbps = *kbps;
                                            self.settings_chip(
                                                cx,
                                                format!("stream-bitrate-{kbps}"),
                                                text.to_string(),
                                                self.local_settings.stream_bitrate_kbps == kbps,
                                                move |this, cx| {
                                                    this.local_settings.stream_bitrate_kbps = kbps;
                                                    this.persist_local_settings();
                                                    this.apply_voice_settings();
                                                    cx.notify();
                                                },
                                            )
                                        }),
                                    ),
                            )
                            .child(label("PREFERRED CODEC"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(self.settings_chip(
                                        cx,
                                        "stream-codec-h264".to_string(),
                                        "H.264 (MediaFoundation)".to_string(),
                                        true,
                                        |_, _| {},
                                    ))
                                    .child(
                                        div()
                                            .rounded_md()
                                            .px_3()
                                            .py_1()
                                            .text_sm()
                                            .bg(rgb(theme::bg_main()))
                                            .text_color(rgb(theme::text_faint()))
                                            .child("AV1 / VP9 unavailable on desktop"),
                                    ),
                            )
                            .child(label("ENCODER"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_2()
                                    .children(
                                        [
                                            ("auto", "Auto (prefer hardware)"),
                                            ("hardware", "Hardware"),
                                            ("software", "Software"),
                                        ]
                                        .iter()
                                        .map(|(value, text)| {
                                            let value = *value;
                                            self.settings_chip(
                                                cx,
                                                format!("stream-encoder-{value}"),
                                                text.to_string(),
                                                self.local_settings.encoder_preference == value,
                                                move |this, cx| {
                                                    this.local_settings.encoder_preference =
                                                        value.to_string();
                                                    this.persist_local_settings();
                                                    this.apply_voice_settings();
                                                    cx.notify();
                                                },
                                            )
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_faint()))
                                    .child(if self.encoder_probe_running {
                                        "Probing H.264 encoders…".to_string()
                                    } else if self.local_settings.encoder_probe_summary.is_empty() {
                                        "Encoder probe runs when this tab opens.".to_string()
                                    } else {
                                        self.local_settings.encoder_probe_summary.clone()
                                    }),
                            )
                            .child(label("SYSTEM AUDIO"))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(self.settings_chip(
                                        cx,
                                        "stream-sysaudio-on".to_string(),
                                        "🔊 On".to_string(),
                                        self.local_settings.system_audio,
                                        move |this, cx| {
                                            this.local_settings.system_audio = true;
                                            this.persist_local_settings();
                                            cx.notify();
                                        },
                                    ))
                                    .child(self.settings_chip(
                                        cx,
                                        "stream-sysaudio-off".to_string(),
                                        "🔇 Off".to_string(),
                                        !self.local_settings.system_audio,
                                        move |this, cx| {
                                            this.local_settings.system_audio = false;
                                            this.persist_local_settings();
                                            cx.notify();
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_faint()))
                                    .child("Captures your default output device (WASAPI loopback) and sends it with your stream. Direct watchers hear it; relay watchers get video only."),
                            );
                    } else if self.settings_tab == "appearance" {
                        content = content
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child("Choose a theme for the desktop app. Changes apply instantly."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_3()
                                    .children(theme::theme_list().iter().map(|def| {
                                        let selected = self.local_settings.theme == def.id;
                                        let tid = def.id.to_string();
                                        div()
                                            .id(format!("theme-card-{tid}"))
                                            .w(px(170.0))
                                            .flex_none()
                                            .rounded_xl()
                                            .border_2()
                                            .border_color(rgb(if selected {
                                                theme::horn_gold()
                                            } else {
                                                theme::bg_active()
                                            }))
                                            .bg(rgb(theme::bg_sidebar()))
                                            .p_3()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.local_settings.theme = tid.clone();
                                                theme::set_theme(&tid);
                                                this.persist_local_settings();
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .h(px(56.0))
                                                    .rounded_lg()
                                                    .overflow_hidden()
                                                    .bg(rgb(def.palette.bg_main))
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .h(px(10.0))
                                                            .flex_none()
                                                            .bg(rgb(def.palette.bg_sidebar)),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_2()
                                                            .px_2()
                                                            .pt_2()
                                                            .child(
                                                                div()
                                                                    .size(px(12.0))
                                                                    .flex_none()
                                                                    .rounded_2xl()
                                                                    .bg(rgb(def.palette.horn_gold)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .h(px(8.0))
                                                                    .flex_1()
                                                                    .rounded_2xl()
                                                                    .bg(rgb(def.palette.accent)),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::text_body()))
                                                    .child(def.name),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .when(selected, |d| {
                                                        d.text_color(rgb(theme::green()))
                                                    })
                                                    .when(!selected, |d| {
                                                        d.text_color(rgb(theme::text_faint()))
                                                    })
                                                    .child(if selected {
                                                        "✓ Active"
                                                    } else {
                                                        "Tap to apply"
                                                    }),
                                            )
                                    })),
                            );
                    } else {
                        content = content
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(theme::bg_active()))
                                    .bg(rgb(theme::bg_sidebar()))
                                    .p_3()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::text_body()))
                                            .child("Share Your Local Host With Friends"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_muted()))
                                            .child("Friends on your Wi-Fi/LAN or Tailscale mesh can paste any address below into Chrome, Edge, or the Unicorn Desktop App to join free with P2P WebRTC media."),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_muted()))
                                            .child(if self.server_ice.is_empty() {
                                                "Server TURN relay: not configured on this host — cross-NAT calls use the built-in relay fallback. Hosts can set UNICORN_TURN_URL / UNICORN_TURN_USERNAME / UNICORN_TURN_CREDENTIAL (e.g. coturn) to enable direct relaying."
                                                    .to_string()
                                            } else {
                                                format!(
                                                    "Server ICE relay configured: {} — direct calls will use it across NATs.",
                                                    self.server_ice
                                                        .iter()
                                                        .flat_map(|s| s.urls.iter().cloned())
                                                        .collect::<Vec<_>>()
                                                        .join(", ")
                                                )
                                            }),
                                    )
                                    .when(self.server_urls.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(theme::text_faint()))
                                                .child("Loading host addresses…"),
                                        )
                                    })
                                    .children(self.server_urls.iter().enumerate().map(|(i, entry)| {
                                        let url = entry.url.clone();
                                        let copied = self.copied_url.as_deref() == Some(url.as_str());
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .rounded_md()
                                            .bg(rgb(theme::bg_main()))
                                            .px_3()
                                            .py_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::text_body()))
                                                            .child(entry.label.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(rgb(theme::accent()))
                                                            .child(entry.url.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(format!("settings-copy-url-{i}"))
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::bg_active()))
                                                    .text_color(gpui::white())
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(url.clone()),
                                                        );
                                                        this.copied_url = Some(url.clone());
                                                        cx.notify();
                                                    }))
                                                    .child(if copied { "Copied" } else { "Copy" }),
                                            )
                                    })),
                            )
                            .child(
                                self.settings_toggle_row(
                                    cx,
                                    "settings-public-stun",
                                    "Enable Public STUN NAT Traversal",
                                    "Helps direct P2P connections across home routers (disable for strict LAN-only)",
                                    PrefToggle::PublicStun,
                                ),
                            )
                            .child(label("TURN RELAY SERVER (OPTIONAL — BYPASSES STRICT ISP SYMMETRIC NAT)"))
                            .child(self.settings_turn_url_input.clone())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().child(self.settings_turn_user_input.clone()))
                                    .child(div().flex_1().min_w_0().child(self.settings_turn_cred_input.clone())),
                            )
                            .child(label("EXTRA STUN URLS (COMMA-SEPARATED)"))
                            .child(self.settings_custom_stun_input.clone())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_end()
                                    .items_center()
                                    .gap_2()
                                    .child(self.modal_primary_button(
                                        "settings-save-ice",
                                        "Save ICE Settings",
                                        cx,
                                        Self::save_ice_settings,
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::text_faint()))
                                    .child("ICE/TURN settings apply to new voice connections. A TURN relay lets voice connect directly across strict NATs instead of the socket relay fallback."),
                            );
                    }
                    div()
                        .flex()
                        .flex_row()
                        .gap_3()
                        .child(
                            div()
                                .w(px(168.0))
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(label("USER SETTINGS"))
                                .child(self.settings_tab_button(cx, "profile", "👤  My Profile"))
                                .child(self.settings_tab_button(cx, "appearance", "🎨  Appearance"))
                                .child(self.settings_tab_button(cx, "voice", "🎙  Voice & Audio"))
                                .child(self.settings_tab_button(cx, "stream", "🖥  Stream"))
                                .child(self.settings_tab_button(cx, "network", "🌐  Host & Network"))
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .id("settings-logout")
                                        .rounded_md()
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .text_color(rgb(theme::red()))
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.logout(cx);
                                        }))
                                        .child("Log Out"),
                                ),
                        )
                        .child(content)
                }
            ),
            Modal::Profile => (
                "Profile",
                {
                    let mut body = div().flex().flex_col().gap_3();
                    if let Some(user) = self.profile_user.clone() {
                        let viewer_owner = self
                            .active_server
                            .and_then(|i| self.servers.get(i))
                            .map(|s| {
                                self.user
                                    .as_ref()
                                    .map(|u| s.server.owner_id == u.id)
                                    .unwrap_or(false)
                            })
                            .unwrap_or(false);
                        let profile_roles: Vec<RoleDto> = self
                            .active_server
                            .and_then(|i| self.servers.get(i))
                            .map(|s| {
                                s.roles
                                    .iter()
                                    .filter(|r| !r.is_default)
                                    .cloned()
                                    .collect()
                            })
                            .unwrap_or_default();
                        let assigned_roles: Vec<String> = self
                            .active_server
                            .and_then(|i| self.servers.get(i))
                            .and_then(|s| s.member_roles.get(&user.id).cloned())
                            .unwrap_or_default();
                        let profile_uid = user.id.clone();
                        let is_self = self
                            .user
                            .as_ref()
                            .map(|u| u.id == user.id)
                            .unwrap_or(false);
                        let msg_pid = user.id.clone();
                        let add_username = user.username.clone();
                        let prof_friendship = self
                            .friends
                            .iter()
                            .find(|f| f.user.id == user.id)
                            .cloned();
                        let prof_fstatus =
                            prof_friendship.as_ref().map(|f| f.status.clone());
                        let prof_fid =
                            prof_friendship.as_ref().map(|f| f.id.clone());
                        let prof_blocked =
                            self.blocked_users.iter().any(|u| u.id == user.id);
                        let prof_manageable: Vec<ServerDetailDto> = self
                            .servers
                            .iter()
                            .filter(|srv| {
                                if srv.members.iter().any(|m| m.id == user.id) {
                                    return false;
                                }
                                let my_id = self
                                    .user
                                    .as_ref()
                                    .map(|u| u.id.clone())
                                    .unwrap_or_default();
                                if srv.server.owner_id == my_id {
                                    return true;
                                }
                                let my_roles: Vec<&str> = srv
                                    .member_roles
                                    .get(&my_id)
                                    .map(|ids| ids.iter().map(|i| i.as_str()).collect())
                                    .unwrap_or_default();
                                srv.roles
                                    .iter()
                                    .any(|r| my_roles.contains(&r.id.as_str()) && (r.permissions & 32) != 0)
                            })
                            .cloned()
                            .collect();
                        body = body.child(self.profile_card(&user))
                            .when(viewer_owner && !profile_roles.is_empty(), |b| {
                                b.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .mt_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(theme::text_faint()))
                                                .child("ROLES"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_wrap()
                                                .gap_1()
                                                .children(profile_roles.iter().map(|r| {
                                                    let rid = r.id.clone();
                                                    let pid = profile_uid.clone();
                                                    let selected =
                                                        assigned_roles.contains(&r.id);
                                                    div()
                                                        .id(format!("role-assign-{rid}"))
                                                        .rounded_2xl()
                                                        .px_2()
                                                        .py_0()
                                                        .text_xs()
                                                        .cursor_pointer()
                                                        .when(selected, |c| {
                                                            c.bg(rgb(parse_hex_color(
                                                                &r.color,
                                                            )))
                                                            .text_color(gpui::white())
                                                        })
                                                        .when(!selected, |c| {
                                                            c.bg(rgb(theme::bg_main()))
                                                                .text_color(rgb(theme::text_muted()))
                                                        })
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.toggle_member_role(pid.clone(), rid.clone(), cx);
                                                        }))
                                                        .child(r.name.clone())
                                                }))
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_end()
                                    .items_center()
                                    .gap_2()
                                    .when(!is_self, |r| {
                                        let mut r = r;
                                        let accepted =
                                            prof_fstatus.as_deref() == Some("accepted");
                                        if accepted {
                                            let pid = msg_pid.clone();
                                            r = r.child(
                                                div()
                                                    .id("profile-call")
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::green()))
                                                    .text_color(gpui::white())
                                                    .hover(|s| s.bg(rgb(theme::green_hover())))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let pid = pid.clone();
                                                        this.modal = Modal::None;
                                                        this.ctx_open_dm_call(pid, cx);
                                                    }))
                                                    .child("📞 Call"),
                                            );
                                            let pid = msg_pid.clone();
                                            r = r.child(
                                                div()
                                                    .id("profile-message")
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::accent()))
                                                    .text_color(gpui::white())
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let pid = pid.clone();
                                                        this.modal = Modal::None;
                                                        this.open_dm_with_peer(pid, cx);
                                                    }))
                                                    .child("Message"),
                                            );
                                            r = r.child(
                                                div()
                                                    .id("profile-invite-toggle")
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::bg_main()))
                                                    .text_color(rgb(theme::text_body()))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.profile_invite_open =
                                                            !this.profile_invite_open;
                                                        cx.notify();
                                                    }))
                                                    .child("➕ Invite"),
                                            );
                                        } else if prof_fstatus.as_deref()
                                            == Some("pending_incoming")
                                        {
                                            if let Some(fid) = prof_fid.clone() {
                                                r = r.child(
                                                    div()
                                                        .id("profile-accept-friend")
                                                        .rounded_md()
                                                        .px_3()
                                                        .py_2()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .cursor_pointer()
                                                        .bg(rgb(theme::green()))
                                                        .text_color(gpui::white())
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            let fid = fid.clone();
                                                            this.run_social_action(cx, move |client| {
                                                                client.respond_friend(&fid, true)
                                                            });
                                                        }))
                                                        .child("Accept Friend"),
                                                );
                                            }
                                        } else if prof_fstatus.as_deref()
                                            == Some("pending_outgoing")
                                        {
                                            r = r.child(
                                                div()
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child("Friend Request Sent"),
                                            );
                                        } else if !prof_blocked {
                                            let username = add_username.clone();
                                            r = r.child(
                                                div()
                                                    .id("profile-add-friend")
                                                    .rounded_md()
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::bg_main()))
                                                    .text_color(rgb(theme::green()))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        let username = username.clone();
                                                        this.run_social_action(cx, move |client| {
                                                            client.send_friend_request(&username)
                                                        });
                                                    }))
                                                    .child("Add Friend"),
                                                );
                                        }
                                        // Block / Unblock
                                        let pid = msg_pid.clone();
                                        let was_blocked = prof_blocked;
                                        r = r.child(
                                            div()
                                                .id("profile-block")
                                                .rounded_md()
                                                .px_3()
                                                .py_2()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .bg(rgb(theme::bg_main()))
                                                .text_color(rgb(theme::red()))
                                                .hover(|s| s.bg(rgb(theme::red_hover())).text_color(gpui::white()))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let pid = pid.clone();
                                                    if was_blocked {
                                                        this.run_social_action(cx, move |client| client.unblock_user(&pid));
                                                    } else {
                                                        this.run_social_action(cx, move |client| client.block_user(&pid));
                                                    }
                                                }))
                                                .child(if was_blocked { "Unblock" } else { "Block" }),
                                        );
                                        r
                                    })
                                    .when(
                                        self.profile_invite_open
                                            && prof_fstatus.as_deref() == Some("accepted"),
                                        |b| {
                                            let mut list = b
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .justify_end()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child("INVITE TO SERVER"),
                                                        ),
                                                );
                                            for srv in &prof_manageable {
                                                let sid = srv.server.id.clone();
                                                let sname = srv.server.name.clone();
                                                let sname_label = format!("➕ {sname}");
                                                let target_id = msg_pid.clone();
                                                let target_name = user.display_name.clone();
                                                list = list.child(
                                                    div()
                                                        .id(format!("profile-invite-{sid}"))
                                                        .w_full()
                                                        .rounded_md()
                                                        .px_3()
                                                        .py_2()
                                                        .text_sm()
                                                        .cursor_pointer()
                                                        .bg(rgb(theme::bg_main()))
                                                        .text_color(rgb(theme::text_body()))
                                                        .hover(|s| s.bg(rgb(theme::accent_hover())).text_color(gpui::white()))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.ctx_invite_to_server(
                                                                sid.clone(),
                                                                sname.clone(),
                                                                target_id.clone(),
                                                                target_name.clone(),
                                                                cx,
                                                            );
                                                        }))
                                                        .child(sname_label),
                                                );
                                            }
                                            if prof_manageable.is_empty() {
                                                list = list.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .child("No servers you manage where they aren't already a member"),
                                                );
                                            }
                                            list
                                        },
                                    )
                                    .child(self.modal_cancel_button(cx)),
                            );
                    }
                    body
                },
            ),
            Modal::Search => (
                "Search messages",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.search_input.clone())
                    .child(
                        div()
                            .id("search-results")
                            .h(px(300.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(self.search_results.iter().enumerate().map(|(rix, r)| {
                                let msg = r.clone();
                                let channel_label = self
                                    .dm_threads
                                    .iter()
                                    .find(|t| t.channel_id == r.channel_id)
                                    .map(|t| format!("@{}", t.peer.display_name))
                                    .or_else(|| {
                                        self.servers
                                            .iter()
                                            .flat_map(|s| s.channels.iter())
                                            .find(|c| c.id == r.channel_id)
                                            .map(|c| format!("#{}", c.name))
                                    })
                                    .unwrap_or_default();
                                let author_profile = r.author.clone();
                                div()
                                    .id(format!("result-{}", r.id))
                                    .flex()
                                    .flex_col()
                                    .gap_0()
                                    .rounded_md()
                                    .px_2()
                                    .py_2()
                                    .cursor_pointer()
                                    .when(rix == self.search_selected, |s| {
                                        s.bg(rgb(theme::bg_active()))
                                    })
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_search_result(msg.clone(), cx);
                                    }))
                                    .on_mouse_down(gpui::MouseButton::Right, {
                                        let u2 = author_profile.clone();
                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            this.open_user_menu(u2.clone(), event.position, cx);
                                        })
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .gap_2()
                                            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text_body())).child(r.author.display_name.clone()))
                                            .child(div().text_xs().text_color(rgb(theme::text_faint())).child(fmt_time(r.created_at)))
                                            .child(div().text_xs().text_color(rgb(theme::text_faint())).child(channel_label)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm()
                                            .text_color(rgb(theme::text_muted()))
                                            .child(r.content.clone()),
                                    )
                            }))
                            .when(self.search_results.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("Type a query and press Enter — searches messages you can access."),
                                )
                            }),
                    ),
            ),
            Modal::ConfirmDelete => (
                "Delete?",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::text_muted()))
                            .child(if self.confirm_delete_channel.is_some() {
                                "This channel will be permanently deleted. This cannot be undone."
                            } else {
                                "This message will be permanently deleted. This cannot be undone."
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(
                                div()
                                    .id("confirm-delete-btn")
                                    .rounded_md()
                                    .px_4()
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .bg(rgb(theme::red()))
                                    .text_color(gpui::white())
                                    .hover(|s| s.bg(rgb(theme::red_hover())))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_delete(cx);
                                    }))
                                    .child("Delete"),
                            ),
                    ),
            ),
            Modal::Roles => (
                "Server Roles",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child("CURRENT ROLES"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(
                                self.active_server
                                    .and_then(|i| self.servers.get(i))
                                    .map(|s| s.roles.clone())
                                    .unwrap_or_default()
                                    .iter()
                                    .map(|r| {
                                        let rid = r.id.clone();
                                        let edit_id = r.id.clone();
                                        let edit_name = r.name.clone();
                                        let edit_color = r.color.clone();
                                        let edit_perms = r.permissions;
                                        let is_editing =
                                            self.editing_role_id.as_deref() == Some(r.id.as_str());
                                        div()
                                            .id(format!("role-row-{}", r.id))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .cursor_pointer()
                                            .when(is_editing, |b| b.bg(rgb(theme::bg_active())))
                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.editing_role_id = Some(edit_id.clone());
                                                this.role_name_input
                                                    .update(cx, |f, cx| f.set_text(cx, &edit_name));
                                                this.role_color = edit_color.clone();
                                                this.role_perms = edit_perms;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .size(px(10.0))
                                                    .flex_none()
                                                    .rounded_2xl()
                                                    .bg(rgb(parse_hex_color(&r.color))),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::text_body()))
                                                    .child(r.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child(format!(
                                                        "{} permissions{}",
                                                        r.permissions.count_ones(),
                                                        if r.is_default { " · default" } else { "" }
                                                    )),
                                            )
                                            .child(div().flex_1())
                                            .when(!r.is_default, |d| {
                                                d.child(
                                                    div()
                                                        .id(format!("role-del-{rid}"))
                                                        .px_1()
                                                        .text_xs()
                                                        .cursor_pointer()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .hover(|s| s.text_color(rgb(theme::red())))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.delete_role(rid.clone(), cx);
                                                        }))
                                                        .child("✕"),
                                                )
                                            })
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_faint()))
                            .child(if self.editing_role_id.is_some() {
                                "EDIT ROLE — click ✕ on a role above to cancel editing"
                            } else {
                                "NEW ROLE"
                            }),
                    )
                    .child(self.role_name_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children(
                                ["#5865F2", "#EB459E", "#FEE75C", "#57F287", "#ED4245", "#FAA61A", "#9B59B6", "#1ABC9C"]
                                    .iter()
                                    .map(|c| {
                                        let c = *c;
                                        let selected = self.role_color == c;
                                        div()
                                            .id(format!("role-swatch-{c}"))
                                            .size(px(24.0))
                                            .rounded_2xl()
                                            .cursor_pointer()
                                            .bg(rgb(parse_hex_color(c)))
                                            .when(selected, |b| {
                                                b.border_3().border_color(gpui::white())
                                            })
                                            .when(!selected, |b| {
                                                b.border_3().border_color(rgb(theme::bg_elevated()))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.role_color = c.to_string();
                                                cx.notify();
                                            }))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_1()
                            .children(
                                [
                                    (1i64, "View"),
                                    (2, "Send"),
                                    (4, "Connect"),
                                    (8, "Stream"),
                                    (16, "Manage Channels"),
                                    (32, "Manage Server"),
                                    (64, "Move Members"),
                                ]
                                    .iter()
                                    .map(|(bit, label)| {
                                        let bit = *bit;
                                        let selected = self.role_perms & bit != 0;
                                        div()
                                            .id(format!("perm-{bit}"))
                                            .rounded_2xl()
                                            .px_2()
                                            .py_0()
                                            .text_xs()
                                            .cursor_pointer()
                                            .when(selected, |b| {
                                                b.bg(rgb(theme::accent()))
                                                    .text_color(gpui::white())
                                            })
                                            .when(!selected, |b| {
                                                b.bg(rgb(theme::bg_main()))
                                                    .text_color(rgb(theme::text_muted()))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.role_perms ^= bit;
                                                cx.notify();
                                            }))
                                            .child(*label)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-create-role",
                                if self.editing_role_id.is_some() {
                                    "Save Role"
                                } else {
                                    "Create Role"
                                },
                                cx,
                                Self::submit_create_role,
                            )),
                    ),
            ),
            Modal::CreateCategory => (
                if self.editing_category_id.is_some() {
                    "Rename category"
                } else {
                    "New category"
                },
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.category_name_input.clone())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-create-category-confirm",
                                "Create",
                                cx,
                                Self::submit_create_category,
                            )),
                    ),
            ),
            Modal::GoLive => (
                "Go Live",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .child("Share your primary display or a specific window with H.264 (MediaFoundation). Defaults come from Settings → Stream and can be changed per share below."),
                    )
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(theme::text_faint())).child("SOURCE"))
                    .child(
                        div()
                            .id("golive-source-scroll")
                            .max_h(px(252.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(self.golive_monitors.iter().map(|(idx, name, w, h)| {
                                let idx = *idx;
                                let selected = self.golive_source
                                    == Some(crate::services::screen::CaptureSource::Display(idx));
                                div()
                                    .id(format!("golive-monitor-{idx}"))
                                    .w(px(200.0))
                                    .flex_none()
                                    .rounded_xl()
                                    .border_2()
                                    .when(selected, |b| {
                                        b.border_color(rgb(theme::horn_gold()))
                                            .bg(rgb(theme::bg_active()))
                                    })
                                    .when(!selected, |b| {
                                        b.border_color(rgb(theme::bg_active()))
                                            .bg(rgb(theme::bg_main()))
                                    })
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.golive_source = Some(
                                            crate::services::screen::CaptureSource::Display(idx),
                                        );
                                        cx.notify();
                                    }))
                                    .child(
                                        if let Some(thumb) = self
                                            .golive_thumbnails
                                            .get(&format!("display:{idx}"))
                                        {
                                            gpui::img(gpui::ImageSource::Render(thumb.clone()))
                                                .w_full()
                                                .h(px(64.0))
                                                .into_any()
                                        } else {
                                            div()
                                                .text_size(px(26.0))
                                                .child("🖥️")
                                                .into_any()
                                        },
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::text_body()))
                                            .child(name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_faint()))
                                            .child(format!("{w}×{h}")),
                                    )
                            }))
                            .when(self.golive_monitors.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("golive-source-monitor")
                                        .w(px(200.0))
                                        .flex_none()
                                        .rounded_xl()
                                        .border_2()
                                        .when(self.golive_source.is_none(), |b| {
                                            b.border_color(rgb(theme::horn_gold()))
                                                .bg(rgb(theme::bg_active()))
                                        })
                                        .p_3()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.golive_source = None;
                                            cx.notify();
                                        }))
                                        .child(div().text_size(px(26.0)).child("🖥️"))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme::text_body()))
                                                .child("Primary Display"),
                                        ),
                                )
                            })
                            .children(self.golive_windows.iter().take(12).map(|title| {
                                let title = title.clone();
                                let selected = self.golive_source
                                    == Some(crate::services::screen::CaptureSource::Window(
                                        title.clone(),
                                    ));
                                let initial = title
                                    .chars()
                                    .next()
                                    .map(|c| c.to_uppercase().collect::<String>())
                                    .unwrap_or_else(|| "?".to_string());
                                div()
                                    .id(format!("golive-source-{title}"))
                                    .w(px(152.0))
                                    .flex_none()
                                    .rounded_xl()
                                    .border_2()
                                    .when(selected, |b| {
                                        b.border_color(rgb(theme::horn_gold()))
                                            .bg(rgb(theme::bg_active()))
                                    })
                                    .when(!selected, |b| {
                                        b.border_color(rgb(theme::bg_active()))
                                            .bg(rgb(theme::bg_main()))
                                    })
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .on_click(cx.listener({
                                        let title = title.clone();
                                        move |this, _, _, cx| {
                                            this.golive_source = Some(
                                                crate::services::screen::CaptureSource::Window(
                                                    title.clone(),
                                                ),
                                            );
                                            cx.notify();
                                        }
                                    }))
                                    .child(
                                        if let Some(thumb) =
                                            self.golive_thumbnails.get(&format!("window:{title}"))
                                        {
                                            gpui::img(gpui::ImageSource::Render(thumb.clone()))
                                                .w_full()
                                                .h(px(64.0))
                                                .rounded_xl()
                                                .into_any()
                                        } else {
                                            div()
                                                .size(px(34.0))
                                                .rounded_xl()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .bg(rgb(theme::accent()))
                                                .text_sm()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(gpui::white())
                                                .child(initial)
                                                .into_any()
                                        },
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::text_body()))
                                            .child(title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_faint()))
                                            .child("Window"),
                                    )
                            })),
                    )
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(theme::text_faint())).child("RESOLUTION"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(
                                [
                                    ("source", "Source (Native)"),
                                    ("2160p", "2160p 4K"),
                                    ("1440p", "1440p QHD"),
                                    ("1080p", "1080p FHD"),
                                    ("720p", "720p HD"),
                                ]
                                .iter()
                                .map(|(value, text)| {
                                    let value = *value;
                                    self.settings_chip(
                                        cx,
                                        format!("golive-res-{value}"),
                                        text.to_string(),
                                        self.local_settings.stream_resolution == value,
                                        move |this, cx| {
                                            this.local_settings.stream_resolution = value.to_string();
                                            this.persist_local_settings();
                                            this.apply_voice_settings();
                                            cx.notify();
                                        },
                                    )
                                }),
                            ),
                    )
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(theme::text_faint())).child("FPS"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children([30u32, 60].iter().map(|fps| {
                                let fps = *fps;
                                self.settings_chip(
                                    cx,
                                    format!("golive-fps-{fps}"),
                                    format!("{fps} FPS"),
                                    self.local_settings.stream_fps == fps,
                                    move |this, cx| {
                                        this.local_settings.stream_fps = fps;
                                        this.persist_local_settings();
                                        this.apply_voice_settings();
                                        cx.notify();
                                    },
                                )
                            })),
                    )
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(theme::text_faint())).child("MAX BITRATE"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(
                                [
                                    (8000u32, "8 Mbps"),
                                    (15000, "15 Mbps"),
                                    (25000, "25 Mbps"),
                                    (35000, "35 Mbps"),
                                    (50000, "50 Mbps"),
                                ]
                                .iter()
                                .map(|(kbps, text)| {
                                    let kbps = *kbps;
                                    self.settings_chip(
                                        cx,
                                        format!("golive-bitrate-{kbps}"),
                                        text.to_string(),
                                        self.local_settings.stream_bitrate_kbps == kbps,
                                        move |this, cx| {
                                            this.local_settings.stream_bitrate_kbps = kbps;
                                            this.persist_local_settings();
                                            this.apply_voice_settings();
                                            cx.notify();
                                        },
                                    )
                                }),
                            ),
                    )
                    .child(div().text_xs().font_weight(FontWeight::BOLD).text_color(rgb(theme::text_faint())).child("SOUND"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .children([(true, "On — share system audio"), (false, "Off")].iter().map(|(on, text)| {
                                let on = *on;
                                self.settings_chip(
                                    cx,
                                    format!("golive-sound-{on}"),
                                    text.to_string(),
                                    self.golive_system_audio == on,
                                    move |this, cx| {
                                        this.golive_system_audio = on;
                                        this.local_settings.system_audio = on;
                                        this.persist_local_settings();
                                        cx.notify();
                                    },
                                )
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child("Codec: H.264 via MediaFoundation. When sound is on, audio is captured from your default output device and sent to watchers. You can toggle quality, FPS and sound mid-stream from the voice stage header."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .items_center()
                            .gap_2()
                            .child(self.modal_cancel_button(cx))
                            .child(self.modal_primary_button(
                                "modal-golive-start",
                                "Go Live",
                                cx,
                                Self::begin_share,
                            )),
                    ),
            ),
            Modal::Lightbox => (
                "Image",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .id("lightbox-image")
                            .w(px(680.0))
                            .h(px(440.0))
                            .rounded_lg()
                            .overflow_hidden()
                            .bg(rgb(0x000000))
                            .child(
                                match &self.lightbox_url {
                                    Some(url) => gpui::img(url.clone()).size_full().into_any(),
                                    None => div().into_any(),
                                },
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(theme::text_muted()))
                            .child(self.lightbox_name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .w_full()
                            .child(self.modal_cancel_button(cx)),
                    ),
            ),
            Modal::Invite => (
                "Invite Friends",
                {
                    let invite = self
                        .active_server
                        .and_then(|i| self.servers.get(i))
                        .cloned();
                    let mut body = div().flex().flex_col().gap_3();
                    if let Some(detail) = invite {
                        let code = detail.server.invite_code.clone();
                        let is_owner_invite = self
                            .user
                            .as_ref()
                            .map(|u| u.id == detail.server.owner_id)
                            .unwrap_or(false);
                        let copied_code = self.copied_url.as_deref() == Some(code.as_str());
                        body = body.child(
                            div()
                                .rounded_xl()
                                .bg(rgb(theme::bg_rail()))
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(theme::text_faint()))
                                                .child("SERVER INVITE CODE"),
                                        )
                                        .when(is_owner_invite, |d| {
                                            d.child(
                                                div()
                                                    .id("invite-regenerate")
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .text_color(rgb(theme::accent()))
                                                    .hover(|s| s.text_color(gpui::white()))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.regenerate_invite(cx);
                                                    }))
                                                    .child("↻ New Code"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_base()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(gpui::white())
                                                .child(code.clone()),
                                        )
                                        .child(
                                            div()
                                                .id("invite-copy-code")
                                                .rounded_md()
                                                .px_3()
                                                .py_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .bg(rgb(theme::accent()))
                                                .text_color(gpui::white())
                                                .on_click(cx.listener({
                                                    let code = code.clone();
                                                    move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(code.clone()),
                                                        );
                                                        this.copied_url = Some(code.clone());
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(if copied_code { "Copied" } else { "Copy Code" }),
                                        ),
                                ),
                        );
                        let links: Vec<ServerUrlDto> = self
                            .server_urls
                            .iter()
                            .filter(|u| u.kind != "local")
                            .cloned()
                            .collect();
                        if !links.is_empty() {
                            body = body.child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::text_faint()))
                                    .child("ONE-CLICK FRIEND INVITE LINKS"),
                            );
                            for entry in &links {
                                let link = format!("{}/?invite={}", entry.url.trim_end_matches('/'), code);
                                let copied_link =
                                    self.copied_url.as_deref() == Some(link.as_str());
                                let is_tunnel = entry.kind == "tunnel";
                                let mut row = div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .rounded_lg()
                                    .px_3()
                                    .py_2()
                                    .when(is_tunnel, |d| {
                                        d.bg(rgb(theme::bg_sidebar()))
                                            .border_1()
                                            .border_color(rgb(theme::green()))
                                    })
                                    .when(!is_tunnel, |d| d.bg(rgb(theme::bg_rail())));
                                row = row
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(gpui::white())
                                                    .child(entry.label.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(theme::accent()))
                                                    .child(link.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(format!("invite-copy-link-{}", entry.url))
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .bg(rgb(theme::bg_active()))
                                            .text_color(gpui::white())
                                            .on_click(cx.listener({
                                                let link = link.clone();
                                                move |this, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(link.clone()),
                                                    );
                                                    this.copied_url = Some(link.clone());
                                                    cx.notify();
                                                }
                                            }))
                                            .child(if copied_link { "Copied" } else { "Copy" }),
                                    );
                                body = body.child(row);
                            }
                        }
                    }
                    body = body.child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .child(self.modal_cancel_button(cx)),
                    );
                    body
                }
            ),
            Modal::QuickSwitch => {
                let query = self.quick_input.read(cx).text().to_string();
                let entries = self.quick_entries(&query);
                let section_title = match query.trim().chars().next() {
                    Some('@') => "PEOPLE",
                    Some('#') => "CHANNELS",
                    Some('*') => "SERVERS",
                    _ => "LAST CHANNELS",
                };
                (
                    "Quick Switch",
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(self.quick_input.clone())
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::text_faint()))
                                .child(section_title),
                        )
                        .child(
                            div()
                                .id("quick-results")
                                .h(px(320.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .when(entries.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_faint()))
                                            .child("No results — start a new search."),
                                    )
                                })
                                .children(entries.iter().enumerate().map(|(ix, e)| {
                                    let entry = e.clone();
                                    div()
                                        .id(format!("quick-{}", e.title))
                                        .flex()
                                        .flex_row()
                                        .items_baseline()
                                        .gap_2()
                                        .rounded_md()
                                        .px_2()
                                        .py_2()
                                        .cursor_pointer()
                                        .when(ix == self.quick_selected, |s| {
                                            s.bg(rgb(theme::bg_active()))
                                        })
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.activate_quick_entry(entry.clone(), cx);
                                        }))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme::text_body()))
                                                .child(e.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(theme::text_faint()))
                                                .child(e.subtitle.clone()),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::green()))
                                        .child("HERE'S A TIP:"),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("@, # or * to limit results"),
                                )
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("↑↓ navigate • Enter opens • Esc closes"),
                                ),
                        ),
                )
            }
            Modal::Pins => (
                "Pinned Messages",
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .id("pins-list")
                            .h(px(360.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(self.pins_list.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("No pinned messages in this channel yet."),
                                )
                            })
                            .children(self.pins_list.iter().map(|p| {
                                let pin_msg = p.clone();
                                div()
                                    .id(format!("pin-row-{}", p.id))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .rounded_md()
                                    .px_2()
                                    .py_2()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .on_click(cx.listener({
                                        let target = pin_msg.clone();
                                        move |this, _, _, cx| {
                                            this.modal = Modal::None;
                                            this.pending_jump = Some((
                                                target.id.clone(),
                                                target.created_at,
                                                0,
                                            ));
                                            this.check_jump(cx);
                                        }
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_baseline()
                                                    .gap_2()
                                                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::text_body())).child(p.author.display_name.clone()))
                                                    .child(div().text_xs().text_color(rgb(theme::text_faint())).child(fmt_time(p.created_at))),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_sm()
                                                    .text_color(rgb(theme::text_muted()))
                                                    .child(if p.content.is_empty() {
                                                        "[attachment]".to_string()
                                                    } else {
                                                        p.content.clone()
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(format!("pin-unpin-{}", p.id))
                                            .rounded_md()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .bg(rgb(theme::bg_main()))
                                            .text_color(rgb(theme::text_muted()))
                                            .hover(|s| {
                                                s.bg(rgb(theme::red_hover()))
                                                    .text_color(gpui::white())
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_pin_message(
                                                    pin_msg.channel_id.clone(),
                                                    pin_msg.id.clone(),
                                                    true,
                                                    cx,
                                                );
                                            }))
                                            .child("Unpin"),
                                    )
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .child(self.modal_cancel_button(cx)),
                    ),
            ),
            Modal::Shortcuts => (
                "Keyboard Shortcuts",
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        [
                            ("Ctrl+K", "Quick switcher — jump to any channel or DM"),
                            ("Ctrl+F", "Search messages"),
                            ("Ctrl+/", "This shortcuts list"),
                            ("Esc", "Close dialog / menu"),
                            ("F11", "Toggle fullscreen"),
                            ("Enter", "Send message (or apply highlighted @mention)"),
                            ("↑ / ↓", "Navigate @mention suggestions while typing"),
                        ]
                        .iter()
                        .map(|(keys, desc)| {
                            div()
                                .flex()
                                .flex_row()
                                .items_baseline()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(110.0))
                                        .flex_none()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::horn_gold()))
                                        .child(*keys),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::text_body()))
                                        .child(*desc),
                                )
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .pt_2()
                            .child(self.modal_cancel_button(cx)),
                    ),
            ),
            Modal::ServerSettings => ("Server Settings", self.render_server_settings(cx, window)),
            Modal::None => ("", div()),
        };

        // GPUI flex centering misplaces fixed panels in this layout, so
        // position the panel explicitly from the viewport size.
        let (vw, vh) = logical_client_size(window);
        let est_h = match self.modal {
            Modal::Settings => 620.0,
            Modal::Profile => 520.0,
            Modal::Search => 480.0,
            Modal::QuickSwitch => 500.0,
            Modal::Pins => 500.0,
            Modal::Shortcuts => 420.0,
            Modal::ServerSettings => 560.0,
            Modal::Roles => 560.0,
            Modal::GoLive => 660.0,
            Modal::CreateChannel => 640.0,
            Modal::Lightbox => 560.0,
            Modal::Invite => 480.0,
            _ => 220.0,
        };
        let panel_top = ((vh - px(est_h)) / 2.0).max(px(12.0));
        let panel_w = match self.modal {
            Modal::Settings | Modal::ServerSettings | Modal::Lightbox => px(780.0),
            _ => px(512.0),
        }.min(vw - px(24.0));
        div()
            .id("modal-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .w_full()
            .h_full()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.8))
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_modal(cx);
            }))
            .child(
                div()
                    .id("modal-panel")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }))
                    .absolute()
                    .left((vw - panel_w) / 2.0)
                    .top(panel_top)
                    .w(panel_w)
                    .max_h(vh - panel_top - px(12.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .rounded_xl()
                    .border_1()
                    .border_color(theme::surface_edge())
                    .shadow_lg()
                    .bg(theme::raised_background())
                    .when(self.modal != Modal::QuickSwitch, |d| {
                        d.child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(theme::text_primary()))
                                .child(title),
                        )
                    })
                    .child(body)
                    .child(
                        div()
                            .id("modal-close")
                            .absolute()
                            .top(px(16.0))
                            .right(px(16.0))
                            .size(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .cursor_pointer()
                            .opacity(0.7)
                            .hover(|s| s.opacity(1.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_modal(cx);
                            }))
                            .child(icon("x", 16.0, theme::text_muted())),
                    )
                    .with_animation(
                        "modal-enter",
                        gpui::Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(gpui::ease_out_quint()),
                        |el, progress| el.opacity(progress),
                    ),
            )
    }

    fn render_toasts(&mut self, cx: &mut Context<Self>, window: &Window) -> impl IntoElement {
        let vw = logical_client_size(window).0;
        div()
            .id("toasts")
            .absolute()
            .top(px(12.0))
            .left((vw - px(336.0)).max(px(8.0)))
            .w(px(320.0))
            .flex()
            .flex_col()
            .gap_2()
            .children(self.notifications.iter().map(|(title, body, expires, channel)| {
                let expires = *expires;
                let target = channel.clone();
                div()
                    .id(format!("notif-{expires}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .rounded_xl()
                    .p_3()
                    .bg(theme::raised_background())
                    .shadow_md()
                    .border_1()
                    .border_color(theme::surface_edge())
                    .when(target.is_some(), |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                            this.notifications
                                .retain(|(_, _, e, _)| *e != expires);
                            if let Some(cid) = target.clone() {
                                if cid == "__friends__" {
                                    this.show_friends_view(cx);
                                } else {
                                    let is_voice = this
                                        .servers
                                        .iter()
                                        .flat_map(|s| s.channels.iter())
                                        .any(|c| c.id == cid && c.kind == "voice");
                                    if is_voice {
                                        this.join_voice(cid, cx);
                                        this.arena_open = true;
                                    } else {
                                        this.navigate_to_channel(&cid, cx);
                                    }
                                }
                            }
                        }))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::text_primary()))
                                    .child(title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(rgb(theme::text_muted()))
                                    .child(body.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id(format!("notif-close-{expires}"))
                            .rounded_sm()
                            .px_1()
                            .cursor_pointer()
                            .text_color(rgb(theme::text_muted()))
                            .hover(|s| s.text_color(gpui::white()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.notifications.retain(|(_, _, e, _)| *e != expires);
                                cx.notify();
                            }))
                            .child("✕"),
                    )
                    .with_animation(
                        format!("toast-enter-{expires}"),
                        gpui::Animation::new(std::time::Duration::from_millis(160))
                            .with_easing(gpui::ease_out_quint()),
                        |toast, progress| toast.opacity(progress),
                    )
            }))
    }

    /// Voice-chat arena (web VoiceStage parity): theater for the focused
    /// stream, live-stream cards, and participant tiles. Rendered as an
    /// absolute overlay over the main pane while `arena_open`.
    fn render_arena(&mut self, cx: &mut Context<Self>, window: &Window) -> impl IntoElement {
        let viewport_h = logical_client_size(window).1;
        let self_id = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let participants = self.voice_participants.clone();
        let me = participants.iter().find(|p| p.user_id == self_id).cloned();
        let is_audience = me
            .as_ref()
            .and_then(|p| p.stage_role.as_deref())
            == Some("audience");
        let (channel_name, channel_is_stage) = self
            .voice_channel_id
            .as_ref()
            .and_then(|cid| {
                self.servers
                    .iter()
                    .flat_map(|s| s.channels.iter())
                    .find(|c| &c.id == cid)
                    .map(|c| (c.name.clone(), c.is_stage))
            })
            .unwrap_or_else(|| ("Voice".to_string(), false));
        let streamers: Vec<VoiceParticipantDto> = participants
            .iter()
            .filter(|p| p.streaming && p.user_id != self_id)
            .cloned()
            .collect();
        let focused_id = self.watching_user.clone();
        let focused_image = focused_id
            .as_ref()
            .and_then(|id| self.screen_images.get(id).cloned())
            .or_else(|| self.screen_image.clone());
        let self_preview = focused_id.is_none() && self.sharing_screen;
        let theater_image: Option<Arc<gpui::RenderImage>> = if focused_id.is_some() {
            focused_image.clone()
        } else if self_preview {
            self.self_preview_image.clone()
        } else {
            None
        };
        let focused_name = if self_preview {
            "You — live preview".to_string()
        } else if let Some(id) = &focused_id {
            participants
                .iter()
                .find(|p| &p.user_id == id)
                .map(|p| p.user.display_name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| self.watching_name.clone())
        } else {
            String::new()
        };
        let transport_of = |kind: &str, uid: &str| -> &'static str {
            match self.peer_transports.get(&format!("{kind}:{uid}")).map(|s| s.as_str()) {
                Some("p2p") => "Direct P2P",
                Some("relay") => "Tunnel Relay (NAT Bypass)",
                _ => "Connecting…",
            }
        };
        let focused_fps = focused_id
            .as_ref()
            .and_then(|id| self.stream_frame_stamps.get(id))
            .map(|stamps| {
                let now = now_ms();
                stamps.iter().filter(|t| now - **t <= 1_000).count()
            })
            .unwrap_or(0);
        let focused_res = theater_image
            .as_ref()
            .map(|img| format!("{}x{}", img.size(0).width.0, img.size(0).height.0))
            .unwrap_or_else(|| "—".to_string());
        let focused_bitrate = focused_id
            .as_ref()
            .and_then(|id| self.stream_bitrates.get(id))
            .map(|kbps| format!("{:.1} Mbps", *kbps as f32 / 1000.0))
            .unwrap_or_else(|| "—".to_string());
        let focused_rtt = focused_id
            .as_ref()
            .and_then(|id| {
                self.peer_rtts
                    .get(&format!("screen:{id}"))
                    .or_else(|| self.peer_rtts.get(id))
            })
            .map(|ms| format!("{ms} ms"))
            .unwrap_or_else(|| "—".to_string());
        let cards_h = if streamers.is_empty() { px(0.0) } else { px(92.0) };
        let banners_h = if self.voice_deafened || is_audience { px(30.0) } else { px(0.0) };
        let tiles_h = (viewport_h - px(48.0) - banners_h - px(360.0) - cards_h - px(150.0))
            .max(px(120.0));
        let is_owner = self
            .active_server
            .and_then(|i| self.servers.get(i))
            .map(|s| self.user.as_ref().map(|u| s.server.owner_id == u.id).unwrap_or(false))
            .unwrap_or(false);
        let voice_cid = self.voice_channel_id.clone().unwrap_or_default();

        let mut root = div()
            .id("voice-arena")
            .absolute()
            .left(px(theme::PAGE_X))
            .top_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col()
            .bg(theme::workspace_background())
            .border_l_1()
            .border_color(theme::divider())
            .child(
                div()
                    .h(px(theme::HEADER_H))
                    .bg(theme::pane_background(theme::bg_sidebar()))
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .border_b_1()
                    .border_color(theme::divider())
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_body()))
                            .child(format!("🔊 {channel_name}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_faint()))
                            .child(format!("{} connected", participants.len())),
                    )
                    .when(channel_is_stage, |d| {
                        d.child(
                            div()
                                .rounded_2xl()
                                .px_2()
                                .py_0()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgb(theme::accent()))
                                .text_color(gpui::white())
                                .child(if is_audience { "Stage • Audience" } else { "Stage • Speaker" }),
                        )
                    })
                    .child(div().flex_1())
                    .when(self.sharing_screen, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(
                                    div()
                                        .id("arena-quality")
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .bg(rgb(theme::bg_main()))
                                        .text_color(rgb(theme::text_body()))
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Stream quality — click to change".to_string(),
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let options =
                                                ["source", "2160p", "1440p", "1080p", "720p"];
                                            let cur = options
                                                .iter()
                                                .position(|r| {
                                                    *r == this.local_settings.stream_resolution
                                                })
                                                .unwrap_or(0);
                                            this.local_settings.stream_resolution =
                                                options[(cur + 1) % options.len()].to_string();
                                            this.persist_local_settings();
                                            this.apply_voice_settings();
                                            this.send_stream_update();
                                            this.status = format!(
                                                "Stream quality: {}",
                                                this.local_settings.stream_resolution
                                            )
                                            .into();
                                            cx.notify();
                                        }))
                                        .child(format!(
                                            "Quality {}",
                                            match self.local_settings.stream_resolution.as_str() {
                                                "source" => "Source",
                                                other => other,
                                            }
                                        )),
                                )
                                .child(
                                    div()
                                        .id("arena-fps")
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .bg(rgb(theme::bg_main()))
                                        .text_color(rgb(theme::text_body()))
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Frames per second — click to toggle 30/60"
                                                    .to_string(),
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.local_settings.stream_fps =
                                                if this.local_settings.stream_fps == 60 {
                                                    30
                                                } else {
                                                    60
                                                };
                                            this.persist_local_settings();
                                            this.apply_voice_settings();
                                            this.send_stream_update();
                                            this.status = format!(
                                                "Stream FPS: {}",
                                                this.local_settings.stream_fps
                                            )
                                            .into();
                                            cx.notify();
                                        }))
                                        .child(format!(
                                            "{} FPS",
                                            self.local_settings.stream_fps
                                        )),
                                )
                                .child(
                                    div()
                                        .id("arena-sound")
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(self.local_settings.system_audio, |b| {
                                            b.bg(rgb(theme::accent()))
                                                .text_color(gpui::white())
                                        })
                                        .when(!self.local_settings.system_audio, |b| {
                                            b.bg(rgb(theme::bg_main()))
                                                .text_color(rgb(theme::text_faint()))
                                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        })
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "System audio — click to toggle".to_string(),
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let on = !this.local_settings.system_audio;
                                            this.local_settings.system_audio = on;
                                            this.golive_system_audio = on;
                                            this.persist_local_settings();
                                            if let Some(tx) = &this.voice_tx {
                                                let _ = tx.send(
                                                    crate::services::voice::VoiceCommand::SetSystemAudio(on),
                                                );
                                            }
                                            this.send_stream_update();
                                            this.status =
                                                if on {
                                                    "Sharing system audio"
                                                } else {
                                                    "System audio off"
                                                }
                                                .into();
                                            cx.notify();
                                        }))
                                        .child(if self.local_settings.system_audio {
                                            "🔊 Sound"
                                        } else {
                                            "🔇 Sound"
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("arena-hud-toggle")
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(self.hud_visible, |b| {
                                b.bg(rgb(theme::accent())).text_color(gpui::white())
                            })
                            .when(!self.hud_visible, |b| {
                                b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_muted()))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hud_visible = !this.hud_visible;
                                cx.notify();
                            }))
                            .child("📊 HUD"),
                    )
                    .child(
                        div()
                            .id("arena-share")
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(self.sharing_screen, |b| {
                                b.bg(rgb(theme::red())).text_color(gpui::white())
                            })
                            .when(!self.sharing_screen && !is_audience, |b| {
                                b.bg(rgb(theme::accent())).text_color(gpui::white())
                            })
                            .when(!self.sharing_screen && is_audience, |b| {
                                b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_faint()))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_share_screen(cx);
                            }))
                            .child(if self.sharing_screen {
                                "⏹ Stop Stream"
                            } else if is_audience {
                                "🖥 Audience"
                            } else {
                                "🖥 Share Screen"
                            }),
                    )
                    .child(
                        div()
                            .id("arena-record")
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .when(self.recording, |b| {
                                b.bg(rgb(theme::red())).text_color(gpui::white())
                            })
                            .when(!self.recording, |b| {
                                b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_body()))
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_recording(cx);
                            }))
                            .child(if self.recording { "⏹ REC" } else { "● REC" }),
                    )
                    .child(
                        div()
                            .id("arena-close")
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .bg(rgb(theme::bg_main()))
                            .text_color(rgb(theme::text_body()))
                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.arena_open = false;
                                cx.notify();
                            }))
                            .child("💬 Text Chat"),
                    ),
            );
        if self.voice_deafened {
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_1()
                    .bg(rgb(theme::bg_elevated()))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::amber()))
                            .child("🔇 You're deafened — you can't hear anyone"),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("arena-undeafen")
                            .rounded_md()
                            .px_2()
                            .py_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .bg(rgb(theme::accent()))
                            .text_color(gpui::white())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_deafen(cx);
                            }))
                            .child("Undeafen"),
                    ),
            );
        }
        if is_audience {
            root = root.child(
                div()
                    .flex_none()
                    .px_4()
                    .py_1()
                    .bg(rgb(theme::bg_elevated()))
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child("You're muted as audience — the host can promote you to speak"),
            );
        }
        // Theater (letterboxed: preserve the stream aspect instead of
        // stretching it across the ultra-wide 340px-tall panel)
        let theater_box_w =
            (logical_client_size(window).0 - px(theme::PAGE_X + 32.0)).max(px(320.0));
        let theater_box_h = px(340.0);
        let (fit_w, fit_h) = theater_image
            .as_ref()
            .map(|img| {
                let iw = img.size(0).width.0.max(1) as f32;
                let ih = img.size(0).height.0.max(1) as f32;
                let scale =
                    (f32::from(theater_box_w) / iw).min(f32::from(theater_box_h) / ih);
                (px(iw * scale), px(ih * scale))
            })
            .unwrap_or((theater_box_w, theater_box_h));
        let mut theater = div()
            .id("arena-theater")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .mx_4()
            .mt_3()
            .h(px(340.0))
            .rounded_xl()
            .overflow_hidden()
            .relative()
            .bg(rgb(0x000000))
            .cursor_pointer()
            .on_click(cx.listener(|_, _, window, _| {
                window.toggle_fullscreen();
            }));
        theater = theater.child(
            if let Some(image) = &theater_image {
                // Click handler on the wrapper (not just the theater
                // parent): clicks landing on the image child itself must
                // still toggle fullscreen.
                div()
                    .id("arena-theater-img")
                    .w(fit_w)
                    .h(fit_h)
                    .cursor_pointer()
                    .on_click(cx.listener(|_, _, window, cx| {
                        cx.stop_propagation();
                        window.toggle_fullscreen();
                    }))
                    .child(
                        gpui::img(gpui::ImageSource::Render(image.clone()))
                            .w_full()
                            .h_full(),
                    )
                    .into_any()
            } else {
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(rgb(theme::text_faint()))
                    .child(if self.sharing_screen {
                        "Your share is live — preview starting…"
                    } else if streamers.is_empty() {
                        "No one is streaming — share your screen or watch from the cards below"
                    } else {
                        "Click a stream card or a participant's Watch button to view"
                    })
                    .into_any()
            },
        );
        if theater_image.is_some() {
            theater = theater.child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .left(px(8.0))
                    .rounded_2xl()
                    .px_2()
                    .py_0()
                    .bg(rgb(theme::red()))
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui::white())
                    .child("🔴 LIVE"),
            );
            let transport_label = if self_preview {
                "Direct P2P".to_string()
            } else if let Some(id) = &focused_id {
                transport_of("screen", id).to_string()
            } else {
                String::new()
            };
            theater = theater.child(
                div()
                    .absolute()
                    .bottom(px(8.0))
                    .left(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .rounded_2xl()
                            .px_2()
                            .py_0()
                            .bg(rgb(theme::bg_elevated()))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::white())
                            .child(format!("@{focused_name}")),
                    )
                    .when(!transport_label.is_empty(), |d| {
                        d.child(
                            div()
                                .rounded_2xl()
                                .px_2()
                                .py_0()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .when(transport_label.contains("Relay"), |b| {
                                    b.bg(rgb(theme::amber())).text_color(rgb(theme::bg_hover()))
                                })
                                .when(!transport_label.contains("Relay"), |b| {
                                    b.bg(rgb(theme::green())).text_color(gpui::white())
                                })
                                .child(transport_label.clone()),
                        )
                    }),
            );
            if self.hud_visible {
                let hud_lines = if self_preview {
                    format!(
                        "FPS: {}\nResolution: {}\nCodec: H.264\nBitrate: {} Mbps",
                        self.local_settings.stream_fps,
                        self.local_settings.stream_resolution,
                        self.local_settings.stream_bitrate_kbps / 1000
                    )
                } else {
                    format!(
                        "FPS: {focused_fps}\nResolution: {focused_res}\nBitrate: {focused_bitrate}\nRTT: {focused_rtt}\nCodec: H.264\nTransport: {}",
                        focused_id
                            .as_ref()
                            .map(|id| transport_of("screen", id))
                            .unwrap_or("—")
                    )
                };
                theater = theater.child(
                    div()
                        .absolute()
                        .top(px(8.0))
                        .right(px(8.0))
                        .rounded_lg()
                        .bg(rgb(theme::bg_elevated()))
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(theme::text_body()))
                        .child(hud_lines),
                );
            }
            theater = theater.child(
                div()
                    .absolute()
                    .bottom(px(8.0))
                    .right(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("arena-theater-pip")
                            .rounded_2xl()
                            .px_2()
                            .py_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .bg(rgb(theme::bg_elevated()))
                            .text_color(gpui::white())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.arena_open = false;
                                cx.notify();
                            }))
                            .child("💬 Chat (PiP)"),
                    )
                    .child(
                        div()
                            .id("arena-theater-fullscreen")
                            .rounded_2xl()
                            .px_2()
                            .py_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .bg(rgb(theme::bg_elevated()))
                            .text_color(gpui::white())
                            .on_click(cx.listener(|_, _, window, cx| {
                                cx.stop_propagation();
                                window.toggle_fullscreen();
                            }))
                            .child("⛶ Fullscreen"),
                    )
                    .when(focused_id.is_some() && !self_preview, |d| {
                        d.child(
                            div()
                                .id("arena-leave-stream")
                                .rounded_2xl()
                                .px_2()
                                .py_0()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .bg(rgb(theme::red()))
                                .text_color(gpui::white())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.stop_watching(cx);
                                }))
                                .child("Leave Stream"),
                        )
                    }),
            );
        }
        root = root.child(theater);
        // Live-stream cards
        if !streamers.is_empty() {
            let cards = streamers.iter().map(|p| {
                let voice_cid = voice_cid.clone();
                let uid = p.user_id.clone();
                let uname = p.user.display_name.clone();
                let is_watching = self.watched_users.iter().any(|u| u == &p.user_id);
                let is_focused = focused_id.as_deref() == Some(p.user_id.as_str());
                let res = self
                    .screen_images
                    .get(&p.user_id)
                    .or_else(|| self.camera_images.get(&p.user_id))
                    .map(|img| format!("{}x{}", img.size(0).width.0, img.size(0).height.0))
                    .unwrap_or_else(|| "…".to_string());
                let fps_now = self
                    .stream_frame_stamps
                    .get(&p.user_id)
                    .map(|stamps| {
                        let now = now_ms();
                        stamps.iter().filter(|t| now - **t <= 1_000).count()
                    })
                    .unwrap_or(0);
                let is_camera = self.camera_images.contains_key(&p.user_id);
                let stats_line = if is_camera {
                    // Camera publishes at a fixed 30 FPS (never the screen FPS).
                    format!("📷 Camera • {res} • 30 FPS")
                } else {
                    let mut parts = vec![format!("🔴 LIVE • {res}")];
                    if fps_now > 0 {
                        parts.push(format!("{fps_now} FPS"));
                    }
                    if let Some(kbps) = self.stream_bitrates.get(&p.user_id) {
                        parts.push(format!("{:.1} Mbps", *kbps as f32 / 1000.0));
                    }
                    parts.join(" • ")
                };
                let profile = p.user.clone();
                div()
                    .id(format!("stream-card-{uid}"))
                    .w(px(220.0))
                    .flex_none()
                    .rounded_xl()
                    .bg(rgb(theme::bg_sidebar()))
                    .border_1()
                    .border_color(rgb(theme::bg_hover()))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(theme::accent())))
                    .on_click({
                        let uid = uid.clone();
                        let uname = uname.clone();
                        let voice_cid = voice_cid.clone();
                        cx.listener(move |this, _, _, cx| {
                            if this.watched_users.iter().any(|u| u == &uid) {
                                this.watching_user = Some(uid.clone());
                                this.watching_name = uname.clone();
                                this.screen_image = this.screen_images.get(&uid).cloned();
                                cx.notify();
                            } else {
                                this.toggle_watch(
                                    uid.clone(),
                                    uname.clone(),
                                    voice_cid.clone(),
                                    cx,
                                );
                            }
                        })
                    })
                    .on_mouse_down(gpui::MouseButton::Right, {
                        let u2 = profile.clone();
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            this.open_user_menu(u2.clone(), event.position, cx);
                        })
                    })
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(32.0))
                                    .flex_none()
                                    .rounded_2xl()
                                    .overflow_hidden()
                                    .bg(rgb(parse_hex_color(&p.user.avatar_color)))
                                    .child(
                                        if let Some(url) =
                                            p.user.avatar_url.as_ref().filter(|u| !u.is_empty())
                                        {
                                            gpui::img(format!(
                                                "{}{}",
                                                self.base_url.trim_end_matches('/'),
                                                url
                                            ))
                                            .size_full()
                                            .into_any()
                                        } else {
                                            div()
                                                .w_full()
                                                .h_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(gpui::white())
                                                .child(
                                                    p.user
                                                        .display_name
                                                        .chars()
                                                        .next()
                                                        .map(|c| c.to_string())
                                                        .unwrap_or_else(|| "?".to_string()),
                                                )
                                                .into_any()
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::text_body()))
                                            .child(uname.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_faint()))
                                            .child(stats_line.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                div()
                                    .id(format!("stream-card-watch-{uid}"))
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .when(is_focused, |b| {
                                        b.bg(rgb(theme::green())).text_color(gpui::white())
                                    })
                                    .when(!is_focused, |b| {
                                        b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_body()))
                                    })
                                    .on_click({
                                        let uid = uid.clone();
                                        let uname = uname.clone();
                                        let voice_cid = voice_cid.clone();
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if this.watched_users.iter().any(|u| u == &uid) {
                                                this.watching_user = Some(uid.clone());
                                                this.watching_name = uname.clone();
                                                this.screen_image =
                                                    this.screen_images.get(&uid).cloned();
                                                cx.notify();
                                            } else {
                                                this.toggle_watch(
                                                    uid.clone(),
                                                    uname.clone(),
                                                    voice_cid.clone(),
                                                    cx,
                                                );
                                            }
                                        })
                                    })
                                    .child(if is_focused {
                                        "Watching"
                                    } else if is_watching {
                                        "Focus"
                                    } else {
                                        "📺 Watch"
                                    }),
                            )
                            .child(
                                div()
                                    .id(format!("stream-card-fullscreen-{uid}"))
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .cursor_pointer()
                                    .bg(rgb(theme::bg_main()))
                                    .text_color(rgb(theme::text_body()))
                                    .on_click(cx.listener({
                                        let uid2 = uid.clone();
                                        let uname2 = uname.clone();
                                        let voice_cid2 = voice_cid.clone();
                                        move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.start_watching(uid2.clone(), uname2.clone(), voice_cid2.clone(), cx);
                                            window.toggle_fullscreen();
                                        }
                                    }))
                                    .child("⛶"),
                            )
                            .child(
                                div()
                                    .id(format!("stream-card-profile-{uid}"))
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .cursor_pointer()
                                    .bg(rgb(theme::bg_main()))
                                    .text_color(rgb(theme::text_body()))
                                    .on_click({
                                        let u = profile.clone();
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.open_profile(u.clone(), cx);
                                        })
                                        })
                                        .on_mouse_down(gpui::MouseButton::Right, {
                                            let u2 = profile.clone();
                                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                this.open_user_menu(u2.clone(), event.position, cx);
                                            })
                                        })
                                    .child("Profile"),
                            ),
                    )
            });
            root = root.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .px_4()
                    .pt_3()
                    .children(cards),
            );
        }
        // Participant tiles
        root = root
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(theme::text_faint()))
                    .child(format!("PARTICIPANTS — {}", participants.len())),
            )
            .child(
                div()
                    .id("arena-tiles-scroll")
                    .flex_none()
                    .h(tiles_h)
                    .overflow_y_scroll()
                    .px_4()
                    .pb_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_3()
                            .children(participants.iter().map(|p| {
                                let voice_cid = voice_cid.clone();
                                let is_self = p.user_id == self_id;
                                let vol_pct = (self
                                    .user_volumes
                                    .get(&p.user_id)
                                    .copied()
                                    .unwrap_or(1.0)
                                    * 100.0) as i32;
                                let avatar_border = if p.speaking {
                                    theme::green()
                                } else if p.muted {
                                    theme::red()
                                } else {
                                    theme::bg_sidebar()
                                };
                                let stream_fps_now = self
                                    .stream_frame_stamps
                                    .get(&p.user_id)
                                    .map(|stamps| {
                                        let now = now_ms();
                                        stamps
                                            .iter()
                                            .filter(|t| now - **t <= 1_000)
                                            .count()
                                    })
                                    .unwrap_or(0);
                                let status_line = if self.camera_images.contains_key(&p.user_id) {
                                    // Camera publishes at a fixed 30 FPS; never
                                    // fall through to the screen-share FPS.
                                    "Camera • 30 FPS".to_string()
                                } else if p.streaming {
                                    let fps = if stream_fps_now > 0 {
                                        stream_fps_now
                                    } else if is_self {
                                        self.local_settings.stream_fps as usize
                                    } else {
                                        0
                                    };
                                    let mut parts = vec!["Streaming".to_string()];
                                    if fps > 0 {
                                        parts.push(format!("{fps} FPS"));
                                    }
                                    if let Some(kbps) = self.stream_bitrates.get(&p.user_id) {
                                        parts.push(format!("{:.1} Mbps", *kbps as f32 / 1000.0));
                                    }
                                    parts.join(" • ")
                                } else if p.speaking {
                                    "Speaking".to_string()
                                } else {
                                    match transport_of("voice", &p.user_id) {
                                        "Direct P2P" => "Voice • Direct P2P".to_string(),
                                        "Tunnel Relay (NAT Bypass)" => {
                                            "Voice • Tunnel Relay".to_string()
                                        }
                                        _ => "Voice".to_string(),
                                    }
                                };
                                let vol_uid = p.user_id.clone();
                                let profile = p.user.clone();
                                let mut tile = div()
                                    .id(format!("arena-tile-{}", p.user_id))
                                    .on_drag(
                                        DragParticipant {
                                            user_id: p.user_id.clone(),
                                            user_name: p.user.display_name.clone(),
                                        },
                                        |info: &DragParticipant, _position, _, cx| {
                                            let name = info.user_name.clone();
                                            cx.new(|_| DragPreview { name })
                                        },
                                    )
                                    .on_mouse_down(gpui::MouseButton::Right, {
                                        let u2 = profile.clone();
                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            this.open_user_menu(u2.clone(), event.position, cx);
                                        })
                                    })
                                    .w(px(196.0))
                                    .flex_none()
                                    .rounded_xl()
                                    .bg(rgb(theme::bg_sidebar()))
                                    .border_2()
                                    .border_color(rgb(if p.speaking {
                                        theme::green()
                                    } else {
                                        theme::bg_hover()
                                    }))
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id(format!("arena-avatar-{}", p.user_id))
                                            .size(px(56.0))
                                            .when(
                                                self.camera_images.contains_key(&p.user_id),
                                                |d| d.w(px(112.0)).h(px(63.0)),
                                            )
                                            .rounded_2xl()
                                            .overflow_hidden()
                                            .border_3()
                                            .border_color(rgb(avatar_border))
                                            .bg(rgb(parse_hex_color(&p.user.avatar_color)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_lg()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(gpui::white())
                                            .on_click({
                                                let u = profile.clone();
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_profile(u.clone(), cx);
                                                })
                                                })
                                                .on_mouse_down(gpui::MouseButton::Right, {
                                                    let u2 = profile.clone();
                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                    })
                                                })
                                            .child(
                                                if let Some(cam) =
                                                    self.camera_images.get(&p.user_id)
                                                {
                                                    gpui::img(gpui::ImageSource::Render(
                                                        cam.clone(),
                                                    ))
                                                    .size_full()
                                                    .into_any()
                                                } else if let Some(url) = p
                                                    .user
                                                    .avatar_url
                                                    .as_ref()
                                                    .filter(|u| !u.is_empty())
                                                {
                                                    gpui::img(format!(
                                                        "{}{}",
                                                        self.base_url.trim_end_matches('/'),
                                                        url
                                                    ))
                                                    .size_full()
                                                    .into_any()
                                                } else {
                                                    div()
                                                        .child(
                                                            p.user
                                                                .display_name
                                                                .chars()
                                                                .next()
                                                                .map(|c| c.to_string())
                                                                .unwrap_or_else(|| {
                                                                    "?".to_string()
                                                                }),
                                                        )
                                                        .into_any()
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .when(p.speaking, |d| {
                                                d.text_color(rgb(theme::green()))
                                            })
                                            .when(!p.speaking, |d| {
                                                d.text_color(rgb(theme::text_body()))
                                            })
                                            .child(p.user.display_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::text_faint()))
                                            .child(status_line),
                                    );
                                let mut badges = div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_1();
                                if let Some(role) = &p.stage_role {
                                    badges = badges.child(
                                        div()
                                            .rounded_2xl()
                                            .px_2()
                                            .py_0()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .bg(rgb(theme::accent()))
                                            .text_color(gpui::white())
                                            .child(if role == "speaker" {
                                                "Speaker".to_string()
                                            } else {
                                                "Audience".to_string()
                                            }),
                                    );
                                }
                                if p.muted {
                                    badges = badges.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::red()))
                                            .child("🎙✕ muted"),
                                    );
                                }
                                if p.deafened {
                                    badges = badges.child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(theme::red()))
                                            .child("🎧✕ deafened"),
                                    );
                                }
                                tile = tile.child(badges);
                                if !is_self {
                                    let minus_uid = vol_uid.clone();
                                    let plus_uid = vol_uid.clone();
                                    tile = tile.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(format!("arena-vol-minus-{vol_uid}"))
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_0()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::bg_main()))
                                                    .text_color(rgb(theme::text_muted()))
                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.adjust_user_volume(minus_uid.clone(), -0.25, cx);
                                                    }))
                                                    .child("−"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(theme::text_muted()))
                                                    .child(format!("{vol_pct}%")),
                                            )
                                            .child(
                                                div()
                                                    .id(format!("arena-vol-plus-{vol_uid}"))
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_0()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .bg(rgb(theme::bg_main()))
                                                    .text_color(rgb(theme::text_muted()))
                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.adjust_user_volume(plus_uid.clone(), 0.25, cx);
                                                    }))
                                                    .child("+"),
                                            ),
                                    );
                                }
                                if p.streaming && !is_self {
                                    let uid = p.user_id.clone();
                                    let uname = p.user.display_name.clone();
                                    let is_watching = self.watched_users.iter().any(|u| u == &p.user_id);
                                    tile = tile.child(
                                        div()
                                            .id(format!("arena-tile-watch-{uid}"))
                                            .rounded_md()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .when(is_watching, |b| {
                                                b.bg(rgb(theme::green())).text_color(gpui::white())
                                            })
                                            .when(!is_watching, |b| {
                                                b.bg(rgb(theme::accent())).text_color(gpui::white())
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_watch(uid.clone(), uname.clone(), voice_cid.clone(), cx);
                                            }))
                                            .child(if is_watching { "Watching" } else { "📺 Watch" }),
                                    );
                                }
                                if is_owner && channel_is_stage && !is_self {
                                    let uid = p.user_id.clone();
                                    let to_speaker = p.stage_role.as_deref() != Some("speaker");
                                    tile = tile.child(
                                        div()
                                            .id(format!("arena-tile-promote-{uid}"))
                                            .rounded_md()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .px_2()
                                            .py_1()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .bg(rgb(theme::bg_main()))
                                            .text_color(rgb(theme::text_body()))
                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_stage_speaker(uid.clone(), to_speaker, cx);
                                            }))
                                            .child(if to_speaker {
                                                "Make Speaker"
                                            } else {
                                                "Move to Audience"
                                            }),
                                    );
                                }
                                tile.into_any()
                            })),
                    ),
            );
        root
    }

    fn render_workspace(
        &mut self,
        cx: &mut Context<Self>,
        window: &Window,
    ) -> impl IntoElement {
        let active_server = self
            .active_server
            .and_then(|i| self.servers.get(i));
        let active_channel = active_server.and_then(|s| {
            self.active_channel
                .as_ref()
                .and_then(|id| s.channels.iter().find(|c| &c.id == id))
        });
        let friends_mgmt = self.show_friends && self.active_dm.is_none();
        let friends_tab = self.friends_tab.clone();
        let show_pending_tab = friends_tab == "all" || friends_tab == "pending";
        let show_friends_tab = friends_tab == "all" || friends_tab == "online";
        let show_blocked_tab = friends_tab == "all" || friends_tab == "blocked";
        let sidebar_server = if self.show_friends { None } else { active_server };
        let header_label = if friends_mgmt {
            "Friends".to_string()
        } else if let Some((_, _, peer_name)) = &self.active_dm {
            format!("@{peer_name}")
        } else {
            active_channel
                .map(|c| format!("# {}", c.name))
                .unwrap_or_else(|| "Select a channel".to_string())
        };
        let dm_unread_total: u32 = self
            .dm_threads
            .iter()
            .map(|t| self.unread_counts.get(&t.channel_id).copied().unwrap_or(0))
            .sum();
        let dm_in_call = match (&self.voice_channel_id, &self.active_dm) {
            (Some(vid), Some((cid, _, _))) => vid == cid,
            _ => false,
        };
        let dm_ringing = match (&self.outgoing_call, &self.active_dm) {
            (Some(call), Some((cid, _, _))) => &call.channel_id == cid,
            _ => false,
        };
        let friends_online_count = self
            .friends
            .iter()
            .filter(|f| f.status == "accepted" && f.user.presence == "online")
            .count();
        let sorted_members: Vec<UserDto> = {
            let mut members: Vec<UserDto> = active_server
                .map(|s| s.members.clone())
                .unwrap_or_default();
            let rank = |p: &str| match p {
                "online" => 0,
                "idle" => 1,
                "dnd" => 2,
                "invisible" => 3,
                _ => 4,
            };
            members.sort_by(|a, b| {
                rank(&a.presence)
                    .cmp(&rank(&b.presence))
                    .then(a.display_name.cmp(&b.display_name))
            });
            if self.members_online_only {
                members.retain(|m| {
                    m.presence == "online" || m.presence == "idle" || m.presence == "dnd"
                });
            }
            members
        };
        let reply_banner = self.replying_to.clone();
        let new_divider_id: Option<String> = {
            let self_id = self.user.as_ref().map(|u| u.id.clone());
            self.active_channel
                .as_ref()
                .and_then(|cid| self.last_read_ids.get(cid))
                .and_then(|last_id| {
                    let start = self
                        .messages
                        .iter()
                        .position(|m| &m.id == last_id)
                        .map(|ix| ix + 1)
                        .unwrap_or(0);
                    self.messages
                        .iter()
                        .skip(start)
                        .find(|m| {
                            self_id
                                .as_ref()
                                .map(|sid| &m.author_id != sid)
                                .unwrap_or(true)
                        })
                        .map(|m| m.id.clone())
                })
        };
        let invite_code = active_server
            .map(|s| s.server.invite_code.clone())
            .unwrap_or_default();
        let is_server_owner_view = active_server
            .map(|s| {
                self.user
                    .as_ref()
                    .map(|u| s.server.owner_id == u.id)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        let can_manage_channels_view = active_server
            .map(|s| {
                self.user
                    .as_ref()
                    .map(|u| effective_perms(s, &u.id, None) & 16 != 0)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        let channel_topic = if self.show_friends {
            String::new()
        } else {
            active_channel.map(|c| c.topic.clone()).unwrap_or_default()
        };
        // GPUI 0.3 scroll divs size to content even with flex_1/min_h_0
        // (verified by screenshot), so scroll heights are budgeted from
        // the viewport with measured sibling sizes. Keep these in sync
        // with the actual chrome: header 48; typing row 20+border;
        // composer wrapper py_3=24; card py_2=16 + gap 4; text field 38;
        // action row ~26 (base zone 132 with slack). Voice bar: py_2 16 +
        // status box ~48 + gap 8 + glyph row ~40 = ~112 (budget 118).
        let (viewport_w, viewport_h) = logical_client_size(window);
        let show_member_panel = self.show_members && !self.show_friends && active_server.is_some();
        let dm_peer = self.active_dm.as_ref().filter(|_| self.show_friends).and_then(|(channel_id, peer_id, _)| {
            self.dm_threads.iter().find(|thread| &thread.channel_id == channel_id)
                .map(|thread| &thread.peer)
                .or_else(|| self.friends.iter().find(|friend| &friend.user.id == peer_id).map(|friend| &friend.user))
                .cloned()
        });
        let show_dm_profile = self.show_dm_profile && dm_peer.is_some();
        let dm_panel_width = px(264.0);
        let right_w = if show_member_panel {
            232.0
        } else if show_dm_profile {
            f32::from(dm_panel_width)
        } else {
            0.0
        };
        let members_list_h = (viewport_h - px(64.0)).max(px(120.0));
        let voice_bar_h = if self.voice_channel_id.is_some() {
            px(118.0)
        } else {
            px(0.0)
        };
        let channels_h = (viewport_h - px(48.0) - px(54.0) - voice_bar_h).max(px(120.0));
        let mut composer_zone_h = if friends_mgmt { px(0.0) } else { px(132.0) };
        if self.replying_to.is_some() && !friends_mgmt {
            composer_zone_h += px(28.0);
        }
        if self.editing_message.is_some() && !friends_mgmt {
            composer_zone_h += px(28.0);
        }
        if self.emoji_open && !friends_mgmt {
            composer_zone_h += px(32.0);
        }
        if !self.pending_attachments.is_empty() && !friends_mgmt {
            composer_zone_h += px(28.0);
        }
        if !self.mention_suggestions.is_empty() && !friends_mgmt {
            composer_zone_h += px(8.0 + 32.0 * self.mention_suggestions.len() as f32);
        }
        let messages_h = (viewport_h
            - px(48.0)
            - composer_zone_h
            - if self.status.is_empty() {
                px(0.0)
            } else {
                px(26.0)
            }
            - if self.watching_user.is_some() {
                px(360.0)
            } else {
                px(0.0)
            })
        .max(px(120.0));
        // Main column width pinned from the logical viewport (flex basis
        // sizing overflowed with scroll content in GPUI 0.3).
        let main_w =
            (viewport_w - px(theme::PAGE_X + right_w)).max(px(320.0));
        // Letterbox fit for the in-chat stream panel (same 340px box issue
        // as the arena theater: never stretch the frame).
        let (screen_fit_w, screen_fit_h) = self
            .screen_image
            .as_ref()
            .map(|img| {
                let box_w = (main_w - px(32.0)).max(px(320.0));
                let box_h = px(340.0);
                let iw = img.size(0).width.0.max(1) as f32;
                let ih = img.size(0).height.0.max(1) as f32;
                let scale = (f32::from(box_w) / iw).min(f32::from(box_h) / ih);
                (px(iw * scale), px(ih * scale))
            })
            .unwrap_or(((main_w - px(32.0)).max(px(320.0)), px(340.0)));

        let has_incoming = self.friends.iter().any(|f| f.status == "pending_incoming");
        let friend_search_query = self
            .friend_search_input
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let friend_input_empty = self.friend_input.read(cx).text().trim().is_empty();
        let vw_logical_w = f32::from(viewport_w);
        let has_outgoing = self.friends.iter().any(|f| f.status == "pending_outgoing");
        let has_accepted = self.friends.iter().any(|f| f.status == "accepted");
        let slowmode_remaining = self.slowmode_remaining_ms();
        let locked_for_me = active_channel.map(|c| c.is_locked).unwrap_or(false)
            && !active_server
                .map(|s| {
                    self.user
                        .as_ref()
                        .map(|u| s.server.owner_id == u.id)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
        let now = now_ms();
        self.typing.retain(|(_, _, expires)| *expires > now);
        let composer_len = self.composer.read(cx).text().chars().count();
        let typing_label = if self.typing.is_empty() {
            String::new()
        } else {
            format!(
                "{} is typing…",
                self.typing
                    .iter()
                    .map(|(_, name, _)| name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };

        let voice_channel_name = self
            .voice_channel_id
            .as_ref()
            .and_then(|vid| {
                active_server.and_then(|s| s.channels.iter().find(|c| &c.id == vid))
            })
            .map(|c| c.name.clone())
            .unwrap_or_else(|| {
                self.active_dm
                    .as_ref()
                    .filter(|(cid, _, _)| self.voice_channel_id.as_ref() == Some(cid))
                    .map(|(_, _, name)| name.clone())
                    .unwrap_or_default()
            });
        let my_stage_audience = self
            .voice_participants
            .iter()
            .find(|p| self.user.as_ref().map(|u| u.id == p.user_id).unwrap_or(false))
            .and_then(|p| p.stage_role.as_deref())
            == Some("audience");

                                    let text_channel_rows: Vec<gpui::Stateful<gpui::Div>> = sidebar_server.map(|s| {
                                        let my_id = self
                                            .user
                                            .as_ref()
                                            .map(|u| u.id.clone())
                                            .unwrap_or_default();
                                        let mut sorted_refs: Vec<&ChannelDto> = s
                                            .channels
                                            .iter()
                                            .filter(|c| {
                                                c.kind == "text"
                                                    && can_view_channel(s, &my_id, &c.id)
                                            })
                                            .collect();
                                        sorted_refs.sort_by_key(|c| {
                                            c.category_id
                                                .as_ref()
                                                .and_then(|cid| {
                                                    s.categories.iter().position(|cat| &cat.id == cid)
                                                })
                                                .unwrap_or(usize::MAX)
                                        });
                                        let grouped: Vec<(Option<(String, String)>, ChannelDto)> =
                                            sorted_refs
                                                .iter()
                                                .enumerate()
                                                .map(|(ix, c)| {
                                                    let header =
                                                        if ix == 0
                                                            || sorted_refs[ix - 1].category_id
                                                                != c.category_id
                                                        {
                                                            c.category_id
                                                                .as_ref()
                                                                .and_then(|cid| {
                                                                    s.categories.iter().find(
                                                                        |cat| &cat.id == cid,
                                                                    )
                                                                })
                                                                .map(|cat| {
                                                                    (
                                                                        cat.id.clone(),
                                                                        cat.name.to_uppercase(),
                                                                    )
                                                                })
                                                        } else {
                                                            None
                                                        };
                                                    (header, (*c).clone())
                                                })
                                                .collect();
                                        grouped.into_iter().flat_map(|(header, c)| {
                                            let mut out: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
                                            let collapsed = header
                                                .as_ref()
                                                .map(|(id, _)| self.collapsed_categories.contains(id))
                                                .unwrap_or(false);
                                            if let Some((cat_id, label)) = &header {
                                                let cat_toggle = cat_id.clone();
                                                let cat_del = cat_id.clone();
                                                let is_owner_cat = self
                                                    .active_server
                                                    .and_then(|i| self.servers.get(i))
                                                    .map(|srv| {
                                                        self.user
                                                            .as_ref()
                                                            .map(|u| srv.server.owner_id == u.id)
                                                            .unwrap_or(false)
                                                    })
                                                    .unwrap_or(false);
                                                out.push(
                                                    div()
                                                        .id(format!("cat-{cat_id}"))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1()
                                                        .px_2()
                                                        .pt_2()
                                                        .child(
                                                            div()
                                                                .id(format!("cat-toggle-{cat_id}"))
                                                                .cursor_pointer()
                                                                .text_xs()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(gpui::white()))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    if !this.collapsed_categories.remove(&cat_toggle) {
                                                                        this.collapsed_categories.insert(cat_toggle.clone());
                                                                    }
                                                                    cx.notify();
                                                                }))
                                                                .child(if collapsed { "▸" } else { "▾" }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child(label.clone()),
                                                        )
                                                        .child(div().flex_1())
                                                        .when(is_owner_cat, |d| {
                                                            let cat_rename = cat_id.clone();
                                                            let cat_label = label.clone();
                                                            d.child(
                                                                div()
                                                                    .id(format!("cat-rename-{cat_id}"))
                                                                    .px_1()
                                                                    .text_xs()
                                                                    .cursor_pointer()
                                                                    .text_color(rgb(theme::text_faint()))
                                                                    .hover(|s| s.text_color(gpui::white()))
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        this.editing_category_id =
                                                                            Some(cat_rename.clone());
                                                                        this.category_name_input.update(cx, |f, cx| {
                                                                            f.set_text(cx, &cat_label)
                                                                        });
                                                                        this.modal = Modal::CreateCategory;
                                                                        cx.notify();
                                                                    }))
                                                                    .child("✏️"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(format!("cat-del-{cat_id}"))
                                                                    .px_1()
                                                                    .text_xs()
                                                                    .cursor_pointer()
                                                                    .text_color(rgb(theme::text_faint()))
                                                                    .hover(|s| s.text_color(rgb(theme::red())))
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        let cat_id = cat_del.clone();
                                                                        if let Some(server_id) = this.active_server_id() {
                                                                            this.mutation_task(
                                                                                cx,
                                                                                move |client| {
                                                                                    client.delete_category(&server_id, &cat_id)
                                                                                },
                                                                                |view, cx| {
                                                                                    view.status = "Category deleted".into();
                                                                                    view.load_servers(cx);
                                                                                },
                                                                            );
                                                                        }
                                                                    }))
                                                                    .child("✕"),
                                                            )
                                                        }),
                                                );
                                            }
                                                let cid = c.id.clone();
                                                let is_active = self.active_channel.as_deref() == Some(cid.as_str());
                                                let unread = self.unread_counts.get(&cid).copied().unwrap_or(0);
                                                let mentions = self.mention_counts.get(&cid).copied().unwrap_or(0);
                                                let is_owner_row = self
                                                    .active_server
                                                    .and_then(|i| self.servers.get(i))
                                                    .map(|s| {
                                                        self.user
                                                            .as_ref()
                                                            .map(|u| s.server.owner_id == u.id)
                                                            .unwrap_or(false)
                                                    })
                                                    .unwrap_or(false);
                                                let del_cid = cid.clone();
                                                let lock_cid = cid.clone();
                                                let row = div()
                                                    .id(format!("channel-{cid}"))
                                                    .relative()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_sm()
                                                    .cursor_pointer()
                                                    .when(!is_active, |d| {
                                                        d.hover(|s| s.bg(rgb(theme::bg_hover())))
                                                    })
                                                    .when(is_active, |d| {
                                                        d.bg(rgb(theme::bg_active()))
                                                            .text_color(rgb(theme::text_primary()))
                                                    })
                                                    .when(!is_active && unread == 0, |d| {
                                                        d.text_color(rgb(theme::text_muted()))
                                                    })
                                                    .when(!is_active && unread > 0, |d| {
                                                        d.text_color(rgb(theme::text_primary()))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.select_channel(cid.clone(), cx);
                                                    }))
                                                    .when(is_active, |d| {
                                                        d.child(
                                                            div()
                                                                .absolute()
                                                                .left_0()
                                                                .top(px(6.0))
                                                                .w(px(3.0))
                                                                .h(px(20.0))
                                                                .rounded_2xl()
                                                                .bg(rgb(theme::horn_gold())),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(format!(
                                                                "# {}{}",
                                                                c.name,
                                                                if c.slowmode_seconds > 0 {
                                                                    format!(" ⏳{}s", c.slowmode_seconds)
                                                                } else {
                                                                    String::new()
                                                                }
                                                            )),
                                                    )
                                                    .when(unread > 0 || mentions > 0, |d| {
                                                        d.child(
                                                            div()
                                                                .flex_none()
                                                                .rounded_2xl()
                                                                .px_2()
                                                                .py_0()
                                                                .bg(rgb(theme::red()))
                                                                .text_color(gpui::white())
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .child(format!(
                                                                    "{}",
                                                                    if mentions > 0 {
                                                                        mentions
                                                                    } else {
                                                                        unread
                                                                    }
                                                                )),
                                                        )
                                                    })
                                                    .when(is_owner_row, |d| {
                                                        d.child(
                                                            div()
                                                                .id(format!("del-{del_cid}"))
                                                                .flex_none()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(rgb(theme::red())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.delete_channel(del_cid.clone(), cx);
                                                                }))
                                                                .child(icon("x", 12.0, theme::text_faint())),
                                                        )
                                                    })
                                                    .when(is_owner_row, |row| {
                                                    row.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                        cx.stop_propagation();
                                                        this.channel_menu = Some((lock_cid.clone(), event.position));
                                                        cx.notify();
                                                    }))
                                                });
                                            if !collapsed {
                                                out.push(row);
                                            }
                                            out
                                        }).collect::<Vec<_>>()
                                    }).unwrap_or_default();

        div()
            .id("workspace")
            .size_full()
            .flex()
            .flex_row()
            .flex_nowrap()
            .overflow_hidden()
            .bg(theme::workspace_background())
            // Server rail
            .child(
                div()
                    .id("server-rail")
                    .w(px(theme::RAIL_W))
                    .h_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .bg(theme::pane_background(theme::bg_rail()))
                    .border_r_1()
                    .border_color(theme::divider())
                    .overflow_y_scroll()
                    .child(
                        div()
                            .id("nav-logo")
                            .tooltip(|_, cx| {
                                cx.new(|_| TextTip {
                                    label: "Direct Messages & Friends".to_string(),
                                })
                                .into()
                            })
                            .size(px(48.0))
                            .relative()
                            .rounded_full()
                            .hover(|s| s.rounded(px(15.0)))
                            .when(self.show_friends && self.active_dm.is_none(), |d| {
                                d.rounded(px(15.0))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if self.show_friends && self.active_dm.is_none() {
                                rgb(theme::accent())
                            } else {
                                rgb(theme::bg_elevated())
                            })
                            .border_2()
                            .border_color(rgb(theme::horn_gold()))
                            .text_base()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_friends_view(cx);
                            }))
                            .when(self.show_friends && self.active_dm.is_none(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(px(-13.0))
                                        .top(px(14.0))
                                        .w(px(4.0))
                                        .h(px(20.0))
                                        .rounded_2xl()
                                        .bg(rgb(theme::horn_gold())),
                                )
                            })
                            .when(dm_unread_total > 0, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom(px(-4.0))
                                        .right(px(-4.0))
                                        .child(count_badge(dm_unread_total, theme::bg_rail())),
                                )
                            })
                            .child("🦄"),
                    )
                    .child(
                        div()
                            .w(px(32.0))
                            .h(px(2.0))
                            .flex_none()
                            .rounded_full()
                            .bg(rgb(theme::bg_active())),
                    )
                    .children(self.servers.iter().enumerate().map(|(ix, s)| {
                        let initials: String = s
                            .server
                            .name
                            .chars()
                            .take(2)
                            .collect::<String>()
                            .to_uppercase();
                        let server_unread = s
                            .channels
                            .iter()
                            .any(|c| self.unread_counts.contains_key(&c.id));
                        let server_mentions: u32 = s
                            .channels
                            .iter()
                            .map(|c| self.mention_counts.get(&c.id).copied().unwrap_or(0))
                            .sum();
                        let tip_label = s.server.name.clone();
                        div()
                            .id(format!("server-{ix}"))
                            .tooltip(move |_, cx| {
                                let l = tip_label.clone();
                                cx.new(move |_| TextTip { label: l }).into()
                            })
                            .size(px(48.0))
                            .relative()
                            .rounded_full()
                            .hover(|s| s.rounded(px(15.0)))
                            .when(!self.show_friends && self.active_server == Some(ix), |d| {
                                d.rounded(px(15.0))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if !self.show_friends && self.active_server == Some(ix) {
                                gpui::rgba((theme::accent() << 8) | 0xFF)
                            } else {
                                gpui::rgba((parse_hex_color(&s.server.icon_color) << 8) | 0x75)
                            })
                            .text_color(gpui::white())
                            .font_weight(FontWeight::BOLD)
                            .text_sm()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_server(ix, cx);
                            }))
                            .child(initials)
                            .when(!self.show_friends && self.active_server == Some(ix), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(px(-11.0))
                                        .top(px(14.0))
                                        .w(px(4.0))
                                        .h(px(20.0))
                                        .rounded_2xl()
                                        .bg(rgb(theme::horn_gold())),
                                )
                            })
                            .when(server_mentions > 0, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom(px(-4.0))
                                        .right(px(-4.0))
                                        .child(count_badge(server_mentions, theme::bg_rail())),
                                )
                            })
                            .when(server_mentions == 0 && server_unread, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .right_0()
                                        .size(px(12.0))
                                        .rounded_2xl()
                                        .bg(rgb(theme::red()))
                                        .border_2()
                                        .border_color(rgb(theme::bg_rail())),
                                )
                            })
                    }))
                    .child(
                        div()
                            .id("nav-create-server")
                            .size(px(48.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(rgb(theme::bg_elevated()))
                            .text_color(rgb(theme::text_muted()))
                            .text_base()
                            .hover(|s| s.bg(rgb(theme::bg_hover())).rounded(px(15.0)).text_color(rgb(theme::text_body())))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_create_server(cx);
                            }))
                            .child("+"),
                    )
                    .child(
                        div()
                            .id("nav-join-server")
                            .size(px(48.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(rgb(theme::bg_elevated()))
                            .text_color(rgb(theme::text_muted()))
                            .text_xs()
                            .hover(|s| s.bg(rgb(theme::bg_hover())).rounded(px(15.0)).text_color(rgb(theme::text_body())))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_join_server(cx);
                            }))
                            .child("Join"),
                    )
            )
            // Channel sidebar
            .child(
                div()
                    .w(px(theme::SIDEBAR_W))
                    .h_full()
                    .min_h_0()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .relative()
                    .bg(theme::pane_background(theme::bg_sidebar()))
                    .border_r_1()
                    .border_color(theme::divider())
                    .child(
                        div()
                            .h(px(theme::HEADER_H))
                            .flex_none()
                            .flex()
                            .items_center()
                            .px_4()
                            .border_b_1()
                            .border_color(theme::divider())
                            .when(self.show_friends, |d| {
                                d.px_2().child(
                                    div()
                                        .id("find-chat")
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .rounded(px(2.0))
                                        .px_2()
                                        .py_1()
                                        .cursor_pointer()
                                        .bg(rgb(theme::bg_input()))
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_quick_switch(window, cx);
                                        }))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(theme::text_placeholder()))
                                                .child("Find your friends & chats"),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .rounded(px(2.0))
                                                .px_1()
                                                .bg(rgb(theme::bg_active()))
                                                .text_color(rgb(theme::text_muted()))
                                                .text_xs()
                                                .child("Ctrl K"),
                                        ),
                                )
                            })
                            .when(!self.show_friends, |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::text_body()))
                                        .truncate()
                                        .child(
                                            active_server
                                                .map(|s| s.server.name.clone())
                                                .unwrap_or_default(),
                                        ),
                                )
                            })
                            .when(!self.show_friends && active_server.is_some(), |header| {
                                header.on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.server_menu = Some(event.position);
                                    cx.notify();
                                }))
                            })
                            .when(!self.show_friends && !invite_code.is_empty(), |header| {
                                header.child(
                                    rounded_icon_btn("server-invite", "users", theme::text_body(), 30.0, 17.0)
                                        .tooltip(|_, cx| cx.new(|_| TextTip { label: "Invite people".into() }).into())
                                        .on_click(cx.listener(|this, _, _, cx| this.open_invite(cx))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("channels-scroll")
                            .flex_none()
                            .h(channels_h)
                            .overflow_y_scroll()
                            .px_2()
                            .py_3()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .when(self.show_friends, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            crate::components::list_item::row(
                                                "nav-friends-list".to_string(),
                                                friends_mgmt,
                                                6.0,
                                            )
                                            .child(icon(
                                                "users",
                                                20.0,
                                                if friends_mgmt {
                                                    theme::text_primary()
                                                } else {
                                                    theme::text_muted()
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(if friends_mgmt {
                                                        rgb(theme::text_primary())
                                                    } else {
                                                        rgb(theme::text_muted())
                                                    })
                                                    .child("Friends"),
                                            )
                                            .child(count_badge(
                                                self.friends
                                                    .iter()
                                                    .filter(|f| f.status == "pending_incoming")
                                                    .count() as u32,
                                                theme::bg_sidebar(),
                                            ))
                                            .child(div().flex_1())
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .text_xs()
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child(format!("{friends_online_count} online")),
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.active_dm = None;
                                                this.dm_create_open = false;
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .px_3()
                                                .pt_3()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(theme::text_faint()))
                                                        .child("DIRECT MESSAGES"),
                                                )
                                                .child(
                                                    div()
                                                        .id("dm-create-btn")
                                                        .size(px(22.0))
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .rounded_md()
                                                        .cursor_pointer()
                                                        .text_color(rgb(theme::text_muted()))
                                                        .hover(|s| s.text_color(rgb(theme::text_body())))
                                                        .tooltip(|_, cx| {
                                                            cx.new(|_| TextTip {
                                                                label: "Create DM".to_string(),
                                                            })
                                                            .into()
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.dm_create_open = !this.dm_create_open;
                                                            cx.notify();
                                                        }))
                                                        .child(icon("plus", 16.0, theme::text_muted())),
                                                ),
                                        )
                                        .children(self.dm_threads.iter().map(|t| {
                                            let cid = t.channel_id.clone();
                                            let pid = t.peer.id.clone();
                                            let pname = t.peer.display_name.clone();
                                            let peer_profile = t.peer.clone();
                                            let thread_unread =
                                                self.unread_counts.get(&cid).copied().unwrap_or(0);
                                            let is_active = self
                                                .active_dm
                                                .as_ref()
                                                .map(|(c, _, _)| c == &cid)
                                                .unwrap_or(false);
                                            crate::components::list_item::row(
                                                format!("dm-{cid}"),
                                                is_active,
                                                6.0,
                                            )
                                                .group(format!("dm-row-{cid}"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_dm_channel(
                                                        cid.clone(),
                                                        pid.clone(),
                                                        pname.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .on_mouse_down(gpui::MouseButton::Right, {
                                                    let u2 = peer_profile.clone();
                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                    })
                                                })
                                                .child(avatar_with_status(
                                                    t.peer.avatar_url
                                                        .as_ref()
                                                        .filter(|u| !u.is_empty())
                                                        .map(|u| {
                                                            format!(
                                                                "{}{}",
                                                                self.base_url.trim_end_matches('/'),
                                                                u
                                                            )
                                                        }),
                                                    &t.peer.display_name,
                                                    parse_hex_color(&t.peer.avatar_color),
                                                    32.0,
                                                    theme::bg_sidebar(),
                                                    &t.peer.presence,
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_sm()
                                                                .font_weight(if thread_unread > 0 {
                                                                    FontWeight::SEMIBOLD
                                                                } else {
                                                                    FontWeight::NORMAL
                                                                })
                                                                .text_color(rgb(
                                                                    if is_active || thread_unread > 0 {
                                                                        theme::text_body()
                                                                    } else {
                                                                        theme::text_muted()
                                                                    },
                                                                ))
                                                                .child(t.peer.display_name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_xs()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child(
                                                                    t.last_message_preview
                                                                        .clone()
                                                                        .unwrap_or_default(),
                                                                ),
                                                        ),
                                                )
                                                .when(thread_unread > 0, |d| {
                                                    d.child(count_badge(thread_unread, theme::bg_sidebar()))
                                                })
                                        }))
                                        .when(self.dm_threads.is_empty(), |r| {
                                            r.child(
                                                div()
                                                    .px_3()
                                                    .py_1()
                                                    .text_xs()
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child("No conversations yet — open one from Friends."),
                                            )
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .px_2()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::text_faint()))
                                            .when(
                                self.user.is_some()
                                    && self.servers.is_empty()
                                    && !self.servers_loaded
                                    && !self.show_friends,
                                |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .px_2()
                                            .pt_2()
                                            .pb_4()
                                            .children((0..6).map(|ix| {
                                                div()
                                                    .id(format!("skel-ch-{ix}"))
                                                    .h(px(16.0))
                                                    .rounded_md()
                                                    .bg(rgb(theme::bg_hover()))
                                                    .when(ix % 3 == 0, |b| b.w(px(200.0)))
                                                    .when(ix % 3 == 1, |b| b.w(px(160.0)))
                                                    .when(ix % 3 == 2, |b| b.w(px(110.0)))
                                                    .with_animation(
                                                        format!("skel-pulse-{ix}"),
                                                        gpui::Animation::new(
                                                            std::time::Duration::from_millis(900),
                                                        )
                                                        .repeat(),
                                                        |el, delta| {
                                                            let v = 1.0 - (delta * 2.0 - 1.0).abs();
                                                            el.opacity(0.45 + 0.55 * v)
                                                        },
                                                    )
                                            }).collect::<Vec<_>>()),
                                    )
                                },
                            )
                            .child(
                                                if self.show_friends
                                                    || sidebar_server
                                                        .map(|s| !s.categories.is_empty())
                                                        .unwrap_or(false)
                                                {
                                                    ""
                                                } else {
                                                    "TEXT CHANNELS"
                                                },
                                            )
                                            .child(div().flex_1())
                                            .when(!self.show_friends && can_manage_channels_view, |d| {
                                                d.child(
                                                    div()
                                                        .id("nav-create-category")
                                                        .px_1()
                                                        .cursor_pointer()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .hover(|s| s.text_color(gpui::white()))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.open_create_category(cx);
                                                        }))
                                                        .child("+"),
                                                )
                                            }),
                                    )
                                    .children(text_channel_rows)
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .px_2()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::text_faint()))
                                            .child(if self.show_friends {
                                                ""
                                            } else {
                                                "VOICE & STREAM"
                                            }),
                                    )
                                    .children(sidebar_server.map(|s| {
                                        s.channels
                                            .iter()
                                            .filter(|c| {
                                                let my_id = self
                                                    .user
                                                    .as_ref()
                                                    .map(|u| u.id.clone())
                                                    .unwrap_or_default();
                                                c.kind == "voice"
                                                    && can_view_channel(s, &my_id, &c.id)
                                            })
                                            .map(|c| {
                                                let cid = c.id.clone();
                                                let is_joined =
                                                    self.voice_channel_id.as_deref() == Some(cid.as_str());
                                                let occupants =
                                                    self.voice_counts.get(&cid).copied().unwrap_or(0);
                                                let lock_cid = cid.clone();
                                                let drop_cid = cid.clone();
                                                let drag_cid = cid.clone();
                                                let is_owner_row = self
                                                    .active_server
                                                    .and_then(|i| self.servers.get(i))
                                                    .map(|s| {
                                                        self.user
                                                            .as_ref()
                                                            .map(|u| s.server.owner_id == u.id)
                                                            .unwrap_or(false)
                                                    })
                                                    .unwrap_or(false);
                                                let del_cid = cid.clone();
                                                let occupants_cid = cid.clone();
                                                let mut col = div()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .id(format!("voice-{cid}"))
                                                            .relative()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_1()
                                                            .rounded_md()
                                                            .px_2()
                                                            .py_1()
                                                            .text_sm()
                                                            .cursor_pointer()
                                                            .when(is_joined, |d| {
                                                                d.bg(rgb(theme::bg_active()))
                                                                    .text_color(rgb(theme::green()))
                                                            })
                                                            .when(!is_joined, |d| {
                                                                d.text_color(rgb(theme::text_muted()))
                                                            })
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.join_voice(cid.clone(), cx);
                                                            }))
                                                            .when(
                                                                self.drag_over_channel.as_deref()
                                                                    == Some(drop_cid.as_str()),
                                                                |d| d.bg(rgb(theme::bg_active())),
                                                            )
                                                            .on_drag_move(cx.listener(move |this, event: &gpui::DragMoveEvent<DragParticipant>, _, cx| {
                                                                if event
                                                                    .dragged_item()
                                                                    .downcast_ref::<DragParticipant>()
                                                                    .is_some()
                                                                    && this.drag_over_channel.as_deref()
                                                                        != Some(drag_cid.as_str())
                                                                {
                                                                    this.drag_over_channel =
                                                                        Some(drag_cid.clone());
                                                                    cx.notify();
                                                                }
                                                            }))
                                                            .on_drop(cx.listener(move |this, info: &DragParticipant, _, cx| {
                                                                this.drag_over_channel = None;
                                                                this.move_participant(
                                                                    info.user_id.clone(),
                                                                    drop_cid.clone(),
                                                                    cx,
                                                                );
                                                            }))
                                                            .when(is_joined, |d| {
                                                                d.child(
                                                                    div()
                                                                        .absolute()
                                                                        .left_0()
                                                                        .top(px(6.0))
                                                                        .w(px(3.0))
                                                                        .h(px(20.0))
                                                                        .rounded_2xl()
                                                                        .bg(rgb(theme::horn_gold())),
                                                                )
                                                            })
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .child(format!(
                                                                        "🔊 {}{}{}",
                                                                        c.name,
                                                                        if c.is_locked { " 🔒" } else { "" },
                                                                        if c.is_stage { " [STAGE]" } else { "" }
                                                                    )),
                                                            )
                                                            .when(occupants > 0 && !is_joined, |d| {
                                                                d.child(
                                                                    div()
                                                                        .flex_none()
                                                                        .text_xs()
                                                                        .text_color(rgb(theme::text_faint()))
                                                                        .child(format!("{occupants} inside")),
                                                                )
                                                            })
                                                            .when(is_owner_row, |d| {
                                                                d.child(
                                                                    div()
                                                                        .id(format!("delv-{del_cid}"))
                                                                        .flex_none()
                                                                        .text_xs()
                                                                        .cursor_pointer()
                                                                        .text_color(rgb(theme::text_faint()))
                                                                        .hover(|s| s.text_color(rgb(theme::red())))
                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                            this.delete_channel(del_cid.clone(), cx);
                                                                        }))
                                                                        .child(icon("x", 12.0, theme::text_faint())),
                                                                )
                                                            })
                                                            .when(is_owner_row, |row| {
                                                    row.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                        cx.stop_propagation();
                                                        this.channel_menu = Some((lock_cid.clone(), event.position));
                                                        cx.notify();
                                                    }))
                                                            }),
                                                    );
                                                let occupants_list: Vec<VoiceParticipantDto> =
                                                    if is_joined {
                                                        self.voice_participants.clone()
                                                    } else {
                                                        self.channel_participants
                                                            .get(&occupants_cid)
                                                            .cloned()
                                                            .unwrap_or_default()
                                                    };
                                                if !occupants_list.is_empty() {
                                                    col = col.children(
                                                        occupants_list
                                                            .iter()
                                                            .map(|p| {
                                                                let is_self_row = self
                                                                    .user
                                                                    .as_ref()
                                                                    .map(|u| u.id == p.user_id)
                                                                    .unwrap_or(false);
                                                                let vol_pct = (self
                                                                    .user_volumes
                                                                    .get(&p.user_id)
                                                                    .copied()
                                                                    .unwrap_or(1.0)
                                                                    * 100.0) as i32;
                                                                let vol_uid_minus = p.user_id.clone();
                                                                let vp_profile = p.user.clone();
                                                                let watch_uid = p.user_id.clone();
                                                                let watch_name = p.user.display_name.clone();
                                                                let watch_cid =
                                                                    self.voice_channel_id.clone();
                                                                let vol_uid_plus = p.user_id.clone();
                                                                let move_uid = p.user_id.clone();
                                                                let promote_uid = p.user_id.clone();
                                                                let joined_is_stage = active_server
                                                                    .and_then(|s| {
                                                                        self.voice_channel_id.as_ref().and_then(|vid| {
                                                                            s.channels.iter().find(|c| &c.id == vid)
                                                                        })
                                                                    })
                                                                    .map(|c| c.is_stage)
                                                                    .unwrap_or(false);
                                                                let is_server_owner = active_server
                                                                    .map(|s| {
                                                                        self.user
                                                                            .as_ref()
                                                                            .map(|u| s.server.owner_id == u.id)
                                                                            .unwrap_or(false)
                                                                    })
                                                                    .unwrap_or(false);
                                                                let can_promote = joined_is_stage
                                                                    && is_server_owner
                                                                    && !is_self_row;
                                                                let move_target: Option<String> = {
                                                                    let voice_ids: Vec<String> = active_server
                                                                        .map(|s| {
                                                                            s.channels
                                                                                .iter()
                                                                                .filter(|c| {
                                                let my_id = self
                                                    .user
                                                    .as_ref()
                                                    .map(|u| u.id.clone())
                                                    .unwrap_or_default();
                                                c.kind == "voice"
                                                    && can_view_channel(s, &my_id, &c.id)
                                            })
                                                                                .map(|c| c.id.clone())
                                                                                .collect()
                                                                        })
                                                                        .unwrap_or_default();
                                                                    if voice_ids.len() > 1 {
                                                                        let cur = self
                                                                            .voice_channel_id
                                                                            .as_ref()
                                                                            .and_then(|vid| {
                                                                                voice_ids.iter().position(|id| id == vid)
                                                                            })
                                                                            .unwrap_or(0);
                                                                        Some(
                                                                            voice_ids[(cur + 1) % voice_ids.len()]
                                                                                .clone(),
                                                                        )
                                                                    } else {
                                                                        None
                                                                    }
                                                                };
                                                                let promote_to_speaker =
                                                                    p.stage_role.as_deref() != Some("speaker");
                                                                div()
                                                                    .id(format!("vp-{}", p.user_id))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_2()
                                                                    .px_4()
                                                                    .py_1()
                                                                    .on_drag(
                                                                        DragParticipant {
                                                                            user_id: p.user_id.clone(),
                                                                            user_name: p.user.display_name.clone(),
                                                                        },
                                                                        |info: &DragParticipant, _position, _, cx| {
                                                                            let name = info.user_name.clone();
                                                                            cx.new(|_| DragPreview { name })
                                                                        },
                                                                    )
                                                                    .on_mouse_down(gpui::MouseButton::Right, {
                                                                        let u2 = vp_profile.clone();
                                                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                            this.open_user_menu(u2.clone(), event.position, cx);
                                                                        })
                                                                    })
                                                                    .text_xs()
                                                                    .child(
                                                                        div()
                                                                            .id(format!("vp-av-{}", p.user_id))
                                                                            .size(px(22.0))
                                                                            .flex_none()
                                                                            .rounded_2xl()
                                                                            .overflow_hidden()
                                                                            .border_2()
                                                                            .border_color(if p.speaking {
                                                                                rgb(theme::green())
                                                                            } else if p.muted {
                                                                                rgb(theme::red())
                                                                            } else {
                                                                                rgb(theme::bg_sidebar())
                                                                            })
                                                                            .bg(rgb(parse_hex_color(
                                                                                &p.user.avatar_color,
                                                                            )))
                                                                            .flex()
                                                                            .items_center()
                                                                            .justify_center()
                                                                            .text_xs()
                                                                            .font_weight(FontWeight::BOLD)
                                                                            .text_color(gpui::white())
                                                                            .cursor_pointer()
                                                                            .on_click({
                                                                                let u = vp_profile.clone();
                                                                                cx.listener(move |this, _, _, cx| {
                                                                                    this.open_profile(u.clone(), cx);
                                                                                })
                                                                                })
                                                                                .on_mouse_down(gpui::MouseButton::Right, {
                                                                                    let u2 = vp_profile.clone();
                                                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                                                    })
                                                                                })
                                                                            .child(
                                                                                if let Some(url) = p
                                                                                    .user
                                                                                    .avatar_url
                                                                                    .as_ref()
                                                                                    .filter(|u| !u.is_empty())
                                                                                {
                                                                                    gpui::img(format!(
                                                                                        "{}{}",
                                                                                        self.base_url.trim_end_matches('/'),
                                                                                        url
                                                                                    ))
                                                                                    .size_full()
                                                                                    .into_any()
                                                                                } else {
                                                                                    div()
                                                                                        .child(
                                                                                            p.user
                                                                                                .display_name
                                                                                                .chars()
                                                                                                .next()
                                                                                                .map(|c| c.to_string())
                                                                                                .unwrap_or_else(|| "?".to_string()),
                                                                                        )
                                                                                        .into_any()
                                                                                },
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .truncate()
                                                                            .text_color(if p.speaking {
                                                                                rgb(theme::green())
                                                                            } else {
                                                                                rgb(theme::text_body())
                                                                            })
                                                                            .when(p.speaking, |d| {
                                                                                d.font_weight(FontWeight::SEMIBOLD)
                                                                            })
                                                                            .child(p.user.display_name.clone()),
                                                                    )
                                                                    .when(!is_self_row, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .flex()
                                                                                .flex_row()
                                                                                .items_center()
                                                                                .gap_1()
                                                                                .child(
                                                                                    div()
                                                                                        .id(format!("vol-minus-{}", p.user_id))
                                                                                        .rounded_sm()
                                                                                        .px_1()
                                                                                        .cursor_pointer()
                                                                                        .text_color(rgb(theme::text_muted()))
                                                                                        .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(gpui::white()))
                                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                                            this.adjust_user_volume(vol_uid_minus.clone(), -0.25, cx);
                                                                                        }))
                                                                                        .child("−"),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .text_color(rgb(theme::text_faint()))
                                                                                        .child(format!("{vol_pct}%")),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .id(format!("vol-plus-{}", p.user_id))
                                                                                        .rounded_sm()
                                                                                        .px_1()
                                                                                        .cursor_pointer()
                                                                                        .text_color(rgb(theme::text_muted()))
                                                                                        .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(gpui::white()))
                                                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                                                            this.adjust_user_volume(vol_uid_plus.clone(), 0.25, cx);
                                                                                        }))
                                                                                        .child("+"),
                                                                                )
                                                                                .when(move_target.is_some(), |r| {
                                                                                    r.child(
                                                                                        div()
                                                                                            .id(format!("move-{}", p.user_id))
                                                                                            .rounded_sm()
                                                                                            .px_1()
                                                                                            .cursor_pointer()
                                                                                            .text_color(rgb(theme::text_muted()))
                                                                                            .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(gpui::white()))
                                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                                if let Some(target) = move_target.clone() {
                                                                                                    this.move_participant(move_uid.clone(), target, cx);
                                                                                                }
                                                                                            }))
                                                                                            .child("Move"),
                                                                                    )
                                                                                })
                                                                                .when(can_promote, |r| {
                                                                                    r.child(
                                                                                        div()
                                                                                            .id(format!("promote-{}", p.user_id))
                                                                                            .rounded_sm()
                                                                                            .px_1()
                                                                                            .cursor_pointer()
                                                                                            .text_color(rgb(theme::green()))
                                                                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                                this.toggle_stage_speaker(promote_uid.clone(), promote_to_speaker, cx);
                                                                                            }))
                                                                                            .child(if promote_to_speaker {
                                                                                                "Promote"
                                                                                            } else {
                                                                                                "Demote"
                                                                                            }),
                                                                                    )
                                                                                })
                                                                                .when(p.streaming, |r| {
                                                                                    r.child(
                                                                                        div()
                                                                                            .id(format!("watch-{watch_uid}"))
                                                                                            .rounded_sm()
                                                                                            .px_1()
                                                                                            .cursor_pointer()
                                                                                            .text_color(rgb(theme::accent()))
                                                                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                                if let Some(cid) = watch_cid.clone() {
                                                                                                    this.start_watching(watch_uid.clone(), watch_name.clone(), cid, cx);
                                                                                                }
                                                                                            }))
                                                                                            .child("📺 Watch"),
                                                                                    )
                                                                                }),
                                                                        )
                                                                    })
                                                                    .when(p.muted, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .text_color(rgb(theme::text_faint()))
                                                                                .child("(muted)"),
                                                                        )
                                                                    })
                                                            })
                                                            .collect::<Vec<_>>(),
                                                    );
                                                }
                                                col
                                            })
                                            .collect::<Vec<_>>()
                                    }).unwrap_or_default()),
                            ),
                    )
                    .when(self.dm_create_open && self.show_friends, |d| {
                        d.child(
                            div()
                                .id("dm-create-catcher")
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.dm_create_open = false;
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("dm-create-popover")
                                .absolute()
                                .left(px(12.0))
                                .top(px(108.0))
                                .w(px(360.0))
                                .max_h(px(360.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(theme::bg_active()))
                                .bg(rgb(theme::bg_main()))
                                .shadow_lg()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .px_4()
                                        .pt_4()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(theme::text_primary()))
                                                .child("Choose friends"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(theme::text_muted()))
                                                .child("Choose a friend to start a conversation."),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(1.0))
                                        .mt_3()
                                        .mb_2()
                                        .bg(rgb(theme::bg_hover())),
                                )
                                .child(div().px_2().pb_1())
                                .children(
                                    self.friends
                                        .iter()
                                        .filter(|f| f.status == "accepted")
                                        .map(|f| {
                                            let peer = f.user.clone();
                                            let peer_id = peer.id.clone();
                                            div()
                                                .id(format!("dm-create-{peer_id}"))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .rounded_md()
                                                .px_2()
                                                .py_1()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.dm_create_open = false;
                                                    this.open_dm_with_peer(peer_id.clone(), cx);
                                                }))
                                                .child(avatar_with_status(
                                                    peer.avatar_url
                                                        .as_ref()
                                                        .filter(|u| !u.is_empty())
                                                        .map(|u| {
                                                            format!(
                                                                "{}{}",
                                                                self.base_url.trim_end_matches('/'),
                                                                u
                                                            )
                                                        }),
                                                    &peer.display_name,
                                                    parse_hex_color(&peer.avatar_color),
                                                    32.0,
                                                    theme::bg_main(),
                                                    &peer.presence,
                                                ))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_sm()
                                                                .text_color(rgb(theme::text_body()))
                                                                .child(peer.display_name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_xs()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child(format!("@{}", peer.username)),
                                                        ),
                                                )
                                        })
                                        .collect::<Vec<_>>(),
                                )
                                .when(
                                    !self.friends.iter().any(|f| f.status == "accepted"),
                                    |d| {
                                        d.child(
                                            div()
                                                .px_4()
                                                .pb_4()
                                                .pt_2()
                                                .text_sm()
                                                .text_color(rgb(theme::text_muted()))
                                                .child("No friends found with this name — add some from the Friends page."),
                                        )
                                    },
                                ),
                        )
                    })
                    .when(self.voice_channel_id.is_some(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .bg(rgb(theme::bg_elevated()))
                                .border_t_1()
                                .border_color(rgb(theme::bg_hover()))
                                .child(
                                    div()
                                        .id("voice-status")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .rounded_md()
                                        .px_1()
                                        .py_1()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Open voice stage".to_string(),
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.arena_open = true;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .size(px(7.0))
                                                                .flex_none()
                                                                .rounded_2xl()
                                                                .bg(if self.local_speaking {
                                                                    rgb(theme::green())
                                                                } else {
                                                                    rgb(theme::text_faint())
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(rgb(theme::green()))
                                                                .child("Voice Connected"),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .child(SharedString::from(
                                                            voice_channel_name.clone(),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("voice-disconnect")
                                                .flex_none()
                                                .rounded_md()
                                                .px_1()
                                                .py_2()
                                                .text_lg()
                                                .text_color(rgb(theme::red()))
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(rgb(theme::red_hover()))
                                                        .text_color(gpui::white())
                                                })
                                                .tooltip(|_, cx| {
                                                    cx.new(|_| TextTip {
                                                        label: "Disconnect".to_string(),
                                                    })
                                                    .into()
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.leave_voice(cx);
                                                }))
                                                .child("📞"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .w_full()
                                        .child(
                                    div()
                                        .id("voice-mute")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Mute / Unmute".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(my_stage_audience, |b| {
                                            b.text_color(rgb(theme::text_faint()))
                                        })
                                        .when(!my_stage_audience, |b| {
                                            b.bg(rgb(theme::bg_main()))
                                                .text_color(rgb(theme::text_body()))
                                        })
                                        .when(!my_stage_audience && self.voice_muted, |b| {
                                            b.bg(rgb(theme::red())).text_color(gpui::white())
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_mute(cx);
                                        }))
                                        .child(
                                            if my_stage_audience || self.voice_muted {
                                                "🔇"
                                            } else {
                                                "🎤"
                                            },
                                        ),
                                )
                                .child(
                                    div()
                                        .id("voice-deafen")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Deafen / Undeafen".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .bg(rgb(theme::bg_main()))
                                        .text_color(if self.voice_deafened {
                                            rgb(theme::red())
                                        } else {
                                            rgb(theme::text_body())
                                        })
                                        .when(self.voice_deafened, |b| {
                                            b.bg(rgb(theme::red())).text_color(gpui::white())
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_deafen(cx);
                                        }))
                                        .child("🎧"),
                                )
                                .child(
                                    div()
                                        .id("voice-share")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Share screen".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(self.sharing_screen, |b| {
                                            b.bg(rgb(theme::green())).text_color(gpui::white())
                                        })
                                        .when(!self.sharing_screen, |b| {
                                            b.bg(rgb(theme::bg_main())).text_color(rgb(theme::accent()))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_share_screen(cx);
                                        }))
                                        .child("🖥️"),
                                )
                                .child(
                                    div()
                                        .id("voice-camera")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Camera".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(self.sharing_camera, |b| {
                                            b.bg(rgb(theme::green())).text_color(gpui::white())
                                        })
                                        .when(!self.sharing_camera, |b| {
                                            b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_body()))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_camera(cx);
                                        }))
                                        .child("📷"),
                                )
                                .child(
                                    div()
                                        .id("voice-arena-btn")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Voice stage".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(self.arena_open, |b| {
                                            b.bg(rgb(theme::accent())).text_color(gpui::white())
                                        })
                                        .when(!self.arena_open, |b| {
                                            b.bg(rgb(theme::bg_main())).text_color(rgb(theme::text_body()))
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.arena_open = !this.arena_open;
                                            cx.notify();
                                        }))
                                        .child("⛶"),
                                )
                                .child(
                                    div()
                                        .id("voice-leave")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Leave voice".to_string(),
                                            })
                                            .into()
                                        })
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .px_1()
                                        .py_2()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::red()))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(theme::red_hover())).text_color(gpui::white()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.leave_voice(cx);
                                        }))
                                        .child("📞"),
                                )
                                ),
                        )
                    })
                    // Self footer: avatar + name/status opens the profile
                    // popover; mic/headphones/gear are real voice actions.
                    // (Log out lives in Settings \u2192 Account.)
                    .child(
                        div()
                            .h(px(54.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .bg(rgb(theme::bg_rail()))
                            .border_t_1()
                            .border_color(rgb(theme::bg_hover()))
                            .child(
                                div()
                                    .id("footer-user")
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_md()
                                    .px_1()
                                    .py_1()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .tooltip(|_, cx| {
                                        cx.new(|_| TextTip {
                                            label: "My profile".to_string(),
                                        })
                                        .into()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(u) = this.user.clone() {
                                            this.open_profile(u, cx);
                                        }
                                    }))
                                    .child(
                                        avatar_with_status(
                                            self.user.as_ref().and_then(|u| {
                                                u.avatar_url
                                                    .as_ref()
                                                    .filter(|url| !url.is_empty())
                                                    .map(|url| {
                                                        format!(
                                                            "{}{}",
                                                            self.base_url.trim_end_matches('/'),
                                                            url
                                                        )
                                                    })
                                            }),
                                            &self
                                                .user
                                                .as_ref()
                                                .map(|u| u.display_name.clone())
                                                .unwrap_or_default(),
                                            self.user
                                                .as_ref()
                                                .map(|u| parse_hex_color(&u.avatar_color))
                                                .unwrap_or_else(theme::accent),
                                            32.0,
                                            theme::bg_rail(),
                                            &self
                                                .user
                                                .as_ref()
                                                .map(|u| u.presence.clone())
                                                .unwrap_or_default(),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(theme::text_body()))
                                                    .child(self.user.as_ref().map(|u| u.display_name.clone()).unwrap_or_default()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child(
                                                        self.user
                                                            .as_ref()
                                                            .map(|u| {
                                                                if !u.status_text.is_empty() {
                                                                    u.status_text.clone()
                                                                } else {
                                                                    match u.presence.as_str() {
                                                                        "online" => "Online".to_string(),
                                                                        "idle" => "Idle".to_string(),
                                                                        "dnd" => "Do Not Disturb".to_string(),
                                                                        _ => "Offline".to_string(),
                                                                    }
                                                                }
                                                            })
                                                            .unwrap_or_default(),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                voice_btn(
                                    "footer-mute",
                                    if self.voice_muted || self.voice_deafened {
                                        "mic-off"
                                    } else {
                                        "mic"
                                    },
                                    if self.voice_muted || self.voice_deafened {
                                        theme::red()
                                    } else {
                                        theme::text_muted()
                                    },
                                )
                                .tooltip(|_, cx| {
                                    cx.new(|_| TextTip {
                                        label: "Mute / Unmute".to_string(),
                                    })
                                    .into()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_mute(cx);
                                })),
                            )
                            .child(
                                voice_btn(
                                    "footer-deafen",
                                    if self.voice_deafened {
                                        "headphones-off"
                                    } else {
                                        "headphones"
                                    },
                                    if self.voice_deafened {
                                        theme::red()
                                    } else {
                                        theme::text_muted()
                                    },
                                )
                                .tooltip(|_, cx| {
                                    cx.new(|_| TextTip {
                                        label: "Deafen / Undeafen".to_string(),
                                    })
                                    .into()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_deafen(cx);
                                })),
                            )
                            .child(
                                voice_btn("nav-settings", "gear", theme::text_muted())
                                    .tooltip(|_, cx| {
                                        cx.new(|_| TextTip {
                                            label: "Settings".to_string(),
                                        })
                                        .into()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_settings(cx);
                                    })),
                            ),
                    ),
            )
            // Main chat area
            .child(
                div()
                    .flex_none()
                    .w(main_w)
                    .on_drag_move(cx.listener(|this, event: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                        if event
                            .dragged_item()
                            .downcast_ref::<gpui::ExternalPaths>()
                            .is_some()
                            && !this.file_drag_over
                        {
                            this.file_drag_over = true;
                            cx.notify();
                        }
                    }))
                    .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                        this.file_drag_over = false;
                        let dropped: Vec<std::path::PathBuf> =
                            paths.0.iter().cloned().collect();
                        this.upload_paths(dropped, cx);
                    }))
                    .h_full()
                    .flex()
                    .flex_col()
                    .relative()
                    .child(
                        div()
                            .h(px(theme::HEADER_H))
                            .bg(theme::pane_background(theme::bg_sidebar()))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .border_b_1()
                            .border_color(theme::divider())
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::text_primary()))
                            .child(header_label.clone())
                            .when(!channel_topic.is_empty(), |d| {
                                d.child(
                                    div()
                                        .ml_3()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(theme::text_faint()))
                                        .child(channel_topic.clone()),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("nav-pins")
                                    .tooltip(|_, cx| {
                                        cx.new(|_| TextTip {
                                            label: "Pinned messages".to_string(),
                                        })
                                        .into()
                                    })
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .text_color(rgb(theme::text_faint()))
                                    .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(gpui::white()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_pins(cx);
                                    }))
                                    .child(icon("pin", 17.0, theme::text_muted())),
                            )
                            .child(
                                div()
                                    .id("nav-search")
                                    .tooltip(|_, cx| {
                                        cx.new(|_| TextTip {
                                            label: "Search messages (Ctrl+F)".to_string(),
                                        })
                                        .into()
                                    })
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_sm()
                                    .cursor_pointer()
                                    .text_color(rgb(theme::text_faint()))
                                    .hover(|s| s.bg(rgb(theme::bg_hover())).text_color(gpui::white()))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_search(window, cx);
                                    }))
                                    .child(icon("search", 17.0, theme::text_muted())),
                            )
                            .when(!self.show_friends && active_server.is_some(), |d| {
                                d.child(
                                    div()
                                        .id("nav-members")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Member list".to_string(),
                                            })
                                            .into()
                                        })
                                        .rounded_md()
                                        .px_2()
                                        .py_1()
                                        .text_sm()
                                        .cursor_pointer()
                                        .when(self.show_members, |b| {
                                            b.text_color(rgb(theme::text_body()))
                                        })
                                        .when(!self.show_members, |b| {
                                            b.text_color(rgb(theme::text_faint()))
                                        })
                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_members = !this.show_members;
                                            cx.notify();
                                        }))
                                        .child(icon("users", 17.0, theme::text_muted())),
                                )
                            })
                            .when(dm_peer.is_some(), |header| {
                                header.child(
                                    rounded_icon_btn("dm-profile-toggle", "users", theme::text_body(), 30.0, 17.0)
                                        .when(show_dm_profile, |button| button.bg(rgb(theme::bg_active())))
                                        .tooltip(move |_, cx| {
                                            cx.new(move |_| TextTip { label: if show_dm_profile {
                                                "Hide profile".into()
                                            } else {
                                                "Show profile".into()
                                            }}).into()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_dm_profile = !this.show_dm_profile;
                                            cx.notify();
                                        }))
                                )
                            })
                            .when(self.active_dm.is_some(), |d| {
                                d.child(
                                    div()
                                        .id("dm-call")
                                        .tooltip(|_, cx| {
                                            cx.new(|_| TextTip {
                                                label: "Voice call".to_string(),
                                            })
                                            .into()
                                        })
                                        .rounded_md()
                                        .px_3()
                                        .py_1()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .when(dm_in_call, |b| {
                                            b.bg(rgb(theme::bg_elevated())).text_color(rgb(theme::red()))
                                        })
                                        .when(!dm_in_call, |b| {
                                            b.bg(rgb(theme::green())).text_color(gpui::white())
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some((cid, peer_id, _)) = this.active_dm.clone() {
                                                if this.voice_channel_id.as_deref() == Some(cid.as_str())
                                                    || this.outgoing_call.is_some()
                                                    || this.active_call_id.is_some()
                                                {
                                                    this.hangup_call(cx);
                                                } else {
                                                    this.start_direct_call(peer_id, cid, cx);
                                                }
                                            }
                                        }))
                                        .child(if dm_in_call {
                                            "Leave Call"
                                        } else if dm_ringing {
                                            "Calling…"
                                        } else {
                                            "📞 Call"
                                        }),
                                )
                            }),
                    )
                    .when(self.watching_user.is_some(), |d| {
                        d.child(
                            div()
                                .id("screen-panel")
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .mx_4()
                                .mt_3()
                                .h(px(340.0))
                                .rounded_xl()
                                .overflow_hidden()
                                .relative()
                                .cursor_pointer()
                                .bg(rgb(0x000000))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.arena_open = true;
                                    cx.notify();
                                }))
                                .child(
                                    if let Some(image) = &self.screen_image {
                                        gpui::img(gpui::ImageSource::Render(image.clone()))
                                            .w(screen_fit_w)
                                            .h(screen_fit_h)
                                            .into_any()
                                    } else {
                                        div()
                                            .w_full()
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_sm()
                                            .text_color(rgb(theme::text_faint()))
                                            .child("Waiting for video…")
                                            .into_any()
                                    },
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(8.0))
                                        .left(px(8.0))
                                        .rounded_2xl()
                                        .px_2()
                                        .py_0()
                                        .bg(rgb(theme::bg_elevated()))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(gpui::white())
                                        .child(format!("📺 @{}", self.watching_name)),
                                )
                                .child(
                                    div()
                                        .id("watch-stop")
                                        .absolute()
                                        .top(px(8.0))
                                        .right(px(8.0))
                                        .rounded_2xl()
                                        .px_2()
                                        .py_0()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .cursor_pointer()
                                        .bg(rgb(theme::red()))
                                        .text_color(gpui::white())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.stop_watching(cx);
                                        }))
                                        .child("Stop"),
                                ),
                        )
                    })
                    .when(!self.status.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px_4()
                                .py_1()
                                .text_xs()
                                .text_color(rgb(theme::red()))
                                .child(self.status.clone()),
                        )
                    })
                    .child(
                        div()
                            .id("messages-scroll")
                            .track_scroll(&self.scroll)
                            .on_scroll(cx.listener(|this, _, _, cx| {
                                if !this.show_friends
                                    && this.scroll.offset().y > px(-48.0)
                                {
                                    this.load_older_messages(cx);
                                }
                                cx.notify();
                            }))
                            .flex_none()
                            .h(messages_h)
                            .overflow_y_scroll()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(friends_mgmt, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_start()
                                        .gap_6()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_5()
                                                .flex_1()
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .items_center()
                                                        .gap_4()
                                                        .children({
                                                            let online_n = self
                                                                .friends
                                                                .iter()
                                                                .filter(|f| {
                                                                    f.status == "accepted"
                                                                        && f.user.presence == "online"
                                                                })
                                                                .count();
                                                            let pending_n = self
                                                                .friends
                                                                .iter()
                                                                .filter(|f| f.status == "pending_incoming")
                                                                .count() as u32;
                                                            [
                                                                ("online", format!("Online · {online_n}")),
                                                                ("all", "All".to_string()),
                                                                ("pending", "Pending".to_string()),
                                                                ("blocked", "Blocked".to_string()),
                                                                ("add", "Add Friend".to_string()),
                                                            ]
                                                            .iter()
                                                            .map(|(key, label)| {
                                                                let key = *key;
                                                                let selected = self.friends_tab == key;
                                                                let is_add = key == "add";
                                                                div()
                                                                    .id(format!("friends-tab-{key}"))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_1()
                                                                    .rounded(px(4.0))
                                                                    .px_2()
                                                                    .py(px(2.0))
                                                                    .text_sm()
                                                                    .cursor_pointer()
                                                                    .when(is_add, |b| {
                                                                        b.bg(rgb(theme::green()))
                                                                            .text_color(gpui::white())
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                    })
                                                                    .when(!is_add && selected, |b| {
                                                                        b.bg(rgb(theme::bg_active()))
                                                                            .text_color(rgb(theme::text_body()))
                                                                    })
                                                                    .when(!is_add && !selected, |b| {
                                                                        b.text_color(rgb(theme::text_muted()))
                                                                            .hover(|s| {
                                                                                s.bg(rgb(theme::bg_hover()))
                                                                                    .text_color(rgb(theme::text_body()))
                                                                            })
                                                                    })
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        this.friends_tab = key.to_string();
                                                                        cx.notify();
                                                                    }))
                                                                    .child(label.clone())
                                                                    .when(key == "pending", |b| {
                                                                        b.child(count_badge(
                                                                            pending_n,
                                                                            if selected {
                                                                                theme::bg_active()
                                                                            } else {
                                                                                theme::bg_main()
                                                                            },
                                                                        ))
                                                                    })
                                                            })
                                                            .collect::<Vec<_>>()
                                                        }),
                                                )
                                                .when(self.friends_tab == "add", |s| {
                                                    s.child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_base()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(rgb(theme::text_primary()))
                                                                    .child("Add Friend"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .text_color(rgb(theme::text_muted()))
                                                                    .child("You can add friends with their username."),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_2()
                                                                    .mt_1()
                                                                    .child(
                                                                        div()
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .child(self.friend_input.clone()),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .id("friend-send")
                                                                            .flex_none()
                                                                            .rounded_md()
                                                                            .px_3()
                                                                            .py(px(6.0))
                                                                            .text_sm()
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                            .cursor_pointer()
                                                                            .bg(rgb(theme::green()))
                                                                            .text_color(gpui::white())
                                                                            .hover(|s| s.bg(rgb(theme::green_hover())))
                                                                            .when(friend_input_empty, |b| {
                                                                                b.opacity(0.5)
                                                                            })
                                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                                this.send_friend_request_from_input(cx);
                                                                            }))
                                                                            .child("Send Friend Request"),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .min_h(px(20.0))
                                                                    .text_sm()
                                                                    .text_color(rgb(match &self.friend_add_result {
                                                                        Some((_, true)) => theme::green(),
                                                                        Some((_, false)) => theme::red(),
                                                                        None => theme::text_faint(),
                                                                    }))
                                                                    .child(
                                                                        self.friend_add_result
                                                                            .as_ref()
                                                                            .map(|(m, _)| m.clone())
                                                                            .unwrap_or_default(),
                                                                    ),
                                                            ),
                                                    )
                                                })
                                                .when(self.friends_tab != "add", |s| {
                                                    s.child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_2()
                                                            .px_2()
                                                            .pb(px(20.0))
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .child(self.friend_search_input.clone()),
                                                            )
                                                            .when(friend_search_query.is_empty(), |x| {
                                                                x.child(
                                                                    div()
                                                                        .flex_none()
                                                                        .size(px(28.0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .child(icon(
                                                                            "search",
                                                                            18.0,
                                                                            theme::text_muted(),
                                                                        )),
                                                                )
                                                            })
                                                            .when(!friend_search_query.is_empty(), |x| {
                                                                x.child(
                                                                    div()
                                                                        .id("friend-search-clear")
                                                                        .flex_none()
                                                                        .size(px(28.0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .rounded_md()
                                                                        .cursor_pointer()
                                                                        .text_color(rgb(theme::text_muted()))
                                                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                        .tooltip(|_, cx| {
                                                                            cx.new(|_| TextTip {
                                                                                label: "Clear search".to_string(),
                                                                            })
                                                                            .into()
                                                                        })
                                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                                            this.friend_search_input.update(cx, |field, cx| {
                                                                                field.clear(cx)
                                                                            });
                                                                            cx.notify();
                                                                        }))
                                                                        .child(icon("x", 16.0, theme::text_muted())),
                                                                )
                                                            }),
                                                    )
                                                })
                                                .when(show_pending_tab, |s| {
                                                    let q = friend_search_query.clone();
                                                    let matches_q = |f: &FriendEntryDto| {
                                                        q.is_empty()
                                                            || f.user
                                                                .display_name
                                                                .to_lowercase()
                                                                .contains(&q)
                                                            || f.user.username.to_lowercase().contains(&q)
                                                    };
                                                    let incoming: Vec<&FriendEntryDto> = self
                                                        .friends
                                                        .iter()
                                                        .filter(|f| f.status == "pending_incoming" && matches_q(f))
                                                        .collect();
                                                    let outgoing: Vec<&FriendEntryDto> = self
                                                        .friends
                                                        .iter()
                                                        .filter(|f| f.status == "pending_outgoing" && matches_q(f))
                                                        .collect();
                                                    s.child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_2()
                                                            .when(!incoming.is_empty(), |sec| {
                                                                sec.child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(FontWeight::SEMIBOLD)
                                                                        .text_color(rgb(theme::text_faint()))
                                                                        .child(format!(
                                                                            "PENDING REQUESTS — {}",
                                                                            incoming.len()
                                                                        )),
                                                                )
                                                                .children(incoming.iter().map(|f| {
                                                                    let fid = f.id.clone();
                                                                    let fid_accept = fid.clone();
                                                                    let fid_decline = fid.clone();
                                                                    let in_profile = f.user.clone();
                                                                    let row_name = format!("friend-row-in-{}", f.user.id);
                                                                    div()
                                                                        .id(format!("friend-in-{}", f.user.id))
                                                                        .group(row_name.clone())
                                                                        .flex()
                                                                        .flex_row()
                                                                        .items_center()
                                                                        .gap_3()
                                                                        .w_full()
                                                                        .border_t_1()
                                                                        .border_color(rgb(theme::bg_hover()))
                                                                        .py(px(10.0))
                                                                        .px_3()
                                                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                        .on_mouse_down(gpui::MouseButton::Right, {
                                                                            let u2 = in_profile.clone();
                                                                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                                this.open_user_menu(u2.clone(), event.position, cx);
                                                                            })
                                                                        })
                                                                        .child(avatar_plain(
                                                                            f.user.avatar_url.as_ref().filter(|u| !u.is_empty()).map(|u| format!("{}{}", self.base_url.trim_end_matches('/'), u)),
                                                                            &f.user.display_name,
                                                                            parse_hex_color(&f.user.avatar_color),
                                                                            32.0,
                                                                        ))
                                                                        .child(
                                                                            div()
                                                                                .flex()
                                                                                .flex_col()
                                                                                .min_w_0()
                                                                                .flex_1()
                                                                                .child(
                                                                                    div()
                                                                                        .flex()
                                                                                        .flex_row()
                                                                                        .items_baseline()
                                                                                        .gap_2()
                                                                                        .child(
                                                                                            div()
                                                                                                .truncate()
                                                                                                .text_sm()
                                                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                                                .text_color(rgb(theme::text_body()))
                                                                                                .child(f.user.display_name.clone()),
                                                                                        )
                                                                                        .child(
                                                                                            div()
                                                                                                .truncate()
                                                                                                .text_xs()
                                                                                                .text_color(rgb(theme::text_faint()))
                                                                                                .opacity(0.0)
                                                                                                .group_hover(row_name.clone(), |s| s.opacity(1.0))
                                                                                                .child(format!("@{}", f.user.username)),
                                                                                        ),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .truncate()
                                                                                        .text_xs()
                                                                                        .text_color(rgb(theme::text_muted()))
                                                                                        .child("Incoming Friend Request"),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            rounded_icon_btn(
                                                                                &format!("friend-accept-{fid}"),
                                                                                "check",
                                                                                theme::green(),
                                                                                32.0,
                                                                                18.0,
                                                                            )
                                                                            .tooltip(|_, cx| {
                                                                                cx.new(|_| TextTip {
                                                                                    label: "Accept".to_string(),
                                                                                })
                                                                                .into()
                                                                            })
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let fid_accept = fid_accept.clone();
                                                                                this.run_social_action(cx, move |client| client.respond_friend(&fid_accept, true));
                                                                            })),
                                                                        )
                                                                        .child(
                                                                            rounded_icon_btn(
                                                                                &format!("friend-decline-{fid}"),
                                                                                "x",
                                                                                theme::red(),
                                                                                32.0,
                                                                                18.0,
                                                                            )
                                                                            .tooltip(|_, cx| {
                                                                                cx.new(|_| TextTip {
                                                                                    label: "Decline".to_string(),
                                                                                })
                                                                                .into()
                                                                            })
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let fid_decline = fid_decline.clone();
                                                                                this.run_social_action(cx, move |client| client.respond_friend(&fid_decline, false));
                                                                            })),
                                                                        )
                                                                }).collect::<Vec<_>>())
                                                            })
                                                            .when(!outgoing.is_empty(), |sec| {
                                                                sec.child(
                                                                    div()
                                                                        .mt_4()
                                                                        .text_xs()
                                                                        .font_weight(FontWeight::SEMIBOLD)
                                                                        .text_color(rgb(theme::text_faint()))
                                                                        .child(format!(
                                                                            "OUTGOING REQUESTS — {}",
                                                                            outgoing.len()
                                                                        )),
                                                                )
                                                                .children(outgoing.iter().map(|f| {
                                                                    let pid = f.user.id.clone();
                                                                    let out_profile = f.user.clone();
                                                                    let row_name = format!("friend-row-out-{}", f.user.id);
                                                                    div()
                                                                        .id(format!("friend-out-{}", f.user.id))
                                                                        .group(row_name.clone())
                                                                        .flex()
                                                                        .flex_row()
                                                                        .items_center()
                                                                        .gap_3()
                                                                        .w_full()
                                                                        .border_t_1()
                                                                        .border_color(rgb(theme::bg_hover()))
                                                                        .py(px(10.0))
                                                                        .px_3()
                                                                        .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                        .on_mouse_down(gpui::MouseButton::Right, {
                                                                            let u2 = out_profile.clone();
                                                                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                                this.open_user_menu(u2.clone(), event.position, cx);
                                                                            })
                                                                        })
                                                                        .child(avatar_plain(
                                                                            f.user.avatar_url.as_ref().filter(|u| !u.is_empty()).map(|u| format!("{}{}", self.base_url.trim_end_matches('/'), u)),
                                                                            &f.user.display_name,
                                                                            parse_hex_color(&f.user.avatar_color),
                                                                            32.0,
                                                                        ))
                                                                        .child(
                                                                            div()
                                                                                .flex()
                                                                                .flex_col()
                                                                                .min_w_0()
                                                                                .flex_1()
                                                                                .child(
                                                                                    div()
                                                                                        .flex()
                                                                                        .flex_row()
                                                                                        .items_baseline()
                                                                                        .gap_2()
                                                                                        .child(
                                                                                            div()
                                                                                                .truncate()
                                                                                                .text_sm()
                                                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                                                .text_color(rgb(theme::text_body()))
                                                                                                .child(f.user.display_name.clone()),
                                                                                        )
                                                                                        .child(
                                                                                            div()
                                                                                                .truncate()
                                                                                                .text_xs()
                                                                                                .text_color(rgb(theme::text_faint()))
                                                                                                .opacity(0.0)
                                                                                                .group_hover(row_name.clone(), |s| s.opacity(1.0))
                                                                                                .child(format!("@{}", f.user.username)),
                                                                                        ),
                                                                                )
                                                                                .child(
                                                                                    div()
                                                                                        .truncate()
                                                                                        .text_xs()
                                                                                        .text_color(rgb(theme::text_muted()))
                                                                                        .child("Outgoing Friend Request"),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            rounded_icon_btn(
                                                                                &format!("friend-cancel-{pid}"),
                                                                                "x",
                                                                                theme::red(),
                                                                                32.0,
                                                                                18.0,
                                                                            )
                                                                            .tooltip(|_, cx| {
                                                                                cx.new(|_| TextTip {
                                                                                    label: "Cancel Request".to_string(),
                                                                                })
                                                                                .into()
                                                                            })
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let pid = pid.clone();
                                                                                this.run_social_action(cx, move |client| client.remove_friend(&pid));
                                                                            })),
                                                                        )
                                                                }).collect::<Vec<_>>())
                                                            })
                                                            .when(incoming.is_empty() && outgoing.is_empty() && friends_tab == "pending", |sec| {
                                                                sec.child(
                                                                    div()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .items_center()
                                                                        .gap_3()
                                                                        .py_10()
                                                                        .px_4()
                                                                        .child(icon("inbox", 44.0, theme::text_faint()))
                                                                        .child(
                                                                            div()
                                                                                .text_sm()
                                                                                .text_color(rgb(theme::text_muted()))
                                                                                .text_center()
                                                                                .child(if friend_search_query.is_empty() {
                                                                                    "No pending requests — you're all caught up."
                                                                                } else {
                                                                                    "No matches for that search."
                                                                                }),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                                })
                                                .when(show_friends_tab, |s| {
                                                    let q = friend_search_query.clone();
                                                    let filtered: Vec<&FriendEntryDto> = self
                                                        .friends
                                                        .iter()
                                                        .filter(|f| {
                                                            f.status == "accepted"
                                                                && (friends_tab != "online"
                                                                    || (f.user.presence != "offline"
                                                                        && !f.user.presence.is_empty()))
                                                                && (q.is_empty()
                                                                    || f.user.display_name.to_lowercase().contains(&q)
                                                                    || f.user.username.to_lowercase().contains(&q))
                                                        })
                                                        .collect();
                                                    let title = if friends_tab == "online" {
                                                        "ONLINE"
                                                    } else {
                                                        "ALL FRIENDS"
                                                    };
                                                    s.child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .mt_2()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(rgb(theme::text_faint()))
                                                                    .child(format!("{} — {}", title, filtered.len())),
                                                            )
                                                            .children(filtered.iter().map(|f| {
                                                                let pid = f.user.id.clone();
                                                                let pid_call = pid.clone();
                                                                let pid_msg = pid.clone();
                                                                let ok_profile = f.user.clone();
                                                                let row_name = format!("friend-row-{}", f.user.id);
                                                                div()
                                                                    .id(format!("friend-ok-{}", f.user.id))
                                                                    .group(row_name.clone())
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_3()
                                                                    .w_full()
                                                                    .border_t_1()
                                                                    .border_color(rgb(theme::bg_hover()))
                                                                    .py(px(10.0))
                                                                    .px_3()
                                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                    .on_mouse_down(gpui::MouseButton::Right, {
                                                                        let u2 = ok_profile.clone();
                                                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                            this.open_user_menu(u2.clone(), event.position, cx);
                                                                        })
                                                                    })
                                                                    .child(avatar_with_status(
                                                                        f.user.avatar_url.as_ref().filter(|u| !u.is_empty()).map(|u| format!("{}{}", self.base_url.trim_end_matches('/'), u)),
                                                                        &f.user.display_name,
                                                                        parse_hex_color(&f.user.avatar_color),
                                                                        32.0,
                                                                        theme::bg_main(),
                                                                        &f.user.presence,
                                                                    ))
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_col()
                                                                            .min_w_0()
                                                                            .flex_1()
                                                                            .child(
                                                                                div()
                                                                                    .flex()
                                                                                    .flex_row()
                                                                                    .items_baseline()
                                                                                    .gap_2()
                                                                                    .child(
                                                                                        div()
                                                                                            .truncate()
                                                                                            .text_sm()
                                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                                            .text_color(rgb(theme::text_body()))
                                                                                            .child(f.user.display_name.clone()),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .truncate()
                                                                                            .text_xs()
                                                                                            .text_color(rgb(theme::text_faint()))
                                                                                            .opacity(0.0)
                                                                                            .group_hover(row_name.clone(), |s| s.opacity(1.0))
                                                                                            .child(format!("@{}", f.user.username)),
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .truncate()
                                                                                    .text_xs()
                                                                                    .text_color(rgb(theme::text_muted()))
                                                                                    .child(if !f.user.status_text.is_empty() {
                                                                                        f.user.status_text.clone()
                                                                                    } else {
                                                                                        presence_label(&f.user.presence).to_string()
                                                                                    }),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_2()
                                                                            .flex_none()
                                                                            .child(
                                                                                rounded_icon_btn(
                                                                                    &format!("friend-call-{pid}"),
                                                                                    "phone",
                                                                                    theme::text_muted(),
                                                                                    40.0,
                                                                                    20.0,
                                                                                )
                                                                                .tooltip(|_, cx| {
                                                                                    cx.new(|_| TextTip {
                                                                                        label: "Voice Call".to_string(),
                                                                                    })
                                                                                    .into()
                                                                                })
                                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                                    this.ctx_open_dm_call(pid_call.clone(), cx);
                                                                                })),
                                                                            )
                                                                            .child(
                                                                                rounded_icon_btn(
                                                                                    &format!("friend-msg-{pid}"),
                                                                                    "chat",
                                                                                    theme::text_muted(),
                                                                                    40.0,
                                                                                    20.0,
                                                                                )
                                                                                .tooltip(|_, cx| {
                                                                                    cx.new(|_| TextTip {
                                                                                        label: "Message".to_string(),
                                                                                    })
                                                                                    .into()
                                                                                })
                                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                                    this.open_dm_with_peer(pid_msg.clone(), cx);
                                                                                })),
                                                                            )
                                                                            .child(
                                                                                rounded_icon_btn(
                                                                                    &format!("friend-more-{pid}"),
                                                                                    "dots",
                                                                                    theme::text_muted(),
                                                                                    40.0,
                                                                                    20.0,
                                                                                )
                                                                                .tooltip(|_, cx| {
                                                                                    cx.new(|_| TextTip {
                                                                                        label: "More".to_string(),
                                                                                    })
                                                                                    .into()
                                                                                })
                                                                                .on_mouse_down(gpui::MouseButton::Left, {
                                                                                    let u2 = ok_profile.clone();
                                                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                                                    })
                                                                                }),
                                                                            ),
                                                                    )
                                                            }).collect::<Vec<_>>())
                                                            .when(filtered.is_empty(), |sec| {
                                                                sec.child(
                                                                    div()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .items_center()
                                                                        .gap_3()
                                                                        .py_10()
                                                                        .px_4()
                                                                        .child(icon(
                                                                            if q.is_empty() { "users" } else { "search" },
                                                                            44.0,
                                                                            theme::text_faint(),
                                                                        ))
                                                                        .child(
                                                                            div()
                                                                                .text_sm()
                                                                                .text_color(rgb(theme::text_muted()))
                                                                                .text_center()
                                                                                .child(if !q.is_empty() {
                                                                                    "No one matches that search."
                                                                                } else if friends_tab == "online" {
                                                                                    "No friends online right now — check back soon."
                                                                                } else {
                                                                                    "No friends here yet — add some with the Add Friend tab."
                                                                                }),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                                })
                                                .when(show_blocked_tab, |s| {
                                                    let n = self.blocked_users.len();
                                                    s.child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .mt_2()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(rgb(theme::text_faint()))
                                                                    .child(format!("BLOCKED — {n}")),
                                                            )
                                                            .children(self.blocked_users.iter().map(|u| {
                                                                let pid = u.id.clone();
                                                                div()
                                                                    .id(format!("blocked-{}", u.id))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_3()
                                                                    .w_full()
                                                                    .border_t_1()
                                                                    .border_color(rgb(theme::bg_hover()))
                                                                    .py(px(10.0))
                                                                    .px_3()
                                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                    .child(avatar_plain(
                                                                        u.avatar_url.as_ref().filter(|au| !au.is_empty()).map(|au| format!("{}{}", self.base_url.trim_end_matches('/'), au)),
                                                                        &u.display_name,
                                                                        parse_hex_color(&u.avatar_color),
                                                                        32.0,
                                                                    ))
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_col()
                                                                            .min_w_0()
                                                                            .flex_1()
                                                                            .child(
                                                                                div()
                                                                                    .truncate()
                                                                                    .text_sm()
                                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                                    .text_color(rgb(theme::text_body()))
                                                                                    .child(u.display_name.clone()),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .truncate()
                                                                                    .text_xs()
                                                                                .text_color(rgb(theme::text_faint()))
                                                                                .child(format!("@{}", u.username)),
                                                                            ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .id(format!("unblock-{pid}"))
                                                                            .flex_none()
                                                                            .rounded_md()
                                                                            .px_3()
                                                                            .py_1()
                                                                            .text_xs()
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                            .cursor_pointer()
                                                                            .bg(rgb(theme::bg_elevated()))
                                                                            .text_color(rgb(theme::text_body()))
                                                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let pid = pid.clone();
                                                                                this.run_social_action(cx, move |client| client.unblock_user(&pid));
                                                                            }))
                                                                            .child("Unblock"),
                                                                    )
                                                            }).collect::<Vec<_>>())
                                                            .when(self.blocked_users.is_empty(), |sec| {
                                                                sec.child(
                                                                    div()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .items_center()
                                                                        .gap_3()
                                                                        .py_10()
                                                                        .px_4()
                                                                        .child(icon("users", 44.0, theme::text_faint()))
                                                                        .child(
                                                                            div()
                                                                                .text_sm()
                                                                                .text_color(rgb(theme::text_muted()))
                                                                                .text_center()
                                                                                .child("You haven't blocked anyone."),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                                }),
                                        )
                                        .when(vw_logical_w >= 1024.0, |x| {
                                            let voice_by_user: std::collections::HashMap<String, String> = self
                                                .voice_participants
                                                .iter()
                                                .map(|p| {
                                                    let ch_name = self
                                                        .servers
                                                        .iter()
                                                        .flat_map(|srv| srv.channels.iter())
                                                        .find(|c| c.id == p.channel_id)
                                                        .map(|c| c.name.clone())
                                                        .unwrap_or_else(|| "Voice".to_string());
                                                    (p.user_id.clone(), ch_name)
                                                })
                                                .collect();
                                            let active: Vec<&FriendEntryDto> = self
                                                .friends
                                                .iter()
                                                .filter(|f| {
                                                    f.status == "accepted"
                                                        && (matches!(
                                                            f.user.presence.as_str(),
                                                            "online" | "idle" | "dnd"
                                                        ) || voice_by_user.contains_key(&f.user.id))
                                                })
                                                .collect();
                                            let has_cards = !active.is_empty();
                                            x.child(
                                                div()
                                                    .w(px(360.0))
                                                    .flex_none()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .px_1()
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::text_body()))
                                                            .child("Active Now"),
                                                    )
                                                    .children(active.iter().map(|f| {
                                                        let pid = f.user.id.clone();
                                                        let pid_msg = pid.clone();
                                                        let card_profile = f.user.clone();
                                                        let voice_ch = voice_by_user.get(&f.user.id).cloned();
                                                        div()
                                                            .id(format!("activenow-{}", f.user.id))
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_3()
                                                            .w_full()
                                                            .rounded_lg()
                                                            .border_1()
                                                            .border_color(rgb(theme::bg_hover()))
                                                            .bg(rgb(theme::bg_sidebar()))
                                                            .p_4()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                this.open_dm_with_peer(pid_msg.clone(), cx);
                                                            }))
                                                            .on_mouse_down(gpui::MouseButton::Right, {
                                                                let u2 = card_profile.clone();
                                                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                    this.open_user_menu(u2.clone(), event.position, cx);
                                                                })
                                                            })
                                                            .child(avatar_with_status(
                                                                f.user.avatar_url.as_ref().filter(|u| !u.is_empty()).map(|u| format!("{}{}", self.base_url.trim_end_matches('/'), u)),
                                                                &f.user.display_name,
                                                                parse_hex_color(&f.user.avatar_color),
                                                                32.0,
                                                                theme::bg_sidebar(),
                                                                &f.user.presence,
                                                            ))
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .flex_col()
                                                                    .min_w_0()
                                                                    .flex_1()
                                                                    .child(
                                                                        div()
                                                                            .truncate()
                                                                            .text_sm()
                                                                            .text_color(rgb(theme::text_body()))
                                                                            .child(f.user.display_name.clone()),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .truncate()
                                                                            .text_xs()
                                                                            .text_color(rgb(theme::text_faint()))
                                                                            .child(match &voice_ch {
                                                                                Some(ch) => format!("In voice · {ch}"),
                                                                                None => presence_label(&f.user.presence).to_string(),
                                                                            }),
                                                                    ),
                                                            )
                                                            .when(voice_ch.is_some(), |card| {
                                                                card.child(icon("volume-2", 20.0, theme::text_muted()))
                                                            })
                                                    }).collect::<Vec<_>>())
                                                    .when(!has_cards, |col| {
                                                        col.child(
                                                            div()
                                                                .rounded_lg()
                                                                .border_1()
                                                                .border_color(rgb(theme::bg_hover()))
                                                                .bg(rgb(theme::bg_sidebar()))
                                                                .p_4()
                                                                .flex()
                                                                .flex_col()
                                                                .items_center()
                                                                .gap_2()
                                                                .child(
                                                                    div()
                                                                        .text_sm()
                                                                        .font_weight(FontWeight::SEMIBOLD)
                                                                        .text_color(rgb(theme::text_body()))
                                                                        .text_center()
                                                                        .child("It's quiet for now"),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(rgb(theme::text_muted()))
                                                                        .text_center()
                                                                        .child("When friends come online or jump into voice, they'll hang out here."),
                                                                ),
                                                        )
                                                    }),
                                            )
                                        }),
                                )
                            })
                            .when(self.servers.is_empty() && !self.show_friends, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_3()
                                        .mt(px(72.0))
                                        .child(div().text_size(px(56.0)).child("🦄"))
                                        .child(
                                            div()
                                                .text_xl()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(theme::text_primary()))
                                                .child("Welcome to Unicorn"),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(rgb(theme::text_muted()))
                                                .child("Create your first server, or join one with an invite code."),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap_2()
                                                .mt_2()
                                                .child(
                                                    div()
                                                        .id("welcome-create")
                                                        .rounded_md()
                                                        .px_4()
                                                        .py_2()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .cursor_pointer()
                                                        .bg(rgb(theme::green()))
                                                        .text_color(gpui::white())
                                                        .hover(|s| s.bg(rgb(theme::green_hover())))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.open_create_server(cx);
                                                        }))
                                                        .child("Create Server"),
                                                )
                                                .child(
                                                    div()
                                                        .id("welcome-join")
                                                        .rounded_md()
                                                        .px_4()
                                                        .py_2()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .cursor_pointer()
                                                        .bg(rgb(theme::accent()))
                                                        .text_color(gpui::white())
                                                        .hover(|s| s.bg(rgb(theme::accent_hover())))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.open_join_server(cx);
                                                        }))
                                                        .child("Join Server"),
                                                ),
                                        ),
                                )
                            })
                            .when(!friends_mgmt && (self.has_more_history || self.loading_older), |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_row()
                                        .justify_center()
                                        .pb_3()
                                        .child(
                                            div()
                                                .id("load-older")
                                                .rounded_2xl()
                                                .px_3()
                                                .py_1()
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .cursor_pointer()
                                                .bg(rgb(theme::bg_hover()))
                                                .text_color(rgb(theme::text_muted()))
                                                .hover(|s| {
                                                    s.bg(rgb(theme::bg_active()))
                                                        .text_color(rgb(theme::text_body()))
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.load_older_messages(cx);
                                                }))
                                                .child(if self.loading_older {
                                                    "Loading older messages…"
                                                } else {
                                                    "↑ Load older messages"
                                                }),
                                        ),
                                )
                            })
                            .when(self.active_dm.is_some() && !friends_mgmt, |d| {
                                let dm = self.active_dm.clone().unwrap();
                                let peer = self
                                    .dm_threads
                                    .iter()
                                    .find(|t| t.channel_id == dm.0)
                                    .map(|t| t.peer.clone())
                                    .or_else(|| {
                                        self.friends
                                            .iter()
                                            .find(|f| f.user.id == dm.1)
                                            .map(|f| f.user.clone())
                                    });
                                match peer {
                                    Some(peer) => {
                                        let is_friend = self
                                            .friends
                                            .iter()
                                            .any(|f| f.user.id == peer.id && f.status == "accepted");
                                        let pid = peer.id.clone();
                                        let pid_block = pid.clone();
                                        let username = peer.username.clone();
                                        let pname = peer.display_name.clone();
                                        d.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .px_4()
                                                .pt_4()
                                                .pb_4()
                                                .child(avatar_with_status(
                                                    peer.avatar_url
                                                        .as_ref()
                                                        .filter(|u| !u.is_empty())
                                                        .map(|u| {
                                                            format!(
                                                                "{}{}",
                                                                self.base_url.trim_end_matches('/'),
                                                                u
                                                            )
                                                        }),
                                                    &peer.display_name,
                                                    parse_hex_color(&peer.avatar_color),
                                                    48.0,
                                                    theme::bg_main(),
                                                    &peer.presence,
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(22.0))
                                                        .line_height(px(26.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(rgb(theme::text_primary()))
                                                        .child(pname.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(theme::text_muted()))
                                                        .child(format!("@{username}")),
                                                )
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .text_color(rgb(theme::text_muted()))
                                                        .child("Direct message"),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_4()
                                                        .mt_2()
                                                        .when(is_friend, |row| {
                                                            row.child(
                                                                div()
                                                                    .id("hero-delete-friend")
                                                                    .rounded(px(4.0))
                                                                    .px_3()
                                                                    .py(px(2.0))
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .cursor_pointer()
                                                                    .bg(rgb(theme::bg_elevated()))
                                                                    .text_color(rgb(theme::text_body()))
                                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        let pid = pid.clone();
                                                                        this.run_social_action(cx, move |client| client.remove_friend(&pid));
                                                                    }))
                                                                    .child("Delete Friend"),
                                                            )
                                                        })
                                                        .when(!is_friend, |row| {
                                                            row.child(
                                                                div()
                                                                    .id("hero-add-friend")
                                                                    .rounded(px(4.0))
                                                                    .px_3()
                                                                    .py(px(2.0))
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .cursor_pointer()
                                                                    .bg(rgb(theme::accent()))
                                                                    .text_color(gpui::white())
                                                                    .hover(|s| s.bg(rgb(theme::accent_hover())))
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        let username = username.clone();
                                                                        this.run_social_action(cx, move |client| client.send_friend_request(&username));
                                                                    }))
                                                                    .child("Add Friend"),
                                                            )
                                                        })
                                                        .child(
                                                            div()
                                                                .id("hero-block")
                                                                .rounded(px(4.0))
                                                                .px_3()
                                                                .py(px(2.0))
                                                                .text_sm()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .cursor_pointer()
                                                                .bg(rgb(theme::bg_elevated()))
                                                                .text_color(rgb(theme::red()))
                                                                .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    let pid_block = pid_block.clone();
                                                                    this.run_social_action(cx, move |client| client.block_user(&pid_block));
                                                                }))
                                                                .child("Block"),
                                                        ),
                                                ),
                                        )
                                    }
                                    None => d,
                                }
                            })
                            .when(!friends_mgmt, |d| {
                                d.children(self.messages.iter().enumerate().flat_map(|(ix, m)| {
                                let date_changed = ix == 0
                                    || fmt_date(m.created_at)
                                        != fmt_date(self.messages[ix - 1].created_at);
                                let grouped = ix > 0 && {
                                    let prev = &self.messages[ix - 1];
                                    prev.author_id == m.author_id
                                        && m.created_at >= prev.created_at
                                        && m.created_at - prev.created_at < 300_000
                                        && m.reply_to.is_none()
                                        && !date_changed
                                };
                                let is_own = self
                                    .user
                                    .as_ref()
                                    .map(|u| u.id == m.author.id)
                                    .unwrap_or(false);
                                let cid = m.channel_id.clone();
                                let cid_react = cid.clone();
                                let cid_pick = cid.clone();
                                let cid_heart = cid.clone();
                                let mid = m.id.clone();
                                let mid_pick = mid.clone();
                                let mid_react = mid.clone();
                                let mid_heart = mid.clone();
                                let mid_edit = mid.clone();
                                let mid_del = mid.clone();
                                let mcontent = m.content.clone();
                                let maid = m.author.clone();
                                let maid_name = m.author.clone();
                                let reply_mid = mid.clone();
                                let reply_author = m.author.display_name.clone();
                                let reply_snippet: String =
                                    m.content.chars().take(60).collect();
                                let reply_target_id =
                                    m.reply_to.as_ref().map(|r| r.id.clone());
                                let reply_preview = m.reply_to.as_ref().map(|r| {
                                    format!(
                                        "↩ {}: {}",
                                        r.author_name,
                                        r.content.chars().take(80).collect::<String>()
                                    )
                                });
                                let mut out: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
                                let is_new_divider =
                                    new_divider_id.as_deref() == Some(m.id.as_str());
                                if is_new_divider || date_changed {
                                    let (label, is_new) = if is_new_divider {
                                        ("New".to_string(), true)
                                    } else {
                                        let d = fmt_date(m.created_at);
                                        let label = if d == fmt_date(now_ms()) {
                                            "Today".to_string()
                                        } else if d == fmt_date(now_ms() - 86_400_000) {
                                            "Yesterday".to_string()
                                        } else {
                                            d
                                        };
                                        (label, false)
                                    };
                                    let line_color = if is_new {
                                        rgb(theme::red())
                                    } else {
                                        rgb(theme::bg_active())
                                    };
                                    out.push(
                                        div()
                                            .id(format!("divider-{}", m.id))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .mt_4()
                                            .mb_2()
                                            .child(div().flex_1().h(px(1.0)).bg(line_color))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(if is_new {
                                                        rgb(theme::red())
                                                    } else {
                                                        rgb(theme::text_faint())
                                                    })
                                                    .child(label),
                                            )
                                            .child(div().flex_1().h(px(1.0)).bg(line_color)),
                                    );
                                }
                                let row = div()
                                    .group(format!("msg-row-{}", m.id))
                                    .id(format!("msg-{}", m.id))
                                    .flex()
                                    .flex_row()
                                    .gap_3()
                                    .when(!grouped && ix > 0, |d| d.mt_4())
                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                    .on_mouse_down(gpui::MouseButton::Right, {
                                        let msg_c = m.clone();
                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            this.message_menu = Some((msg_c.clone(), event.position));
                                            cx.notify();
                                        })
                                    })
                                    .when(is_own, |d| {
                                        d.on_mouse_down(
                                            gpui::MouseButton::Left,
                                            cx.listener({
                                                let mid_edit = mid_edit.clone();
                                                let mcontent = mcontent.clone();
                                                move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                    if event.click_count >= 2 {
                                                        this.start_edit_message(mid_edit.clone(), mcontent.clone(), cx);
                                                    }
                                                }
                                            }),
                                        )
                                    })
                                    .when(
                                        self.highlight_message
                                            .as_ref()
                                            .map(|(hid, exp)| hid == &m.id && *exp > now_ms())
                                            .unwrap_or(false),
                                        |d| d.bg(rgb(theme::bg_active())),
                                    )
                                    .child(
                                        div()
                                            .id(format!("mavatar-{}", m.id))
                                            .size(px(36.0))
                                            .flex_none()
                                            .rounded_2xl()
                                            .bg(rgb(parse_hex_color(&m.author.avatar_color)))
                                            .border_2()
                                            .border_color(rgb(presence_color(&m.author.presence)))
                                            .when(grouped, |d| {
                                                d.bg(gpui::hsla(0.0, 0.0, 0.0, 0.0))
                                                    .border_color(gpui::hsla(0.0, 0.0, 0.0, 0.0))
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(gpui::white())
                                            .cursor_pointer()
                                            .on_click({
                                                let u = maid.clone();
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_profile(u.clone(), cx);
                                                })
                                                })
                                                .on_mouse_down(gpui::MouseButton::Right, {
                                                    let u2 = maid.clone();
                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                        cx.stop_propagation();
                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                    })
                                                })
                                            .overflow_hidden()
                                            .child(
                                                if grouped {
                                                    div()
                                                        .text_size(px(9.0))
                                                        .text_color(gpui::hsla(0.0, 0.0, 1.0, 0.0))
                                                        .group_hover(
                                                            format!("msg-row-{}", m.id),
                                                            |s| {
                                                                s.text_color(rgb(theme::text_faint()))
                                                            },
                                                        )
                                                        .child(fmt_time(m.created_at))
                                                        .into_any()
                                                } else if let Some(url) = m
                                                    .author
                                                    .avatar_url
                                                    .as_ref()
                                                    .filter(|u| !u.is_empty())
                                                {
                                                    gpui::img(format!(
                                                        "{}{}",
                                                        self.base_url.trim_end_matches('/'),
                                                        url
                                                    ))
                                                    .size_full()
                                                    .into_any()
                                                } else {
                                                    div()
                                                        .child(
                                                            m.author
                                                                .display_name
                                                                .chars()
                                                                .next()
                                                                .map(|c| c.to_string())
                                                                .unwrap_or_else(|| {
                                                                    "?".to_string()
                                                                }),
                                                        )
                                                        .into_any()
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_baseline()
                                                    .gap_2()
                                                    .when(grouped, |h| h.h(px(0.0)).overflow_hidden())
                                                    .child(
                                                        div()
                                                            .id(format!("mname-{}", m.id))
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(if is_own {
                                                                rgb(0xA5B4FC)
                                                            } else {
                                                                rgb(theme::text_primary())
                                                            })
                                                            .cursor_pointer()
                                                            .on_click({
                                                                let u = maid_name.clone();
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.open_profile(u.clone(), cx);
                                                                })
                                                                })
                                                                .on_mouse_down(gpui::MouseButton::Right, {
                                                                    let u2 = maid_name.clone();
                                                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                        cx.stop_propagation();
                                                                        this.open_user_menu(u2.clone(), event.position, cx);
                                                                    })
                                                                })
                                                            .child(m.author.display_name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme::text_faint()))
                                                            .child(fmt_time(m.created_at)),
                                                    )
                                                    .when(m.edited_at.is_some(), |d| {
                                                        d.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child("(edited)"),
                                                        )
                                                    })
                                                    .when(m.pinned, |d| {
                                                        d.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(rgb(theme::horn_gold()))
                                                                .child("📌 pinned"),
                                                        )
                                                    }),
                                            )
                                            .when(reply_preview.is_some(), |d| {
                                                d.child(
                                                    div()
                                                        .id(format!("reply-jump-{mid}"))
                                                        .truncate()
                                                        .text_xs()
                                                        .cursor_pointer()
                                                        .text_color(rgb(theme::text_faint()))
                                                        .hover(|s| s.text_color(rgb(theme::text_body())))
                                                        .on_click(cx.listener({
                                                            let target_id = reply_target_id.clone();
                                                            move |this, _, _, cx| {
                                                                if let Some(tid) = target_id.clone() {
                                                                    if !tid.is_empty() {
                                                                        this.pending_jump =
                                                                            Some((tid, 0, 0));
                                                                        this.check_jump(cx);
                                                                    }
                                                                }
                                                            }
                                                        }))
                                                        .child(SharedString::from(
                                                            reply_preview.clone().unwrap_or_default(),
                                                        )),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .max_w(px(780.0))
                                                    .children(
                                                        parse_markdown(&m.content)
                                                            .into_iter()
                                                            .enumerate()
                                                            .map(|(seg_ix, seg)| match seg {
                                                                MdSeg::Code(code) => div()
                                                                    .w_full()
                                                                    .rounded_md()
                                                                    .bg(rgb(theme::bg_rail()))
                                                                    .p_2()
                                                                    .text_sm()
                                                                    .font_family("Consolas")
                                                                    .text_color(rgb(theme::text_body()))
                                                                    .child(code)
                                                                    .into_any(),
                                                                MdSeg::Text(text, highlights, links) => {
                                                                    let body = if links.is_empty() {
                                                                        gpui::StyledText::new(text)
                                                                            .with_highlights(highlights)
                                                                            .into_any()
                                                                    } else {
                                                                        let ranges: Vec<std::ops::Range<usize>> =
                                                                            links.iter().map(|(r, _)| r.clone()).collect();
                                                                        let urls: Vec<String> =
                                                                            links.iter().map(|(_, u)| u.clone()).collect();
                                                                        gpui::InteractiveText::new(
                                                                            format!("msg-{}-seg-{seg_ix}", m.id),
                                                                            gpui::StyledText::new(text)
                                                                                .with_highlights(highlights),
                                                                        )
                                                                        .on_click(ranges, move |ix, _window, cx| {
                                                                            if let Some(url) = urls.get(ix) {
                                                                                cx.open_url(url);
                                                                            }
                                                                        })
                                                                        .into_any()
                                                                    };
                                                                    div()
                                                                        .text_size(px(15.0))
                                                                        .text_color(rgb(theme::text_body()))
                                                                        .child(body)
                                                                        .into_any()
                                                                }
                                                            })
                                                            .collect::<Vec<_>>(),
                                                    ),
                                            )
                                            .when(!m.attachments.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .mt_1()
                                                        .children(m.attachments.iter().map(|a| {
                                                            let full_url = if a.url.starts_with("http") {
                                                                a.url.clone()
                                                            } else {
                                                                format!("{}{}", self.base_url.trim_end_matches('/'), a.url)
                                                            };
                                                            let lower = a.filename.to_ascii_lowercase();
                                                            let is_image = a.mime_type.starts_with("image/")
                                                                || [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                                                                    .iter()
                                                                    .any(|e| lower.ends_with(e));
                                                            let is_video = a.mime_type.starts_with("video/")
                                                                || [".mp4", ".webm", ".mov", ".mkv"]
                                                                    .iter()
                                                                    .any(|e| lower.ends_with(e));
                                                            if is_image {
                                                                let url = full_url.clone();
                                                                let name = a.filename.clone();
                                                                div()
                                                                    .id(format!("att-img-{}-{}", m.id, a.id))
                                                                    .w(px(320.0))
                                                                    .h(px(200.0))
                                                                    .flex_none()
                                                                    .rounded_lg()
                                                                    .overflow_hidden()
                                                                    .bg(rgb(theme::bg_elevated()))
                                                                    .cursor_pointer()
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        this.lightbox_url = Some(url.clone());
                                                                        this.lightbox_name = name.clone();
                                                                        this.modal = Modal::Lightbox;
                                                                        cx.notify();
                                                                    }))
                                                                    .child(gpui::img(full_url).size_full())
                                                                    .into_any()
                                                            } else {
                                                                let url = full_url.clone();
                                                                div()
                                                                    .id(format!("att-file-{}-{}", m.id, a.id))
                                                                    .flex()
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .gap_2()
                                                                    .rounded_md()
                                                                    .px_3()
                                                                    .py_2()
                                                                    .bg(rgb(theme::bg_elevated()))
                                                                    .cursor_pointer()
                                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                        cx.open_url(&url);
                                                                    }))
                                                                    .child(if is_video { "▶" } else { "📎" })
                                                                    .child(
                                                                        div()
                                                                            .flex()
                                                                            .flex_col()
                                                                            .min_w_0()
                                                                            .child(
                                                                                div()
                                                                                    .truncate()
                                                                                    .text_sm()
                                                                                    .text_color(rgb(theme::text_body()))
                                                                                    .child(a.filename.clone()),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .text_color(rgb(theme::text_faint()))
                                                                                    .child(format!(
                                                                                        "{} • {}",
                                                                                        fmt_bytes(a.size),
                                                                                        if is_video {
                                                                                            "Video — opens in browser"
                                                                                        } else {
                                                                                            "File — opens in browser"
                                                                                        }
                                                                                    )),
                                                                            ),
                                                                    )
                                                                    .into_any()
                                                            }
                                                        })),
                                                )
                                            })
                                                                                        .when(!m.reactions.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .gap_1()
                                                        .mt_1()
                                                        .children(m.reactions.iter().map(|r| {
                                                            let reacted = self
                                                                .user
                                                                .as_ref()
                                                                .map(|u| r.user_ids.contains(&u.id))
                                                                .unwrap_or(false);
                                                            let emoji = r.emoji.clone();
                                                            let cid_p = cid.clone();
                                                            let mid_p = mid.clone();
                                                            div()
                                                                .id(format!("pill-{mid}-{}", r.emoji))
                                                                .rounded_2xl()
                                                                .px_2()
                                                                .py_0()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .when(reacted, |b| {
                                                                    b.bg(rgb(theme::accent()))
                                                                        .text_color(gpui::white())
                                                                })
                                                                .when(!reacted, |b| {
                                                                    b.bg(rgb(theme::bg_elevated()))
                                                                        .text_color(rgb(theme::text_muted()))
                                                                })
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.react_message(cid_p.clone(), mid_p.clone(), emoji.clone(), cx);
                                                                }))
                                                                .child(format!("{} {}", r.emoji, r.count))
                                                        })),
                                                )
                                            })
                                            .when(!grouped || is_own, |d| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .gap_3()
                                                        .mt_1()
                                                        .opacity(if is_own { 1.0 } else { 0.0 })
                                                        .group_hover(
                                                            format!("msg-row-{}", m.id),
                                                            |s| s.opacity(1.0),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!("msg-react-picker-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(gpui::white()))
                                                                .on_click({
                                                                    let mid_toggle = mid.clone();
                                                                    cx.listener(move |this, _, _, cx| {
                                                                        if this.reaction_picker_for.as_deref() == Some(mid_toggle.as_str()) {
                                                                            this.reaction_picker_for = None;
                                                                        } else {
                                                                            this.reaction_picker_for = Some(mid_toggle.clone());
                                                                        }
                                                                        cx.notify();
                                                                    })
                                                                })
                                                                .child("😀"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!("msg-react-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(gpui::white()))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.react_message(cid_react.clone(), mid_react.clone(), "👍".to_string(), cx);
                                                                }))
                                                                .child("👍"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!("msg-react-heart-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(rgb(theme::red())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.react_message(cid_heart.clone(), mid_heart.clone(), "❤️".to_string(), cx);
                                                                }))
                                                                .child("❤️"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!("msg-reply-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(rgb(theme::text_primary())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.start_reply(reply_mid.clone(), reply_author.clone(), reply_snippet.clone(), cx);
                                                                }))
                                                                .child("Reply"),
                                                        )
                                                    .when(
                                                        self.reaction_picker_for.as_deref()
                                                            == Some(mid.as_str()),
                                                        |d| {
                                                            d.child(
                                                                div()
                                                                    .flex()
                                                                    .flex_row()
                                                                    .gap_1()
                                                                    .mt_1()
                                                                    .children(
                                                                        ["👍", "🔥", "😂", "❤️", "👀", "🎮", "💯", "🚀"]
                                                                            .iter()
                                                                            .enumerate()
                                                                            .map(|(ix, e)| {
                                                                                let emoji = e.to_string();
                                                                                div()
                                                                                    .id(format!("picker-{mid}-{ix}"))
                                                                                    .rounded_md()
                                                                                    .px_2()
                                                                                    .py_1()
                                                                                    .text_sm()
                                                                                    .cursor_pointer()
                                                                                    .bg(rgb(theme::bg_elevated()))
                                                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                                    .on_click(cx.listener({
                                                                                        let cid_p = cid_pick.clone();
                                                                                        let mid_p = mid_pick.clone();
                                                                                        move |this, _, _, cx| {
                                                                                            this.reaction_picker_for = None;
                                                                                            this.react_message(cid_p.clone(), mid_p.clone(), emoji.clone(), cx);
                                                                                        }
                                                                                    }))
                                                                                    .child(e.to_string())
                                                                            })
                                                                            .collect::<Vec<_>>(),
                                                                    ),
                                                            )
                                                        },
                                                    )
                                                    .child(
                                                        div()
                                                            .id(format!("msg-pin-{mid}"))
                                                            .text_xs()
                                                            .cursor_pointer()
                                                            .text_color(rgb(theme::text_faint()))
                                                            .hover(|s| s.text_color(rgb(theme::horn_gold())))
                                                            .on_click(cx.listener({
                                                                let cid_pin = m.channel_id.clone();
                                                                let mid_pin = mid.clone();
                                                                let was_pinned = m.pinned;
                                                                move |this, _, _, cx| {
                                                                    this.toggle_pin_message(
                                                                        cid_pin.clone(),
                                                                        mid_pin.clone(),
                                                                        was_pinned,
                                                                        cx,
                                                                    );
                                                                }
                                                            }))
                                                            .child(if m.pinned {
                                                                "Unpin"
                                                            } else {
                                                                "Pin"
                                                            }),
                                                    )
                                                    .when(is_own, |d| {
                                                        d.child(
                                                            div()
                                                                .id(format!("msg-edit-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(rgb(theme::text_primary())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.start_edit_message(mid_edit.clone(), mcontent.clone(), cx);
                                                                }))
                                                                .child("Edit"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!("msg-del-{mid}"))
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .text_color(rgb(theme::text_faint()))
                                                                .hover(|s| s.text_color(rgb(theme::red())))
                                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                                    this.start_delete_message_confirm(mid_del.clone(), cx);
                                                                }))
                                                                .child("Delete"),
                                                        )
                                                    }),
                                                )
                                            }),
                                    );
                                out.push(row);
                                out
                            }))
                            })
                            .when(self.messages.is_empty() && !friends_mgmt && !self.servers.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::text_faint()))
                                        .child("No messages yet — say hello."),
                                )
                            }),
                    )
                    .when(!friends_mgmt && self.scroll.offset().y < px(-80.0), |d| {
                        d.child(
                            div()
                                .id("jump-bottom")
                                .absolute()
                                .bottom(px(104.0))
                                .right(px(16.0))
                                .rounded_2xl()
                                .px_3()
                                .py_1()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .bg(rgb(theme::accent()))
                                .text_color(gpui::white())
                                .hover(|s| s.bg(rgb(theme::accent_hover())))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.scroll.scroll_to_bottom();
                                    cx.notify();
                                }))
                                .child("↓ New messages"),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .border_t_1()
                            .border_color(theme::divider())
                            .child(
                                div()
                                    .h(px(20.0))
                                    .flex()
                                    .items_center()
                                    .px_4()
                                    .pt_1()
                                    .text_xs()
                                    .text_color(rgb(theme::text_faint()))
                                    .child(SharedString::from(typing_label.clone())),
                            )
                            .when(reply_banner.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .px_4()
                                        .pt_2()
                                        .text_xs()
                                        .text_color(rgb(theme::accent()))
                                        .child(format!(
                                            "Replying to {}: {}",
                                            reply_banner
                                                .as_ref()
                                                .map(|(_, a, _)| a.clone())
                                                .unwrap_or_default(),
                                            reply_banner
                                                .as_ref()
                                                .map(|(_, _, s)| s.clone())
                                                .unwrap_or_default(),
                                        ))
                                        .child(
                                            div()
                                                .id("reply-cancel")
                                                .cursor_pointer()
                                                .text_color(rgb(theme::text_muted()))
                                                .hover(|s| s.text_color(gpui::white()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.cancel_reply(cx);
                                                }))
                                                .child("Cancel"),
                                        ),
                                )
                            })
                            .when(self.editing_message.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .px_4()
                                        .pt_2()
                                        .text_xs()
                                        .text_color(rgb(theme::amber()))
                                        .child("Editing message — Enter saves,")
                                        .child(
                                            div()
                                                .id("edit-cancel")
                                                .cursor_pointer()
                                                .text_color(rgb(theme::text_muted()))
                                                .hover(|s| s.text_color(gpui::white()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.cancel_edit(cx);
                                                }))
                                                .child("Cancel"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .px_6()
                                    .py_3()
                                    .when(locked_for_me && !friends_mgmt, |d| {
                                        d.child(
                                            div()
                                                .rounded_lg()
                                                .bg(rgb(theme::bg_input()))
                                                .px_3()
                                                .py_2()
                                                .text_sm()
                                                .text_color(rgb(theme::text_placeholder()))
                                                .child("This channel is locked — only managers can send messages"),
                                        )
                                    })
                                    .when(
                                        !locked_for_me
                                            && !friends_mgmt
                                            && slowmode_remaining > 0,
                                        |d| {
                                            d.child(
                                                div()
                                                    .rounded_lg()
                                                    .bg(rgb(theme::bg_input()))
                                                    .px_3()
                                                    .py_2()
                                                    .text_sm()
                                                    .text_color(rgb(theme::amber()))
                                                    .child(format!(
                                                        "⏳ Slowmode — wait {}s between messages",
                                                        (slowmode_remaining + 999) / 1000
                                                    )),
                                            )
                                        },
                                    )
                                    .when(
                                        !locked_for_me && !friends_mgmt && slowmode_remaining == 0,
                                        |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .rounded_xl()
                                                .bg(theme::raised_background())
                                                .border_1()
                                                .border_color(theme::surface_edge())
                                                .when(self.file_drag_over, |d| {
                                                    d.border_color(rgb(theme::accent()))
                                                })
                                                .px_3()
                                                .py_2()
                                                .when(!self.mention_suggestions.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_1()
                                                            .px_1()
                                                            .pb_1()
                                                            .children(
                                                                self.mention_suggestions
                                                                    .iter()
                                                                    .enumerate()
                                                                    .map(|(ix, (label, insert))| {
                                                                        let label = label.clone();
                                                                        let insert = insert.clone();
                                                                        div()
                                                                            .id(format!("mention-sugg-{ix}"))
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_2()
                                                                            .rounded_md()
                                                                            .px_2()
                                                                            .py_1()
                                                                            .cursor_pointer()
                                                                            .when(ix == self.mention_selected, |s| {
                                                                                s.bg(rgb(theme::bg_active()))
                                                                            })
                                                                            .when(ix != self.mention_selected, |s| {
                                                                                s.bg(rgb(theme::bg_main()))
                                                                            })
                                                                            .hover(|s| {
                                                                                s.bg(rgb(theme::bg_hover()))
                                                                            })
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                let _ = label;
                                                                                let _ = insert;
                                                                                this.apply_mention(ix, cx);
                                                                            }))
                                                                            .child(
                                                                                div()
                                                                                    .text_sm()
                                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                                    .text_color(rgb(theme::text_body()))
                                                                                    .child(label),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_xs()
                                                                                    .text_color(rgb(theme::text_faint()))
                                                                                    .child(insert),
                                                                            )
                                                                    }),
                                                            ),
                                                    )
                                                })
                                                .when(self.emoji_open, |d| {
                                                    d.child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .gap_1()
                                                            .px_1()
                                                            .pb_1()
                                                            .children(
                                                                ["😀", "😂", "❤️", "👍", "🔥", "🎉", "👀", "💯"]
                                                                    .iter()
                                                                    .enumerate()
                                                                    .map(|(ix, e)| {
                                                                        let emoji = e.to_string();
                                                                        div()
                                                                            .id(format!("emoji-{ix}"))
                                                                            .rounded_md()
                                                                            .px_1()
                                                                            .text_base()
                                                                            .cursor_pointer()
                                                                            .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                                this.composer.update(cx, |field, cx| {
                                                                                    field.append_text(cx, &emoji);
                                                                                });
                                                                            }))
                                                                            .child(e.to_string())
                                                                    }),
                                                            ),
                                                    )
                                                })
                                                .when(!self.pending_attachments.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .flex_wrap()
                                                            .gap_1()
                                                            .px_1()
                                                            .children(
                                                                self.pending_attachments
                                                                    .iter()
                                                                    .enumerate()
                                                                    .map(|(ix, a)| {
                                                                        let fname = a.filename.clone();
                                                                        let fsize = a.size;
                                                                        div()
                                                                            .id(format!("pending-att-{ix}"))
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap_1()
                                                                            .rounded_md()
                                                                            .bg(rgb(theme::bg_main()))
                                                                            .px_2()
                                                                            .py_1()
                                                                            .text_xs()
                                                                            .child(format!(
                                                                                "📎 {fname} ({})",
                                                                                fmt_bytes(fsize)
                                                                            ))
                                                                            .child(
                                                                                div()
                                                                                    .id(format!("pending-att-x-{ix}"))
                                                                                    .cursor_pointer()
                                                                                    .text_color(rgb(theme::text_muted()))
                                                                                    .hover(|s| s.text_color(rgb(theme::red())))
                                                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                                                        if ix < this.pending_attachments.len() {
                                                                                            this.pending_attachments.remove(ix);
                                                                                        }
                                                                                        cx.notify();
                                                                                    }))
                                                                                    .child("✕"),
                                                                            )
                                                                    }),
                                                            ),
                                                    )
                                                })
                                                .child(self.composer.clone())
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .id("composer-attach")
                                                                .tooltip(|_, cx| {
                                                                    cx.new(|_| TextTip {
                                                                        label: "Attach files".to_string(),
                                                                    })
                                                                    .into()
                                                                })
                                                                .flex_none()
                                                                .cursor_pointer()
                                                                .text_base()
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.pick_attachments(cx);
                                                                }))
                                                                .child("📎"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("composer-emoji")
                                                                .tooltip(|_, cx| {
                                                                    cx.new(|_| TextTip {
                                                                        label: "Emoji".to_string(),
                                                                    })
                                                                    .into()
                                                                })
                                                                .flex_none()
                                                                .cursor_pointer()
                                                                .text_base()
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.emoji_open = !this.emoji_open;
                                                                    cx.notify();
                                                                }))
                                                                .child("🙂"),
                                                        )
                                                        .child(div().flex_1())
                                                        .when(composer_len > 3000, |d| {
                                                            let remaining = 4000i64 - composer_len as i64;
                                                            d.child(
                                                                div()
                                                                    .flex_none()
                                                                    .pr_1()
                                                                    .text_xs()
                                                                    .text_color(rgb(
                                                                        if remaining < 100 {
                                                                            theme::red()
                                                                        } else if remaining < 500 {
                                                                            theme::amber()
                                                                        } else {
                                                                            theme::text_faint()
                                                                        },
                                                                    ))
                                                                    .child(remaining.to_string()),
                                                            )
                                                        })
                                                        .child(
                                                            div()
                                                                .id("composer-send")
                                                                .tooltip(|_, cx| {
                                                                    cx.new(|_| TextTip {
                                                                        label: "Send message".to_string(),
                                                                    })
                                                                    .into()
                                                                })
                                                                .rounded_md()
                                                                .px_3()
                                                                .py_1()
                                                                .flex_none()
                                                                .cursor_pointer()
                                                                .bg(rgb(theme::accent()))
                                                                .text_color(gpui::white())
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .hover(|s| s.bg(rgb(theme::accent_hover())))
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.send_message(cx);
                                                                }))
                                                                .child("Send"),
                                                        ),
                                                ),
                                        )
                                    }),
                            ),
                    )
            )
                    .when_some(dm_peer.as_ref().filter(|_| show_dm_profile), |workspace, peer| {
                        let user = peer.clone();
                        workspace.child(
                            div().id("dm-profile-sidebar").w(dm_panel_width).h_full()
                                .flex_none().flex().flex_col().border_l_1().border_color(theme::divider())
                                .bg(theme::pane_background(theme::bg_sidebar()))
                                .child(div().h(px(theme::HEADER_H)).flex_none().flex().items_center()
                                    .px_3().gap_2().border_b_1().border_color(theme::divider())
                                    .child(div().flex_1().text_sm().font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::text_primary())).child("Profile"))
                                    .child(rounded_icon_btn("dm-profile-close", "x", theme::text_muted(), 26.0, 14.0)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.show_dm_profile = false;
                                            cx.notify();
                                        }))))
                                .child(div().id("dm-profile-scroll").h((viewport_h - px(theme::HEADER_H)).max(px(0.0)))
                                    .overflow_y_scroll().p_3().flex().flex_col().gap_3()
                                    .child(self.profile_card(peer))
                                    .child(crate::components::buttons::primary_btn("dm-full-profile", "View full profile")
                                        .on_click(cx.listener(move |this, _, _, cx| this.open_profile(user.clone(), cx)))))
                        )
                    })
                    .when(
                        show_member_panel,
                        |d| {
                            d.child(
                                div()
                                    .id("members-panel")
                                    .w(px(232.0))
                                    .flex_none()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .bg(theme::pane_background(theme::bg_sidebar()))
                                    .border_l_1()
                                    .border_color(theme::divider())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .px_3()
                                            .h(px(theme::HEADER_H))
                                            .flex_none()
                                            .border_b_1()
                                            .border_color(theme::divider())
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(theme::text_faint()))
                                                    .child(format!(
                                                        "MEMBERS — {}",
                                                        sorted_members.len()
                                                    )),
                                            )
                                            .child(div().flex_1())
                                            .child(
                                                div()
                                                    .id("members-filter")
                                                    .rounded_2xl()
                                                    .px_2()
                                                    .py_0()
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .when(self.members_online_only, |b| {
                                                        b.bg(rgb(theme::accent()))
                                                            .text_color(gpui::white())
                                                    })
                                                    .when(!self.members_online_only, |b| {
                                                        b.bg(rgb(theme::bg_main()))
                                                            .text_color(rgb(theme::text_faint()))
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.members_online_only =
                                                            !this.members_online_only;
                                                        cx.notify();
                                                    }))
                                                    .child("Online only"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("members-right-scroll")
                                            .flex_none()
                                            .h(members_list_h)
                                            .overflow_y_scroll()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .px_2()
                                            .py_2()
                                            .children({
                                                let mut items: Vec<gpui::AnyElement> = Vec::new();
                                                let mut prev_online: Option<bool> = None;
                                                for member in &sorted_members {
                                                    let is_online = !(member.presence == "offline" || member.presence.is_empty());
                                                    if prev_online != Some(is_online) {
                                                        prev_online = Some(is_online);
                                                        let count = sorted_members
                                                            .iter()
                                                            .filter(|m| {
                                                                (!(m.presence == "offline" || m.presence.is_empty())) == is_online
                                                            })
                                                            .count();
                                                        items.push(
                                                            div()
                                                                .id(if is_online {
                                                                    "members-online-header"
                                                                } else {
                                                                    "members-offline-header"
                                                                })
                                                                .px_2()
                                                                .pt_2()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(theme::text_faint()))
                                                                .child(format!(
                                                                    "{} — {}",
                                                                    if is_online { "ONLINE" } else { "OFFLINE" },
                                                                    count
                                                                ))
                                                                .into_any(),
                                                        );
                                                    }
                                                let profile = member.clone();
                                                let name_color = {
                                                    let detail = active_server;
                                                    if detail
                                                        .map(|s| s.server.owner_id == member.id)
                                                        .unwrap_or(false)
                                                    {
                                                        0xA5B4FC
                                                    } else if let Some(role) = detail
                                                        .and_then(|s| top_role(s, &member.id))
                                                    {
                                                        parse_hex_color(&role.color)
                                                    } else if member.presence == "offline"
                                                        || member.presence.is_empty()
                                                    {
                                                        theme::text_faint()
                                                    } else {
                                                        theme::text_body()
                                                    }
                                                };
                                                let row_el = div()
                                                    .id(format!("member-{}", member.id))
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_sm()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(theme::bg_hover())))
                                                    .on_click({
                                                        let u = profile.clone();
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.open_profile(u.clone(), cx);
                                                        })
                                                        })
                                                        .on_mouse_down(gpui::MouseButton::Right, {
                                                            let u2 = profile.clone();
                                                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                                                this.open_user_menu(u2.clone(), event.position, cx);
                                                            })
                                                        })
                                                    .child(
                                                        div()
                                                            .size(px(32.0))
                                                            .flex_none()
                                                            .rounded_2xl()
                                                            .overflow_hidden()
                                                            .bg(rgb(parse_hex_color(
                                                                &member.avatar_color,
                                                            )))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_xs()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(gpui::white())
                                                            .child(
                                                                if let Some(url) = member
                                                                    .avatar_url
                                                                    .as_ref()
                                                                    .filter(|u| !u.is_empty())
                                                                {
                                                                    gpui::img(format!(
                                                                        "{}{}",
                                                                        self.base_url
                                                                            .trim_end_matches('/'),
                                                                        url
                                                                    ))
                                                                    .size_full()
                                                                    .into_any()
                                                                } else {
                                                                    div()
                                                                        .child(
                                                                            member
                                                                                .display_name
                                                                                .chars()
                                                                                .next()
                                                                                .map(|c| c.to_string())
                                                                                .unwrap_or_else(|| {
                                                                                    "?".to_string()
                                                                                }),
                                                                        )
                                                                        .into_any()
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_col()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(
                                                                div()
                                                                    .truncate()
                                                                    .text_sm()
                                                                    .text_color(rgb(name_color))
                                                                    .child(member.display_name.clone()),
                                                            )
                                                            .when(
                                                                !member.status_text.is_empty(),
                                                                |c| {
                                                                    c.child(
                                                                        div()
                                                                            .truncate()
                                                                            .text_xs()
                                                                            .text_color(rgb(
                                                                                theme::text_faint(),
                                                                            ))
                                                                            .child(
                                                                                member
                                                                                    .status_text
                                                                                    .clone(),
                                                                            ),
                                                                    )
                                                                },
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(format!("member-msg-{}", member.id))
                                                            .flex_none()
                                                            .rounded_md()
                                                            .px_1()
                                                            .py_0()
                                                            .text_xs()
                                                            .cursor_pointer()
                                                            .text_color(rgb(theme::text_muted()))
                                                            .hover(|s| {
                                                                s.bg(rgb(theme::bg_hover()))
                                                                    .text_color(gpui::white())
                                                            })
                                                            .on_click({
                                                                let mid = member.id.clone();
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.open_dm_with_peer(mid.clone(), cx);
                                                                })
                                                            })
                                                            .child("💬"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(format!("member-call-{}", member.id))
                                                            .flex_none()
                                                            .rounded_md()
                                                            .px_1()
                                                            .py_0()
                                                            .text_xs()
                                                            .cursor_pointer()
                                                            .text_color(rgb(theme::text_muted()))
                                                            .hover(|s| {
                                                                s.bg(rgb(theme::bg_hover()))
                                                                    .text_color(gpui::white())
                                                            })
                                                            .on_click({
                                                                let mid = member.id.clone();
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.ctx_open_dm_call(mid.clone(), cx);
                                                                })
                                                            })
                                                            .child("📞"),
                                                    )
                                                    .child(
                                                        div()
                                                            .size(px(8.0))
                                                            .flex_none()
                                                            .rounded_2xl()
                                                            .bg(rgb(presence_color(
                                                                &member.presence,
                                                            ))),
                                                    );
                                                items.push(row_el.into_any());
                                                }
                                                items
                                            }),
                                    ),
                            )
                        },
                    )
                    .when(self.arena_open && self.voice_channel_id.is_some(), |d| {
                        d.child(self.render_arena(cx, window))
                    })
    }
}

impl gpui::Render for RootView {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.window_is_active = window.is_window_active();
        let now = now_ms();
        self.notifications.retain(|(_, _, expires, _)| *expires > now);
        let base_title = if self.screen == Screen::Connect {
            "Unicorn".to_string()
        } else if self.show_friends {
            match &self.active_dm {
                Some((_, _, name)) => format!("Unicorn — @{name}"),
                None => "Unicorn — Friends".to_string(),
            }
        } else {
            self.active_channel
                .as_ref()
                .and_then(|cid| {
                    self.servers
                        .iter()
                        .flat_map(|s| s.channels.iter())
                        .find(|c| &c.id == cid)
                        .map(|c| format!("Unicorn — #{}", c.name))
                })
                .unwrap_or_else(|| "Unicorn".to_string())
        };
        let total_mentions: u32 = self.mention_counts.values().sum();
        let desired_title = if total_mentions > 0 && self.screen != Screen::Connect {
            format!("({total_mentions}) {base_title}")
        } else {
            base_title
        };
        #[cfg(windows)]
        {
            let color = theme::bg_rail();
            if self.caption_color != Some(color) {
                theme::apply_window_chrome(window, color);
                self.caption_color = Some(color);
            }
        }
        if desired_title != self.window_title_cache {
            window.set_window_title(&desired_title);
            self.window_title_cache = desired_title;
        }
        div()
            .id("app")
            .size_full()
            .overflow_hidden()
            .bg(rgb(theme::bg_main()))
            .font_family(theme::FONT_FAMILY)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if this.ptt_capturing {
                    if key != "f11" {
                        this.local_settings.ptt_key = key.to_string();
                        this.ptt_capturing = false;
                        this.persist_local_settings();
                        cx.notify();
                    }
                    return;
                }
                if key == "escape" && (this.input_devices_open || this.output_devices_open) {
                    this.input_devices_open = false;
                    this.output_devices_open = false;
                    cx.notify();
                    return;
                }
                if key == "escape" && (this.channel_menu.take().is_some() || this.server_menu.take().is_some()) {
                    cx.notify();
                    return;
                }
                if key == "escape" && this.context_menu.is_some() {
                    this.context_menu = None;
                    cx.notify();
                    return;
                }
                if event.keystroke.modifiers.control && key == "/" {
                    if this.modal == Modal::Shortcuts {
                        this.modal = Modal::None;
                    } else {
                        this.modal = Modal::Shortcuts;
                    }
                    cx.notify();
                    return;
                }
                if event.keystroke.modifiers.control && key == "f" {
                    if this.modal != Modal::Search {
                        this.open_search(window, cx);
                    }
                    return;
                }
                if key == "escape" && this.message_menu.is_some() {
                    this.message_menu = None;
                    cx.notify();
                    return;
                }
                if key == "escape" && this.dm_create_open {
                    this.dm_create_open = false;
                    cx.notify();
                    return;
                }
                if key == "escape" && this.modal != Modal::None && this.modal != Modal::QuickSwitch {
                    this.modal = Modal::None;
                    cx.notify();
                    return;
                }
                if event.keystroke.modifiers.control && key == "k" {
                    if this.modal == Modal::QuickSwitch {
                        this.modal = Modal::None;
                    } else {
                        this.open_quick_switch(window, cx);
                    }
                    return;
                }
                if key == "escape" && this.modal == Modal::QuickSwitch {
                    this.modal = Modal::None;
                    cx.notify();
                    return;
                }
                if this.modal == Modal::Search && (key == "down" || key == "up") {
                    let len = this.search_results.len();
                    if len > 0 {
                        if key == "down" {
                            this.search_selected = (this.search_selected + 1) % len;
                        } else {
                            this.search_selected =
                                if this.search_selected == 0 { len - 1 } else { this.search_selected - 1 };
                        }
                        cx.notify();
                    }
                    return;
                }
                if this.modal == Modal::QuickSwitch && (key == "down" || key == "up") {
                    let query = this.quick_input.read(cx).text().to_string();
                    let len = this.quick_entries(&query).len();
                    if len > 0 {
                        if key == "down" {
                            this.quick_selected = (this.quick_selected + 1) % len;
                        } else {
                            this.quick_selected =
                                if this.quick_selected == 0 { len - 1 } else { this.quick_selected - 1 };
                        }
                        cx.notify();
                    }
                    return;
                }
                if !this.mention_suggestions.is_empty() {
                    if key == "down" {
                        this.mention_selected =
                            (this.mention_selected + 1) % this.mention_suggestions.len();
                        cx.notify();
                        return;
                    }
                    if key == "up" {
                        let len = this.mention_suggestions.len();
                        this.mention_selected = if this.mention_selected == 0 {
                            len - 1
                        } else {
                            this.mention_selected - 1
                        };
                        cx.notify();
                        return;
                    }
                }
                if key == "f11" {
                    window.toggle_fullscreen();
                }
                if this.local_settings.ptt_enabled && key == this.local_settings.ptt_key.as_str() {
                    if let Some(tx) = &this.voice_tx {
                        let _ = tx.send(VoiceCommand::SetPttBlocked(false));
                    }
                }
            }))
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _window, cx| {
                let _ = cx;
                if this.local_settings.ptt_enabled
                    && event.keystroke.key == this.local_settings.ptt_key.as_str()
                {
                    if let Some(tx) = &this.voice_tx {
                        let _ = tx.send(VoiceCommand::SetPttBlocked(true));
                    }
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.vad_dragging {
                        this.vad_dragging = false;
                        this.persist_local_settings();
                        changed = true;
                    }
                    if this.drag_over_channel.is_some() {
                        this.drag_over_channel = None;
                        changed = true;
                    }
                    if this.file_drag_over {
                        this.file_drag_over = false;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .when(self.screen == Screen::Connect, |d| d.child(self.connect.clone()))
            .when(self.screen == Screen::Workspace, |d| {
                d.child(self.render_workspace(cx, window))
            })
            .when(
                self.screen == Screen::Workspace && !self.notifications.is_empty(),
                |d| d.child(self.render_toasts(cx, window)),
            )
            .when(
                self.screen == Screen::Workspace && self.modal != Modal::None,
                |d| d.child(self.render_modal(cx, window)),
            )
            .when(self.server_menu.is_some(), |d| d.child(self.render_server_menu(cx, window)))
            .when(self.channel_menu.is_some(), |d| d.child(self.render_channel_menu(cx, window)))
            .when(self.context_menu.is_some(), |d| {
                d.child(self.render_user_menu(cx, window))
            })
            .when(self.message_menu.is_some(), |d| {
                d.child(self.render_message_menu(cx, window))
            })
            .when(
                self.incoming_call.is_some() || self.outgoing_call.is_some(),
                |d| d.child(self.render_call_overlay(cx)),
            )
    }
}
