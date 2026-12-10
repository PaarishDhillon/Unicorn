use gpui::prelude::*;
use gpui::{
    Context, Entity, FontWeight, ScrollHandle, SharedString, Subscription, TaskExt, Window, div,
    px, rgb,
};

use serde_json::{Value, json};

use crate::components::text_field::{TextField, TextFieldEvent};
use crate::services::api::{ApiClient, MessageDto, ServerDetailDto, UserDto, run_blocking};
use crate::services::ws::{WsCommand, connect_ws};
use crate::theme;

use super::connect::{ConnectView, LoginSuccess};

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Connect,
    Workspace,
}

pub struct RootView {
    pub(crate) connect: Entity<ConnectView>,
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
    composer: Entity<TextField>,
    _composer_subscription: Subscription,
    typing: Vec<(String, String, i64)>,
    last_typing_sent_ms: i64,
}

fn parse_hex_color(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(theme::ACCENT)
}

fn fmt_time(ms: i64) -> String {
    let secs = ms / 1000;
    format!("{:02}:{:02} UTC", (secs / 3600) % 24, (secs / 60) % 60)
}

impl RootView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let connect = cx.new(|cx| ConnectView::new(cx));
        let subscription = cx.subscribe(
            &connect,
            |this, _emitter, event: &LoginSuccess, cx| {
                this.token = Some(event.token.clone());
                this.base_url = event.server_url.clone();
                this.user = Some(event.user.clone());
                this.screen = Screen::Workspace;
                this.start_ws(cx);
                this.load_servers(cx);
            },
        );
        let composer = cx.new(|cx| {
            TextField::new(cx, "composer", "", "Message…", false)
        });
        let composer_subscription = cx.subscribe(
            &composer,
            |this, _emitter, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::EnterPressed => this.send_message(cx),
                TextFieldEvent::Changed => this.maybe_typing(cx),
            },
        );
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
            composer,
            _composer_subscription: composer_subscription,
            typing: Vec::new(),
            last_typing_sent_ms: 0,
        };
        view.restore_session(cx);
        view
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

    fn send_message(&mut self, cx: &mut Context<Self>) {
        let Some(channel_id) = self.active_channel.clone() else {
            return;
        };
        let text = self.composer.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.composer.update(cx, |field, cx| field.clear(cx));
        let ack_id = format!("msg-{}", now_ms());
        self.send_ws(
            "message:send",
            json!({ "channelId": channel_id, "content": text }),
            Some(ack_id),
        );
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
        let event = frame.get("event").and_then(|v| v.as_str()).unwrap_or("");
        let payload = frame.get("payload").cloned().unwrap_or(Value::Null);
        match event {
            "message:new" => {
                if let Ok(message) = serde_json::from_value::<MessageDto>(payload) {
                    if self.active_channel.as_deref() == Some(message.channel_id.as_str())
                        && !self.messages.iter().any(|m| m.id == message.id)
                    {
                        self.messages.push(message);
                        self.scroll.scroll_to_bottom();
                    }
                }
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
            "server:updated" => {
                self.load_servers(cx);
            }
            "__ack" => {
                if payload.get("ok").and_then(|v| v.as_bool()) == Some(false) {
                    if let Some(error) = payload.get("error").and_then(|v| v.as_str()) {
                        self.status = SharedString::from(error.to_string());
                    }
                }
            }
            "__closed" => {
                self.status = "Live connection lost — restart the app to reconnect".into();
            }
            _ => {}
        }
        cx.notify();
    }

    /// Restore a keychain-stored session for the default local server.
    fn restore_session(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let creds = cx
                .update(|cx| cx.read_credentials("http://127.0.0.1:3001"))
                .await;
            let token = match creds {
                Ok(Some((_username, token_bytes))) => {
                    String::from_utf8_lossy(&token_bytes).to_string()
                }
                _ => return,
            };
            let client = ApiClient::new("http://127.0.0.1:3001", Some(token.clone()));
            let rx = run_blocking(move || client.me());
            if let Ok(Ok(user)) = rx.await {
                let _ = this.update(cx, |view, cx| {
                    view.token = Some(token.clone());
                    view.base_url = "http://127.0.0.1:3001".into();
                    view.user = Some(user);
                    view.screen = Screen::Workspace;
                    view.start_ws(cx);
                    view.load_servers(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_servers(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self.token.clone() else {
            return;
        };
        let client = ApiClient::new(self.base_url.clone(), Some(token));
        let rx = run_blocking(move || client.servers());
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(servers) => {
                        let prev_channel = view.active_channel.clone();
                        view.servers = servers;
                        view.active_server = if view.servers.is_empty() { None } else { Some(0) };
                        let next_channel = view.servers.first().and_then(|s| {
                            prev_channel
                                .as_ref()
                                .filter(|id| s.channels.iter().any(|c| &c.id == *id))
                                .cloned()
                                .or_else(|| {
                                    s.channels
                                        .iter()
                                        .find(|c| c.kind == "text")
                                        .map(|c| c.id.clone())
                                })
                        });
                        if let Some(cid) = next_channel {
                            view.active_channel = Some(cid.clone());
                            view.send_ws("channel:join", json!(cid), None);
                            view.load_messages(cx);
                        }
                    }
                    Err(e) => {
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
                        view.messages = messages;
                        view.scroll.scroll_to_bottom();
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

    fn select_server(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.active_server = Some(idx);
        self.active_channel = self
            .servers
            .get(idx)
            .and_then(|s| s.channels.iter().find(|c| c.kind == "text"))
            .map(|c| c.id.clone());
        self.messages.clear();
        if self.active_channel.is_some() {
            self.load_messages(cx);
        }
        cx.notify();
    }

    fn select_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        let prev_channel = self.active_channel.clone();
        if let Some(prev) = prev_channel {
            if prev != channel_id {
                self.send_ws("channel:leave", json!(prev), None);
            }
        }
        self.active_channel = Some(channel_id.clone());
        self.messages.clear();
        self.typing.clear();
        self.send_ws("channel:join", json!(channel_id), None);
        self.load_messages(cx);
        cx.notify();
    }

    fn logout(&mut self, cx: &mut Context<Self>) {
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

    fn render_workspace(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_server = self
            .active_server
            .and_then(|i| self.servers.get(i));
        let active_channel = active_server.and_then(|s| {
            self.active_channel
                .as_ref()
                .and_then(|id| s.channels.iter().find(|c| &c.id == id))
        });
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

        div()
            .id("workspace")
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(theme::BG_MAIN))
            // Server rail
            .child(
                div()
                    .w(px(72.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .bg(rgb(theme::BG_RAIL))
                    .children(self.servers.iter().enumerate().map(|(ix, s)| {
                        let initials: String = s
                            .server
                            .name
                            .chars()
                            .take(2)
                            .collect::<String>()
                            .to_uppercase();
                        div()
                            .id(format!("server-{ix}"))
                            .size(px(48.0))
                            .rounded_xl()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if self.active_server == Some(ix) {
                                rgb(theme::ACCENT)
                            } else {
                                rgb(parse_hex_color(&s.server.icon_color))
                            })
                            .text_color(gpui::white())
                            .font_weight(FontWeight::BOLD)
                            .text_sm()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_server(ix, cx);
                            }))
                            .child(initials)
                    })),
            )
            // Channel sidebar
            .child(
                div()
                    .w(px(240.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::BG_SIDEBAR))
                    .child(
                        div()
                            .h(px(48.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .px_4()
                            .border_b_1()
                            .border_color(rgb(0x1F2023))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT_BODY))
                                    .truncate()
                                    .child(active_server.map(|s| s.server.name.clone()).unwrap_or_default()),
                            ),
                    )
                    .child(
                        div()
                            .id("channels-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .px_2()
                            .py_3()
                            .flex()
                            .flex_col()
                            .gap_4()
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
                                            .text_color(rgb(theme::TEXT_FAINT))
                                            .child("TEXT CHANNELS"),
                                    )
                                    .children(active_server.map(|s| {
                                        s.channels
                                            .iter()
                                            .filter(|c| c.kind == "text")
                                            .map(|c| {
                                                let cid = c.id.clone();
                                                let is_active = self.active_channel.as_deref() == Some(cid.as_str());
                                                div()
                                                    .id(format!("channel-{cid}"))
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_sm()
                                                    .cursor_pointer()
                                                    .when(is_active, |d| {
                                                        d.bg(rgb(theme::BG_ACTIVE))
                                                            .text_color(rgb(theme::TEXT_PRIMARY))
                                                    })
                                                    .when(!is_active, |d| {
                                                        d.text_color(rgb(theme::TEXT_MUTED))
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.select_channel(cid.clone(), cx);
                                                    }))
                                                    .child(format!("# {}", c.name))
                                            })
                                            .collect::<Vec<_>>()
                                    }).unwrap_or_default()),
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
                                            .text_color(rgb(theme::TEXT_FAINT))
                                            .child("VOICE & STREAM"),
                                    )
                                    .children(active_server.map(|s| {
                                        s.channels
                                            .iter()
                                            .filter(|c| c.kind == "voice")
                                            .map(|c| {
                                                div()
                                                    .id(format!("voice-{}", c.id))
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_sm()
                                                    .text_color(rgb(theme::TEXT_MUTED))
                                                    .child(format!("🔊 {}", c.name))
                                            })
                                            .collect::<Vec<_>>()
                                    }).unwrap_or_default()),
                            ),
                    )
                    // Self footer + logout
                    .child(
                        div()
                            .h(px(54.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .bg(rgb(theme::BG_ELEVATED))
                            .child(
                                div()
                                    .size(px(32.0))
                                    .flex_none()
                                    .rounded_full()
                                    .bg(rgb(self.user.as_ref().map(|u| parse_hex_color(&u.avatar_color)).unwrap_or(theme::ACCENT)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(gpui::white())
                                    .child(
                                        self.user
                                            .as_ref()
                                            .and_then(|u| u.display_name.chars().next())
                                            .map(|c| c.to_string())
                                            .unwrap_or_else(|| "?".to_string()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT_BODY))
                                            .child(self.user.as_ref().map(|u| u.display_name.clone()).unwrap_or_default()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(theme::TEXT_FAINT))
                                            .child(self.user.as_ref().map(|u| format!("@{}", u.username)).unwrap_or_default()),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id("logout")
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::RED))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(theme::RED_HOVER)).text_color(gpui::white()))
                                    .on_click(cx.listener(|this, _, _, cx| this.logout(cx)))
                                    .child("Log out"),
                            ),
                    ),
            )
            // Main chat area
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .bg(rgb(theme::BG_MAIN))
                    .child(
                        div()
                            .h(px(48.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_4()
                            .border_b_1()
                            .border_color(rgb(0x1F2023))
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::TEXT_BODY))
                            .child(format!(
                                "{}",
                                active_channel.map(|c| format!("# {}", c.name)).unwrap_or_else(|| "Select a channel".to_string())
                            )),
                    )
                    .child(
                        div()
                            .id("messages-scroll")
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .overflow_y_scroll()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .children(self.messages.iter().map(|m| {
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_3()
                                    .child(
                                        div()
                                            .size(px(36.0))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(rgb(parse_hex_color(&m.author.avatar_color)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(gpui::white())
                                            .child(
                                                m.author
                                                    .display_name
                                                    .chars()
                                                    .next()
                                                    .map(|c| c.to_string())
                                                    .unwrap_or_else(|| "?".to_string()),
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
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(rgb(theme::TEXT_PRIMARY))
                                                            .child(m.author.display_name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(theme::TEXT_FAINT))
                                                            .child(fmt_time(m.created_at)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(rgb(theme::TEXT_BODY))
                                                    .child(m.content.clone()),
                                            ),
                                    )
                            }))
                            .when(self.messages.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::TEXT_FAINT))
                                        .child("No messages yet — live sending arrives with the WebSocket slice."),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .border_t_1()
                            .border_color(rgb(0x1F2023))
                            .when(!typing_label.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px_4()
                                        .pt_2()
                                        .text_xs()
                                        .text_color(rgb(theme::TEXT_FAINT))
                                        .child(SharedString::from(typing_label.clone())),
                                )
                            })
                            .child(
                                div()
                                    .px_4()
                                    .py_3()
                                    .when(locked_for_me, |d| {
                                        d.child(
                                            div()
                                                .rounded_lg()
                                                .bg(rgb(theme::BG_INPUT))
                                                .px_3()
                                                .py_2()
                                                .text_sm()
                                                .text_color(rgb(theme::TEXT_PLACEHOLDER))
                                                .child("This channel is locked — only managers can send messages"),
                                        )
                                    })
                                    .when(!locked_for_me, |d| d.child(self.composer.clone())),
                            ),
                    ),
            )
    }
}

impl gpui::Render for RootView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("app")
            .size_full()
            .font_family(theme::FONT_FAMILY)
            .when(self.screen == Screen::Connect, |d| d.child(self.connect.clone()))
            .when(self.screen == Screen::Workspace, |d| {
                d.child(self.render_workspace(cx))
            })
    }
}
