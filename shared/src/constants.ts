import type { StreamCodec, StreamFps, StreamQualityConfig, StreamResolution } from './types.js';

export const DEFAULT_SERVER_PORT = 3001;

export const FPS_OPTIONS: readonly StreamFps[] = [30, 60];

export const RESOLUTION_OPTIONS: readonly {
  value: StreamResolution;
  label: string;
  description: string;
  width?: number;
  height?: number;
}[] = [
  {
    value: 'source',
    label: 'Source (Native)',
    description: 'Full native display/window resolution without scaling'
  },
  {
    value: '2160p',
    label: '2160p (4K)',
    description: '3840 x 2160 UHD',
    width: 3840,
    height: 2160
  },
  {
    value: '1440p',
    label: '1440p (QHD)',
    description: '2560 x 1440',
    width: 2560,
    height: 1440
  },
  {
    value: '1080p',
    label: '1080p (FHD)',
    description: '1920 x 1080',
    width: 1920,
    height: 1080
  },
  {
    value: '720p',
    label: '720p (HD)',
    description: '1280 x 720',
    width: 1280,
    height: 720
  }
];

export const BITRATE_PRESETS_KBPS: readonly {
  kbps: number;
  label: string;
  hint: string;
}[] = [
  { kbps: 8000, label: '8 Mbps', hint: 'Balanced 1080p60' },
  { kbps: 15000, label: '15 Mbps', hint: 'Crisp Source 60 FPS' },
  { kbps: 25000, label: '25 Mbps', hint: 'Sharp 1440p60 / Gaming' },
  { kbps: 35000, label: '35 Mbps', hint: 'High-Motion Source 60 FPS' },
  { kbps: 50000, label: '50 Mbps', hint: 'Native Source Master' }
];

export const CODEC_OPTIONS: readonly {
  value: StreamCodec;
  label: string;
  description: string;
}[] = [
  {
    value: 'auto',
    label: 'Auto (Best Efficiency & Smoothness)',
    description: 'Picks lowest-latency GPU/WebCodecs encoder for 60 FPS Source'
  },
  {
    value: 'H264',
    label: 'H.264 (NVENC / AMF / QuickSync)',
    description: 'Low encode latency on most GPUs'
  },
  {
    value: 'AV1',
    label: 'AV1',
    description: 'Best quality per bit on RTX 40 / 50 & RX 7000+ GPUs'
  },
  {
    value: 'VP9',
    label: 'VP9',
    description: 'Ultra-sharp text & smooth internet relay efficiency'
  }
];

export const DEFAULT_STREAM_QUALITY: StreamQualityConfig = {
  resolution: 'source',
  fps: 60,
  maxBitrateKbps: 25000,
  codec: 'auto',
  degradationPreference: 'maintain-resolution',
  includeSystemAudio: true,
  sourceName: 'Primary Display'
};

export const AVATAR_PALETTE = [
  '#5865F2',
  '#3BA55D',
  '#FAA61A',
  '#EB459E',
  '#00A8FC',
  '#ED4245',
  '#9B59B6',
  '#1ABC9C'
] as const;

export const QUICK_REACTIONS = ['👍', '🔥', '😂', '❤️', '👀', '🎮', '💯', '🚀'] as const;

export const MAX_UPLOAD_BYTES = 50 * 1024 * 1024; // 50 MB local LAN-friendly attachment cap
export const MAX_MESSAGE_LENGTH = 4000;

// ---- Server roles & permissions (bitflags) ----
export const PERMISSIONS = {
  VIEW_CHANNELS: 1,
  SEND_MESSAGES: 2,
  CONNECT_VOICE: 4,
  STREAM: 8,
  MANAGE_CHANNELS: 16,
  MANAGE_SERVER: 32,
  MOVE_MEMBERS: 64
} as const;

export const ALL_PERMISSIONS =
  PERMISSIONS.VIEW_CHANNELS |
  PERMISSIONS.SEND_MESSAGES |
  PERMISSIONS.CONNECT_VOICE |
  PERMISSIONS.STREAM |
  PERMISSIONS.MANAGE_CHANNELS |
  PERMISSIONS.MANAGE_SERVER |
  PERMISSIONS.MOVE_MEMBERS;

export const PERMISSION_OPTIONS: readonly { bit: number; label: string; hint: string }[] = [
  { bit: PERMISSIONS.VIEW_CHANNELS, label: 'View Channels', hint: 'See and open channels in this server' },
  { bit: PERMISSIONS.SEND_MESSAGES, label: 'Send Messages', hint: 'Send messages in text channels' },
  { bit: PERMISSIONS.CONNECT_VOICE, label: 'Connect to Voice', hint: 'Join voice & stage channels' },
  { bit: PERMISSIONS.STREAM, label: 'Stream Screen', hint: 'Go live with 60 FPS screen share' },
  { bit: PERMISSIONS.MANAGE_CHANNELS, label: 'Manage Channels', hint: 'Create, edit and delete channels & categories' },
  { bit: PERMISSIONS.MANAGE_SERVER, label: 'Manage Server', hint: 'Manage roles and member roles' },
  { bit: PERMISSIONS.MOVE_MEMBERS, label: 'Move Members', hint: 'Drag people between voice channels' }
];
