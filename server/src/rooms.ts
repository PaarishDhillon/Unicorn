import { randomUUID } from 'node:crypto';
import type {
  DirectCallState,
  PublicUser,
  StreamMetadata,
  StreamQualityConfig,
  VoiceParticipant
} from '@unicorn/shared';

interface InternalVoiceEntry {
  userId: string;
  user: PublicUser;
  channelId: string;
  muted: boolean;
  deafened: boolean;
  speaking: boolean;
  streamMeta: StreamMetadata | null;
  watchers: Set<string>;
}

export class LiveRoomManager {
  private readonly userSockets = new Map<string, Set<string>>();
  private readonly voiceChannels = new Map<string, Map<string, InternalVoiceEntry>>();
  private readonly userCurrentVoiceChannel = new Map<string, string>();
  private readonly directCalls = new Map<string, DirectCallState>();

  addUserSocket(userId: string, socketId: string): boolean {
    let sockets = this.userSockets.get(userId);
    const wasOffline = !sockets || sockets.size === 0;
    if (!sockets) {
      sockets = new Set();
      this.userSockets.set(userId, sockets);
    }
    sockets.add(socketId);
    return wasOffline;
  }

  removeUserSocket(userId: string, socketId: string): boolean {
    const sockets = this.userSockets.get(userId);
    if (!sockets) return true;
    sockets.delete(socketId);
    if (sockets.size === 0) {
      this.userSockets.delete(userId);
      return true;
    }
    return false;
  }

  isUserOnline(userId: string): boolean {
    const sockets = this.userSockets.get(userId);
    return Boolean(sockets && sockets.size > 0);
  }

  getUserSocketIds(userId: string): string[] {
    return Array.from(this.userSockets.get(userId) ?? []);
  }

  getUserVoiceChannel(userId: string): string | null {
    return this.userCurrentVoiceChannel.get(userId) ?? null;
  }

  joinVoiceChannel(channelId: string, user: PublicUser): {
    previousChannelId: string | null;
    participant: VoiceParticipant;
    participants: VoiceParticipant[];
  } {
    const previousChannelId = this.userCurrentVoiceChannel.get(user.id) ?? null;
    if (previousChannelId && previousChannelId !== channelId) {
      this.leaveVoiceChannel(user.id);
    }

    let room = this.voiceChannels.get(channelId);
    if (!room) {
      room = new Map();
      this.voiceChannels.set(channelId, room);
    }

    const existing = room.get(user.id);
    const entry: InternalVoiceEntry = existing ?? {
      userId: user.id,
      user,
      channelId,
      muted: false,
      deafened: false,
      speaking: false,
      streamMeta: null,
      watchers: new Set()
    };
    entry.user = user;
    room.set(user.id, entry);
    this.userCurrentVoiceChannel.set(user.id, channelId);

    return {
      previousChannelId: previousChannelId !== channelId ? previousChannelId : null,
      participant: this.toPublicParticipant(entry),
      participants: this.listVoiceParticipants(channelId)
    };
  }

  leaveVoiceChannel(userId: string): { channelId: string; hadStream: boolean } | null {
    const channelId = this.userCurrentVoiceChannel.get(userId);
    if (!channelId) return null;
    this.userCurrentVoiceChannel.delete(userId);

    const room = this.voiceChannels.get(channelId);
    if (!room) return { channelId, hadStream: false };

    const entry = room.get(userId);
    const hadStream = Boolean(entry?.streamMeta);
    room.delete(userId);

    // Also remove this user from any watcher sets in this channel
    for (const peer of room.values()) {
      if (peer.watchers.delete(userId) && peer.streamMeta) {
        peer.streamMeta.watcherCount = peer.watchers.size;
      }
    }

    if (room.size === 0) {
      this.voiceChannels.delete(channelId);
    }
    return { channelId, hadStream };
  }

  updateVoiceState(
    userId: string,
    state: { muted: boolean; deafened: boolean; speaking: boolean }
  ): VoiceParticipant | null {
    const channelId = this.userCurrentVoiceChannel.get(userId);
    if (!channelId) return null;
    const entry = this.voiceChannels.get(channelId)?.get(userId);
    if (!entry) return null;

    entry.muted = state.muted;
    entry.deafened = state.deafened;
    entry.speaking = state.muted || state.deafened ? false : state.speaking;
    return this.toPublicParticipant(entry);
  }

  startStream(
    userId: string,
    config: StreamQualityConfig & { actualWidth?: number; actualHeight?: number }
  ): StreamMetadata | null {
    const channelId = this.userCurrentVoiceChannel.get(userId);
    if (!channelId) return null;
    const entry = this.voiceChannels.get(channelId)?.get(userId);
    if (!entry) return null;

    entry.watchers.clear();
    entry.streamMeta = {
      ...config,
      userId,
      channelId,
      startedAt: Date.now(),
      watcherCount: 0
    };
    return { ...entry.streamMeta };
  }

  updateStream(
    userId: string,
    patch: Partial<StreamQualityConfig> & { actualWidth?: number; actualHeight?: number }
  ): StreamMetadata | null {
    const channelId = this.userCurrentVoiceChannel.get(userId);
    if (!channelId) return null;
    const entry = this.voiceChannels.get(channelId)?.get(userId);
    if (!entry || !entry.streamMeta) return null;

    entry.streamMeta = {
      ...entry.streamMeta,
      ...patch
    };
    return { ...entry.streamMeta };
  }

  stopStream(userId: string): { channelId: string } | null {
    const channelId = this.userCurrentVoiceChannel.get(userId);
    if (!channelId) return null;
    const entry = this.voiceChannels.get(channelId)?.get(userId);
    if (!entry || !entry.streamMeta) return null;

    entry.streamMeta = null;
    entry.watchers.clear();
    return { channelId };
  }

  addStreamWatcher(channelId: string, streamerUserId: string, watcherUserId: string): StreamMetadata | null {
    const entry = this.voiceChannels.get(channelId)?.get(streamerUserId);
    if (!entry || !entry.streamMeta) return null;
    entry.watchers.add(watcherUserId);
    entry.streamMeta.watcherCount = entry.watchers.size;
    return { ...entry.streamMeta };
  }

  removeStreamWatcher(channelId: string, streamerUserId: string, watcherUserId: string): StreamMetadata | null {
    const entry = this.voiceChannels.get(channelId)?.get(streamerUserId);
    if (!entry || !entry.streamMeta) return null;
    entry.watchers.delete(watcherUserId);
    entry.streamMeta.watcherCount = entry.watchers.size;
    return { ...entry.streamMeta };
  }

  listVoiceParticipants(channelId: string): VoiceParticipant[] {
    const room = this.voiceChannels.get(channelId);
    if (!room) return [];
    return Array.from(room.values()).map((e) => this.toPublicParticipant(e));
  }

  // ---- Direct 1-on-1 Calls ----

  createDirectCall(caller: PublicUser, calleeId: string, channelId: string): DirectCallState {
    const call: DirectCallState = {
      callId: randomUUID(),
      channelId,
      caller,
      calleeId,
      status: 'ringing'
    };
    this.directCalls.set(call.callId, call);
    return call;
  }

  getDirectCall(callId: string): DirectCallState | null {
    return this.directCalls.get(callId) ?? null;
  }

  acceptDirectCall(callId: string, userId: string): DirectCallState | null {
    const call = this.directCalls.get(callId);
    if (!call || call.calleeId !== userId) return null;
    call.status = 'active';
    return call;
  }

  endDirectCall(callId: string): DirectCallState | null {
    const call = this.directCalls.get(callId);
    if (!call) return null;
    this.directCalls.delete(callId);
    return call;
  }

  listCallsForUser(userId: string): DirectCallState[] {
    return Array.from(this.directCalls.values()).filter(
      (c) => c.caller.id === userId || c.calleeId === userId
    );
  }

  private toPublicParticipant(entry: InternalVoiceEntry): VoiceParticipant {
    return {
      userId: entry.userId,
      user: entry.user,
      channelId: entry.channelId,
      muted: entry.muted,
      deafened: entry.deafened,
      speaking: entry.speaking,
      streaming: Boolean(entry.streamMeta),
      streamMeta: entry.streamMeta ? { ...entry.streamMeta } : null
    };
  }
}
