//! Voice engine: cpal microphone capture + speaker playback, Opus
//! encode/decode, and one `webrtc` PeerConnection per remote participant.
//!
//! A dedicated thread owns a Tokio runtime and all WebRTC/audio state;
//! the UI drives it with `VoiceCommand`s and receives `VoiceEvent`s.
//! Signaling (SDP/ICE) is forwarded to/from the UI, which relays it over
//! the plain-WebSocket transport — this service never touches the network
//! socket itself beyond the peer connections' own UDP sockets.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Append a diagnostic line to %APPDATA%\Unicorn\voice.log (best-effort).
fn voice_log(message: &str) {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let dir = std::path::PathBuf::from(appdata).join("Unicorn");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let log_path = dir.join("voice.log");
    // Rotate: keep diagnostic logs bounded (shares log packet counters).
    let oversized = std::fs::metadata(&log_path)
        .map(|m| m.len() > 2_000_000)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    if oversized {
        opts.write(true).truncate(true);
    }
    if let Ok(mut file) = opts.open(&log_path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(file, "[{secs}] {message}");
    }
}

use futures::StreamExt;
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Producer, Split};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use webrtc::media_stream::MediaStreamTrack;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler,
    RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceConnectionState,
    RTCPeerConnectionIceErrorEvent, RTCPeerConnectionIceEvent, RTCPeerConnectionState,
    RTCSessionDescription,
};
pub use webrtc::peer_connection::RTCIceServer;
use rtc::media::Sample;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters,
    RtpCodecKind,
};

pub enum VoiceCommand {
    Join {
        channel_id: String,
        self_id: String,
        peer_ids: Vec<String>,
    },
    PeerJoined {
        user_id: String,
    },
    PeerLeft {
        user_id: String,
    },
    SyncPeers {
        peer_ids: Vec<String>,
    },
    Signal {
        event: String,
        payload: Value,
    },
    SetMuted(bool),
    SetDeafened(bool),
    SetUserVolume(String, f32),
    /// Replace the ICE server list used for *new* peer connections.
    SetIceServers(Vec<RTCIceServer>),
    /// Noise-gate (speaking detection) RMS threshold, 0.001..=0.5.
    SetVadThreshold(f32),
    /// Push-to-talk gate: while true, the mic is blocked (like mute).
    SetPttBlocked(bool),
    /// Global (whole-desktop) PTT key hook on/off + key name ("v", "Space", "F5"…).
    SetPttGlobalHook { enabled: bool, key: String },
    /// RNNoise denoise on the mic path (see services::audiofx).
    SetDenoiseEnabled(bool),
    /// Prefer Windows *Communications* audio endpoints (system AEC/AGC).
    SetCommsDevices(bool),
    /// AGC (RMS normalisation) on the mic path (see services::audiofx).
    SetAgcEnabled(bool),
    /// Switch audio devices by cpal device name (empty = system default).
    SetDevices {
        input: String,
        output: String,
        input_id: String,
        output_id: String,
    },
    /// Screen-share capture/encode defaults for the next share session.
    SetStreamSettings {
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
        source: bool,
    },
    RelayAudio {
        user_id: String,
        data: Vec<u8>,
        sample_rate: u32,
        channels: u16,
    },
    /// One relayed (relayed-over-socket) encoded screen frame for a watched user.
    RelayScreenFrame {
        user_id: String,
        /// "screen" | "camera"
        kind: String,
        data: Vec<u8>,
    },
    /// One relayed screen-audio chunk (system audio) for a watched user.
    RelayScreenAudio {
        user_id: String,
        data: Vec<u8>,
        codec_opus: bool,
        sample_rate: u32,
        channels: u16,
    },
    DropRelayScreenAudio { user_id: String },
    StartScreenShare {
        source: Option<crate::services::screen::CaptureSource>,
        system_audio: bool,
    },
    /// Encoder preference: "auto" | "hardware" | "software".
    SetEncoderPreference(String),
    /// Start publishing the webcam (720p30 H.264, direct peers v1).
    StartCamera { device: String, mirror: bool },
    StopCamera,
    /// Start local MP4 clip recording of the outgoing screen share.
    StartRecording,
    StopRecording,
    /// Toggle system-audio sharing mid-stream (loopback start/stop).
    SetSystemAudio(bool),
    StopScreenShare,
    ScreenWatcherJoined { user_id: String },
    ScreenWatcherLeft { user_id: String },
    RelayWatcherJoined { user_id: String },
    RelayWatcherLeft { user_id: String },
    ForceScreenKeyframe,
    CloseScreenPeer { user_id: String },
    Leave,
    Close,
}

pub enum VoiceEvent {
    SignalOut {
        event: String,
        payload: Value,
    },
    LocalSpeaking(bool),
    /// Live mic input level 0.0..1.0 (for the settings meter).
    LocalLevel(f32),
    RemoteSpeaking {
        user_id: String,
        speaking: bool,
    },
    ScreenFrame {
        user_id: String,
        /// "screen" | "camera" (own preview uses "screen" + "__self__").
        kind: String,
        image: Arc<gpui::RenderImage>,
        /// Encoded bytes represented by this frame (0 for own preview).
        bytes: u32,
    },
    /// Transport state for a peer ("p2p" | "relay" | "failed"); stream_kind
    /// is "voice" or "screen" (screen peers key by streamer user_id).
    PeerTransport {
        user_id: String,
        stream_kind: String,
        transport: String,
    },
    /// One encoded system-audio frame to forward as relay:screen-audio.
    RelayScreenAudioOut {
        to_user_id: String,
        data: Vec<u8>,
        sample_rate: u32,
        channels: u16,
    },
    /// Round-trip time of the active candidate pair for a screen peer.
    PeerRtt {
        user_id: String,
        rtt_ms: u32,
    },
    /// One encoded access unit to forward as a relay:screen-frame.
    RelayFrameOut {
        to_user_id: String,
        /// "screen" | "camera"
        stream_kind: String,
        kind: String,
        seq: u32,
        width: u32,
        height: u32,
        data: Vec<u8>,
    },
    Error(String),
    Left,
}

type MixerRings = Arc<Mutex<HashMap<String, ringbuf::HeapCons<f32>>>>;
type Volumes = Arc<Mutex<HashMap<String, f32>>>;

struct PcHandler {
    peer_id: String,
    channel_id: String,
    stream_kind: String,
    out: mpsc::UnboundedSender<VoiceEvent>,
    mixer: MixerRings,
    connected: Arc<Mutex<HashSet<String>>>,
    screen_au_tx: Arc<Mutex<Option<std::sync::mpsc::Sender<(String, String, Vec<u8>)>>>>,
    direct_screen_audio: Arc<Mutex<HashSet<String>>>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for PcHandler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        // NOTE: RTCIceCandidate serializes as a struct object, NOT the SDP
        // candidate string — sending it raw meant browsers rejected every
        // GPUI ICE candidate (`new RTCIceCandidate` throws, caught silently
        // by the web client), so ICE could never connect GPUI<->web.
        // `to_json()` yields the proper candidate string.
        let init = match event.candidate.to_json() {
            Ok(init) => init,
            Err(e) => {
                voice_log(&format!("[{}] ice candidate to_json failed: {e}", self.peer_id));
                return;
            }
        };
        voice_log(&format!(
            "[{}] ice candidate out {} {} {} {}",
            self.peer_id,
            init.candidate.split(' ').nth(0).unwrap_or(""),
            init.candidate.split(' ').nth(2).unwrap_or(""),
            init.candidate.split(' ').nth(3).unwrap_or(""),
            init.candidate.split(' ').nth(4).unwrap_or(""),
        ));
        // webrtc-rs emits each gathered candidate once with no m-line
        // association. Voice has one m-line; screen peers have two
        // (video+audio), and Chrome only associates candidates with the
        // m-line named by sdpMid/sdpMLineIndex — tagging every candidate
        // as m-line 0 left the screen peer stuck at ICE Checking.
        // Offer each screen candidate under both m-lines.
        let mids: Vec<(&str, u16)> = if self.stream_kind == "screen" {
            vec![("0", 0), ("1", 1)]
        } else {
            vec![("0", 0)]
        };
        for (mid, midx) in mids {
            let _ = self.out.send(VoiceEvent::SignalOut {
                event: "rtc:ice-candidate".to_string(),
                payload: json!({
                    "toUserId": self.peer_id,
                    "channelId": self.channel_id,
                    "streamKind": self.stream_kind,
                    "candidate": {
                        "candidate": init.candidate.clone(),
                        "sdpMid": mid,
                        "sdpMLineIndex": midx
                    }
                }),
            });
        }
    }

    async fn on_ice_candidate_error(&self, _event: RTCPeerConnectionIceErrorEvent) {
        voice_log(&format!("[{}] ice candidate error", self.peer_id));
    }

    async fn on_ice_connection_state_change(&self, state: RTCIceConnectionState) {
        voice_log(&format!("[{}] ice connection state={state:?}", self.peer_id));
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        voice_log(&format!("[{}] pc connection state={state:?}", self.peer_id));
        let mut set = self.connected.lock().unwrap();
        match state {
            RTCPeerConnectionState::Connected => {
                set.insert(self.peer_id.clone());
                drop(set);
                let _ = self.out.send(VoiceEvent::PeerTransport {
                    user_id: self.peer_id.clone(),
                    stream_kind: self.stream_kind.clone(),
                    transport: "p2p".to_string(),
                });
            }
            RTCPeerConnectionState::Failed
            | RTCPeerConnectionState::Disconnected
            | RTCPeerConnectionState::Closed => {
                set.remove(&self.peer_id);
            }
            _ => {}
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        voice_log(&format!(
            "[{}] on_track kind={:?}",
            self.peer_id,
            track.kind().await
        ));
        if track.kind().await == RtpCodecKind::Video {
            let au_tx = self.screen_au_tx.lock().unwrap().clone();
            let Some(au_tx) = au_tx else {
                voice_log(&format!(
                    "[{}] video track but no screen decoder attached",
                    self.peer_id
                ));
                return;
            };
            let peer_id = self.peer_id.clone();
            let kind = self.stream_kind.clone();
            tokio::spawn(async move {
                use rtc::rtp::packetizer::Depacketizer as _;
                let mut depacketizer = rtc::rtp::codec::h264::H264Packet::default();
                let mut au: Vec<u8> = Vec::new();
                let mut first_packet = true;
                let mut au_count: u64 = 0;
                while let Some(event) = track.poll().await {
                    match event {
                        TrackRemoteEvent::OnRtpPacket(pkt) => {
                            if first_packet {
                                first_packet = false;
                                voice_log(&format!(
                                    "[{kind}:{peer_id}] first video RTP packet {} bytes",
                                    pkt.payload.len()
                                ));
                            }
                            if let Ok(bytes) = depacketizer.depacketize(&pkt.payload) {
                                au.extend_from_slice(&bytes);
                            }
                            if depacketizer.is_partition_tail(pkt.header.marker, &pkt.payload)
                                && !au.is_empty()
                            {
                                au_count += 1;
                                if au_count <= 3 || au_count % 300 == 0 {
                                    voice_log(&format!(
                                        "[{kind}:{peer_id}] access unit #{au_count} {} bytes",
                                        au.len()
                                    ));
                                }
                                if au_tx
                                    .send((peer_id.clone(), kind.clone(), std::mem::take(&mut au)))
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }
                        TrackRemoteEvent::OnEnded => {
                            voice_log(&format!("[{kind}:{peer_id}] video track ended"));
                            break;
                        }
                        _ => {}
                    }
                }
            });
            return;
        }
        if track.kind().await != RtpCodecKind::Audio {
            return;
        }
        let (producer, consumer) = HeapRb::<f32>::new(48_000 * 2).split();
        let mixer_key = if self.stream_kind == "screen" {
            format!("screen-audio:{}", self.peer_id)
        } else {
            self.peer_id.clone()
        };
        let emit_speaking = self.stream_kind != "screen";
        if self.stream_kind == "screen" {
            self.direct_screen_audio
                .lock()
                .unwrap()
                .insert(self.peer_id.clone());
        }
        self.mixer.lock().unwrap().insert(mixer_key, consumer);
        let peer_id = self.peer_id.clone();
        let out = self.out.clone();
        tokio::spawn(async move {
            let mut decoder = match opus::Decoder::new(48_000, opus::Channels::Stereo) {
                Ok(d) => d,
                Err(e) => {
                    voice_log(&format!("[{peer_id}] opus decoder create failed: {e:?}"));
                    return;
                }
            };
            let mut producer = producer;
            let mut pcm = vec![0f32; 1920];
            let mut speaking = false;
            let mut first_packet_logged = false;
            while let Some(event) = track.poll().await {
                match event {
                    TrackRemoteEvent::OnRtpPacket(pkt) => {
                        if !first_packet_logged {
                            first_packet_logged = true;
                            voice_log(&format!(
                                "[{peer_id}] first RTP packet payload={} bytes",
                                pkt.payload.len()
                            ));
                        }
                        if let Ok(n) = decoder.decode_float(&pkt.payload, &mut pcm, false) {
                            // decode_float returns samples PER CHANNEL; buffer is
                            // stereo-interleaved, so frames == n (capped at 960).
                            let frames = n.min(960);
                            let mut mono = [0f32; 960];
                            let mut energy = 0f32;
                            for i in 0..frames.min(960) {
                                let s = (pcm[i * 2] + pcm[i * 2 + 1]) * 0.5;
                                mono[i] = s;
                                energy += s * s;
                            }
                            let rms = (energy / frames.max(1) as f32).sqrt();
                            let now_speaking = rms > 0.02;
                            if now_speaking != speaking {
                                speaking = now_speaking;
                                if emit_speaking {
                                    let _ = out.send(VoiceEvent::RemoteSpeaking {
                                        user_id: peer_id.clone(),
                                        speaking,
                                    });
                                }
                            }
                            producer.push_slice(&mono[..frames.min(960)]);
                        }
                    }
                    TrackRemoteEvent::OnEnded => {
                        voice_log(&format!("[{peer_id}] remote track ended"));
                        break;
                    }
                    _ => {}
                }
            }
        });
    }
}

#[derive(Clone)]
struct TrackWriter {
    track: TrackLocalStaticSample,
    ssrc: u32,
    payload_type: Arc<Mutex<Option<u8>>>,
}

struct PeerConn {
    pc: Arc<dyn PeerConnection>,
    payload_type: Arc<Mutex<Option<u8>>>,
    pending_ice: Vec<RTCIceCandidateInit>,
    remote_description_set: bool,
    alive: Arc<AtomicBool>,
}

fn parse_codec_payload_type(sdp: &str, codec_prefix: &str) -> Option<u8> {
    for line in sdp.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("a=rtpmap:") {
            let mut parts = rest.splitn(2, ' ');
            if let (Some(pt), Some(desc)) = (parts.next(), parts.next()) {
                if desc.to_lowercase().starts_with(&codec_prefix.to_lowercase()) {
                    return pt.parse::<u8>().ok();
                }
            }
        }
    }
    None
}

fn parse_opus_payload_type(sdp: &str) -> Option<u8> {
    parse_codec_payload_type(sdp, "opus")
}

fn register_h264(
    engine: &mut MediaEngine,
    payload_type: u8,
    profile_level_id: &str,
) -> Result<(), String> {
    engine
        .register_codec(
            RTCRtpCodecParameters {
                rtp_codec: RTCRtpCodec {
                    mime_type: "video/H264".to_string(),
                    clock_rate: 90000,
                    channels: 0,
                    sdp_fmtp_line: format!(
                        "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id={profile_level_id}"
                    ),
                    rtcp_feedback: vec![],
                },
                payload_type,
            },
            RtpCodecKind::Video,
        )
        .map_err(|e| e.to_string())?;
    engine
        .register_codec(
            RTCRtpCodecParameters {
                rtp_codec: RTCRtpCodec {
                    mime_type: "video/rtx".to_string(),
                    clock_rate: 90000,
                    channels: 0,
                    sdp_fmtp_line: format!("apt={payload_type}"),
                    rtcp_feedback: vec![],
                },
                payload_type: payload_type + 1,
            },
            RtpCodecKind::Video,
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn register_screen_opus(engine: &mut MediaEngine) -> Result<(), String> {
    engine
        .register_codec(
            RTCRtpCodecParameters {
                rtp_codec: RTCRtpCodec {
                    mime_type: "audio/opus".to_string(),
                    clock_rate: 48000,
                    channels: 2,
                    sdp_fmtp_line: "minptime=10;useinbandfec=1".to_string(),
                    rtcp_feedback: vec![],
                },
                payload_type: 111,
            },
            RtpCodecKind::Audio,
        )
        .map_err(|e| e.to_string())
}

/// Media engine for our screen-sending peer: ONLY the exact H.264 variant
/// our MediaFoundation encoder emits, plus Opus for system audio.
/// The encoder is requested at High Profile level 5.2 (`640034`, verified
/// in SPS) — the variant Chrome itself prefers and answers at full level.
/// Main/Baseline offers were answered by Chrome at level 3.1, after which
/// its decoder dropped the higher-level bitstream (black video).
/// Registering all default codecs also risked VP8/VP9 negotiation.
fn screen_send_media_engine() -> Result<MediaEngine, String> {
    let mut engine = MediaEngine::default();
    register_h264(&mut engine, 102, "640034")?;
    register_screen_opus(&mut engine)?;
    Ok(engine)
}

/// Media engine for receiving a peer's screen: accept the H.264 profiles
/// browsers commonly send (High/Main/Constrained Baseline), but no
/// VP8/VP9/AV1 — our depacketizer + MediaFoundation decoder are H.264-only.
fn screen_recv_media_engine() -> Result<MediaEngine, String> {
    let mut engine = MediaEngine::default();
    register_h264(&mut engine, 102, "640034")?;
    register_h264(&mut engine, 104, "4d4033")?;
    register_h264(&mut engine, 106, "42e01f")?;
    register_screen_opus(&mut engine)?;
    Ok(engine)
}

/// Voice-peer media engine: mono Opus only (mic is mono; halves uplink
/// vs the old duplicated-stereo encode). Receivers (web Chrome, GPUI
/// stereo decoder) decode mono Opus natively.
fn voice_media_engine() -> Result<MediaEngine, String> {
    let mut engine = MediaEngine::default();
    engine
        .register_codec(
            RTCRtpCodecParameters {
                rtp_codec: RTCRtpCodec {
                    mime_type: "audio/opus".to_string(),
                    clock_rate: 48000,
                    channels: 1,
                    sdp_fmtp_line: "minptime=10;useinbandfec=1;sprop-stereo=0".to_string(),
                    rtcp_feedback: vec![],
                },
                payload_type: 111,
            },
            RtpCodecKind::Audio,
        )
        .map_err(|e| e.to_string())?;
    Ok(engine)
}

fn make_audio_track(ssrc: u32) -> Result<TrackLocalStaticSample, String> {
    let codec = RTCRtpCodec {
        mime_type: "audio/opus".to_string(),
        clock_rate: 48000,
        channels: 1,
        sdp_fmtp_line: "minptime=10;useinbandfec=1;sprop-stereo=0".to_string(),
        rtcp_feedback: vec![],
    };
    let track = MediaStreamTrack::new(
        "unicorn-voice".to_string(),
        "voice".to_string(),
        "Microphone".to_string(),
        RtpCodecKind::Audio,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec,
            ..Default::default()
        }],
    );
    TrackLocalStaticSample::new(Instant::now(), track).map_err(|e| e.to_string())
}

fn make_video_track(ssrc: u32) -> Result<TrackLocalStaticSample, String> {
    let codec = RTCRtpCodec {
        mime_type: "video/H264".to_string(),
        clock_rate: 90000,
        channels: 0,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=640034"
            .to_string(),
        rtcp_feedback: vec![],
    };
    let track = MediaStreamTrack::new(
        "unicorn-screen".to_string(),
        "screen".to_string(),
        "Screen".to_string(),
        RtpCodecKind::Video,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec,
            ..Default::default()
        }],
    );
    TrackLocalStaticSample::new(Instant::now(), track).map_err(|e| e.to_string())
}

fn make_system_audio_track(ssrc: u32) -> Result<TrackLocalStaticSample, String> {
    let codec = RTCRtpCodec {
        mime_type: "audio/opus".to_string(),
        clock_rate: 48000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_string(),
        rtcp_feedback: vec![],
    };
    let track = MediaStreamTrack::new(
        "unicorn-screen-audio".to_string(),
        "screen-audio".to_string(),
        "System Audio".to_string(),
        RtpCodecKind::Audio,
        vec![RTCRtpEncodingParameters {
            rtp_coding_parameters: RTCRtpCodingParameters {
                ssrc: Some(ssrc),
                ..Default::default()
            },
            codec,
            ..Default::default()
        }],
    );
    TrackLocalStaticSample::new(Instant::now(), track).map_err(|e| e.to_string())
}

struct VoiceService {
    peers: HashMap<String, PeerConn>,
    channel_id: String,
    self_id: String,
    ssrc_counter: u32,
    muted: Arc<AtomicBool>,
    deafened: Arc<AtomicBool>,
    mixer: MixerRings,
    volumes: Volumes,
    out: mpsc::UnboundedSender<VoiceEvent>,
    pump_handle: Option<tokio::task::AbortHandle>,
    input_stream: Option<Box<dyn cpal::traits::StreamTrait>>,
    output_stream: Option<Box<dyn cpal::traits::StreamTrait>>,
    local_track: Option<TrackLocalStaticSample>,
    writers: Arc<Mutex<HashMap<String, TrackWriter>>>,
    /// ICE candidates that arrived before their peer connection existed.
    pending_ice_unknown: HashMap<String, Vec<RTCIceCandidateInit>>,
    screen_writers: Arc<Mutex<HashMap<String, TrackWriter>>>,
    screen_audio_writers: Arc<Mutex<HashMap<String, TrackWriter>>>,
    sysaudio_stop: Arc<AtomicBool>,
    sysaudio_handle: Option<tokio::task::AbortHandle>,
    /// Voice peers whose ICE/DTLS connection is up (relay skipped for them).
    connected_peers: Arc<Mutex<HashSet<String>>>,
    relay_decoders: HashMap<String, (opus::Decoder, u32, u16)>,
    relay_producers: HashMap<String, ringbuf::HeapProd<f32>>,
    relay_speaking: HashMap<String, bool>,
    relay_logged: HashSet<String>,
    relay_screen_announced: HashSet<String>,
    relay_screen_decoders: HashMap<String, (opus::Decoder, u32, u16)>,
    relay_screen_producers: HashMap<String, ringbuf::HeapProd<f32>>,
    relay_screen_audio_logged: HashSet<String>,
    /// Users whose direct (RTP) screen-audio track is feeding the mixer;
    /// relay screen-audio for them is suppressed to avoid double playback.
    direct_screen_audio: Arc<Mutex<HashSet<String>>>,
    relay_watchers: Arc<Mutex<HashSet<String>>>,
    screen_stop: Arc<AtomicBool>,
    screen_force_keyframe: Arc<AtomicBool>,
    screen_pump_handle: Option<tokio::task::AbortHandle>,
    screen_sharing: bool,
    screen_recv_tx: Arc<Mutex<Option<std::sync::mpsc::Sender<(String, String, Vec<u8>)>>>>,
    screen_recv_stop: Arc<AtomicBool>,
    screen_recv_handle: Option<tokio::task::AbortHandle>,
    watched_users: HashSet<String>,
    ice_servers: Vec<RTCIceServer>,
    vad_threshold: Arc<AtomicU32>,
    ptt_blocked: Arc<AtomicBool>,
    denoise_enabled: Arc<AtomicBool>,
    agc_enabled: Arc<AtomicBool>,
    comms_devices: Arc<AtomicBool>,
    ptt_hook_enabled: Arc<AtomicBool>,
    ptt_hook_vk: Arc<AtomicU32>,
    ptt_hook_thread: Option<(std::thread::JoinHandle<()>, u32)>,
    input_device: String,
    input_device_id: String,
    output_device_id: String,
    output_device: String,
    stream_width: u32,
    stream_height: u32,
    stream_fps: u32,
    stream_bitrate_kbps: u32,
    stream_source: bool,
    // Live mid-stream params (version bumps trigger encoder recreate).
    stream_live_fps: Arc<AtomicU32>,
    stream_live_bitrate: Arc<AtomicU32>,
    stream_live_w: Arc<AtomicU32>,
    stream_live_h: Arc<AtomicU32>,
    stream_live_source: Arc<AtomicBool>,
    stream_params_version: Arc<AtomicU32>,
    system_audio_on: Arc<AtomicBool>,
    share_source: Option<crate::services::screen::CaptureSource>,
    encoder_preference: Arc<Mutex<String>>,
    camera_sharing: bool,
    camera_stop: Arc<AtomicBool>,
    recorder_tx: Arc<Mutex<Option<std::sync::mpsc::Sender<crate::services::recorder::RecorderCmd>>>>,
    media_client: Option<crate::services::media_client::MediaClient>,
    camera_writers: Arc<Mutex<HashMap<String, TrackWriter>>>,
}

/// Public STUN servers used when the user hasn't configured ICE settings.
pub fn default_ice_servers() -> Vec<RTCIceServer> {
    vec![RTCIceServer {
        urls: vec![
            "stun:stun.l.google.com:19302".to_string(),
            "stun:stun1.l.google.com:19302".to_string(),
            "stun:stun.cloudflare.com:3478".to_string(),
        ],
        ..Default::default()
    }]
}

/// Build the ICE server list from user settings (mirrors web iceSettings).
pub fn build_ice_servers(
    use_public_stun: bool,
    turn_url: &str,
    turn_username: &str,
    turn_credential: &str,
    custom_stun_csv: &str,
) -> Vec<RTCIceServer> {
    let mut servers = Vec::new();
    if use_public_stun {
        servers.push(RTCIceServer {
            urls: vec![
                "stun:stun.l.google.com:19302".to_string(),
                "stun:stun1.l.google.com:19302".to_string(),
                "stun:stun.cloudflare.com:3478".to_string(),
            ],
            ..Default::default()
        });
    }
    let custom: Vec<String> = custom_stun_csv
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !custom.is_empty() {
        servers.push(RTCIceServer {
            urls: custom,
            ..Default::default()
        });
    }
    let turn_url = turn_url.trim();
    if !turn_url.is_empty() {
        servers.push(RTCIceServer {
            urls: vec![turn_url.to_string()],
            username: turn_username.trim().to_string(),
            credential: turn_credential.to_string(),
            ..Default::default()
        });
    }
    if servers.is_empty() {
        servers = default_ice_servers();
    }
    servers
}

/// Enumerate audio device names (input, output) via cpal. cpal 0.18 has
/// no `name()`; a device's Display string is its name (also used for
/// matching a stored selection in `start_audio`).
/// Best-effort cpal device id for a display name (empty if not found).
/// Device names can change when drivers update; ids are stabler.
pub fn device_id_for_name(name: &str, input: bool) -> String {
    use cpal::traits::{DeviceTrait, HostTrait};
    if name.is_empty() {
        return String::new();
    }
    let host = cpal::default_host();
    let found = if input {
        host.input_devices()
            .ok()
            .and_then(|mut ds| ds.find(|d| d.to_string() == name))
    } else {
        host.output_devices()
            .ok()
            .and_then(|mut ds| ds.find(|d| d.to_string() == name))
    };
    found
        .and_then(|d| d.id().ok())
        .map(|id| id.id().to_string())
        .unwrap_or_default()
}

/// Friendly names of the Windows *Communications* default endpoints
/// (capture, render). With comms mode on, device picking prefers these
/// so Windows applies its communications-mode AEC/AGC at the endpoint.
/// Returns (None, None) on any failure (caller falls back gracefully).
pub fn comms_device_names() -> (Option<String>, Option<String>) {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::{IMMDeviceEnumerator, eCapture, eCommunications, eRender};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoInitializeEx, COINIT_MULTITHREADED, STGM_READ};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let clsid = windows::core::GUID {
            data1: 0xBCDE0395,
            data2: 0xE52F,
            data3: 0x467C,
            data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
        };
        let enumerator: IMMDeviceEnumerator = match CoCreateInstance(&clsid, None, CLSCTX_ALL) {
            Ok(e) => e,
            Err(_) => return (None, None),
        };
        let friendly = |kind| -> Option<String> {
            let dev = enumerator.GetDefaultAudioEndpoint(kind, eCommunications).ok()?;
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let val = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            let pwstr = val.Anonymous.Anonymous.Anonymous.pwszVal;
            if pwstr.is_null() {
                None
            } else {
                match pwstr.to_string() {
                    Ok(s) if !s.is_empty() => Some(s),
                    _ => None,
                }
            }
        };
        (friendly(eCapture), friendly(eRender))
    }
}

pub fn list_audio_devices() -> (Vec<String>, Vec<String>) {
    use cpal::traits::HostTrait;
    let host = cpal::default_host();
    let inputs = host
        .input_devices()
        .map(|devices| devices.map(|d| d.to_string()).collect())
        .unwrap_or_default();
    let outputs = host
        .output_devices()
        .map(|devices| devices.map(|d| d.to_string()).collect())
        .unwrap_or_default();
    (inputs, outputs)
}

/// Polite-peer rule mirrored from the web client (`ensureVoicePeer` in
/// peerManager.ts): the participant with the lexicographically higher user
/// ID sends the offer; the lower ID waits and answers. GPUI previously
/// always offered on join but never offered to later joiners, so when the
/// web peer also waited (its ID lower), nobody offered and voice stayed
/// silent in both directions.
fn should_offer(self_id: &str, peer_id: &str) -> bool {
    self_id > peer_id
}

impl VoiceService {
    fn new(out: mpsc::UnboundedSender<VoiceEvent>) -> Self {
        Self {
            peers: HashMap::new(),
            channel_id: String::new(),
            self_id: String::new(),
            ssrc_counter: 0,
            muted: Arc::new(AtomicBool::new(false)),
            deafened: Arc::new(AtomicBool::new(false)),
            mixer: Arc::new(Mutex::new(HashMap::new())),
            volumes: Arc::new(Mutex::new(HashMap::new())),
            out,
            pump_handle: None,
            input_stream: None,
            output_stream: None,
            local_track: None,
            writers: Arc::new(Mutex::new(HashMap::new())),
            pending_ice_unknown: HashMap::new(),
            screen_writers: Arc::new(Mutex::new(HashMap::new())),
            screen_audio_writers: Arc::new(Mutex::new(HashMap::new())),
            sysaudio_stop: Arc::new(AtomicBool::new(false)),
            sysaudio_handle: None,
            connected_peers: Arc::new(Mutex::new(HashSet::new())),
            relay_decoders: HashMap::new(),
            relay_producers: HashMap::new(),
            relay_speaking: HashMap::new(),
            relay_logged: HashSet::new(),
            relay_screen_announced: HashSet::new(),
            relay_screen_decoders: HashMap::new(),
            relay_screen_producers: HashMap::new(),
            relay_screen_audio_logged: HashSet::new(),
            direct_screen_audio: Arc::new(Mutex::new(HashSet::new())),
            relay_watchers: Arc::new(Mutex::new(HashSet::new())),
            screen_stop: Arc::new(AtomicBool::new(false)),
            screen_force_keyframe: Arc::new(AtomicBool::new(false)),
            screen_pump_handle: None,
            screen_sharing: false,
            screen_recv_tx: Arc::new(Mutex::new(None)),
            screen_recv_stop: Arc::new(AtomicBool::new(false)),
            screen_recv_handle: None,
            watched_users: HashSet::new(),
            ice_servers: default_ice_servers(),
            vad_threshold: Arc::new(AtomicU32::new(0.02f32.to_bits())),
            denoise_enabled: Arc::new(AtomicBool::new(true)),
            agc_enabled: Arc::new(AtomicBool::new(true)),
            comms_devices: Arc::new(AtomicBool::new(false)),
            ptt_hook_enabled: Arc::new(AtomicBool::new(false)),
            ptt_hook_vk: Arc::new(AtomicU32::new(0)),
            ptt_hook_thread: None,
            ptt_blocked: Arc::new(AtomicBool::new(false)),
            input_device: String::new(),
            input_device_id: String::new(),
            output_device_id: String::new(),
            output_device: String::new(),
            stream_width: 1280,
            stream_height: 720,
            stream_fps: 30,
            stream_bitrate_kbps: 2500,
            stream_source: false,
            stream_live_fps: Arc::new(AtomicU32::new(30)),
            stream_live_bitrate: Arc::new(AtomicU32::new(2500)),
            stream_live_w: Arc::new(AtomicU32::new(1280)),
            stream_live_h: Arc::new(AtomicU32::new(720)),
            stream_live_source: Arc::new(AtomicBool::new(false)),
            stream_params_version: Arc::new(AtomicU32::new(0)),
            system_audio_on: Arc::new(AtomicBool::new(true)),
            share_source: None,
            encoder_preference: Arc::new(Mutex::new("auto".to_string())),
            camera_sharing: false,
            camera_stop: Arc::new(AtomicBool::new(false)),
            recorder_tx: Arc::new(Mutex::new(None)),
            media_client: None,
            camera_writers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn next_ssrc(&mut self) -> u32 {
        self.ssrc_counter += 1;
        42_000_000 + self.ssrc_counter * 7919
    }

    async fn create_peer(&mut self, peer_id: &str, offer: bool) -> Result<(), String> {
        if self.peers.contains_key(peer_id) {
            return Ok(());
        }
        voice_log(&format!(
            "[{peer_id}] create_peer offer={offer} self={}",
            self.self_id
        ));
        let handler = Arc::new(PcHandler {
            peer_id: peer_id.to_string(),
            channel_id: self.channel_id.clone(),
            stream_kind: "voice".to_string(),
            out: self.out.clone(),
            mixer: self.mixer.clone(),
            connected: self.connected_peers.clone(),
            screen_au_tx: self.screen_recv_tx.clone(),
            direct_screen_audio: self.direct_screen_audio.clone(),
        });
        let media_engine = voice_media_engine()?;
        let config = RTCConfigurationBuilder::default()
            .with_ice_servers(self.ice_servers.clone())
            .build();
        let pc = PeerConnectionBuilder::new()
            .with_configuration(config)
            .with_media_engine(media_engine)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        let ssrc = self.next_ssrc();
        let track = make_audio_track(ssrc)?;
        pc.add_track(Arc::new(track.clone()))
            .await
            .map_err(|e| e.to_string())?;

        let payload_type = Arc::new(Mutex::new(None));
        self.writers.lock().unwrap().insert(
            peer_id.to_string(),
            TrackWriter {
                track: track.clone(),
                ssrc,
                payload_type: payload_type.clone(),
            },
        );
        let stashed_ice = self
            .pending_ice_unknown
            .remove(peer_id)
            .unwrap_or_default();
        if !stashed_ice.is_empty() {
            voice_log(&format!(
                "[{peer_id}] create_peer drained {} stashed ICE candidates",
                stashed_ice.len()
            ));
        }
        self.peers.insert(
            peer_id.to_string(),
            PeerConn {
                pc: pc.clone(),
                payload_type,
                pending_ice: stashed_ice,
                remote_description_set: false,
                alive: Arc::new(AtomicBool::new(true)),
            },
        );

        if offer {
            self.send_offer(peer_id).await?;
        }
        Ok(())
    }

    async fn send_offer(&mut self, peer_id: &str) -> Result<(), String> {
        let (pc, sdp_str) = {
            let peer = self.peers.get(peer_id).ok_or("unknown peer")?;
            let offer = peer.pc.create_offer(None).await.map_err(|e| e.to_string())?;
            let sdp = offer.sdp.clone();
            peer.pc
                .set_local_description(offer)
                .await
                .map_err(|e| e.to_string())?;
            (peer.pc.clone(), sdp)
        };
        let _ = pc;
        if let Some(pt) = parse_opus_payload_type(&sdp_str) {
            if let Some(peer) = self.peers.get(peer_id) {
                *peer.payload_type.lock().unwrap() = Some(pt);
            }
        }
        voice_log(&format!(
            "[{peer_id}] offer sent len={}",
            sdp_str.len()
        ));
        let _ = self.out.send(VoiceEvent::SignalOut {
            event: "rtc:offer".to_string(),
            payload: json!({
                "toUserId": peer_id,
                "channelId": self.channel_id,
                "streamKind": "voice",
                "sdp": { "type": "offer", "sdp": sdp_str }
            }),
        });
        Ok(())
    }

    async fn handle_signal(&mut self, event: &str, payload: Value) {
        let peer_id = payload
            .get("fromUserId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if peer_id.is_empty() || peer_id == self.self_id {
            voice_log(&format!(
                "[signal] {event} dropped from={peer_id:?} self={}",
                self.self_id
            ));
            return;
        }
        voice_log(&format!("[{peer_id}] signal in {event}"));
        let stream_kind = payload
            .get("streamKind")
            .and_then(|v| v.as_str())
            .unwrap_or("voice")
            .to_string();
        let is_screen = matches!(stream_kind.as_str(), "screen" | "camera");
        let key = if is_screen {
            // Directional share peers (mirrors web slot keys): our send
            // peer is {kind}-out:, the peer streaming to us is {kind}-in:.
            // Offers land on the recv peer; answers belong to our send peer;
            // ICE candidates have no direction on the wire (see arm below).
            match event {
                "rtc:answer" => format!("{stream_kind}-out:{peer_id}"),
                "rtc:ice-candidate" => {
                    let recv_key = format!("{stream_kind}-in:{peer_id}");
                    if self.peers.contains_key(&recv_key)
                        || !self.peers.contains_key(&format!("{stream_kind}-out:{peer_id}"))
                    {
                        recv_key
                    } else {
                        format!("{stream_kind}-out:{peer_id}")
                    }
                }
                _ => format!("{stream_kind}-in:{peer_id}"),
            }
        } else {
            peer_id.clone()
        };
        match event {
            "rtc:offer" => {
                let sdp = payload
                    .get("sdp")
                    .and_then(|v| v.get("sdp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if is_screen {
                    match self.create_recv_peer(&stream_kind, &peer_id, &sdp).await {
                        Ok(answer_sdp) => {
                            let _ = self.out.send(VoiceEvent::SignalOut {
                                event: "rtc:answer".to_string(),
                                payload: json!({
                                    "toUserId": peer_id,
                                    "channelId": self.channel_id,
                                    "streamKind": stream_kind.clone(),
                                    "sdp": { "type": "answer", "sdp": answer_sdp }
                                }),
                            });
                        }
                        Err(e) => {
                            voice_log(&format!(
                                "[{stream_kind}:{peer_id}] create recv peer failed: {e}"
                            ));
                        }
                    }
                    return;
                }
                let sdp = payload
                    .get("sdp")
                    .and_then(|v| v.get("sdp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Err(e) = self.create_peer(&peer_id, false).await {
                    voice_log(&format!("[{peer_id}] create_peer for offer failed: {e}"));
                    return;
                }
                let desc = match RTCSessionDescription::offer(sdp) {
                    Ok(d) => d,
                    Err(e) => {
                        voice_log(&format!("[{peer_id}] parse offer sdp failed: {e}"));
                        return;
                    }
                };
                if let Some(pt) = parse_opus_payload_type(&desc.sdp) {
                    if let Some(peer) = self.peers.get(&peer_id) {
                        *peer.payload_type.lock().unwrap() = Some(pt);
                    }
                }
                let answer_sdp = {
                    let pc = {
                        let Some(peer) = self.peers.get(&peer_id) else {
                            return;
                        };
                        peer.pc.clone()
                    };
                    if let Err(e) = pc.set_remote_description(desc).await {
                        voice_log(&format!("[{peer_id}] set_remote offer failed: {e}"));
                        return;
                    }
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        peer.remote_description_set = true;
                    }
                    let answer = match pc.create_answer(None).await {
                        Ok(a) => a,
                        Err(e) => {
                            voice_log(&format!("[{peer_id}] create_answer failed: {e}"));
                            return;
                        }
                    };
                    let sdp = answer.sdp.clone();
                    if let Err(e) = pc.set_local_description(answer).await {
                        voice_log(&format!("[{peer_id}] set_local answer failed: {e}"));
                        return;
                    }
                    sdp
                };
                if let Some(pt) = parse_opus_payload_type(&answer_sdp) {
                    if let Some(peer) = self.peers.get(&peer_id) {
                        let mut slot = peer.payload_type.lock().unwrap();
                        if slot.is_none() {
                            *slot = Some(pt);
                        }
                    }
                }
                self.flush_pending_ice(&peer_id).await;
                voice_log(&format!("[{peer_id}] answer sent len={}", answer_sdp.len()));
                let _ = self.out.send(VoiceEvent::SignalOut {
                    event: "rtc:answer".to_string(),
                    payload: json!({
                        "toUserId": peer_id,
                        "channelId": self.channel_id,
                        "streamKind": "voice",
                        "sdp": { "type": "answer", "sdp": answer_sdp }
                    }),
                });
            }
            "rtc:answer" => {
                let sdp = payload
                    .get("sdp")
                    .and_then(|v| v.get("sdp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let desc = match RTCSessionDescription::answer(sdp.clone()) {
                    Ok(d) => d,
                    Err(e) => {
                        voice_log(&format!("[{peer_id}] parse answer sdp failed: {e}"));
                        return;
                    }
                };
                if let Some(peer) = self.peers.get_mut(&key) {
                    peer.remote_description_set = true;
                }
                if let Some(peer) = self.peers.get(&key) {
                    if let Err(e) = peer.pc.set_remote_description(desc).await {
                        voice_log(&format!("[{peer_id}] set_remote answer failed: {e}"));
                    } else {
                        voice_log(&format!("[{peer_id}] remote answer applied"));
                        if is_screen {
                            for line in sdp.lines() {
                                if line.starts_with("m=")
                                    || line.contains("rtpmap")
                                    || line.contains("fmtp")
                                {
                                    voice_log(&format!(
                                        "[screen:{peer_id}] remote answer sdp: {line}"
                                    ));
                                }
                            }
                        }
                    }
                } else {
                    voice_log(&format!("[{peer_id}] answer for unknown peer dropped"));
                }
                self.flush_pending_ice(&key).await;
            }
            "rtc:ice-candidate" => {
                let cand = payload.get("candidate").cloned().unwrap_or(Value::Null);
                if let Some(cs) = cand.get("candidate").and_then(|v| v.as_str()) {
                    let parts: Vec<&str> = cs.split(' ').collect();
                    voice_log(&format!(
                        "[{peer_id}] ice candidate in proto={} addr={} typ={}",
                        parts.get(2).copied().unwrap_or("?"),
                        parts.get(4).copied().unwrap_or("?"),
                        parts.get(7).copied().unwrap_or("?"),
                    ));
                } else {
                    voice_log(&format!("[{peer_id}] ice candidate in malformed: {cand}"));
                }
                let make_init = || RTCIceCandidateInit {
                    candidate: cand.get("candidate").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    sdp_mid: cand.get("sdpMid").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    sdp_mline_index: cand
                        .get("sdpMLineIndex")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u16),
                    ..Default::default()
                };
                // Screen ICE carries no direction on the wire: when both
                // the send and recv peers for this user exist (mutual
                // streaming), offer the candidate to both — the wrong
                // session rejects it, the right one connects.
                let mut target_keys: Vec<String> = vec![key.clone()];
                if is_screen {
                    let recv_key = format!("{stream_kind}-in:{peer_id}");
                    let send_key = format!("{stream_kind}-out:{peer_id}");
                    if self.peers.contains_key(&recv_key)
                        && self.peers.contains_key(&send_key)
                    {
                        target_keys = vec![recv_key, send_key];
                    }
                }
                for tk in target_keys {
                    let init = make_init();
                    if let Some(peer) = self.peers.get_mut(&tk) {
                        if peer.remote_description_set {
                            let pc = peer.pc.clone();
                            let pid = tk.clone();
                            tokio::spawn(async move {
                                if let Err(e) = pc.add_ice_candidate(init).await {
                                    voice_log(&format!("[{pid}] add_ice_candidate failed: {e}"));
                                }
                            });
                        } else {
                            voice_log(&format!("[{peer_id}] ice queued pending remote desc"));
                            peer.pending_ice.push(init);
                        }
                    } else {
                        voice_log(&format!("[{peer_id}] ice for unknown peer stashed"));
                        self.pending_ice_unknown
                            .entry(tk.clone())
                            .or_default()
                            .push(init);
                    }
                }
            }
            _ => {}
        }
    }

    async fn flush_pending_ice(&mut self, peer_id: &str) {
        let Some(peer) = self.peers.get_mut(peer_id) else {
            return;
        };
        let pending = std::mem::take(&mut peer.pending_ice);
        if !pending.is_empty() {
            voice_log(&format!(
                "[{peer_id}] flushing {} pending ICE candidates",
                pending.len()
            ));
        }
        let pc = peer.pc.clone();
        for init in pending {
            if let Err(e) = pc.add_ice_candidate(init).await {
                voice_log(&format!("[{peer_id}] flush add_ice_candidate failed: {e}"));
            }
        }
    }

    /// Start the WASAPI loopback -> Opus sysaudio pump (idempotent guard by caller).
    fn start_sysaudio(&mut self) {
        if self.sysaudio_handle.is_some() {
            return;
        }
        self.sysaudio_stop.store(false, Ordering::Relaxed);
        let rx =
            crate::services::screen::start_loopback_capture(self.sysaudio_stop.clone());
        let (frame_tx, mut frame_rx) = mpsc::unbounded_channel::<Vec<f32>>();
        std::thread::spawn(move || {
            while let Ok(chunk) = rx.recv() {
                if frame_tx.send(chunk).is_err() {
                    break;
                }
            }
        });
        let audio_writers = self.screen_audio_writers.clone();
        let relay_watchers = self.relay_watchers.clone();
        let relay_out = self.out.clone();
        let handle = tokio::spawn(async move {
            let mut encoder =
                match opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Voip) {
                    Ok(e) => e,
                    Err(e) => {
                        voice_log(&format!("sysaudio opus encoder failed: {e:?}"));
                        return;
                    }
                };
            let _ = encoder.set_bitrate(opus::Bitrate::Bits(64_000));
            let _ = encoder.set_inband_fec(true);
            let mut frames_sent: u64 = 0;
            let mut write_errors: u32 = 0;
            while let Some(pcm) = frame_rx.recv().await {
                let mut encoded = vec![0u8; 4096];
                let n = match encoder.encode_float(&pcm, &mut encoded) {
                    Ok(n) => n,
                    Err(_) => continue,
                };
                encoded.truncate(n);
                frames_sent += 1;
                if frames_sent == 1 {
                    voice_log(&format!("sysaudio first frame encoded bytes={n}"));
                }
                // Relay fan-out for watchers without a direct connection.
                {
                    let watchers: Vec<String> = {
                        let set = relay_watchers.lock().unwrap();
                        set.iter().cloned().collect()
                    };
                    for watcher in watchers {
                        let _ = relay_out.send(VoiceEvent::RelayScreenAudioOut {
                            to_user_id: watcher,
                            data: encoded.clone(),
                            sample_rate: 48_000,
                            channels: 2,
                        });
                    }
                }
                let mut sample = Sample::new(Instant::now());
                sample.data = bytes::Bytes::copy_from_slice(&encoded);
                sample.duration = Duration::from_millis(20);
                let targets: Vec<TrackWriter> = {
                    let map = audio_writers.lock().unwrap();
                    map.values().cloned().collect()
                };
                for w in targets {
                    let pt = w.payload_type.lock().unwrap().unwrap_or(111);
                    if let Err(e) = w.track.write_sample(w.ssrc, pt, &sample, &[]).await {
                        if write_errors < 5 {
                            write_errors += 1;
                            voice_log(&format!("sysaudio write_sample failed (pt={pt}): {e}"));
                        }
                    }
                }
            }
            voice_log("sysaudio pump stopped");
        });
        self.sysaudio_handle = Some(handle.abort_handle());
    }

    fn stop_sysaudio(&mut self) {
        self.sysaudio_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.sysaudio_handle.take() {
            handle.abort();
        }
    }

    async fn start_screen_share(
        &mut self,
        source: Option<crate::services::screen::CaptureSource>,
        system_audio: bool,
    ) -> Result<(), String> {
        if self.screen_sharing {
            return Ok(());
        }
        self.screen_sharing = true;
        self.share_source = source.clone();
        self.system_audio_on.store(system_audio, Ordering::Relaxed);
        // Seed live params from current settings so the encode thread's
        // first version check adopts the right values.
        self.stream_live_w.store(self.stream_width, Ordering::Relaxed);
        self.stream_live_h.store(self.stream_height, Ordering::Relaxed);
        self.stream_live_fps.store(self.stream_fps, Ordering::Relaxed);
        self.stream_live_bitrate
            .store(self.stream_bitrate_kbps, Ordering::Relaxed);
        self.stream_live_source.store(self.stream_source, Ordering::Relaxed);
        self.stream_params_version.fetch_add(1, Ordering::Relaxed);
        self.screen_stop.store(false, Ordering::Relaxed);
        self.screen_force_keyframe.store(false, Ordering::Relaxed);
        let stop = self.screen_stop.clone();
        let force_keyframe = self.screen_force_keyframe.clone();
        let encoder_preference = self.encoder_preference.lock().unwrap().clone();
        let (enc_tx, mut enc_rx) = mpsc::unbounded_channel::<(u32, u32, Vec<u8>)>();
        let (mut out_w, mut out_h) = (self.stream_width, self.stream_height);
        let mut fps = self.stream_fps.max(1);
        let mut bitrate_kbps = self.stream_bitrate_kbps;
        let mut source_native = self.stream_source;
        let preview_out = self.out.clone();
        let live_fps = self.stream_live_fps.clone();
        let live_bitrate = self.stream_live_bitrate.clone();
        let live_w = self.stream_live_w.clone();
        let live_h = self.stream_live_h.clone();
        let live_source = self.stream_live_source.clone();
        let live_version = self.stream_params_version.clone();
        // Out-of-process media helper first (Phoenix §3.9); any failure
        // falls back to the in-process capture+encode thread below.
        let source_json = match &source {
            Some(crate::services::screen::CaptureSource::Display(i)) => {
                json!({ "kind": "display", "index": i })
            }
            Some(crate::services::screen::CaptureSource::Window(t)) => {
                json!({ "kind": "window", "title": t })
            }
            None => Value::Null,
        };
        match crate::services::media_client::MediaClient::start(
            enc_tx.clone(),
            source_json,
            self.stream_width,
            self.stream_height,
            fps,
            bitrate_kbps,
            &encoder_preference,
        ) {
            Ok(client) => {
                crate::services::screen::screen_log("using out-of-process media helper");
                self.media_client = Some(client);
            }
            Err(e) => {
                crate::services::screen::screen_log(&format!(
                    "media helper unavailable ({e}); in-process capture"
                ));
            }
        }
        if self.media_client.is_none() {
            let frame_rx =
                crate::services::screen::start_capture_stream(stop.clone(), source);
        // Capture -> NV12 -> MediaFoundation H.264 on a blocking thread.
        std::thread::spawn(move || {
            let mut encoder: Option<crate::services::screen::H264Encoder> = None;
            let mut seen_version: u32 = u32::MAX;
            let started = Instant::now();
            let mut last_preview = Instant::now() - Duration::from_secs(1);
            let mut last_frame = Instant::now() - Duration::from_secs(1);
            let mut encode_errors = 0u32;
            let mut frames_encoded: u64 = 0;
            let mut encode_ms_total: f64 = 0.0;
            while !stop.load(Ordering::Relaxed) {
                match frame_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(mut frame) => {
                        // Latest-wins: if encode fell behind, drop queued
                        // stale frames instead of adding latency.
                        while let Ok(next) = frame_rx.try_recv() {
                            frame = next;
                        }
                        // Mid-stream param changes: recreate encoder lazily.
                        let v = live_version.load(Ordering::Relaxed);
                        if v != seen_version {
                            seen_version = v;
                            fps = live_fps.load(Ordering::Relaxed).max(1);
                            bitrate_kbps = live_bitrate.load(Ordering::Relaxed);
                            source_native = live_source.load(Ordering::Relaxed);
                            if !source_native {
                                out_w = live_w.load(Ordering::Relaxed).max(16);
                                out_h = live_h.load(Ordering::Relaxed).max(16);
                            }
                            encoder = None;
                            crate::services::screen::screen_log(
                                "stream params changed mid-share: encoder will be recreated",
                            );
                        }
                        let min_interval =
                            Duration::from_micros(1_000_000 / fps.max(1) as u64);
                        if last_frame.elapsed() < min_interval {
                            continue;
                        }
                        last_frame = Instant::now();
                        if encoder.is_none() {
                            if source_native {
                                out_w = (frame.width & !1).max(16);
                                out_h = (frame.height & !1).max(16);
                            }
                            encoder = match crate::services::screen::H264Encoder::new_with_preference(
                                out_w,
                                out_h,
                                fps,
                                bitrate_kbps,
                                &encoder_preference,
                            ) {
                                Ok(e) => Some(e),
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "screen encoder create failed: {e}"
                                    ));
                                    return;
                                }
                            };
                        }
                        // Force-keyframe request (relay watcher joined /
                        // receiver needsKeyframe ack): this MFT rejects
                        // CODECAPI_AVEncVideoForceKeyFrame, so recreate
                        // the encoder — its first AU is SPS/PPS/IDR.
                        if force_keyframe.swap(false, Ordering::Relaxed) {
                            match crate::services::screen::H264Encoder::new_with_preference(
                                out_w,
                                out_h,
                                fps,
                                bitrate_kbps,
                                &encoder_preference,
                            ) {
                                Ok(e) => {
                                    encoder = Some(e);
                                    crate::services::screen::screen_log(
                                        "force keyframe: encoder recreated for IDR",
                                    );
                                }
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "force keyframe encoder recreate failed: {e}"
                                    ));
                                }
                            }
                        }
                        let Some(encoder) = encoder.as_mut() else {
                            continue;
                        };
                        // Own-share preview (cheap nearest-neighbor downscale,
                        // ~5 fps) for the arena. (imageops Triangle resize at
                        // 1440p cost >100ms on this thread and tanked encode.)
                        if last_preview.elapsed() >= Duration::from_millis(200) {
                            last_preview = Instant::now();
                            let preview_w = 640u32.min(frame.width);
                            let preview_h = ((frame.height as u64
                                * preview_w as u64)
                                / frame.width.max(1) as u64) as u32;
                            let resized = crate::services::screen::downscale_rgba_nearest(
                                &frame.rgba,
                                frame.width,
                                frame.height,
                                preview_w,
                            );
                            if let Some(img) =
                                image::ImageBuffer::from_raw(preview_w, preview_h.max(2), resized)
                            {
                                let image = Arc::new(gpui::RenderImage::new(vec![
                                    image::Frame::new(img),
                                ]));
                                let _ = preview_out.send(VoiceEvent::ScreenFrame {
                                    user_id: "__self__".to_string(),
                                    kind: "screen".to_string(),
                                    image,
                                    bytes: 0,
                                });
                            }
                        }
                        let enc_t0 = Instant::now();
                        let nv12 = crate::services::screen::rgba_to_nv12(
                            &frame.rgba,
                            frame.width,
                            frame.height,
                            out_w,
                            out_h,
                        );
                        let t = (started.elapsed().as_micros() / 10) as i64;
                        match encoder.encode(&nv12, t) {
                            Ok(samples) => {
                                frames_encoded += 1;
                                encode_ms_total += enc_t0.elapsed().as_secs_f64() * 1000.0;
                                if frames_encoded % 300 == 0 {
                                    crate::services::screen::screen_log(&format!(
                                        "encode perf: {} frames, avg {:.1}ms/frame (nv12+encode)",
                                        frames_encoded,
                                        encode_ms_total / frames_encoded as f64
                                    ));
                                }
                                for s in samples {
                                    if enc_tx.send((out_w, out_h, s)).is_err() {
                                        return;
                                    }
                                }
                            }
                            Err(e) => {
                                if encode_errors < 5 {
                                    encode_errors += 1;
                                    crate::services::screen::screen_log(&format!(
                                        "screen encode failed: {e}"
                                    ));
                                }
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            crate::services::screen::screen_log("screen encode pump stopped");
        });
        }
        // Encoded samples -> every P2P watcher's video track + relay watchers.
        let screen_writers = self.screen_writers.clone();
        let recorder_tx = self.recorder_tx.clone();
        let relay_watchers = self.relay_watchers.clone();
        let relay_out = self.out.clone();
        let live_fps_writer = self.stream_live_fps.clone();
        let handle = tokio::spawn(async move {
            let mut first_write = true;
            let mut relay_seq: u32 = 0;
            let mut next_ts = Instant::now();
            while let Some((enc_w, enc_h, data)) = enc_rx.recv().await {
                // Relay fan-out (consumed by the UI layer -> relay:screen-frame)
                {
                    let watchers: Vec<String> = {
                        let set = relay_watchers.lock().unwrap();
                        set.iter().cloned().collect()
                    };
                    if !watchers.is_empty() {
                        let is_key = annexb_has_idr(&data);
                        for watcher in watchers {
                            let _ = relay_out.send(VoiceEvent::RelayFrameOut {
                                to_user_id: watcher,
                                stream_kind: "screen".to_string(),
                                kind: if is_key { "key".to_string() } else { "delta".to_string() },
                                seq: relay_seq,
                                width: enc_w,
                                height: enc_h,
                                data: data.clone(),
                            });
                        }
                        relay_seq = relay_seq.wrapping_add(1);
                    }
                }
                // Local clip recording tap (before P2P write; zero-copy
                // share of the encoded AU when recording is active).
                {
                    let rec = recorder_tx.lock().unwrap();
                    if let Some(tx) = rec.as_ref() {
                        let _ = tx.send(crate::services::recorder::RecorderCmd::Au {
                            width: enc_w,
                            height: enc_h,
                            data: data.clone(),
                        });
                    }
                }
                // Monotonic synthetic timestamps: evenly spaced by frame
                // period regardless of encode-thread burstiness, so the
                // receiver jitter buffer never sees clustered frames.
                let now = Instant::now();
                if next_ts < now - Duration::from_millis(250) {
                    next_ts = now;
                }
                let sample_us = Duration::from_micros(
                    1_000_000 / live_fps_writer.load(Ordering::Relaxed).max(1) as u64,
                );
                let mut sample = Sample::new(next_ts);
                next_ts += sample_us;
                sample.data = bytes::Bytes::from(data);
                sample.duration = sample_us;
                let targets: Vec<TrackWriter> = {
                    let map = screen_writers.lock().unwrap();
                    map.values().cloned().collect()
                };
                // Write to all watchers concurrently: one slow watcher must
                // not stall distribution to the others (or the next frame).
                let writes = targets.iter().map(|w| {
                    let pt = w.payload_type.lock().unwrap().unwrap_or(102);
                    let sample_ref = &sample;
                    async move {
                        w.track
                            .write_sample(w.ssrc, pt, sample_ref, &[])
                            .await
                            .map_err(|e| (pt, e))
                    }
                });
                for res in futures::future::join_all(writes).await {
                    match res {
                        Ok(()) => {
                            if first_write {
                                first_write = false;
                                voice_log("screen first sample written to watcher track");
                            }
                        }
                        Err((pt, e)) => {
                            voice_log(&format!("screen write_sample failed (pt={pt}): {e}"));
                        }
                    }
                }
            }
        });
        self.screen_pump_handle = Some(handle.abort_handle());

        if system_audio {
            self.start_sysaudio();
        }
        // Existing watchers get a video peer now that capture is running;
        // later watchers arrive via ScreenWatcherJoined.
        let watchers: Vec<String> = self
            .peers
            .keys()
            .filter(|k| k.starts_with("screen-out:"))
            .map(|k| k.trim_start_matches("screen-out:").to_string())
            .collect();
        for watcher in watchers {
            let _ = self.create_screen_peer(&watcher).await;
        }
        Ok(())
    }

    /// Decode Opus relay audio from a peer (WebSocket fallback transport
    /// used by web clients when direct ICE cannot connect) into the mixer.
    fn handle_relay_audio(
        &mut self,
        user_id: &str,
        data: &[u8],
        sample_rate: u32,
        channels: u16,
    ) {
        if self.connected_peers.lock().unwrap().contains(user_id) {
            return;
        }
        let ch = (channels.max(1)) as usize;
        let rate = if sample_rate == 0 { 48_000 } else { sample_rate };
        let need_new = self
            .relay_decoders
            .get(user_id)
            .map(|(_, r, c)| *r != rate || *c != channels)
            .unwrap_or(true);
        if need_new {
            let decoder = if ch >= 2 {
                opus::Decoder::new(rate, opus::Channels::Stereo)
            } else {
                opus::Decoder::new(rate, opus::Channels::Mono)
            };
            match decoder {
                Ok(d) => {
                    self.relay_decoders
                        .insert(user_id.to_string(), (d, rate, channels));
                }
                Err(e) => {
                    voice_log(&format!("[{user_id}] relay decoder create failed: {e:?}"));
                    return;
                }
            }
        }
        let mut pcm = vec![0f32; 960 * ch];
        let decoded = match self.relay_decoders.get_mut(user_id) {
            Some((decoder, _, _)) => decoder.decode_float(data, &mut pcm, false),
            None => return,
        };
        let Ok(n) = decoded else { return };
        let frames = n.min(960);
        let mut mono_src: Vec<f32> = Vec::with_capacity(frames);
        let mut energy = 0f32;
        for i in 0..frames {
            let mut sum = 0f32;
            for c in 0..ch {
                sum += pcm[i * ch + c];
            }
            let s = sum / ch as f32;
            mono_src.push(s);
            energy += s * s;
        }
        let mono48: Vec<f32> = if rate == 48_000 {
            mono_src
        } else {
            let out_len = (frames as u64 * 48_000 / rate as u64) as usize;
            (0..out_len)
                .map(|i| mono_src[(i as u64 * rate as u64 / 48_000) as usize])
                .collect()
        };
        let rms = (energy / frames.max(1) as f32).sqrt();
        let speaking_now = rms > 0.02;
        let was = self
            .relay_speaking
            .insert(user_id.to_string(), speaking_now)
            .unwrap_or(false);
        if speaking_now != was {
            let _ = self.out.send(VoiceEvent::RemoteSpeaking {
                user_id: user_id.to_string(),
                speaking: speaking_now,
            });
        }
        if !self.relay_producers.contains_key(user_id) {
            let (producer, consumer) = HeapRb::<f32>::new(48_000 * 2).split();
            self.mixer
                .lock()
                .unwrap()
                .insert(user_id.to_string(), consumer);
            self.relay_producers.insert(user_id.to_string(), producer);
        }
        if let Some(prod) = self.relay_producers.get_mut(user_id) {
            prod.push_slice(&mono48);
        }
        if self.relay_logged.insert(user_id.to_string()) {
            voice_log(&format!(
                "[{user_id}] relay audio first frame bytes={} rate={rate} ch={ch}",
                data.len()
            ));
            let _ = self.out.send(VoiceEvent::PeerTransport {
                user_id: user_id.to_string(),
                stream_kind: "voice".to_string(),
                transport: "relay".to_string(),
            });
        }
    }

    fn handle_relay_screen_audio(
        &mut self,
        user_id: &str,
        data: &[u8],
        codec_opus: bool,
        sample_rate: u32,
        channels: u16,
    ) {
        // Direct RTP screen-audio already feeds this user's mixer slot;
        // decoding the relay copy too plays the same sound twice.
        if self
            .direct_screen_audio
            .lock()
            .unwrap()
            .contains(user_id)
        {
            return;
        }
        let ch = (channels.max(1)) as usize;
        let rate = if sample_rate == 0 { 48_000 } else { sample_rate };
        let mono_src: Vec<f32> = if codec_opus {
            let need_new = self
                .relay_screen_decoders
                .get(user_id)
                .map(|(_, r, c)| *r != rate || *c != channels)
                .unwrap_or(true);
            if need_new {
                let decoder = if ch >= 2 {
                    opus::Decoder::new(rate, opus::Channels::Stereo)
                } else {
                    opus::Decoder::new(rate, opus::Channels::Mono)
                };
                match decoder {
                    Ok(d) => {
                        self.relay_screen_decoders
                            .insert(user_id.to_string(), (d, rate, channels));
                    }
                    Err(e) => {
                        voice_log(&format!("[screen:{user_id}] relay audio decoder failed: {e:?}"));
                        return;
                    }
                }
            }
            let mut pcm = vec![0f32; 960 * ch];
            let decoded = match self.relay_screen_decoders.get_mut(user_id) {
                Some((decoder, _, _)) => decoder.decode_float(data, &mut pcm, false),
                None => return,
            };
            let Ok(n) = decoded else { return };
            let frames = n.min(960);
            (0..frames)
                .map(|i| {
                    let mut sum = 0f32;
                    for c in 0..ch {
                        sum += pcm[i * ch + c];
                    }
                    sum / ch as f32
                })
                .collect()
        } else {
            // PCM fallback: little-endian i16 at the given rate/channels.
            let frame_bytes = 2 * ch;
            let frames = data.len() / frame_bytes.max(1);
            (0..frames)
                .map(|i| {
                    let mut sum = 0f32;
                    for c in 0..ch {
                        let o = (i * ch + c) * 2;
                        sum += i16::from_le_bytes([data[o], data[o + 1]]) as f32 / 32768.0;
                    }
                    sum / ch as f32
                })
                .collect()
        };
        if mono_src.is_empty() {
            return;
        }
        let frames = mono_src.len();
        let mono48: Vec<f32> = if rate == 48_000 {
            mono_src
        } else {
            let out_len = (frames as u64 * 48_000 / rate as u64) as usize;
            (0..out_len)
                .map(|i| mono_src[(i as u64 * rate as u64 / 48_000) as usize])
                .collect()
        };
        let mixer_key = format!("screen-audio:{user_id}");
        if !self.relay_screen_producers.contains_key(user_id) {
            let (producer, consumer) = HeapRb::<f32>::new(48_000 * 2).split();
            self.mixer.lock().unwrap().insert(mixer_key.clone(), consumer);
            self.relay_screen_producers.insert(user_id.to_string(), producer);
        }
        if let Some(prod) = self.relay_screen_producers.get_mut(user_id) {
            prod.push_slice(&mono48);
        }
        if self.relay_screen_audio_logged.insert(user_id.to_string()) {
            voice_log(&format!(
                "[screen:{user_id}] relay screen-audio first frame bytes={} rate={rate} ch={ch} opus={codec_opus}",
                data.len()
            ));
        }
    }

    fn start_recording(&mut self) {
        if self.recorder_tx.lock().unwrap().is_some() {
            return;
        }
        let (tx, rx) = crate::services::recorder::spawn_recorder(
            self.stream_fps.max(1),
            self.stream_bitrate_kbps,
        );
        *self.recorder_tx.lock().unwrap() = Some(tx);
        let out = self.out.clone();
        std::thread::spawn(move || match rx.recv() {
            Ok(Ok(p)) => {
                voice_log(&format!("recording saved: {}", p.display()));
            }
            Ok(Err(e)) => {
                voice_log(&format!("recording failed: {e}"));
                let _ = out.send(VoiceEvent::Error(format!("Recording failed: {e}")));
            }
            Err(_) => {}
        });
        voice_log("recording started");
    }

    fn stop_recording(&mut self) {
        if let Some(tx) = self.recorder_tx.lock().unwrap().take() {
            let _ = tx.send(crate::services::recorder::RecorderCmd::Stop);
            voice_log("recording stop requested");
        }
    }

    async fn stop_screen_share(&mut self) {
        if let Some(mut client) = self.media_client.take() {
            client.stop();
        }
        self.stop_recording();
        self.relay_watchers.lock().unwrap().clear();
        if !self.screen_sharing && self.screen_writers.lock().unwrap().is_empty() {
            return;
        }
        self.screen_sharing = false;
        self.screen_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.screen_pump_handle.take() {
            handle.abort();
        }
        let ids: Vec<String> = self
            .peers
            .keys()
            .filter(|k| k.starts_with("screen-out:"))
            .cloned()
            .collect();
        for id in ids {
            self.close_peer(&id).await;
        }
        self.screen_writers.lock().unwrap().clear();
        self.screen_audio_writers.lock().unwrap().clear();
        self.stop_sysaudio();
        voice_log("screen share stopped");
    }

    async fn create_screen_peer(&mut self, user_id: &str) -> Result<(), String> {
        let key = format!("screen-out:{user_id}");
        if self.peers.contains_key(&key) {
            return Ok(());
        }
        voice_log(&format!("[screen:{user_id}] create_screen_peer"));
        let handler = Arc::new(PcHandler {
            peer_id: user_id.to_string(),
            channel_id: self.channel_id.clone(),
            stream_kind: "screen".to_string(),
            out: self.out.clone(),
            mixer: self.mixer.clone(),
            connected: self.connected_peers.clone(),
            screen_au_tx: self.screen_recv_tx.clone(),
            direct_screen_audio: self.direct_screen_audio.clone(),
        });
        let media_engine = screen_send_media_engine()?;
        let config = RTCConfigurationBuilder::default()
            .with_ice_servers(self.ice_servers.clone())
            .build();
        let pc = PeerConnectionBuilder::new()
            .with_configuration(config)
            .with_media_engine(media_engine)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        let ssrc = self.next_ssrc();
        let track = make_video_track(ssrc)?;
        pc.add_track(Arc::new(track.clone()))
            .await
            .map_err(|e| e.to_string())?;

        // System-audio track (WASAPI loopback, pumped while sharing).
        let audio_ssrc = self.next_ssrc();
        let audio_track = make_system_audio_track(audio_ssrc)?;
        pc.add_track(Arc::new(audio_track.clone()))
            .await
            .map_err(|e| e.to_string())?;
        let audio_payload_type = Arc::new(Mutex::new(None));
        self.screen_audio_writers.lock().unwrap().insert(
            key.clone(),
            TrackWriter {
                track: audio_track,
                ssrc: audio_ssrc,
                payload_type: audio_payload_type.clone(),
            },
        );

        let payload_type = Arc::new(Mutex::new(None));
        let stashed_ice = self.pending_ice_unknown.remove(&key).unwrap_or_default();
        self.screen_writers.lock().unwrap().insert(
            key.clone(),
            TrackWriter {
                track: track.clone(),
                ssrc,
                payload_type: payload_type.clone(),
            },
        );
        self.peers.insert(
            key.clone(),
            PeerConn {
                pc: pc.clone(),
                payload_type,
                pending_ice: stashed_ice,
                remote_description_set: false,
                alive: Arc::new(AtomicBool::new(true)),
            },
        );

        // Send the screen offer (fmtp/profile negotiated with the watcher).
        let sdp_str = {
            let peer = self.peers.get(&key).ok_or("unknown screen peer")?;
            let offer = peer.pc.create_offer(None).await.map_err(|e| e.to_string())?;
            let sdp = offer.sdp.clone();
            peer.pc
                .set_local_description(offer)
                .await
                .map_err(|e| e.to_string())?;
            sdp
        };
        if let Some(pt) = parse_codec_payload_type(&sdp_str, "video/h264") {
            if let Some(peer) = self.peers.get(&key) {
                *peer.payload_type.lock().unwrap() = Some(pt);
            }
        }
        if let Some(pt) = parse_opus_payload_type(&sdp_str) {
            if let Some(w) = self.screen_audio_writers.lock().unwrap().get(&key) {
                *w.payload_type.lock().unwrap() = Some(pt);
            }
        }
        voice_log(&format!(
            "[screen:{user_id}] offer sent len={}",
            sdp_str.len()
        ));
        for line in sdp_str.lines() {
            if line.starts_with("m=")
                || line.contains("rtpmap")
                || line.contains("fmtp")
            {
                voice_log(&format!("[screen:{user_id}] offer sdp: {line}"));
            }
        }
        let _ = self.out.send(VoiceEvent::SignalOut {
            event: "rtc:offer".to_string(),
            payload: json!({
                "toUserId": user_id,
                "channelId": self.channel_id,
                "streamKind": "screen",
                "sdp": { "type": "offer", "sdp": sdp_str }
            }),
        });
        Ok(())
    }

    /// Camera send peer for one watcher (video-only; mirrors
    /// create_screen_peer minus the system-audio track).
    async fn create_camera_peer(&mut self, user_id: &str) -> Result<(), String> {
        let key = format!("camera-out:{user_id}");
        if self.peers.contains_key(&key) {
            return Ok(());
        }
        voice_log(&format!("[camera:{user_id}] create_camera_peer"));
        let handler = Arc::new(PcHandler {
            peer_id: user_id.to_string(),
            channel_id: self.channel_id.clone(),
            stream_kind: "camera".to_string(),
            out: self.out.clone(),
            mixer: self.mixer.clone(),
            connected: self.connected_peers.clone(),
            screen_au_tx: self.screen_recv_tx.clone(),
            direct_screen_audio: self.direct_screen_audio.clone(),
        });
        let media_engine = screen_send_media_engine()?;
        let config = RTCConfigurationBuilder::default()
            .with_ice_servers(self.ice_servers.clone())
            .build();
        let pc = PeerConnectionBuilder::new()
            .with_configuration(config)
            .with_media_engine(media_engine)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        let ssrc = self.next_ssrc();
        let track = make_video_track(ssrc)?;
        pc.add_track(Arc::new(track.clone()))
            .await
            .map_err(|e| e.to_string())?;

        let payload_type = Arc::new(Mutex::new(None));
        let stashed_ice = self.pending_ice_unknown.remove(&key).unwrap_or_default();
        self.camera_writers.lock().unwrap().insert(
            key.clone(),
            TrackWriter {
                track: track.clone(),
                ssrc,
                payload_type: payload_type.clone(),
            },
        );
        self.peers.insert(
            key.clone(),
            PeerConn {
                pc: pc.clone(),
                payload_type,
                pending_ice: stashed_ice,
                remote_description_set: false,
                alive: Arc::new(AtomicBool::new(true)),
            },
        );

        let sdp_str = {
            let peer = self.peers.get(&key).ok_or("unknown camera peer")?;
            let offer = peer.pc.create_offer(None).await.map_err(|e| e.to_string())?;
            let sdp = offer.sdp.clone();
            peer.pc
                .set_local_description(offer)
                .await
                .map_err(|e| e.to_string())?;
            sdp
        };
        if let Some(pt) = parse_codec_payload_type(&sdp_str, "video/h264") {
            if let Some(peer) = self.peers.get(&key) {
                *peer.payload_type.lock().unwrap() = Some(pt);
            }
        }
        voice_log(&format!(
            "[camera:{user_id}] offer sent len={}",
            sdp_str.len()
        ));
        let _ = self.out.send(VoiceEvent::SignalOut {
            event: "rtc:offer".to_string(),
            payload: json!({
                "toUserId": user_id,
                "channelId": self.channel_id,
                "streamKind": "camera",
                "sdp": { "type": "offer", "sdp": sdp_str }
            }),
        });
        Ok(())
    }

    /// Start webcam capture -> H.264 encode -> per-watcher camera peers.
    /// Existing watchers get a peer now; later ones via ScreenWatcherJoined.
    async fn start_camera_share(&mut self, device: String, mirror: bool) -> Result<(), String> {
        if self.camera_sharing {
            return Ok(());
        }
        self.camera_sharing = true;
        self.camera_stop.store(false, Ordering::Relaxed);
        let stop = self.camera_stop.clone();
        let force_keyframe = self.screen_force_keyframe.clone();
        let frame_rx = crate::services::camera::start_camera_stream(
            stop.clone(),
            device,
            mirror,
            1280,
            720,
            30,
        );
        let (enc_tx, mut enc_rx) = mpsc::unbounded_channel::<(u32, u32, Vec<u8>)>();
        let encoder_preference = self.encoder_preference.lock().unwrap().clone();
        let preview_out = self.out.clone();
        let self_id = self.self_id.clone();
        std::thread::spawn(move || {
            let mut encoder: Option<crate::services::screen::H264Encoder> = None;
            let started = Instant::now();
            let mut last_preview = Instant::now() - Duration::from_secs(1);
            let mut last_frame = Instant::now() - Duration::from_secs(1);
            let min_interval = Duration::from_millis(33); // 30fps throttle
            let mut out_w = 1280u32;
            let mut out_h = 720u32;
            while !stop.load(Ordering::Relaxed) {
                match frame_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(mut frame) => {
                        while let Ok(next) = frame_rx.try_recv() {
                            frame = next;
                        }
                        if last_frame.elapsed() < min_interval {
                            continue;
                        }
                        last_frame = Instant::now();
                        if encoder.is_none() {
                            out_w = (frame.width & !1).max(16);
                            out_h = (frame.height & !1).max(16);
                            encoder = match crate::services::screen::H264Encoder::new_with_preference(
                                out_w,
                                out_h,
                                30,
                                2500,
                                &encoder_preference,
                            ) {
                                Ok(e) => Some(e),
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "camera encoder create failed: {e}"
                                    ));
                                    return;
                                }
                            };
                        }
                        if force_keyframe.swap(false, Ordering::Relaxed) {
                            match crate::services::screen::H264Encoder::new_with_preference(
                                out_w,
                                out_h,
                                30,
                                2500,
                                &encoder_preference,
                            ) {
                                Ok(e) => {
                                    encoder = Some(e);
                                    crate::services::screen::screen_log(
                                        "camera force keyframe: encoder recreated for IDR",
                                    );
                                }
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "camera force keyframe recreate failed: {e}"
                                    ));
                                }
                            }
                        }
                        if last_preview.elapsed() >= Duration::from_millis(200) {
                            last_preview = Instant::now();
                            let preview_w = 320u32.min(frame.width);
                            let preview_h = ((frame.height as u64 * preview_w as u64)
                                / frame.width.max(1) as u64) as u32;
                            let resized = crate::services::screen::downscale_rgba_nearest(
                                &frame.rgba,
                                frame.width,
                                frame.height,
                                preview_w,
                            );
                            if let Some(img) =
                                image::ImageBuffer::from_raw(preview_w, preview_h.max(2), resized)
                            {
                                let image = Arc::new(gpui::RenderImage::new(vec![
                                    image::Frame::new(img),
                                ]));
                                let _ = preview_out.send(VoiceEvent::ScreenFrame {
                                    user_id: self_id.clone(),
                                    kind: "camera".to_string(),
                                    image,
                                    bytes: 0,
                                });
                            }
                        }
                        let nv12 = crate::services::screen::rgba_to_nv12(
                            &frame.rgba,
                            frame.width,
                            frame.height,
                            out_w,
                            out_h,
                        );
                        let t = (started.elapsed().as_micros() / 10) as i64;
                        if let Some(enc) = encoder.as_mut() {
                            match enc.encode(&nv12, t) {
                                Ok(samples) => {
                                    for s in samples {
                                        if enc_tx.send((out_w, out_h, s)).is_err() {
                                            return;
                                        }
                                    }
                                }
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "camera encode failed: {e}"
                                    ));
                                }
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            crate::services::screen::screen_log("camera encode pump stopped");
        });
        // Writer task: encoded AUs -> every camera watcher's track (+ relay).
        let camera_writers = self.camera_writers.clone();
        let relay_watchers = self.relay_watchers.clone();
        let relay_out = self.out.clone();
        tokio::spawn(async move {
            let sample_us = Duration::from_micros(1_000_000 / 30);
            let mut next_ts = Instant::now();
            let mut first_write = true;
            let mut relay_seq: u32 = 0;
            while let Some((w, h, data)) = enc_rx.recv().await {
                {
                    let watchers: Vec<String> = {
                        let set = relay_watchers.lock().unwrap();
                        set.iter().cloned().collect()
                    };
                    if !watchers.is_empty() {
                        let is_key = annexb_has_idr(&data);
                        for watcher in watchers {
                            let _ = relay_out.send(VoiceEvent::RelayFrameOut {
                                to_user_id: watcher,
                                stream_kind: "camera".to_string(),
                                kind: if is_key {
                                    "key".to_string()
                                } else {
                                    "delta".to_string()
                                },
                                seq: relay_seq,
                                width: w,
                                height: h,
                                data: data.clone(),
                            });
                        }
                        relay_seq = relay_seq.wrapping_add(1);
                    }
                }
                let now = Instant::now();
                if next_ts < now - Duration::from_millis(250) {
                    next_ts = now;
                }
                let mut sample = Sample::new(next_ts);
                next_ts += sample_us;
                sample.data = bytes::Bytes::from(data);
                sample.duration = sample_us;
                let targets: Vec<TrackWriter> = {
                    let map = camera_writers.lock().unwrap();
                    map.values().cloned().collect()
                };
                for w in targets {
                    let pt = w.payload_type.lock().unwrap().unwrap_or(102);
                    if let Err(e) = w.track.write_sample(w.ssrc, pt, &sample, &[]).await {
                        if first_write {
                            voice_log(&format!("camera write_sample failed (pt={pt}): {e}"));
                        }
                    } else if first_write {
                        first_write = false;
                        voice_log("camera first sample written to watcher track");
                    }
                }
            }
        });
        // Existing screen watchers also get a camera peer now.
        let watchers: Vec<String> = self
            .peers
            .keys()
            .filter(|k| k.starts_with("screen-out:"))
            .map(|k| k.trim_start_matches("screen-out:").to_string())
            .collect();
        for watcher in watchers {
            let _ = self.create_camera_peer(&watcher).await;
        }
        Ok(())
    }

    async fn stop_camera_share(&mut self) {
        if !self.camera_sharing {
            return;
        }
        self.camera_sharing = false;
        self.camera_stop.store(true, Ordering::Relaxed);
        let ids: Vec<String> = self
            .peers
            .keys()
            .filter(|k| k.starts_with("camera-out:"))
            .cloned()
            .collect();
        for id in ids {
            self.close_peer(&id).await;
        }
        voice_log("camera share stopped");
    }

    async fn close_screen_peer(&mut self, user_id: &str) {
        self.watched_users.remove(user_id);
        if self.watched_users.is_empty() {
            self.stop_screen_recv();
        }
        self.close_peer(&format!("screen-in:{user_id}")).await;
    }

    fn stop_screen_recv(&mut self) {
        self.screen_recv_stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.screen_recv_handle.take() {
            handle.abort();
        }
        *self.screen_recv_tx.lock().unwrap() = None;
    }

    /// Start the shared screen decoder pump (one H264Decoder per watched
    /// streamer). Idempotent: safe to call for every additional watch.
    fn start_screen_decoder_pump(&mut self) {
        if self.screen_recv_handle.is_some() {
            return;
        }
        self.screen_recv_stop.store(false, Ordering::Relaxed);
        let (au_tx, au_rx) = std::sync::mpsc::channel::<(String, String, Vec<u8>)>();
        *self.screen_recv_tx.lock().unwrap() = Some(au_tx);
        let stop = self.screen_recv_stop.clone();
        let (frame_tx, mut frame_rx) =
            mpsc::unbounded_channel::<(String, String, u32, u32, Vec<u8>, u32)>();
        std::thread::spawn(move || {
            let mut decoders: HashMap<String, crate::services::screen::H264Decoder> =
                HashMap::new();
            let mut errors: HashMap<String, u32> = HashMap::new();
            while !stop.load(Ordering::Relaxed) {
                match au_rx.recv_timeout(Duration::from_millis(200)) {
                    Ok((uid, kind, au)) => {
                        let dkey = format!("{kind}:{uid}");
                        if !decoders.contains_key(&dkey) {
                            match crate::services::screen::H264Decoder::new() {
                                Ok(d) => {
                                    decoders.insert(dkey.clone(), d);
                                }
                                Err(e) => {
                                    crate::services::screen::screen_log(&format!(
                                        "screen decoder create failed for {dkey}: {e}"
                                    ));
                                    continue;
                                }
                            }
                        }
                        let decoder = decoders.get_mut(&dkey).unwrap();
                        match decoder.decode(&au) {
                            Ok(frames) => {
                                let au_bytes = au.len() as u32;
                                for (i, f) in frames.into_iter().enumerate() {
                                    if frame_tx
                                        .send((
                                            uid.clone(),
                                            kind.clone(),
                                            f.width,
                                            f.height,
                                            f.rgba,
                                            if i == 0 { au_bytes } else { 0 },
                                        ))
                                        .is_err()
                                    {
                                        return;
                                    }
                                }
                            }
                            Err(e) => {
                                let n = errors.entry(dkey.clone()).or_insert(0);
                                if *n < 5 {
                                    *n += 1;
                                    crate::services::screen::screen_log(&format!(
                                        "screen decode failed [{uid}]: {e}"
                                    ));
                                }
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            crate::services::screen::screen_log("screen decoder pump stopped");
        });
        let out = self.out.clone();
        let handle = tokio::spawn(async move {
            while let Some((uid, kind, w, h, rgba, bytes)) = frame_rx.recv().await {
                // Coalesce: if the UI is behind, drop intermediate frames and
                // only emit the newest one per user (latest-wins per recv).
                let (mut uid, mut kind, mut w, mut h, mut rgba, mut bytes) =
                    (uid, kind, w, h, rgba, bytes);
                while let Ok((nuid, nkind, nw, nh, nrgba, nbytes)) = frame_rx.try_recv() {
                    uid = nuid;
                    kind = nkind;
                    w = nw;
                    h = nh;
                    rgba = nrgba;
                    bytes = bytes.saturating_add(nbytes);
                }
                if w == 0 || h == 0 {
                    continue;
                }
                let Some(buffer) = image::ImageBuffer::from_raw(w, h, rgba) else {
                    continue;
                };
                let frame = image::Frame::new(buffer);
                let image = Arc::new(gpui::RenderImage::new(vec![frame]));
                let _ = out.send(VoiceEvent::ScreenFrame {
                    user_id: uid,
                    kind,
                    image,
                    bytes,
                });
            }
        });
        self.screen_recv_handle = Some(handle.abort_handle());
    }

    async fn create_recv_peer(
        &mut self,
        kind: &str,
        user_id: &str,
        offer_sdp: &str,
    ) -> Result<String, String> {
        let key = format!("{kind}-in:{user_id}");
        if self.peers.contains_key(&key) {
            return Err("share peer already exists".to_string());
        }
        voice_log(&format!("[{kind}:{user_id}] create_recv_peer"));
        self.watched_users.insert(user_id.to_string());
        self.start_screen_decoder_pump();

        let handler = Arc::new(PcHandler {
            peer_id: user_id.to_string(),
            channel_id: self.channel_id.clone(),
            stream_kind: kind.to_string(),
            out: self.out.clone(),
            mixer: self.mixer.clone(),
            connected: self.connected_peers.clone(),
            screen_au_tx: self.screen_recv_tx.clone(),
            direct_screen_audio: self.direct_screen_audio.clone(),
        });
        let media_engine = screen_recv_media_engine()?;
        let config = RTCConfigurationBuilder::default()
            .with_ice_servers(self.ice_servers.clone())
            .build();
        let pc = PeerConnectionBuilder::new()
            .with_configuration(config)
            .with_media_engine(media_engine)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
            .build()
            .await
            .map_err(|e| e.to_string())?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        pc.add_transceiver_from_kind(
            RtpCodecKind::Video,
            Some(rtc::rtp_transceiver::RTCRtpTransceiverInit {
                direction: rtc::rtp_transceiver::RTCRtpTransceiverDirection::Recvonly,
                streams: vec![],
                send_encodings: vec![],
            }),
        )
        .await
        .map_err(|e| e.to_string())?;
        // Accept the sender's system-audio track (direct peers). Without a
        // local audio transceiver the audio m-line would be rejected.
        pc.add_transceiver_from_kind(
            RtpCodecKind::Audio,
            Some(rtc::rtp_transceiver::RTCRtpTransceiverInit {
                direction: rtc::rtp_transceiver::RTCRtpTransceiverDirection::Recvonly,
                streams: vec![],
                send_encodings: vec![],
            }),
        )
        .await
        .map_err(|e| e.to_string())?;

        let stashed_ice = self.pending_ice_unknown.remove(&key).unwrap_or_default();
        self.peers.insert(
            key.clone(),
            PeerConn {
                pc: pc.clone(),
                payload_type: Arc::new(Mutex::new(None)),
                pending_ice: stashed_ice,
                remote_description_set: false,
                alive: Arc::new(AtomicBool::new(true)),
            },
        );

        // RTT poller for the stream HUD (candidate-pair round trip time).
        {
            let alive = self
                .peers
                .get(&key)
                .map(|p| p.alive.clone())
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            let pc_stats = pc.clone();
            let out_stats = self.out.clone();
            let uid_stats = user_id.to_string();
            tokio::spawn(async move {
                use rtc::statistics::stats::ice_candidate_pair::RTCStatsIceCandidatePairState;
                use rtc::statistics::StatsSelector;
                loop {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if !alive.load(Ordering::Relaxed) {
                        break;
                    }
                    let report =
                        pc_stats.get_stats(Instant::now(), StatsSelector::None).await;
                    let mut best: Option<f64> = None;
                    for pair in report.candidate_pairs() {
                        if pair.state == RTCStatsIceCandidatePairState::Succeeded
                            && pair.current_round_trip_time > 0.0
                        {
                            if pair.nominated || best.is_none() {
                                best = Some(pair.current_round_trip_time);
                                if pair.nominated {
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(secs) = best {
                        let _ = out_stats.send(VoiceEvent::PeerRtt {
                            user_id: uid_stats.clone(),
                            rtt_ms: (secs * 1000.0).round() as u32,
                        });
                    }
                }
            });
        }

        let desc = RTCSessionDescription::offer(offer_sdp.to_string())
            .map_err(|e| e.to_string())?;
        pc.set_remote_description(desc)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(peer) = self.peers.get_mut(&key) {
            peer.remote_description_set = true;
        }
        let answer = pc.create_answer(None).await.map_err(|e| e.to_string())?;
        let sdp = answer.sdp.clone();
        pc.set_local_description(answer)
            .await
            .map_err(|e| e.to_string())?;
        self.flush_pending_ice(&key).await;
        voice_log(&format!("[{kind}:{user_id}] answer sent len={}", sdp.len()));
        for line in sdp.lines() {
            if line.starts_with("m=")
                || line.contains("rtpmap")
                || line.contains("fmtp")
            {
                voice_log(&format!("[{kind}:{user_id}] answer sdp: {line}"));
            }
        }
        Ok(sdp)
    }

    async fn close_peer(&mut self, peer_id: &str) {
        if let Some(peer) = self.peers.remove(peer_id) {
            peer.alive.store(false, Ordering::Relaxed);
            let _ = peer.pc.close().await;
        }
        self.writers.lock().unwrap().remove(peer_id);
        self.screen_writers.lock().unwrap().remove(peer_id);
        self.screen_audio_writers.lock().unwrap().remove(peer_id);
        self.camera_writers.lock().unwrap().remove(peer_id);
        self.mixer.lock().unwrap().remove(peer_id);
        let screen_uid = peer_id
            .strip_prefix("screen-in:")
            .or_else(|| peer_id.strip_prefix("screen-out:"))
            .or_else(|| peer_id.strip_prefix("camera-in:"))
            .or_else(|| peer_id.strip_prefix("camera-out:"))
            .or_else(|| peer_id.strip_prefix("screen:"));
        if let Some(uid) = screen_uid {
            self.direct_screen_audio.lock().unwrap().remove(uid);
            self.mixer
                .lock()
                .unwrap()
                .remove(&format!("screen-audio:{uid}"));
        }
    }

    async fn leave_all(&mut self) {
        self.stop_ptt_hook();
        self.stop_camera_share().await;
        self.stop_screen_share().await;
        self.stop_screen_recv();
        self.watched_users.clear();
        let ids: Vec<String> = self.peers.keys().cloned().collect();
        for id in ids {
            self.close_peer(&id).await;
        }
        if let Some(handle) = self.pump_handle.take() {
            handle.abort();
        }
        self.input_stream.take();
        self.output_stream.take();
        self.local_track = None;
        self.writers.lock().unwrap().clear();
        self.mixer.lock().unwrap().clear();
        self.pending_ice_unknown.clear();
        self.relay_decoders.clear();
        self.relay_screen_decoders.clear();
        self.relay_screen_producers.clear();
        self.relay_screen_audio_logged.clear();
        self.direct_screen_audio.lock().unwrap().clear();
        self.relay_producers.clear();
        self.relay_speaking.clear();
        self.relay_logged.clear();
        self.relay_screen_announced.clear();
        self.connected_peers.lock().unwrap().clear();
        self.channel_id.clear();
    }

    fn start_audio(
        &mut self,
        mic_producer: ringbuf::HeapProd<f32>,
        input_name: &str,
        output_name: &str,
        input_id: &str,
        output_id: &str,
    ) -> Result<(u32, u32), String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

        let host = cpal::default_host();
        let (comms_in, comms_out) = if self.comms_devices.load(Ordering::Relaxed) {
            comms_device_names()
        } else {
            (None, None)
        };
        // Pick by persisted id first (stable across driver renames), then
        // communications-endpoint name (EC mode), then display name, then
        // system default. Returns (device, matched).
        let pick_input = |host: &cpal::Host| -> (Option<cpal::Device>, bool) {
            if !input_id.is_empty() {
                if let Ok(mut devices) = host.input_devices() {
                    if let Some(d) = devices.find(|d| {
                        d.id().map(|id| id.id() == input_id).unwrap_or(false)
                    }) {
                        return (Some(d), true);
                    }
                }
            }
            if let Some(cn) = &comms_in {
                if let Ok(mut devices) = host.input_devices() {
                    if let Some(d) = devices.find(|d| d.to_string() == *cn) {
                        return (Some(d), true);
                    }
                }
            }
            if !input_name.is_empty() {
                if let Ok(mut devices) = host.input_devices() {
                    if let Some(d) = devices.find(|d| d.to_string() == input_name) {
                        return (Some(d), true);
                    }
                }
            }
            (host.default_input_device(), input_name.is_empty() && input_id.is_empty())
        };
        let pick_output = |host: &cpal::Host| -> (Option<cpal::Device>, bool) {
            if !output_id.is_empty() {
                if let Ok(mut devices) = host.output_devices() {
                    if let Some(d) = devices.find(|d| {
                        d.id().map(|id| id.id() == output_id).unwrap_or(false)
                    }) {
                        return (Some(d), true);
                    }
                }
            }
            if let Some(cn) = &comms_out {
                if let Ok(mut devices) = host.output_devices() {
                    if let Some(d) = devices.find(|d| d.to_string() == *cn) {
                        return (Some(d), true);
                    }
                }
            }
            if !output_name.is_empty() {
                if let Ok(mut devices) = host.output_devices() {
                    if let Some(d) = devices.find(|d| d.to_string() == output_name) {
                        return (Some(d), true);
                    }
                }
            }
            (host.default_output_device(), output_name.is_empty() && output_id.is_empty())
        };
        let (in_device_opt, in_matched) = pick_input(&host);
        let (out_device_opt, out_matched) = pick_output(&host);
        if !in_matched && !input_name.is_empty() {
            let _ = self.out.send(VoiceEvent::Error(format!(
                "Saved input device '{input_name}' not found — using default"
            )));
        }
        if !out_matched && !output_name.is_empty() {
            let _ = self.out.send(VoiceEvent::Error(format!(
                "Saved output device '{output_name}' not found — using default"
            )));
        }
        let in_device = in_device_opt.ok_or_else(|| "No input device available".to_string())?;
        let out_device = out_device_opt.ok_or_else(|| "No output device available".to_string())?;

        let in_config = in_device
            .supported_input_configs()
            .ok()
            .and_then(|configs| pick_48k_config(configs))
            .or_else(|| in_device.default_input_config().ok())
            .ok_or_else(|| "No supported input configuration".to_string())?;
        let in_rate = in_config.sample_rate();
        let in_channels = in_config.channels() as usize;
        let in_format = in_config.sample_format();
        voice_log(&format!(
            "audio in device={in_device} rate={in_rate} channels={in_channels} format={in_format:?}"
        ));
        let mut mic_producer = mic_producer;
        // Raw stream with the device's declared sample format: the typed
        // build_input_stream(f32) helper forces F32 regardless of config,
        // which WASAPI may reject or deliver mismatched type data.
        let input_stream = in_device
            .build_input_stream_raw(
                in_config.config(),
                in_format,
                move |data: &cpal::Data, _| {
                    let interleaved: Vec<f32> = match data.sample_format() {
                        cpal::SampleFormat::F32 => data
                            .as_slice::<f32>()
                            .map(|s| s.to_vec())
                            .unwrap_or_default(),
                        cpal::SampleFormat::F64 => data
                            .as_slice::<f64>()
                            .map(|s| s.iter().map(|&x| x as f32).collect())
                            .unwrap_or_default(),
                        cpal::SampleFormat::I16 => data
                            .as_slice::<i16>()
                            .map(|s| s.iter().map(|&x| x as f32 / 32768.0).collect())
                            .unwrap_or_default(),
                        cpal::SampleFormat::U16 => data
                            .as_slice::<u16>()
                            .map(|s| {
                                s.iter()
                                    .map(|&x| (x as f32 - 32768.0) / 32768.0)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        cpal::SampleFormat::I32 => data
                            .as_slice::<i32>()
                            .map(|s| s.iter().map(|&x| x as f32 / 2147483648.0).collect())
                            .unwrap_or_default(),
                        cpal::SampleFormat::U32 => data
                            .as_slice::<u32>()
                            .map(|s| {
                                s.iter()
                                    .map(|&x| (x as f32 - 2147483648.0) / 2147483648.0)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        cpal::SampleFormat::U8 => data
                            .as_slice::<u8>()
                            .map(|s| s.iter().map(|&x| (x as f32 - 128.0) / 128.0).collect())
                            .unwrap_or_default(),
                        cpal::SampleFormat::I8 => data
                            .as_slice::<i8>()
                            .map(|s| s.iter().map(|&x| x as f32 / 128.0).collect())
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    };
                    if in_channels <= 1 {
                        mic_producer.push_slice(&interleaved);
                    } else {
                        let frames = interleaved.len() / in_channels.max(1);
                        let mut mono = vec![0f32; frames];
                        for i in 0..frames {
                            let mut sum = 0f32;
                            for ch in 0..in_channels {
                                sum += interleaved[i * in_channels + ch];
                            }
                            mono[i] = sum / in_channels as f32;
                        }
                        mic_producer.push_slice(&mono);
                    }
                },
                |err| {
                    voice_log(&format!("input stream error: {err}"));
                    eprintln!("[voice] input stream error: {err}")
                },
                None,
            )
            .map_err(|e| format!("Could not open microphone: {e}"))?;
        input_stream.play().map_err(|e| e.to_string())?;

        let out_config = out_device
            .supported_output_configs()
            .ok()
            .and_then(|configs| pick_48k_config(configs))
            .ok_or_else(|| "Output device does not support 48 kHz audio".to_string())?;
        let out_rate = out_config.sample_rate();
        let out_channels = out_config.channels() as usize;
        let out_format = out_config.sample_format();
        voice_log(&format!(
            "audio out device={out_device} rate={out_rate} channels={out_channels} format={out_format:?}"
        ));
        let mixer = self.mixer.clone();
        let volumes = self.volumes.clone();
        let deafened = self.deafened.clone();
        let mut scratch = vec![0f32; 4096];
        let output_stream = out_device
            .build_output_stream_raw(
                out_config.config(),
                out_format,
                move |data: &mut cpal::Data, _| {
                    let frames = data.len() / out_channels.max(1);
                    let is_deafened = deafened.load(Ordering::Relaxed);
                    let mut mix = vec![0f32; frames];
                    {
                        let mut rings = mixer.lock().unwrap();
                        let vols = volumes.lock().unwrap();
                        for (uid, consumer) in rings.iter_mut() {
                            let vol_key = uid.strip_prefix("screen-audio:").unwrap_or(uid);
                            let vol = if is_deafened {
                                0.0
                            } else {
                                vols.get(vol_key).copied().unwrap_or(1.0).clamp(0.0, 2.0)
                            };
                            if vol <= 0.0 {
                                continue;
                            }
                            let take = frames.min(scratch.len());
                            let n = consumer.pop_slice(&mut scratch[..take]);
                            for i in 0..n {
                                mix[i] += scratch[i] * vol;
                            }
                        }
                    }
                    match data.sample_format() {
                        cpal::SampleFormat::F32 => {
                            if let Some(out) = data.as_slice_mut::<f32>() {
                                for i in 0..frames {
                                    let s = mix[i].clamp(-1.0, 1.0);
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::F64 => {
                            if let Some(out) = data.as_slice_mut::<f64>() {
                                for i in 0..frames {
                                    let s = mix[i].clamp(-1.0, 1.0) as f64;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::I16 => {
                            if let Some(out) = data.as_slice_mut::<i16>() {
                                for i in 0..frames {
                                    let s = (mix[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::U16 => {
                            if let Some(out) = data.as_slice_mut::<u16>() {
                                for i in 0..frames {
                                    let s =
                                        (mix[i].clamp(-1.0, 1.0) * 32767.0 + 32768.0) as u16;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::I32 => {
                            if let Some(out) = data.as_slice_mut::<i32>() {
                                for i in 0..frames {
                                    let s =
                                        (mix[i].clamp(-1.0, 1.0) * 2147483647.0) as i32;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::U32 => {
                            if let Some(out) = data.as_slice_mut::<u32>() {
                                for i in 0..frames {
                                    let s = (mix[i].clamp(-1.0, 1.0) * 2147483647.0
                                        + 2147483648.0) as u32;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::U8 => {
                            if let Some(out) = data.as_slice_mut::<u8>() {
                                for i in 0..frames {
                                    let s = (mix[i].clamp(-1.0, 1.0) * 127.0 + 128.0) as u8;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        cpal::SampleFormat::I8 => {
                            if let Some(out) = data.as_slice_mut::<i8>() {
                                for i in 0..frames {
                                    let s = (mix[i].clamp(-1.0, 1.0) * 127.0) as i8;
                                    for ch in 0..out_channels {
                                        out[i * out_channels + ch] = s;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                },
                |err| {
                    voice_log(&format!("output stream error: {err}"));
                    eprintln!("[voice] output stream error: {err}")
                },
                None,
            )
            .map_err(|e| format!("Could not open speaker output: {e}"))?;
        output_stream.play().map_err(|e| e.to_string())?;

        self.input_stream = Some(Box::new(input_stream) as Box<dyn StreamTrait>);
        self.output_stream = Some(Box::new(output_stream) as Box<dyn StreamTrait>);
        Ok((in_rate, out_rate))
    }

    /// Tear down current audio streams/pump and rebuild with the chosen
    /// devices (used when the user switches devices mid-call). Peers and
    /// tracks are preserved; only capture/playback restart.
    fn restart_audio(&mut self) {
        if let Some(handle) = self.pump_handle.take() {
            handle.abort();
        }
        self.input_stream.take();
        self.output_stream.take();
        let input_name = self.input_device.clone();
        let output_name = self.output_device.clone();
        let (mic_producer, mic_consumer) = HeapRb::<f32>::new(48_000 * 2).split();
        match self.start_audio(
            mic_producer,
            &input_name,
            &output_name,
            &self.input_device_id.clone(),
            &self.output_device_id.clone(),
        ) {
            Ok((in_rate, _out_rate)) => {
                voice_log(&format!(
                    "audio restarted in='{input_name}' out='{output_name}' in_rate={in_rate}"
                ));
                self.pump_handle = Some(spawn_mic_pump(
                    mic_consumer,
                    in_rate,
                    self.muted.clone(),
                    self.deafened.clone(),
                    self.out.clone(),
                    self.writers.clone(),
                    self.connected_peers.clone(),
                    self.channel_id.clone(),
                    self.vad_threshold.clone(),
                    self.ptt_blocked.clone(),
                    self.denoise_enabled.clone(),
                    self.agc_enabled.clone(),
                ));
            }
            Err(e) => {
                voice_log(&format!("audio restart failed: {e}"));
                let _ = self.out.send(VoiceEvent::Error(format!(
                    "Audio device switch failed: {e}"
                )));
            }
        }
    }
}

fn pick_48k_config<I>(configs: I) -> Option<cpal::SupportedStreamConfig>
where
    I: Iterator<Item = cpal::SupportedStreamConfigRange>,
{
    let ranges: Vec<_> = configs.collect();
    // Prefer F32 ranges: WASAPI enumerates U8/I8 ranges first on this
    // machine, and 8-bit capture/playback is heavily quantized (and our
    // raw-stream conversion must still handle it as a fallback).
    for preferred in [
        cpal::SampleFormat::F32,
        cpal::SampleFormat::F64,
        cpal::SampleFormat::I32,
        cpal::SampleFormat::I16,
        cpal::SampleFormat::U16,
    ] {
        for range in &ranges {
            if range.sample_format() == preferred
                && range.min_sample_rate() <= 48_000
                && 48_000 <= range.max_sample_rate()
            {
                return Some(range.with_sample_rate(48_000));
            }
        }
    }
    for range in ranges {
        if range.min_sample_rate() <= 48_000 && 48_000 <= range.max_sample_rate() {
            return Some(range.with_sample_rate(48_000));
        }
    }
    None
}

/// True if the Annex B access unit contains an IDR NAL (type 5).
fn annexb_has_idr(data: &[u8]) -> bool {
    let mut i = 0;
    while i + 4 < data.len() {
        let sc_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 0 && data[i + 3] == 1 {
            Some(4)
        } else if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            Some(3)
        } else {
            None
        };
        if let Some(sc) = sc_len {
            let nal = data[i + sc];
            if nal & 0x1F == 5 {
                return true;
            }
            i += sc + 1;
        } else {
            i += 1;
        }
    }
    false
}

async fn run_loop(
    mut cmd_rx: mpsc::UnboundedReceiver<VoiceCommand>,
    out: mpsc::UnboundedSender<VoiceEvent>,
) {
    let mut service = VoiceService::new(out.clone());
    loop {
        let Some(cmd) = cmd_rx.recv().await else {
            break;
        };
        match cmd {
            VoiceCommand::Close => break,
            VoiceCommand::Join {
                channel_id,
                self_id,
                peer_ids,
            } => {
                voice_log(&format!(
                    "join channel={channel_id} self={self_id} peers={peer_ids:?}"
                ));
                service.leave_all().await;
                service.channel_id = channel_id;
                service.self_id = self_id;
                service.muted.store(false, Ordering::Relaxed);

                let (mic_producer, mic_consumer) = HeapRb::<f32>::new(48_000 * 2).split();
                let in_name = service.input_device.clone();
                let out_name = service.output_device.clone();
                match service.start_audio(
                    mic_producer,
                    &in_name,
                    &out_name,
                    &service.input_device_id.clone(),
                    &service.output_device_id.clone(),
                ) {
                    Ok((in_rate, out_rate)) => {
                        voice_log(&format!(
                            "audio started in_rate={in_rate} out_rate={out_rate}"
                        ));
                        service.pump_handle = Some(spawn_mic_pump(
                            mic_consumer,
                            in_rate,
                            service.muted.clone(),
                            service.deafened.clone(),
                            out.clone(),
                            service.writers.clone(),
                            service.connected_peers.clone(),
                            service.channel_id.clone(),
                            service.vad_threshold.clone(),
                            service.ptt_blocked.clone(),
                            service.denoise_enabled.clone(),
                            service.agc_enabled.clone(),
                        ));
                    }
                    Err(e) => {
                        voice_log(&format!("audio start failed: {e}"));
                        let _ = out.send(VoiceEvent::Error(e));
                        continue;
                    }
                }

                for peer_id in peer_ids {
                    if peer_id == service.self_id {
                        continue;
                    }
                    let offer = should_offer(&service.self_id, &peer_id);
                    if let Err(e) = service.create_peer(&peer_id, offer).await {
                        let _ = out.send(VoiceEvent::Error(format!(
                            "Voice connection failed: {e}"
                        )));
                    }
                }
            }
            VoiceCommand::PeerJoined { user_id } => {
                if !service.self_id.is_empty() {
                    let offer = should_offer(&service.self_id, &user_id);
                    if let Err(e) = service.create_peer(&user_id, offer).await {
                        voice_log(&format!("[{user_id}] create_peer on join failed: {e}"));
                    }
                }
            }
            VoiceCommand::PeerLeft { user_id } => {
                service.close_peer(&user_id).await;
            }
            VoiceCommand::SyncPeers { peer_ids } => {
                let wanted: std::collections::HashSet<String> =
                    peer_ids.into_iter().filter(|id| *id != service.self_id).collect();
                let existing: Vec<String> = service.peers.keys().cloned().collect();
                for id in existing {
                    // Screen peers are managed by watch events, not voice sync.
                    if id.starts_with("screen-") {
                        continue;
                    }
                    if !wanted.contains(&id) {
                        service.close_peer(&id).await;
                    }
                }
                for id in wanted {
                    if !service.peers.contains_key(&id) {
                        let offer = should_offer(&service.self_id, &id);
                        if let Err(e) = service.create_peer(&id, offer).await {
                            voice_log(&format!("[{id}] create_peer on sync failed: {e}"));
                        }
                    }
                }
            }
            VoiceCommand::Signal { event, payload } => {
                service.handle_signal(&event, payload).await;
            }
            VoiceCommand::RelayAudio {
                user_id,
                data,
                sample_rate,
                channels,
            } => {
                service.handle_relay_audio(&user_id, &data, sample_rate, channels);
            }
            VoiceCommand::RelayScreenFrame { user_id, kind, data } => {
                if service.watched_users.contains(&user_id) {
                    let announce = service.relay_screen_announced.insert(user_id.clone());
                    service.start_screen_decoder_pump();
                    if let Some(tx) = service.screen_recv_tx.lock().unwrap().clone() {
                        let _ = tx.send((user_id.clone(), kind.clone(), data));
                    }
                    if announce {
                        let _ = out.send(VoiceEvent::PeerTransport {
                            user_id: user_id.clone(),
                            stream_kind: "screen".to_string(),
                            transport: "relay".to_string(),
                        });
                    }
                }
            }
            VoiceCommand::SetMuted(muted) => {
                service.muted.store(muted, Ordering::Relaxed);
            }
            VoiceCommand::SetDeafened(deafened) => {
                service.deafened.store(deafened, Ordering::Relaxed);
            }
            VoiceCommand::SetUserVolume(user_id, volume) => {
                service
                    .volumes
                    .lock()
                    .unwrap()
                    .insert(user_id, volume.clamp(0.0, 2.0));
            }
            VoiceCommand::SetIceServers(servers) => {
                voice_log(&format!("ice servers updated: {} entries", servers.len()));
                service.ice_servers = servers;
            }
            VoiceCommand::SetVadThreshold(threshold) => {
                service
                    .vad_threshold
                    .store(threshold.clamp(0.001, 0.5).to_bits(), Ordering::Relaxed);
            }
            VoiceCommand::SetPttBlocked(blocked) => {
                service.ptt_blocked.store(blocked, Ordering::Relaxed);
            }
            VoiceCommand::SetPttGlobalHook { enabled, key } => {
                service.ptt_hook_enabled.store(enabled, Ordering::Relaxed);
                service.ptt_hook_vk.store(ptt_key_vk(&key).unwrap_or(0), Ordering::Relaxed);
                if enabled {
                    if ptt_key_vk(&key).is_some() {
                        service.ensure_ptt_hook();
                    } else {
                        voice_log(&format!(
                            "ptt key '{key}' unsupported for global hook (in-app only)"
                        ));
                    }
                } else {
                    service.stop_ptt_hook();
                }
            }
            VoiceCommand::SetCommsDevices(enabled) => {
                service.comms_devices.store(enabled, Ordering::Relaxed);
            }
            VoiceCommand::SetDenoiseEnabled(enabled) => {
                service.denoise_enabled.store(enabled, Ordering::Relaxed);
            }
            VoiceCommand::SetAgcEnabled(enabled) => {
                service.agc_enabled.store(enabled, Ordering::Relaxed);
            }
            VoiceCommand::SetDevices {
                input,
                output,
                input_id,
                output_id,
            } => {
                service.input_device = input;
                service.output_device = output;
                service.input_device_id = input_id;
                service.output_device_id = output_id;
                if !service.channel_id.is_empty() {
                    service.restart_audio();
                }
            }
            VoiceCommand::SetStreamSettings {
                width,
                height,
                fps,
                bitrate_kbps,
                source,
            } => {
                service.stream_width = width.max(16);
                service.stream_height = height.max(16);
                service.stream_fps = fps.clamp(1, 120);
                service.stream_bitrate_kbps = bitrate_kbps;
                service.stream_source = source;
                voice_log(&format!(
                    "stream settings updated: {}x{} fps={} kbps={} source={}",
                    service.stream_width,
                    service.stream_height,
                    service.stream_fps,
                    service.stream_bitrate_kbps,
                    source
                ));
                // Live mid-stream application: bump version (encode thread
                // recreates its encoder) and restart helper capture if any.
                service
                    .stream_live_w
                    .store(service.stream_width, Ordering::Relaxed);
                service
                    .stream_live_h
                    .store(service.stream_height, Ordering::Relaxed);
                service
                    .stream_live_fps
                    .store(service.stream_fps, Ordering::Relaxed);
                service
                    .stream_live_bitrate
                    .store(service.stream_bitrate_kbps, Ordering::Relaxed);
                service.stream_live_source.store(source, Ordering::Relaxed);
                service
                    .stream_params_version
                    .fetch_add(1, Ordering::Relaxed);
                if service.screen_sharing {
                    if let Some(client) = service.media_client.as_ref() {
                        let src_json = match &service.share_source {
                            Some(crate::services::screen::CaptureSource::Display(i)) => {
                                json!({ "kind": "display", "index": i })
                            }
                            Some(crate::services::screen::CaptureSource::Window(t)) => {
                                json!({ "kind": "window", "title": t })
                            }
                            None => Value::Null,
                        };
                        let _ = client.restart_capture(
                            src_json,
                            service.stream_width,
                            service.stream_height,
                            service.stream_fps,
                            service.stream_bitrate_kbps,
                            &service.encoder_preference.lock().unwrap().clone(),
                        );
                    }
                }
            }
            VoiceCommand::SetSystemAudio(enabled) => {
                service.system_audio_on.store(enabled, Ordering::Relaxed);
                if service.screen_sharing {
                    if enabled {
                        service.start_sysaudio();
                    } else {
                        service.stop_sysaudio();
                    }
                }
            }
            VoiceCommand::StartScreenShare {
                source,
                system_audio,
            } => {
                if let Err(e) = service.start_screen_share(source, system_audio).await {
                    voice_log(&format!("start_screen_share failed: {e}"));
                    let _ = out.send(VoiceEvent::Error(format!(
                        "Screen share failed: {e}"
                    )));
                }
            }
            VoiceCommand::SetEncoderPreference(pref) => {
                *service.encoder_preference.lock().unwrap() = pref;
            }
            VoiceCommand::StopScreenShare => {
                voice_log("screen share stop requested");
                service.stop_screen_share().await;
            }
            VoiceCommand::ScreenWatcherJoined { user_id } => {
                voice_log(&format!("screen watcher joined: {user_id}"));
                if service.screen_sharing {
                    if let Err(e) = service.create_screen_peer(&user_id).await {
                        voice_log(&format!("[screen:{user_id}] create failed: {e}"));
                    }
                }
                if service.camera_sharing {
                    if let Err(e) = service.create_camera_peer(&user_id).await {
                        voice_log(&format!("[camera:{user_id}] create failed: {e}"));
                    }
                }
            }
            VoiceCommand::StartCamera { device, mirror } => {
                if let Err(e) = service.start_camera_share(device, mirror).await {
                    voice_log(&format!("start_camera_share failed: {e}"));
                    let _ = out.send(VoiceEvent::Error(format!(
                        "Camera failed to start: {e}"
                    )));
                }
            }
            VoiceCommand::StartRecording => {
                service.start_recording();
            }
            VoiceCommand::StopRecording => {
                service.stop_recording();
            }
            VoiceCommand::StopCamera => {
                voice_log("camera stop requested");
                service.stop_camera_share().await;
            }
            VoiceCommand::ScreenWatcherLeft { user_id } => {
                voice_log(&format!("screen watcher left: {user_id}"));
                service.close_screen_peer(&user_id).await;
            }
            VoiceCommand::RelayScreenAudio {
                user_id,
                data,
                codec_opus,
                sample_rate,
                channels,
            } => {
                service.handle_relay_screen_audio(
                    &user_id,
                    &data,
                    codec_opus,
                    sample_rate,
                    channels,
                );
            }
            VoiceCommand::DropRelayScreenAudio { user_id } => {
                service.relay_screen_decoders.remove(&user_id);
                service.relay_screen_producers.remove(&user_id);
                service.relay_screen_audio_logged.remove(&user_id);
                service
                    .mixer
                    .lock()
                    .unwrap()
                    .remove(&format!("screen-audio:{user_id}"));
            }
            VoiceCommand::RelayWatcherJoined { user_id } => {
                voice_log(&format!("relay watcher joined: {user_id}"));
                service.relay_watchers.lock().unwrap().insert(user_id);
                // A mid-stream relay joiner has no decodable reference
                // until the next IDR; force one now.
                service
                    .screen_force_keyframe
                    .store(true, Ordering::Relaxed);
            }
            VoiceCommand::ForceScreenKeyframe => {
                service
                    .screen_force_keyframe
                    .store(true, Ordering::Relaxed);
            }
            VoiceCommand::RelayWatcherLeft { user_id } => {
                voice_log(&format!("relay watcher left: {user_id}"));
                service.relay_watchers.lock().unwrap().remove(&user_id);
            }
            VoiceCommand::CloseScreenPeer { user_id } => {
                service.close_screen_peer(&user_id).await;
            }
            VoiceCommand::Leave => {
                service.leave_all().await;
                let _ = out.send(VoiceEvent::Left);
            }
        }
    }
    let _ = out.send(VoiceEvent::Left);
}

fn spawn_mic_pump(
    mut consumer: ringbuf::HeapCons<f32>,
    in_rate: u32,
    muted: Arc<AtomicBool>,
    deafened: Arc<AtomicBool>,
    out: mpsc::UnboundedSender<VoiceEvent>,
    writers: Arc<Mutex<HashMap<String, TrackWriter>>>,
    connected: Arc<Mutex<HashSet<String>>>,
    channel_id: String,
    vad_threshold: Arc<AtomicU32>,
    ptt_blocked: Arc<AtomicBool>,
    denoise_enabled: Arc<AtomicBool>,
    agc_enabled: Arc<AtomicBool>,
) -> tokio::task::AbortHandle {
    tokio::spawn(async move {
        use ringbuf::traits::Consumer as _;
        let mut encoder = match opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip) {
            Ok(e) => e,
            Err(err) => {
                voice_log(&format!("opus encoder create failed: {err:?}"));
                return;
            }
        };
        // Explicit voice Opus config: 32kbps + inband FEC. DTX stays OFF
        // while the VAD gate below exists (double gating clips onsets).
        let _ = encoder.set_bitrate(opus::Bitrate::Bits(32_000));
        let _ = encoder.set_inband_fec(true);
        let _ = encoder.set_dtx(false);
        let mut fx = crate::services::audiofx::MicProcessor::new();
        let mut below_frames: u32 = 0;
        let mut first_frame_logged = false;
        let mut write_errors_logged = 0u32;
        let mut relay_hangover: u32 = 0;
        let mut relay_announced: HashSet<String> = HashSet::new();
        let mut acc: Vec<f32> = Vec::with_capacity(8192);
        let mut frac: f64 = 0.0;
        let ratio = in_rate as f64 / 48_000.0;
        let mut speaking = false;
        let mut last_level = Instant::now();
        loop {
            let mut chunk = [0f32; 4096];
            let n = consumer.pop_slice(&mut chunk);
            if n > 0 {
                acc.extend_from_slice(&chunk[..n]);
            }
            let mut produced_any = false;
            while (acc.len() as f64 - 1.0 - frac) >= ratio * 960.0 {
                // Linear-interpolate one 20ms 48kHz mono frame
                let mut frame = [0f32; 960];
                for i in 0..960 {
                    let src = frac + i as f64 * ratio;
                    let i0 = src.floor() as usize;
                    let f = (src - i0 as f64) as f32;
                    frame[i] = acc[i0] * (1.0 - f) + acc[i0 + 1] * f;
                }
                frac += 960.0 * ratio;
                let consumed = frac.floor() as usize;
                acc.drain(..consumed);
                frac -= consumed as f64;
                produced_any = true;
                // Denoise/AGC after resample (always 48k), before VAD.
                fx.set_flags(
                    denoise_enabled.load(Ordering::Relaxed),
                    agc_enabled.load(Ordering::Relaxed),
                );
                fx.process_frame(&mut frame);
                let energy: f32 = frame.iter().map(|s| s * s).sum();

                let is_muted = muted.load(Ordering::Relaxed)
                    || deafened.load(Ordering::Relaxed)
                    || ptt_blocked.load(Ordering::Relaxed);
                let rms = (energy / 960.0).sqrt();
                let threshold =
                    f32::from_bits(vad_threshold.load(Ordering::Relaxed)).clamp(0.001, 0.5);
                // VAD hysteresis: ON above threshold, OFF only after
                // ~240ms below it (12 frames) so the ring doesn't flicker.
                if is_muted {
                    below_frames = 0;
                    if speaking {
                        speaking = false;
                        let _ = out.send(VoiceEvent::LocalSpeaking(false));
                    }
                } else if rms > threshold {
                    below_frames = 0;
                    if !speaking {
                        speaking = true;
                        let _ = out.send(VoiceEvent::LocalSpeaking(true));
                    }
                } else if speaking {
                    below_frames += 1;
                    if below_frames >= 12 {
                        below_frames = 0;
                        speaking = false;
                        let _ = out.send(VoiceEvent::LocalSpeaking(false));
                    }
                }
                // Live meter level (throttled to ~10 Hz) for settings UI.
                if last_level.elapsed() >= Duration::from_millis(100) {
                    last_level = Instant::now();
                    let _ = out.send(VoiceEvent::LocalLevel(
                        (rms * 6.0).clamp(0.0, 1.0),
                    ));
                }
                if is_muted {
                    continue;
                }
                // Mono Opus end-to-end (mic is mono; half the uplink of
                // the old duplicated-stereo encode).
                let mut encoded = vec![0u8; 4096];
                match encoder.encode_float(&frame, &mut encoded) {
                    Ok(n) => {
                        encoded.truncate(n);
                        if !first_frame_logged {
                            first_frame_logged = true;
                            voice_log(&format!(
                                "mic first frame encoded bytes={n} rms={rms:.4} writers={}",
                                writers.lock().unwrap().len()
                            ));
                        }
                        let mut sample = Sample::new(Instant::now());
                        sample.data = bytes::Bytes::copy_from_slice(&encoded);
                        sample.duration = Duration::from_millis(20);
                        if rms > threshold * 0.5 {
                            relay_hangover = 50;
                        } else if relay_hangover > 0 {
                            relay_hangover -= 1;
                        }
                        let targets: Vec<(String, TrackWriter)> = {
                            let map = writers.lock().unwrap();
                            map.iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect()
                        };
                        for (peer_id, w) in targets {
                            let pt = w.payload_type.lock().unwrap().unwrap_or(111);
                            if let Err(e) = w.track.write_sample(w.ssrc, pt, &sample, &[]).await {
                                if write_errors_logged < 5 {
                                    write_errors_logged += 1;
                                    voice_log(&format!(
                                        "mic write_sample failed (pt={pt}): {e}"
                                    ));
                                }
                            }
                            // Relay fallback: mirror web clients, which relay
                            // Opus over the socket when ICE cannot connect.
                            // The web receiver ignores relay once its p2p
                            // connection is up, so this is safe to always send
                            // (speech-gated with hangover to save bandwidth).
                            if relay_hangover > 0
                                && !connected.lock().unwrap().contains(&peer_id)
                            {
                                if relay_announced.insert(peer_id.clone()) {
                                    let _ = out.send(VoiceEvent::PeerTransport {
                                        user_id: peer_id.clone(),
                                        stream_kind: "voice".to_string(),
                                        transport: "relay".to_string(),
                                    });
                                }
                                let ts = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(0);
                                let _ = out.send(VoiceEvent::SignalOut {
                                    event: "relay:voice".to_string(),
                                    payload: json!({
                                        "toUserId": peer_id,
                                        "channelId": channel_id,
                                        "pcm": encoded.clone(),
                                        "sampleRate": 48000,
                                        "channels": 1,
                                        "codec": "opus",
                                        "timestamp": ts
                                    }),
                                });
                            }
                        }
                    }
                    Err(e) => {
                        if write_errors_logged < 5 {
                            write_errors_logged += 1;
                            voice_log(&format!("opus encode failed: {e:?}"));
                        }
                    }
                }
            }
            if !produced_any {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    })
    .abort_handle()
}

/// Connect the voice service. Returns the command sender; events arrive on
/// `events`. The service thread owns the Tokio runtime and all audio/WebRTC.
/// Map a configured PTT key name to a virtual-key code.
/// Supports single alphanumeric chars ("v", "B", "5") and common names
/// ("Space", "Shift", "Ctrl", "Alt", "F1".."F12"). None = unsupported.
pub fn ptt_key_vk(key: &str) -> Option<u32> {
    let k = key.trim().to_lowercase();
    match k.as_str() {
        "space" => Some(0x20),
        "shift" => Some(0x10),
        "ctrl" | "control" => Some(0x11),
        "alt" => Some(0x12),
        _ => {
            if k.len() == 1 {
                let c = k.chars().next().unwrap().to_ascii_uppercase();
                if c.is_ascii_alphanumeric() {
                    Some(c as u32)
                } else {
                    None
                }
            } else if let Some(num) = k.strip_prefix('f') {
                match num.parse::<u32>() {
                    Ok(n @ 1..=12) => Some(0x6F + n),
                    _ => None,
                }
            } else {
                None
            }
        }
    }
}

thread_local! {
    static PTT_HOOK_STATE: std::cell::RefCell<
        Option<(Arc<AtomicBool>, Arc<AtomicU32>, Arc<AtomicBool>)>,
    > = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn ptt_hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if code >= 0 {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            PTT_HOOK_STATE.with(|s| {
                if let Some((enabled, vk, blocked)) = s.borrow().as_ref() {
                    let want = vk.load(Ordering::Relaxed);
                    if enabled.load(Ordering::Relaxed) && want != 0 && kb.vkCode == want {
                        match wparam.0 as u32 {
                            x if x == WM_KEYDOWN || x == WM_SYSKEYDOWN => {
                                blocked.store(false, Ordering::Relaxed);
                            }
                            x if x == WM_KEYUP || x == WM_SYSKEYUP => {
                                blocked.store(true, Ordering::Relaxed);
                            }
                            _ => {}
                        }
                    }
                }
            });
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

impl VoiceService {
    fn ensure_ptt_hook(&mut self) {
        if self.ptt_hook_thread.is_some() {
            return;
        }
        let blocked = self.ptt_blocked.clone();
        let enabled = self.ptt_hook_enabled.clone();
        let vk = self.ptt_hook_vk.clone();
        let (tid_tx, tid_rx) = std::sync::mpsc::channel::<u32>();
        let handle = std::thread::spawn(move || {
            use windows::Win32::System::Threading::GetCurrentThreadId;
            use windows::Win32::UI::WindowsAndMessaging::*;
            PTT_HOOK_STATE.with(|s| {
                *s.borrow_mut() = Some((enabled, vk, blocked));
            });
            unsafe {
                let _ = tid_tx.send(GetCurrentThreadId());
                // Low-level hooks are global with thread id 0 and do not
                // require a DLL module handle.
                match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ptt_hook_proc), None, 0) {
                    Ok(hook) => {
                        voice_log("ptt global hook installed");
                        let mut msg = MSG::default();
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        let _ = UnhookWindowsHookEx(hook);
                    }
                    Err(e) => {
                        voice_log(&format!(
                            "ptt global hook install failed (in-app PTT only): {e}"
                        ));
                    }
                }
            }
            PTT_HOOK_STATE.with(|s| {
                *s.borrow_mut() = None;
            });
        });
        let tid = tid_rx.recv().unwrap_or(0);
        self.ptt_hook_thread = Some((handle, tid));
    }

    fn stop_ptt_hook(&mut self) {
        if let Some((handle, tid)) = self.ptt_hook_thread.take() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                    tid,
                    windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                    windows::Win32::Foundation::WPARAM(0),
                    windows::Win32::Foundation::LPARAM(0),
                );
            }
            let _ = handle.join();
        }
    }
}

pub fn connect_voice(
    events: mpsc::UnboundedSender<VoiceEvent>,
) -> mpsc::UnboundedSender<VoiceCommand> {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<VoiceCommand>();
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(_) => return,
        };
        runtime.block_on(run_loop(cmd_rx, events));
    });
    cmd_tx
}

#[cfg(test)]
mod ptt_tests {
    use super::ptt_key_vk;

    #[test]
    fn vk_mapping() {
        assert_eq!(ptt_key_vk("v"), Some(0x56));
        assert_eq!(ptt_key_vk("V"), Some(0x56));
        assert_eq!(ptt_key_vk("5"), Some(0x35));
        assert_eq!(ptt_key_vk("Space"), Some(0x20));
        assert_eq!(ptt_key_vk("shift"), Some(0x10));
        assert_eq!(ptt_key_vk("Ctrl"), Some(0x11));
        assert_eq!(ptt_key_vk("F5"), Some(0x74));
        assert_eq!(ptt_key_vk("F13"), None);
        assert_eq!(ptt_key_vk(""), None);
        assert_eq!(ptt_key_vk("!"), None);
        assert_eq!(ptt_key_vk("arrowup"), None);
    }
}
