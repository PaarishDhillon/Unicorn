# Unicorn Desktop (GPUI)

Native Windows desktop app for Unicorn, built with [GPUI](https://gpui.rs)
(Zed's Rust UI framework). This replaces the Electron shell with a single
native `.exe`; the existing Node server (`../server`) is reused unchanged
at first, and the web app (`../client`, `../electron`) is untouched.

**Status:** feature-complete with the web app (Dec 2026), visually
verified via screenshots along the way. Highlights:

- Chat: grouped messages, local timestamps, date/NEW dividers, markdown-lite
  with **clickable links**, @mention highlighting + autocomplete, edit/delete/
  reply, reactions (+ picker), attachments (picker, drag-drop, lightbox),
  slowmode countdown, typing, pinned messages (hover 📌 + header panel),
  jump-to-message from search/pins with older-history paging, Ctrl+K quick
  switcher, Ctrl+F search, unread + **mention badges** on rail/channels.
- Voice: cpal capture/playback, Opus over WebRTC, mirror of web's
  relay fallback when ICE can't connect cross-NAT (voice + screen, both
  directions). Arena with theater/cards/tiles, multi-watch, per-user
  volumes (persisted), drag-to-move between voice channels, stage
  promote/demote, PTT, device switching, DM calls with ring overlay.
- Streaming: native-resolution H.264 (MediaFoundation) sender + receiver,
  **WASAPI loopback system audio** (direct peers + relay fan-out), GoLive
  source picker (primary display or any window), per-stream measured
  FPS/bitrate/RTT HUD. Relay carries video+audio when ICE fails.
- Settings: tabbed (Profile/Voice/Stream/Network) + 8 free runtime themes
  (Settings → Appearance, persisted), server-provided TURN/STUN via
  `UNICORN_TURN_*`/`UNICORN_STUN_*` env (merged into every peer connection).
- Resilience: WebSocket auto-reconnect with backoff + state resync (incl.
  voice rejoin). Diagnostics: `%APPDATA%\Unicorn\voice.log`,
  `%APPDATA%\Unicorn\screen.log`. Server suites §1–§30 pass.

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
