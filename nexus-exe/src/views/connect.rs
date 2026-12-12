use gpui::prelude::*;
use gpui::{Entity, EventEmitter, FontWeight, SharedString, TaskExt, div, px, rgb};

use crate::components::text_field::TextField;
use crate::services::api::{ApiClient, UserDto, normalize_server_url, run_blocking};
use crate::theme;

/// Emitted on successful sign-in/registration; the root view subscribes.
pub struct LoginSuccess {
    pub token: String,
    pub user: UserDto,
    pub server_url: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Login,
    Register,
}

pub struct ConnectView {
    pub server_url: Entity<TextField>,
    username: Entity<TextField>,
    display_name: Entity<TextField>,
    password: Entity<TextField>,
    mode: Mode,
    status: SharedString,
    connecting: bool,
}

fn field_row(label: &'static str, field: Entity<TextField>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text_muted()))
                .child(label),
        )
        .child(field)
}

impl ConnectView {
    pub fn new(cx: &mut gpui::Context<Self>) -> Self {
        Self {
            server_url: cx.new(|cx| {
                TextField::new(
                    cx,
                    "server-url",
                    "http://127.0.0.1:3001",
                    "Server URL",
                    false,
                )
            }),
            username: cx.new(|cx| TextField::new(cx, "username", "", "Username", false)),
            display_name: cx
                .new(|cx| TextField::new(cx, "display-name", "", "Display name", false)),
            password: cx.new(|cx| TextField::new(cx, "password", "", "Password", true)),
            mode: Mode::Login,
            status: SharedString::default(),
            connecting: false,
        }
    }

    fn connect(&mut self, cx: &mut gpui::Context<Self>) {
        if self.connecting {
            return;
        }
        let server = self
            .server_url
            .read(cx)
            .text()
            .trim()
            .trim_end_matches('/')
            .to_string();
        let username = self.username.read(cx).text().trim().to_string();
        let display = self.display_name.read(cx).text().trim().to_string();
        let password = self.password.read(cx).text().to_string();
        if server.is_empty() || username.is_empty() || password.is_empty() {
            self.status = "Enter the server URL, username and password".into();
            cx.notify();
            return;
        }
        self.status = "Connecting…".into();
        cx.notify();

        let mode = self.mode;
        let client = ApiClient::new(server.clone(), None);
        let rx = run_blocking(move || {
            client.health()?;
            match mode {
                Mode::Login => client.login(&username, &password),
                Mode::Register => {
                    let display_name = if display.is_empty() {
                        username.as_str()
                    } else {
                        display.as_str()
                    };
                    client.register(&username, display_name, &password)
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| Err("Request cancelled".into()));
            let _ = this.update(cx, |view, cx| {
                view.connecting = false;
                match result {
                    Ok(auth) => {
                        cx.write_credentials(
                            &normalize_server_url(&server),
                            &auth.user.id,
                            auth.token.as_bytes(),
                        )
                        .detach_and_log_err(cx);
                        view.status = "Signed in — opening workspace…".into();
                        cx.emit(LoginSuccess {
                            token: auth.token,
                            user: auth.user,
                            server_url: server.clone(),
                        });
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
}

impl EventEmitter<LoginSuccess> for ConnectView {}

impl gpui::Render for ConnectView {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let is_login = self.mode == Mode::Login;
        // Cap the form column at a readable width and center it in the
        // remaining space, so maximizing/fullscreen rearranges cleanly
        // instead of stretching the fields off-screen. (viewport_size()
        // is already logical pixels — no scale_factor division.)
        let form_w = (window.viewport_size().width - px(360.0 + 64.0))
            .min(px(560.0))
            .max(px(240.0));
        div()
            .id("app")
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_row()
            .flex_nowrap()
            .bg(theme::workspace_background())
            .text_color(rgb(theme::text_body()))
            .font_family(theme::FONT_FAMILY)
            .child(
                div()
                    .w(px(360.0))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap_4()
                    .p_8()
                    .bg(theme::pane_background(theme::bg_sidebar()))
                    .border_r_1()
                    .border_color(theme::divider())
                    .child(
                        div()
                            .size(px(56.0))
                            .rounded_xl()
                            .border_1()
                            .border_color(theme::surface_edge())
                            .bg(theme::raised_background())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::components::icon::icon(
                                "horn",
                                30.0,
                                theme::horn_gold(),
                            )),
                    )
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(theme::text_primary()))
                            .child("Unicorn"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(22.0))
                            .text_color(rgb(theme::text_muted()))
                            .child("Voice, chat, and streaming on your own server."),
                    ),
            )
            // Connection details and account form
            .child(
                div()
                    .id("connection-scroll")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p_8()
                    .child(
                        div()
                            .w(form_w)
                            .flex_none()
                            .rounded_xl()
                            .border_1()
                            .border_color(theme::surface_edge())
                            .bg(theme::pane_background(theme::bg_sidebar()))
                            .p_6()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::text_primary()))
                                    .child("Connect to a server"),
                            )
                            .child(field_row("Server URL", self.server_url.clone()))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .rounded_lg()
                                    .bg(rgb(theme::bg_rail()))
                                    .p_1()
                                    .child(
                                        div()
                                            .id("tab-login")
                                            .flex_1()
                                            .rounded_md()
                                            .py_1()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_center()
                                            .cursor_pointer()
                                            .when(is_login, |d| {
                                                d.bg(rgb(theme::accent())).text_color(gpui::white())
                                            })
                                            .when(!is_login, |d| {
                                                d.text_color(rgb(theme::text_muted()))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.mode = Mode::Login;
                                                cx.notify();
                                            }))
                                            .child("Sign In"),
                                    )
                                    .child(
                                        div()
                                            .id("tab-register")
                                            .flex_1()
                                            .rounded_md()
                                            .py_1()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_center()
                                            .cursor_pointer()
                                            .when(!is_login, |d| {
                                                d.bg(rgb(theme::accent())).text_color(gpui::white())
                                            })
                                            .when(is_login, |d| {
                                                d.text_color(rgb(theme::text_muted()))
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.mode = Mode::Register;
                                                cx.notify();
                                            }))
                                            .child("Create Account"),
                                    ),
                            )
                            .child(field_row("Username", self.username.clone()))
                            .when(!is_login, |d| {
                                d.child(field_row("Display Name", self.display_name.clone()))
                            })
                            .child(field_row("Password", self.password.clone()))
                            .when(!self.status.is_empty(), |d| {
                                d.child(
                                    div()
                                        .rounded_lg()
                                        .bg(theme::raised_background())
                                        .px_3()
                                        .py_2()
                                        .text_xs()
                                        .text_color(rgb(theme::text_muted()))
                                        .child(self.status.clone()),
                                )
                            })
                            .child(
                                div()
                                    .id("connect-button")
                                    .w_full()
                                    .rounded_lg()
                                    .bg(rgb(theme::accent()))
                                    .hover(|s| s.bg(rgb(theme::accent_hover())))
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui::white())
                                    .text_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| this.connect(cx)))
                                    .when(self.connecting, |button| button.opacity(0.65))
                                    .child(if self.connecting {
                                        "Connecting…"
                                    } else if is_login {
                                        "Sign In"
                                    } else {
                                        "Create Account & Join"
                                    }),
                            ),
                    ),
            )
    }
}
