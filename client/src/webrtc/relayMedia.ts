import type { StreamCodec, StreamQualityConfig, StreamResolution, StreamTelemetry } from '@unicorn/shared';

export interface EncodedRelayFrame {
  kind: 'key' | 'delta';
  timestamp: number;
  width: number;
  height: number;
  codec: string;
  seq: number;
  data: ArrayBuffer;
}

export interface EncodedRelayAudio {
  data: ArrayBuffer;
  sampleRate: number;
  channels: number;
  codec: 'opus' | 'pcm';
  timestamp: number;
}

type MstpConstructor<T> = new (init: {
  track: MediaStreamTrack;
}) => { readable: ReadableStream<T> };

function getMstp<T>(): MstpConstructor<T> | undefined {
  return (window as unknown as { MediaStreamTrackProcessor?: MstpConstructor<T> })
    .MediaStreamTrackProcessor;
}

// ---- AudioWorklet Jitter Ring Buffer (eliminates main-thread crackles & drift) ----

const JITTER_WORKLET_CODE = `
class UnicornJitterPlayerProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const sr = (options && options.processorOptions && options.processorOptions.sampleRate) || sampleRate || 48000;
    this.cap = Math.max(48000, Math.round(sr));
    this.left = new Float32Array(this.cap);
    this.right = new Float32Array(this.cap);
    this.writeIdx = 0;
    this.readIdx = 0;
    this.available = 0;
    this.targetLead = Math.round(sr * 0.06);
    this.minLead = Math.round(sr * 0.05);
    this.maxLead = Math.round(sr * 0.12);
    this.maxQueued = Math.round(sr * 0.19);
    this.primed = false;
    this.smoothFrames = 0;
    this.channels = 1;

    this.port.onmessage = (e) => {
      const msg = e.data;
      if (!msg || msg.type !== 'pcm') return;
      const ch0 = msg.ch0;
      const ch1 = msg.ch1 || ch0;
      this.channels = msg.ch1 ? 2 : 1;
      const n = ch0.length;
      for (let i = 0; i < n; i++) {
        this.left[this.writeIdx] = ch0[i];
        this.right[this.writeIdx] = ch1[i];
        this.writeIdx = (this.writeIdx + 1) % this.cap;
      }
      this.available = Math.min(this.cap, this.available + n);
      if (this.available > this.maxQueued) {
        const drop = this.available - this.targetLead;
        this.readIdx = (this.readIdx + drop) % this.cap;
        this.available -= drop;
      }
    };
  }

  process(_inputs, outputs) {
    const out = outputs[0];
    if (!out || out.length === 0) return true;
    const outL = out[0];
    const outR = out.length > 1 ? out[1] : null;
    const blockLen = outL.length;

    if (!this.primed) {
      if (this.available < this.targetLead) {
        outL.fill(0);
        if (outR) outR.fill(0);
        return true;
      }
      this.primed = true;
    }

    if (this.available < blockLen) {
      for (let i = 0; i < blockLen; i++) {
        if (this.available > 0) {
          outL[i] = this.left[this.readIdx];
          if (outR) outR[i] = this.right[this.readIdx];
          this.readIdx = (this.readIdx + 1) % this.cap;
          this.available--;
        } else {
          outL[i] = 0;
          if (outR) outR[i] = 0;
        }
      }
      this.primed = false;
      this.smoothFrames = 0;
      this.targetLead = Math.min(this.maxLead, this.targetLead + Math.round(sampleRate * 0.015));
      return true;
    }

    for (let i = 0; i < blockLen; i++) {
      outL[i] = this.left[this.readIdx];
      if (outR) outR[i] = this.right[this.readIdx];
      this.readIdx = (this.readIdx + 1) % this.cap;
    }
    this.available -= blockLen;
    this.smoothFrames += blockLen;
    if (this.smoothFrames > sampleRate * 8 && this.targetLead > this.minLead) {
      this.targetLead = Math.max(this.minLead, this.targetLead - Math.round(sampleRate * 0.005));
      this.smoothFrames = 0;
    }
    return true;
  }
}
registerProcessor('unicorn-jitter-player', UnicornJitterPlayerProcessor);
`;

const workletReadyByContext = new WeakMap<AudioContext, Promise<boolean>>();

function ensureJitterWorklet(ctx: AudioContext): Promise<boolean> {
  const existing = workletReadyByContext.get(ctx);
  if (existing) return existing;

  const p = (async () => {
    if (!ctx.audioWorklet) return false;
    const blob = new Blob([JITTER_WORKLET_CODE], { type: 'application/javascript' });
    const url = URL.createObjectURL(blob);
    try {
      await ctx.audioWorklet.addModule(url);
      return true;
    } catch {
      return false;
    } finally {
      URL.revokeObjectURL(url);
    }
  })();

  workletReadyByContext.set(ctx, p);
  return p;
}

function resampleFloat32(
  input: Float32Array<ArrayBuffer>,
  fromRate: number,
  toRate: number
): Float32Array<ArrayBuffer> {
  if (fromRate === toRate || input.length === 0) return input;
  const ratio = fromRate / toRate;
  const outLen = Math.max(1, Math.round(input.length / ratio));
  const out = new Float32Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const pos = i * ratio;
    const idx = Math.floor(pos);
    const frac = pos - idx;
    const a = input[idx] ?? 0;
    const b = input[Math.min(input.length - 1, idx + 1)] ?? a;
    out[i] = a + (b - a) * frac;
  }
  return out;
}

// ---- Opus / PCM Relay Audio ----

export class RelayOpusAudioSender {
  private readonly track: MediaStreamTrack;
  private readonly onChunk: (chunk: EncodedRelayAudio) => void;
  private readonly shouldSend: () => boolean;
  private readonly bitrate: number;
  private readonly isVoice: boolean;
  private readonly preRollFrames: number;

  private stopped = false;
  private reader: ReadableStreamDefaultReader<AudioData> | null = null;
  private encoder: AudioEncoder | null = null;
  private preRoll: AudioData[] = [];
  private wasSending = false;

  private fallbackCtx: AudioContext | null = null;
  private fallbackSrc: MediaStreamAudioSourceNode | null = null;
  private fallbackProc: ScriptProcessorNode | null = null;
  private fallbackSink: GainNode | null = null;

  constructor(options: {
    track: MediaStreamTrack;
    bitrate?: number;
    isVoice?: boolean;
    preRollFrames?: number;
    shouldSend: () => boolean;
    onChunk: (chunk: EncodedRelayAudio) => void;
  }) {
    this.track = options.track;
    this.bitrate = options.bitrate ?? 48000;
    this.isVoice = options.isVoice ?? true;
    this.preRollFrames = options.preRollFrames ?? (this.isVoice ? 2 : 0);
    this.shouldSend = options.shouldSend;
    this.onChunk = options.onChunk;
  }

  start(): void {
    const Mstp = getMstp<AudioData>();
    if (typeof AudioEncoder !== 'undefined' && Mstp) {
      void this.startWebCodecs(Mstp);
    } else {
      this.startPcmFallback();
    }
  }

  private async configureOpusEncoder(sr: number, ch: number): Promise<AudioEncoder> {
    const encoder = new AudioEncoder({
      output: (chunk) => {
        if (this.stopped) return;
        const buf = new ArrayBuffer(chunk.byteLength);
        chunk.copyTo(buf);
        this.onChunk({
          data: buf,
          sampleRate: sr,
          channels: ch,
          codec: 'opus',
          timestamp: chunk.timestamp
        });
      },
      error: () => {
        // Transient encode errors are ignored; next frame recovers
      }
    });

    const preferredCfg: AudioEncoderConfig & { opus?: Record<string, unknown> } = {
      codec: 'opus',
      sampleRate: sr,
      numberOfChannels: ch,
      bitrate: this.bitrate,
      opus: {
        frameDuration: 20000,
        signal: this.isVoice ? 'voice' : 'music',
        application: this.isVoice ? 'voip' : 'audio',
        useinbandfec: true
      }
    };

    try {
      const support = await AudioEncoder.isConfigSupported(preferredCfg);
      if (support.supported) {
        encoder.configure(preferredCfg);
        return encoder;
      }
    } catch {
      // Fallback to standard opus config
    }

    encoder.configure({
      codec: 'opus',
      sampleRate: sr,
      numberOfChannels: ch,
      bitrate: this.bitrate
    });
    return encoder;
  }

  private encodeAudioFrame(ad: AudioData): void {
    if (!this.encoder || this.encoder.encodeQueueSize > 4) return;
    try {
      this.encoder.encode(ad);
    } catch {
      // Skip frame on transient busy error
    }
  }

  private async startWebCodecs(Mstp: MstpConstructor<AudioData>): Promise<void> {
    try {
      const proc = new Mstp({ track: this.track });
      const reader = proc.readable.getReader();
      this.reader = reader;

      while (!this.stopped) {
        const { value: audioData, done } = await reader.read();
        if (done || !audioData) break;

        if (!this.encoder) {
          const sr = audioData.sampleRate;
          const ch = Math.min(2, Math.max(1, audioData.numberOfChannels));
          this.encoder = await this.configureOpusEncoder(sr, ch);
          if (this.stopped) {
            audioData.close();
            break;
          }
        }

        const active = this.shouldSend();
        if (active) {
          if (!this.wasSending && this.preRoll.length > 0) {
            while (this.preRoll.length > 0) {
              const pre = this.preRoll.shift()!;
              this.encodeAudioFrame(pre);
              pre.close();
            }
          }
          this.wasSending = true;
          this.encodeAudioFrame(audioData);
          audioData.close();
        } else {
          this.wasSending = false;
          if (this.preRollFrames > 0) {
            this.preRoll.push(audioData);
            while (this.preRoll.length > this.preRollFrames) {
              this.preRoll.shift()?.close();
            }
          } else {
            audioData.close();
          }
        }
      }
    } catch {
      if (!this.stopped) {
        this.startPcmFallback();
      }
    }
  }

  private startPcmFallback(): void {
    try {
      const ctx = new AudioContext({ latencyHint: 'interactive' });
      const stream = new MediaStream([this.track]);
      const src = ctx.createMediaStreamSource(stream);
      const proc = ctx.createScriptProcessor(2048, 1, 1);
      const sink = ctx.createGain();
      sink.gain.value = 0;

      const targetRate = 16000;
      const ratio = ctx.sampleRate / targetRate;
      const step = Math.max(1, Math.round(ratio));

      proc.onaudioprocess = (ev) => {
        if (this.stopped || !this.shouldSend()) return;
        const input = ev.inputBuffer.getChannelData(0);
        const outLen = Math.floor(input.length / ratio);
        const pcm = new Int16Array(outLen);
        for (let i = 0; i < outLen; i++) {
          const start = Math.floor(i * ratio);
          let acc = 0;
          let cnt = 0;
          for (let j = 0; j < step && start + j < input.length; j++) {
            acc += input[start + j];
            cnt++;
          }
          const avg = cnt > 0 ? acc / cnt : 0;
          const clamped = Math.max(-1, Math.min(1, avg));
          pcm[i] = clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff;
        }
        this.onChunk({
          data: pcm.buffer,
          sampleRate: targetRate,
          channels: 1,
          codec: 'pcm',
          timestamp: Date.now()
        });
      };

      src.connect(proc);
      proc.connect(sink);
      sink.connect(ctx.destination);
      this.fallbackCtx = ctx;
      this.fallbackSrc = src;
      this.fallbackProc = proc;
      this.fallbackSink = sink;
    } catch {
      // Ignore fallback error
    }
  }

  stop(): void {
    this.stopped = true;
    while (this.preRoll.length > 0) {
      this.preRoll.shift()?.close();
    }
    if (this.reader) {
      void this.reader.cancel().catch(() => undefined);
      this.reader = null;
    }
    if (this.encoder) {
      try {
        this.encoder.close();
      } catch {
        // Ignore
      }
      this.encoder = null;
    }
    if (this.fallbackProc) {
      this.fallbackProc.onaudioprocess = null;
      this.fallbackProc.disconnect();
      this.fallbackProc = null;
    }
    this.fallbackSrc?.disconnect();
    this.fallbackSink?.disconnect();
    this.fallbackSrc = null;
    this.fallbackSink = null;
    if (this.fallbackCtx) {
      void this.fallbackCtx.close().catch(() => undefined);
      this.fallbackCtx = null;
    }
  }
}

export class RelayOpusAudioReceiver {
  private readonly getContext: () => AudioContext;
  private readonly gainNode: GainNode;
  private workletNode: AudioWorkletNode | null = null;
  private workletFailed = false;
  private decoder: AudioDecoder | null = null;
  private configuredKey = '';
  private nextTime = 0;
  private stopped = false;

  constructor(getContext: () => AudioContext, initialVolume: number) {
    this.getContext = getContext;
    const ctx = getContext();
    this.gainNode = ctx.createGain();
    this.gainNode.gain.value = initialVolume;
    this.gainNode.connect(ctx.destination);
    this.nextTime = ctx.currentTime + 0.065;

    void ensureJitterWorklet(ctx).then((ok) => {
      if (!ok || this.stopped) {
        this.workletFailed = true;
        return;
      }
      try {
        const node = new AudioWorkletNode(ctx, 'unicorn-jitter-player', {
          numberOfInputs: 0,
          numberOfOutputs: 1,
          outputChannelCount: [2],
          processorOptions: { sampleRate: ctx.sampleRate }
        });
        node.connect(this.gainNode);
        this.workletNode = node;
      } catch {
        this.workletFailed = true;
      }
    });
  }

  setVolume(volume: number): void {
    this.gainNode.gain.value = Math.max(0, Math.min(2, volume));
  }

  pushChunk(chunk: EncodedRelayAudio): void {
    if (this.stopped) return;
    if (chunk.codec === 'opus' && typeof AudioDecoder !== 'undefined') {
      const ch = Math.min(2, Math.max(1, chunk.channels || 1));
      const key = `${chunk.sampleRate}:${ch}`;
      if (!this.decoder || this.configuredKey !== key) {
        this.closeDecoder();
        this.configuredKey = key;
        this.decoder = new AudioDecoder({
          output: (ad) => {
            this.enqueueAudioData(ad);
            ad.close();
          },
          error: () => {
            this.configuredKey = '';
          }
        });
        this.decoder.configure({
          codec: 'opus',
          sampleRate: chunk.sampleRate,
          numberOfChannels: ch
        });
      }
      try {
        this.decoder.decode(
          new EncodedAudioChunk({
            type: 'key',
            timestamp: chunk.timestamp,
            data: chunk.data
          })
        );
      } catch {
        this.configuredKey = '';
      }
      return;
    }

    const int16 = new Int16Array(chunk.data);
    if (int16.length === 0) return;
    const plane = new Float32Array(int16.length);
    for (let i = 0; i < int16.length; i++) {
      plane[i] = int16[i] / 32768;
    }
    this.pushPcmPlanes([plane], chunk.sampleRate);
  }

  private enqueueAudioData(ad: AudioData): void {
    const chCount = Math.min(2, Math.max(1, ad.numberOfChannels));
    const planes: Float32Array<ArrayBuffer>[] = [];
    for (let c = 0; c < chCount; c++) {
      const plane = new Float32Array(ad.numberOfFrames);
      ad.copyTo(plane, { planeIndex: c, format: 'f32-planar' });
      planes.push(plane);
    }
    this.pushPcmPlanes(planes, ad.sampleRate);
  }

  private pushPcmPlanes(planes: Float32Array<ArrayBuffer>[], srcRate: number): void {
    const ctx = this.getContext();
    const targetRate = ctx.sampleRate;
    const ch0 = srcRate === targetRate ? planes[0] : resampleFloat32(planes[0], srcRate, targetRate);
    const ch1 =
      planes.length > 1
        ? srcRate === targetRate
          ? planes[1]
          : resampleFloat32(planes[1], srcRate, targetRate)
        : null;

    if (this.workletNode) {
      const transfers: ArrayBuffer[] = [ch0.buffer];
      if (ch1) transfers.push(ch1.buffer);
      this.workletNode.port.postMessage({ type: 'pcm', ch0, ch1 }, transfers);
      return;
    }

    if (!this.workletFailed && ctx.currentTime === 0 && ctx.state === 'suspended') {
      return;
    }

    // Immediate fallback when Worklet is still loading or unsupported
    const buf = ctx.createBuffer(ch1 ? 2 : 1, ch0.length, targetRate);
    buf.getChannelData(0).set(ch0);
    if (ch1) buf.getChannelData(1).set(ch1);

    const now = ctx.currentTime;
    if (this.nextTime < now || this.nextTime - now > 0.24) {
      this.nextTime = now + 0.065;
    }
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(this.gainNode);
    src.start(this.nextTime);
    this.nextTime += buf.duration;
  }

  private closeDecoder(): void {
    if (this.decoder) {
      try {
        this.decoder.close();
      } catch {
        // Ignore
      }
      this.decoder = null;
    }
  }

  stop(): void {
    this.stopped = true;
    this.closeDecoder();
    if (this.workletNode) {
      this.workletNode.disconnect();
      this.workletNode = null;
    }
    this.gainNode.disconnect();
  }
}

// ---- WebCodecs 60 FPS Source Relay Video ----

interface SelectedRelayCodec {
  codec: string;
  label: string;
  avcFormat?: 'annexb';
  hardwareAcceleration: HardwareAcceleration;
}

const CODEC_PROBE_TABLE: Record<StreamCodec, Array<{ codec: string; label: string; avcFormat?: 'annexb' }>> = {
  auto: [
    // H264 first: hardware encode is ubiquitous, while VP9/AV1 often fall
    // back to software at high resolutions (~200ms+/frame at 1600p), which
    // starved the relay to ~1 FPS. isConfigSupported cannot distinguish
    // hardware from software fallback for 'prefer-hardware'.
    { codec: 'avc1.640033', label: 'H264', avcFormat: 'annexb' },
    { codec: 'avc1.4d002a', label: 'H264', avcFormat: 'annexb' },
    { codec: 'vp09.00.50.08', label: 'VP9' },
    { codec: 'vp09.00.41.08', label: 'VP9' },
    { codec: 'av01.0.13M.08', label: 'AV1' },
    { codec: 'vp8', label: 'VP8' }
  ],
  VP9: [
    { codec: 'vp09.00.50.08', label: 'VP9' },
    { codec: 'vp09.00.41.08', label: 'VP9' },
    { codec: 'av01.0.13M.08', label: 'AV1' },
    { codec: 'avc1.640033', label: 'H264', avcFormat: 'annexb' },
    { codec: 'vp8', label: 'VP8' }
  ],
  AV1: [
    { codec: 'av01.0.13M.08', label: 'AV1' },
    { codec: 'av01.0.08M.08', label: 'AV1' },
    { codec: 'vp09.00.50.08', label: 'VP9' },
    { codec: 'avc1.640033', label: 'H264', avcFormat: 'annexb' },
    { codec: 'vp8', label: 'VP8' }
  ],
  H264: [
    { codec: 'avc1.640033', label: 'H264', avcFormat: 'annexb' },
    { codec: 'avc1.4d0032', label: 'H264', avcFormat: 'annexb' },
    { codec: 'avc1.42E02A', label: 'H264', avcFormat: 'annexb' },
    { codec: 'vp09.00.50.08', label: 'VP9' },
    { codec: 'vp8', label: 'VP8' }
  ]
};

async function selectBestRelayEncoder(
  width: number,
  height: number,
  fps: number,
  bitrate: number,
  preferred: StreamCodec
): Promise<SelectedRelayCodec> {
  const candidates = CODEC_PROBE_TABLE[preferred] ?? CODEC_PROBE_TABLE.auto;
  const hwModes: HardwareAcceleration[] = ['prefer-hardware', 'no-preference'];

  for (const cand of candidates) {
    for (const hw of hwModes) {
      const cfg: VideoEncoderConfig = {
        codec: cand.codec,
        width,
        height,
        bitrate,
        framerate: fps,
        latencyMode: 'realtime',
        hardwareAcceleration: hw,
        ...(cand.avcFormat ? { avc: { format: cand.avcFormat } } : {})
      };
      try {
        const res = await VideoEncoder.isConfigSupported(cfg);
        if (res.supported) {
          return {
            codec: cand.codec,
            label: cand.label,
            avcFormat: cand.avcFormat,
            hardwareAcceleration: hw
          };
        }
      } catch {
        // Try next candidate
      }
    }
  }
  return { codec: 'vp8', label: 'VP8', hardwareAcceleration: 'no-preference' };
}

function getTargetDimensions(
  rawW: number,
  rawH: number,
  resolution: StreamResolution
): { width: number; height: number; scaled: boolean } {
  const capByPreset: Record<StreamResolution, { w: number; h: number } | null> = {
    source: null,
    '2160p': { w: 3840, h: 2160 },
    '1440p': { w: 2560, h: 1440 },
    '1080p': { w: 1920, h: 1080 },
    '720p': { w: 1280, h: 720 }
  };
  const cap = capByPreset[resolution];
  const scale = cap && (rawW > cap.w || rawH > cap.h) ? Math.min(cap.w / rawW, cap.h / rawH) : 1;
  const width = Math.max(2, Math.floor((rawW * scale) / 2) * 2);
  const height = Math.max(2, Math.floor((rawH * scale) / 2) * 2);
  return { width, height, scaled: scale < 0.995 };
}

export class RelayScreenSender {
  private readonly stream: MediaStream;
  private config: StreamQualityConfig;
  private readonly canSendFrame: () => boolean;
  private readonly getCongestionState: () => 'good' | 'busy';
  private readonly onFrame: (frame: EncodedRelayFrame) => void;
  private readonly onAudio: (audio: EncodedRelayAudio) => void;

  private encoder: VideoEncoder | null = null;
  private configuring = false;
  private configuredKey = '';
  private selectedCodec: SelectedRelayCodec = {
    codec: 'vp9',
    label: 'VP9',
    hardwareAcceleration: 'no-preference'
  };

  private reader: ReadableStreamDefaultReader<VideoFrame> | null = null;
  private scaleCanvas: OffscreenCanvas | null = null;
  private scaleCtx: OffscreenCanvasRenderingContext2D | null = null;
  private fallbackVideoEl: HTMLVideoElement | null = null;
  private fallbackTimer: number | null = null;

  private seqCounter = 0;
  private frameCounter = 0;
  private forceNextKeyframe = true;
  private nextFrameDeadlineMs = 0;
  private currentBitrateBps: number;
  private lastAimdAt = performance.now();
  private stopped = false;

  // Live sender stats
  private framesEncodedWindow = 0;
  private bytesEncodedWindow = 0;
  private framesDroppedWindow = 0;
  private totalDroppedFrames = 0;
  private lastStatsAt = performance.now();
  private lastSampled = {
    fps: 0,
    width: 0,
    height: 0,
    bitrateMbps: 0,
    codec: 'VP9 (Relay)',
    dropped: 0
  };

  private audioSender: RelayOpusAudioSender | null = null;

  constructor(options: {
    stream: MediaStream;
    config: StreamQualityConfig;
    canSendFrame: () => boolean;
    getCongestionState?: () => 'good' | 'busy';
    onFrame: (frame: EncodedRelayFrame) => void;
    onAudio: (audio: EncodedRelayAudio) => void;
  }) {
    this.stream = options.stream;
    this.config = { ...options.config };
    this.canSendFrame = options.canSendFrame;
    this.getCongestionState = options.getCongestionState ?? (() => 'good');
    this.onFrame = options.onFrame;
    this.onAudio = options.onAudio;
    // Start conservatively at 35% of max target (~8.75 Mbps on 25 Mbps) to avoid bufferbloat, then AIMD ramp
    const ceiling = Math.min(18_000_000, this.config.maxBitrateKbps * 1000);
    this.currentBitrateBps = Math.min(ceiling, Math.max(4_000_000, Math.round(ceiling * 0.45)));
  }

  requestKeyframe(): void {
    this.forceNextKeyframe = true;
  }

  updateConfig(patch: Partial<StreamQualityConfig>): void {
    this.config = { ...this.config, ...patch };
    if (patch.codec !== undefined) {
      this.configuredKey = '';
      this.forceNextKeyframe = true;
    }
    if (patch.maxBitrateKbps !== undefined) {
      const ceiling = Math.min(18_000_000, this.config.maxBitrateKbps * 1000);
      this.currentBitrateBps = Math.min(ceiling, Math.max(2_500_000, this.currentBitrateBps));
      if (this.encoder && this.lastSampled.width > 0) {
        this.reconfigureEncoderBitrate(this.lastSampled.width, this.lastSampled.height);
      }
    }
  }

  private getRelayFps(): number {
    return Math.min(60, Math.max(15, this.config.fps));
  }

  private reconfigureEncoderBitrate(width: number, height: number): void {
    if (!this.encoder || this.stopped) return;
    try {
      this.encoder.configure({
        codec: this.selectedCodec.codec,
        width,
        height,
        bitrate: this.currentBitrateBps,
        framerate: this.getRelayFps(),
        latencyMode: 'realtime',
        hardwareAcceleration: this.selectedCodec.hardwareAcceleration,
        ...(this.selectedCodec.avcFormat ? { avc: { format: this.selectedCodec.avcFormat } } : {})
      });
    } catch {
      // Ignore transient configure errors
    }
  }

  async start(): Promise<void> {
    if (this.stopped || typeof VideoEncoder === 'undefined') return;
    const videoTrack = this.stream.getVideoTracks()[0];
    if (!videoTrack) return;

    const audioTrack = this.stream.getAudioTracks()[0];
    if (audioTrack) {
      this.audioSender = new RelayOpusAudioSender({
        track: audioTrack,
        bitrate: 96000,
        isVoice: false,
        preRollFrames: 0,
        shouldSend: () => !this.stopped,
        onChunk: this.onAudio
      });
      this.audioSender.start();
    }

    const Mstp = getMstp<VideoFrame>();
    if (Mstp) {
      const proc = new Mstp({ track: videoTrack });
      const reader = proc.readable.getReader();
      this.reader = reader;

      while (!this.stopped) {
        const { value: srcFrame, done } = await reader.read();
        if (done || !srcFrame) break;
        await this.processCapturedFrame(srcFrame);
        srcFrame.close();
      }
      return;
    }

    // Fallback when MediaStreamTrackProcessor is unavailable
    const videoEl = document.createElement('video');
    videoEl.muted = true;
    videoEl.playsInline = true;
    videoEl.srcObject = this.stream;
    this.fallbackVideoEl = videoEl;
    await videoEl.play().catch(() => undefined);

    const startedAt = performance.now();
    this.fallbackTimer = window.setInterval(() => {
      if (this.stopped || videoEl.readyState < 2) return;
      try {
        const frame = new VideoFrame(videoEl, {
          timestamp: Math.round((performance.now() - startedAt) * 1000)
        });
        void this.processCapturedFrame(frame).finally(() => frame.close());
      } catch {
        // Skip dropped frame
      }
    }, Math.round(1000 / this.getRelayFps()));
  }

  private async processCapturedFrame(srcFrame: VideoFrame): Promise<void> {
    if (this.stopped || this.configuring) return;

    const relayFps = this.getRelayFps();
    const minIntervalMs = 1000 / relayFps;
    const now = performance.now();

    // Phase-locked frame pacing (keeps smooth 60 FPS even on 300Hz capture without cutting jittery 15ms deltas)
    if (this.nextFrameDeadlineMs === 0 || now - this.nextFrameDeadlineMs > minIntervalMs * 2.5) {
      this.nextFrameDeadlineMs = now + minIntervalMs;
    } else if (now < this.nextFrameDeadlineMs - minIntervalMs * 0.35) {
      return;
    } else {
      this.nextFrameDeadlineMs = Math.max(now + minIntervalMs * 0.55, this.nextFrameDeadlineMs + minIntervalMs);
    }

    // Backpressure & congestion adaptation BEFORE encoding so reference delta chain is never broken
    const congested = !this.canSendFrame() || (this.encoder ? this.encoder.encodeQueueSize > 4 : false);
    if (now - this.lastAimdAt >= 450) {
      this.lastAimdAt = now;
      const ceiling = Math.min(18_000_000, this.config.maxBitrateKbps * 1000);
      const busy = congested || this.getCongestionState() === 'busy' || this.framesDroppedWindow > 2;
      if (busy) {
        const reduced = Math.max(2_000_000, Math.round(this.currentBitrateBps * 0.72));
        if (reduced !== this.currentBitrateBps && this.lastSampled.width > 0) {
          this.currentBitrateBps = reduced;
          this.reconfigureEncoderBitrate(this.lastSampled.width, this.lastSampled.height);
        }
      } else if (this.currentBitrateBps < ceiling) {
        const increased = Math.min(ceiling, Math.round(this.currentBitrateBps * 1.15));
        if (increased !== this.currentBitrateBps && this.lastSampled.width > 0) {
          this.currentBitrateBps = increased;
          this.reconfigureEncoderBitrate(this.lastSampled.width, this.lastSampled.height);
        }
      }
      this.framesDroppedWindow = 0;
    }

    if (congested) {
      this.framesDroppedWindow++;
      this.totalDroppedFrames++;
      return;
    }

    const rawW = srcFrame.displayWidth || srcFrame.codedWidth || 1920;
    const rawH = srcFrame.displayHeight || srcFrame.codedHeight || 1080;
    const target = getTargetDimensions(rawW, rawH, this.config.resolution);
    // Relay is the NAT fallback path: cap encode size at 1080p unless a
    // hardware H264 encoder was selected (those keep up at native res;
    // software VP9/AV1 at 1600p otherwise collapses to ~1 FPS). Once the
    // encoder is configured with H264, dims grow to the config resolution
    // and the configKey change reconfigures the encoder automatically.
    const isHwH264 =
      this.selectedCodec.label === 'H264' &&
      this.selectedCodec.hardwareAcceleration === 'prefer-hardware';
    const relayScale = isHwH264 ? 1 : Math.min(1, 1920 / target.width, 1080 / target.height);
    const width = Math.max(2, Math.floor((target.width * relayScale) / 2) * 2);
    const height = Math.max(2, Math.floor((target.height * relayScale) / 2) * 2);
    const scaled = target.scaled || relayScale < 0.995;
    const configKey = `${this.config.codec}:${width}x${height}:${relayFps}`;

    if (!this.encoder || this.configuredKey !== configKey) {
      this.configuring = true;
      try {
        await this.setupEncoder(width, height, relayFps, configKey);
      } finally {
        this.configuring = false;
      }
      if (this.stopped || !this.encoder) return;
    }

    let frameToEncode = srcFrame;
    let scaledFrame: VideoFrame | null = null;
    if (scaled && typeof OffscreenCanvas !== 'undefined') {
      if (!this.scaleCanvas || this.scaleCanvas.width !== width || this.scaleCanvas.height !== height) {
        this.scaleCanvas = new OffscreenCanvas(width, height);
        this.scaleCtx = this.scaleCanvas.getContext('2d');
      }
      if (this.scaleCtx) {
        this.scaleCtx.drawImage(srcFrame, 0, 0, width, height);
        scaledFrame = new VideoFrame(this.scaleCanvas, { timestamp: srcFrame.timestamp });
        frameToEncode = scaledFrame;
      }
    }

    try {
      // Reliable TCP tunnel needs keyframes only on demand or every ~8 seconds (never periodic 1s spikes)
      const kfInterval = relayFps * 8;
      const keyFrame = this.forceNextKeyframe || this.frameCounter === 0 || this.frameCounter % kfInterval === 0;
      this.forceNextKeyframe = false;
      this.frameCounter++;
      this.encoder.encode(frameToEncode, { keyFrame });
    } catch {
      // Request clean keyframe recovery on transient encoder error
      this.forceNextKeyframe = true;
    } finally {
      scaledFrame?.close();
    }
  }

  private async setupEncoder(
    width: number,
    height: number,
    relayFps: number,
    configKey: string
  ): Promise<void> {
    if (this.encoder) {
      try {
        this.encoder.close();
      } catch {
        // Ignore
      }
      this.encoder = null;
    }

    this.selectedCodec = await selectBestRelayEncoder(
      width,
      height,
      relayFps,
      this.currentBitrateBps,
      this.config.codec
    );
    if (this.stopped) return;

    this.configuredKey = configKey;
    this.forceNextKeyframe = true;
    this.frameCounter = 0;

    const codecString = this.selectedCodec.codec;
    const encoder = new VideoEncoder({
      output: (chunk) => {
        if (this.stopped) return;
        const buf = new ArrayBuffer(chunk.byteLength);
        chunk.copyTo(buf);
        const seq = this.seqCounter++;
        this.framesEncodedWindow++;
        this.bytesEncodedWindow += buf.byteLength;
        this.onFrame({
          kind: chunk.type,
          timestamp: chunk.timestamp,
          width,
          height,
          codec: codecString,
          seq,
          data: buf
        });
      },
      error: () => {
        this.configuredKey = '';
        this.forceNextKeyframe = true;
      }
    });

    encoder.configure({
      codec: codecString,
      width,
      height,
      bitrate: this.currentBitrateBps,
      framerate: relayFps,
      latencyMode: 'realtime',
      hardwareAcceleration: this.selectedCodec.hardwareAcceleration,
      ...(this.selectedCodec.avcFormat ? { avc: { format: this.selectedCodec.avcFormat } } : {})
    });
    this.encoder = encoder;
    this.lastSampled.width = width;
    this.lastSampled.height = height;
    this.lastSampled.codec = `${this.selectedCodec.label} (Relay)`;
  }

  sampleTelemetry(targetUserId: string, rttMs = 0): StreamTelemetry {
    const now = performance.now();
    const dt = Math.max(0.2, (now - this.lastStatsAt) / 1000);
    if (dt >= 0.8) {
      this.lastSampled = {
        ...this.lastSampled,
        fps: Math.round((this.framesEncodedWindow / dt) * 10) / 10,
        bitrateMbps: Number(((this.bytesEncodedWindow * 8) / dt / 1_000_000).toFixed(2)),
        codec: `${this.selectedCodec.label} (Relay)`,
        dropped: this.totalDroppedFrames
      };
      this.framesEncodedWindow = 0;
      this.bytesEncodedWindow = 0;
      this.lastStatsAt = now;
    }

    return {
      role: 'sender',
      targetUserId,
      fps: this.lastSampled.fps,
      width: this.lastSampled.width,
      height: this.lastSampled.height,
      bitrateMbps: this.lastSampled.bitrateMbps,
      rttMs,
      packetLossPct: 0,
      jitterMs: 0,
      codec: this.lastSampled.codec,
      encoderImpl:
        this.selectedCodec.hardwareAcceleration === 'prefer-hardware'
          ? 'GPU WebCodecs Relay'
          : 'WebCodecs 60FPS Relay',
      encodeTimeMs: 0,
      framesDropped: this.lastSampled.dropped,
      timestamp: Date.now()
    };
  }

  stop(): void {
    this.stopped = true;
    this.audioSender?.stop();
    this.audioSender = null;
    if (this.reader) {
      void this.reader.cancel().catch(() => undefined);
      this.reader = null;
    }
    if (this.fallbackTimer !== null) {
      window.clearInterval(this.fallbackTimer);
      this.fallbackTimer = null;
    }
    if (this.fallbackVideoEl) {
      this.fallbackVideoEl.pause();
      this.fallbackVideoEl.srcObject = null;
      this.fallbackVideoEl = null;
    }
    if (this.encoder) {
      try {
        this.encoder.close();
      } catch {
        // Ignore
      }
      this.encoder = null;
    }
  }
}

type TrackGenerator = MediaStreamTrack & {
  writable: WritableStream<VideoFrame>;
};

function friendlyCodecLabel(codec: string): string {
  if (codec.startsWith('vp09') || codec === 'vp9') return 'VP9 (Relay)';
  if (codec.startsWith('av01')) return 'AV1 (Relay)';
  if (codec.startsWith('avc1')) return 'H264 (Relay)';
  if (codec === 'vp8') return 'VP8 (Relay)';
  return `${codec} (Relay)`;
}

export class RelayScreenReceiver {
  readonly stream: MediaStream;
  private readonly onNeedKeyframe?: () => void;
  private generator: TrackGenerator | null = null;
  private writer: WritableStreamDefaultWriter<VideoFrame> | null = null;

  // Canvas captureStream(0) fallback when MediaStreamTrackGenerator is unavailable
  private canvas: HTMLCanvasElement | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;
  private canvasTrack: (MediaStreamTrack & { requestFrame?: () => void }) | null = null;

  private decoder: VideoDecoder | null = null;
  private configuredKey = '';
  private gotFirstKeyframe = false;
  private lastNeedKfAt = 0;
  private lastCodecName = 'Relay';
  private lastWidth = 0;
  private lastHeight = 0;

  private framesInWindow = 0;
  private bytesInWindow = 0;
  private droppedFrames = 0;
  private lastWindowAt = performance.now();
  private lastStats = {
    fps: 0,
    width: 0,
    height: 0,
    bitrateMbps: 0
  };

  constructor(options?: { onNeedKeyframe?: () => void }) {
    this.onNeedKeyframe = options?.onNeedKeyframe;

    const Mstg = (window as unknown as {
      MediaStreamTrackGenerator?: new (init: { kind: 'video' }) => TrackGenerator;
    }).MediaStreamTrackGenerator;

    if (Mstg) {
      try {
        const gen = new Mstg({ kind: 'video' });
        this.generator = gen;
        this.writer = gen.writable.getWriter();
        this.stream = new MediaStream([gen]);
        return;
      } catch {
        // Fall through to canvas path
      }
    }

    const canvas = document.createElement('canvas');
    canvas.width = 1920;
    canvas.height = 1080;
    this.canvas = canvas;
    this.ctx2d = canvas.getContext('2d');
    const captured = canvas.captureStream(0);
    this.canvasTrack = captured.getVideoTracks()[0] as MediaStreamTrack & {
      requestFrame?: () => void;
    };
    this.stream = captured;
  }

  private requestKeyframeRecovery(): void {
    const now = performance.now();
    if (now - this.lastNeedKfAt < 450) return;
    this.lastNeedKfAt = now;
    this.onNeedKeyframe?.();
  }

  pushFrame(frame: EncodedRelayFrame): void {
    if (typeof VideoDecoder === 'undefined') return;
    const configKey = `${frame.codec}:${frame.width}x${frame.height}`;
    this.lastCodecName = friendlyCodecLabel(frame.codec);

    if (!this.decoder || this.configuredKey !== configKey) {
      this.closeDecoder();
      this.configuredKey = configKey;
      this.gotFirstKeyframe = false;
      this.lastWidth = frame.width;
      this.lastHeight = frame.height;
      if (this.canvas) {
        this.canvas.width = frame.width;
        this.canvas.height = frame.height;
      }

      this.decoder = new VideoDecoder({
        output: (videoFrame) => {
          this.lastWidth = videoFrame.displayWidth || frame.width;
          this.lastHeight = videoFrame.displayHeight || frame.height;
          this.framesInWindow++;

          if (this.writer) {
            // NOTE: desiredSize sits at 0 in some Chromium/Electron builds even
            // while frames are flowing — gating strictly on > 0 drops every
            // frame (black video with healthy decode stats). Allow a small
            // backlog instead; ownership transfers on write.
            const desired = this.writer.desiredSize;
            if (desired === null || desired > -4) {
              void this.writer.write(videoFrame).catch(() => undefined);
            } else {
              this.droppedFrames++;
              videoFrame.close();
            }
            return;
          }

          if (this.canvas && this.ctx2d) {
            if (
              this.canvas.width !== this.lastWidth ||
              this.canvas.height !== this.lastHeight
            ) {
              this.canvas.width = this.lastWidth;
              this.canvas.height = this.lastHeight;
            }
            this.ctx2d.drawImage(videoFrame, 0, 0);
            this.canvasTrack?.requestFrame?.();
          }
          videoFrame.close();
        },
        error: () => {
          this.gotFirstKeyframe = false;
          this.requestKeyframeRecovery();
        }
      });

      this.decoder.configure({
        codec: frame.codec,
        codedWidth: frame.width,
        codedHeight: frame.height,
        optimizeForLatency: true,
        hardwareAcceleration: 'prefer-hardware'
      });
    }

    if (!this.gotFirstKeyframe) {
      if (frame.kind !== 'key') {
        this.requestKeyframeRecovery();
        return;
      }
      this.gotFirstKeyframe = true;
    }

    this.bytesInWindow += frame.data.byteLength;
    try {
      this.decoder.decode(
        new EncodedVideoChunk({
          type: frame.kind,
          timestamp: frame.timestamp,
          data: frame.data
        })
      );
    } catch {
      this.gotFirstKeyframe = false;
      this.requestKeyframeRecovery();
    }
  }

  sampleTelemetry(streamerUserId: string): StreamTelemetry {
    const now = performance.now();
    const dt = Math.max(0.2, (now - this.lastWindowAt) / 1000);
    if (dt >= 0.8) {
      this.lastStats = {
        fps: Math.round((this.framesInWindow / dt) * 10) / 10,
        width: this.lastWidth,
        height: this.lastHeight,
        bitrateMbps: Number(((this.bytesInWindow * 8) / dt / 1_000_000).toFixed(2))
      };
      this.framesInWindow = 0;
      this.bytesInWindow = 0;
      this.lastWindowAt = now;
    }

    return {
      role: 'receiver',
      targetUserId: streamerUserId,
      fps: this.lastStats.fps,
      width: this.lastStats.width,
      height: this.lastStats.height,
      bitrateMbps: this.lastStats.bitrateMbps,
      rttMs: 0,
      packetLossPct: 0,
      jitterMs: 0,
      codec: this.lastCodecName,
      encoderImpl: this.generator ? 'Zero-Copy TrackGen Relay' : 'Canvas Sync Relay',
      encodeTimeMs: 0,
      framesDropped: this.droppedFrames,
      timestamp: Date.now()
    };
  }

  private closeDecoder(): void {
    if (this.decoder) {
      try {
        this.decoder.close();
      } catch {
        // Ignore
      }
      this.decoder = null;
    }
  }

  stop(): void {
    this.closeDecoder();
    if (this.writer) {
      try {
        this.writer.releaseLock();
      } catch {
        // Ignore
      }
      this.writer = null;
    }
    this.generator?.stop();
    for (const track of this.stream.getTracks()) {
      track.stop();
    }
  }
}
