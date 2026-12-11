# Unicorn

Free, zero-bloat Discord-inspired voice, chat, and **Native Source 60 FPS** P2P streaming application — processed locally on your PC with zero cloud transcoding fees, no Nitro paywalls, and no quests/shop clutter.

## Key Capabilities
- **Native Source & 60 FPS Screen Streaming**: Local GPU capture & WebRTC encoding (`Source (Native)` / 4K / 1440p / 1080p / 720p at 30 / 60 FPS, up to 50 Mbps bitrate, H.264 / AV1 / VP9 codec preference, and stereo system/game loopback audio) with automatic NAT-bypass relay fallback.
- **Live Telemetry HUD**: Real-time WebRTC `getStats()` overlay showing actual FPS, resolution, bitrate (Mbps), ping (RTT ms), packet loss, codec, encoder pipeline (`MediaFoundation` / hardware vs software), and per-frame encode time.
- **Voice Channels & 1-on-1 Direct Calls**: Mic mute, headphone deafen, Push-to-Talk (`Space` or global hotkey), VAD noise gate, echo cancellation/noise suppression toggles, and per-user volume sliders (0%–200%).
- **Discord-Style Servers, Channels & DMs**: Text channels, voice/stream channels with live `LIVE 60` status badges, direct messages, friend requests, markdown + code blocks, quoted replies, emoji reactions, and local file/image/video sharing.
- **Desktop + Browser Access**: Use the Unicorn Electron Desktop App (with native window/screen thumbnail picker + 1-click "Host on This PC"), the native **GPUI desktop app** (`nexus-exe/`, WASAPI loopback system audio, MediaFoundation H.264), or let friends join directly in Chrome/Edge via your LAN or Tailscale IP.
- **Free Themes, Mentions & Pins**: 8 switchable color themes on every client (no Nitro needed), @mentions with autocomplete + notifications + badges, pinned messages, Ctrl+K quick switcher, message search with jump-to-message, and per-channel composer drafts.

## Running Locally

From the project root:

1. Install dependencies:
   ```bash
   npm install
   ```
2. Development mode (starts Node server + Vite client + Electron Desktop App):
   ```bash
   npm run dev
   ```
3. Production build & run:
   ```bash
   npm run build
   npm start
   # And in another terminal for the desktop client:
   npm run start:desktop
   ```
4. Run tests:
   ```bash
   npm test
   ```

## Connecting Friends Across the Internet (Free)
- **Same Wi-Fi / LAN**: Open **Settings → Host & Network** and copy your `LAN` URL (`http://192.168.x.x:3001`).
- **Over the Internet (Easiest & Secure)**: Install [Tailscale](https://tailscale.com/) (free for personal use) on your PCs; Unicorn automatically detects your `100.x.y.z` Tailscale IP in **Settings → Host & Network** so friends can connect from anywhere without router port-forwarding.
- **Port Forwarding / Tunnel**: Forward TCP `3001` on your router (or point a tunnel like Cloudflare Tunnel at `http://localhost:3001`).
- **TURN Relay (optional)**: Calls across symmetric NATs fall back to a built-in relay automatically. For direct relayed media, run a TURN server (e.g. coturn) and set `UNICORN_TURN_URL=turn:host:3478`, `UNICORN_TURN_USERNAME`, `UNICORN_TURN_CREDENTIAL` (and optionally `UNICORN_STUN_URL`) in the server environment — clients pick them up from `/api/server-info` and merge them into every peer connection.
