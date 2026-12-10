# Unicorn Desktop (GPUI)

Native Windows desktop app for Unicorn, built with [GPUI](https://gpui.rs)
(Zed's Rust UI framework). This replaces the Electron shell with a single
native `.exe`; the existing Node server (`../server`) is reused unchanged
at first, and the web app (`../client`, `../electron`) is untouched.

**Status:** Phase 4 slice running — Friends & DMs: rail 👥 button opens
the friends view (add by username, incoming/outgoing requests, accepted
friends with presence + Message/Remove/Block, blocked list with Unblock),
a Direct Messages sidebar with threads, and DM chat reusing the server
chat surface. Live refresh via the `friend:updated` WS event. Voice
(Phase 3) is parked: GPUI↔web signaling completes (offer/answer/ICE) but
audio was still silent in testing — diagnostics log at
`%APPDATA%\Unicorn\voice.log`. Next: screen-share spike, call/stage UI,
settings/server modals, notifications. Verified 2026-12-11: `cargo check`,
release build + launched window; server suite §19 covers WS voice.

## Planned layout

```
nexus-exe/
  Cargo.toml            # gpui 0.3.0 + gpui_platform 0.3.0 (pinned), networking/audio crates
  src/
    main.rs             # application() entry point, window setup
    theme.rs            # shared colors/fonts/spacing (single source of truth)
    state/              # entities: Session, Servers, Chat, Friends, Voice, Stream, Calls
    services/           # REST client, Socket.IO client, audio engine, capture
    views/              # one file per screen (connect, chat, voice stage, friends, settings…)
    components/         # avatar, text input, buttons, modals, toasts…
  assets/               # icons (SVG), bundled fonts
  dist/                 # final release .exe copied here after `cargo build --release`
```

## Build & run (once scaffolded)

Prerequisites: stable Rust (MSVC host toolchain), Visual Studio Build Tools
with the **Desktop development with C++** workload (MSVC tools + Windows SDK).
Build from a **Developer PowerShell / Native Tools prompt** so `link.exe`
resolves. Verified on this machine: `rustc 1.100.1`, host
`x86_64-pc-windows-msvc`, Windows SDK `fxc.exe` present.

> Toolchain note: `gpui-macros 0.3.0` uses `trim_prefix_suffix`, which older
> stable compilers (e.g. 1.98.1) reject as unstable — run
> `rustup update stable` first (verified working on 1.100.1).

```powershell
cd nexus-exe
cargo run              # dev build, opens the app window
cargo build --release  # release build
copy target\release\unicorn-desktop.exe dist\
```

The release binary uses `#![windows_subsystem = "windows"]` (no console
window). The app talks to the existing Unicorn server (default
`http://127.0.0.1:3001`, configurable in the connect screen) — start it with
`npm run dev` / `npm start` from the workspace root as usual.
