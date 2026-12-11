import type { Server as HttpServer } from 'node:http';
import type { Server as SocketIOServer, Socket } from 'socket.io';
import { WebSocketServer, type WebSocket } from 'ws';
import {
  MAX_MESSAGE_LENGTH,
  PERMISSIONS,
  type Attachment,
  type ClientToServerEvents,
  type DirectCallState,
  type Message,
  type PublicUser,
  type ServerToClientEvents,
  type StreamQualityConfig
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
  rooms: LiveRoomManager,
  httpServer: HttpServer
): {
  broadcastUserUpdated: (user: PublicUser) => void;
  broadcastServerUpdated: (serverId: string) => void;
  notifyFriendsUpdated: (userIds: string[]) => void;
  broadcastMessagePinned: (message: Message) => void;
  broadcastServerDeleted: (serverId: string, memberIds: string[]) => void;
  broadcastMessageUnpinned: (channelId: string, messageId: string) => void;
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

  // ---- Plain WebSocket transport (GPUI desktop client) ----
  // Same rooms/events as Socket.IO above; both transports publish through
  // the helpers below so web and desktop clients interoperate.
  interface WsClientConn {
    ws: WebSocket;
    user: PublicUser;
    socketId: string;
    rooms: Set<string>;
  }
  const wsClients = new Set<WsClientConn>();
  const wsRooms = new Map<string, Set<WsClientConn>>();

  function wsJoinRoom(client: WsClientConn, room: string) {
    client.rooms.add(room);
    let set = wsRooms.get(room);
    if (!set) {
      set = new Set();
      wsRooms.set(room, set);
    }
    set.add(client);
  }

  function wsLeaveRoom(client: WsClientConn, room: string) {
    client.rooms.delete(room);
    wsRooms.get(room)?.delete(client);
  }

  function wsSend(client: WsClientConn, event: string, payload: unknown, ackId?: string) {
    if (client.ws.readyState !== client.ws.OPEN) return;
    client.ws.send(JSON.stringify(ackId ? { event, payload, ackId } : { event, payload }));
  }

  function wsPublishToRoom(room: string, event: string, payload: unknown, exceptUserId?: string) {
    wsRooms.get(room)?.forEach((c) => {
      if (c.user.id !== exceptUserId) wsSend(c, event, payload);
    });
  }

  function wsPublishToUsers(userIds: Iterable<string>, event: string, payload: unknown) {
    for (const uid of new Set(userIds)) {
      wsPublishToRoom(`user:${uid}`, event, payload);
    }
  }

  // Relay screen frames carry binary chunks; plain-WS clients need base64.
  function relayBinaryToBase64(data: unknown): string | null {
    if (typeof data === 'string') return data;
    if (data instanceof ArrayBuffer) return Buffer.from(data).toString('base64');
    if (ArrayBuffer.isView(data))
      return Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString('base64');
    if (Array.isArray(data))
      return Buffer.from(data.map((n) => (typeof n === 'number' ? n & 0xff : 0))).toString('base64');
    return null;
  }

  function publishRelayScreenAudioToUser(toUserId: string, payload: unknown) {
    (io.to(`user:${toUserId}`) as unknown as { emit: (e: string, p: unknown) => void }).emit(
      'relay:screen-audio',
      payload
    );
    const p = payload as { pcm?: unknown };
    const b64 = relayBinaryToBase64(p.pcm);
    const wsPayload = b64 ? { ...(payload as Record<string, unknown>), pcm: b64 } : payload;
    wsPublishToRoom(`user:${toUserId}`, 'relay:screen-audio', wsPayload);
  }

  function publishRelayFrameToUser(toUserId: string, payload: unknown) {
    (io.to(`user:${toUserId}`) as unknown as { emit: (e: string, p: unknown) => void }).emit(
      'relay:screen-frame',
      payload
    );
    const p = payload as { data?: unknown };
    const b64 = relayBinaryToBase64(p.data);
    const wsPayload = b64 ? { ...(payload as Record<string, unknown>), data: b64 } : payload;
    wsPublishToRoom(`user:${toUserId}`, 'relay:screen-frame', wsPayload);
  }

  function broadcastNewMessage(message: Message) {
    const channel = db.getChannelById(message.channelId);
    if (channel?.type === 'dm') {
      const peerId = db.getDmPeerId(channel.id, message.authorId);
      io.to(`user:${message.authorId}`).emit('message:new', message);
      wsPublishToUsers([message.authorId, ...(peerId ? [peerId] : [])], 'message:new', message);
      if (peerId) {
        io.to(`user:${peerId}`).emit('message:new', message);
      }
    } else {
      io.to(`channel:${message.channelId}`).emit('message:new', message);
      wsPublishToRoom(`channel:${message.channelId}`, 'message:new', message);
      if (channel) broadcastMentions(message, channel);
    }
  }

  // Notify mentioned members (@username / @displayname / @everyone) directly,
  // on both transports. The author is never notified about their own message.
  function broadcastMentions(
    message: Message,
    channel: { id: string; serverId: string | null; name: string }
  ) {
    if (!channel.serverId) return;
    const tokens = [...message.content.matchAll(/@([\w.-]+)/g)].map((m) =>
      m[1].toLowerCase()
    );
    if (tokens.length === 0) return;
    const memberIds = db.getServerMemberIds(channel.serverId);
    const memberSet = new Set(memberIds);
    const mentioned = new Set<string>();
    for (const token of tokens) {
      if (token === 'everyone' || token === 'here') {
        for (const id of memberIds) mentioned.add(id);
        continue;
      }
      const byUsername = db.getUserByUsername(token);
      if (byUsername && memberSet.has(byUsername.id)) {
        mentioned.add(byUsername.id);
        continue;
      }
      for (const id of memberIds) {
        const member = db.getUserById(id);
        if (member && member.displayName.toLowerCase() === token) {
          mentioned.add(id);
          break;
        }
      }
    }
    mentioned.delete(message.authorId);
    if (mentioned.size === 0) return;
    const payload = {
      channelId: message.channelId,
      serverId: channel.serverId,
      channelName: channel.name,
      messageId: message.id,
      authorId: message.authorId,
      authorName: message.author.displayName,
      content: message.content.slice(0, 200)
    };
    for (const uid of mentioned) {
      io.to(`user:${uid}`).emit('message:mention', payload);
    }
    wsPublishToUsers([...mentioned], 'message:mention', payload);
  }

  function broadcastMessageUpdated(message: Message) {
    const channel = db.getChannelById(message.channelId);
    if (channel?.type === 'dm') {
      const peerId = db.getDmPeerId(channel.id, message.authorId);
      io.to(`user:${message.authorId}`).emit('message:updated', message);
      wsPublishToUsers([message.authorId, ...(peerId ? [peerId] : [])], 'message:updated', message);
      if (peerId) {
        io.to(`user:${peerId}`).emit('message:updated', message);
      }
    } else {
      io.to(`channel:${message.channelId}`).emit('message:updated', message);
      wsPublishToRoom(`channel:${message.channelId}`, 'message:updated', message);
    }
  }

  function broadcastMessageDeleted(channelId: string, messageId: string, actorId: string) {
    const payload = { messageId, channelId };
    const channel = db.getChannelById(channelId);
    if (channel?.type === 'dm') {
      const peerId = db.getDmPeerId(channel.id, actorId);
      io.to(`user:${actorId}`).emit('message:deleted', payload);
      wsPublishToUsers([actorId, ...(peerId ? [peerId] : [])], 'message:deleted', payload);
      if (peerId) {
        io.to(`user:${peerId}`).emit('message:deleted', payload);
      }
    } else {
      io.to(`channel:${channelId}`).emit('message:deleted', payload);
      wsPublishToRoom(`channel:${channelId}`, 'message:deleted', payload);
    }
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
    const wsRecipientIds = new Set<string>([user.id]);
    for (const s of servers) {
      for (const mid of db.getServerMemberIds(s.server.id)) wsRecipientIds.add(mid);
    }
    for (const f of friends) wsRecipientIds.add(f.user.id);
    wsPublishToUsers(wsRecipientIds, 'user:updated', liveUser);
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

  function broadcastMessagePinned(message: Message): void {
    const channel = db.getChannelById(message.channelId);
    if (channel?.type === 'dm') {
      const peerId = db.getDmPeerId(channel.id, message.authorId);
      const targets = [message.authorId, ...(peerId ? [peerId] : [])];
      for (const uid of targets) io.to(`user:${uid}`).emit('message:pinned', message);
      wsPublishToUsers(targets, 'message:pinned', message);
      return;
    }
    io.to(`channel:${message.channelId}`).emit('message:pinned', message);
    wsPublishToRoom(`channel:${message.channelId}`, 'message:pinned', message);
  }

  function broadcastMessageUnpinned(channelId: string, messageId: string): void {
    const payload = { channelId, messageId };
    const channel = db.getChannelById(channelId);
    if (channel?.type === 'dm') {
      // Neither endpoint is known here; notify both DM participants.
      const participants = db.getDmParticipantIds(channel.id);
      for (const uid of participants) io.to(`user:${uid}`).emit('message:unpinned', payload);
      wsPublishToUsers(participants, 'message:unpinned', payload);
      return;
    }
    io.to(`channel:${channelId}`).emit('message:unpinned', payload);
    wsPublishToRoom(`channel:${channelId}`, 'message:unpinned', payload);
  }

  function broadcastServerDeleted(serverId: string, memberIds: string[]): void {
    const payload = { serverId };
    for (const uid of memberIds) {
      io.to(`user:${uid}`).emit('server:deleted', payload);
    }
    wsPublishToUsers(memberIds, 'server:deleted', payload);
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
    wsPublishToRoom(`server:${serverId}`, 'server:updated', enriched);
  }

  function notifyFriendsUpdated(userIds: string[]): void {
    for (const uid of new Set(userIds)) {
      io.to(`user:${uid}`).emit('friend:updated');
    }
    wsPublishToUsers(userIds, 'friend:updated', null);
  }

  // ---- 1-on-1 DM calls (shared by Socket.IO + plain /ws transports) ----
  function publishCallToUser(userId: string, event: string, payload: unknown) {
    (io.to(`user:${userId}`) as unknown as { emit: (e: string, p: unknown) => void }).emit(event, payload);
    wsPublishToRoom(`user:${userId}`, event, payload);
  }

  function startCallRing(
    callerId: string,
    calleeId: string,
    channelId: string
  ): { ok: true; call: DirectCallState } | { ok: false; error: string } {
    if (!channelId || !db.canAccessChannel(channelId, callerId)) {
      return { ok: false, error: 'Cannot access DM channel' };
    }
    // Callee must be the other participant of this DM, and a friend —
    // no ringing strangers, ex-friends, or arbitrary user IDs.
    const dmPeerId = db.getDmPeerId(channelId, callerId);
    if (dmPeerId !== calleeId || !db.isAcceptedFriend(callerId, calleeId)) {
      return { ok: false, error: 'You can only call friends in DMs' };
    }
    // Do Not Disturb callees are not rung at all
    const callee = db.getUserById(calleeId);
    if (callee?.presence === 'dnd') {
      return { ok: false, error: 'That user is in Do Not Disturb' };
    }
    const callerUser = db.getUserById(callerId);
    if (!callerUser) return { ok: false, error: 'Cannot access DM channel' };
    const caller = withLivePresence(callerUser);
    const call = rooms.createDirectCall(caller, calleeId, channelId);
    publishCallToUser(calleeId, 'call:incoming', call);
    // Ring timeout: unanswered calls end cleanly after 30 seconds
    const ringTimer = setTimeout(() => {
      const pending = rooms.getDirectCall(call.callId);
      if (pending && pending.status === 'ringing') {
        rooms.endDirectCall(call.callId);
        publishCallToUser(call.caller.id, 'call:ended', { callId: call.callId, reason: 'timeout' });
        publishCallToUser(call.calleeId, 'call:ended', { callId: call.callId, reason: 'timeout' });
      }
    }, 30000);
    ringTimer.unref();
    return { ok: true, call };
  }

  function acceptCall(callId: string, byUserId: string) {
    const call = rooms.acceptDirectCall(callId, byUserId);
    if (!call) return;
    publishCallToUser(call.caller.id, 'call:accepted', call);
    publishCallToUser(call.calleeId, 'call:accepted', call);
  }

  function declineCall(callId: string) {
    const call = rooms.endDirectCall(callId);
    if (!call) return;
    publishCallToUser(call.caller.id, 'call:declined', { callId, byUserId: call.calleeId });
    publishCallToUser(call.calleeId, 'call:ended', { callId, reason: 'declined' });
  }

  function hangupCall(callId: string) {
    const call = rooms.endDirectCall(callId);
    if (!call) return;
    publishCallToUser(call.caller.id, 'call:ended', { callId, reason: 'hangup' });
    publishCallToUser(call.calleeId, 'call:ended', { callId, reason: 'hangup' });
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
      wsPublishToRoom(`server:${channel.serverId}`, 'voice:channel-state', { channelId, participants });
    } else if (channel.type === 'dm') {
      io.to(`channel:${channelId}`).to(`voice:${channelId}`).emit('voice:channel-state', {
        channelId,
        participants
      });
      const payload = { channelId, participants };
      wsPublishToRoom(`channel:${channelId}`, 'voice:channel-state', payload);
      wsPublishToRoom(`voice:${channelId}`, 'voice:channel-state', payload);
    }
  }

  function leaveCurrentVoice(userId: string, socket?: Socket): void {
    const left = rooms.leaveVoiceChannel(userId);
    if (!left) return;
    socket?.leave(`voice:${left.channelId}`);
    if (left.hadStream) {
      io.to(`voice:${left.channelId}`).emit('stream:stopped', {
        channelId: left.channelId,
        userId
      });
      wsPublishToRoom(`voice:${left.channelId}`, 'stream:stopped', {
        channelId: left.channelId,
        userId
      });
    }
    io.to(`voice:${left.channelId}`).emit('voice:user-left', {
      channelId: left.channelId,
      userId
    });
    wsPublishToRoom(`voice:${left.channelId}`, 'voice:user-left', {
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
      publishRelayFrameToUser(payload.toUserId, {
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

      broadcastNewMessage(message);

      rooms.touchUserActivity(user.id);
      ack?.({ ok: true, message });
    });

    socket.on('message:edit', (payload) => {
      const content = payload.content.trim();
      if (!content || content.length > MAX_MESSAGE_LENGTH) return;
      const updated = db.editMessage(payload.messageId, user.id, content);
      if (!updated) return;
      broadcastMessageUpdated(updated);
    });

    socket.on('message:delete', (payload) => {
      const result = db.deleteMessage(payload.messageId, user.id);
      if (!result) return;
      broadcastMessageDeleted(result.channelId, payload.messageId, user.id);
    });

    socket.on('message:react', (payload) => {
      if (!db.canAccessChannel(payload.channelId, user.id)) return;
      const updated = db.toggleReaction(payload.messageId, user.id, payload.emoji);
      if (!updated) return;
      broadcastMessageUpdated(updated);
    });

    socket.on('typing:start', (channelId) => {
      if (!db.canAccessChannel(channelId, user.id)) return;
      rooms.touchUserActivity(user.id);
      socket.to(`channel:${channelId}`).emit('typing:user', {
        channelId,
        userId: user.id,
        displayName: user.displayName
      });
      wsPublishToRoom(
        `channel:${channelId}`,
        'typing:user',
        { channelId, userId: user.id, displayName: user.displayName },
        user.id
      );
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
      wsPublishToRoom(`voice:${channelId}`, 'voice:user-joined', participant, user.id);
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
      wsPublishToRoom(`voice:${updated.channelId}`, 'voice:user-updated', updated);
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
      wsPublishToRoom(`voice:${meta.channelId}`, 'stream:started', meta);
      broadcastVoiceChannelState(meta.channelId);
    });

    socket.on('stream:update', (patch) => {
      const meta = rooms.updateStream(user.id, patch);
      if (!meta) return;
      io.to(`voice:${meta.channelId}`).emit('stream:updated', meta);
      wsPublishToRoom(`voice:${meta.channelId}`, 'stream:updated', meta);
      broadcastVoiceChannelState(meta.channelId);
    });

    socket.on('stream:stop', () => {
      const stopped = rooms.stopStream(user.id);
      if (!stopped) return;
      io.to(`voice:${stopped.channelId}`).emit('stream:stopped', {
        channelId: stopped.channelId,
        userId: user.id
      });
      wsPublishToRoom(`voice:${stopped.channelId}`, 'stream:stopped', {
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
      wsPublishToUsers([payload.streamerUserId], 'stream:watcher-joined', {
        channelId: payload.channelId,
        streamerUserId: payload.streamerUserId,
        watcherUserId: user.id
      });
      io.to(`voice:${payload.channelId}`).emit('stream:updated', meta);
      wsPublishToRoom(`voice:${payload.channelId}`, 'stream:updated', meta);
      broadcastVoiceChannelState(payload.channelId);
    });

    socket.on('stream:unwatch', (payload) => {
      const meta = rooms.removeStreamWatcher(payload.channelId, payload.streamerUserId, user.id);
      io.to(`user:${payload.streamerUserId}`).emit('stream:watcher-left', {
        channelId: payload.channelId,
        streamerUserId: payload.streamerUserId,
        watcherUserId: user.id
      });
      wsPublishToUsers([payload.streamerUserId], 'stream:watcher-left', {
        channelId: payload.channelId,
        streamerUserId: payload.streamerUserId,
        watcherUserId: user.id
      });
      if (meta) {
        io.to(`voice:${payload.channelId}`).emit('stream:updated', meta);
        wsPublishToRoom(`voice:${payload.channelId}`, 'stream:updated', meta);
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
      wsPublishToUsers([targetId], 'voice:moved', {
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
        wsPublishToRoom(`voice:${channelId}`, 'stream:stopped', {
          channelId,
          userId: payload.targetUserId
        });
      }
      io.to(`voice:${channelId}`).emit('voice:user-updated', updated);
      wsPublishToRoom(`voice:${channelId}`, 'voice:user-updated', updated);
      io.to(`user:${payload.targetUserId}`).emit('stage:role-changed', {
        channelId,
        role: updated.stageRole ?? 'audience'
      });
      wsPublishToUsers([payload.targetUserId], 'stage:role-changed', {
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
      wsPublishToUsers([payload.toUserId], 'rtc:offer', { ...payload, fromUserId: user.id });
    });

    socket.on('rtc:answer', (payload) => {
      if (!canSignalWith(payload.toUserId)) return;
      io.to(`user:${payload.toUserId}`).emit('rtc:answer', {
        ...payload,
        fromUserId: user.id
      });
      wsPublishToUsers([payload.toUserId], 'rtc:answer', { ...payload, fromUserId: user.id });
    });

    socket.on('rtc:ice-candidate', (payload) => {
      if (!canSignalWith(payload.toUserId)) return;
      io.to(`user:${payload.toUserId}`).emit('rtc:ice-candidate', {
        ...payload,
        fromUserId: user.id
      });
      wsPublishToUsers([payload.toUserId], 'rtc:ice-candidate', {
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
      wsPublishToUsers([payload.toUserId], 'relay:voice', {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-request', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.streamerUserId) !== payload.channelId) return;
      const relayPayload = { ...payload, fromUserId: user.id };
      io.to(`user:${payload.streamerUserId}`).emit('relay:screen-request', relayPayload);
      wsPublishToRoom(`user:${payload.streamerUserId}`, 'relay:screen-request', relayPayload);
    });

    socket.on('relay:screen-frame', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      publishRelayFrameToUser(payload.toUserId, {
        ...payload,
        fromUserId: user.id
      });
    });

    socket.on('relay:screen-ack', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      const relayPayload = { ...payload, fromUserId: user.id };
      io.to(`user:${payload.toUserId}`).emit('relay:screen-ack', relayPayload);
      wsPublishToRoom(`user:${payload.toUserId}`, 'relay:screen-ack', relayPayload);
    });

    socket.on('relay:screen-audio', (payload) => {
      if (rooms.getUserVoiceChannel(user.id) !== payload.channelId) return;
      if (rooms.getUserVoiceChannel(payload.toUserId) !== payload.channelId) return;
      publishRelayScreenAudioToUser(payload.toUserId, {
        ...payload,
        fromUserId: user.id
      });
    });

    // ---- 1-on-1 DM Calls ----

    socket.on('call:ring', (payload, ack) => {
      const res = startCallRing(user.id, payload.calleeId, payload.channelId);
      if (res.ok) {
        ack?.({ ok: true, call: res.call });
      } else {
        ack?.({ ok: false, error: res.error });
      }
    });

    socket.on('call:accept', (callId) => {
      acceptCall(callId, user.id);
    });

    socket.on('call:decline', (callId) => {
      declineCall(callId);
    });

    socket.on('call:hangup', (callId) => {
      hangupCall(callId);
    });

    socket.on('disconnect', () => {
      const becameOffline = rooms.removeUserSocket(user.id, socket.id);
      if (becameOffline) {
        leaveCurrentVoice(user.id, socket);
        for (const call of rooms.listCallsForUser(user.id)) {
          rooms.endDirectCall(call.callId);
          const otherId = call.caller.id === user.id ? call.calleeId : call.caller.id;
          publishCallToUser(otherId, 'call:ended', {
            callId: call.callId,
            reason: 'disconnect'
          });
        }
        broadcastUserUpdated(user);
      }
    });
  });

  // ---- Plain WebSocket endpoint (/ws) for the GPUI desktop client ----
  // Frame format: { event: string, payload?: unknown, ackId?: string }
  // Replies use event "__ack" with the same ackId. Auth via ?token= query.
  function handleWsMessage(client: WsClientConn, raw: string) {
    let frame: { event?: string; payload?: unknown; ackId?: string };
    try {
      frame = JSON.parse(raw) as typeof frame;
    } catch {
      return;
    }
    const event = frame.event ?? '';
    const payload = frame.payload;
    const ack = (res: unknown) => {
      if (frame.ackId) wsSend(client, '__ack', res, frame.ackId);
    };
    const user = client.user;

    if (event === 'channel:join') {
      const channelId = String(payload ?? '');
      if (channelId && db.canAccessChannel(channelId, user.id)) {
        wsJoinRoom(client, `channel:${channelId}`);
      }
      return;
    }
    if (event === 'channel:leave') {
      wsLeaveRoom(client, `channel:${String(payload ?? '')}`);
      return;
    }
    if (event === 'typing:start') {
      const channelId = String(payload ?? '');
      if (!channelId || !db.canAccessChannel(channelId, user.id)) return;
      rooms.touchUserActivity(user.id);
      const typingPayload = { channelId, userId: user.id, displayName: user.displayName };
      wsPublishToRoom(`channel:${channelId}`, 'typing:user', typingPayload, user.id);
      io.to(`channel:${channelId}`).emit('typing:user', typingPayload);
      return;
    }
    if (event === 'presence:update') {
      const p = (payload ?? {}) as { presence?: PublicUser['presence']; statusText?: string };
      rooms.touchUserActivity(user.id);
      const updated = db.updateUserProfile(user.id, {
        presence: p.presence,
        statusText: p.statusText
      });
      if (updated) {
        client.user = updated;
        broadcastUserUpdated(updated);
      }
      return;
    }
    if (event === 'voice:join') {
      const channelId = String(payload ?? '');
      const fail = (error: string) => ack({ ok: false, error });
      if (!channelId || !db.canAccessChannel(channelId, user.id)) {
        fail('Cannot join this voice channel');
        return;
      }
      const joinChannel = db.getChannelById(channelId);
      if (
        joinChannel?.serverId &&
        !db.hasPermission(joinChannel.serverId, user.id, PERMISSIONS.CONNECT_VOICE, channelId)
      ) {
        fail('You do not have permission to connect to this voice channel');
        return;
      }
      if (
        joinChannel?.isLocked &&
        joinChannel.serverId &&
        !db.hasPermission(joinChannel.serverId, user.id, PERMISSIONS.MANAGE_CHANNELS, channelId)
      ) {
        fail('This channel is locked');
        return;
      }
      const prevChannelId = rooms.getUserVoiceChannel(user.id);
      if (prevChannelId && prevChannelId !== channelId) {
        leaveCurrentVoice(user.id);
      }
      const freshUser = withLivePresence(db.getUserById(user.id) ?? user);
      client.user = freshUser;
      const { participant, participants } = rooms.joinVoiceChannel(
        channelId,
        freshUser,
        stageJoinOptions(channelId, user.id)
      );
      wsJoinRoom(client, `voice:${channelId}`);
      wsPublishToRoom(`voice:${channelId}`, 'voice:user-joined', participant, user.id);
      io.to(`voice:${channelId}`).emit('voice:user-joined', participant);
      broadcastVoiceChannelState(channelId);
      ack({ ok: true, participants });
      return;
    }
    if (event === 'voice:leave') {
      const current = rooms.getUserVoiceChannel(user.id);
      leaveCurrentVoice(user.id);
      if (current) wsLeaveRoom(client, `voice:${current}`);
      return;
    }
    if (event === 'call:ring') {
      const p = (payload ?? {}) as { calleeId?: string; channelId?: string };
      const res = startCallRing(user.id, String(p.calleeId ?? ''), String(p.channelId ?? ''));
      ack(res.ok ? { ok: true, call: res.call } : { ok: false, error: res.error });
      return;
    }
    if (event === 'call:accept') {
      acceptCall(String(payload ?? ''), user.id);
      return;
    }
    if (event === 'call:decline') {
      declineCall(String(payload ?? ''));
      return;
    }
    if (event === 'call:hangup') {
      hangupCall(String(payload ?? ''));
      return;
    }
    if (event === 'voice:state') {
      const p = (payload ?? {}) as { muted?: boolean; deafened?: boolean; speaking?: boolean };
      rooms.touchUserActivity(user.id);
      const updated = rooms.updateVoiceState(user.id, {
        muted: Boolean(p.muted),
        deafened: Boolean(p.deafened),
        speaking: Boolean(p.speaking)
      });
      if (!updated) return;
      io.to(`voice:${updated.channelId}`).emit('voice:user-updated', updated);
      wsPublishToRoom(`voice:${updated.channelId}`, 'voice:user-updated', updated);
      broadcastVoiceChannelState(updated.channelId);
      return;
    }
    if (event === 'rtc:offer' || event === 'rtc:answer' || event === 'rtc:ice-candidate') {
      const p = (payload ?? {}) as { toUserId?: string };
      const toUserId = p.toUserId ?? '';
      const mine = rooms.getUserVoiceChannel(user.id);
      const canSignal =
        Boolean(toUserId) &&
        ((mine !== null && mine === rooms.getUserVoiceChannel(toUserId)) ||
          db.isAcceptedFriend(user.id, toUserId));
      if (!canSignal) return;
      const relayPayload = { ...(payload as Record<string, unknown>), fromUserId: user.id };
      const emitter = io.to(`user:${toUserId}`) as unknown as {
        emit: (e: string, p: unknown) => void;
      };
      emitter.emit(event, relayPayload);
      wsPublishToUsers([toUserId], event, relayPayload);
      return;
    }
    if (event === 'relay:screen-request' || event === 'relay:screen-ack') {
      const p = (payload ?? {}) as { channelId?: string; toUserId?: string; streamerUserId?: string };
      const channelId = p.channelId ?? '';
      const targetId = event === 'relay:screen-request' ? (p.streamerUserId ?? '') : (p.toUserId ?? '');
      if (rooms.getUserVoiceChannel(user.id) !== channelId) return;
      if (rooms.getUserVoiceChannel(targetId) !== channelId) return;
      const relayPayload = { ...(payload as Record<string, unknown>), fromUserId: user.id };
      const emitter = io.to(`user:${targetId}`) as unknown as {
        emit: (e: string, pl: unknown) => void;
      };
      emitter.emit(event, relayPayload);
      wsPublishToUsers([targetId], event, relayPayload);
      return;
    }
    if (event === 'relay:screen-frame') {
      const p = (payload ?? {}) as { channelId?: string; toUserId?: string; data?: unknown };
      const channelId = p.channelId ?? '';
      const toUserId = p.toUserId ?? '';
      if (rooms.getUserVoiceChannel(user.id) !== channelId) return;
      if (rooms.getUserVoiceChannel(toUserId) !== channelId) return;
      const relayPayload = { ...(payload as Record<string, unknown>), fromUserId: user.id };
      const buf =
        typeof p.data === 'string' ? Buffer.from(p.data, 'base64') : null;
      const emitter = io.to(`user:${toUserId}`) as unknown as {
        emit: (e: string, pl: unknown) => void;
      };
      emitter.emit('relay:screen-frame', buf ? { ...relayPayload, data: buf } : relayPayload);
      wsPublishToUsers([toUserId], 'relay:screen-frame', relayPayload);
      return;
    }
    if (event === 'relay:screen-audio') {
      const p = (payload ?? {}) as {
        channelId?: string;
        toUserId?: string;
        pcm?: unknown;
      };
      const channelId = p.channelId ?? '';
      const toUserId = p.toUserId ?? '';
      if (rooms.getUserVoiceChannel(user.id) !== channelId) return;
      if (rooms.getUserVoiceChannel(toUserId) !== channelId) return;
      const relayPayload = { ...(payload as Record<string, unknown>), fromUserId: user.id };
      const buf =
        typeof p.pcm === 'string'
          ? Buffer.from(p.pcm, 'base64')
          : Array.isArray(p.pcm)
            ? Buffer.from(
                (p.pcm as unknown[]).map((n) => (typeof n === 'number' ? n & 0xff : 0))
              )
            : null;
      const emitter = io.to(`user:${toUserId}`) as unknown as {
        emit: (e: string, p: unknown) => void;
      };
      emitter.emit(
        'relay:screen-audio',
        buf ? { ...relayPayload, pcm: buf } : relayPayload
      );
      wsPublishToUsers(
        [toUserId],
        'relay:screen-audio',
        buf ? { ...relayPayload, pcm: buf.toString('base64') } : relayPayload
      );
      return;
    }
    if (event === 'relay:voice') {
      const p = (payload ?? {}) as { channelId?: string; toUserId?: string };
      const channelId = p.channelId ?? '';
      const toUserId = p.toUserId ?? '';
      if (rooms.getUserVoiceChannel(user.id) !== channelId) return;
      if (rooms.getUserVoiceChannel(toUserId) !== channelId) return;
      const relayPayload = { ...(payload as Record<string, unknown>), fromUserId: user.id };
      const emitter = io.to(`user:${toUserId}`) as unknown as {
        emit: (e: string, p: unknown) => void;
      };
      // GPUI sends opus bytes as a JSON number array; convert to a real
      // Buffer so Socket.IO delivers binary the web AudioDecoder accepts.
      const rawPcm = (payload as { pcm?: unknown }).pcm;
      const byteArray = Array.isArray(rawPcm)
        ? rawPcm
        : Array.isArray((rawPcm as { data?: unknown })?.data)
          ? ((rawPcm as { data: unknown[] }).data as unknown[])
          : null;
      const ioPayload = byteArray
        ? {
            ...relayPayload,
            pcm: Buffer.from(
              byteArray
                .map((n) => (typeof n === 'number' ? n : 0))
                .map((n) => n & 0xff)
            )
          }
        : relayPayload;
      emitter.emit('relay:voice', ioPayload);
      wsPublishToUsers([toUserId], 'relay:voice', relayPayload);
      return;
    }
    if (event === 'stream:start') {
      const currentChannelId = rooms.getUserVoiceChannel(user.id);
      if (currentChannelId && rooms.getStageRole(currentChannelId, user.id) === 'audience') return;
      if (currentChannelId) {
        const streamChannel = db.getChannelById(currentChannelId);
        if (
          streamChannel?.serverId &&
          !db.hasPermission(streamChannel.serverId, user.id, PERMISSIONS.STREAM, currentChannelId)
        ) {
          return;
        }
      }
      const config = (payload ?? {}) as StreamQualityConfig & {
        actualWidth?: number;
        actualHeight?: number;
      };
      const meta = rooms.startStream(user.id, config);
      if (!meta) return;
      io.to(`voice:${meta.channelId}`).emit('stream:started', meta);
      wsPublishToRoom(`voice:${meta.channelId}`, 'stream:started', meta);
      broadcastVoiceChannelState(meta.channelId);
      return;
    }
    if (event === 'stream:update') {
      const patch = (payload ?? {}) as Partial<StreamQualityConfig> & {
        actualWidth?: number;
        actualHeight?: number;
      };
      const meta = rooms.updateStream(user.id, patch);
      if (!meta) return;
      io.to(`voice:${meta.channelId}`).emit('stream:updated', meta);
      wsPublishToRoom(`voice:${meta.channelId}`, 'stream:updated', meta);
      broadcastVoiceChannelState(meta.channelId);
      return;
    }
    if (event === 'stream:stop') {
      const stopped = rooms.stopStream(user.id);
      if (!stopped) return;
      io.to(`voice:${stopped.channelId}`).emit('stream:stopped', {
        channelId: stopped.channelId,
        userId: user.id
      });
      wsPublishToRoom(`voice:${stopped.channelId}`, 'stream:stopped', {
        channelId: stopped.channelId,
        userId: user.id
      });
      broadcastVoiceChannelState(stopped.channelId);
      return;
    }
    if (event === 'stream:watch') {
      const p = (payload ?? {}) as { channelId?: string; streamerUserId?: string };
      const channelId = p.channelId ?? '';
      const streamerUserId = p.streamerUserId ?? '';
      if (rooms.getUserVoiceChannel(user.id) !== channelId) return;
      const meta = rooms.addStreamWatcher(channelId, streamerUserId, user.id);
      if (!meta) return;
      io.to(`user:${streamerUserId}`).emit('stream:watcher-joined', {
        channelId,
        streamerUserId,
        watcherUserId: user.id
      });
      wsPublishToUsers([streamerUserId], 'stream:watcher-joined', {
        channelId,
        streamerUserId,
        watcherUserId: user.id
      });
      io.to(`voice:${channelId}`).emit('stream:updated', meta);
      wsPublishToRoom(`voice:${channelId}`, 'stream:updated', meta);
      broadcastVoiceChannelState(channelId);
      return;
    }
    if (event === 'stream:unwatch') {
      const p = (payload ?? {}) as { channelId?: string; streamerUserId?: string };
      const channelId = p.channelId ?? '';
      const streamerUserId = p.streamerUserId ?? '';
      const meta = rooms.removeStreamWatcher(channelId, streamerUserId, user.id);
      io.to(`user:${streamerUserId}`).emit('stream:watcher-left', {
        channelId,
        streamerUserId,
        watcherUserId: user.id
      });
      wsPublishToUsers([streamerUserId], 'stream:watcher-left', {
        channelId,
        streamerUserId,
        watcherUserId: user.id
      });
      if (meta) {
        io.to(`voice:${channelId}`).emit('stream:updated', meta);
        wsPublishToRoom(`voice:${channelId}`, 'stream:updated', meta);
        broadcastVoiceChannelState(channelId);
      }
      return;
    }
    if (event === 'voice:move') {
      const p = (payload ?? {}) as { targetUserId?: string; toChannelId?: string };
      const fail = (error: string) => ack({ ok: false, error });
      const targetId = p.targetUserId ?? '';
      const toChannelId = p.toChannelId ?? '';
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
      io.to(`user:${targetId}`).emit('voice:moved', {
        channelId: toChannelId,
        movedBy: user.displayName
      });
      wsPublishToUsers([targetId], 'voice:moved', {
        channelId: toChannelId,
        movedBy: user.displayName
      });
      ack({ ok: true });
      return;
    }
    if (event === 'stage:promote') {
      const p = (payload ?? {}) as { targetUserId?: string; speaker?: boolean };
      const targetUserId = p.targetUserId ?? '';
      const channelId = rooms.getUserVoiceChannel(user.id);
      if (!channelId) return;
      const channel = db.getChannelById(channelId);
      if (!channel?.isStage || !channel.serverId) return;
      const server = db.getServerById(channel.serverId);
      if (server?.ownerId !== user.id) return;
      const target = rooms
        .listVoiceParticipants(channelId)
        .find((part) => part.userId === targetUserId);
      if (!target) return;
      const wasStreaming = target.streaming;
      const updated = rooms.setStageSpeaker(channelId, targetUserId, Boolean(p.speaker));
      if (!updated) return;
      if (!p.speaker && wasStreaming) {
        io.to(`voice:${channelId}`).emit('stream:stopped', {
          channelId,
          userId: targetUserId
        });
        wsPublishToRoom(`voice:${channelId}`, 'stream:stopped', {
          channelId,
          userId: targetUserId
        });
      }
      io.to(`voice:${channelId}`).emit('voice:user-updated', updated);
      wsPublishToRoom(`voice:${channelId}`, 'voice:user-updated', updated);
      io.to(`user:${targetUserId}`).emit('stage:role-changed', {
        channelId,
        role: updated.stageRole ?? 'audience'
      });
      wsPublishToUsers([targetUserId], 'stage:role-changed', {
        channelId,
        role: updated.stageRole ?? 'audience'
      });
      broadcastVoiceChannelState(channelId);
      return;
    }
    if (event === 'message:send') {
      const p = (payload ?? {}) as {
        channelId?: string;
        content?: string;
        attachments?: Attachment[];
        replyToId?: string | null;
      };
      const channelId = p.channelId ?? '';
      const fail = (error: string) => ack({ ok: false, error });
      if (!channelId || !db.canAccessChannel(channelId, user.id)) {
        fail('Access denied');
        return;
      }
      const sendChannel = db.getChannelById(channelId);
      if (sendChannel?.type === 'dm') {
        const peerId = db.getDmPeerId(channelId, user.id);
        if (!peerId || !db.isAcceptedFriend(user.id, peerId)) {
          fail('You can only message friends in DMs');
          return;
        }
      }
      const trimmed = (p.content ?? '').trim();
      const attachments = p.attachments ?? [];
      if (!trimmed && attachments.length === 0) {
        fail('Message cannot be empty');
        return;
      }
      if (trimmed.length > MAX_MESSAGE_LENGTH) {
        fail(`Message exceeds ${MAX_MESSAGE_LENGTH} characters`);
        return;
      }
      if (
        sendChannel?.isLocked &&
        sendChannel.serverId &&
        !db.hasPermission(sendChannel.serverId, user.id, PERMISSIONS.MANAGE_CHANNELS, channelId)
      ) {
        fail('This channel is locked — only managers can send messages here');
        return;
      }
      if (
        sendChannel?.serverId &&
        !db.hasPermission(sendChannel.serverId, user.id, PERMISSIONS.SEND_MESSAGES, channelId)
      ) {
        fail('You do not have permission to send messages here');
        return;
      }
      if (sendChannel && sendChannel.type === 'text' && sendChannel.slowmodeSeconds > 0) {
        const isOwner = sendChannel.serverId
          ? db.getServerById(sendChannel.serverId)?.ownerId === user.id
          : false;
        if (!isOwner) {
          const waitSeconds = rooms.consumeSlowmodeSlot(
            user.id,
            channelId,
            sendChannel.slowmodeSeconds
          );
          if (waitSeconds > 0) {
            fail(`Slowmode is on — wait ${waitSeconds}s before sending again`);
            return;
          }
        }
      }
      const message = db.createMessage({
        channelId,
        authorId: user.id,
        content: trimmed,
        attachments,
        replyToId: p.replyToId ?? null
      });
      broadcastNewMessage(message);
      rooms.touchUserActivity(user.id);
      ack({ ok: true, message });
      return;
    }
    if (event === 'message:edit') {
      const p = (payload ?? {}) as { messageId?: string; content?: string };
      const content = (p.content ?? '').trim();
      if (!p.messageId || !content || content.length > MAX_MESSAGE_LENGTH) return;
      const updated = db.editMessage(p.messageId, user.id, content);
      if (updated) broadcastMessageUpdated(updated);
      return;
    }
    if (event === 'message:delete') {
      const p = (payload ?? {}) as { messageId?: string };
      if (!p.messageId) return;
      const result = db.deleteMessage(p.messageId, user.id);
      if (result) broadcastMessageDeleted(result.channelId, p.messageId, user.id);
      return;
    }
    if (event === 'message:react') {
      const p = (payload ?? {}) as { channelId?: string; messageId?: string; emoji?: string };
      if (!p.channelId || !p.messageId || !p.emoji) return;
      if (!db.canAccessChannel(p.channelId, user.id)) return;
      const updated = db.toggleReaction(p.messageId, user.id, p.emoji);
      if (updated) broadcastMessageUpdated(updated);
      return;
    }
  }

  const wss = new WebSocketServer({ noServer: true });
  let wsCounter = 0;
  httpServer.on('upgrade', (req, socket, head) => {
    let pathname = '';
    let token = '';
    try {
      const url = new URL(req.url ?? '', 'http://localhost');
      pathname = url.pathname;
      token = url.searchParams.get('token') ?? '';
    } catch {
      socket.destroy();
      return;
    }
    if (pathname !== '/ws') {
      return; // leave other upgrades (Socket.IO Engine.IO) untouched
    }
    const user = token ? db.getUserBySessionToken(token) : null;
    if (!user) {
      socket.write('HTTP/1.1 401 Unauthorized\r\n\r\n');
      socket.destroy();
      return;
    }
    wss.handleUpgrade(req, socket, head, (ws) => {
      const client: WsClientConn = {
        ws,
        user,
        socketId: `${user.id}-ws-${++wsCounter}`,
        rooms: new Set()
      };
      wsClients.add(client);
      wsJoinRoom(client, `user:${user.id}`);
      for (const s of db.listUserServers(user.id)) {
        wsJoinRoom(client, `server:${s.server.id}`);
      }
      const becameOnline = rooms.addUserSocket(user.id, client.socketId);
      if (becameOnline) {
        broadcastUserUpdated(user);
      }
      ws.on('message', (data) => handleWsMessage(client, data.toString()));
      ws.on('close', () => {
        wsClients.delete(client);
        for (const room of client.rooms) wsRooms.get(room)?.delete(client);
        client.rooms.clear();
        if (rooms.getUserVoiceChannel(user.id)) {
          try {
            leaveCurrentVoice(user.id);
          } catch {
            // Database may already be closing during shutdown
          }
        }
        try {
          const becameOffline = rooms.removeUserSocket(user.id, client.socketId);
          if (becameOffline) {
            const fresh = db.getUserById(user.id);
            if (fresh) broadcastUserUpdated(fresh);
          }
        } catch {
          // Database may already be closing during shutdown
        }
      });
      ws.on('error', () => undefined);
    });
  });

  return {
    broadcastUserUpdated,
    broadcastServerUpdated,
    notifyFriendsUpdated,
    broadcastMessagePinned,
    broadcastMessageUnpinned,
    broadcastServerDeleted
  };
}
