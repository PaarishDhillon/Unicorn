//! Voice engine: cpal microphone capture + speaker playback, Opus
//! encode/decode, and one `webrtc` PeerConnection per remote participant.
//!
//! A dedicated thread owns a Tokio runtime and all WebRTC/audio state;
//! the UI drives it with `VoiceCommand`s and receives `VoiceEvent`s.
//! Signaling (SDP/ICE) is forwarded to/from the UI, which relays it over
//! the plain-WebSocket transport — this service never touches the network
//! socket itself beyond the peer connections' own UDP sockets.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceServer, RTCPeerConnectionIceEvent,
    RTCSessionDescription,
};
use rtc::media::Sample;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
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
    Leave,
    Close,
}

pub enum VoiceEvent {
    SignalOut {
        event: String,
        payload: Value,
    },
    LocalSpeaking(bool),
    RemoteSpeaking {
        user_id: String,
        speaking: bool,
    },
    Error(String),
    Left,
}

type MixerRings = Arc<Mutex<HashMap<String, ringbuf::HeapCons<f32>>>>;
type Volumes = Arc<Mutex<HashMap<String, f32>>>;

struct PcHandler {
    peer_id: String,
    channel_id: String,
    out: mpsc::UnboundedSender<VoiceEvent>,
    mixer: MixerRings,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for PcHandler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let _ = self.out.send(VoiceEvent::SignalOut {
            event: "rtc:ice-candidate".to_string(),
            payload: json!({
                "toUserId": self.peer_id,
                "channelId": self.channel_id,
                "streamKind": "voice",
                "candidate": {
                    "candidate": event.candidate,
                    "sdpMid": null,
                    "sdpMLineIndex": null
                }
            }),
        });
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        if track.kind().await != RtpCodecKind::Audio {
            return;
        }
        let (producer, consumer) = HeapRb::<f32>::new(48_000 * 2).split();
        self.mixer
            .lock()
            .unwrap()
            .insert(self.peer_id.clone(), consumer);
        let peer_id = self.peer_id.clone();
        let out = self.out.clone();
        tokio::spawn(async move {
            let mut decoder = match opus::Decoder::new(48_000, opus::Channels::Stereo) {
                Ok(d) => d,
                Err(_) => return,
            };
            let mut producer = producer;
            let mut pcm = vec![0f32; 1920];
            let mut speaking = false;
            while let Some(event) = track.poll().await {
                match event {
                    TrackRemoteEvent::OnRtpPacket(pkt) => {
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
                                let _ = out.send(VoiceEvent::RemoteSpeaking {
                                    user_id: peer_id.clone(),
                                    speaking,
                                });
                            }
                            producer.push_slice(&mono[..frames.min(960)]);
                        }
                    }
                    TrackRemoteEvent::OnEnded => break,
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
}

fn parse_opus_payload_type(sdp: &str) -> Option<u8> {
    for line in sdp.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("a=rtpmap:") {
            let mut parts = rest.splitn(2, ' ');
            if let (Some(pt), Some(desc)) = (parts.next(), parts.next()) {
                if desc.to_lowercase().starts_with("opus") {
                    return pt.parse::<u8>().ok();
                }
            }
        }
    }
    None
}

fn make_audio_track(ssrc: u32) -> Result<TrackLocalStaticSample, String> {
    let codec = RTCRtpCodec {
        mime_type: "audio/opus".to_string(),
        clock_rate: 48000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_string(),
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
        let handler = Arc::new(PcHandler {
            peer_id: peer_id.to_string(),
            channel_id: self.channel_id.clone(),
            out: self.out.clone(),
            mixer: self.mixer.clone(),
        });
        let mut media_engine = MediaEngine::default();
        media_engine
            .register_default_codecs()
            .map_err(|e| e.to_string())?;
        let config = RTCConfigurationBuilder::default()
            .with_ice_servers(vec![RTCIceServer {
                urls: vec![
                    "stun:stun.l.google.com:19302".to_string(),
                    "stun:stun1.l.google.com:19302".to_string(),
                    "stun:stun.cloudflare.com:3478".to_string(),
                ],
                ..Default::default()
            }])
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
        self.peers.insert(
            peer_id.to_string(),
            PeerConn {
                pc: pc.clone(),
                payload_type,
                pending_ice: Vec::new(),
                remote_description_set: false,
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
            return;
        }
        match event {
            "rtc:offer" => {
                let sdp = payload
                    .get("sdp")
                    .and_then(|v| v.get("sdp"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if self.create_peer(&peer_id, false).await.is_err() {
                    return;
                }
                let desc = match RTCSessionDescription::offer(sdp) {
                    Ok(d) => d,
                    Err(_) => return,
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
                    if pc.set_remote_description(desc).await.is_err() {
                        return;
                    }
                    if let Some(peer) = self.peers.get_mut(&peer_id) {
                        peer.remote_description_set = true;
                    }
                    let answer = match pc.create_answer(None).await {
                        Ok(a) => a,
                        Err(_) => return,
                    };
                    let sdp = answer.sdp.clone();
                    if pc.set_local_description(answer).await.is_err() {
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
                let desc = match RTCSessionDescription::answer(sdp) {
                    Ok(d) => d,
                    Err(_) => return,
                };
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    peer.remote_description_set = true;
                }
                if let Some(peer) = self.peers.get(&peer_id) {
                    let _ = peer.pc.set_remote_description(desc).await;
                }
                self.flush_pending_ice(&peer_id).await;
            }
            "rtc:ice-candidate" => {
                let cand = payload.get("candidate").cloned().unwrap_or(Value::Null);
                let init = RTCIceCandidateInit {
                    candidate: cand.get("candidate").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    sdp_mid: cand.get("sdpMid").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    sdp_mline_index: cand
                        .get("sdpMLineIndex")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u16),
                    ..Default::default()
                };
                if let Some(peer) = self.peers.get_mut(&peer_id) {
                    if peer.remote_description_set {
                        let pc = peer.pc.clone();
                        tokio::spawn(async move {
                            let _ = pc.add_ice_candidate(init).await;
                        });
                    } else {
                        peer.pending_ice.push(init);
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
        let pc = peer.pc.clone();
        for init in pending {
            let _ = pc.add_ice_candidate(init).await;
        }
    }

    async fn close_peer(&mut self, peer_id: &str) {
        if let Some(peer) = self.peers.remove(peer_id) {
            let _ = peer.pc.close().await;
        }
        self.writers.lock().unwrap().remove(peer_id);
        self.mixer.lock().unwrap().remove(peer_id);
    }

    async fn leave_all(&mut self) {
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
        self.channel_id.clear();
    }

    fn start_audio(&mut self, mic_producer: ringbuf::HeapProd<f32>) -> Result<(u32, u32), String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

        let host = cpal::default_host();
        let in_device = host
            .default_input_device()
            .ok_or_else(|| "No input device available".to_string())?;
        let out_device = host
            .default_output_device()
            .ok_or_else(|| "No output device available".to_string())?;

        let in_config = in_device
            .supported_input_configs()
            .ok()
            .and_then(|configs| pick_48k_config(configs))
            .or_else(|| in_device.default_input_config().ok())
            .ok_or_else(|| "No supported input configuration".to_string())?;
        let in_rate = in_config.sample_rate();
        let in_channels = in_config.channels() as usize;
        let mut mic_producer = mic_producer;
        let input_stream = in_device
            .build_input_stream(
                in_config.config(),
                move |data: &[f32], _| {
                    if in_channels <= 1 {
                        mic_producer.push_slice(data);
                    } else {
                        let mut mono = [0f32; 4096];
                        let frames = (data.len() / in_channels).min(mono.len());
                        for i in 0..frames {
                            let mut sum = 0f32;
                            for ch in 0..in_channels {
                                sum += data[i * in_channels + ch];
                            }
                            mono[i] = sum / in_channels as f32;
                        }
                        mic_producer.push_slice(&mono[..frames]);
                    }
                },
                |err| eprintln!("[voice] input stream error: {err}"),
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
        let mixer = self.mixer.clone();
        let volumes = self.volumes.clone();
        let deafened = self.deafened.clone();
        let mut scratch = vec![0f32; 4096];
        let output_stream = out_device
            .build_output_stream(
                out_config.config(),
                move |data: &mut [f32], _| {
                    let frames = data.len() / out_channels.max(1);
                    let is_deafened = deafened.load(Ordering::Relaxed);
                    let mut mix = vec![0f32; frames];
                    {
                        let mut rings = mixer.lock().unwrap();
                        let vols = volumes.lock().unwrap();
                        for (uid, consumer) in rings.iter_mut() {
                            let vol = if is_deafened {
                                0.0
                            } else {
                                vols.get(uid).copied().unwrap_or(1.0).clamp(0.0, 2.0)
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
                    for i in 0..frames {
                        let s = mix[i].clamp(-1.0, 1.0);
                        for ch in 0..out_channels {
                            data[i * out_channels + ch] = s;
                        }
                    }
                },
                |err| eprintln!("[voice] output stream error: {err}"),
                None,
            )
            .map_err(|e| format!("Could not open speaker output: {e}"))?;
        output_stream.play().map_err(|e| e.to_string())?;

        self.input_stream = Some(Box::new(input_stream) as Box<dyn StreamTrait>);
        self.output_stream = Some(Box::new(output_stream) as Box<dyn StreamTrait>);
        Ok((in_rate, out_rate))
    }
}

fn pick_48k_config<I>(configs: I) -> Option<cpal::SupportedStreamConfig>
where
    I: Iterator<Item = cpal::SupportedStreamConfigRange>,
{
    for range in configs {
        if range.min_sample_rate() <= 48_000 && 48_000 <= range.max_sample_rate() {
            return Some(range.with_sample_rate(48_000));
        }
    }
    None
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
                service.leave_all().await;
                service.channel_id = channel_id;
                service.self_id = self_id;
                service.muted.store(false, Ordering::Relaxed);

                let (mic_producer, mic_consumer) = HeapRb::<f32>::new(48_000 * 2).split();
                match service.start_audio(mic_producer) {
                    Ok((in_rate, _out_rate)) => {
                        service.pump_handle = Some(spawn_mic_pump(
                            mic_consumer,
                            in_rate,
                            service.muted.clone(),
                            service.deafened.clone(),
                            out.clone(),
                            service.writers.clone(),
                        ));
                    }
                    Err(e) => {
                        let _ = out.send(VoiceEvent::Error(e));
                        continue;
                    }
                }

                for peer_id in peer_ids {
                    if peer_id == service.self_id {
                        continue;
                    }
                    if let Err(e) = service.create_peer(&peer_id, true).await {
                        let _ = out.send(VoiceEvent::Error(format!(
                            "Voice connection failed: {e}"
                        )));
                    }
                }
            }
            VoiceCommand::PeerJoined { user_id } => {
                if !service.self_id.is_empty() {
                    let _ = service.create_peer(&user_id, false).await;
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
                    if !wanted.contains(&id) {
                        service.close_peer(&id).await;
                    }
                }
                for id in wanted {
                    if !service.peers.contains_key(&id) {
                        let _ = service.create_peer(&id, false).await;
                    }
                }
            }
            VoiceCommand::Signal { event, payload } => {
                service.handle_signal(&event, payload).await;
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
) -> tokio::task::AbortHandle {
    tokio::spawn(async move {
        use ringbuf::traits::Consumer as _;
        let mut encoder = match opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Voip) {
            Ok(e) => e,
            Err(_) => return,
        };
        let mut acc: Vec<f32> = Vec::with_capacity(8192);
        let mut frac: f64 = 0.0;
        let ratio = in_rate as f64 / 48_000.0;
        let mut speaking = false;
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
                let mut energy = 0f32;
                for i in 0..960 {
                    let src = frac + i as f64 * ratio;
                    let i0 = src.floor() as usize;
                    let f = (src - i0 as f64) as f32;
                    let s = acc[i0] * (1.0 - f) + acc[i0 + 1] * f;
                    frame[i] = s;
                    energy += s * s;
                }
                frac += 960.0 * ratio;
                let consumed = frac.floor() as usize;
                acc.drain(..consumed);
                frac -= consumed as f64;
                produced_any = true;

                let is_muted = muted.load(Ordering::Relaxed) || deafened.load(Ordering::Relaxed);
                let rms = (energy / 960.0).sqrt();
                let now_speaking = !is_muted && rms > 0.02;
                if now_speaking != speaking {
                    speaking = now_speaking;
                    let _ = out.send(VoiceEvent::LocalSpeaking(speaking));
                }
                if is_muted {
                    continue;
                }
                // Encode stereo (duplicate mono) for the default opus codec (2ch)
                let mut stereo = vec![0f32; 1920];
                for i in 0..960 {
                    stereo[i * 2] = frame[i];
                    stereo[i * 2 + 1] = frame[i];
                }
                let mut encoded = vec![0u8; 4096];
                if let Ok(n) = encoder.encode_float(&stereo, &mut encoded) {
                    encoded.truncate(n);
                    let mut sample = Sample::new(Instant::now());
                    sample.data = bytes::Bytes::copy_from_slice(&encoded);
                    sample.duration = Duration::from_millis(20);
                    let targets: Vec<TrackWriter> = {
                        let map = writers.lock().unwrap();
                        map.values().cloned().collect()
                    };
                    for w in targets {
                        let pt = w.payload_type.lock().unwrap().unwrap_or(111);
                        let _ = w.track.write_sample(w.ssrc, pt, &sample, &[]).await;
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
