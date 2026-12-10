# Unicorn Desktop (GPUI)

Native Windows desktop app for Unicorn, built with [GPUI](https://gpui.rs)
(Zed's Rust UI framework). This replaces the Electron shell with a single
native `.exe`; the existing Node server (`../server`) is reused unchanged
at first, and the web app (`../client`, `../electron`) is untouched.

**Status:** UI redesign + feature pass landed 2026-12-11 (visually
verified via screenshots): message grouping (consecutive same-author),
local timestamps, unread badges (channels/DMs/server rail), edit/delete/
👍-react on messages with reaction pills, channel topic in header,
members panel with presence (click → profile card modal with
Message/Add Friend), voice occupant counts, redesigned composer
(emoji + send buttons, edit-mode banner), DM label on rail, active-server
indicator. Plus the feature pass: Friends & DMs; server create/join and
channel-create modals; settings; toast notifications; per-user volume
−/+; voice Move and stage Promote/Demote; DM 📞 Call; screen-share
*sender* (capture → NV12 720p → MediaFoundation H.264 → per-watcher
WebRTC; server mirrors stream/stage/move over `/ws`, suite §20). Known
gaps: GPUI screen *receiving*, voice interop audio (parked;
`%APPDATA%\Unicorn\voice.log`), drag-move UI (Move button instead),
avatar upload in settings. Layout heights are budgeted from the viewport
(GPUI flex scroll areas overflow otherwise). Diagnostics:
`%APPDATA%\Unicorn\screen.log`.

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
