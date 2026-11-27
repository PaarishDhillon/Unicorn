import type { Server as SocketIOServer, Socket } from 'socket.io';
import {
  MAX_MESSAGE_LENGTH,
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
    if (!online) return { ...user, presence: 'offline' };
    return { ...user, presence: user.presence === 'offline' ? 'online' : user.presence };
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
      socket.to(`channel:${channelId}`).emit('typing:user', {
        channelId,
        userId: user.id,
        displayName: user.displayName
      });
    });

    socket.on('presence:update', (payload) => {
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
      const prevChannelId = rooms.getUserVoiceChannel(user.id);
      if (prevChannelId && prevChannelId !== channelId) {
        leaveCurrentVoice(user.id, socket);
      }

      const freshUser = withLivePresence(db.getUserById(user.id) ?? user);
      const { participant, participants } = rooms.joinVoiceChannel(channelId, freshUser);
      socket.join(`voice:${channelId}`);

      socket.to(`voice:${channelId}`).emit('voice:user-joined', participant);
      broadcastVoiceChannelState(channelId);
      ack?.({ ok: true, participants });
    });

    socket.on('voice:leave', () => {
      leaveCurrentVoice(user.id, socket);
    });

    socket.on('voice:state', (state) => {
      const updated = rooms.updateVoiceState(user.id, state);
      if (!updated) return;
      io.to(`voice:${updated.channelId}`).emit('voice:user-updated', updated);
      broadcastVoiceChannelState(updated.channelId);
    });

    socket.on('stream:start', (config) => {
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

    // ---- WebRTC Signaling Relay ----

    socket.on('rtc:offer', (payload) => {
      io.to(`user:${payload.toUserId}`).emit('rtc:offer', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('rtc:answer', (payload) => {
      io.to(`user:${payload.toUserId}`).emit('rtc:answer', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('rtc:ice-candidate', (payload) => {
      io.to(`user:${payload.toUserId}`).emit('rtc:ice-candidate', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:voice', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:voice', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-request', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      io.to(`user:${payload.streamerUserId}`).emit('relay:screen-request', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-frame', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:screen-frame', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-ack', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      io.to(`user:${payload.toUserId}`).emit('relay:screen-ack', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-audio', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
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
      const caller = withLivePresence(db.getUserById(user.id) ?? user);
      const call = rooms.createDirectCall(caller, payload.calleeId, payload.channelId);
      io.to(`user:${payload.calleeId}`).emit('call:incoming', call);
      ack?.({ ok: true, call });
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
