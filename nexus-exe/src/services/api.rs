//! REST client for the existing Node server (Bearer-token JSON API).
//!
//! Requests run on a plain background thread via `reqwest::blocking` and
//! results cross into GPUI through a futures oneshot channel awaited inside
//! `cx.spawn` — the UI thread never blocks on network I/O.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---- DTOs mirroring shared/src/types.ts wire shapes ----

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_color: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    #[serde(default)]
    pub status_text: String,
    #[serde(default)]
    pub presence: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDto {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub slowmode_seconds: i64,
    #[serde(default)]
    pub is_stage: bool,
    #[serde(default)]
    pub is_locked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDto {
    pub id: String,
    pub name: String,
    pub icon_color: String,
    pub owner_id: String,
    #[serde(default)]
    pub invite_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelOverrideDto {
    pub channel_id: String,
    pub role_id: String,
    pub permission: i64,
    pub allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryDto {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleDto {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub permissions: i64,
    #[serde(default)]
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDetailDto {
    pub server: ServerDto,
    #[serde(default)]
    pub channels: Vec<ChannelDto>,
    #[serde(default)]
    pub members: Vec<UserDto>,
    #[serde(default)]
    pub categories: Vec<CategoryDto>,
    #[serde(default)]
    pub roles: Vec<RoleDto>,
    #[serde(default)]
    pub member_roles: std::collections::HashMap<String, Vec<String>>,
    #[serde(default)]
    pub channel_overrides: Vec<ChannelOverrideDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerIceDto {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerUrlDto {
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub kind: String,
}

fn mime_guess(filename: &str) -> &'static str {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".mp4") {
        "video/mp4"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else {
        "application/octet-stream"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDto {
    pub id: String,
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, rename = "mimeType")]
    pub mime_type: String,
    #[serde(default)]
    pub size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionDto {
    pub emoji: String,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub user_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyPreviewDto {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    pub id: String,
    pub channel_id: String,
    pub author_id: String,
    pub author: UserDto,
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentDto>,
    #[serde(default)]
    pub reactions: Vec<ReactionDto>,
    #[serde(default)]
    pub reply_to: Option<ReplyPreviewDto>,
    #[serde(default)]
    pub edited_at: Option<i64>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceParticipantDto {
    pub user_id: String,
    pub user: UserDto,
    pub channel_id: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub deafened: bool,
    #[serde(default)]
    pub speaking: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(default)]
    pub stage_role: Option<String>,
}

/// DirectCallState from shared types (1-on-1 DM calls).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectCallDto {
    pub call_id: String,
    pub channel_id: String,
    pub caller: UserDto,
    pub callee_id: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendEntryDto {
    pub id: String,
    pub user: UserDto,
    pub status: String,
    #[serde(default)]
    pub dm_channel_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DmThreadDto {
    pub channel_id: String,
    pub peer: UserDto,
    #[serde(default)]
    pub last_message_at: i64,
    #[serde(default)]
    pub last_message_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthData {
    pub token: String,
    pub user: UserDto,
}

// ---- Blocking client (call from a background thread only) ----

/// Canonical key form for a server URL, used identically for REST/WS
/// base URLs and OS-keychain credential keys (write and read MUST match
/// or session restore silently fails for non-default servers).
pub fn normalize_server_url(s: &str) -> String {
    s.trim().trim_end_matches('/').to_string()
}

#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    token: Option<String>,
}

impl ApiClient {
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        Self {
            base_url: normalize_server_url(&base_url.into()),
            token,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let mut req = client.request(method, self.url(path));
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req
            .send()
            .map_err(|e| format!("Cannot reach server at {}: {e}", self.base_url))?;
        let status = resp.status();
        if status.is_success() {
            resp.json::<Value>()
                .map_err(|e| format!("Invalid server response: {e}"))
        } else {
            let text = resp.text().unwrap_or_default();
            let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let message = parsed
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("HTTP {status}"));
            Err(message)
        }
    }

    pub fn health(&self) -> Result<(), String> {
        self.request(reqwest::Method::GET, "/api/health", None)?;
        Ok(())
    }

    pub fn login(&self, username: &str, password: &str) -> Result<AuthData, String> {
        let v = self.request(
            reqwest::Method::POST,
            "/api/auth/login",
            Some(serde_json::json!({ "username": username, "password": password })),
        )?;
        serde_json::from_value(v).map_err(|e| format!("Invalid login response: {e}"))
    }

    pub fn register(
        &self,
        username: &str,
        display_name: &str,
        password: &str,
    ) -> Result<AuthData, String> {
        let v = self.request(
            reqwest::Method::POST,
            "/api/auth/register",
            Some(serde_json::json!({
                "username": username,
                "displayName": display_name,
                "password": password
            })),
        )?;
        serde_json::from_value(v).map_err(|e| format!("Invalid register response: {e}"))
    }

    pub fn me(&self) -> Result<UserDto, String> {
        let v = self.request(reqwest::Method::GET, "/api/auth/me", None)?;
        let user = v.get("user").cloned().unwrap_or(Value::Null);
        serde_json::from_value(user).map_err(|e| format!("Invalid me response: {e}"))
    }

    /// Returns (servers, voice occupant counts by channel id, participants
    /// by channel id).
    pub fn servers(
        &self,
    ) -> Result<
        (
            Vec<ServerDetailDto>,
            std::collections::HashMap<String, usize>,
            std::collections::HashMap<String, Vec<VoiceParticipantDto>>,
        ),
        String,
    > {
        let v = self.request(reqwest::Method::GET, "/api/servers", None)?;
        let list = v.get("servers").cloned().unwrap_or(Value::Null);
        let servers: Vec<ServerDetailDto> =
            serde_json::from_value(list).map_err(|e| format!("Invalid servers response: {e}"))?;
        let mut counts = std::collections::HashMap::new();
        let mut voices = std::collections::HashMap::new();
        if let Some(states) = v.get("voiceStates").and_then(|s| s.as_object()) {
            for (channel_id, participants) in states {
                if let Ok(list) =
                    serde_json::from_value::<Vec<VoiceParticipantDto>>(participants.clone())
                {
                    counts.insert(channel_id.clone(), list.len());
                    voices.insert(channel_id.clone(), list);
                } else if let Some(arr) = participants.as_array() {
                    counts.insert(channel_id.clone(), arr.len());
                }
            }
        }
        Ok((servers, counts, voices))
    }

    pub fn friends(&self) -> Result<Vec<FriendEntryDto>, String> {
        let v = self.request(reqwest::Method::GET, "/api/friends", None)?;
        let list = v.get("friends").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid friends response: {e}"))
    }

    pub fn blocked_users(&self) -> Result<Vec<UserDto>, String> {
        let v = self.request(reqwest::Method::GET, "/api/friends/blocked", None)?;
        let list = v.get("users").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid blocked response: {e}"))
    }

    pub fn dm_threads(&self) -> Result<Vec<DmThreadDto>, String> {
        let v = self.request(reqwest::Method::GET, "/api/dm", None)?;
        let list = v.get("threads").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid DM threads response: {e}"))
    }

    pub fn open_dm(&self, peer_id: &str) -> Result<(ChannelDto, UserDto), String> {
        let v = self.request(
            reqwest::Method::POST,
            "/api/dm/open",
            Some(serde_json::json!({ "peerId": peer_id })),
        )?;
        let channel: ChannelDto = serde_json::from_value(
            v.get("channel").cloned().unwrap_or(Value::Null),
        )
        .map_err(|e| format!("Invalid DM open response: {e}"))?;
        let peer: UserDto = serde_json::from_value(v.get("peer").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid DM open response: {e}"))?;
        Ok((channel, peer))
    }

    pub fn send_friend_request(&self, username: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            "/api/friends/request",
            Some(serde_json::json!({ "username": username })),
        )?;
        Ok(())
    }

    pub fn respond_friend(&self, friendship_id: &str, accept: bool) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            &format!("/api/friends/{friendship_id}/respond"),
            Some(serde_json::json!({ "accept": accept })),
        )?;
        Ok(())
    }

    pub fn remove_friend(&self, peer_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            "/api/friends/remove",
            Some(serde_json::json!({ "peerId": peer_id })),
        )?;
        Ok(())
    }

    pub fn block_user(&self, peer_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            "/api/friends/block",
            Some(serde_json::json!({ "peerId": peer_id })),
        )?;
        Ok(())
    }

    pub fn unblock_user(&self, peer_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            "/api/friends/unblock",
            Some(serde_json::json!({ "peerId": peer_id })),
        )?;
        Ok(())
    }

    pub fn update_server(
        &self,
        server_id: &str,
        name: &str,
        icon_color: &str,
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::PATCH,
            &format!("/api/servers/{server_id}"),
            Some(serde_json::json!({ "name": name, "iconColor": icon_color })),
        )?;
        Ok(())
    }

    pub fn delete_server(&self, server_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::DELETE,
            &format!("/api/servers/{server_id}"),
            None,
        )?;
        Ok(())
    }

    pub fn create_server(&self, name: &str, icon_color: &str) -> Result<ServerDetailDto, String> {
        let v = self.request(
            reqwest::Method::POST,
            "/api/servers",
            Some(serde_json::json!({ "name": name, "iconColor": icon_color })),
        )?;
        serde_json::from_value(v.get("detail").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid create-server response: {e}"))
    }

    pub fn join_server(&self, invite_code: &str) -> Result<ServerDetailDto, String> {
        let v = self.request(
            reqwest::Method::POST,
            "/api/servers/join",
            Some(serde_json::json!({ "inviteCode": invite_code })),
        )?;
        serde_json::from_value(v.get("detail").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid join-server response: {e}"))
    }

    pub fn create_channel(
        &self,
        server_id: &str,
        name: &str,
        topic: Option<&str>,
        kind: &str,
        category_id: Option<&str>,
        slowmode_seconds: i64,
        is_stage: bool,
        is_locked: bool,
    ) -> Result<ChannelDto, String> {
        let v = self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/channels"),
            Some(serde_json::json!({
                "name": name,
                "topic": topic,
                "type": kind,
                "categoryId": category_id,
                "slowmodeSeconds": slowmode_seconds,
                "isStage": is_stage,
                "isLocked": is_locked
            })),
        )?;
        serde_json::from_value(v.get("channel").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid create-channel response: {e}"))
    }

    pub fn update_profile(
        &self,
        display_name: &str,
        status_text: &str,
        presence: &str,
        avatar_color: &str,
        avatar_url: Option<&str>,
        banner_url: Option<&str>,
    ) -> Result<UserDto, String> {
        let v = self.request(
            reqwest::Method::PATCH,
            "/api/users/me",
            Some(serde_json::json!({
                "displayName": display_name,
                "statusText": status_text,
                "presence": presence,
                "avatarColor": avatar_color,
                "avatarUrl": avatar_url,
                "bannerUrl": banner_url
            })),
        )?;
        serde_json::from_value(v.get("user").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid profile response: {e}"))
    }

    /// Upload a local file to POST /api/upload; returns the attachment.
    pub fn upload_file(&self, path: &std::path::Path) -> Result<AttachmentDto, String> {
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "upload".to_string());
        let bytes = std::fs::read(path).map_err(|e| format!("Cannot read file: {e}"))?;
        let mime = mime_guess(&filename);
        let part = reqwest::blocking::multipart::Part::bytes(bytes)
            .file_name(filename)
            .mime_str(mime)
            .map_err(|e| e.to_string())?;
        let form = reqwest::blocking::multipart::Form::new().part("file", part);
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        let mut req = client.post(self.url("/api/upload")).multipart(form);
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        let resp = req
            .send()
            .map_err(|e| format!("Cannot reach server at {}: {e}", self.base_url))?;
        let status = resp.status();
        if status.is_success() {
            let v: Value = resp.json().map_err(|e| e.to_string())?;
            serde_json::from_value(v.get("attachment").cloned().unwrap_or(Value::Null))
                .map_err(|e| format!("Invalid upload response: {e}"))
        } else {
            Err(format!("HTTP {status}"))
        }
    }

    /// GET /api/server-info → shareable addresses for this host.
    /// Server-configured ICE servers (e.g. TURN from the host env).
    pub fn server_ice(&self) -> Result<Vec<ServerIceDto>, String> {
        let v = self.request(reqwest::Method::GET, "/api/server-info", None)?;
        let list = v.get("iceServers").cloned().unwrap_or(Value::Null);
        if list.is_null() {
            return Ok(Vec::new());
        }
        serde_json::from_value(list).map_err(|e| format!("Invalid server-info response: {e}"))
    }

    pub fn server_info(&self) -> Result<Vec<ServerUrlDto>, String> {
        let v = self.request(reqwest::Method::GET, "/api/server-info", None)?;
        let list = v.get("urls").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid server-info response: {e}"))
    }

    pub fn update_channel_full(
        &self,
        channel_id: &str,
        name: &str,
        topic: &str,
        category_id: Option<&str>,
        slowmode_seconds: i64,
        is_stage: bool,
        is_locked: bool,
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::PATCH,
            &format!("/api/channels/{channel_id}"),
            Some(serde_json::json!({
                "name": name,
                "topic": topic,
                "categoryId": category_id,
                "slowmodeSeconds": slowmode_seconds,
                "isStage": is_stage,
                "isLocked": is_locked
            })),
        )?;
        Ok(())
    }

    pub fn set_channel_permission(
        &self,
        channel_id: &str,
        role_id: &str,
        permission: i64,
        allowed: Option<bool>,
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::PUT,
            &format!("/api/channels/{channel_id}/permissions"),
            Some(serde_json::json!({
                "roleId": role_id,
                "permission": permission,
                "allowed": allowed
            })),
        )?;
        Ok(())
    }

    pub fn rename_category(
        &self,
        server_id: &str,
        category_id: &str,
        name: &str,
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::PATCH,
            &format!("/api/servers/{server_id}/categories/{category_id}"),
            Some(serde_json::json!({ "name": name })),
        )?;
        Ok(())
    }

    pub fn delete_category(&self, server_id: &str, category_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::DELETE,
            &format!("/api/servers/{server_id}/categories/{category_id}"),
            None,
        )?;
        Ok(())
    }

    pub fn update_role(
        &self,
        server_id: &str,
        role_id: &str,
        name: &str,
        color: &str,
        permissions: i64,
    ) -> Result<RoleDto, String> {
        let v = self.request(
            reqwest::Method::PATCH,
            &format!("/api/servers/{server_id}/roles/{role_id}"),
            Some(serde_json::json!({
                "name": name,
                "color": color,
                "permissions": permissions
            })),
        )?;
        serde_json::from_value(v.get("role").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid update-role response: {e}"))
    }

    pub fn create_role(
        &self,
        server_id: &str,
        name: &str,
        color: &str,
        permissions: i64,
    ) -> Result<RoleDto, String> {
        let v = self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/roles"),
            Some(serde_json::json!({
                "name": name,
                "color": color,
                "permissions": permissions
            })),
        )?;
        serde_json::from_value(v.get("role").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid create-role response: {e}"))
    }

    pub fn create_category(&self, server_id: &str, name: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/categories"),
            Some(serde_json::json!({ "name": name })),
        )?;
        Ok(())
    }

    pub fn delete_role(&self, server_id: &str, role_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::DELETE,
            &format!("/api/servers/{server_id}/roles/{role_id}"),
            None,
        )?;
        Ok(())
    }

    pub fn set_member_roles(
        &self,
        server_id: &str,
        user_id: &str,
        role_ids: &[String],
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/members/{user_id}/roles"),
            Some(serde_json::json!({ "roleIds": role_ids })),
        )?;
        Ok(())
    }

    pub fn update_channel_lock(&self, channel_id: &str, locked: bool) -> Result<(), String> {
        self.request(
            reqwest::Method::PATCH,
            &format!("/api/channels/{channel_id}"),
            Some(serde_json::json!({ "isLocked": locked })),
        )?;
        Ok(())
    }

    pub fn delete_channel(&self, channel_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::DELETE,
            &format!("/api/channels/{channel_id}"),
            None,
        )?;
        Ok(())
    }

    /// POST /api/servers/:id/members — direct-friend invite (server checks
    /// friendship + Manage Server permission).
    pub fn add_member_to_server(&self, server_id: &str, user_id: &str) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/members"),
            Some(serde_json::json!({ "userId": user_id })),
        )?;
        Ok(())
    }

    pub fn regenerate_invite(&self, server_id: &str) -> Result<ServerDto, String> {
        let v = self.request(
            reqwest::Method::POST,
            &format!("/api/servers/{server_id}/invite/regenerate"),
            None,
        )?;
        serde_json::from_value(v.get("server").cloned().unwrap_or(Value::Null))
            .map_err(|e| format!("Invalid invite response: {e}"))
    }

    pub fn search_messages(&self, query: &str) -> Result<Vec<MessageDto>, String> {
        let encoded: String = query
            .chars()
            .map(|c| match c {
                ' ' => "%20".to_string(),
                '&' => "%26".to_string(),
                '#' => "%23".to_string(),
                '%' => "%25".to_string(),
                '+' => "%2B".to_string(),
                _ => c.to_string(),
            })
            .collect();
        let v = self.request(
            reqwest::Method::GET,
            &format!("/api/search?q={encoded}"),
            None,
        )?;
        let list = v.get("results").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid search response: {e}"))
    }

    pub fn messages(&self, channel_id: &str) -> Result<Vec<MessageDto>, String> {
        let v = self.request(
            reqwest::Method::GET,
            &format!("/api/channels/{channel_id}/messages?limit=80"),
            None,
        )?;
        let list = v.get("messages").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid messages response: {e}"))
    }

    pub fn set_pin(&self, channel_id: &str, message_id: &str, pinned: bool) -> Result<(), String> {
        let method = if pinned {
            reqwest::Method::POST
        } else {
            reqwest::Method::DELETE
        };
        self.request(
            method,
            &format!("/api/channels/{channel_id}/messages/{message_id}/pin"),
            None,
        )?;
        Ok(())
    }

    pub fn pins(&self, channel_id: &str) -> Result<Vec<MessageDto>, String> {
        let v = self.request(
            reqwest::Method::GET,
            &format!("/api/channels/{channel_id}/pins"),
            None,
        )?;
        let list = v.get("pins").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid pins response: {e}"))
    }

    /// One older page: messages with created_at < before_ts (ascending).
    pub fn messages_before(
        &self,
        channel_id: &str,
        before_ts: i64,
        limit: usize,
    ) -> Result<Vec<MessageDto>, String> {
        let v = self.request(
            reqwest::Method::GET,
            &format!(
                "/api/channels/{channel_id}/messages?limit={limit}&before={before_ts}"
            ),
            None,
        )?;
        let list = v.get("messages").cloned().unwrap_or(Value::Null);
        serde_json::from_value(list).map_err(|e| format!("Invalid messages response: {e}"))
    }
}

/// Run blocking work on a background thread; await the receiver inside a
/// GPUI `cx.spawn` closure.
pub fn run_blocking<T, F>(f: F) -> futures::channel::oneshot::Receiver<Result<T, String>>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}
