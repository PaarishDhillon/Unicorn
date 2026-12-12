import { create } from 'zustand';
import { io, type Socket } from 'socket.io-client';
import {
  DEFAULT_STREAM_QUALITY,
  type Attachment,
  type Channel,
  type ClientToServerEvents,
  type DirectCallState,
  type DmThread,
  type FriendEntry,
  type HostSecuritySettings,
  type Message,
  type PresenceStatus,
  type PublicUser,
  type ServerDetail,
  type ServerNetworkInfo,
  type ServerToClientEvents,
  type StreamQualityConfig,
  type StreamTelemetry,
  type VoiceParticipant
} from '@unicorn/shared';
import { api } from '../api/client';
import { audioEngine, DEFAULT_AUDIO_PREFS, type AudioPreferences } from '../webrtc/audioEngine';
import {
  DEFAULT_ICE_SETTINGS,
  peerManager,
  type IceSettings,
  type PeerTransportStatus
} from '../webrtc/peerManager';

type UnicornSocket = Socket<ServerToClientEvents, ClientToServerEvents>;

function loadJsonPref<T>(key: string, fallback: T, legacyKey?: string): T {
  try {
    const raw = localStorage.getItem(key) ?? (legacyKey ? localStorage.getItem(legacyKey) : null);
    if (!raw) return fallback;
    return { ...fallback, ...(JSON.parse(raw) as Partial<T>) };
  } catch {
    return fallback;
  }
}

function loadVolumeMap(key: string): Record<string, number> {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const out: Record<string, number> = {};
    for (const [k, v] of Object.entries(parsed)) {
      if (typeof v === 'number' && Number.isFinite(v)) out[k] = v;
    }
    return out;
  } catch {
    return {};
  }
}

export type ServerSettingsTab = 'overview' | 'channels' | 'members' | 'invites' | 'danger';

export type ActiveModal =
  | null
  | 'goLive'
  | 'settings'
  | 'createServer'
  | 'joinServer'
  | 'createChannel'
  | 'createCategory'
  | 'channelSettings'
  | 'serverSettings'
  | 'invite'
  | 'search'
  | 'shortcuts';

interface TypingEntry {
  userId: string;
  displayName: string;
  expiresAt: number;
}

export interface AppNotification {
  id: string;
  kind: 'message' | 'mention' | 'friend_request' | 'live';
  title: string;
  body: string;
  channelId?: string;
  ts: number;
}

interface AppState {
  serverUrl: string;
  user: PublicUser | null;
  connected: boolean;
  initializing: boolean;
  serverNetworkInfo: ServerNetworkInfo | null;
  hostSecurity: HostSecuritySettings | null;

  viewMode: 'home' | 'server';
  activeServerId: string | null;
  activeTextChannelId: string | null;
  showVoiceStage: boolean;
  showMemberList: boolean;
  showDmProfile: boolean;
  serverSettingsTab: ServerSettingsTab;
  confirmChannelDeleteOnOpen: boolean;

  servers: ServerDetail[];
  friends: FriendEntry[];
  dmThreads: DmThread[];
  messagesByChannel: Record<string, Message[]>;
  unreadChannels: Record<string, number>;
  mentionCounts: Record<string, number>;
  readMarkerByChannel: Record<string, number>;
  pendingJump: { channelId: string; messageId: string } | null;
  typingByChannel: Record<string, TypingEntry[]>;
  replyingTo: Message | null;

  voiceChannelId: string | null;
  voiceChannelName: string | null;
  voiceParticipantsByChannel: Record<string, VoiceParticipant[]>;
  muted: boolean;
  deafened: boolean;
  speaking: boolean;
  micLevel: number;
  isStreaming: boolean;
  localStreamMeta: StreamQualityConfig | null;
  localScreenStream: MediaStream | null;
  localCameraStream: MediaStream | null;
  watchedStreamerIds: string[];
  focusedStreamerId: string | null;
  remoteScreenStreams: Record<string, MediaStream>;
  remoteCameraStreams: Record<string, MediaStream>;
  telemetry: Record<string, StreamTelemetry>;
  peerStatuses: Record<string, PeerTransportStatus>;

  activeCall: DirectCallState | null;
  incomingCall: DirectCallState | null;

  audioPrefs: AudioPreferences;
  streamDefaults: StreamQualityConfig;
  iceSettings: IceSettings;
  activeModal: ActiveModal;
  channelSettingsId: string | null;
  createChannelCategoryId: string | null;
  profileUserId: string | null;
  contextMenu: { userId: string; x: number; y: number } | null;
  notifications: AppNotification[];
  /** Per-user voice volume ratios (0..2), remembered across sessions */
  userVolumes: Record<string, number>;
  /** Per-streamer stream volume ratios (0..1), remembered across sessions */
  streamVolumes: Record<string, number>;
  toast: { id: number; message: string; kind: 'info' | 'error' } | null;

  // Actions
  setServerUrl: (url: string) => void;
  bootstrapSession: () => Promise<void>;
  loginSuccess: (token: string, user: PublicUser) => Promise<void>;
  logout: () => Promise<void>;
  refreshWorkspace: () => Promise<void>;
  refreshServerInfo: () => Promise<void>;
  refreshHostSecurity: () => Promise<void>;

  setViewHome: () => void;
  selectServer: (serverId: string) => void;
  selectChannel: (channelId: string) => Promise<void>;
  setShowVoiceStage: (show: boolean) => void;
  toggleMemberList: () => void;
  setActiveModal: (modal: ActiveModal, tab?: ServerSettingsTab) => void;
  toggleDmProfile: () => void;
  setServerSettingsTab: (tab: ServerSettingsTab) => void;
  openChannelSettings: (channelId: string, confirmDelete?: boolean) => void;
  openCreateChannel: (categoryId?: string | null) => void;
  openUserProfile: (userId: string) => void;
  closeUserProfile: () => void;
  openUserContextMenu: (userId: string, x: number, y: number) => void;
  closeUserContextMenu: () => void;
  setReplyingTo: (msg: Message | null) => void;
  showToast: (message: string, kind?: 'info' | 'error') => void;
  pushNotification: (n: Omit<AppNotification, 'id' | 'ts'>) => void;
  dismissNotification: (id: string) => void;
  setUserVolume: (userId: string, ratio: number) => void;
  setStreamVolume: (streamerId: string, ratio: number) => void;

  sendMessage: (content: string, attachments?: Attachment[]) => Promise<void>;
  editMessage: (messageId: string, content: string) => void;
  deleteMessage: (messageId: string, channelId: string) => void;
  toggleReaction: (messageId: string, channelId: string, emoji: string) => void;
  togglePin: (message: Message) => Promise<void>;
  jumpToMessage: (message: { id: string; channelId: string }) => void;
  emitTyping: () => void;
  updatePresence: (presence: Exclude<PresenceStatus, 'offline'>, statusText?: string) => Promise<void>;

  joinVoiceChannel: (channel: Channel) => Promise<void>;
  leaveVoiceChannel: () => void;
  toggleMute: () => void;
  setStageSpeaker: (targetUserId: string, speaker: boolean) => void;
  moveVoiceUser: (targetUserId: string, toChannelId: string) => void;
  toggleDeafen: () => void;
  startScreenShare: (config: StreamQualityConfig, electronSourceId?: string) => Promise<void>;
  setCameraEnabled: (enabled: boolean) => Promise<void>;
  updateScreenShare: (patch: Partial<StreamQualityConfig>) => Promise<void>;
  stopScreenShare: () => void;
  watchStream: (streamerUserId: string) => void;
  unwatchStream: (streamerUserId: string) => void;
  setFocusedStreamerId: (userId: string | null) => void;

  startDirectCall: (calleeId: string, channelId: string) => void;
  acceptIncomingCall: () => Promise<void>;
  declineIncomingCall: () => void;
  hangupActiveCall: () => void;

  updateAudioPrefs: (patch: Partial<AudioPreferences>) => void;
  updateStreamDefaults: (patch: Partial<StreamQualityConfig>) => void;
  updateIceSettings: (patch: Partial<IceSettings>) => void;
}

let socketRef: UnicornSocket | null = null;
let videoSocketRef: UnicornSocket | null = null;
let lastTypingSentAt = 0;

export const useAppStore = create<AppState>((set, get) => {
  const initialAudioPrefs = loadJsonPref('unicorn_audio_prefs', DEFAULT_AUDIO_PREFS, 'nexus_audio_prefs');
  const rawStreamDefaults = loadJsonPref(
    'unicorn_stream_defaults',
    DEFAULT_STREAM_QUALITY,
    'nexus_stream_defaults'
  );
  // One-time migration (v3): back to framerate-first degradation. The
  // v2 resolution-first flip cratered FPS to single digits on senders
  // whose encoder can't sustain capture res (Chrome software encode +
  // a game running on the same GPU); the ladder's 720p@~40 is far more
  // watchable there. Users can still pick Sharp in Go Live per share.
  let streamDefaultsMigrated = true;
  try {
    streamDefaultsMigrated = localStorage.getItem('unicorn_stream_defaults_v3') === '1';
    if (!streamDefaultsMigrated) {
      localStorage.setItem('unicorn_stream_defaults_v3', '1');
    }
  } catch {
    // storage unavailable — migration state unknown, treat as done
  }
  const initialStreamDefaults: StreamQualityConfig = {
    ...rawStreamDefaults,
    fps: rawStreamDefaults.fps === 30 ? 30 : 60,
    degradationPreference:
      !streamDefaultsMigrated && rawStreamDefaults.degradationPreference === 'maintain-resolution'
        ? 'maintain-framerate'
        : rawStreamDefaults.degradationPreference,
    maxBitrateKbps: Math.min(50000, Math.max(8000, rawStreamDefaults.maxBitrateKbps || 25000))
  };
  const initialIceSettings = loadJsonPref('unicorn_ice_settings', DEFAULT_ICE_SETTINGS, 'nexus_ice_settings');

  audioEngine.setPreferences(initialAudioPrefs);
  peerManager.setIceSettings(initialIceSettings);

  audioEngine.setSpeakingListener((speaking, micLevel) => {
    const prev = get().speaking;
    set({ micLevel });
    if (speaking !== prev) {
      set({ speaking });
      const { voiceChannelId, muted, deafened } = get();
      if (voiceChannelId && socketRef) {
        socketRef.emit('voice:state', { muted, deafened, speaking });
      }
    }
  });

  peerManager.setListeners({
    onRemoteScreensChange: (map) => {
      const obj: Record<string, MediaStream> = {};
      for (const [k, v] of map.entries()) obj[k] = v;
      set({ remoteScreenStreams: obj });
    },
    onRemoteCamerasChange: (map) => {
      const obj: Record<string, MediaStream> = {};
      for (const [k, v] of map.entries()) obj[k] = v;
      set({ remoteCameraStreams: obj });
    },
    onTelemetryUpdate: (telemetry) => {
      set({ telemetry });
    },
    onPeerStatusChange: (peerStatuses) => {
      set({ peerStatuses });
    }
  });

  function teardownSocket(): void {
    if (videoSocketRef) {
      videoSocketRef.disconnect();
      videoSocketRef = null;
    }
    if (socketRef) {
      socketRef.disconnect();
      socketRef = null;
    }
    peerManager.closeAll();
    audioEngine.stopLocalMic();
    audioEngine.stopRingLoop();
    set({ connected: false });
  }

  function connectSocket(token: string, user: PublicUser): void {
    teardownSocket();
    const base = api.getServerUrl();
    const socket: UnicornSocket = io(base || undefined, {
      auth: { token },
      transports: ['websocket', 'polling']
    });
    const videoNamespaceUrl = base ? `${base.replace(/\/+$/, '')}/relay-video` : '/relay-video';
    const videoSocket: UnicornSocket = io(videoNamespaceUrl, {
      auth: { token },
      transports: ['websocket'],
      forceNew: true
    });
    socketRef = socket;
    videoSocketRef = videoSocket;
    peerManager.bindSocket(socket, user.id, videoSocket);

    videoSocket.on('relay:screen-frame', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayScreenFrame(payload);
    });

    socket.on('connect', () => {
      set({ connected: true });
      const activeCh = get().activeTextChannelId;
      if (activeCh) socket.emit('channel:join', activeCh);
    });

    socket.on('disconnect', () => {
      set({ connected: false });
    });

    socket.on('user:updated', (updatedUser) => {
      set((state) => ({
        user: state.user?.id === updatedUser.id ? updatedUser : state.user,
        servers: state.servers.map((s) => ({
          ...s,
          members: s.members.map((m) => (m.id === updatedUser.id ? updatedUser : m))
        })),
        friends: state.friends.map((f) =>
          f.user.id === updatedUser.id ? { ...f, user: updatedUser } : f
        ),
        dmThreads: state.dmThreads.map((d) =>
          d.peer.id === updatedUser.id ? { ...d, peer: updatedUser } : d
        )
      }));
    });

    socket.on('server:updated', (detail) => {
      set((state) => {
        const exists = state.servers.some((s) => s.server.id === detail.server.id);
        const servers = exists
          ? state.servers.map((s) => (s.server.id === detail.server.id ? detail : s))
          : [...state.servers, detail];
        return { servers };
      });
    });

    socket.on('server:deleted', ({ serverId }) => {
      const wasVoiceInDeleted = (() => {
        const state = get();
        const vcId = state.voiceChannelId;
        if (!vcId) return false;
        const deleted = state.servers.find((s) => s.server.id === serverId);
        return deleted?.channels.some((c) => c.id === vcId) ?? false;
      })();
      if (wasVoiceInDeleted) {
        void get().leaveVoiceChannel();
      }
      void get().refreshWorkspace();
    });

    socket.on('friend:updated', () => {
      void Promise.all([api.listFriends(), api.listDmThreads()]).then(([f, d]) => {
        // Toast only for genuinely new incoming requests (not first load)
        const prevFriends = get().friends;
        if (prevFriends.length > 0) {
          const prevIncomingIds = new Set(
            prevFriends.filter((x) => x.status === 'pending_incoming').map((x) => x.id)
          );
          const fresh = f.friends.find(
            (x) => x.status === 'pending_incoming' && !prevIncomingIds.has(x.id)
          );
          if (fresh) {
            get().pushNotification({
              kind: 'friend_request',
              title: 'New friend request',
              body: fresh.user.displayName
            });
            if (get().user?.presence !== 'dnd') {
              audioEngine.playCue('notification');
            }
          }
        }
        set({ friends: f.friends, dmThreads: d.threads });
      });
    });

    socket.on('message:new', (msg) => {
      set((state) => {
        const existing = state.messagesByChannel[msg.channelId] ?? [];
        if (existing.some((m) => m.id === msg.id)) return state;
        const isViewing =
          state.activeTextChannelId === msg.channelId && !state.showVoiceStage;
        const unreadChannels = { ...state.unreadChannels };
        if (!isViewing && msg.authorId !== state.user?.id) {
          unreadChannels[msg.channelId] = (unreadChannels[msg.channelId] ?? 0) + 1;
        }
        return {
          messagesByChannel: {
            ...state.messagesByChannel,
            [msg.channelId]: [...existing, msg]
          },
          unreadChannels
        };
      });
      // Notification popup + sound when this message isn't on screen
      const afterMsg = get();
      const viewingAfter =
        afterMsg.activeTextChannelId === msg.channelId && !afterMsg.showVoiceStage;
      if (!viewingAfter && afterMsg.user && msg.authorId !== afterMsg.user.id) {
        const isMention = msg.content
          .toLowerCase()
          .includes(`@${afterMsg.user.username.toLowerCase()}`);
        afterMsg.pushNotification({
          kind: isMention ? 'mention' : 'message',
          title: isMention ? `${msg.author.displayName} mentioned you` : msg.author.displayName,
          body: msg.content.trim().slice(0, 90) || (msg.attachments?.length ? '[Attachment]' : ''),
          channelId: msg.channelId
        });
        if (afterMsg.user.presence !== 'dnd') {
          audioEngine.playCue('notification');
        }
      }
      void api.listDmThreads().then((d) => set({ dmThreads: d.threads })).catch(() => undefined);
    });

    socket.on('message:mention', (payload) => {
      const state = get();
      if (!state.user) return;
      const viewing =
        state.activeTextChannelId === payload.channelId && !state.showVoiceStage;
      if (viewing) return;
      set((state) => ({
        mentionCounts: {
          ...state.mentionCounts,
          [payload.channelId]: (state.mentionCounts[payload.channelId] ?? 0) + 1
        }
      }));
      // @username mentions already toast (kind 'mention') from message:new.
      const covered = payload.content
        .toLowerCase()
        .includes(`@${state.user.username.toLowerCase()}`);
      if (covered) return;
      state.pushNotification({
        kind: 'mention',
        title: `${payload.authorName} mentioned you`,
        body: payload.content.trim().slice(0, 90),
        channelId: payload.channelId
      });
      if (state.user.presence !== 'dnd') {
        audioEngine.playCue('notification');
      }
    });

    socket.on('message:pinned', (pinnedMsg) => {
      set((state) => {
        const list = state.messagesByChannel[pinnedMsg.channelId];
        if (!list) return state;
        return {
          messagesByChannel: {
            ...state.messagesByChannel,
            [pinnedMsg.channelId]: list.map((m) =>
              m.id === pinnedMsg.id ? { ...m, pinned: true } : m
            )
          }
        };
      });
    });

    socket.on('message:unpinned', ({ channelId, messageId }) => {
      set((state) => {
        const list = state.messagesByChannel[channelId];
        if (!list) return state;
        return {
          messagesByChannel: {
            ...state.messagesByChannel,
            [channelId]: list.map((m) => (m.id === messageId ? { ...m, pinned: false } : m))
          }
        };
      });
    });

    socket.on('message:updated', (msg) => {
      set((state) => ({
        messagesByChannel: {
          ...state.messagesByChannel,
          [msg.channelId]: (state.messagesByChannel[msg.channelId] ?? []).map((m) =>
            m.id === msg.id ? msg : m
          )
        }
      }));
    });

    socket.on('message:deleted', ({ messageId, channelId }) => {
      set((state) => ({
        messagesByChannel: {
          ...state.messagesByChannel,
          [channelId]: (state.messagesByChannel[channelId] ?? []).filter((m) => m.id !== messageId)
        }
      }));
    });

    socket.on('typing:user', ({ channelId, userId, displayName }) => {
      if (userId === get().user?.id) return;
      const now = Date.now();
      set((state) => {
        const current = (state.typingByChannel[channelId] ?? []).filter(
          (t) => t.expiresAt > now && t.userId !== userId
        );
        return {
          typingByChannel: {
            ...state.typingByChannel,
            [channelId]: [...current, { userId, displayName, expiresAt: now + 3500 }]
          }
        };
      });
      window.setTimeout(() => {
        const tNow = Date.now();
        set((state) => ({
          typingByChannel: {
            ...state.typingByChannel,
            [channelId]: (state.typingByChannel[channelId] ?? []).filter(
              (t) => t.expiresAt > tNow
            )
          }
        }));
      }, 3600);
    });

    // ---- Voice & Stream Events ----

    socket.on('voice:channel-state', ({ channelId, participants }) => {
      set((state) => ({
        voiceParticipantsByChannel: {
          ...state.voiceParticipantsByChannel,
          [channelId]: participants
        }
      }));
    });

    socket.on('voice:user-joined', (participant) => {
      if (participant.channelId !== get().voiceChannelId) return;
      if (participant.userId !== get().user?.id) {
        audioEngine.playCue('join');
        void peerManager.ensureVoicePeer(participant.userId, true);
      }
    });

    socket.on('voice:user-left', ({ channelId, userId }) => {
      if (channelId !== get().voiceChannelId) return;
      if (userId !== get().user?.id) {
        audioEngine.playCue('leave');
        peerManager.removePeer(userId);
        set((state) => ({
          watchedStreamerIds: state.watchedStreamerIds.filter((id) => id !== userId),
          focusedStreamerId: state.focusedStreamerId === userId ? null : state.focusedStreamerId
        }));
      }
    });

    socket.on('voice:user-updated', (participant) => {
      set((state) => {
        const list = state.voiceParticipantsByChannel[participant.channelId] ?? [];
        return {
          voiceParticipantsByChannel: {
            ...state.voiceParticipantsByChannel,
            [participant.channelId]: list.map((p) =>
              p.userId === participant.userId ? participant : p
            )
          }
        };
      });
    });

    socket.on('stream:started', (meta) => {
      const state = get();
      if (meta.userId === state.user?.id) return;
      if (meta.channelId === state.voiceChannelId) {
        audioEngine.playCue('stream_start');
        return;
      }
      const streamerName =
        state.voiceParticipantsByChannel[meta.channelId]?.find(
          (p) => p.userId === meta.userId
        )?.user.displayName ??
        state.servers
          .flatMap((s) => s.members ?? [])
          .find((m) => m.id === meta.userId)?.displayName;
      state.pushNotification({
        kind: 'live',
        title: `${streamerName ?? 'Someone'} is live`,
        body: 'Started sharing their screen — click to join',
        channelId: meta.channelId
      });
    });

    socket.on('stream:stopped', ({ channelId, userId }) => {
      if (channelId !== get().voiceChannelId) return;
      peerManager.closeRemoteScreenViewer(userId);
      set((state) => ({
        watchedStreamerIds: state.watchedStreamerIds.filter((id) => id !== userId),
        focusedStreamerId: state.focusedStreamerId === userId ? null : state.focusedStreamerId
      }));
      if (userId !== get().user?.id) {
        audioEngine.playCue('stream_stop');
      }
    });

    socket.on('stream:watcher-joined', ({ streamerUserId, watcherUserId }) => {
      if (streamerUserId === get().user?.id) {
        void peerManager.startScreenOfferToWatcher(watcherUserId);
        void peerManager.startCameraOfferToWatcher(watcherUserId);
      }
    });

    socket.on('stream:watcher-left', ({ streamerUserId, watcherUserId }) => {
      if (streamerUserId === get().user?.id) {
        peerManager.stopScreenOfferToWatcher(watcherUserId);
        peerManager.stopCameraOfferToWatcher(watcherUserId);
      }
    });

    // ---- WebRTC Signaling & Relay Fallback ----

    socket.on('rtc:offer', (payload) => {
      void peerManager.handleIncomingOffer(payload).catch((err) => {
        console.error('[Unicorn RTC Offer]', err);
      });
    });

    socket.on('rtc:answer', (payload) => {
      void peerManager.handleIncomingAnswer(payload).catch((err) => {
        console.error('[Unicorn RTC Answer]', err);
      });
    });

    socket.on('rtc:ice-candidate', (payload) => {
      void peerManager.handleIncomingIce(payload).catch((err) => {
        console.error('[Unicorn RTC ICE]', err);
      });
    });

    socket.on('relay:voice', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayVoice(payload);
    });

    socket.on('relay:screen-request', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayScreenRequest(payload);
    });

    socket.on('relay:screen-frame', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayScreenFrame(payload);
    });

    socket.on('relay:screen-ack', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayScreenAck(payload);
    });

    socket.on('relay:screen-audio', (payload) => {
      if (payload.channelId !== get().voiceChannelId) return;
      peerManager.handleRelayScreenAudio(payload);
    });

    // ---- 1-on-1 DM Calls ----

    socket.on('voice:moved', async ({ channelId, movedBy }) => {
      const channel =
        get().servers.flatMap((s) => s.channels).find((c) => c.id === channelId) ?? null;
      if (channel) {
        await get().joinVoiceChannel(channel);
        get().showToast(`You were moved to ${channel.name} by ${movedBy}`);
      }
    });

    socket.on('stage:role-changed', ({ role }) => {
      // Demoted speakers must stop sharing immediately (server also ends it)
      if (role === 'audience' && get().isStreaming) {
        get().stopScreenShare();
      }
      get().showToast(
        role === 'speaker' ? 'You are now a speaker on stage' : 'You were moved to the audience'
      );
    });

    socket.on('call:incoming', (call) => {
      set({ incomingCall: call });
      audioEngine.startRingLoop();
    });

    socket.on('call:accepted', (call) => {
      audioEngine.stopRingLoop();
      set({ activeCall: call, incomingCall: null });
      const ch: Channel = {
        id: call.channelId,
        serverId: null,
        name: `Call with ${call.caller.id === get().user?.id ? 'Friend' : call.caller.displayName}`,
        topic: 'Private 1-on-1 Call',
        type: 'dm',
        position: 0,
        categoryId: null,
        slowmodeSeconds: 0,
        isStage: false,
        isLocked: false
      };
      void get().joinVoiceChannel(ch);
    });

    socket.on('call:declined', () => {
      audioEngine.stopRingLoop();
      set({ activeCall: null });
      get().showToast('Call declined', 'info');
    });

    socket.on('call:ended', () => {
      audioEngine.stopRingLoop();
      const wasActive = Boolean(get().activeCall);
      set({ activeCall: null, incomingCall: null });
      if (wasActive && get().voiceChannelId) {
        get().leaveVoiceChannel();
      }
    });
  }

  return {
    serverUrl: api.getServerUrl(),
    user: null,
    connected: false,
    initializing: true,
    serverNetworkInfo: null,
    hostSecurity: null,

    viewMode: 'server',
    activeServerId: null,
    activeTextChannelId: null,
    showVoiceStage: false,
    showMemberList: true,
    showDmProfile: typeof window !== 'undefined' && window.matchMedia('(min-width: 768px)').matches,
    serverSettingsTab: 'overview',
    confirmChannelDeleteOnOpen: false,

    servers: [],
    friends: [],
    dmThreads: [],
    messagesByChannel: {},
    unreadChannels: {},
    mentionCounts: {},
    readMarkerByChannel: {},
    pendingJump: null,
    typingByChannel: {},
    replyingTo: null,

    voiceChannelId: null,
    voiceChannelName: null,
    voiceParticipantsByChannel: {},
    muted: false,
    deafened: false,
    speaking: false,
    micLevel: 0,
    isStreaming: false,
    localStreamMeta: null,
    localScreenStream: null,
    localCameraStream: null,
    watchedStreamerIds: [],
    focusedStreamerId: null,
    remoteScreenStreams: {},
    remoteCameraStreams: {},
    telemetry: {},
    peerStatuses: {},

    activeCall: null,
    incomingCall: null,

    audioPrefs: initialAudioPrefs,
    streamDefaults: initialStreamDefaults,
    iceSettings: initialIceSettings,
    activeModal: null,
    channelSettingsId: null,
    createChannelCategoryId: null,
    profileUserId: null,
    contextMenu: null,
    notifications: [],
    userVolumes: (() => {
      const map = loadVolumeMap('unicorn-user-volumes');
      for (const [id, ratio] of Object.entries(map)) {
        audioEngine.setUserVolume(id, ratio);
      }
      return map;
    })(),
    streamVolumes: loadVolumeMap('unicorn-stream-volumes'),
    toast: null,

    setServerUrl: (url) => {
      api.setServerUrl(url);
      set({ serverUrl: api.getServerUrl() });
    },

    bootstrapSession: async () => {
      set({ initializing: true });
      // Google OAuth return: token (or error) arrives via redirect query params
      try {
        const params = new URLSearchParams(window.location.search);
        const urlToken = params.get('auth_token');
        const urlError = params.get('auth_error');
        if (urlToken) {
          api.setToken(urlToken);
          window.history.replaceState({}, '', window.location.pathname);
        } else if (urlError) {
          window.history.replaceState({}, '', window.location.pathname);
          get().showToast(decodeURIComponent(urlError), 'error');
        }
      } catch {
        // Not a browser environment — ignore
      }
      const token = api.getToken();
      if (!token) {
        set({ initializing: false });
        return;
      }
      try {
        const { user } = await api.me();
        connectSocket(token, user);
        set({ user });
        await get().refreshWorkspace();
        await get().refreshServerInfo();
      } catch {
        api.setToken(null);
        set({ user: null });
      } finally {
        set({ initializing: false });
      }
    },

    loginSuccess: async (token, user) => {
      api.setToken(token);
      connectSocket(token, user);
      set({ user });
      await get().refreshWorkspace();
      await get().refreshServerInfo();
    },

    logout: async () => {
      get().leaveVoiceChannel();
      try {
        await api.logout();
      } catch {
        // Ignore network errors on logout
      }
      teardownSocket();
      api.setToken(null);
      set({
        user: null,
        servers: [],
        friends: [],
        dmThreads: [],
        messagesByChannel: {},
        activeServerId: null,
        activeTextChannelId: null,
        hostSecurity: null
      });
    },

    refreshWorkspace: async () => {
      const [serversRes, friendsRes, dmRes] = await Promise.all([
        api.listServers(),
        api.listFriends(),
        api.listDmThreads()
      ]);

      const state = get();
      const firstServer = serversRes.servers[0] ?? null;
      let activeServerId = state.activeServerId;
      if (activeServerId && !serversRes.servers.some((s) => s.server.id === activeServerId)) {
        activeServerId = null;
      }
      if (!activeServerId && firstServer) {
        activeServerId = firstServer.server.id;
      }

      set({
        servers: serversRes.servers,
        voiceParticipantsByChannel: {
          ...state.voiceParticipantsByChannel,
          ...serversRes.voiceStates
        },
        friends: friendsRes.friends,
        dmThreads: dmRes.threads,
        activeServerId
      });

      if (!state.activeTextChannelId && activeServerId) {
        const targetServer = serversRes.servers.find((s) => s.server.id === activeServerId);
        const firstText = targetServer?.channels.find((c) => c.type === 'text');
        if (firstText) {
          await get().selectChannel(firstText.id);
        }
      }
    },

    refreshServerInfo: async () => {
      try {
        const info = await api.getServerInfo();
        peerManager.setServerIceServers(info.iceServers ?? []);
        set({ serverNetworkInfo: info });
      } catch {
        // Ignore
      }
      await get().refreshHostSecurity();
    },

    refreshHostSecurity: async () => {
      try {
        const sec = await api.getHostSecurity();
        set({ hostSecurity: sec });
      } catch {
        // Ignore
      }
    },

    setViewHome: () => {
      set({ viewMode: 'home', showVoiceStage: false });
    },

    selectServer: (serverId) => {
      const server = get().servers.find((s) => s.server.id === serverId);
      const firstText = server?.channels.find((c) => c.type === 'text');
      set({ viewMode: 'server', activeServerId: serverId, showVoiceStage: false });
      if (firstText) {
        void get().selectChannel(firstText.id);
      }
    },

    selectChannel: async (channelId) => {
      const prev = get().activeTextChannelId;
      if (prev && prev !== channelId && socketRef) {
        socketRef.emit('channel:leave', prev);
      }
      socketRef?.emit('channel:join', channelId);

      set((state) => {
        const unread = { ...state.unreadChannels };
        delete unread[channelId];
        const mentions = { ...state.mentionCounts };
        delete mentions[channelId];
        return {
          activeTextChannelId: channelId,
          showVoiceStage: false,
          replyingTo: null,
          unreadChannels: unread,
          mentionCounts: mentions
        };
      });

      try {
        const { messages } = await api.listMessages(channelId);
        set((state) => ({
          messagesByChannel: {
            ...state.messagesByChannel,
            [channelId]: messages
          },
          ...(state.readMarkerByChannel[channelId] === undefined && messages.length > 0
            ? {
                readMarkerByChannel: {
                  ...state.readMarkerByChannel,
                  [channelId]: messages[messages.length - 1].createdAt
                }
              }
            : {})
        }));
      } catch (err) {
        get().showToast((err as Error).message, 'error');
      }
    },

    setShowVoiceStage: (show) => set({ showVoiceStage: show }),
    toggleMemberList: () => set((s) => ({ showMemberList: !s.showMemberList })),
    setActiveModal: (modal, tab = 'overview') => set({ activeModal: modal, serverSettingsTab: tab }),
    toggleDmProfile: () => set((state) => ({ showDmProfile: !state.showDmProfile })),
    setServerSettingsTab: (tab) => set({ serverSettingsTab: tab }),
    openChannelSettings: (channelId, confirmDelete = false) =>
      set({ channelSettingsId: channelId, confirmChannelDeleteOnOpen: confirmDelete, activeModal: 'channelSettings' }),
    openCreateChannel: (categoryId) =>
      set({ createChannelCategoryId: categoryId ?? null, activeModal: 'createChannel' }),
    openUserProfile: (userId) => set({ profileUserId: userId }),
    closeUserProfile: () => set({ profileUserId: null }),
    openUserContextMenu: (userId, x, y) => set({ contextMenu: { userId, x, y } }),
    closeUserContextMenu: () => set({ contextMenu: null }),
    setReplyingTo: (msg) => set({ replyingTo: msg }),

    showToast: (message, kind = 'info') => {
      const id = Date.now();
      set({ toast: { id, message, kind } });
      window.setTimeout(() => {
        if (get().toast?.id === id) {
          set({ toast: null });
        }
      }, 3600);
    },

    pushNotification: (n) => {
      const id = `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
      set((state) => ({
        notifications: [...state.notifications.slice(-3), { ...n, id, ts: Date.now() }]
      }));
      window.setTimeout(() => {
        set((state) => ({ notifications: state.notifications.filter((x) => x.id !== id) }));
      }, 6000);
    },

    dismissNotification: (id) =>
      set((state) => ({ notifications: state.notifications.filter((x) => x.id !== id) })),

    setUserVolume: (userId, ratio) => {
      const clamped = Math.max(0, Math.min(2, ratio));
      audioEngine.setUserVolume(userId, clamped);
      const next = { ...get().userVolumes, [userId]: clamped };
      set({ userVolumes: next });
      try {
        localStorage.setItem('unicorn-user-volumes', JSON.stringify(next));
      } catch {
        // Storage unavailable — volume applies for this session only
      }
    },

    setStreamVolume: (streamerId, ratio) => {
      const clamped = Math.max(0, Math.min(1, ratio));
      const next = { ...get().streamVolumes, [streamerId]: clamped };
      set({ streamVolumes: next });
      try {
        localStorage.setItem('unicorn-stream-volumes', JSON.stringify(next));
      } catch {
        // Storage unavailable — volume applies for this session only
      }
    },

    sendMessage: async (content, attachments) => {
      const channelId = get().activeTextChannelId;
      if (!channelId || !socketRef) return;
      const replyToId = get().replyingTo?.id ?? null;

      await new Promise<void>((resolve, reject) => {
        socketRef!.emit(
          'message:send',
          { channelId, content, attachments, replyToId },
          (res) => {
            if (res.ok) {
              set({ replyingTo: null });
              resolve();
            } else {
              reject(new Error(res.error ?? 'Failed to send message'));
            }
          }
        );
      });
    },

    editMessage: (messageId, content) => {
      socketRef?.emit('message:edit', { messageId, content });
    },

    deleteMessage: (messageId, channelId) => {
      socketRef?.emit('message:delete', { messageId, channelId });
    },

    toggleReaction: (messageId, channelId, emoji) => {
      socketRef?.emit('message:react', { messageId, channelId, emoji });
    },

    togglePin: async (message) => {
      try {
        await api.setPin(message.channelId, message.id, !message.pinned);
      } catch (err) {
        get().showToast((err as Error).message, 'error');
      }
    },

    jumpToMessage: (message) => {
      const state = get();
      const thread = state.dmThreads.find((t) => t.channelId === message.channelId);
      set({ pendingJump: { channelId: message.channelId, messageId: message.id } });
      if (thread) {
        set({ viewMode: 'home', showVoiceStage: false });
        void state.selectChannel(message.channelId);
        return;
      }
      const server = state.servers.find((s) =>
        s.channels.some((c) => c.id === message.channelId)
      );
      if (server) {
        if (state.activeServerId !== server.server.id) {
          state.selectServer(server.server.id);
        }
        void state.selectChannel(message.channelId);
      }
    },

    emitTyping: () => {
      const channelId = get().activeTextChannelId;
      const now = Date.now();
      if (!channelId || !socketRef || now - lastTypingSentAt < 2000) return;
      lastTypingSentAt = now;
      socketRef.emit('typing:start', channelId);
    },

    updatePresence: async (presence, statusText) => {
      const { user } = await api.updateProfile({ presence, statusText });
      set({ user });
      socketRef?.emit('presence:update', { presence, statusText });
    },

    joinVoiceChannel: async (channel) => {
      if (!socketRef) return;
      audioEngine.unlockAudio();
      const prevVoice = get().voiceChannelId;
      if (prevVoice === channel.id) {
        set({ showVoiceStage: true });
        return;
      }
      if (prevVoice) {
        get().leaveVoiceChannel();
      }

      try {
        await audioEngine.startLocalMic();
      } catch {
        get().showToast('Microphone unavailable — joined in listen-only mode', 'info');
      }

      peerManager.setCurrentChannel(channel.id);

      socketRef.emit('voice:join', channel.id, (res) => {
        if (!res.ok) {
          get().showToast(res.error ?? 'Failed to join voice', 'error');
          audioEngine.stopLocalMic();
          return;
        }
        audioEngine.playCue('join');
        const participants = res.participants ?? [];
        set((state) => ({
          voiceChannelId: channel.id,
          voiceChannelName: channel.name,
          showVoiceStage: true,
          watchedStreamerIds: [],
          focusedStreamerId: null,
          voiceParticipantsByChannel: {
            ...state.voiceParticipantsByChannel,
            [channel.id]: participants
          }
        }));

        const selfId = get().user?.id;
        for (const p of participants) {
          if (p.userId !== selfId) {
            void peerManager.ensureVoicePeer(p.userId, true);
          }
        }
      });
    },

    leaveVoiceChannel: () => {
      const current = get().voiceChannelId;
      if (!current) return;
      get().stopScreenShare();
      socketRef?.emit('voice:leave');
      peerManager.closeAll();
      peerManager.setCurrentChannel(null);
      audioEngine.stopLocalMic();
      audioEngine.playCue('leave');
      if (get().activeCall && socketRef) {
        socketRef.emit('call:hangup', get().activeCall!.callId);
      }
      set({
        voiceChannelId: null,
        voiceChannelName: null,
        showVoiceStage: false,
        watchedStreamerIds: [],
        focusedStreamerId: null,
        remoteScreenStreams: {},
        remoteCameraStreams: {},
        localCameraStream: null,
        telemetry: {},
        peerStatuses: {},
        speaking: false,
        activeCall: null
      });
    },

    setStageSpeaker: (targetUserId, speaker) => {
      socketRef?.emit('stage:promote', { targetUserId, speaker });
    },

    moveVoiceUser: (targetUserId, toChannelId) => {
      if (!socketRef) return;
      socketRef.emit('voice:move', { targetUserId, toChannelId }, (res) => {
        if (res?.ok) {
          get().showToast('Member moved');
        } else {
          get().showToast(res?.error ?? 'Could not move member', 'error');
        }
      });
    },

    toggleMute: () => {
      const nextMuted = !get().muted;
      const deafened = nextMuted ? get().deafened : false;
      audioEngine.setMuteDeafen(nextMuted, deafened);
      audioEngine.playCue(nextMuted ? 'mute' : 'unmute');
      set({ muted: nextMuted, deafened, speaking: false });
      if (get().voiceChannelId && socketRef) {
        socketRef.emit('voice:state', { muted: nextMuted, deafened, speaking: false });
      }
    },

    toggleDeafen: () => {
      const nextDeafened = !get().deafened;
      const nextMuted = nextDeafened ? true : get().muted;
      audioEngine.setMuteDeafen(nextMuted, nextDeafened);
      audioEngine.playCue(nextDeafened ? 'deafen' : 'undeafen');
      set({ deafened: nextDeafened, muted: nextMuted, speaking: false });
      if (get().voiceChannelId && socketRef) {
        socketRef.emit('voice:state', { muted: nextMuted, deafened: nextDeafened, speaking: false });
      }
    },

    startScreenShare: async (config, electronSourceId) => {
      const { voiceChannelId, user } = get();
      if (!voiceChannelId || !socketRef || !user) {
        throw new Error('Join a voice channel before streaming');
      }

      const { stream, actualWidth, actualHeight } = await peerManager.captureScreenStream(
        config,
        electronSourceId
      );

      // Cleanly handle user clicking native browser "Stop sharing" bar
      const videoTrack = stream.getVideoTracks()[0];
      if (videoTrack) {
        videoTrack.onended = () => {
          get().stopScreenShare();
        };
      }

      audioEngine.playCue('stream_start');
      set({
        isStreaming: true,
        localStreamMeta: config,
        localScreenStream: stream,
        focusedStreamerId: user.id,
        showVoiceStage: true
      });

      socketRef.emit('stream:start', {
        ...config,
        actualWidth,
        actualHeight
      });
    },

    updateScreenShare: async (patch) => {
      const current = get().localStreamMeta;
      if (!current || !get().isStreaming) return;
      const next = { ...current, ...patch };
      await peerManager.updateLiveStreamConfig(patch);
      set({ localStreamMeta: next });
      socketRef?.emit('stream:update', patch);
    },

    stopScreenShare: () => {
      if (!get().isStreaming) return;
      peerManager.stopLocalScreenStream();
      socketRef?.emit('stream:stop');
      audioEngine.playCue('stream_stop');
      set((state) => ({
        isStreaming: false,
        localStreamMeta: null,
        localScreenStream: null,
        focusedStreamerId:
          state.focusedStreamerId === state.user?.id ? null : state.focusedStreamerId
      }));
    },

    setCameraEnabled: async (enabled) => {
      const { voiceChannelId, user } = get();
      if (enabled) {
        if (!voiceChannelId || !socketRef || !user) {
          throw new Error('Join a voice channel before turning the camera on');
        }
        if (get().localCameraStream) return;
        const stream = await navigator.mediaDevices.getUserMedia({
          video: {
            width: { ideal: 1280 },
            height: { ideal: 720 },
            frameRate: { ideal: 30, max: 30 },
            facingMode: 'user'
          },
          audio: false
        });
        const videoTrack = stream.getVideoTracks()[0];
        if (videoTrack) {
          videoTrack.onended = () => {
            void get().setCameraEnabled(false);
          };
        }
        peerManager.setLocalCameraStream(stream);
        set({ localCameraStream: stream, showVoiceStage: true });
        // NOTE v1: server holds one streamMeta per user, so publishing
        // camera replaces the screen meta (existing P2P screen flows are
        // unaffected). Stopping camera emits stream:stop.
        socketRef.emit('stream:start', {
          kind: 'camera',
          resolution: '720p',
          fps: 30,
          maxBitrateKbps: 2500,
          codec: 'H264',
          degradationPreference: 'maintain-framerate',
          includeSystemAudio: false,
          sourceName: 'Camera',
          actualWidth: 1280,
          actualHeight: 720
        });
      } else {
        if (!get().localCameraStream) return;
        peerManager.stopLocalCameraStream();
        set({ localCameraStream: null });
        socketRef?.emit('stream:stop');
      }
    },

    watchStream: (streamerUserId) => {
      const { voiceChannelId, watchedStreamerIds } = get();
      if (!voiceChannelId || !socketRef) return;
      audioEngine.unlockAudio();
      if (!watchedStreamerIds.includes(streamerUserId)) {
        set({
          watchedStreamerIds: [...watchedStreamerIds, streamerUserId],
          focusedStreamerId: streamerUserId,
          showVoiceStage: true
        });
        socketRef.emit('stream:watch', { channelId: voiceChannelId, streamerUserId });
        peerManager.scheduleWatchRelaySafety(streamerUserId);
      } else {
        set({ focusedStreamerId: streamerUserId, showVoiceStage: true });
      }
    },

    unwatchStream: (streamerUserId) => {
      const { voiceChannelId } = get();
      if (!voiceChannelId || !socketRef) return;
      socketRef.emit('stream:unwatch', { channelId: voiceChannelId, streamerUserId });
      peerManager.closeRemoteScreenViewer(streamerUserId);
      set((state) => {
        const remaining = state.watchedStreamerIds.filter((id) => id !== streamerUserId);
        return {
          watchedStreamerIds: remaining,
          focusedStreamerId:
            state.focusedStreamerId === streamerUserId ? remaining[0] ?? null : state.focusedStreamerId
        };
      });
    },

    setFocusedStreamerId: (userId) => set({ focusedStreamerId: userId }),

    startDirectCall: (calleeId, channelId) => {
      if (!socketRef) return;
      socketRef.emit('call:ring', { calleeId, channelId }, (res) => {
        if (res.ok && res.call) {
          set({ activeCall: res.call });
          audioEngine.startRingLoop();
        } else {
          get().showToast(res.error ?? 'Failed to start call', 'error');
        }
      });
    },

    acceptIncomingCall: async () => {
      const call = get().incomingCall;
      if (!call || !socketRef) return;
      audioEngine.unlockAudio();
      audioEngine.stopRingLoop();
      socketRef.emit('call:accept', call.callId);
      set({ incomingCall: null, activeCall: { ...call, status: 'active' } });
    },

    declineIncomingCall: () => {
      const call = get().incomingCall;
      if (!call || !socketRef) return;
      audioEngine.stopRingLoop();
      socketRef.emit('call:decline', call.callId);
      set({ incomingCall: null });
    },

    hangupActiveCall: () => {
      const call = get().activeCall;
      if (!call || !socketRef) return;
      audioEngine.stopRingLoop();
      socketRef.emit('call:hangup', call.callId);
      get().leaveVoiceChannel();
      set({ activeCall: null });
    },

    updateAudioPrefs: (patch) => {
      const next = { ...get().audioPrefs, ...patch };
      localStorage.setItem('unicorn_audio_prefs', JSON.stringify(next));
      audioEngine.setPreferences(next);
      set({ audioPrefs: next });
      if (patch.pttEnabled !== undefined || patch.pttKey !== undefined) {
        void window.unicornDesktop?.setPttShortcut(next.pttEnabled ? next.pttKey : null);
      }
      if (
        get().voiceChannelId &&
        (patch.inputDeviceId !== undefined ||
          patch.echoCancellation !== undefined ||
          patch.noiseSuppression !== undefined ||
          patch.autoGainControl !== undefined)
      ) {
        void audioEngine.startLocalMic().catch(() => undefined);
      }
    },

    updateStreamDefaults: (patch) => {
      const next = { ...get().streamDefaults, ...patch };
      localStorage.setItem('unicorn_stream_defaults', JSON.stringify(next));
      set({ streamDefaults: next });
    },

    updateIceSettings: (patch) => {
      const next = { ...get().iceSettings, ...patch };
      localStorage.setItem('unicorn_ice_settings', JSON.stringify(next));
      peerManager.setIceSettings(next);
      set({ iceSettings: next });
    }
  };
});
