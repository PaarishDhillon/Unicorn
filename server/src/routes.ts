import express, { type Router } from 'express';
import multer from 'multer';
import path from 'node:path';
import fs from 'node:fs';
import { randomBytes, randomUUID } from 'node:crypto';
import { z } from 'zod';
import {
  ALL_PERMISSIONS,
  MAX_UPLOAD_BYTES,
  PERMISSIONS,
  type Attachment,
  type Message,
  type PublicUser
} from '@unicorn/shared';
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
import {
  GOOGLE_AUTH_URL,
  consumeGoogleState,
  createGoogleState,
  deriveGoogleUsername,
  exchangeCodeForProfile,
  getGoogleClientConfig,
  getGoogleRedirectUri
} from './googleAuth.js';

function withLivePresence(user: PublicUser, rooms: LiveRoomManager): PublicUser {
  const isOnline = rooms.isUserOnline(user.id);
  // Invisible users appear offline to everyone (including in friend lists)
  if (!isOnline || user.presence === 'invisible') {
    return { ...user, presence: 'offline' };
  }
  return {
    ...user,
    // Auto-idle: connected users with an 'online' setting who have been
    // inactive for 5+ minutes display as idle (stored setting untouched)
    presence:
      user.presence === 'online' && rooms.isUserIdle(user.id)
        ? 'idle'
        : user.presence === 'offline'
          ? 'online'
          : user.presence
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
  onMessagePinned: (message: Message) => void;
  onMessageUnpinned: (channelId: string, messageId: string) => void;
  onServerDeleted: (serverId: string, memberIds: string[]) => void;
}): Router {
  const { db, rooms, uploadDir, publicUrlFile, getPort, onUserUpdated, onFriendUpdated, onServerUpdated, onMessagePinned, onMessageUnpinned, onServerDeleted } = options;
  fs.mkdirSync(uploadDir, { recursive: true });

  const router = express.Router();
  const requireAuth = createAuthMiddleware(db);

  // Basic per-IP auth rate limiting (30 attempts/min) — public-hosting hygiene.
  // Behind Cloudflare, req.ip is the edge IP, so cf-connecting-ip wins when present.
  const authHitsByIp = new Map<string, number[]>();
  function authRateLimited(req: { get(name: string): string | undefined; ip?: string }): boolean {
    const rawIp = req.get('cf-connecting-ip')?.split(',')[0]?.trim() || req.ip || 'unknown';
    const now = Date.now();
    const hits = (authHitsByIp.get(rawIp) ?? []).filter((t) => now - t < 60_000);
    hits.push(now);
    authHitsByIp.set(rawIp, hits);
    if (authHitsByIp.size > 5000) authHitsByIp.clear();
    return hits.length > 30;
  }

  function requestOrigin(req: { protocol: string; get(name: string): string | undefined }): string {
    const forwarded = req.get('x-forwarded-proto')?.split(',')[0]?.trim();
    const proto = forwarded || req.protocol || 'https';
    return `${proto}://${req.get('host') ?? 'localhost'}`;
  }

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
    password: z.string().min(4).max(128)
  });

  router.post('/auth/register', (req, res) => {
    if (authRateLimited(req)) {
      res.status(429).json({ error: 'Too many attempts — wait a minute and try again' });
      return;
    }
    const parsed = registerSchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: parsed.error.issues[0]?.message ?? 'Invalid input' });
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
    if (authRateLimited(req)) {
      res.status(429).json({ error: 'Too many attempts — wait a minute and try again' });
      return;
    }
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

  // ---- Google Sign-In (OAuth2) ----
  router.get('/auth/google', (req, res) => {
    if (authRateLimited(req)) {
      res.status(429).json({ error: 'Too many attempts — wait a minute and try again' });
      return;
    }
    const config = getGoogleClientConfig();
    if (!config) {
      res.status(503).json({ error: 'Google sign-in is not configured on this server' });
      return;
    }
    const params = new URLSearchParams({
      client_id: config.clientId,
      redirect_uri: getGoogleRedirectUri(req),
      response_type: 'code',
      scope: 'openid email profile',
      state: createGoogleState(),
      prompt: 'select_account'
    });
    res.redirect(`${GOOGLE_AUTH_URL}?${params.toString()}`);
  });

  router.get('/auth/google/callback', async (req, res) => {
    const origin = requestOrigin(req);
    const fail = (msg: string) => {
      res.redirect(`${origin}/?auth_error=${encodeURIComponent(msg)}`);
    };
    const code = typeof req.query.code === 'string' ? req.query.code : '';
    const state = typeof req.query.state === 'string' ? req.query.state : '';
    if (typeof req.query.error === 'string' && req.query.error) {
      fail('Google sign-in was cancelled');
      return;
    }
    if (!code || !consumeGoogleState(state)) {
      fail('Google sign-in session expired — please try again');
      return;
    }
    const config = getGoogleClientConfig();
    if (!config) {
      fail('Google sign-in is not configured on this server');
      return;
    }
    try {
      const profile = await exchangeCodeForProfile(config, getGoogleRedirectUri(req), code);
      if (
        profile.email &&
        (profile.email_verified === false || profile.email_verified === 'false')
      ) {
        fail('Your Google email is not verified');
        return;
      }
      const email = profile.email?.trim().toLowerCase() || null;

      let user = db.getUserByGoogleSub(profile.sub);
      let created = false;
      if (!user && email) {
        // Link a pre-existing local account with the same verified email
        user = db.getUserByEmail(email);
        if (user) db.linkGoogleAccount(user.id, profile.sub, email);
      }
      if (!user) {
        const username = deriveGoogleUsername(profile, (u) => Boolean(db.getUserByUsername(u)));
        user = db.createUser({
          username,
          displayName: profile.name?.trim().slice(0, 36) || username,
          // Random unusable password: Google accounts sign in via OAuth only
          passwordHash: hashPassword(randomBytes(32).toString('hex')),
          email,
          googleSub: profile.sub,
          avatarUrl: profile.picture?.trim() || null
        });
        created = true;
      }

      const token = createSessionToken();
      db.createSession(token, user.id);
      if (created) {
        for (const s of db.listUserServers(user.id)) {
          onServerUpdated(s.server.id);
        }
      }
      res.redirect(`${origin}/?auth_token=${encodeURIComponent(token)}`);
    } catch {
      fail('Google sign-in failed — please try again');
    }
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
    presence: z.enum(['online', 'idle', 'dnd', 'invisible']).optional(),
    bannerUrl: z.string().max(2048).nullable().optional(),
    avatarColor: z
      .string()
      .regex(/^#[0-9a-fA-F]{6}$/)
      .optional(),
    avatarUrl: z.string().max(2048).nullable().optional()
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

  router.post('/friends/remove', requireAuth, (req: AuthenticatedRequest, res) => {
    const peerId = typeof req.body?.peerId === 'string' ? req.body.peerId : '';
    const peer = db.getUserById(peerId);
    if (!peer || peer.id === req.authUser!.id) {
      res.status(400).json({ error: 'Valid peerId is required' });
      return;
    }
    db.removeFriend(req.authUser!.id, peer.id);
    onFriendUpdated([req.authUser!.id, peer.id]);
    res.json({ ok: true });
  });

  router.post('/friends/block', requireAuth, (req: AuthenticatedRequest, res) => {
    const peerId = typeof req.body?.peerId === 'string' ? req.body.peerId : '';
    const peer = db.getUserById(peerId);
    if (!peer || peer.id === req.authUser!.id) {
      res.status(400).json({ error: 'Valid peerId is required' });
      return;
    }
    db.blockUser(req.authUser!.id, peer.id);
    onFriendUpdated([req.authUser!.id, peer.id]);
    res.json({ ok: true });
  });

  router.post('/friends/unblock', requireAuth, (req: AuthenticatedRequest, res) => {
    const peerId = typeof req.body?.peerId === 'string' ? req.body.peerId : '';
    const peer = db.getUserById(peerId);
    if (!peer || peer.id === req.authUser!.id) {
      res.status(400).json({ error: 'Valid peerId is required' });
      return;
    }
    db.unblockUser(req.authUser!.id, peer.id);
    onFriendUpdated([req.authUser!.id, peer.id]);
    res.json({ ok: true });
  });

  router.get('/friends/blocked', requireAuth, (req: AuthenticatedRequest, res) => {
    const users = db.listBlockedUsers(req.authUser!.id).map((u) => withLivePresence(u, rooms));
    res.json({ users });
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
    // Friends-only DMs: holding an account (or the invite passcode) is not
    // enough to message or call someone — you must be accepted friends.
    if (db.isBlockedBetween(req.authUser!.id, peer.id)) {
      res.status(403).json({ error: 'You cannot message this user' });
      return;
    }
    if (!db.isAcceptedFriend(req.authUser!.id, peer.id)) {
      res.status(403).json({ error: 'You can only open a DM with a friend. Send a friend request first.' });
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
    const iconColor =
      typeof req.body?.iconColor === 'string' && /^#[0-9a-fA-F]{6}$/.test(req.body.iconColor)
        ? req.body.iconColor
        : undefined;
    const server = db.createServer({ name, ownerId: req.authUser!.id, iconColor });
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

  router.post('/servers/:serverId/members', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const targetUserId = typeof req.body?.userId === 'string' ? req.body.userId : '';
    if (!targetUserId) {
      res.status(400).json({ error: 'Valid userId is required' });
      return;
    }
    const result = db.addFriendToServer(serverId, req.authUser!.id, targetUserId);
    if (!result.ok) {
      res.status(403).json({ error: result.error ?? 'Could not add user to server' });
      return;
    }
    onServerUpdated(serverId);
    res.json({ ok: true });
  });

  const serverPatchSchema = z.object({
    name: z.string().trim().min(1).max(36).optional(),
    iconColor: z
      .string()
      .regex(/^#[0-9a-fA-F]{6}$/)
      .optional()
  });

  router.patch('/servers/:serverId', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const parsed = serverPatchSchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid server settings' });
      return;
    }
    if (!db.getServerById(serverId)) {
      res.status(404).json({ error: 'Server not found' });
      return;
    }
    if (!db.hasPermission(serverId, req.authUser!.id, PERMISSIONS.MANAGE_SERVER)) {
      res.status(403).json({ error: 'Manage Server permission required' });
      return;
    }
    const server = db.updateServer(serverId, parsed.data);
    onServerUpdated(serverId);
    res.json({ server });
  });

  router.delete('/servers/:serverId', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const server = db.getServerById(serverId);
    if (!server) {
      res.status(404).json({ error: 'Server not found' });
      return;
    }
    if (server.ownerId !== req.authUser!.id) {
      res.status(403).json({ error: 'Only the server owner can delete this server' });
      return;
    }
    const memberIds = db.getServerMemberIds(serverId);
    for (const memberId of memberIds) {
      rooms.leaveVoiceChannel(memberId);
    }
    db.deleteServer(serverId);
    onServerDeleted(serverId, memberIds);
    res.json({ deleted: true });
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
    if (!db.hasPermission(serverId, req.authUser!.id, PERMISSIONS.MANAGE_CHANNELS)) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    const schema = z.object({
      name: z.string().min(1).max(40),
      topic: z.string().max(160).optional(),
      type: z.enum(['text', 'voice']),
      categoryId: z.string().nullable().optional(),
      slowmodeSeconds: z.number().int().min(0).max(21600).optional(),
      isStage: z.boolean().optional(),
      isLocked: z.boolean().optional()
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
      type: parsed.data.type,
      categoryId: parsed.data.categoryId ?? null,
      slowmodeSeconds: parsed.data.slowmodeSeconds ?? 0,
      isStage: parsed.data.isStage ?? false,
      isLocked: parsed.data.isLocked ?? false
    });
    onServerUpdated(serverId);
    res.status(201).json({ channel });
  });

  router.post('/servers/:serverId/categories', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const name = typeof req.body?.name === 'string' ? req.body.name.trim() : '';
    if (!name || name.length > 40) {
      res.status(400).json({ error: 'Category name must be 1–40 characters' });
      return;
    }
    const category = db.createCategory(serverId, name, req.authUser!.id);
    if (!category) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    onServerUpdated(serverId);
    res.status(201).json({ category });
  });

  router.patch('/servers/:serverId/categories/:categoryId', requireAuth, (req: AuthenticatedRequest, res) => {
    const categoryId = String(req.params.categoryId);
    const name = typeof req.body?.name === 'string' ? req.body.name.trim() : '';
    if (!name || name.length > 40) {
      res.status(400).json({ error: 'Category name must be 1–40 characters' });
      return;
    }
    const category = db.renameCategory(categoryId, name, req.authUser!.id);
    if (!category) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    onServerUpdated(category.serverId);
    res.json({ category });
  });

  router.delete('/servers/:serverId/categories/:categoryId', requireAuth, (req: AuthenticatedRequest, res) => {
    const categoryId = String(req.params.categoryId);
    const serverId = db.deleteCategory(categoryId, req.authUser!.id);
    if (!serverId) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    onServerUpdated(serverId);
    res.json({ ok: true });
  });

  router.patch('/channels/:channelId', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const schema = z.object({
      name: z.string().min(1).max(40).optional(),
      topic: z.string().max(160).optional(),
      categoryId: z.string().nullable().optional(),
      slowmodeSeconds: z.number().int().min(0).max(21600).optional(),
      isStage: z.boolean().optional(),
      isLocked: z.boolean().optional()
    });
    const parsed = schema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid channel parameters' });
      return;
    }
    const channel = db.updateChannel(channelId, req.authUser!.id, parsed.data);
    if (!channel) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    if (channel.serverId) onServerUpdated(channel.serverId);
    res.json({ channel });
  });

  // ---- Roles & Permissions ----
  const roleBodySchema = z.object({
    name: z.string().min(1).max(32),
    color: z
      .string()
      .regex(/^#[0-9a-fA-F]{6}$/)
      .optional(),
    permissions: z.number().int().min(0).max(ALL_PERMISSIONS)
  });

  router.post('/servers/:serverId/roles', requireAuth, (req: AuthenticatedRequest, res) => {
    const serverId = String(req.params.serverId);
    const parsed = roleBodySchema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid role parameters' });
      return;
    }
    const role = db.createRole(serverId, parsed.data, req.authUser!.id);
    if (!role) {
      res.status(403).json({ error: 'You need the Manage Server permission' });
      return;
    }
    onServerUpdated(serverId);
    res.status(201).json({ role });
  });

  router.patch('/servers/:serverId/roles/:roleId', requireAuth, (req: AuthenticatedRequest, res) => {
    const roleId = String(req.params.roleId);
    const parsed = roleBodySchema.partial().safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid role parameters' });
      return;
    }
    const role = db.updateRole(roleId, req.authUser!.id, parsed.data);
    if (!role) {
      res.status(403).json({ error: 'You need the Manage Server permission' });
      return;
    }
    onServerUpdated(role.serverId);
    res.json({ role });
  });

  router.delete('/servers/:serverId/roles/:roleId', requireAuth, (req: AuthenticatedRequest, res) => {
    const roleId = String(req.params.roleId);
    const serverId = db.deleteRole(roleId, req.authUser!.id);
    if (!serverId) {
      res.status(403).json({ error: 'You need the Manage Server permission (default role cannot be deleted)' });
      return;
    }
    onServerUpdated(serverId);
    res.json({ ok: true });
  });

  router.post(
    '/servers/:serverId/members/:userId/roles',
    requireAuth,
    (req: AuthenticatedRequest, res) => {
      const serverId = String(req.params.serverId);
      const targetUserId = String(req.params.userId);
      const roleIds = Array.isArray(req.body?.roleIds)
        ? req.body.roleIds.filter((r: unknown): r is string => typeof r === 'string')
        : null;
      if (!roleIds || roleIds.length > 32) {
        res.status(400).json({ error: 'roleIds must be an array' });
        return;
      }
      const ok = db.setMemberRoles(serverId, targetUserId, roleIds, req.authUser!.id);
      if (!ok) {
        res.status(403).json({ error: 'You need the Manage Server permission' });
        return;
      }
      onServerUpdated(serverId);
      res.json({ ok: true });
    }
  );

  router.put('/channels/:channelId/permissions', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const schema = z.object({
      roleId: z.string().min(1),
      permission: z.number().int(),
      allowed: z.boolean().nullable()
    });
    const parsed = schema.safeParse(req.body);
    if (!parsed.success) {
      res.status(400).json({ error: 'Invalid permission parameters' });
      return;
    }
    const ok = db.setChannelPermissionOverride(
      channelId,
      parsed.data.roleId,
      parsed.data.permission,
      parsed.data.allowed,
      req.authUser!.id
    );
    if (!ok) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
      return;
    }
    const channel = db.getChannelById(channelId);
    if (channel?.serverId) onServerUpdated(channel.serverId);
    res.json({ ok: true });
  });

  router.delete('/channels/:channelId', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const result = db.deleteChannel(channelId, req.authUser!.id);
    if (!result) {
      res.status(403).json({ error: 'You need the Manage Channels permission' });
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

  // Pinned messages: author or Manage-Channels holders may pin/unpin.
  function canPinMessage(
    req: AuthenticatedRequest,
    channelId: string,
    messageId: string
  ): { ok: true; message: Message } | { ok: false; status: number; error: string } {
    const userId = req.authUser!.id;
    if (!db.canAccessChannel(channelId, userId)) {
      return { ok: false, status: 403, error: 'Access denied' };
    }
    const message = db.getMessageById(messageId);
    if (!message || message.channelId !== channelId) {
      return { ok: false, status: 404, error: 'Message not found' };
    }
    const channel = db.getChannelById(channelId);
    const isAuthor = message.authorId === userId;
    // In DMs either participant may pin (access already verified above).
    const isDmParticipant = channel?.type === 'dm';
    const canManage = channel?.serverId
      ? db.hasPermission(channel.serverId, userId, PERMISSIONS.MANAGE_CHANNELS)
      : false;
    if (!isAuthor && !canManage && !isDmParticipant) {
      return { ok: false, status: 403, error: 'Only the author or channel managers can pin' };
    }
    return { ok: true, message };
  }

  router.post('/channels/:channelId/messages/:messageId/pin', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const messageId = String(req.params.messageId);
    const check = canPinMessage(req, channelId, messageId);
    if (!check.ok) {
      res.status(check.status).json({ error: check.error });
      return;
    }
    if (db.listPinnedMessages(channelId).length >= 50) {
      res.status(400).json({ error: 'Pin limit reached (50 pins per channel)' });
      return;
    }
    db.pinMessage(channelId, messageId, req.authUser!.id);
    const message = db.getMessageById(messageId)!;
    onMessagePinned(message);
    res.status(201).json({ pinned: true, message });
  });

  router.delete('/channels/:channelId/messages/:messageId/pin', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    const messageId = String(req.params.messageId);
    const check = canPinMessage(req, channelId, messageId);
    if (!check.ok) {
      res.status(check.status).json({ error: check.error });
      return;
    }
    db.unpinMessage(channelId, messageId);
    onMessageUnpinned(channelId, messageId);
    res.json({ pinned: false });
  });

  router.get('/channels/:channelId/pins', requireAuth, (req: AuthenticatedRequest, res) => {
    const channelId = String(req.params.channelId);
    if (!db.canAccessChannel(channelId, req.authUser!.id)) {
      res.status(403).json({ error: 'Access denied' });
      return;
    }
    res.json({ pins: db.listPinnedMessages(channelId) });
  });

  router.get('/search', requireAuth, (req: AuthenticatedRequest, res) => {
    const q = typeof req.query.q === 'string' ? req.query.q : '';
    if (!q.trim()) {
      res.json({ results: [] });
      return;
    }
    const results = db
      .searchMessages(req.authUser!.id, q)
      .map((m) => ({ ...m, author: withLivePresence(m.author, rooms) }));
    res.json({ results });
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
