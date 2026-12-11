# Discord Phoenix — Reverse-Engineering Deep Dive

_Companion to [discord.md](./discord.md) (Desktop 1.0.9273 legacy Electron layout).
Phoenix target: `%LOCALAPPDATA%\Discord\phoenix-2.0.101321` (packaging v2), analysed
2026-12-12. Static only: file inventory, REA PE/desktop inspection, and string mining
of the binaries (Rust panic/log macros embed source paths — that leakage is the
primary evidence source here and is labelled as such). No Phoenix code was executed
by this analysis; the running build at analysis time was still the legacy layout._

---

## 1. What Phoenix is

Phoenix is **not** an Electron update. It is a native rewrite:

- **`Discord.exe` (479.17 MB) is a Rust/GPUI application.** Its strings embed
  **5,623 unique `libdiscord/**/*.rs` source paths** (from `file!()`/panic/tracing
  macros), e.g. `desktop/discord-desktop-voice/src/voice/stream_full.rs`,
  `crates/client/src/ops/media.rs`, `crates/disk/src/hydrate.rs`. Top crates by
  embedded file count: `crates/client` 405, `discord-desktop-voice` 198,
  `discord-desktop-chat` 196, `vendor` (GPUI fork) 183, `discord-desktop-platform`
  175, `discord-desktop-workspace` 157, `crates/http` 130, `leyline`/`mana-gpui`
  (custom UI kit) 283 combined. GPUI here is Discord's fork (`gpui-pre`,
  `mana-gpui`, `nexus-gpui` crate names) — the same framework family as
  `nexus-exe/` in this repo.
- **CEF 156 is embedded for web content** (`ThirdPartyNotices.html`:
  `libcef 156.2.0`, `FFmpeg as in Chromium 156`, Cisco OpenH264; plus WebRTC-stack
  notices — Abseil, Protobuf, RE2, Eigen/ONNX Runtime). Legacy's
  `mainScreenPreload.js`/Electron shell strings are **absent** from Phoenix
  (`DiscordNative`: 0 hits); instead, injected JS shims (readable comments in the
  binary, §4) bridge CEF pages to the Rust host via `window.ipc.postMessage(JSON)`.
- **Media runs out-of-process.** `discord_media.exe` (2.86 MB, only 18 libdiscord
  paths — a thin host with crash-reporter/log) loads `discord_media_core.dll`
  (79.93 MB, **721** embedded paths: `media_engine/components` 408, `engine` 152,
  `rtc` 69, `foundation` 44). The main app talks to it over IPC
  (`crates/ops-voice/src/oop_media.rs`; guard strings `media_process_failed`,
  `version_mismatch`, `audio_layer … oop`). The same media-engine codebase is
  statically linked into `discord_clips.exe` for recording.
- REA agrees with the classification: `inspect-desktop-application` on the
  Phoenix dir returns a **native** candidate (29 entries, no ASAR probe), and
  the JS/Electron workflow has nothing to parse — there is no `app.asar`.
  PE imports (REA `inspect-pe-imports`): `Discord.exe` 42 DLLs / 763 imports
  (`dcomp`, `dwmapi`, `d3d11/12`, `uiautomationcore`, `iphlpapi`, `xinput1_4` —
  a DirectComposition GPUI window, no `node.exe` delay-imports like legacy
  `discord_voice.node` had); `discord_media.exe` 7 DLLs / 160;
  `video-codec-probe.exe` 16 / 167; `discord_clips.exe` 22 / 266
  (`d3d11/12`, `dxgi`, `avrt`, `crypt32`); `DiscordSystemHelper.exe` 14 / 190 +
  28 delay (`hid`, `crypt32` delay-loaded).

### Process map

```
Discord.exe (Rust/GPUI main app: workspace · chat · voice UI · gateway client)
 ├─ libdiscord/crates/gateway ──────────────► wss://gateway.discord.gg (+ /api/v9, remote-auth, router, latency endpoints in-binary)
 ├─ libdiscord/crates/disk ─────────────────► SQLite cache + sealed secrets (local state, §5)
 ├─ CEF webviews (libcef 156) ── window.ipc.postMessage/shim ──► Rust host handlers
 │     └─ video: createDiscordStream(id) → <video> (DirectVideoStream leases, §4)
 ├─ misc/incubator/libdiscord/media_engine ──token-checked pipe IPC──► discord_media.exe
 │     └─ loads discord_media_core.dll: capture · opus · krisp · HW encode · RTC wire (aws-lc)
 ├─ modules/discord_clips-0/discord_clips.exe ──owned child──► clips recording (same media_engine code, ONNX)
 ├─ DiscordHook{,64}.dll + helpers ──shared-memory framebuffer──► in-game overlay (§3.6)
 ├─ DiscordSystemHelper.exe ── \\.\pipe\discord-system-helper- ──► privileged perf access (§3.8)
 └─ video-codec-probe.exe ──► hardware-encoder capability store (§3.2)
```

Legacy→Phoenix in one line: Electron main+preloads+`.node` modules and a remote
React renderer become **GPUI-native UI + Rust `libdiscord` client logic + an
out-of-process Rust media engine**, with CEF retained only as an embedded web
surface bridged by JS shims.

---

## 2. Shared plumbing (how anything integrates)

- **Gateway/REST in Rust.** `crates/gateway/{transport/ws, compression, session,
  commands, send_budget, voice_diag}` + `crates/http` (130 files) + endpoint
  strings `wss://gateway.discord.gg`, `//discord.com/api` `/api/v9`,
  `wss://remote-auth-gateway.discord.gg/?v=2`, `https://router.discordapp.net`,
  `https://latency.discord.media/rtc`. So Phoenix's native UI does **not** depend
  on the webapp for chat/presence — `crates/client/src/ops/*` (media, presence,
  voice, accounts, scheduled-events, shops…) implements ops natively. Wire
  encoding (legacy ETF+zstd vs JSON+zlib) is not determinable from strings alone.
- **IPC discipline.** Cross-process pipes are token-authenticated: clips/media
  transport refuses to create a pipe when the peer token can't be read
  (`pipe: can't read this process's token; no pipe can be created`); hook IPC
  generates BCrypt connect tokens and verifies peer PIDs (`hook_ipc::security`,
  "refusing a client whose pid can't be read"). Named objects live under
  `AppContainerNamedObjects\…` (`DiscordHook_Boot_`, `DiscordOverlay_Framebuffer_Memory_`).
- **GPU sharing.** `media_engine/foundation/gpu-share` does D3D11/D3D12 shared
  handles + shared fences (`OpenSharedHandle/CreateSharedHandle`,
  `SharedFence::open_from`, `fence_wait`, `ID3D11DeviceContext4::Wait…`) so
  captured/decoded frames move between media process, GPUI windows and CEF
  textures without CPU copies.
- **Engine options surface** (string key dump): `audio_send.capture_device`,
  `audio_send.render_device`, `audio_subsystem`, `krisp_model_dir`,
  `krisp_sdk_lib`, `video_deny_codecs`, `video_deny_encoders`,
  `encoder_options`, `video_encoder_experiments`, `fake_screen`,
  `fake_screen_source`, `hook_dir`, `clips_stats_file`, `media_dump_dir`,
  `av_sync_rate_skew_correction`, `open_h264_enable…`, `experimental_soundshare_enabled`.
- **Feature flags** (engine experiment string): `desktop_capture, activity_capture,
  video_background_filter, voice_recording, udp_endpoint_update, native_ping,
  loopback, qos, automatic_vad, attenuation, sidechain_compression, spatial_audio,
  rtc_latency_test, spatial_reflections, aec_dump, broadcast_thumbnail, gpu_vmaf…`

---

## 3. Feature integrations

Confidence tags: **[S]** direct strings/paths in binary · **[I]** inferred linkage.

### 3.1 Voice chat (guild voice + DM calls + stage)

Flow: GPUI voice UI (`discord-desktop-voice`: `call_grid`, `dm_call(+events)`,
`call_popout`, `voice_user_popout`, `stage_ops`, `user_volume`,
`stream_attenuation`, `device_detected`, `ptt_permission`) → ops
(`crates/ops-voice`: `guild_rooms(.rs/_sync)`, `voice_devices`, `device_frecency`,
`connected_devices`; `crates/client/src/ops/voice*`: input, devices, device-watch,
`vad_permission`, messages, commands) → **media engine process** (`oop_media`;
capture/render devices from `audio_send.*` options; Opus dominates the main
binary's strings, 533 hits) → server via `crates/gateway` voice path
(`voice_diag`, `VOICE_SERVER_UPDATE`, state strings
`VOICE_CONNECTING → AWAITING_ENDPOINT → AUTHENTICATING → NO_ROUTE`,
`VOICE_CONNECTED_LAST_SESSION`) with latency-ranked regions
(`ops-voice/rtc_regions.rs`; `/voice/regions` + `/voice/public-keys` routes also
exist in the web client, §3 of discord.md).

Extras with direct evidence: push-to-talk + permission flow (`ptt_permission`,
`input_mode_analytics`, telemetry `ptt_latency`), spatial audio
(`spatial_audio`/`spatial_reflections` flags, `voice_spatial` ops, telemetry
`spatial_native`), stage raise-hand (`stage_raise_hand`), soundboard
(`soundboard_wheel/quick_access/new_sounds/coachmark`, `nitro_premium_sounds`),
pass-the-controller co-op input (`pass_the_controller/{protocol,input_protocol,link}`),
hangouts (`hangout_window` modal/picker/player), voice messages, and
**E2EE voice**: `voice_e2ee_stats`, `voice_security`, `voice_verification`,
telemetry `dave_gap`, UI string `E2EE_CALL_VERIFIED_A11Y` ("End-to-end encryption
verified for all users in call"), crypto in `media_engine/rtc/wire/voice-wire`
(`aws_lc.rs` — AWS-LC). [S for components; DAVE protocol details not observed.]

### 3.2 Go Live streaming (screen/window share)

Flow: GPUI Go-Live modal (`go-live-source(s)`: **Applications / Entire Screen /
Devices**, `GO_LIVE_SYSTEM_AUDIO`, `GO_LIVE_STREAM_MUTED`, preset chips incl.
`GO_LIVE_MODAL_PRESET_GAMING`) → `ops-voice/go_live_start.rs` +
`capture_picker.rs` → media engine → RTC.

- **Encoder selection is probed, not assumed.** Main app contains a hardware
  capability store fed by `video-codec-probe.exe` ("the probe gave no answer",
  `encoder_sw_after_probe_failure`, tiers `GPU/NPU/CPU`): backend enum strings
  enumerate `nvidia_cuda, nvidia_direct3d, nvidia_vulkan, amd_direct3d, amd_vaapi,
  intel_direct3d, intel_vaapi, wmf_{chrome,sw,hw,direct3d}, VP9…`. In
  `discord_media_core.dll` these resolve to concrete crates:
  `amd-media-encoding` (AMF, AV1+H.265, DX11 encoder), `intel-media-encoding`
  (VPL/MediaSDK, `libmfxhw64`), `nvidia-hardware-video` (NVDEC decode),
  `system-video-coding` (DXVA decode, MF encode/decode, `d3d11_readback`),
  `cuda-incubator`, plus `video_deny_codecs/encoders` overrides. Software
  fallback is explicit ("No encoder available, falling back to another codec").
- **Audio:** system/game audio via the engine's audio subsystem
  (`GO_LIVE_SYSTEM_AUDIO` toggle; option `experimental_soundshare_enabled`;
  `audio_send.*` device keys) mixed with mic in the media process.
- **Watching:** GPUI-native tiles (`stream_full`, `stream_viewer`, `stream_zoom`,
  `focused_view`, `call_grid`) and/or CEF `<video>` via the bridge in §4.
  Stream lifecycle strings: `stream_create_received/gateway_stream_server/
  stream_server_update`, `STREAM_FULL_MODAL_BODY` ("max number of viewers"),
  `stream_preview`, `STREAM_WATCH`. **Stream drawing** (draw on a watched
  stream) is first-class: `ops-voice/stream_drawing/{datagram,renderer}.rs`.
- Testability is built in: engine options `fake_screen`, `fake_screen_source`,
  `media_dump_dir` (record encoded dumps), `encoded_dump_dir`.

### 3.3 Camera video

`discord-desktop-voice/src/voice/camera_capture.rs` (modal lifecycle type in
GPUI entity strings), `ops-voice/call_video_mute.rs`, "More Camera Options",
video background filter + hand-over (`video_background_filter` flag,
`video_background_hand_over.rs`), incoming-call modal with Join Video Call.
Camera frames enter the same media engine (video coding components above) and
are distributed as voice video tracks (SSRC-tracked: `audio_ssrc/video_ssrc`).

### 3.4 Audio processing (Krisp, VAD, AEC)

Krisp runs **inside the media engine**: models ship at Phoenix root
(`krisp-bvc-o-pro-v3.kef` 14.4 MB, `krisp-nc-o-med-v7.kef`, `nc-o-lite`,
`nc-o-nb`, `krisp-vad-o-v2.kef`) and are located via `krisp_model_dir` /
`krisp_sdk_lib` engine options; status surface `KrispStatus:
Available / AvailableWithoutBvc / Unavailable`, backend selectable
`native | media_engine`, failure taxonomy (`cpu_overuse`, `vad_cpu_overuse`,
`model_unavailable`, `bvc_model_unavailable`, `unsupported_cpu`…), tunables
(`krisp_suppression_level`, `krisp_vad_agc`, `krisp_vad_activation_threshold_override`,
`test_krisp_cpu_overuse_threshold_us`). UI: `noise-cancellation-popout`
("Noise Suppression"), `krisp-controls`. Automatic VAD is a flag
(`automatic_vad`), with `aec_dump` diagnostics and loopback/QoS experiments (§2).
Legacy equivalent was `discord_krisp.node` (.kef models under the module dir).

### 3.5 Clips (game recording)

Two halves, both evidenced:

- **Recorder process:** `modules/discord_clips-0/discord_clips/discord_clips.exe`
  (17.1 MB + `onnxruntime.dll` 16.5 MB + VC-runtime DLLs *preserved* by the v2
  packaging manifest). It statically contains the media-engine codebase
  (`clips/recorder/src/composition/render.rs` — standalone `D3D11CreateDevice`,
  `clips/protocol/src/ipc/frame_control.rs`, `media_engine/foundation/video-frame`,
  `gpu-share` fences, CUDA context, `mp4-rust` track patching) and is launched
  as an **owned child** ("child process: owned (ends with the app)" in main-app
  perf strings). ONNX Runtime presence indicates ML-based auto-clip/game-event
  detection [I]. Main app strings reference its path as
  `modules\discord_clips\discord_clips.exe` and expose devtools perf controls
  for "the in-process perf recorder inside discord_clips.exe".
- **UI:** `discord-desktop-clips` (44 files): capture-mode selector/roadblock,
  editor (waveform, speaker controls, stage compose), gallery, in-call chip,
  inspector, reminders ("Your first Auto Clips are ready!"), and an unerased
  easter egg (`doggo/{sim,render,sound,waves,pathfinding}`, `konami.rs`).

### 3.6 In-game overlay

- **Host side (GPUI):** `discord-desktop-overlay` (39 files): `overlay.rs`,
  `controller`, `ingame`, `panels/{activity,chrome,media,notes,profile_popout,
  geometry,drag,layer…}`, `nvidia.rs` + `gpu_boost/seam` (GPU-boost integration),
  bug-reporter modal, crash/diagnostics surfaces.
- **Hook side (injected into games):** `DiscordHook.dll`/`DiscordHook64.dll` +
  hook helpers ship at Phoenix root; the hook IPC lives in
  `media_engine/components/hook/requester-hook/crates/hook-ipc` — named-pipe
  transport with BCrypt connect tokens, PID-claim verification, and a
  **shared-memory framebuffer** (`DiscordOverlay_Framebuffer_Memory_`,
  "overlay: framebuffer open") that the GPUI overlay renders into and the hook
  presents. [S] for mechanism; presentation details inferred from names.

### 3.7 Activities & embedded web content (CEF bridge)

CEF pages don't get Electron's `DiscordNative`; they get injected shims
(readable JS embedded in `Discord.exe`, §4): a `window.ipc.postMessage(JSON)`
bridge, pipe-multiplexed shims (`__discordShimOpen/Post/Close`), app-frame
navigation/focus plumbing (`__discordAppFrameNavigate`, `__discordFocusApp`,
focus sentinel), pointer-lock reporting, and an **activity deliver** channel
(`__discordActivityDeliver`). Activities themselves are thus still web content,
but hosted in CEF views managed by the Rust app, with the legacy
`FRAME_VIEW_*` concept re-expressed as shim pipes rather than Electron IPC.

### 3.8 Platform integration around the edges

- **System Helper service:** `DiscordSystemHelper.exe` (preserved by packaging;
  14 DLLs/190 imports) exposed over `\\.\pipe\discord-system-helper-` with
  request types incl. `GetPerformanceMonitorSnapshotRequest` — an installed
  Windows service for privileged performance-counter access [I: perf strings +
  "the System Helper service isn't installed" guards].
- **Legacy module names still exist as updater vocabulary** in the Phoenix
  binary (`discord_erlpackdis…discord_krisp…` module enumeration +
  `background/foreground_bytes_<module>` download metrics) — the distribution
  updater (with `crates/exediff` for binary-diff updates, `app.lock`/
  `app.updating` strings, "child processes: ended for the update") still tracks
  the old module set during migration.
- **Crash handling:** `Discord Helper (Crash Handler).exe`, `crash-outbox`
  crate, `discord_wer.dll` — out-of-process crash capture shared with legacy.

---

## 4. The CEF video bridge (how native streams reach web `<video>`)

Embedded shim JS (paraphrased from readable comments/identifiers in `Discord.exe`):

- `createDiscordStream(id)` exists **only on a CEF page's main frame**; the host
  side (`DirectVideoStream`) leases one stream per engine stream-id, shared by
  every viewer, released with the last viewer.
- Where `window.chrome.webview.getTextureStream` exists, streams arrive as
  **textures** (`textureStreamsFailed` fallback path); otherwise the shim falls
  back to canvas capture (`new MediaStreamTrackGenerator({kind:'video'})` /
  `canvas.captureStream()`) drawing into the page's `<video id="discord-frame-video">`.
- Managed viewers are commanded over the bridge (`__discordVideoViewer(nonce,
  msg, b64)`): *direct* viewers play the stream locally (only while
  `presenting`, `adoptFrameVideoViewer`); *platform* viewers receive frame bytes
  as base64 instead. First-frame watching (`watchFirstFrame`) and turn-taking
  (`turn`, `skip` with reason) manage handoff between GPUI-native presentation
  and CEF presentation.
- Engine-side ports match this split: `add_encoded_video_sink` (encoded packets
  to the RTC/network side) vs `set_video_surface_sink` (decoded/shared surfaces
  to display), plus `activity_accepts_textures` gating whether an activity may
  receive textures directly.

Net: Phoenix has **three video presentation paths** — GPUI-native surfaces
(shared-fence D3D textures), CEF texture streams, and CEF canvas/base64
fallbacks — selected per viewer capability at runtime.

---

## 5. Local state (libdiscord/disk)

Phoenix keeps a real local cache instead of relying on web storage:
`crates/disk/{sqlite,persist,hydrate,account_files,secret_policy,windows_secrets}`
with a `meta` table (`cache_version`) and entity tables named in strings
(`guild_versions, channels, messages, read_states, relationships,
user_guild_settings, guild_emojis/stickers, message_channels, prefs, drafts…`),
account files (`account_prefs.json`, `drafts.json`, settings preloaded/pending
files), and a secrets policy (`sealed_secrets_file`, `secrets.json` noted as
plaintext in dev builds, `windows_secrets.rs`). Hydration is explicit
("account files: settling the store's rows", "moving the store's rows") —
i.e. the native app rehydrates the same domain state the web client keeps in
IndexedDB/localStorage, but in SQLite with sealed-secrets handling. [S]

---

## 6. Legacy Electron → Phoenix comparison

| Axis | Legacy ( § discord.md ) | Phoenix |
|---|---|---|
| Shell | Electron 44; `app.asar` bootstrapper + `core.asar` | Rust/GPUI monolith `Discord.exe` + CEF 156 webviews |
| UI | Remote React webapp in all windows | Native GPUI (chat, voice, workspace…); CEF only for embeds/activities |
| Preload/IPC | `DiscordNative` (~35 ns, 223 channels) | CEF `window.ipc` shim pipes; Rust-internal calls between crates |
| Media | `discord_voice.node` in-process (+ helpers) | OOP media engine: `discord_media.exe` + `discord_media_core.dll`, token-pipe IPC |
| Krisp | `discord_krisp` module + `.kef` in module dir | Engine option `krisp_model_dir`; models at app root; backend `native\|media_engine` |
| Capture/encode | `desktopCapturer` + Chromium `createDiscordStream`, GPU encoder helper | GPUI capture picker → engine; HW encoder probed by `video-codec-probe.exe` (AMF/VPL/NVENC/MF backends, SW fallback) |
| Gateway | Webapp's WS (ETF+zstd desktop) | Rust `crates/gateway` + `crates/http` in the app itself |
| Clips | `discord_clips.node` in-process module | Standalone `discord_clips.exe` owned child (same engine code, ONNX) |
| Overlay | `discord_overlay2` module + hook DLLs | GPUI overlay crate + hook-ipc shared framebuffer, token/PID-secured |
| Local state | Chromium profile (localStorage/IndexedDB/cache) | `libdiscord/disk` SQLite + sealed Windows secrets |
| Updates | Bootstrapper host/module updater → Phoenix switch | v2 packaging (helpers list, preserved DLLs), `exediff`, child-process-aware updater |

## 7. Implications for Unicorn/Nexus

`nexus-exe/` independently chose the same skeleton Phoenix validates:
GPUI 0.3.0 shell + `tokio-tungstenite` WS + `webrtc` crate voice +
`windows-capture` + MediaFoundation H.264 + WASAPI loopback (`nexus-exe/Cargo.toml:9`,
`src/services/voice.rs`, `src/services/screen.rs`). The gaps Phoenix exposes:

1. **Out-of-process media engine** — Phoenix isolates capture/encode/RTC in
   `discord_media.exe` behind token-checked pipes with version-mismatch guards;
   Nexus runs voice/screen in-process. Isolation is the structural difference
   for crash-resistance and encoder iteration.
2. **Encoder capability probing** — `video-codec-probe.exe` + hardware
   capability store + explicit SW fallback vs Nexus's fixed MF H.264 path.
3. **GPU texture sharing** — `gpu-share` shared fences/handles move frames
   media→GPUI→CEF with zero copies; Nexus converts RGBA→NV12 in-process.
4. **Own gateway + disk crates** — Phoenix reimplements gateway/REST ops and a
   SQLite hydration cache in Rust; Nexus piggybacks the TS server's Socket.IO
   contract via a hand-rolled `/ws` frame protocol. Phoenix's model removes the
   web client from native features entirely.
5. **CEF for web content only** — activities/embeds in CEF with a shim bridge
   (`window.ipc`), vs Nexus's pure-GPUI/no-webview stance: Phoenix accepts that
   some surface (third-party activities) must remain web, and pays for a
   texture-stream bridge instead.

## Appendix — evidence & limits

- REA: `inspect-desktop-application` → native candidate (evidence bundle
  `phoenix-desktop-evidence.json`, parent `ev_6c980011…`); `inspect-pe-imports`
  on `Discord.exe` (imphash `c66eb8e9…`), `discord_media.exe` (`b5336109…`),
  `discord_media_core.dll` (`83bbebc4…`, from §discord.md pass),
  `discord_clips.exe` (`6fa59bda…`), `video-codec-probe.exe` (`2d4bf461…`),
  `DiscordSystemHelper.exe` (`55cf2c6d…`). REA's JS workflow does not apply (no ASAR).
- String mining: `Discord.exe` 4,781,980 printable strings ≥5 chars;
  5,623 unique `libdiscord/**.rs` paths (main exe), 721 (media_core.dll),
  18 (media.exe host). Path *presence* proves a crate/file was compiled in;
  call-graph/reachability claims are marked [I].
- Not observed: any runtime behaviour (no execution), gateway wire encoding in
  Phoenix, DAVE/E2EE protocol details, encoder backend selection outcomes,
  CEF version's exact Chromium build beyond notices (`libcef 156.2.0`).
- Phoenix dir ≠ running build: legacy processes were live during analysis;
  Phoenix was staged (distribution switch machinery exists in legacy core,
  §2.1 of discord.md). File timestamps/inventory are as-found 2026-12-12.
