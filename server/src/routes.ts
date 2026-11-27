import express, { type Router } from 'express';
import multer from 'multer';
import path from 'node:path';
import fs from 'node:fs';
import { randomUUID } from 'node:crypto';
import { z } from 'zod';
import { MAX_UPLOAD_BYTES, type Attachment, type PublicUser } from '@unicorn/shared';
import type { UnicornDatabase } from './db.js';
import type { LiveRoomManager } from './rooms.js';
import {
  createAuthMiddleware,
  createSessionToken,
  hashPassword,
  verifyPassword,
  type AuthenticatedRequest
} from './auth.js';
import { getServerNetworkInfo } from './network.js';

function withLivePresence(user: PublicUser, rooms: LiveRoomManager): PublicUser {
  const isOnline = rooms.isUserOnline(user.id);
  if (!isOnline) {
    return { ...user, presence: 'offline' };
  }
  return {
    ...user,
    presence: user.presence === 'offline' ? 'online' : user.presence
  };
}

export function createApiRouter(options: {
  db: UnicornDatabase;
  rooms: LiveRoomManager;
  uploadDir: string;
  publicUrlFile?: string;
  getPort: () => number;
  onUserUpdated: (user: PublicUser) => void;
  onFriendUpdated: (userIds: string[]) => void;
  onServerUpdated: (serverId: string) => void;
}): Router {
  const { db, rooms, uploadDir, publicUrlFile, getPort, onUserUpdated, onFriendUpdated, onServerUpdated } = options;
  fs.mkdirSync(uploadDir, { recursive: true });

  const router = express.Router();
  const requireAuth = createAuthMiddleware(db);

  const storage = multer.diskStorage({
    destination: (_req, _file, cb) => cb(null, uploadDir),
    filename: (_req, file, cb) => {
      const safeName = file.originalname.replace(/[^a-zA-Z0-9._-]/g, '_').slice(0, 80);
      cb(null, `${randomUUID()}-${safeName}`);
    }
  });

  const upload = multer({
    storage,
    limits: { fileSize: MAX_UPLOAD_BYTES }
  });

  router.get('/health', (_req, res) => {
    res.json({ ok: true, name: 'Unicorn Local Host', timestamp: Date.now() });
  });

  router.get('/server-info', (_req, res) => {
    res.json(getServerNetworkInfo(getPort(), publicUrlFile));
  });

  router.get('/auth/policy', (_req, res) => {
    res.json(db.getRegistrationPolicy());
  });

  // ---- Auth ----

  const registerSchema = z.object({
    username: z
      .string()
      .min(2)
      .max(24)
      .regex(/^[a-zA-Z0-9_.-]+$/, 'Username may only contain letters, numbers, _, ., -'),
    displayName: z.string().min(1).max(36).optional(),
    password: z.string().min(4).max(128),
    passcode: z.string().max(64).optional()
  });

  router.post('/auth/register', (req, res) => {
    const parsed = registerSchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: parsed.error.issues[0]?.message ?? 'Invalid input' });
      return;
    }

    const policy = db.getRegistrationPolicy();
    if (policy.requiresPasscode && !db.verifyJoinPasscode(parsed.data.passcode ?? '')) {
      res.status(403).json({ error: 'Valid host invite passcode is required to create an account' });
      return;
    }

    const existing = db.getUserByUsername(parsed.data.username);
    if (existing) {
      res.status(409).json({ error: 'Username is already taken' });
      return;
    }

    const user = db.createUser({
      username: parsed.data.username,
      displayName: parsed.data.displayName ?? parsed.data.username,
      passwordHash: hashPassword(parsed.data.password)
    });

    const token = createSessionToken();
    db.createSession(token, user.id);

    const servers = db.listUserServers(user.id);
    for (const s of servers) {
      onServerUpdated(s.server.id);
    }

    res.status(201).json({ token, user });
  });

  const loginSchema = z.object({
    username: z.string().min(1),
    password: z.string().min(1)
  });

  router.post('/auth/login', (req, res) => {
    const parsed = loginSchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Username and password are required' });
      return;
    }

    const record = db.getUserCredentialsByUsername(parsed.data.username);
    if (!record || !verifyPassword(parsed.data.password, record.passwordHash)) {
      res.status(401).json({ error: 'Invalid username or password' });
      return;
    }

    const token = createSessionToken();
    db.createSession(token, record.user.id);
    res.json({ token, user: record.user });
  });

  router.post('/auth/logout', requireAuth, (req: AuthenticatedRequest, res) => {
    if (req.authToken) {
      db.deleteSession(req.authToken);
    }
    res.json({ ok: true });
  });

  router.get('/auth/me', requireAuth, (req: AuthenticatedRequest, res) => {
    res.json({ user: withLivePresence(req.authUser!, rooms) });
  });

  router.get('/host-security', requireAuth, (req: AuthenticatedRequest, res) => {
    res.json(db.getHostSecuritySettings(req.authUser!.id));
  });

  router.patch('/host-security', requireAuth, (req: AuthenticatedRequest, res) => {
    const schema = z.object({
      requirePasscode: z.boolean().optional(),
      regeneratePasscode: z.boolean().optional(),
      customPasscode: z.string().min(4).max(32).optional()
    });
    const parsed = schema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid host security settings' });
      return;
    }
    const updated = db.updateHostSecuritySettings(req.authUser!.id, parsed.data);
    if (!updated) {
      res.status(403).json({ error: 'Only the primary host can update registration settings' });
      return;
    }
    res.json(updated);
  });

  const updateProfileSchema = z.object({
    displayName: z.string().min(1).max(36).optional(),
    statusText: z.string().max(120).optional(),
    presence: z.enum(['online', 'idle', 'dnd']).optional()
  });

  router.patch('/users/me', requireAuth, (req: AuthenticatedRequest, res) => {
    const parsed = updateProfileSchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid profile fields' });
      return;
    }
    const updated = db.updateUserProfile(req.authUser!.id, parsed.data);
    if (!updated) {
      res.status(404).json({ error: 'User not found' });
      return;
    }
    const live = withLivePresence(updated, rooms);
    onUserUpdated(live);
    res.json({ user: live });
  });

  // ---- Friends & DMs ----

  router.get('/friends', requireAuth, (req: AuthenticatedRequest, res) => {
    const friends = db.listFriends(req.authUser!.id).map((f) => ({
      ...f,
      user: withLivePresence(f.user, rooms)
    }));
    res.json({ friends });
  });

  router.post('/friends/request', requireAuth, (req: AuthenticatedRequest, res) => {
    const username = typeof req.body?.username === 'string' ? req.body.username : '';
    if (!username.trim()) {
      res.status(400).json({ error: 'Username is required' });
      return;
    }
    const target = db.getUserByUsername(username);
    const result = db.sendFriendRequest(req.authUser!.id, username);
    if (!result.ok) {
      res.status(400).json({ error: result.error });
      return;
    }
    if (target) {
      onFriendUpdated([req.authUser!.id, target.id]);
    }
    res.json({ ok: true });
  });

  router.post('/friends/:id/respond', requireAuth, (req: AuthenticatedRequest, res) => {
    const accept = Boolean(req.body?.accept);
    const friendshipId = String(req.params.id);
    const ok = db.respondFriendRequest(friendshipId, req.authUser!.id, accept);
    if (!ok) {
      res.status(404).json({ error: 'Friend request not found' });
      return;
    }
    const friends = db.listFriends(req.authUser!.id);
    onFriendUpdated([req.authUser!.id, ...friends.map((f) => f.user.id)]);
    res.json({ ok: true });
  });

  router.get('/dm', requireAuth, (req: AuthenticatedRequest, res) => {
    const threads = db.listDmThreads(req.authUser!.id).map((t) => ({
      ...t,
      peer: withLivePresence(t.peer, rooms)
    }));
    res.json({ threads });
  });

  router.post('/dm/open', requireAuth, (req: AuthenticatedRequest, res) => {
    const peerId = typeof req.body?.peerId === 'string' ? req.body.peerId : '';
    const peer = db.getUserById(peerId);
    if (!peer || peer.id === req.authUser!.id) {
      res.status(400).json({ error: 'Valid peerId is required' });
      return;
    }
    const channel = db.getOrCreateDmChannel(req.authUser!.id, peer.id);
    onFriendUpdated([req.authUser!.id, peer.id]);
    res.json({ channel, peer: withLivePresence(peer, rooms) });
  });

  // ---- Servers & Channels ----

  router.get('/servers', requireAuth, (req: AuthenticatedRequest, res) => {
    const servers = db.listUserServers(req.authUser!.id).map((detail) => ({
      ...detail,
      members: detail.members.map((m) => withLivePresence(m, rooms))
    }));
    const voiceStates: Record<string, ReturnType<LiveRoomManager['listVoiceParticipants']>> = {};
    for (const s of servers) {
      for (const c of s.channels) {
        if (c.type === 'voice') {
          voiceStates[c.id] = rooms.listVoiceParticipants(c.id);
        }
      }
    }
    res.json({ servers, voiceStates });
  });

  router.post('/servers', requireAuth, (req: AuthenticatedRequest, res) => {
    const name = typeof req.body?.name === 'string' ? req.body.name.trim() : '';
    if (name.length < 2 || name.length > 48) {
      res.status(400).json({ error: 'Server name must be 2–48 characters' });
      return;
    }
    const server = db.createServer({ name, ownerId: req.authUser!.id });
    const detail = db.getServerDetail(server.id)!;
    res.status(201).json({
      detail: {
        ...detail,
        members: detail.members.map((m) => withLivePresence(m, rooms))
      }
    });
  });

  router.post('/servers/join', requireAuth, (req: AuthenticatedRequest, res) => {
    const inviteCode = typeof req.body?.inviteCode === 'string' ? req.body.inviteCode.trim() : '';
    if (!inviteCode) {
      res.status(400).json({ error: 'Invite code is required' });
      return;
    }
    const detail = db.joinServerByInvite(inviteCode, req.authUser!.id);
    if (!detail) {
      res.status(404).json({ error: 'Invite code not found' });
      return;
    }
    onServerUpdated(detail.server.id);
    res.json({
      detail: {
        ...detail,
        members: detail.members.map((m) => withLivePresence(m, rooms))
      }
    });
  });

  router.post('/servers/:serverId/invite/regenerate', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const updated = db.regenerateInviteCode(serverId, req.authUser!.id);
    if (!updated) {
      res.status(403).json({ error: 'Only server owner can regenerate invite' });
      return;
    }
    onServerUpdated(updated.id);
    res.json({ server: updated });
  });

  router.post('/servers/:serverId/channels', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    if (!db.isServerMember(serverId, req.authUser!.id)) {
      res.status(403).json({ error: 'Not a server member' });
      return;
    }
    const schema = z.object({
      name: z.string().min(1).max(40),
      topic: z.string().max(160).optional(),
      type: z.enum(['text', 'voice'])
    });
    const parsed = schema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid channel parameters' });
      return;
    }
    const channel = db.createChannel({
      serverId,
      name: parsed.data.name,
      topic: parsed.data.topic,
      type: parsed.data.type
    });
    onServerUpdated(serverId);
    res.status(201).json({ channel });
  });

  router.delete('/channels/:channelId', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const result = db.deleteChannel(channelId, req.authUser!.id);
    if (!result) {
      res.status(403).json({ error: 'Only server owner can delete channels' });
      return;
    }
    onServerUpdated(result.serverId);
    res.json({ ok: true });
  });

  // ---- Messages & Attachments ----

  router.get('/channels/:channelId/messages', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    if (!db.canAccessChannel(channelId, req.authUser!.id)) {
      res.status(403).json({ error: 'Access denied' });
      return;
    }
    const before = req.query.before ? Number(req.query.before) : undefined;
    const limit = req.query.limit ? Number(req.query.limit) : 80;
    const messages = db.listMessages(channelId, limit, Number.isFinite(before) ? before : undefined);
    res.json({ messages });
  });

  router.post('/upload', requireAuth, upload.single('file'), (req: AuthenticatedRequest, res) => {
    if (!req.file) {
      res.status(400).json({ error: 'No file provided' });
      return;
    }
    const attachment: Attachment = {
      id: randomUUID(),
      filename: req.file.originalname,
      mimeType: req.file.mimetype || 'application/octet-stream',
      size: req.file.size,
      url: `/uploads/${path.basename(req.file.path)}`
    };
    res.status(201).json({ attachment });
  });

  return router;
}
