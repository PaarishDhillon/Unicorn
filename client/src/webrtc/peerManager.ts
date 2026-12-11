import {
  DEFAULT_STREAM_QUALITY,
  RESOLUTION_OPTIONS,
  enhanceSdp,
  type ClientToServerEvents,
  type RelayScreenAckPayload,
  type RelayScreenAudioPayload,
  type RelayScreenFramePayload,
  type RelayVoicePayload,
  type ServerToClientEvents,
  type StreamCodec,
  type StreamQualityConfig,
  type StreamTelemetry,
  type WebRtcStreamKind
} from '@unicorn/shared';
import type { Socket } from 'socket.io-client';
import { audioEngine } from './audioEngine';
import { RelayScreenReceiver, RelayScreenSender } from './relayMedia';

export interface IceSettings {
  usePublicStun: boolean;
  customIceServers: string[];
  turnUrl?: string;
  turnUsername?: string;
  turnCredential?: string;
}

export const DEFAULT_ICE_SETTINGS: IceSettings = {
  usePublicStun: true,
  customIceServers: [],
  turnUrl: '',
  turnUsername: '',
  turnCredential: ''
};

export type PeerTransportStatus = 'connecting' | 'p2p' | 'relay' | 'failed';

interface PeerSlot {
  key: string;
  kind: WebRtcStreamKind;
  remoteUserId: string;
  channelId: string;
  pc: RTCPeerConnection;
  pendingCandidates: RTCIceCandidateInit[];
  makingOffer: boolean;
  fallbackTimer: number | null;
  disconnectTimer: number | null;
  prevBytes: number;
  prevTimestamp: number;
  prevPackets: number;
  prevLost: number;
  prevEncodeTime: number;
  prevFramesEncoded: number;
}

interface RelayWatcherAckState {
  lastSentSeq: number;
  lastAckedSeq: number;
  rttMs: number;
  lastAckAt: number;
  seqSentTimes: Map<number, number>;
}

const RELAY_FALLBACK_MS = 2500;
const MAX_VIDEO_SOCKET_BUFFERED_BYTES = 600 * 1024;

function getSocketBufferedBytes(sock: Socket | null): number {
  if (!sock) return 0;
  try {
    const engine = (
      sock as unknown as {
        io?: {
          engine?: {
            transport?: { ws?: { bufferedAmount?: number } };
            writeBuffer?: unknown[];
          };
        };
      }
    ).io?.engine;
    const wsBytes = engine?.transport?.ws?.bufferedAmount ?? 0;
    const writeQueueLen = engine?.writeBuffer?.length ?? 0;
    return wsBytes + writeQueueLen * 16384;
  } catch {
    return 0;
  }
}

function getRtcConfig(iceSettings: IceSettings, serverIceServers: RTCIceServer[] = []): RTCConfiguration {
  const iceServers: RTCIceServer[] = [];
  if (iceSettings.usePublicStun) {
    iceServers.push(
      { urls: 'stun:stun.l.google.com:19302' },
      { urls: 'stun:stun1.l.google.com:19302' },
      { urls: 'stun:stun.cloudflare.com:3478' }
    );
  }
  for (const url of iceSettings.customIceServers) {
    const trimmed = url.trim();
    if (trimmed) {
      iceServers.push({ urls: trimmed });
    }
  }
  if (iceSettings.turnUrl && iceSettings.turnUrl.trim()) {
    iceServers.push({
      urls: iceSettings.turnUrl.trim(),
      username: iceSettings.turnUsername?.trim() || undefined,
      credential: iceSettings.turnCredential || undefined
    });
  }
  // Server-configured ICE (e.g. TURN from the host env), deduped by urls.
  const seen = new Set(iceServers.map((s) => JSON.stringify(s.urls)));
  for (const srv of serverIceServers) {
    const key = JSON.stringify(srv.urls);
    if (!seen.has(key)) {
      iceServers.push(srv);
      seen.add(key);
    }
  }
  return {
    iceServers,
    iceCandidatePoolSize: 4
  };
}

function applyPreferredVideoCodec(pc: RTCPeerConnection, codec: StreamCodec): void {
  if (typeof RTCRtpSender.getCapabilities !== 'function') return;
  const caps = RTCRtpSender.getCapabilities('video');
  if (!caps) return;

  const order =
    codec === 'AV1'
      ? ['video/AV1', 'video/H264', 'video/VP9', 'video/VP8']
      : codec === 'VP9'
        ? ['video/VP9', 'video/AV1', 'video/H264', 'video/VP8']
        : ['video/H264', 'video/AV1', 'video/VP9', 'video/VP8'];

  const sorted = [...caps.codecs].sort((a, b) => {
    const ai = order.indexOf(a.mimeType);
    const bi = order.indexOf(b.mimeType);
    const ra = ai === -1 ? 99 : ai;
    const rb = bi === -1 ? 99 : bi;
    return ra - rb;
  });

  for (const transceiver of pc.getTransceivers()) {
    if (transceiver.sender.track?.kind === 'video' && typeof transceiver.setCodecPreferences === 'function') {
      try {
        transceiver.setCodecPreferences(sorted);
      } catch {
        // Ignore browser capability mismatches
      }
    }
  }
}

export class UnicornPeerManager {
  private socket: Socket<ServerToClientEvents, ClientToServerEvents> | null = null;
  private videoSocket: Socket<ServerToClientEvents, ClientToServerEvents> | null = null;
  private selfUserId: string | null = null;
  private currentChannelId: string | null = null;
  private iceSettings: IceSettings = { ...DEFAULT_ICE_SETTINGS };
  private serverIceServers: RTCIceServer[] = [];

  private peers = new Map<string, PeerSlot>();
  // ICE candidates that arrived before their slot/offer existed. GPUI
  // trickles candidates as soon as gathering starts, which can beat its
  // own rtc:offer over the socket; dropping them left screen ICE stuck
  // at Checking forever. Stashed per slot key and flushed on creation.
  private orphanIceCandidates = new Map<string, RTCIceCandidateInit[]>();
  private peerStatus = new Map<string, PeerTransportStatus>();
  private voiceRelayPeers = new Set<string>();
  private relayMicRunning = false;

  private localScreenStream: MediaStream | null = null;
  private localCameraStream: MediaStream | null = null;
  private activeStreamConfig: StreamQualityConfig = { ...DEFAULT_STREAM_QUALITY };
  private remoteScreenStreams = new Map<string, MediaStream>();
  private remoteCameraStreams = new Map<string, MediaStream>();

  private relayScreenWatchers = new Set<string>();
  private relayAckStates = new Map<string, RelayWatcherAckState>();
  private relayWatchSafetyTimers = new Map<string, number>();
  private relayRxFrameCounts = new Map<string, number>();
  private relaySender: RelayScreenSender | null = null;
  private relayReceivers = new Map<string, RelayScreenReceiver>();
  private relayCameraReceivers = new Map<string, RelayScreenReceiver>();
  private relayKind: 'screen' | 'camera' = 'screen';

  private statsTimer: number | null = null;
  private onRemoteScreensChange: ((streams: Map<string, MediaStream>) => void) | null = null;
  private onRemoteCamerasChange: ((streams: Map<string, MediaStream>) => void) | null = null;
  private onTelemetryUpdate: ((telemetry: Record<string, StreamTelemetry>) => void) | null = null;
  private onPeerStatusChange: ((statuses: Record<string, PeerTransportStatus>) => void) | null = null;

  constructor() {
    audioEngine.setLocalMicReplacedListener((stream) => {
      const newTrack = stream.getAudioTracks()[0] ?? null;
      if (!newTrack) return;
      for (const slot of this.peers.values()) {
        if (slot.kind !== 'voice') continue;
        for (const sender of slot.pc.getSenders()) {
          if (sender.track?.kind === 'audio') {
            void sender.replaceTrack(newTrack).catch(() => undefined);
          }
        }
      }
    });
  }

  bindSocket(
    socket: Socket<ServerToClientEvents, ClientToServerEvents>,
    selfUserId: string,
    videoSocket?: Socket<ServerToClientEvents, ClientToServerEvents> | null
  ): void {
    this.socket = socket;
    this.videoSocket = videoSocket ?? null;
    this.selfUserId = selfUserId;
  }

  private getVideoEmitSocket(): Socket<ServerToClientEvents, ClientToServerEvents> | null {
    if (this.videoSocket?.connected) return this.videoSocket;
    return this.socket;
  }

  setIceSettings(settings: IceSettings): void {
    this.iceSettings = settings;
  }

  setServerIceServers(servers: { urls: string[]; username?: string; credential?: string }[]): void {
    this.serverIceServers = servers.map((srv) => ({
      urls: srv.urls,
      ...(srv.username ? { username: srv.username } : {}),
      ...(srv.credential ? { credential: srv.credential } : {})
    }));
  }

  setListeners(listeners: {
    onRemoteScreensChange: (streams: Map<string, MediaStream>) => void;
    onRemoteCamerasChange?: (streams: Map<string, MediaStream>) => void;
    onTelemetryUpdate: (telemetry: Record<string, StreamTelemetry>) => void;
    onPeerStatusChange?: (statuses: Record<string, PeerTransportStatus>) => void;
  }): void {
    this.onRemoteScreensChange = listeners.onRemoteScreensChange;
    this.onRemoteCamerasChange = listeners.onRemoteCamerasChange ?? null;
    this.onTelemetryUpdate = listeners.onTelemetryUpdate;
    this.onPeerStatusChange = listeners.onPeerStatusChange ?? null;
  }

  setCurrentChannel(channelId: string | null): void {
    this.currentChannelId = channelId;
    if (channelId) {
      this.startStatsLoop();
    } else {
      this.stopStatsLoop();
    }
  }

  getLocalScreenStream(): MediaStream | null {
    return this.localScreenStream;
  }

  getLocalCameraStream(): MediaStream | null {
    return this.localCameraStream;
  }

  setLocalCameraStream(stream: MediaStream | null): void {
    if (this.localCameraStream && this.localCameraStream !== stream) {
      for (const track of this.localCameraStream.getTracks()) track.stop();
    }
    this.localCameraStream = stream;
    if (!stream) {
      for (const key of Array.from(this.peers.keys())) {
        if (key.startsWith('camera:out:')) {
          this.closePeerSlot(key);
          this.peerStatus.delete(key);
        }
      }
      this.emitPeerStatuses();
    }
  }

  stopLocalCameraStream(): void {
    this.setLocalCameraStream(null);
  }

  async captureScreenStream(
    config: StreamQualityConfig,
    electronSourceId?: string
  ): Promise<{ stream: MediaStream; actualWidth?: number; actualHeight?: number }> {
    if (window.unicornDesktop?.isElectron && electronSourceId) {
      await window.unicornDesktop.selectDesktopSource(electronSourceId, config.includeSystemAudio);
    }

    const resPreset = RESOLUTION_OPTIONS.find((r) => r.value === config.resolution);
    const targetFps = Math.min(60, Math.max(30, config.fps));
    const videoConstraints: MediaTrackConstraints & { resizeMode?: string } = {
      frameRate: { ideal: targetFps, max: targetFps }
    };

    const isWindowSource = Boolean(electronSourceId?.startsWith('window:'));
    if (config.resolution === 'source') {
      if (!isWindowSource) {
        const nativeW = Math.round(window.screen.width * (window.devicePixelRatio || 1));
        const nativeH = Math.round(window.screen.height * (window.devicePixelRatio || 1));
        videoConstraints.width = { ideal: Math.max(1920, nativeW), max: 7680 };
        videoConstraints.height = { ideal: Math.max(1080, nativeH), max: 4320 };
      } else {
        videoConstraints.width = { max: 7680 };
        videoConstraints.height = { max: 4320 };
      }
      videoConstraints.resizeMode = 'none';
    } else if (resPreset?.width && resPreset?.height) {
      videoConstraints.width = { ideal: resPreset.width, max: resPreset.width };
      videoConstraints.height = { ideal: resPreset.height, max: resPreset.height };
    }

    const stream = await navigator.mediaDevices.getDisplayMedia({
      video: videoConstraints,
      audio: config.includeSystemAudio
        ? {
            echoCancellation: false,
            noiseSuppression: false,
            autoGainControl: false,
            channelCount: 2,
            sampleRate: 48000
          }
        : false
    });

    const videoTrack = stream.getVideoTracks()[0];
    if (videoTrack) {
      videoTrack.contentHint =
        config.degradationPreference === 'maintain-framerate' ? 'motion' : 'detail';
    }

    this.localScreenStream = stream;
    this.activeStreamConfig = { ...config, fps: targetFps as StreamQualityConfig['fps'] };
    const settings = videoTrack?.getSettings();
    return {
      stream,
      actualWidth: settings?.width,
      actualHeight: settings?.height
    };
  }

  async updateLiveStreamConfig(patch: Partial<StreamQualityConfig>): Promise<void> {
    this.activeStreamConfig = { ...this.activeStreamConfig, ...patch };
    if (patch.includeSystemAudio !== undefined) {
      for (const track of this.localScreenStream?.getAudioTracks() ?? []) {
        track.enabled = patch.includeSystemAudio;
      }
    }
    const videoTrack = this.localScreenStream?.getVideoTracks()[0];
    if (videoTrack) {
      if (patch.degradationPreference) {
        videoTrack.contentHint =
          patch.degradationPreference === 'maintain-framerate' ? 'motion' : 'detail';
      }
      if (patch.fps) {
        await videoTrack
          .applyConstraints({ frameRate: { ideal: patch.fps, max: patch.fps } })
          .catch(() => undefined);
      }
    }

    this.relaySender?.updateConfig(patch);

    for (const slot of this.peers.values()) {
      if (slot.kind !== 'screen') continue;
      for (const sender of slot.pc.getSenders()) {
        if (sender.track?.kind === 'video') {
          await this.applySenderVideoParameters(sender, this.activeStreamConfig);
        }
      }
    }
  }

  stopLocalScreenStream(): void {
    this.stopRelayScreenSender();
    this.relayScreenWatchers.clear();

    if (this.localScreenStream) {
      for (const track of this.localScreenStream.getTracks()) {
        track.stop();
      }
      this.localScreenStream = null;
    }
    for (const key of Array.from(this.peers.keys())) {
      if (key.startsWith('screen:out:')) {
        this.closePeerSlot(key);
      }
    }
  }

  private slotKey(kind: WebRtcStreamKind, remoteUserId: string, direction?: 'in' | 'out'): string {
    if (kind === 'voice') return `voice:${remoteUserId}`;
    return `${kind}:${direction ?? 'in'}:${remoteUserId}`;
  }

  private emitPeerStatuses(): void {
    const obj: Record<string, PeerTransportStatus> = {};
    for (const [k, v] of this.peerStatus.entries()) {
      obj[k] = v;
    }
    this.onPeerStatusChange?.(obj);
  }

  private setSlotStatus(key: string, status: PeerTransportStatus): void {
    this.peerStatus.set(key, status);
    this.emitPeerStatuses();
  }

  private attachLocalMicOrRecvOnly(pc: RTCPeerConnection): void {
    const micStream = audioEngine.getLocalMicStream();
    if (micStream && micStream.getAudioTracks().length > 0) {
      for (const track of micStream.getAudioTracks()) {
        pc.addTrack(track, micStream);
      }
    } else {
      pc.addTransceiver('audio', { direction: 'recvonly' });
    }
  }

  async ensureVoicePeer(remoteUserId: string, initiateIfHigherId: boolean): Promise<void> {
    if (!this.selfUserId || remoteUserId === this.selfUserId || !this.currentChannelId) return;
    const key = this.slotKey('voice', remoteUserId);
    if (this.peers.has(key)) return;

    const slot = this.createPeerSlot(key, 'voice', remoteUserId, this.currentChannelId);
    this.attachLocalMicOrRecvOnly(slot.pc);

    if (initiateIfHigherId && this.selfUserId > remoteUserId) {
      await this.createAndSendOffer(slot, false);
    }
  }

  async startScreenOfferToWatcher(watcherUserId: string): Promise<void> {
    if (!this.localScreenStream || !this.currentChannelId) return;
    const key = this.slotKey('screen', watcherUserId, 'out');
    this.closePeerSlot(key);

    const slot = this.createPeerSlot(key, 'screen', watcherUserId, this.currentChannelId);
    for (const track of this.localScreenStream.getTracks()) {
      const sender = slot.pc.addTrack(track, this.localScreenStream);
      if (track.kind === 'video') {
        await this.applySenderVideoParameters(sender, this.activeStreamConfig);
      }
    }
    applyPreferredVideoCodec(slot.pc, this.activeStreamConfig.codec);
    await this.createAndSendOffer(slot, true);
  }

  async startCameraOfferToWatcher(watcherUserId: string): Promise<void> {
    if (!this.localCameraStream || !this.currentChannelId) return;
    const key = this.slotKey('camera', watcherUserId, 'out');
    this.closePeerSlot(key);

    const slot = this.createPeerSlot(key, 'camera', watcherUserId, this.currentChannelId);
    for (const track of this.localCameraStream.getTracks()) {
      slot.pc.addTrack(track, this.localCameraStream);
    }
    applyPreferredVideoCodec(slot.pc, 'H264');
    await this.createAndSendOffer(slot, true);
  }

  stopCameraOfferToWatcher(watcherUserId: string): void {
    const key = this.slotKey('camera', watcherUserId, 'out');
    this.closePeerSlot(key);
    this.peerStatus.delete(key);
    this.emitPeerStatuses();
  }

  stopScreenOfferToWatcher(watcherUserId: string): void {
    this.closePeerSlot(this.slotKey('screen', watcherUserId, 'out'));
    this.relayScreenWatchers.delete(watcherUserId);
    this.relayAckStates.delete(watcherUserId);
    if (this.relayScreenWatchers.size === 0) {
      this.stopRelayScreenSender();
    }
  }

  /**
   * Ensures a watcher falls back to relay even if the initial P2P signaling offer is delayed.
   */
  scheduleWatchRelaySafety(streamerUserId: string): void {
    this.clearWatchSafetyTimer(streamerUserId);
    const channelId = this.currentChannelId;
    if (!channelId) return;
    const timer = window.setTimeout(() => {
      this.relayWatchSafetyTimers.delete(streamerUserId);
      const key = this.slotKey('screen', streamerUserId, 'in');
      const status = this.peerStatus.get(key);
      if (status !== 'p2p' && status !== 'relay' && this.socket && this.currentChannelId === channelId) {
        this.setSlotStatus(key, 'relay');
        this.socket.emit('relay:screen-request', {
          streamerUserId,
          channelId,
          active: true
        });
      }
    }, RELAY_FALLBACK_MS + 300);
    this.relayWatchSafetyTimers.set(streamerUserId, timer);
  }

  private clearWatchSafetyTimer(streamerUserId: string): void {
    const t = this.relayWatchSafetyTimers.get(streamerUserId);
    if (t !== undefined) {
      window.clearTimeout(t);
      this.relayWatchSafetyTimers.delete(streamerUserId);
    }
  }

  closeRemoteScreenViewer(streamerUserId: string): void {
    this.clearWatchSafetyTimer(streamerUserId);
    this.relayRxFrameCounts.delete(streamerUserId);
    const key = this.slotKey('screen', streamerUserId, 'in');
    this.closePeerSlot(key);
    this.peerStatus.delete(key);
    this.emitPeerStatuses();

    if (this.relayReceivers.has(streamerUserId)) {
      if (this.currentChannelId && this.socket) {
        this.socket.emit('relay:screen-request', {
          streamerUserId,
          channelId: this.currentChannelId,
          active: false
        });
      }
      this.relayReceivers.get(streamerUserId)?.stop();
      this.relayReceivers.delete(streamerUserId);
    }
    audioEngine.clearRelayPlayback(`screen:${streamerUserId}`);

    if (this.remoteScreenStreams.delete(streamerUserId)) {
      this.onRemoteScreensChange?.(new Map(this.remoteScreenStreams));
    }
  }

  removePeer(remoteUserId: string): void {
    this.clearWatchSafetyTimer(remoteUserId);
    this.relayRxFrameCounts.delete(remoteUserId);
    this.closePeerSlot(this.slotKey('voice', remoteUserId));
    this.closePeerSlot(this.slotKey('screen', remoteUserId, 'out'));
    this.closePeerSlot(this.slotKey('screen', remoteUserId, 'in'));
    this.closePeerSlot(this.slotKey('camera', remoteUserId, 'out'));
    this.closePeerSlot(this.slotKey('camera', remoteUserId, 'in'));
    this.disableVoiceRelayFor(remoteUserId);
    this.relayScreenWatchers.delete(remoteUserId);
    this.relayAckStates.delete(remoteUserId);
    if (this.relayScreenWatchers.size === 0) {
      this.stopRelayScreenSender();
    }
    this.relayReceivers.get(remoteUserId)?.stop();
    this.relayReceivers.delete(remoteUserId);
    this.relayCameraReceivers.get(remoteUserId)?.stop();
    this.relayCameraReceivers.delete(remoteUserId);
    audioEngine.detachRemoteVoice(remoteUserId);
    audioEngine.clearRelayPlayback(`screen:${remoteUserId}`);

    if (this.remoteScreenStreams.delete(remoteUserId)) {
      this.onRemoteScreensChange?.(new Map(this.remoteScreenStreams));
    }
    if (this.remoteCameraStreams.delete(remoteUserId)) {
      this.onRemoteCamerasChange?.(new Map(this.remoteCameraStreams));
    }
    this.peerStatus.delete(this.slotKey('voice', remoteUserId));
    this.peerStatus.delete(this.slotKey('screen', remoteUserId, 'in'));
    this.peerStatus.delete(this.slotKey('screen', remoteUserId, 'out'));
    this.peerStatus.delete(this.slotKey('camera', remoteUserId, 'in'));
    this.peerStatus.delete(this.slotKey('camera', remoteUserId, 'out'));
    this.emitPeerStatuses();
  }

  closeAll(): void {
    for (const timer of this.relayWatchSafetyTimers.values()) {
      window.clearTimeout(timer);
    }
    this.relayWatchSafetyTimers.clear();
    this.relayRxFrameCounts.clear();

    for (const key of Array.from(this.peers.keys())) {
      this.closePeerSlot(key);
    }
    this.stopLocalScreenStream();
    this.stopLocalCameraStream();
    this.voiceRelayPeers.clear();
    this.syncVoiceRelayCapture();
    for (const rx of this.relayReceivers.values()) {
      rx.stop();
    }
    this.relayReceivers.clear();
    for (const rx of this.relayCameraReceivers.values()) {
      rx.stop();
    }
    this.relayCameraReceivers.clear();
    audioEngine.detachAllRemoteVoices();
    this.remoteScreenStreams.clear();
    this.remoteCameraStreams.clear();
    this.peerStatus.clear();
    this.emitPeerStatuses();
    this.onRemoteScreensChange?.(new Map());
    this.onRemoteCamerasChange?.(new Map());
    this.stopStatsLoop();
    this.onTelemetryUpdate?.({});
  }

  async handleIncomingOffer(payload: {
    fromUserId: string;
    channelId: string;
    streamKind: WebRtcStreamKind;
    sdp: RTCSessionDescriptionInit;
  }): Promise<void> {
    if (!this.socket || !this.selfUserId) return;
    const key =
      payload.streamKind === 'voice'
        ? this.slotKey('voice', payload.fromUserId)
        : this.slotKey(payload.streamKind, payload.fromUserId, 'in');

    let slot = this.peers.get(key);
    if (!slot) {
      slot = this.createPeerSlot(key, payload.streamKind, payload.fromUserId, payload.channelId);
      if (payload.streamKind === 'voice') {
        this.attachLocalMicOrRecvOnly(slot.pc);
      }
    }

    await slot.pc.setRemoteDescription(new RTCSessionDescription(payload.sdp));
    await this.flushCandidates(slot);

    const rawAnswer = await slot.pc.createAnswer();
    const enhancedSdp =
      payload.streamKind !== 'voice'
        ? enhanceSdp(rawAnswer.sdp ?? '', {
            maxBitrateKbps: this.activeStreamConfig.maxBitrateKbps,
            preferredCodec: this.activeStreamConfig.codec,
            stereoAudio: true
          })
        : enhanceSdp(rawAnswer.sdp ?? '', {
            maxBitrateKbps: 256,
            stereoAudio: false,
            audioBitrateBps: 128000
          });

    const finalAnswer: RTCSessionDescriptionInit = { type: 'answer', sdp: enhancedSdp };
    await slot.pc.setLocalDescription(finalAnswer);

    this.socket.emit('rtc:answer', {
      toUserId: payload.fromUserId,
      channelId: payload.channelId,
      streamKind: payload.streamKind,
      sdp: { type: 'answer', sdp: enhancedSdp }
    });
  }

  async handleIncomingAnswer(payload: {
    fromUserId: string;
    streamKind: WebRtcStreamKind;
    sdp: RTCSessionDescriptionInit;
  }): Promise<void> {
    const key =
      payload.streamKind === 'voice'
        ? this.slotKey('voice', payload.fromUserId)
        : this.slotKey(payload.streamKind, payload.fromUserId, 'out');
    const slot = this.peers.get(key);
    if (!slot) return;
    if (slot.pc.signalingState !== 'have-local-offer') return;

    await slot.pc.setRemoteDescription(new RTCSessionDescription(payload.sdp));
    await this.flushCandidates(slot);
  }

  async handleIncomingIce(payload: {
    fromUserId: string;
    streamKind: WebRtcStreamKind;
    candidate: RTCIceCandidateInit;
  }): Promise<void> {
    const candidateSlots =
      payload.streamKind === 'voice'
        ? [this.peers.get(this.slotKey('voice', payload.fromUserId))]
        : [
            this.peers.get(this.slotKey(payload.streamKind, payload.fromUserId, 'in')),
            this.peers.get(this.slotKey(payload.streamKind, payload.fromUserId, 'out'))
          ];

    if (!candidateSlots.some((slot) => slot)) {
      // No slot yet (candidate beat the offer): stash per possible key
      // instead of dropping, and flush when the slot is created.
      const keys =
        payload.streamKind === 'voice'
          ? [this.slotKey('voice', payload.fromUserId)]
          : [
              this.slotKey(payload.streamKind, payload.fromUserId, 'in'),
              this.slotKey(payload.streamKind, payload.fromUserId, 'out')
            ];
      for (const key of keys) {
        const list = this.orphanIceCandidates.get(key) ?? [];
        list.push(payload.candidate);
        if (list.length > 32) list.shift();
        this.orphanIceCandidates.set(key, list);
      }
      return;
    }

    for (const slot of candidateSlots) {
      if (!slot) continue;
      if (!slot.pc.remoteDescription) {
        slot.pendingCandidates.push(payload.candidate);
      } else {
        await slot.pc.addIceCandidate(new RTCIceCandidate(payload.candidate)).catch(() => undefined);
      }
    }
  }

  // ---- Tunnel Relay Handlers (Automatic Fallback When NAT Blocks Direct UDP) ----

  handleRelayVoice(payload: RelayVoicePayload & { fromUserId: string }): void {
    const status = this.peerStatus.get(this.slotKey('voice', payload.fromUserId));
    if (status === 'p2p') return;
    if (status !== 'relay') {
      this.enableVoiceRelayFor(payload.fromUserId);
    }
    audioEngine.playRelayVoiceChunk(payload.fromUserId, {
      data: payload.pcm,
      sampleRate: payload.sampleRate,
      channels: payload.channels ?? 1,
      codec: payload.codec ?? 'pcm',
      timestamp: payload.timestamp ?? Date.now()
    });
  }

  private getAllowedInFlightWindow(rttMs: number): number {
    const rttSec = Math.max(0.03, Math.min(0.4, rttMs / 1000));
    const fps = Math.min(60, Math.max(30, this.activeStreamConfig.fps));
    return Math.min(22, Math.max(8, Math.ceil(fps * rttSec) + 5));
  }

  private evaluateRelayFlowState(): { canSend: boolean; congestion: 'good' | 'busy' } {
    const videoSock = this.getVideoEmitSocket();
    const buffered = getSocketBufferedBytes(videoSock);
    if (buffered > MAX_VIDEO_SOCKET_BUFFERED_BYTES) {
      return { canSend: false, congestion: 'busy' };
    }

    const now = Date.now();
    let busy = buffered > 180 * 1024;
    let canSendAny = false;

    for (const watcherId of this.relayScreenWatchers) {
      const st = this.relayAckStates.get(watcherId);
      if (!st) {
        canSendAny = true;
        continue;
      }
      const maxWindow = this.getAllowedInFlightWindow(st.rttMs);
      const inFlight = Math.max(0, st.lastSentSeq - st.lastAckedSeq);
      if (inFlight >= maxWindow * 0.75) {
        busy = true;
      }
      if (inFlight < maxWindow || now - st.lastAckAt > 900) {
        canSendAny = true;
      }
    }

    return { canSend: canSendAny, congestion: busy ? 'busy' : 'good' };
  }

  handleRelayScreenRequest(payload: { fromUserId: string; active: boolean }): void {
    const relayStream = this.localScreenStream ?? this.localCameraStream;
    if (!relayStream || !this.currentChannelId) return;
    this.relayKind = this.localScreenStream ? 'screen' : 'camera';
    if (payload.active) {
      this.relayScreenWatchers.add(payload.fromUserId);
      if (!this.relayAckStates.has(payload.fromUserId)) {
        this.relayAckStates.set(payload.fromUserId, {
          lastSentSeq: 0,
          lastAckedSeq: 0,
          rttMs: 60,
          lastAckAt: Date.now(),
          seqSentTimes: new Map()
        });
      }
      this.setSlotStatus(this.slotKey('screen', payload.fromUserId, 'out'), 'relay');

      if (!this.relaySender) {
        this.relaySender = new RelayScreenSender({
          stream: relayStream,
          config: this.activeStreamConfig,
          canSendFrame: () => this.evaluateRelayFlowState().canSend,
          getCongestionState: () => this.evaluateRelayFlowState().congestion,
          onFrame: (frame) => {
            const emitSock = this.getVideoEmitSocket();
            if (!emitSock || !this.currentChannelId) return;
            const now = Date.now();
            // Always send every encoded frame to every watcher so delta prediction chains never corrupt
            for (const watcherId of this.relayScreenWatchers) {
              const st = this.relayAckStates.get(watcherId);
              if (st) {
                st.lastSentSeq = frame.seq;
                st.seqSentTimes.set(frame.seq, now);
                if (st.seqSentTimes.size > 48) {
                  const oldestKey = st.seqSentTimes.keys().next().value;
                  if (oldestKey !== undefined) st.seqSentTimes.delete(oldestKey);
                }
              }
              emitSock.emit('relay:screen-frame', {
                toUserId: watcherId,
                channelId: this.currentChannelId,
                streamKind: this.relayKind,
                ...frame
              });
            }
          },
          onAudio: (audio) => {
            // Audio always emits on primary socket (never shares queue with heavy video frames)
            if (!this.socket || !this.currentChannelId) return;
            for (const watcherId of this.relayScreenWatchers) {
              this.socket.emit('relay:screen-audio', {
                toUserId: watcherId,
                channelId: this.currentChannelId,
                pcm: audio.data,
                sampleRate: audio.sampleRate,
                channels: audio.channels,
                codec: audio.codec,
                timestamp: audio.timestamp
              });
            }
          }
        });
        void this.relaySender.start();
      } else {
        this.relaySender.requestKeyframe();
      }
    } else {
      this.relayScreenWatchers.delete(payload.fromUserId);
      this.relayAckStates.delete(payload.fromUserId);
      if (this.relayScreenWatchers.size === 0) {
        this.stopRelayScreenSender();
      }
    }
  }

  handleRelayScreenAck(payload: RelayScreenAckPayload & { fromUserId: string }): void {
    if (payload.needsKeyframe) {
      this.relaySender?.requestKeyframe();
    }
    const st = this.relayAckStates.get(payload.fromUserId);
    if (!st) return;

    const now = Date.now();
    st.lastAckAt = now;
    if (typeof payload.seq === 'number') {
      st.lastAckedSeq = Math.max(st.lastAckedSeq, payload.seq);
      const sentAt = st.seqSentTimes.get(payload.seq);
      if (sentAt !== undefined) {
        const sampleRtt = Math.max(1, now - sentAt);
        st.rttMs = Math.round(st.rttMs * 0.75 + sampleRtt * 0.25);
        st.seqSentTimes.delete(payload.seq);
      }
    } else {
      st.lastAckedSeq = st.lastSentSeq;
    }
  }

  handleRelayScreenFrame(payload: RelayScreenFramePayload & { fromUserId: string }): void {
    this.clearWatchSafetyTimer(payload.fromUserId);
    const isCamera = payload.streamKind === 'camera';
    const key = this.slotKey(isCamera ? 'camera' : 'screen', payload.fromUserId, 'in');
    if (this.peerStatus.get(key) === 'p2p') return;

    const receivers = isCamera ? this.relayCameraReceivers : this.relayReceivers;
    let rx = receivers.get(payload.fromUserId);
    if (!rx) {
      rx = new RelayScreenReceiver({
        onNeedKeyframe: () => {
          if (this.socket && this.currentChannelId) {
            this.socket.emit('relay:screen-ack', {
              toUserId: payload.fromUserId,
              channelId: this.currentChannelId,
              ...(isCamera ? { streamKind: 'camera' as const } : {}),
              timestamp: Date.now(),
              needsKeyframe: true
            });
          }
        }
      });
      receivers.set(payload.fromUserId, rx);
      if (isCamera) {
        this.remoteCameraStreams.set(payload.fromUserId, rx.stream);
        this.onRemoteCamerasChange?.(new Map(this.remoteCameraStreams));
      } else {
        this.remoteScreenStreams.set(payload.fromUserId, rx.stream);
        this.onRemoteScreensChange?.(new Map(this.remoteScreenStreams));
      }
      this.setSlotStatus(key, 'relay');
    }

    rx.pushFrame({
      kind: payload.kind,
      timestamp: payload.timestamp,
      width: payload.width,
      height: payload.height,
      codec: payload.codec,
      seq: payload.seq ?? 0,
      data: payload.data
    });

    const rxCount = (this.relayRxFrameCounts.get(payload.fromUserId) ?? 0) + 1;
    this.relayRxFrameCounts.set(payload.fromUserId, rxCount);
    if (
      this.socket &&
      this.currentChannelId &&
      (rxCount <= 4 || payload.kind === 'key' || rxCount % 2 === 0)
    ) {
      this.socket.emit('relay:screen-ack', {
        toUserId: payload.fromUserId,
        channelId: this.currentChannelId,
        ...(isCamera ? { streamKind: 'camera' as const } : {}),
        timestamp: payload.timestamp,
        seq: payload.seq
      });
    }
  }

  handleRelayScreenAudio(payload: RelayScreenAudioPayload & { fromUserId: string }): void {
    if (this.peerStatus.get(this.slotKey('screen', payload.fromUserId, 'in')) === 'p2p') return;
    audioEngine.playRelayVoiceChunk(`screen:${payload.fromUserId}`, {
      data: payload.pcm,
      sampleRate: payload.sampleRate,
      channels: payload.channels ?? 1,
      codec: payload.codec ?? 'pcm',
      timestamp: payload.timestamp ?? Date.now()
    });
  }

  private enableVoiceRelayFor(remoteUserId: string): void {
    const key = this.slotKey('voice', remoteUserId);
    this.voiceRelayPeers.add(remoteUserId);
    this.setSlotStatus(key, 'relay');
    this.syncVoiceRelayCapture();
  }

  private disableVoiceRelayFor(remoteUserId: string): void {
    this.voiceRelayPeers.delete(remoteUserId);
    this.syncVoiceRelayCapture();
  }

  private syncVoiceRelayCapture(): void {
    if (this.voiceRelayPeers.size > 0 && !this.relayMicRunning) {
      this.relayMicRunning = true;
      audioEngine.startRelayMicCapture((chunk) => {
        if (!this.socket || !this.currentChannelId) return;
        for (const peerId of this.voiceRelayPeers) {
          this.socket.emit('relay:voice', {
            toUserId: peerId,
            channelId: this.currentChannelId,
            pcm: chunk.data,
            sampleRate: chunk.sampleRate,
            channels: chunk.channels,
            codec: chunk.codec,
            timestamp: chunk.timestamp
          });
        }
      });
    } else if (this.voiceRelayPeers.size === 0 && this.relayMicRunning) {
      this.relayMicRunning = false;
      audioEngine.stopRelayMicCapture();
    }
  }

  private stopRelayScreenSender(): void {
    this.relayAckStates.clear();
    if (this.relaySender) {
      this.relaySender.stop();
      this.relaySender = null;
    }
  }

  private createPeerSlot(
    key: string,
    kind: WebRtcStreamKind,
    remoteUserId: string,
    channelId: string
  ): PeerSlot {
    const pc = new RTCPeerConnection(getRtcConfig(this.iceSettings, this.serverIceServers));
    const slot: PeerSlot = {
      key,
      kind,
      remoteUserId,
      channelId,
      pc,
      pendingCandidates: [],
      makingOffer: false,
      fallbackTimer: null,
      disconnectTimer: null,
      prevBytes: 0,
      prevTimestamp: 0,
      prevPackets: 0,
      prevLost: 0,
      prevEncodeTime: 0,
      prevFramesEncoded: 0
    };

    const orphan = this.orphanIceCandidates.get(key);
    if (orphan && orphan.length > 0) {
      slot.pendingCandidates.push(...orphan);
      this.orphanIceCandidates.delete(key);
    }

    this.setSlotStatus(key, 'connecting');

    const activateRelayFallback = () => {
      if (!this.peers.has(key)) return;
      const state = pc.iceConnectionState;
      if (state === 'connected' || state === 'completed') return;

      if (kind === 'voice') {
        this.enableVoiceRelayFor(remoteUserId);
      } else if ((key.startsWith('screen:in:') || key.startsWith('camera:in:')) && this.socket) {
        this.setSlotStatus(key, 'relay');
        this.socket.emit('relay:screen-request', {
          streamerUserId: remoteUserId,
          channelId,
          active: true
        });
      }
    };

    slot.fallbackTimer = window.setTimeout(activateRelayFallback, RELAY_FALLBACK_MS);

    pc.oniceconnectionstatechange = () => {
      const state = pc.iceConnectionState;
      if (state === 'connected' || state === 'completed') {
        if (slot.fallbackTimer !== null) {
          window.clearTimeout(slot.fallbackTimer);
          slot.fallbackTimer = null;
        }
        if (slot.disconnectTimer !== null) {
          window.clearTimeout(slot.disconnectTimer);
          slot.disconnectTimer = null;
        }
        this.setSlotStatus(key, 'p2p');
        if (kind === 'voice') {
          this.disableVoiceRelayFor(remoteUserId);
        } else if (key.startsWith('screen:in:') && this.relayReceivers.has(remoteUserId)) {
          this.socket?.emit('relay:screen-request', {
            streamerUserId: remoteUserId,
            channelId,
            active: false
          });
          this.relayReceivers.get(remoteUserId)?.stop();
          this.relayReceivers.delete(remoteUserId);
          audioEngine.clearRelayPlayback(`screen:${remoteUserId}`);
        } else if (key.startsWith('camera:in:') && this.relayCameraReceivers.has(remoteUserId)) {
          this.socket?.emit('relay:screen-request', {
            streamerUserId: remoteUserId,
            channelId,
            active: false
          });
          this.relayCameraReceivers.get(remoteUserId)?.stop();
          this.relayCameraReceivers.delete(remoteUserId);
        }
      } else if (state === 'disconnected') {
        if (slot.disconnectTimer === null) {
          slot.disconnectTimer = window.setTimeout(() => {
            slot.disconnectTimer = null;
            activateRelayFallback();
          }, RELAY_FALLBACK_MS);
        }
      } else if (state === 'failed') {
        if (slot.fallbackTimer !== null) {
          window.clearTimeout(slot.fallbackTimer);
          slot.fallbackTimer = null;
        }
        if (slot.disconnectTimer !== null) {
          window.clearTimeout(slot.disconnectTimer);
          slot.disconnectTimer = null;
        }
        activateRelayFallback();
      }
    };

    pc.onicecandidate = (ev) => {
      if (!ev.candidate || !this.socket) return;
      this.socket.emit('rtc:ice-candidate', {
        toUserId: remoteUserId,
        channelId,
        streamKind: kind,
        candidate: {
          candidate: ev.candidate.candidate,
          sdpMid: ev.candidate.sdpMid,
          sdpMLineIndex: ev.candidate.sdpMLineIndex,
          usernameFragment: ev.candidate.usernameFragment
        }
      });
    };

    pc.ontrack = (ev) => {
      const stream = ev.streams[0] ?? new MediaStream([ev.track]);
      if (kind === 'voice') {
        audioEngine.attachRemoteVoice(remoteUserId, stream);
        // If the sender unmutes later, make sure local playback is running
        ev.track.addEventListener('unmute', () => {
          audioEngine.resumeRemoteVoice(remoteUserId);
        });
      } else if (kind === 'camera') {
        this.remoteCameraStreams.set(remoteUserId, stream);
        this.onRemoteCamerasChange?.(new Map(this.remoteCameraStreams));
      } else {
        this.remoteScreenStreams.set(remoteUserId, stream);
        this.onRemoteScreensChange?.(new Map(this.remoteScreenStreams));
      }
    };

    this.peers.set(key, slot);
    return slot;
  }

  private async createAndSendOffer(slot: PeerSlot, isScreen: boolean): Promise<void> {
    if (!this.socket) return;
    slot.makingOffer = true;
    try {
      const rawOffer = await slot.pc.createOffer();
      const enhancedSdp = isScreen
        ? enhanceSdp(rawOffer.sdp ?? '', {
            maxBitrateKbps: this.activeStreamConfig.maxBitrateKbps,
            preferredCodec: this.activeStreamConfig.codec,
            stereoAudio: this.activeStreamConfig.includeSystemAudio
          })
        : enhanceSdp(rawOffer.sdp ?? '', {
            maxBitrateKbps: 256,
            stereoAudio: false,
            audioBitrateBps: 128000
          });

      await slot.pc.setLocalDescription({ type: 'offer', sdp: enhancedSdp });
      this.socket.emit('rtc:offer', {
        toUserId: slot.remoteUserId,
        channelId: slot.channelId,
        streamKind: slot.kind,
        sdp: { type: 'offer', sdp: enhancedSdp }
      });
    } finally {
      slot.makingOffer = false;
    }
  }

  private async applySenderVideoParameters(
    sender: RTCRtpSender,
    config: StreamQualityConfig
  ): Promise<void> {
    try {
      const params = sender.getParameters();
      if (!params.encodings || params.encodings.length === 0) {
        params.encodings = [{}];
      }
      params.degradationPreference = config.degradationPreference;
      // Mid-stream resolution: scale the sender down from the captured
      // track height to the configured target (relay path resamples frames).
      const targetHeight =
        config.resolution === '2160p'
          ? 2160
          : config.resolution === '1440p'
            ? 1440
            : config.resolution === '1080p'
              ? 1080
              : config.resolution === '720p'
                ? 720
                : undefined;
      const trackHeight = sender.track?.getSettings().height ?? 0;
      const scaleResolutionDownBy =
        targetHeight && trackHeight > targetHeight ? trackHeight / targetHeight : 1.0;
      params.encodings[0] = {
        ...params.encodings[0],
        maxBitrate: config.maxBitrateKbps * 1000,
        maxFramerate: Math.min(60, config.fps),
        scaleResolutionDownBy,
        priority: 'high',
        networkPriority: 'high'
      };
      await sender.setParameters(params);
    } catch {
      // Some constraints may not apply in all browser versions
    }
  }

  private async flushCandidates(slot: PeerSlot): Promise<void> {
    while (slot.pendingCandidates.length > 0) {
      const cand = slot.pendingCandidates.shift()!;
      await slot.pc.addIceCandidate(new RTCIceCandidate(cand)).catch(() => undefined);
    }
  }

  private closePeerSlot(key: string): void {
    const slot = this.peers.get(key);
    if (!slot) return;
    if (slot.fallbackTimer !== null) {
      window.clearTimeout(slot.fallbackTimer);
      slot.fallbackTimer = null;
    }
    if (slot.disconnectTimer !== null) {
      window.clearTimeout(slot.disconnectTimer);
      slot.disconnectTimer = null;
    }
    slot.pc.oniceconnectionstatechange = null;
    slot.pc.onicecandidate = null;
    slot.pc.ontrack = null;
    slot.pc.close();
    this.peers.delete(key);
  }

  private startStatsLoop(): void {
    if (this.statsTimer !== null) return;
    this.statsTimer = window.setInterval(() => {
      void this.collectTelemetry();
    }, 1000);
  }

  private stopStatsLoop(): void {
    if (this.statsTimer !== null) {
      window.clearInterval(this.statsTimer);
      this.statsTimer = null;
    }
  }

  private async collectTelemetry(): Promise<void> {
    const nextTelemetry: Record<string, StreamTelemetry> = {};

    for (const [streamerId, rx] of this.relayReceivers.entries()) {
      nextTelemetry[`screen:in:${streamerId}`] = rx.sampleTelemetry(streamerId);
    }

    if (this.relaySender && this.relayScreenWatchers.size > 0) {
      const firstWatcherId = Array.from(this.relayScreenWatchers)[0];
      const ackSt = this.relayAckStates.get(firstWatcherId);
      nextTelemetry[`screen:out:${firstWatcherId}`] = this.relaySender.sampleTelemetry(
        firstWatcherId,
        ackSt?.rttMs ?? 0
      );
    }

    for (const slot of this.peers.values()) {
      if (slot.kind !== 'screen') continue;
      if (this.peerStatus.get(slot.key) === 'relay') {
        continue;
      }
      const isOutbound = slot.key.startsWith('screen:out:');
      try {
        const report = await slot.pc.getStats();
        let fps = 0;
        let width = 0;
        let height = 0;
        let bytes = 0;
        let rttMs = 0;
        let jitterMs = 0;
        let packets = 0;
        let lost = 0;
        let codecId = '';
        let encoderImpl = '';
        let encodeTime = 0;
        let framesEncoded = 0;
        let framesDropped = 0;
        let timestamp = Date.now();

        report.forEach((stat) => {
          if (isOutbound && stat.type === 'outbound-rtp' && stat.kind === 'video') {
            fps = stat.framesPerSecond ?? 0;
            width = stat.frameWidth ?? 0;
            height = stat.frameHeight ?? 0;
            bytes = stat.bytesSent ?? 0;
            codecId = stat.codecId ?? '';
            encoderImpl = stat.encoderImplementation ?? '';
            encodeTime = stat.totalEncodeTime ?? 0;
            framesEncoded = stat.framesEncoded ?? 0;
            timestamp = stat.timestamp ?? timestamp;
          } else if (!isOutbound && stat.type === 'inbound-rtp' && stat.kind === 'video') {
            fps = stat.framesPerSecond ?? 0;
            width = stat.frameWidth ?? 0;
            height = stat.frameHeight ?? 0;
            bytes = stat.bytesReceived ?? 0;
            packets = stat.packetsReceived ?? 0;
            lost = stat.packetsLost ?? 0;
            jitterMs = Math.round((stat.jitter ?? 0) * 1000);
            codecId = stat.codecId ?? '';
            encoderImpl = stat.decoderImplementation ?? '';
            framesDropped = stat.framesDropped ?? 0;
            timestamp = stat.timestamp ?? timestamp;
          } else if (isOutbound && stat.type === 'remote-inbound-rtp' && stat.kind === 'video') {
            rttMs = Math.round((stat.roundTripTime ?? 0) * 1000);
            lost = stat.packetsLost ?? lost;
            jitterMs = Math.round((stat.jitter ?? 0) * 1000);
          } else if (stat.type === 'candidate-pair' && stat.state === 'succeeded') {
            if (typeof stat.currentRoundTripTime === 'number') {
              rttMs = Math.round(stat.currentRoundTripTime * 1000);
            }
          }
        });

        let codecName = 'WebRTC';
        if (codecId) {
          const codecStat = report.get(codecId) as { mimeType?: string } | undefined;
          if (codecStat?.mimeType) {
            codecName = codecStat.mimeType.replace('video/', '');
          }
        }

        const dtSec = slot.prevTimestamp > 0 ? Math.max(0.1, (timestamp - slot.prevTimestamp) / 1000) : 1;
        const deltaBytes = slot.prevBytes > 0 ? Math.max(0, bytes - slot.prevBytes) : 0;
        const bitrateMbps = Number(((deltaBytes * 8) / dtSec / 1_000_000).toFixed(2));

        const deltaPackets = Math.max(0, packets - slot.prevPackets);
        const deltaLost = Math.max(0, lost - slot.prevLost);
        const totalPkts = deltaPackets + deltaLost;
        const packetLossPct = totalPkts > 0 ? Number(((deltaLost / totalPkts) * 100).toFixed(2)) : 0;

        const deltaEncTime = Math.max(0, encodeTime - slot.prevEncodeTime);
        const deltaFrames = Math.max(0, framesEncoded - slot.prevFramesEncoded);
        const encodeTimeMs = deltaFrames > 0 ? Number(((deltaEncTime * 1000) / deltaFrames).toFixed(2)) : 0;

        slot.prevBytes = bytes;
        slot.prevTimestamp = timestamp;
        slot.prevPackets = packets;
        slot.prevLost = lost;
        slot.prevEncodeTime = encodeTime;
        slot.prevFramesEncoded = framesEncoded;

        nextTelemetry[slot.key] = {
          role: isOutbound ? 'sender' : 'receiver',
          targetUserId: slot.remoteUserId,
          fps: Math.round(fps * 10) / 10,
          width,
          height,
          bitrateMbps,
          rttMs,
          packetLossPct,
          jitterMs,
          codec: codecName,
          encoderImpl: encoderImpl || (isOutbound ? 'Hardware/WebRTC' : 'Decoder'),
          encodeTimeMs,
          framesDropped,
          timestamp: Date.now()
        };
      } catch {
        // Peer closed mid-poll
      }
    }

    this.onTelemetryUpdate?.(nextTelemetry);
  }
}

export const peerManager = new UnicornPeerManager();
