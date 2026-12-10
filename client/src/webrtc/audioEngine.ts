import { RelayOpusAudioReceiver, RelayOpusAudioSender, type EncodedRelayAudio } from './relayMedia';

export interface AudioPreferences {
  inputDeviceId: string;
  outputDeviceId: string;
  echoCancellation: boolean;
  noiseSuppression: boolean;
  autoGainControl: boolean;
  pttEnabled: boolean;
  pttKey: string;
  vadThreshold: number; // 0..100
  soundEffects: boolean;
}

export const DEFAULT_AUDIO_PREFS: AudioPreferences = {
  inputDeviceId: 'default',
  outputDeviceId: 'default',
  echoCancellation: true,
  noiseSuppression: true,
  autoGainControl: true,
  pttEnabled: false,
  pttKey: 'Space',
  vadThreshold: 4,
  soundEffects: true
};

export type SoundCue =
  | 'join'
  | 'leave'
  | 'mute'
  | 'unmute'
  | 'deafen'
  | 'undeafen'
  | 'stream_start'
  | 'stream_stop'
  | 'ring'
  | 'notification';

interface RemoteAudioSlot {
  stream: MediaStream;
  audioEl: HTMLAudioElement;
  boostSource: MediaStreamAudioSourceNode | null;
  boostGain: GainNode | null;
  volume: number; // 0..2
  cleanup?: () => void;
}

class UnicornAudioEngine {
  private ctx: AudioContext | null = null;
  private localMicStream: MediaStream | null = null;
  private micSource: MediaStreamAudioSourceNode | null = null;
  private micAnalyser: AnalyserNode | null = null;
  private vadTimer: number | null = null;
  private ringTimer: number | null = null;
  private lastVoiceAboveThresholdAt = 0;

  private relayAudioSender: RelayOpusAudioSender | null = null;
  private relayAudioCallback: ((chunk: EncodedRelayAudio) => void) | null = null;
  private relayPlaybackSlots = new Map<string, RelayOpusAudioReceiver>();

  private remoteSlots = new Map<string, RemoteAudioSlot>();
  private userVolumes = new Map<string, number>();

  private muted = false;
  private deafened = false;
  private pttActive = false;
  private speaking = false;
  private prefs: AudioPreferences = { ...DEFAULT_AUDIO_PREFS };
  private onSpeakingChange: ((speaking: boolean, level: number) => void) | null = null;
  private onLocalMicReplaced: ((stream: MediaStream) => void) | null = null;

  private ensureContext(): AudioContext {
    if (!this.ctx) {
      this.ctx = new AudioContext({ latencyHint: 'interactive' });
      void this.applyContextSinkId(this.prefs.outputDeviceId);
    }
    if (this.ctx.state === 'suspended') {
      void this.ctx.resume().catch(() => undefined);
    }
    return this.ctx;
  }

  /**
   * Call synchronously inside click handlers (Join Voice, Accept Call, Watch Stream)
   * so WebAudio autoplay policies never leave relay voice or system audio suspended.
   */
  unlockAudio(): void {
    const ctx = this.ensureContext();
    if (ctx.state === 'suspended') {
      void ctx.resume().catch(() => undefined);
      const unlockOnce = () => {
        void this.ctx?.resume().catch(() => undefined);
      };
      window.addEventListener('pointerdown', unlockOnce, { once: true });
      window.addEventListener('keydown', unlockOnce, { once: true });
    }
  }

  private async applyContextSinkId(deviceId: string): Promise<void> {
    if (!this.ctx) return;
    const sinkCtx = this.ctx as AudioContext & { setSinkId?: (id: string) => Promise<void> };
    if (typeof sinkCtx.setSinkId === 'function') {
      await sinkCtx.setSinkId(deviceId === 'default' || !deviceId ? '' : deviceId).catch(() => undefined);
    }
  }

  setPreferences(next: Partial<AudioPreferences>): void {
    this.prefs = { ...this.prefs, ...next };
    this.syncLocalTrackEnabled();
    if (next.outputDeviceId !== undefined) {
      void this.applyOutputDevice(next.outputDeviceId);
    }
  }

  getPreferences(): AudioPreferences {
    return { ...this.prefs };
  }

  setSpeakingListener(cb: ((speaking: boolean, level: number) => void) | null): void {
    this.onSpeakingChange = cb;
  }

  setLocalMicReplacedListener(cb: ((stream: MediaStream) => void) | null): void {
    this.onLocalMicReplaced = cb;
  }

  canTransmitMic(): boolean {
    return !this.muted && !this.deafened && (!this.prefs.pttEnabled || this.pttActive);
  }

  async startLocalMic(): Promise<MediaStream> {
    const savedRelayCb = this.relayAudioCallback;
    this.stopLocalMic();
    this.relayAudioCallback = savedRelayCb;
    const audioConstraints: MediaTrackConstraints = {
      echoCancellation: this.prefs.echoCancellation,
      noiseSuppression: this.prefs.noiseSuppression,
      autoGainControl: this.prefs.autoGainControl
    };
    if (this.prefs.inputDeviceId && this.prefs.inputDeviceId !== 'default') {
      audioConstraints.deviceId = { exact: this.prefs.inputDeviceId };
    }

    const stream = await navigator.mediaDevices.getUserMedia({
      audio: audioConstraints,
      video: false
    });
    this.localMicStream = stream;

    const ctx = this.ensureContext();
    this.micSource = ctx.createMediaStreamSource(stream);
    this.micAnalyser = ctx.createAnalyser();
    this.micAnalyser.fftSize = 256;
    this.micAnalyser.smoothingTimeConstant = 0.5;
    this.micSource.connect(this.micAnalyser);

    const data = new Uint8Array(this.micAnalyser.frequencyBinCount);
    this.vadTimer = window.setInterval(() => {
      if (!this.micAnalyser) return;
      this.micAnalyser.getByteTimeDomainData(data);
      let sum = 0;
      for (let i = 0; i < data.length; i++) {
        const sample = (data[i] - 128) / 128;
        sum += sample * sample;
      }
      const rms = Math.sqrt(sum / data.length);
      const level = Math.min(100, Math.round(rms * 320));

      const nowMs = Date.now();
      if (level >= this.prefs.vadThreshold) {
        this.lastVoiceAboveThresholdAt = nowMs;
      }

      const canTransmit = this.canTransmitMic();
      const vadActive = nowMs - this.lastVoiceAboveThresholdAt < 650;
      const nowSpeaking = canTransmit && (this.prefs.pttEnabled ? this.pttActive : vadActive);
      if (nowSpeaking !== this.speaking || this.onSpeakingChange) {
        this.speaking = nowSpeaking;
        this.onSpeakingChange?.(nowSpeaking, level);
      }
    }, 20);

    this.syncLocalTrackEnabled();
    if (this.relayAudioCallback) {
      this.startRelayMicCapture(this.relayAudioCallback);
    }
    this.onLocalMicReplaced?.(stream);
    return stream;
  }

  getLocalMicStream(): MediaStream | null {
    return this.localMicStream;
  }

  stopLocalMic(): void {
    this.stopRelayMicCapture();
    if (this.vadTimer !== null) {
      window.clearInterval(this.vadTimer);
      this.vadTimer = null;
    }
    this.micSource?.disconnect();
    this.micAnalyser?.disconnect();
    this.micSource = null;
    this.micAnalyser = null;

    if (this.localMicStream) {
      for (const track of this.localMicStream.getTracks()) {
        track.stop();
      }
      this.localMicStream = null;
    }
    this.speaking = false;
  }

  startRelayMicCapture(onChunk: (chunk: EncodedRelayAudio) => void): void {
    this.stopRelayMicCapture();
    this.relayAudioCallback = onChunk;
    const micTrack = this.localMicStream?.getAudioTracks()[0];
    if (!micTrack) return;

    this.relayAudioSender = new RelayOpusAudioSender({
      track: micTrack,
      bitrate: 48000,
      isVoice: true,
      preRollFrames: 2,
      shouldSend: () =>
        this.canTransmitMic() && (this.prefs.pttEnabled ? this.pttActive : this.speaking),
      onChunk
    });
    this.relayAudioSender.start();
  }

  stopRelayMicCapture(): void {
    this.relayAudioCallback = null;
    if (this.relayAudioSender) {
      this.relayAudioSender.stop();
      this.relayAudioSender = null;
    }
  }

  playRelayVoiceChunk(userId: string, chunk: EncodedRelayAudio): void {
    if (this.deafened) return;
    try {
      let slot = this.relayPlaybackSlots.get(userId);
      if (!slot) {
        slot = new RelayOpusAudioReceiver(
          () => this.ensureContext(),
          this.getUserVolume(userId)
        );
        this.relayPlaybackSlots.set(userId, slot);
      }
      slot.pushChunk(chunk);
    } catch {
      // Ignore transient audio decode error
    }
  }

  clearRelayPlayback(userId?: string): void {
    if (userId) {
      const slot = this.relayPlaybackSlots.get(userId);
      slot?.stop();
      this.relayPlaybackSlots.delete(userId);
      return;
    }
    for (const slot of this.relayPlaybackSlots.values()) {
      slot.stop();
    }
    this.relayPlaybackSlots.clear();
  }

  setMuteDeafen(muted: boolean, deafened: boolean): void {
    this.muted = muted;
    this.deafened = deafened;
    this.syncLocalTrackEnabled();
    for (const [userId, slot] of this.remoteSlots.entries()) {
      this.applySlotVolume(slot, deafened ? 0 : this.getUserVolume(userId));
    }
    for (const [userId, rSlot] of this.relayPlaybackSlots.entries()) {
      rSlot.setVolume(deafened ? 0 : this.getUserVolume(userId));
    }
  }

  setPttPressed(pressed: boolean): void {
    this.pttActive = pressed;
    this.syncLocalTrackEnabled();
  }

  private syncLocalTrackEnabled(): void {
    if (!this.localMicStream) return;
    const enabled = this.canTransmitMic();
    for (const track of this.localMicStream.getAudioTracks()) {
      track.enabled = enabled;
    }
  }

  attachRemoteVoice(userId: string, stream: MediaStream): void {
    this.detachRemoteVoice(userId);
    const vol = this.deafened ? 0 : this.getUserVolume(userId);
    const audioEl = new Audio();
    audioEl.autoplay = true;
    audioEl.muted = false;
    // Play remote WebRTC stream directly on <audio> so Chromium NetEq decodes cleanly
    audioEl.srcObject = stream;
    audioEl.volume = Math.min(1, vol);

    if (this.prefs.outputDeviceId && this.prefs.outputDeviceId !== 'default') {
      const sinkEl = audioEl as HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
      void sinkEl.setSinkId?.(this.prefs.outputDeviceId).catch(() => {
        // Stale/unavailable output device (e.g. unplugged headset): reset to default output
        void sinkEl.setSinkId?.('').catch(() => undefined);
      });
    }

    // Autoplay policy can reject play() when a remote track arrives before
    // any user gesture in this window. Retry on every gesture until the
    // element is actually playing — a one-shot retry is easily consumed too
    // early (while nothing is audible yet), leaving the user hearing nobody.
    function removeResumeListeners() {
      window.removeEventListener('pointerdown', resumePlayback);
      window.removeEventListener('keydown', resumePlayback);
    }
    function resumePlayback() {
      if (!audioEl.paused) {
        removeResumeListeners();
        return;
      }
      void audioEl
        .play()
        .then(() => removeResumeListeners())
        .catch(() => undefined);
    }
    void audioEl.play().catch(() => {
      window.addEventListener('pointerdown', resumePlayback);
      window.addEventListener('keydown', resumePlayback);
    });
    audioEl.addEventListener('playing', removeResumeListeners);
    const cleanup = () => {
      removeResumeListeners();
      audioEl.removeEventListener('playing', removeResumeListeners);
    };

    const slot: RemoteAudioSlot = {
      stream,
      audioEl,
      boostSource: null,
      boostGain: null,
      volume: this.getUserVolume(userId),
      cleanup
    };
    this.applySlotVolume(slot, vol);
    this.remoteSlots.set(userId, slot);
  }

  private applySlotVolume(slot: RemoteAudioSlot, effective: number): void {
    // Keep WebRTC <audio> sink clean without duplicate AudioContext routing (avoids Chromium NetEq silence/phase bugs)
    slot.audioEl.volume = Math.max(0, Math.min(1, effective));
  }

  /** Retry playback for a remote voice element (e.g. after track unmute). */
  resumeRemoteVoice(userId: string): void {
    const slot = this.remoteSlots.get(userId);
    if (slot && slot.audioEl.paused) {
      void slot.audioEl.play().catch(() => undefined);
    }
  }

  detachRemoteVoice(userId: string): void {
    const slot = this.remoteSlots.get(userId);
    if (slot) {
      slot.cleanup?.();
      slot.boostSource?.disconnect();
      slot.boostGain?.disconnect();
      slot.audioEl.pause();
      slot.audioEl.srcObject = null;
      this.remoteSlots.delete(userId);
    }
    this.clearRelayPlayback(userId);
  }

  detachAllRemoteVoices(): void {
    for (const userId of Array.from(this.remoteSlots.keys())) {
      this.detachRemoteVoice(userId);
    }
    this.clearRelayPlayback();
  }

  setUserVolume(userId: string, volumeRatio: number): void {
    const clamped = Math.max(0, Math.min(2, volumeRatio));
    this.userVolumes.set(userId, clamped);
    const effective = this.deafened ? 0 : clamped;
    const slot = this.remoteSlots.get(userId);
    if (slot) {
      slot.volume = clamped;
      this.applySlotVolume(slot, effective);
    }
    const rSlot = this.relayPlaybackSlots.get(userId);
    if (rSlot) {
      rSlot.setVolume(effective);
    }
  }

  getUserVolume(userId: string): number {
    return this.userVolumes.get(userId) ?? 1;
  }

  async applyOutputDevice(deviceId: string): Promise<void> {
    await this.applyContextSinkId(deviceId);
    for (const slot of this.remoteSlots.values()) {
      const sinkEl = slot.audioEl as HTMLAudioElement & { setSinkId?: (id: string) => Promise<void> };
      if (sinkEl.setSinkId) {
        await sinkEl.setSinkId(deviceId === 'default' || !deviceId ? '' : deviceId).catch(() => undefined);
      }
    }
  }

  playCue(cue: SoundCue): void {
    if (!this.prefs.soundEffects) return;
    try {
      const ctx = this.ensureContext();
      const now = ctx.currentTime;
      const tone = (freq: number, start: number, dur: number, gainPeak = 0.08, type: OscillatorType = 'sine') => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = type;
        osc.frequency.setValueAtTime(freq, now + start);
        gain.gain.setValueAtTime(0.0001, now + start);
        gain.gain.exponentialRampToValueAtTime(gainPeak, now + start + 0.015);
        gain.gain.exponentialRampToValueAtTime(0.0001, now + start + dur);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(now + start);
        osc.stop(now + start + dur + 0.02);
      };

      switch (cue) {
        case 'join':
          tone(523.25, 0, 0.09);
          tone(659.25, 0.07, 0.12);
          break;
        case 'leave':
          tone(493.88, 0, 0.09);
          tone(392.0, 0.07, 0.14);
          break;
        case 'mute':
          tone(360, 0, 0.07, 0.06);
          break;
        case 'unmute':
          tone(540, 0, 0.07, 0.06);
          break;
        case 'deafen':
          tone(330, 0, 0.08, 0.06);
          tone(260, 0.06, 0.1, 0.06);
          break;
        case 'undeafen':
          tone(440, 0, 0.08, 0.06);
          tone(587.33, 0.06, 0.1, 0.06);
          break;
        case 'stream_start':
          tone(587.33, 0, 0.08);
          tone(783.99, 0.07, 0.14);
          break;
        case 'stream_stop':
          tone(523.25, 0, 0.08);
          tone(392.0, 0.07, 0.12);
          break;
        case 'ring':
          tone(659.25, 0, 0.18, 0.07, 'triangle');
          tone(880.0, 0.2, 0.24, 0.07, 'triangle');
          break;
        case 'notification':
          tone(880.0, 0, 0.09, 0.07);
          tone(1174.66, 0.08, 0.16, 0.07);
          break;
      }
    } catch {
      // Audio playback blocked before interaction
    }
  }

  startRingLoop(): void {
    this.stopRingLoop();
    this.playCue('ring');
    this.ringTimer = window.setInterval(() => this.playCue('ring'), 2200);
  }

  stopRingLoop(): void {
    if (this.ringTimer !== null) {
      window.clearInterval(this.ringTimer);
      this.ringTimer = null;
    }
  }
}

export const audioEngine = new UnicornAudioEngine();
