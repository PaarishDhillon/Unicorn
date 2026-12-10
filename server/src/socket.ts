import type { Server as SocketIOServer, Socket } from 'socket.io';
import {
  MAX_MESSAGE_LENGTH,
  PERMISSIONS,
  type ClientToServerEvents,
  type PublicUser,
  type ServerToClientEvents
} from '@unicorn/shared';
import type { UnicornDatabase } from './db.js';
import type { LiveRoomManager } from './rooms.js';

interface SocketData {
  user: PublicUser;
}

export type UnicornIO = SocketIOServer<
  ClientToServerEvents,
  ServerToClientEvents,
  Record<string, never>,
  SocketData
>;

export function attachSocketHandlers(
  io: UnicornIO,
  db: UnicornDatabase,
  rooms: LiveRoomManager
): {
  broadcastUserUpdated: (user: PublicUser) => void;
  broadcastServerUpdated: (serverId: string) => void;
  notifyFriendsUpdated: (userIds: string[]) => void;
} {
  function withLivePresence(user: PublicUser): PublicUser {
    const online = rooms.isUserOnline(user.id);
    // Invisible users appear offline to everyone else
    if (!online || user.presence === 'invisible') {
      return { ...user, presence: 'offline' };
    }
    // Auto-idle after 5+ minutes of inactivity (stored setting untouched)
    return {
      ...user,
      presence:
        user.presence === 'online' && rooms.isUserIdle(user.id)
          ? 'idle'
          : user.presence === 'offline'
            ? 'online'
            : user.presence
    };
  }

  function broadcastUserUpdated(user: PublicUser): void {
    const liveUser = withLivePresence(user);
    const servers = db.listUserServers(user.id);
    for (const s of servers) {
      io.to(`server:${s.server.id}`).emit('user:updated', liveUser);
    }
    const friends = db.listFriends(user.id);
    for (const f of friends) {
      io.to(`user:${f.user.id}`).emit('user:updated', liveUser);
    }
    io.to(`user:${user.id}`).emit('user:updated', liveUser);
  }

  // Auto-idle sweeper: announce presence once when a connected user
  // crosses the inactivity threshold (and forget them when active again)
  const idleAnnounced = new Set<string>();
  const idleSweeper = setInterval(() => {
    for (const userId of rooms.listOnlineUserIds()) {
      const idle = rooms.isUserIdle(userId);
      if (idle && !idleAnnounced.has(userId)) {
        idleAnnounced.add(userId);
        const fresh = db.getUserById(userId);
        if (fresh) broadcastUserUpdated(fresh);
      } else if (!idle) {
        idleAnnounced.delete(userId);
      }
    }
  }, 30000);
  idleSweeper.unref();

  /** Stage role for a joiner: server owner and promoted speakers speak; others listen. */
  function stageJoinOptions(channelId: string, userId: string) {
    const ch = db.getChannelById(channelId);
    if (!ch?.isStage) return undefined;
    const stageServer = ch.serverId ? db.getServerById(ch.serverId) : null;
    return {
      stageRole:
        stageServer?.ownerId === userId || rooms.isStageSpeaker(channelId, userId)
          ? ('speaker' as const)
          : ('audience' as const)
    };
  }

  function broadcastServerUpdated(serverId: string): void {
    const detail = db.getServerDetail(serverId);
    if (!detail) return;
    const enriched = {
      ...detail,
      members: detail.members.map(withLivePresence)
    };
    for (const m of enriched.members) {
      for (const sid of rooms.getUserSocketIds(m.id)) {
        io.sockets.sockets.get(sid)?.join(`server:${serverId}`);
      }
      io.to(`user:${m.id}`).emit('server:updated', enriched);
    }
  }

  function notifyFriendsUpdated(userIds: string[]): void {
    for (const uid of new Set(userIds)) {
      io.to(`user:${uid}`).emit('friend:updated');
    }
  }

  function broadcastVoiceChannelState(channelId: string): void {
    const channel = db.getChannelById(channelId);
    if (!channel) return;
    const participants = rooms.listVoiceParticipants(channelId).map((p) => ({
      ...p,
      user: withLivePresence(p.user)
    }));

    if (channel.serverId) {
      io.to(`server:${channel.serverId}`).emit('voice:channel-state', {
        channelId,
        participants
      });
    } else if (channel.type === 'dm') {
      io.to(`channel:${channelId}`).to(`voice:${channelId}`).emit('voice:channel-state', {
        channelId,
        participants
      });
    }
  }

  function leaveCurrentVoice(userId: string, socket: Socket): void {
    const left = rooms.leaveVoiceChannel(userId);
    if (!left) return;
    socket.leave(`voice:${left.channelId}`);
    if (left.hadStream) {
      io.to(`voice:${left.channelId}`).emit('stream:stopped', {
        channelId: left.channelId,
        userId
      });
    }
    io.to(`voice:${left.channelId}`).emit('voice:user-left', {
      channelId: left.channelId,
      userId
    });
    broadcastVoiceChannelState(left.channelId);
  }

  function authenticateSocket(socket: Socket, next: (err?: Error) => void): void {
    const token =
      typeof socket.handshake.auth?.token === 'string'
        ? socket.handshake.auth.token
        : typeof socket.handshake.headers.authorization === 'string'
          ? socket.handshake.headers.authorization.replace(/^Bearer\s+/i, '')
          : null;

    if (!token) {
      next(new Error('Unauthorized'));
      return;
    }

    const user = db.getUserBySessionToken(token);
    if (!user) {
      next(new Error('Invalid token'));
      return;
    }
    socket.data.user = user;
    next();
  }

  // Dedicated binary video relay namespace so video frames never head-of-line block voice or control traffic
  const videoNs = io.of('/relay-video');
  videoNs.use(authenticateSocket);
  videoNs.on('connection', (socket) => {
    const user = db.getUserById(socket.data.user.id) ?? socket.data.user;
    socket.data.user = user;
    socket.join(`user:${user.id}`);

    socket.on('relay:screen-frame', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      videoNs.to(`user:${payload.toUserId}`).emit('relay:screen-frame', {
        ...payload,
        fromUserId: user.id
      });
    });
  });

  io.use(authenticateSocket);

  io.on('connection', (socket) => {
    const user = db.getUserById(socket.data.user.id) ?? socket.data.user;
    socket.data.user = user;

    socket.join(`user:${user.id}`);
    const servers = db.listUserServers(user.id);
    for (const s of servers) {
      socket.join(`server:${s.server.id}`);
    }

    const becameOnline = rooms.addUserSocket(user.id, socket.id);
    if (becameOnline) {
      broadcastUserUpdated(user);
    }

    socket.on('channel:join', (channelId) => {
      if (!db.canAccessChannel(channelId, user.id)) return;
      socket.join(`channel:${channelId}`);
    });

    socket.on('channel:leave', (channelId) => {
      socket.leave(`channel:${channelId}`);
    });

    socket.on('message:send', (payload, ack) => {
      if (!db.canAccessChannel(payload.channelId, user.id)) {
        ack?.({ ok: false, error: 'Access denied' });
        return;
      }
      // DM threads are friends-only: unfriended/blocked peers keep their
      // history visible but can no longer send into the thread.
      const sendChannel = db.getChannelById(payload.channelId);
      if (sendChannel?.type === 'dm') {
        const peerId = db.getDmPeerId(payload.channelId, user.id);
        if (!peerId || !db.isAcceptedFriend(user.id, peerId)) {
          ack?.({ ok: false, error: 'You can only message friends in DMs' });
          return;
        }
      }
      const trimmed = payload.content.trim();
      const attachments = payload.attachments ?? [];
      if (!trimmed && attachments.length === 0) {
        ack?.({ ok: false, error: 'Message cannot be empty' });
        return;
      }
      if (trimmed.length > MAX_MESSAGE_LENGTH) {
        ack?.({ ok: false, error: `Message exceeds ${MAX_MESSAGE_LENGTH} characters` });
        return;
      }

      // Locked channels: only managers (Manage Channels) may send
      if (
        sendChannel?.isLocked &&
        sendChannel.serverId &&
        !db.hasPermission(sendChannel.serverId, user.id, PERMISSIONS.MANAGE_CHANNELS, payload.channelId)
      ) {
        ack?.({ ok: false, error: 'This channel is locked — only managers can send messages here' });
        return;
      }

      // Per-channel Send Messages permission (server channels only)
      if (
        sendChannel?.serverId &&
        !db.hasPermission(sendChannel.serverId, user.id, PERMISSIONS.SEND_MESSAGES, payload.channelId)
      ) {
        ack?.({ ok: false, error: 'You do not have permission to send messages here' });
        return;
      }

      // Slowmode: server text channels only, server owner bypasses
      if (sendChannel && sendChannel.type === 'text' && sendChannel.slowmodeSeconds > 0) {
        const isOwner = sendChannel.serverId
          ? db.getServerById(sendChannel.serverId)?.ownerId === user.id
          : false;
        if (!isOwner) {
          const waitSeconds = rooms.consumeSlowmodeSlot(
            user.id,
            payload.channelId,
            sendChannel.slowmodeSeconds
          );
          if (waitSeconds > 0) {
            ack?.({
              ok: false,
              error: `Slowmode is on — wait ${waitSeconds}s before sending again`
            });
            return;
          }
        }
      }

      const message = db.createMessage({
        channelId: payload.channelId,
        authorId: user.id,
        content: trimmed,
        attachments,
        replyToId: payload.replyToId ?? null
      });

      const channel = db.getChannelById(payload.channelId);
      if (channel?.type === 'dm') {
        const peerId = db.getDmPeerId(channel.id, user.id);
        io.to(`user:${user.id}`).emit('message:new', message);
        if (peerId) {
          io.to(`user:${peerId}`).emit('message:new', message);
        }
      } else {
        io.to(`channel:${payload.channelId}`).emit('message:new', message);
      }

      rooms.touchUserActivity(user.id);
      ack?.({ ok: true, message });
    });

    socket.on('message:edit', (payload) => {
      const content = payload.content.trim();
      if (!content || content.length > MAX_MESSAGE_LENGTH) return;
      const updated = db.editMessage(payload.messageId, user.id, content);
      if (!updated) return;
      io.to(`channel:${updated.channelId}`).emit('message:updated', updated);
    });

    socket.on('message:delete', (payload) => {
      const result = db.deleteMessage(payload.messageId, user.id);
      if (!result) return;
      io.to(`channel:${result.channelId}`).emit('message:deleted', {
        messageId: payload.messageId,
        channelId: result.channelId
      });
    });

    socket.on('message:react', (payload) => {
      if (!db.canAccessChannel(payload.channelId, user.id)) return;
      const updated = db.toggleReaction(payload.messageId, user.id, payload.emoji);
      if (!updated) return;
      io.to(`channel:${updated.channelId}`).emit('message:updated', updated);
    });

    socket.on('typing:start', (channelId) => {
      if (!db.canAccessChannel(channelId, user.id)) return;
      rooms.touchUserActivity(user.id);
      socket.to(`channel:${channelId}`).emit('typing:user', {
        channelId,
        userId: user.id,
        displayName: user.displayName
      });
    });

    socket.on('presence:update', (payload) => {
      rooms.touchUserActivity(user.id);
      const updated = db.updateUserProfile(user.id, {
        presence: payload.presence,
        statusText: payload.statusText
      });
      if (updated) {
        socket.data.user = updated;
        broadcastUserUpdated(updated);
      }
    });

    // ---- Voice & Streaming ----

    socket.on('voice:join', (channelId, ack) => {
      if (!db.canAccessChannel(channelId, user.id)) {
        ack?.({ ok: false, error: 'Cannot join this voice channel' });
        return;
      }
      const joinPermChannel = db.getChannelById(channelId);
      if (
        joinPermChannel?.serverId &&
        !db.hasPermission(joinPermChannel.serverId, user.id, PERMISSIONS.CONNECT_VOICE, channelId)
      ) {
        ack?.({ ok: false, error: 'You do not have permission to connect to this voice channel' });
        return;
      }
      // Locked channels: only members with Manage Channels may connect
      if (
        joinPermChannel?.isLocked &&
        joinPermChannel.serverId &&
        !db.hasPermission(joinPermChannel.serverId, user.id, PERMISSIONS.MANAGE_CHANNELS, channelId)
      ) {
        ack?.({ ok: false, error: 'This channel is locked' });
        return;
      }
      const prevChannelId = rooms.getUserVoiceChannel(user.id);
      if (prevChannelId && prevChannelId !== channelId) {
        leaveCurrentVoice(user.id, socket);
      }

      const freshUser = withLivePresence(db.getUserById(user.id) ?? user);
      const stageOptions = stageJoinOptions(channelId, user.id);
      const { participant, participants } = rooms.joinVoiceChannel(channelId, freshUser, stageOptions);
      socket.join(`voice:${channelId}`);

      socket.to(`voice:${channelId}`).emit('voice:user-joined', participant);
      broadcastVoiceChannelState(channelId);
      ack?.({ ok: true, participants });
    });

    socket.on('voice:leave', () => {
      leaveCurrentVoice(user.id, socket);
    });

    socket.on('voice:state', (state) => {
      rooms.touchUserActivity(user.id);
      const updated = rooms.updateVoiceState(user.id, state);
      if (!updated) return;
      io.to(`voice:${updated.channelId}`).emit('voice:user-updated', updated);
      broadcastVoiceChannelState(updated.channelId);
    });

    socket.on('stream:start', (config) => {
      // Stage audience members cannot stream
      const currentChannelId = rooms.getUserVoiceChannel(user.id);
      if (currentChannelId && rooms.getStageRole(currentChannelId, user.id) === 'audience') return;
      // Stream permission (server channels; DM calls are friends-gated already)
      if (currentChannelId) {
        const streamChannel = db.getChannelById(currentChannelId);
        if (
          streamChannel?.serverId &&
          !db.hasPermission(streamChannel.serverId, user.id, PERMISSIONS.STREAM, currentChannelId)
        ) {
          return;
        }
      }
      const meta = rooms.startStream(user.id, config);
      if (!meta) return;
      io.to(`voice:${meta.channelId}`).emit('stream:started', meta);
      broadcastVoiceChannelState(meta.channelId);
    });

    socket.on('stream:update', (patch) => {
      const meta = rooms.updateStream(user.id, patch);
      if (!meta) return;
      io.to(`voice:${meta.channelId}`).emit('stream:updated', meta);
      broadcastVoiceChannelState(meta.channelId);
    });

    socket.on('stream:stop', () => {
      const stopped = rooms.stopStream(user.id);
      if (!stopped) return;
      io.to(`voice:${stopped.channelId}`).emit('stream:stopped', {
        channelId: stopped.channelId,
        userId: user.id
      });
      broadcastVoiceChannelState(stopped.channelId);
    });

    socket.on('stream:watch', (payload) => {
      // Only people actually sitting in the streamer's voice channel may watch
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      const meta = rooms.addStreamWatcher(payload.channelId, payload.streamerUserId, user.id);
      if (!meta) return;
      io.to(`user:${payload.streamerUserId}`).emit('stream:watcher-joined', {
        channelId: payload.channelId,
        streamerUserId: payload.streamerUserId,
        watcherUserId: user.id
      });
      io.to(`voice:${payload.channelId}`).emit('stream:updated', meta);
      broadcastVoiceChannelState(payload.channelId);
    });

    socket.on('stream:unwatch', (payload) => {
      const meta = rooms.removeStreamWatcher(payload.channelId, payload.streamerUserId, user.id);
      io.to(`user:${payload.streamerUserId}`).emit('stream:watcher-left', {
        channelId: payload.channelId,
        streamerUserId: payload.streamerUserId,
        watcherUserId: user.id
      });
      if (meta) {
        io.to(`voice:${payload.channelId}`).emit('stream:updated', meta);
        broadcastVoiceChannelState(payload.channelId);
      }
    });

    // ---- Drag-to-move between voice channels (Move Members permission) ----
    socket.on('voice:move', (payload, ack) => {
      const fail = (msg: string) => ack?.({ ok: false, error: msg });
      const targetId = payload.targetUserId;
      const toChannelId = payload.toChannelId;
      const fromChannelId = rooms.getUserVoiceChannel(targetId);
      if (!fromChannelId || fromChannelId === toChannelId) {
        fail('That person is not in another voice channel');
        return;
      }
      const toChannel = db.getChannelById(toChannelId);
      if (!toChannel || toChannel.type !== 'voice' || !toChannel.serverId) {
        fail('Destination is not a voice channel');
        return;
      }
      if (!db.hasPermission(toChannel.serverId, user.id, PERMISSIONS.MOVE_MEMBERS)) {
        fail('You need the Move Members permission');
        return;
      }
      if (!db.hasPermission(toChannel.serverId, targetId, PERMISSIONS.CONNECT_VOICE, toChannelId)) {
        fail("That user doesn't have permission to connect there");
        return;
      }
      if (
        toChannel.isLocked &&
        !db.hasPermission(toChannel.serverId, targetId, PERMISSIONS.MANAGE_CHANNELS, toChannelId)
      ) {
        fail('Destination channel is locked');
        return;
      }
      // The target client performs the actual join via voice:moved (its peer
      // connections live client-side); stage role is recomputed on that join.
      io.to(`user:${targetId}`).emit('voice:moved', {
        channelId: toChannelId,
        movedBy: user.displayName
      });
      ack?.({ ok: true });
    });

    // ---- Stage Channels (owner promotes/demotes speakers) ----
    socket.on('stage:promote', (payload) => {
      const channelId = rooms.getUserVoiceChannel(user.id);
      if (!channelId) return;
      const channel = db.getChannelById(channelId);
      if (!channel?.isStage || !channel.serverId) return;
      const server = db.getServerById(channel.serverId);
      if (server?.ownerId !== user.id) return;
      const target = rooms
        .listVoiceParticipants(channelId)
        .find((p) => p.userId === payload.targetUserId);
      if (!target) return;
      const wasStreaming = target.streaming;
      const updated = rooms.setStageSpeaker(channelId, payload.targetUserId, Boolean(payload.speaker));
      if (!updated) return;
      if (!payload.speaker && wasStreaming) {
        io.to(`voice:${channelId}`).emit('stream:stopped', {
          channelId,
          userId: payload.targetUserId
        });
      }
      io.to(`voice:${channelId}`).emit('voice:user-updated', updated);
      io.to(`user:${payload.targetUserId}`).emit('stage:role-changed', {
        channelId,
        role: updated.stageRole ?? 'audience'
      });
      broadcastVoiceChannelState(channelId);
    });

    // ---- WebRTC Signaling Relay ----

    // Media signaling is only allowed between people sharing a voice
    // channel (server voice, or a DM call both sides joined), or accepted
    // friends (DM calls). Holding an account alone is never enough.
    const canSignalWith = (targetUserId: string) => {
      if (!targetUserId) return false;
      const mine = rooms.getUserVoiceChannel(user.id);
      if (mine && mine === rooms.getUserVoiceChannel(targetUserId)) return true;
      return db.isAcceptedFriend(user.id, targetUserId);
    };

    socket.on('rtc:offer', (payload) => {
      if (!canSignalWith(payload.toUserId)) return;
      io.to(`user:${payload.toUserId}`).emit('rtc:offer', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('rtc:answer', (payload) => {
      if (!canSignalWith(payload.toUserId)) return;
      io.to(`user:${payload.toUserId}`).emit('rtc:answer', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('rtc:ice-candidate', (payload) => {
      if (!canSignalWith(payload.toUserId)) return;
      io.to(`user:${payload.toUserId}`).emit('rtc:ice-candidate', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:voice', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:voice', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-request', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.streamerUserId) !== payload.channelId) return;
      io.to(`user:${payload.streamerUserId}`).emit('relay:screen-request', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-frame', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:screen-frame', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-ack', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:screen-ack', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-audio', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:screen-audio', {
        ...payload,
        fromUserId: user.id
      });
    });

    // ---- 1-on-1 DM Calls ----

    socket.on('call:ring', (payload, ack) => {
      if (!db.canAccessChannel(payload.channelId, user.id)) {
        ack?.({ ok: false, error: 'Cannot access DM channel' });
        return;
      }
      // Callee must be the other participant of this DM, and a friend —
      // no ringing strangers, ex-friends, or arbitrary user IDs.
      const dmPeerId = db.getDmPeerId(payload.channelId, user.id);
      if (dmPeerId !== payload.calleeId || !db.isAcceptedFriend(user.id, payload.calleeId)) {
        ack?.({ ok: false, error: 'You can only call friends in DMs' });
        return;
      }
      // Do Not Disturb callees are not rung at all
      const callee = db.getUserById(payload.calleeId);
      if (callee?.presence === 'dnd') {
        ack?.({ ok: false, error: 'That user is in Do Not Disturb' });
        return;
      }
      const caller = withLivePresence(db.getUserById(user.id) ?? user);
      const call = rooms.createDirectCall(caller, payload.calleeId, payload.channelId);
      io.to(`user:${payload.calleeId}`).emit('call:incoming', call);
      ack?.({ ok: true, call });
      // Ring timeout: unanswered calls end cleanly after 30 seconds
      const ringTimer = setTimeout(() => {
        const pending = rooms.getDirectCall(call.callId);
        if (pending && pending.status === 'ringing') {
          rooms.endDirectCall(call.callId);
          io.to(`user:${call.caller.id}`).emit('call:ended', {
            callId: call.callId,
            reason: 'timeout'
          });
          io.to(`user:${call.calleeId}`).emit('call:ended', {
            callId: call.callId,
            reason: 'timeout'
          });
        }
      }, 30000);
      ringTimer.unref();
    });

    socket.on('call:accept', (callId) => {
      const call = rooms.acceptDirectCall(callId, user.id);
      if (!call) return;
      io.to(`user:${call.caller.id}`).emit('call:accepted', call);
      io.to(`user:${call.calleeId}`).emit('call:accepted', call);
    });

    socket.on('call:decline', (callId) => {
      const call = rooms.endDirectCall(callId);
      if (!call) return;
      io.to(`user:${call.caller.id}`).emit('call:declined', { callId, byUserId: user.id });
      io.to(`user:${call.calleeId}`).emit('call:ended', { callId, reason: 'declined' });
    });

    socket.on('call:hangup', (callId) => {
      const call = rooms.endDirectCall(callId);
      if (!call) return;
      io.to(`user:${call.caller.id}`).emit('call:ended', { callId, reason: 'hangup' });
      io.to(`user:${call.calleeId}`).emit('call:ended', { callId, reason: 'hangup' });
    });

    socket.on('disconnect', () => {
      const becameOffline = rooms.removeUserSocket(user.id, socket.id);
      if (becameOffline) {
        leaveCurrentVoice(user.id, socket);
        for (const call of rooms.listCallsForUser(user.id)) {
          rooms.endDirectCall(call.callId);
          const otherId = call.caller.id === user.id ? call.calleeId : call.caller.id;
          io.to(`user:${otherId}`).emit('call:ended', {
            callId: call.callId,
            reason: 'disconnect'
          });
        }
        broadcastUserUpdated(user);
      }
    });
  });

  return {
    broadcastUserUpdated,
    broadcastServerUpdated,
    notifyFriendsUpdated
  };
}
