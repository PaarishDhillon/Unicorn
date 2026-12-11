# Discord — Reverse-Engineering Architecture Map

_Generated 2026-12-12 with REA (`morluto/rea`, npm `rea-agents@7.1.0`) + targeted
static mining of its extracted artifacts. Targets: Discord Desktop **1.0.9273**
(local install, running) and Discord Web `discord.com/app` (build `692354`).
Static analysis only — see [Method & limits](#method--limits)._

> **Phoenix deep-dive:** [discord-phoenix.md](./discord-phoenix.md) — the staged
> `phoenix-2.0.101321` build is a native Rust/GPUI + CEF rewrite (not Electron),
> with an out-of-process media engine. Feature-by-feature integration traces
> (voice, Go Live, clips, overlay, Krisp, CEF video bridge) live there.

---

## Method & limits

REA was learned from the repo (`README.md`, `docs/getting-started/cli.md`,
`docs/reference/supported-targets.md`,
`docs/guides/javascript/javascript-artifact-reconstruction.md`,
`docs/guides/javascript/javascript-application-workflows.md`,
`docs/desktop-applications.md`) and run via its CLI, which shares the MCP
Evidence contracts. The six workflows used:

| REA command | Target | Result |
|---|---|---|
| `inspect-desktop-application` | `…\Discord\app-1.0.9273` | 1,885 files, Electron candidate on `resources/app.asar` |
| `analyze-javascript-application` | `resources/app.asar` (bootstrapper) | 2 modules, 6 IPC ops, coverage partial (§2.1) |
| `analyze-javascript-application` | `discord_desktop_core/core.asar` | 432 modules, 1,890 findings, semantics truncated (§2.2) |
| `analyze-javascript-application` | exported Web bundle dir (382 chunks) | 5,721 modules, 2,614 findings (§3) |
| `inspect-pe-imports` | `discord_voice.node`, `discord_media_core.dll` | import tables (§2.5) |
| `inspect-analysis-view` | saved Evidence | summary / module pages / IPC fact-groups |

Environment note: REA 7.1.0 requires Node `^24.22.1`; the machine's Node 24.21.0
was refused, so REA ran under a portable Node v24.24.0 in Temp (no system change,
no `rea setup` — no agent config was modified).

**Supplements & blind spots (evidence retained, claims downgraded accordingly).**
REA is static and conservative: (a) `bundle.js` in both ASARs and two large Web
chunks hit its alias-state resource limit (524,288 states) → partial coverage;
(b) the core app loads Electron/features through dynamic requires, so REA
recovered **0** Electron facts there. Where noted, facts below come from
targeted string/context mining of the REA-extracted files (`extract-artifact`,
hash-verified). These are static candidates — REA's own contract says syntax
does not prove runtime execution.

**Boundary.** Only your own installed copy and Discord's *public,
unauthenticated* web assets were read. No session/token storage was accessed,
no authenticated traffic was captured, no Discord code was executed by the
analysis, and no license/challenge mechanism was touched. This follows REA's
`DISCLAIMER.md` (lawful research/interoperability on software you own).
Identifier- and structure-level facts are reported; bulk source is not reproduced.

Evidence identities (full bundles retained outside the repo):
Desktop `ev_8a079482…` · `app.asar` `ev_ae551c9b…` (SHA-256 `4c1a333c…`) ·
`core.asar` `ev_c1016222…` (`76bb7913…`) · Web `ev_f5d9d39b…` (`a103c501…`) ·
PE imports `ev_c348fbdb…` / `ev_e4f8a3f7…`.

---

## 1. Executive map

```
Squirrel stub ──► Bootstrapper (app.asar: splash + updater)
                      │  downloads/installs per-module packages
                      ▼
                 Core app (core.asar: main process)
                   ├─ BrowserWindow ──loadURL──► https://discord.com/app
                   │      preload: mainScreenPreload.js ─► window.DiscordNative (~35 APIs, 223 IPC channels)
                   ├─ Frame views / popouts (WebContentsView, own preloads)
                   └─ Native modules discord_* (voice, krisp, media, overlay, clips, erlpack, zstd, …)
Web: discord.com/app HTML (GLOBAL_ENV) ─► 382 script chunks ─► same renderer app
        ├─ fast-connect: pre-opens gateway WebSocket before React boots
        ├─ libdiscore (Rust→WASM) lazy-loaded core logic
        └─ REST /api/v9 + Gateway WS (JSON/zlib web · ETF/zstd desktop)
```

The single most important structural fact: **Desktop and Web ship the same
renderer.** Desktop is a thin, heavily-instrumented Electron shell around the
remote web app (`loadURL("https://discord.com/app?_=…")`), differentiated by a
large privileged preload bridge and replaceable native modules. Everything
user-facing (chat, guilds, voice UI) lives in the web bundle; everything
hardware/OS-level lives in `core.asar` + `discord_*` modules.

---

## 2. Desktop (Electron 44.9.3)

### 2.1 Distribution & bootstrapper (`app.asar`, 4,268,942 B)

- `package.json`: name `discord`, "Discord Client for Desktop – Bootstrapper",
  `main: bundle.js`, deps `@sentry/electron` 7.20.2, `electron-log`, `request`;
  devDep `electron 44.9.3`. Only 5 relevant files: `bundle.js` (3,883,594 B),
  `splashScreenPreload.js`, `splash/index.html|css|fonts|videos/connecting.webp`,
  `data/quotes_copy.json`.
- The splash preload implements an update-progress state machine
  (`SplashUpdateProgress`: statuses `checking-for-updates`,
  `downloading-updates`, `installing-updates`, `update-failure`, `launching`;
  tasks keyed by `version + package_sha256`, host vs module tasks). REA
  fact-groups (boot ASAR): exactly 6 IPC ops —
  `invoke DISCORD_GET_BUILD_OVERRIDE_STATUS`, `invoke DISCORD_CLEAR_BUILD_OVERRIDE`,
  `on DISCORD_SPLASH_UPDATE_STATE`, `on DISCORD_SPLASH_SCREEN_QUOTE`,
  `send DISCORD_SPLASH_SCREEN_READY`, `send DISCORD_SPLASH_SCREEN_QUIT`.
- Updates are **per-package**: the bootstrapper downloads a *host* package and
  individual *module* packages (`HostDownload/ModuleDownload/HostInstall/
  ModuleInstall` in the splash model). That is why the install tree looks like
  `app-1.0.9273\modules\discord_<name>-1\` — each module is separately
  versioned/swappable.
- A second distribution, **Phoenix** (`phoenix-2.0.101321\`, `discord-packaging.json`
  v2), is staged on this machine: a 479 MB `Discord.exe`, `modules\discord_*-0\`
  naming, a separate `discord_media.exe` "Media Engine" helper process,
  `video-codec-probe.exe`, top-level Krisp `.kef` models. The core app contains
  the migration machinery (`APP_CAN_INSTALL_PHOENIX`, `APP_UPDATE_PHOENIX`,
  `APP_BEGIN/FINISH_DISTRIBUTION_SWITCH`, `phoenixInstaller`,
  `distributionSwitch`, `createDistributionUpdater`). At analysis time the
  *running* processes were `app-1.0.9273\Discord.exe` (verified from process
  paths), i.e. legacy layout active, Phoenix staged.

### 2.2 Core app (`core.asar`, 2,163,654 B) — main process

`package.json`: `discord_desktop_core`, "Core App", `main: bundle.js`;
deps include `@discordapp/desktop-electron-test-rpc-protocol`, `lodash`,
`node-downloader-helper`, `yauzl`, `request`. Files: `bundle.js` (558,023 B),
`mainScreenPreload.js` (1,577,780 B), `frameViewPreload.js` (23,581 B),
`data/riotgames.pem`. REA recovered 432 webpack modules and 1,890 findings but
**zero** Electron facts (dynamic requires defeat its proven-alias rule) — the
facts below are from mining the extracted bundles, cross-checked against REA's
module inventory.

**Main window.** `BrowserWindow` 1280×720, frameless, min 940×500,
`preload: mainScreenPreload.js`, `nodeIntegration: false`,
`contextIsolation: true`, **`sandbox: false`**, `spellcheck: true`,
`enableBlinkFeatures: "EnumerateDevices,AudioOutputDevices"`,
`devTools` only on non-stable channels or an explicit
`DANGEROUS_ENABLE_DEVTOOLS_…` setting. It loads
`URL_TO_LOAD = WEBAPP_ENDPOINT + {/app | /conference-mode}?_=<ts>` where the
endpoint is `https://discord.com` on stable (constant literally named
`MIGRATION_SOURCE_ORIGIN=https://discordapp.com → MIGRATION_DESTINATION_ORIGIN=https://discord.com`
on Web, mirrored here), `https://canary.discord.com` for `development`, else
`https://<channel>.discord.com`. Navigation is origin-locked
(`will-navigate` + `checkUrlOriginMatches(url, WEBAPP_ENDPOINT)` →
`preventDefault`); permission requests (`media`, `notifications`,
`clipboard-sanitized-write`, `pointerLock`, `fullscreen`) are granted only for
the webapp origin (plus a small media-origin allowlist for age-verification
flows); failed loads retry with backoff; a 60 s no-load sample is reported to
Sentry. Menu accelerators are stock (`Ctrl+R` reload, `Ctrl+Shift+F` fullscreen,
devtools gated the same way). Single-instance: `second-instance` focuses the
existing window unless `--multi-instance`/`--squirrel-uninstall`.

**Frame views & popouts.** `setWindowOpenHandler` routes `window.open` either
to a *frame view* (embedded `WebContentsView` running third-party activity/app
pages under `frameViewPreload.js`, `nodeIntegration:false, sandbox:false,
backgroundThrottling:false`, shell-URL-locked navigation, external links denied
to the OS shell) or to origin-checked `/popout…` windows (main preload reused;
the preload keeps a `window.popouts` registry on the opener). `FRAME_VIEW_*`
is the second-largest IPC domain (31 channels: create/load/layout/input/
cursor/message/postMessage/shell-*/debugger-*), plus a `FRAME_DEBUGGER_*`
channel set for driving the embedded views.

**Preload bridge — the desktop contract.** `mainScreenPreload.js` ends with
`contextBridge.exposeInMainWorld("DiscordNative", DiscordNative)` (and a
`global.DiscordNative` fallback for legacy paths). The exposed object has
~35 namespaces — this *is* the capability surface the web renderer programs
against:

`nativeModules, process, os, app, clipboard, ipc, gpuSettings, window,
powerMonitor, ntpClock, spellCheck, crashReporter, desktopCapture,
activityCapture, fileManager, clips, processUtils, powerSaveBlocker,
frameDebugger, frameView, http, accessibility, features, settings,
userDataCache, thumbar, safeStorage, hardware, tracing, riotGames, cs2Gsi,
dotaGsi, rocketLeagueStatsApi, webAuthn, gcEvents, sysimg`

Notable mechanisms: (1) `discord.install("createDiscordStream")` — Chromium's
Discord patch that gives the renderer a custom capture-stream source picker
(the Go Live path, §2.4); (2) `startNativePremap()` — on Windows with
`--enable-native-premap`, `.node` modules are pre-mapped via
`discord_premap.node` + a before-require hook (startup latency); (3) a
`PerformanceObserver` FCP/FP → `DISCORD_APP_FIRST_RENDER_AFTER_READY_PAYLOAD`
handshake so main knows when the *remote* renderer actually painted;
(4) `window.popouts` opener registry for popout windows.

### 2.3 IPC surface (223 channels)

Core + preload define **223** literal `DISCORD_*` channels (217 also present in
the preload). Three styles coexist: async `invoke/handle`, fire-and-forget
`send/on`, and many legacy `*_SYNC` channels (`sendSync` + `event.returnValue`
in main) used for cheap synchronous getters. Domains by count (full list in
Appendix B):

`APP` 33 · `FRAME` 31 · `WINDOW` 25 · `PROCESS` 12 · `FILE` 10 · `CLIPBOARD` 8 ·
`NOTIFICATIONS` 8 · `POWER` 8 · `ACTIVITY` 7 · `SPELLCHECK` 6 · `WEBAUTHN` 5 ·
`SEARCH` 4 · `SETTINGS` 4 · `SYSTEM` (tray) 4 · `NATIVE` 4 · `GPU` 3 · `NTP` 3 ·
`TOGGLE` 3 · `SAFE` (safeStorage) 3 · rest 1–2 each (tray, thumbar, hardware,
powerSaveBlocker, clips (*6 channels under LOAD/MOVE/DELETE/UPDATE/DEBUG*),
overlay redirect, intents/activity presence, crashReporter, tracing…).

### 2.4 Screen capture path (Go Live)

Renderer → `DiscordNative.desktopCapture` /
`DISCORD_DESKTOP_CAPTURER_GET_SOURCES` (sources enumeration via
`desktopCapturer`), or the Chromium-patched `createDiscordStream` for
window/screen capture with audio; activity rich-presence capture is separate
(`ACTIVITY_CAPTURE_*`: stream start/stop/update/pause/image, `…_CAN_CAPTURE_STREAM_SYNC`).
Encoding is *not* in the renderer: legacy layout ships `discord_media.node`
with helper exes `gpu_encoder_helper.exe` / `audio_effects_helper.exe` inside
`discord_voice`; Phoenix moves media into its own process
(`discord_media.exe` + `discord_media_core.dll`, 83.8 MB) with a
`video-codec-probe.exe` for capability probing. Confidence: high for the
channel/preload facts (direct strings), inferred for the exact encoder
division of labour (native binaries were import-fingerprinted, not
decompiled — no Ghidra/IDA provider was configured).

### 2.5 Native modules (`modules/discord_*-1`, legacy layout)

Each module is `<name>.node` (+ JS shim) installed independently by the
bootstrapper. Inventory mined from disk (sizes = module dir totals):

| Module | Size | Shape | Role (evidence) |
|---|---|---|---|
| `discord_voice` | 34.6 MB | 400 JS, `.node`, `mediapipe.dll`, `audio_effects_helper.exe`, `gpu_encoder_helper.exe`, `.tflite`×2 | Voice/media engine; REA PE: 22.17 MB x64, 30 DLLs, 431 imports + 100 delay (`mediapipe`, `WS2_32`, `qwave`, `d3d11`…) |
| `discord_krisp` | 40.4 MB | `.node` + 5 `.kef` models | Krisp noise suppression / VAD models (NC lite/med, BVC, VAD) |
| `discord_clips` | 41.4 MB | `.node`, `onnxruntime.dll`, `discord_clips.exe` | Game clips (auto-clip decider channels in core; `discord-clips://` protocol handler confined to clips dir) |
| `discord_dispatch` | 9.9 MB | `.node` | Game-process event dispatch (name+size; not deep-analyzed) |
| `discord_modules` | 7.9 MB | `.node`, `discord_aegis_*.dll`, `discord_game_sdk_*.dll` | SDK/game presence helpers |
| `discord_hook` | 6.2 MB | `.node`, `DiscordHook{,64}.dll`, hook helpers | In-game overlay injection hooks |
| `discord_overlay2` | 2.8 MB | `.node`, 10 JS, 1 HTML | Overlay UI (new) |
| `discord_desktop_core` | 2.3 MB | `core.asar` + tray/thumbar images | §2.2 |
| `discord_spellcheck` | 3.1 MB | 511 JS (dictionaries), `cld.node` | Hunspell dictionaries, language detection |
| `discord_cloudsync` | 3.6 MB | `.node` | Cloud settings sync |
| `discord_erlpack` | 0.5 MB | `.node` | Erlang-term packing for gateway `etf` encoding (ties to §3 fast-connect) |
| `discord_zstd` | 0.7 MB | `.node` | zstd-stream gateway compression (desktop) |
| `discord_media` | 0.7 MB | `.node` | Legacy media shim → Phoenix `discord_media_core.dll` (83.8 MB; REA PE: 33 DLLs, 476 imports incl. `dxgi/gdi32/user32`) |
| `discord_notifications` | 0.1 MB | 94 JS, no `.node` | Platform notifications (pure JS over OS APIs via core) |
| `discord_rpc` | 0.1 MB | 18 JS, no `.node` | Local Rich-Presence RPC server surface |
| `discord_game_utils`, `discord_desktop_overlay`, `discord_utils` | ≤4.1 MB each | `.node` (+ exes/dlls) | Game utils / legacy overlay / misc native utils |

Bootstrap-manifest modules (`resources/bootstrap/manifest.json` — the set the
bootstrapper guarantees before core starts): `desktop_core, erlpack,
notifications, premap, spellcheck, utils, voice, zstd` (all version `0` =
"present", versions themselves tracked by the host updater).

### 2.6 Process landscape (observed)

Running: 10× `app-1.0.9273\Discord.exe` (main + renderer/GPU/utility children,
standard Electron multi-process). Also present: `updater.node`,
`updater_bootstrap.exe`, `DiscordSystemHelper.exe` (Phoenix),
`Discord Hook Helper` exes, `Sentry-reports` (`sentry-crash.exe`, Crashpad dir
under `%APPDATA%\Discord`). User-data lives in `%APPDATA%\Discord`
(cache, `Local Storage`, `Network`, tray badge `.ico`s `badge-1..11.ico` —
driven by `DISCORD_APP_BADGE_SET`/`APP_SET_BADGE_COUNT`).

---

## 3. Web (`discord.com/app`, build 692354)

### 3.1 Shell & config

`GET /app` returns an 81,877 B HTML shell. Its inline `window.GLOBAL_ENV`
(extracted verbatim) is the web client's entire endpoint/config surface:

```json
{ "API_VERSION": 9, "API_ENDPOINT": "//discord.com/api",
  "GATEWAY_ENDPOINT": "wss://gateway.discord.gg",
  "REMOTE_AUTH_ENDPOINT": "wss://remote-auth-gateway.discord.gg",
  "NETWORKING_ENDPOINT": "//router.discordapp.net",
  "RTC_LATENCY_ENDPOINT": "//latency.discord.media/rtc",
  "CDN_HOST": "cdn.discordapp.com", "MEDIA_PROXY_ENDPOINT": "//media.discordapp.net",
  "IMAGE_PROXY_ENDPOINTS": "//images-ext-1.discordapp.net,//images-ext-2.discordapp.net",
  "PUBLIC_PATH": "/assets/", "RELEASE_CHANNEL": "stable",
  "BUILD_NUMBER": "692354", "VERSION_HASH": "03f444811dd73fe123eaff23410b9d5f79372519",
  "ACTIVITY_APPLICATION_HOST": "discordsays.com", "INVITE_HOST": "discord.gg",
  "MIGRATION_SOURCE_ORIGIN": "https://discordapp.com",
  "MIGRATION_DESTINATION_ORIGIN": "https://discord.com", … }
```

(Secrets-shaped keys like publishable Stripe/Adyen keys are present by design —
public client keys; not reproduced here.) The shell preloads ~382 hashed
chunks under `/assets/` (`web.<hash>.js` = 13.5 MB main app/runtime,
`vnd-emoji` 1.27 MB, `sentry`, `fast-connect`, `libdiscore-wasm-fetch`, …).
This pass downloaded all 382 (18.6 MB); REA recovered **5,721 modules**,
381/382 files parsed (partial: 2 chunks hit the same alias-state limit).

### 3.2 Boot sequence & gateway pre-connect

Two inline scripts run before any chunk: (1) a past-due-payment token scrubber;
(2) **fast-connect**: if a `token` exists in `localStorage` (key name only —
never read here), it immediately opens the gateway WebSocket and buffers
messages for the app to adopt via `window._ws`:

```
wss://gateway.discord.gg/?encoding=<etf|json>&v=9&compress=<zstd-stream|zlib-stream>
etf     iff window.DiscordNative || window.require      (i.e. Desktop)
zstd-stream iff Desktop, else zlib-stream                (Web)
```

Skipped in `FRAME_VIEW_*` windows and on `/overlay` routes (the shell also sets
`window.__OVERLAY__` / `window.__BILLING_STANDALONE__` from the path). The
`fast-connect.<hash>.js` chunk (34 KB) is the evolved version of this shim
(storage wrappers included). Desktop therefore speaks **ETF (erlpack) +
zstd-stream**; Web speaks **JSON + zlib-stream** — same gateway, two wire
formats, selected purely by preload presence.

### 3.3 libdiscore (Rust → WASM)

`libdiscore-wasm-fetch.<hash>.js` (27 KB) lazy-loads a Rust core compiled to
WebAssembly (`libdiscore_wasm_bg.js`): retry-with-backoff loader, unsupported-
browser skip (`window._libdiscoreUnsupportedBrowser`), single-init promise
(`window._libdiscoreInitPromise`), experiment/telemetry flags
(`libdiscore_dispatch_bridge_telemetry`, `libdiscore_kv_dual_read_error`, …) in
the main bundle. Other `.wasm`/`.scm` assets include an Ogg decoder (ogvjs —
soundboard/audio preview). *Inference:* libdiscore owns replicated client
state/dispatch logic formerly in JS (the "dispatch bridge" telemetry naming);
its wire behaviour was not executed in this pass.

### 3.4 REST API surface (v9)

Endpoints are built as `API_ENDPOINT + "/v" + API_VERSION + <path>` from a
large route table in the main chunk. Mining all 382 chunks recovered **506**
parameterized route templates (plus hundreds of plain paths; `/assets` CDN
noise excluded below). Load-bearing families (verbatim templates, `${…}` =
path params):

| Family | Examples |
|---|---|
| Channels/messages | `/channels/${e}/messages`, `/channels/${e}/messages/${t}/reactions/${n}/${r}/${i}`, `/channels/${e}/messages/search`, `/channels/${e}/messages/pins/${t}`, `/channels/${e}/typing`, `/channels/${e}/recipients/${t}` |
| Calls/voice | `/channels/${e}/call`, `/channels/${e}/call/ring`, `/channels/${e}/call/stop-ringing`, `/voice/regions`, `/guilds/${e}/regions`, `/voice/public-keys`, `/voice/${e}/match-public-key` |
| Threads/stage/polls | `/channels/${e}/threads`, `/channels/${e}/threads/archived/${t}`, `/stage-instances`, `/channels/${e}/polls/${t}/answers/${n}` |
| Guilds/users | `/guilds`, `/guilds/${e}/…`, `/users/@me/…`, `/channels/${e}/conversations/${t}/messages` |
| Apps/activities | `/applications/${e}/activities/${t}/instances/${n}/leave`, `/activities/${e}/test-mode`, `/applications/${e}/branches/${t}/builds/live` |
| Webhooks/emoji/stickers | `/channels/${e}/webhooks`, `/emojis/${e}.${t}`, soundboard: `/channels/${e}/send-soundboard-sound` |
| Billing/entitlements | `/entitlements/gift-codes/${e}/redeem`, `/billing/orders/${e}`, `/storefront/…` |
| Safety/reporting | `/channels/${e}/safety-warnings`, `/reporting/…`, `/channels/${e}/messages/${t}/mod-report` |


### 3.5 Gateway & voice/media routing

Dispatch event names are present throughout the bundle (quoted-occurrence
counts in the initial chunks alone: `MESSAGE_CREATE` 25, `READY` 18,
`GUILD_CREATE` 14, `VOICE_STATE_UPDATE` 10, …) — the classic gateway
`{op, t, s, d}` dispatch model, with the handler surface split across the
5,721 recovered modules (full enumeration was *not* attempted; § limits).
Voice is **media-routed, not mesh**: the client ranks RTC regions
(`getMediaEngine().rankRtcRegions(...)`, `RTC_LATENCY_TEST_COMPLETE` dispatch)
against `https://latency.discord.media/rtc?v=<1|2>` (refetch every 360 min,
preferred regions cached) and fetches `/voice/public-keys` (voice encryption
key matching per route name). Krisp is referenced in Web too (84 `Krisp`
strings) via WASM, vs native `.kef` models on Desktop.

---

## 4. Desktop vs Web — same app, different shell

| Axis | Web | Desktop |
|---|---|---|
| Renderer | `discord.com/app` directly | Same URL loaded by Electron (`loadURL`) |
| Code delivery | 382 CDN chunks + `GLOBAL_ENV` | Remote (identical) + local ASAR shell/core |
| Gateway encoding | JSON + zlib-stream | **ETF (erlpack) + zstd-stream** (fast-connect branch) |
| Native APIs | Browser APIs only (+ libdiscore WASM) | `DiscordNative` preload (~35 namespaces, 223 IPC channels) |
| Screen capture | `getDisplayMedia` picker | `createDiscordStream` Chromium patch + `desktopCapturer.getSources` |
| Voice processing | Krisp WASM | Krisp native `.kef` models; media engine helper process (Phoenix) |
| Spellcheck | Browser | Hunspell module + `spellcheck:true`, dictionary IPC |
| Notifications | Web Notification API (origin-gated) | `discord_notifications` module + tray/thumbar integration |
| Updates | Deploy = new chunk hashes | Bootstrapper host/module updater + Phoenix migration |
| Extra processes | — | GPU/utility renderers, hook helpers, media engine, crash handler |

---

## 5. Mapping onto Unicorn/Nexus (`docs/` sibling codebase)

Unicorn today (verified in-repo): npm workspaces `shared → server → client →
electron` (`package.json:6,17`), Express 5 + SQLite server
(`server/src/app.ts:58`), React 19/Vite client, Electron 36 shell, and a
standalone Rust/GPUI native client (`nexus-exe/`).

| Discord layer | Unicorn equivalent | Verdict |
|---|---|---|
| Remote web renderer reused in Desktop shell | Local Vite client; Electron loads `client/dist` or dev URL (`electron/src/main.ts:87,91`) | **Divergent by design** (self-host, no CDN). Simpler ops; you own hosting/routing. |
| Preload bridge: ~35 namespaces / 223 channels | `unicornDesktop`, 6 invoke + 2 push channels (`electron/src/preload.ts:4`, `electron/src/main.ts:135,152,212,222`) | **Thin.** No native spellcheck/notifications/clips/tray/updater bridges in Electron (GPUI covers some). Biggest shell gap. |
| Window prefs: `sandbox:false` explicit, devTools gated, origin-locked nav | `contextIsolation:true, nodeIntegration:false` (`electron/src/main.ts:75-76`), no explicit `sandbox`, external-open deny (`main.ts:80`) | Close singly, but Discord locks *navigation* to the webapp origin and gates permissions per-origin (`electron/src/main.ts:99` allowlists media/clipboard). Worth copying the origin lock. |
| Bootstrapper splash + host/module updater + Phoenix | None; Electron spawns `node server/dist` (`electron/src/main.ts:164`) | **Missing.** Fine for LAN/self-host; needed before shipping installs. |
| REST v9 + Gateway WS (ETF/zstd or JSON/zlib), resume-capable | REST `/api` + typed Socket.IO (`shared/src/types.ts:320,378`) + plain `/ws` `{event,payload,ackId}` for GPUI (`socket.ts:994`) | Simpler, single-server assumptions. No binary encoding, no resume/backfill protocol. |
| Media-routed voice (latency-ranked regions, public-key matching), Krisp native, codec probe | Full-mesh P2P (`client/src/webrtc/peerManager.ts:164`), codec prefs H.264/AV1/VP9 (`peerManager.ts:125`), socket-relay fallback after 2.5 s (`peerManager.ts:64`), GPUI `cpal`+Opus+MediaFoundation (`nexus-exe/src/services/voice.rs`, `screen.rs`) | **Mesh ceiling.** No SFU, no bundled TURN (env pass-through, `server/src/network.ts:11`), no native NS models, no camera (`getUserMedia` audio-only, `audioEngine.ts:144-146`). |
| Channel taxonomy: threads, stage instances, forums, polls, soundboard… | `text|voice|dm` only (`shared/src/types.ts:24`), stage = boolean (`types.ts:35`), pairwise DMs only (`server/src/db.ts:897`) | **Subset.** No threads/polls/bots/webhooks/apps domain types. |
| Session token in `localStorage`; desktop `safeStorage` for secrets | Opaque DB sessions, no expiry (`server/src/db.ts:148`), token in `localStorage` (`client/src/api/client.ts:60`) | Parity risk: add expiry/rotation; use Electron `safeStorage` on desktop. |

**Priority borrow-list (if parity is the goal):**
1. Origin-locked navigation + per-origin permission gating in Electron (cheap, Discord-shaped).
2. Camera track kind alongside `voice|screen` streams (`shared/src/types.ts:187`) — one mesh slot type away.
3. Session expiry/rotation + `safeStorage` bridge namespace (Discord's `SAFE_*` channels are the template).
4. An SFU or bundled TURN + region-latency ranking lite — the mesh+relay ceiling is Unicorn's main scaling limit vs Discord's media routing.
5. Group DMs / thread types in `shared` + DB before any bot/webhook surface.
6. Bootstrapper-style splash + per-module updater only when shipping real installs.

---

## Appendix A — REA commands & artifacts

```
npx -y rea-agents@latest inspect-desktop-application <app-1.0.9273> --detail summary --evidence_output desktop-evidence.json --json
npx -y rea-agents@latest analyze-javascript-application <resources/app.asar> --detail summary --evidence_output asar-evidence.json --json
npx -y rea-agents@latest analyze-javascript-application <core.asar> --detail summary --evidence_output core-evidence.json --json
npx -y rea-agents@latest analyze-javascript-application <web-entry/> --detail summary --evidence_output web-evidence.json --json
npx -y rea-agents@latest inspect-pe-imports <discord_voice.node|discord_media_core.dll> --json
npx -y rea-agents@latest extract-artifact <app.asar|core.asar> --output-root <dir> --json
npx -y rea-agents@latest inspect-analysis-view <req> --json   # modules / javascript-facts / javascript-fact-groups views
```

Target identities: `app.asar` SHA-256 `4c1a333c1e22b89e75691a1bf94a7fa1940573142e4758d232515d3c64964cb5` ·
`core.asar` `76bb7913471c33fb7fc4ee32b72b60b6cfa82968a7b8c1c893f780ae508f159a` ·
`web-entry` dir `a103c501ad143d406a266e9f4e22b791f231a7f983a6fd65947e1671fc2cebfe` ·
`discord_voice.node` imphash `0b344255d7ba5c97055cac39bbb42dfa` ·
`discord_media_core.dll` imphash `83bbebc400ba1fe07539b28e90b12637`.
Web bundle = the 382 `/assets/*.js` referenced by the `discord.com/app` shell
(18,580,894 B), fetched unauthenticated on 2026-12-12.

## Appendix B — Desktop IPC domains (223 channels, core bundle)

`APP 33 · FRAME 31 · WINDOW 25 · PROCESS 12 · FILE 10 · CLIPBOARD 8 ·
NOTIFICATIONS 8 · POWER 8 · ACTIVITY 7 · SPELLCHECK 6 · WEBAUTHN 5 ·
SEARCH 4 · SETTINGS 4 · SYSTEM 4 · USER 4 · NATIVE 4 · GPU 3 · NTP 3 ·
SAFE 3 · TOGGLE 3 · THUMBAR 2 · NOTIFICATION 2 · LOAD 2 · INTENTS 2 ·
HARDWARE 2 · CRASH 2 · UPDATE 2 · ACCESSIBILITY 1 · CHECK 1 · CONSTANTS 1 ·
DEBUG 1 · DELETE 1 · DESKTOP 1 · DISABLE 1 · FEATURES 1 · GET 1 ·
LAUNCHER 1 · MOVE 1 · NAVIGATION 1 · NETWORK 1 · OPEN 1 · OVERLAY 1 ·
QUIT 1 · RENDER 1 · REQUEST 1 · TEST 1 · TRACING 1 · UNHANDLED 1 ·
UPDATED 1 · UPDATER 1 · WEBAPP 1`
(Bootstrapper adds its own 6 splash/build-override channels, §2.1.
`DiscordNative` namespaces: §2.2.)

## Appendix C — Limitations / unknowns

- REA coverage is **partial** on all three JS targets (alias-state limits,
  semantic truncation: app.asar 1,118 semantic unknowns; core.asar 21,538;
  web 84,754). Absence of a fact below is *not* proof of absence in Discord.
- Native `.node`/`.dll` internals were fingerprinted (PE imports), not
  decompiled — no Ghidra/Hopper/IDA provider was configured. Encoder/media
  internals, voice-engine DSP, and Krisp model behaviour remain unknown here.
- Gateway/voice *wire* behaviour (payloads, encryption, SFU protocol) was not
  observed: no authenticated session was driven and no traffic captured.
  Protocol claims rest on endpoint/config strings and route names.
- Web analysis covers the unauthenticated `/app` shell's 382 chunks; lazy
  chunks resolved at runtime beyond that set, service-worker caching, and
  mobile/overlay variants were not enumerated.
- Phoenix layout was inventoried from disk; its runtime role (staged vs
  partially active) is inferred from process paths + distribution-switch
  channels, not from a traced switch event.
- Version skew: Desktop 1.0.9273 (Electron 44.9.3) vs Web build 692354 were
  analysed as found on 2026-12-12; Discord ships both continuously.
