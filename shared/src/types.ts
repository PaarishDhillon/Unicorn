export type PresenceStatus = 'online' | 'idle' | 'dnd' | 'invisible' | 'offline';

export interface PublicUser {
  id: string;
  username: string;
  displayName: string;
  avatarColor: string;
  avatarUrl: string | null;
  bannerUrl: string | null;
  statusText: string;
  presence: PresenceStatus;
  createdAt: number;
}

export type FriendStatus = 'pending_incoming' | 'pending_outgoing' | 'accepted';

export interface FriendEntry {
  id: string;
  user: PublicUser;
  status: FriendStatus;
  dmChannelId: string | null;
}

export type ChannelType = 'text' | 'voice' | 'dm';

export interface Channel {
  id: string;
  serverId: string | null;
  name: string;
  topic: string;
  type: ChannelType;
  position: number;
  categoryId: string | null;
  slowmodeSeconds: number;
  isStage: boolean;
  isLocked: boolean;
}

export interface ServerCategory {
  id: string;
  serverId: string;
  name: string;
  position: number;
}

export interface DmThread {
  channelId: string;
  peer: PublicUser;
  lastMessageAt: number;
  lastMessagePreview: string | null;
}

export interface Server {
  id: string;
  name: string;
  iconColor: string;
  ownerId: string;
  inviteCode: string;
  createdAt: number;
}

export interface ServerDetail {
  server: Server;
  channels: Channel[];
  members: PublicUser[];
  categories?: ServerCategory[];
  roles?: ServerRole[];
  /** userId -> assigned (non-default) role IDs */
  memberRoles?: Record<string, string[]>;
  channelOverrides?: ChannelPermissionOverride[];
}

export interface ServerRole {
  id: string;
  serverId: string;
  name: string;
  color: string;
  position: number;
  permissions: number;
  isDefault: boolean;
}

export interface ChannelPermissionOverride {
  channelId: string;
  roleId: string;
  permission: number;
  allowed: boolean;
}

export interface Attachment {
  id: string;
  filename: string;
  mimeType: string;
  size: number;
  url: string;
}

export interface ReactionSummary {
  emoji: string;
  count: number;
  userIds: string[];
}

export interface MessageReplyPreview {
  id: string;
  authorName: string;
  content: string;
}

export interface Message {
  id: string;
  channelId: string;
  authorId: string;
  author: PublicUser;
  content: string;
  attachments: Attachment[];
  replyToId: string | null;
  replyTo: MessageReplyPreview | null;
  reactions: ReactionSummary[];
  editedAt: number | null;
  createdAt: number;
  pinned: boolean;
}

export type StreamResolution = 'source' | '2160p' | '1440p' | '1080p' | '720p';
export type StreamFps = 30 | 60;
export type StreamCodec = 'auto' | 'H264' | 'AV1' | 'VP9';
export type StreamDegradation = 'maintain-framerate' | 'maintain-resolution';

export interface StreamQualityConfig {
  /** What is being published: a screen share or the camera. Default screen. */
  kind?: 'screen' | 'camera';
  resolution: StreamResolution;
  fps: StreamFps;
  maxBitrateKbps: number;
  codec: StreamCodec;
  degradationPreference: StreamDegradation;
  includeSystemAudio: boolean;
  sourceName: string;
}

export interface StreamMetadata extends StreamQualityConfig {
  userId: string;
  channelId: string;
  startedAt: number;
  actualWidth?: number;
  actualHeight?: number;
  watcherCount: number;
}

export interface VoiceParticipant {
  userId: string;
  user: PublicUser;
  channelId: string;
  muted: boolean;
  deafened: boolean;
  speaking: boolean;
  streaming: boolean;
  streamMeta: StreamMetadata | null;
  /** Stage channels only: speakers may talk/stream, audience is muted. Null in normal voice. */
  stageRole: 'speaker' | 'audience' | null;
}

export interface DirectCallState {
  callId: string;
  channelId: string;
  caller: PublicUser;
  calleeId: string;
  status: 'ringing' | 'active';
}

export interface StreamTelemetry {
  role: 'sender' | 'receiver';
  targetUserId: string;
  fps: number;
  width: number;
  height: number;
  bitrateMbps: number;
  rttMs: number;
  packetLossPct: number;
  jitterMs: number;
  codec: string;
  encoderImpl: string;
  encodeTimeMs: number;
  framesDropped: number;
  timestamp: number;
}

export type WebRtcStreamKind = 'voice' | 'screen' | 'camera';

export interface DesktopSourceInfo {
  id: string;
  name: string;
  kind: 'screen' | 'window';
  thumbnailDataUrl: string;
  appIconDataUrl: string | null;
  displayId?: string;
}

export interface ServerAddressEntry {
  label: string;
  url: string;
  kind: 'local' | 'lan' | 'tailscale' | 'tunnel';
}

export interface IceServerInfo {
  urls: string[];
  username?: string;
  credential?: string;
}

export interface MessageMentionPayload {
  channelId: string;
  serverId: string;
  channelName: string;
  messageId: string;
  authorId: string;
  authorName: string;
  content: string;
}

export interface ServerNetworkInfo {
  port: number;
  hostname: string;
  urls: ServerAddressEntry[];
  /** Server-configured ICE servers (e.g. TURN from env) for cross-NAT calls. */
  iceServers?: IceServerInfo[];
}

export interface RegistrationPolicy {
  requiresPasscode: boolean;
  isFirstUser: boolean;
  googleEnabled?: boolean;
}

export interface HostSecuritySettings {
  isHost: boolean;
  requirePasscode: boolean;
  joinPasscode: string;
}

export interface RtcOfferPayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  streamKind: WebRtcStreamKind;
  sdp: { type: 'offer'; sdp: string };
}

export interface RtcAnswerPayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  streamKind: WebRtcStreamKind;
  sdp: { type: 'answer'; sdp: string };
}

export interface RtcIceCandidatePayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  streamKind: WebRtcStreamKind;
  candidate: {
    candidate: string;
    sdpMid: string | null;
    sdpMLineIndex: number | null;
    usernameFragment?: string | null;
  };
}

export interface RelayVoicePayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  pcm: ArrayBuffer;
  sampleRate: number;
  channels?: number;
  codec?: 'opus' | 'pcm';
  timestamp?: number;
}

export interface RelayScreenRequestPayload {
  streamerUserId: string;
  fromUserId?: string;
  channelId: string;
  active: boolean;
}

export interface RelayScreenFramePayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  /** Which publish kind this frame belongs to (default screen). */
  streamKind?: 'screen' | 'camera';
  kind: 'key' | 'delta';
  timestamp: number;
  width: number;
  height: number;
  codec: string;
  seq?: number;
  data: ArrayBuffer;
}

export interface RelayScreenAckPayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  streamKind?: 'screen' | 'camera';
  timestamp: number;
  seq?: number;
  needsKeyframe?: boolean;
}

export interface RelayScreenAudioPayload {
  toUserId: string;
  fromUserId?: string;
  channelId: string;
  pcm: ArrayBuffer;
  sampleRate: number;
  channels?: number;
  codec?: 'opus' | 'pcm';
  timestamp?: number;
}

export interface ClientToServerEvents {
  'channel:join': (channelId: string) => void;
  'channel:leave': (channelId: string) => void;
  'message:send': (
    payload: {
      channelId: string;
      content: string;
      attachments?: Attachment[];
      replyToId?: string | null;
    },
    ack?: (res: { ok: boolean; message?: Message; error?: string }) => void
  ) => void;
  'message:edit': (payload: { messageId: string; content: string }) => void;
  'message:delete': (payload: { messageId: string; channelId: string }) => void;
  'message:react': (payload: { messageId: string; channelId: string; emoji: string }) => void;
  'typing:start': (channelId: string) => void;
  'presence:update': (payload: { presence: PresenceStatus; statusText?: string }) => void;

  'voice:join': (
    channelId: string,
    ack?: (res: { ok: boolean; participants?: VoiceParticipant[]; error?: string }) => void
  ) => void;
  'voice:leave': () => void;
  'voice:state': (payload: { muted: boolean; deafened: boolean; speaking: boolean }) => void;
  'stage:promote': (payload: { targetUserId: string; speaker: boolean }) => void;
  'voice:move': (
    payload: { targetUserId: string; toChannelId: string },
    ack?: (res: { ok: boolean; error?: string }) => void
  ) => void;

  'stream:start': (
    config: StreamQualityConfig & { actualWidth?: number; actualHeight?: number }
  ) => void;
  'stream:update': (
    config: Partial<StreamQualityConfig> & { actualWidth?: number; actualHeight?: number }
  ) => void;
  'stream:stop': () => void;
  'stream:watch': (payload: { channelId: string; streamerUserId: string }) => void;
  'stream:unwatch': (payload: { channelId: string; streamerUserId: string }) => void;

  'rtc:offer': (payload: RtcOfferPayload) => void;
  'rtc:answer': (payload: RtcAnswerPayload) => void;
  'rtc:ice-candidate': (payload: RtcIceCandidatePayload) => void;
  'relay:voice': (payload: RelayVoicePayload) => void;
  'relay:screen-request': (payload: RelayScreenRequestPayload) => void;
  'relay:screen-frame': (payload: RelayScreenFramePayload) => void;
  'relay:screen-ack': (payload: RelayScreenAckPayload) => void;
  'relay:screen-audio': (payload: RelayScreenAudioPayload) => void;

  'call:ring': (
    payload: { calleeId: string; channelId: string },
    ack?: (res: { ok: boolean; call?: DirectCallState; error?: string }) => void
  ) => void;
  'call:accept': (callId: string) => void;
  'call:decline': (callId: string) => void;
  'call:hangup': (callId: string) => void;
}

export interface ServerToClientEvents {
  'user:updated': (user: PublicUser) => void;
  'server:updated': (detail: ServerDetail) => void;
  'server:deleted': (payload: { serverId: string }) => void;
  'channel:created': (channel: Channel) => void;
  'channel:deleted': (payload: { serverId: string; channelId: string }) => void;
  'friend:updated': () => void;

  'message:new': (message: Message) => void;
  'message:pinned': (message: Message) => void;
  'message:unpinned': (payload: { channelId: string; messageId: string }) => void;
  'message:mention': (payload: MessageMentionPayload) => void;
  'message:updated': (message: Message) => void;
  'message:deleted': (payload: { messageId: string; channelId: string }) => void;
  'typing:user': (payload: { channelId: string; userId: string; displayName: string }) => void;

  'voice:channel-state': (payload: {
    channelId: string;
    participants: VoiceParticipant[];
  }) => void;
  'voice:user-joined': (participant: VoiceParticipant) => void;
  'voice:user-left': (payload: { channelId: string; userId: string }) => void;
  'voice:user-updated': (participant: VoiceParticipant) => void;
  'stage:role-changed': (payload: { channelId: string; role: 'speaker' | 'audience' }) => void;
  'voice:moved': (payload: { channelId: string; movedBy: string }) => void;

  'stream:started': (meta: StreamMetadata) => void;
  'stream:updated': (meta: StreamMetadata) => void;
  'stream:stopped': (payload: { channelId: string; userId: string }) => void;
  'stream:watcher-joined': (payload: {
    channelId: string;
    streamerUserId: string;
    watcherUserId: string;
  }) => void;
  'stream:watcher-left': (payload: {
    channelId: string;
    streamerUserId: string;
    watcherUserId: string;
  }) => void;

  'rtc:offer': (payload: RtcOfferPayload & { fromUserId: string }) => void;
  'rtc:answer': (payload: RtcAnswerPayload & { fromUserId: string }) => void;
  'rtc:ice-candidate': (payload: RtcIceCandidatePayload & { fromUserId: string }) => void;
  'relay:voice': (payload: RelayVoicePayload & { fromUserId: string }) => void;
  'relay:screen-request': (payload: RelayScreenRequestPayload & { fromUserId: string }) => void;
  'relay:screen-frame': (payload: RelayScreenFramePayload & { fromUserId: string }) => void;
  'relay:screen-ack': (payload: RelayScreenAckPayload & { fromUserId: string }) => void;
  'relay:screen-audio': (payload: RelayScreenAudioPayload & { fromUserId: string }) => void;

  'call:incoming': (call: DirectCallState) => void;
  'call:accepted': (call: DirectCallState) => void;
  'call:declined': (payload: { callId: string; byUserId: string }) => void;
  'call:ended': (payload: { callId: string; reason: string }) => void;
}
