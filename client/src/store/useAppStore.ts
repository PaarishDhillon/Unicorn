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

export type ActiveModal =
  | null
  | 'goLive'
  | 'settings'
  | 'createServer'
  | 'joinServer'
  | 'createChannel'
  | 'invite';

interface TypingEntry {
  userId: string;
  displayName: string;
  expiresAt: number;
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

  servers: ServerDetail[];
  friends: FriendEntry[];
  dmThreads: DmThread[];
  messagesByChannel: Record<string, Message[]>;
  unreadChannels: Record<string, number>;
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
  watchedStreamerIds: string[];
  focusedStreamerId: string | null;
  remoteScreenStreams: Record<string, MediaStream>;
  telemetry: Record<string, StreamTelemetry>;
  peerStatuses: Record<string, PeerTransportStatus>;

  activeCall: DirectCallState | null;
  incomingCall: DirectCallState | null;

  audioPrefs: AudioPreferences;
  streamDefaults: StreamQualityConfig;
  iceSettings: IceSettings;
  activeModal: ActiveModal;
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
  setActiveModal: (modal: ActiveModal) => void;
  setReplyingTo: (msg: Message | null) => void;
  showToast: (message: string, kind?: 'info' | 'error') => void;

  sendMessage: (content: string, attachments?: Attachment[]) => Promise<void>;
  editMessage: (messageId: string, content: string) => void;
  deleteMessage: (messageId: string, channelId: string) => void;
  toggleReaction: (messageId: string, channelId: string, emoji: string) => void;
  emitTyping: () => void;
  updatePresence: (presence: Exclude<PresenceStatus, 'offline'>, statusText?: string) => Promise<void>;

  joinVoiceChannel: (channel: Channel) => Promise<void>;
  leaveVoiceChannel: () => void;
  toggleMute: () => void;
  toggleDeafen: () => void;
  startScreenShare: (config: StreamQualityConfig, electronSourceId?: string) => Promise<void>;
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
  const initialStreamDefaults: StreamQualityConfig = {
    ...rawStreamDefaults,
    fps: rawStreamDefaults.fps === 30 ? 30 : 60,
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

    socket.on('friend:updated', () => {
      void Promise.all([api.listFriends(), api.listDmThreads()]).then(([f, d]) => {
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
      void api.listDmThreads().then((d) => set({ dmThreads: d.threads })).catch(() => undefined);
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
      if (meta.userId !== get().user?.id && meta.channelId === get().voiceChannelId) {
        audioEngine.playCue('stream_start');
      }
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
      }
    });

    socket.on('stream:watcher-left', ({ streamerUserId, watcherUserId }) => {
      if (streamerUserId === get().user?.id) {
        peerManager.stopScreenOfferToWatcher(watcherUserId);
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
        position: 0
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

    servers: [],
    friends: [],
    dmThreads: [],
    messagesByChannel: {},
    unreadChannels: {},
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
    watchedStreamerIds: [],
    focusedStreamerId: null,
    remoteScreenStreams: {},
    telemetry: {},
    peerStatuses: {},

    activeCall: null,
    incomingCall: null,

    audioPrefs: initialAudioPrefs,
    streamDefaults: initialStreamDefaults,
    iceSettings: initialIceSettings,
    activeModal: null,
    toast: null,

    setServerUrl: (url) => {
      api.setServerUrl(url);
      set({ serverUrl: api.getServerUrl() });
    },

    bootstrapSession: async () => {
      set({ initializing: true });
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
        return {
          activeTextChannelId: channelId,
          showVoiceStage: false,
          replyingTo: null,
          unreadChannels: unread
        };
      });

      try {
        const { messages } = await api.listMessages(channelId);
        set((state) => ({
          messagesByChannel: {
            ...state.messagesByChannel,
            [channelId]: messages
          }
        }));
      } catch (err) {
        get().showToast((err as Error).message, 'error');
      }
    },

    setShowVoiceStage: (show) => set({ showVoiceStage: show }),
    toggleMemberList: () => set((s) => ({ showMemberList: !s.showMemberList })),
    setActiveModal: (modal) => set({ activeModal: modal }),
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
        telemetry: {},
        peerStatuses: {},
        speaking: false,
        activeCall: null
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
