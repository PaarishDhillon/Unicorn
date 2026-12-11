import { DatabaseSync } from 'node:sqlite';
import { randomBytes, randomUUID, timingSafeEqual } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  ALL_PERMISSIONS,
  AVATAR_PALETTE,
  PERMISSIONS,
  getEffectivePermissions,
  type Attachment,
  type Channel,
  type ChannelPermissionOverride,
  type ChannelType,
  type DmThread,
  type FriendEntry,
  type FriendStatus,
  type HostSecuritySettings,
  type Message,
  type MessageReplyPreview,
  type PresenceStatus,
  type PublicUser,
  type ReactionSummary,
  type RegistrationPolicy,
  type Server,
  type ServerCategory,
  type ServerDetail,
  type ServerRole
} from '@unicorn/shared';

interface UserRow {
  id: string;
  username: string;
  display_name: string;
  password_hash: string;
  avatar_color: string;
  avatar_url: string | null;
  banner_url: string | null;
  email: string | null;
  google_sub: string | null;
  status_text: string;
  presence: string;
  created_at: number;
}

interface ChannelRow {
  id: string;
  server_id: string | null;
  name: string;
  topic: string;
  type: string;
  position: number;
  category_id: string | null;
  slowmode_seconds: number;
  is_stage: number;
  is_locked: number;
  created_at: number;
}

interface CategoryRow {
  id: string;
  server_id: string;
  name: string;
  position: number;
  created_at: number;
}

interface RoleRow {
  id: string;
  server_id: string;
  name: string;
  color: string;
  position: number;
  permissions: number;
  is_default: number;
  created_at: number;
}

interface OverrideRow {
  channel_id: string;
  role_id: string;
  permission: number;
  allowed: number;
}

interface ServerRow {
  id: string;
  name: string;
  icon_color: string;
  owner_id: string;
  invite_code: string;
  created_at: number;
}

interface MessageRow {
  id: string;
  channel_id: string;
  author_id: string;
  content: string;
  attachments_json: string;
  reply_to_id: string | null;
  edited_at: number | null;
  created_at: number;
}

function generateInviteCode(): string {
  return randomBytes(4).toString('hex').toUpperCase();
}

function pickColor(seed: string): string {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  return AVATAR_PALETTE[hash % AVATAR_PALETTE.length];
}

export class UnicornDatabase {
  private readonly db: DatabaseSync;

  constructor(dbPath: string) {
    if (dbPath !== ':memory:') {
      fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    }
    this.db = new DatabaseSync(dbPath);
    this.db.exec('PRAGMA journal_mode = WAL;');
    this.db.exec('PRAGMA foreign_keys = ON;');
    this.migrate();
  }

  close(): void {
    this.db.close();
  }

  private migrate(): void {
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS users (
        id TEXT PRIMARY KEY,
        username TEXT NOT NULL UNIQUE,
        display_name TEXT NOT NULL,
        password_hash TEXT NOT NULL,
        avatar_color TEXT NOT NULL,
        avatar_url TEXT,
        status_text TEXT NOT NULL DEFAULT '',
        presence TEXT NOT NULL DEFAULT 'online',
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS sessions (
        token TEXT PRIMARY KEY,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS friendships (
        id TEXT PRIMARY KEY,
        requester_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        addressee_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        status TEXT NOT NULL CHECK(status IN ('pending', 'accepted')),
        created_at INTEGER NOT NULL,
        UNIQUE(requester_id, addressee_id)
      );

      CREATE TABLE IF NOT EXISTS blocked_users (
        blocker_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        blocked_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (blocker_id, blocked_id)
      );

      CREATE TABLE IF NOT EXISTS servers (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        icon_color TEXT NOT NULL,
        owner_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        invite_code TEXT NOT NULL UNIQUE,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS server_members (
        server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        joined_at INTEGER NOT NULL,
        PRIMARY KEY (server_id, user_id)
      );

      CREATE TABLE IF NOT EXISTS channels (
        id TEXT PRIMARY KEY,
        server_id TEXT REFERENCES servers(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        topic TEXT NOT NULL DEFAULT '',
        type TEXT NOT NULL CHECK(type IN ('text', 'voice', 'dm')),
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS dm_participants (
        channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        PRIMARY KEY (channel_id, user_id)
      );

      CREATE TABLE IF NOT EXISTS messages (
        id TEXT PRIMARY KEY,
        channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        author_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        content TEXT NOT NULL,
        attachments_json TEXT NOT NULL DEFAULT '[]',
        reply_to_id TEXT,
        edited_at INTEGER,
        created_at INTEGER NOT NULL
      );

      CREATE INDEX IF NOT EXISTS idx_messages_channel_created
        ON messages(channel_id, created_at);

      CREATE TABLE IF NOT EXISTS reactions (
        message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        emoji TEXT NOT NULL,
        PRIMARY KEY (message_id, user_id, emoji)
      );

      CREATE TABLE IF NOT EXISTS message_pins (
        channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        pinned_by TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (channel_id, message_id)
      );

      CREATE TABLE IF NOT EXISTS app_settings (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
      );

      CREATE TABLE IF NOT EXISTS server_categories (
        id TEXT PRIMARY KEY,
        server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS server_roles (
        id TEXT PRIMARY KEY,
        server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        color TEXT NOT NULL DEFAULT '#99aab5',
        position INTEGER NOT NULL DEFAULT 0,
        permissions INTEGER NOT NULL DEFAULT 0,
        is_default INTEGER NOT NULL DEFAULT 0,
        created_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS member_roles (
        server_id TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        role_id TEXT NOT NULL REFERENCES server_roles(id) ON DELETE CASCADE,
        PRIMARY KEY (server_id, user_id, role_id)
      );

      CREATE TABLE IF NOT EXISTS channel_permission_overrides (
        channel_id TEXT NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
        role_id TEXT NOT NULL REFERENCES server_roles(id) ON DELETE CASCADE,
        permission INTEGER NOT NULL,
        allowed INTEGER NOT NULL,
        PRIMARY KEY (channel_id, role_id, permission)
      );
    `);

    // Additive column migrations for databases created before a feature landed
    this.ensureColumn('channels', 'category_id', 'TEXT');
    this.ensureColumn('channels', 'slowmode_seconds', 'INTEGER NOT NULL DEFAULT 0');
    this.ensureColumn('channels', 'is_stage', 'INTEGER NOT NULL DEFAULT 0');
    this.ensureColumn('channels', 'is_locked', 'INTEGER NOT NULL DEFAULT 0');
    this.ensureColumn('users', 'banner_url', 'TEXT');
    this.ensureColumn('users', 'email', 'TEXT');
    this.ensureColumn('users', 'google_sub', 'TEXT');
    this.db.exec(
      'CREATE UNIQUE INDEX IF NOT EXISTS idx_users_google_sub ON users(google_sub) WHERE google_sub IS NOT NULL'
    );

    // Backfill: every pre-existing server gets a default "@everyone" role
    // with standard member permissions, so behavior is unchanged until configured.
    const serversMissingDefault = this.db
      .prepare(
        `SELECT s.id FROM servers s
         WHERE NOT EXISTS (SELECT 1 FROM server_roles r WHERE r.server_id = s.id AND r.is_default = 1)`
      )
      .all() as { id: string }[];
    for (const row of serversMissingDefault) {
      this.insertDefaultRole(row.id);
    }

    const ensureSetting = (key: string, value: string) => {
      this.db
        .prepare('INSERT OR IGNORE INTO app_settings (key, value) VALUES (?, ?)')
        .run(key, value);
    };
    ensureSetting('require_passcode', '0');
    ensureSetting('join_passcode', generateInviteCode());
  }

  private insertDefaultRole(serverId: string): void {
    // Default "@everyone" role = standard member permissions only
    // (view/send/connect/stream). Management stays owner-only, matching
    // behavior before roles existed; the owner bypasses via ALL_PERMISSIONS.
    const memberPerms =
      PERMISSIONS.VIEW_CHANNELS |
      PERMISSIONS.SEND_MESSAGES |
      PERMISSIONS.CONNECT_VOICE |
      PERMISSIONS.STREAM;
    this.db
      .prepare(
        `INSERT INTO server_roles (id, server_id, name, color, position, permissions, is_default, created_at)
         VALUES (?, ?, 'Everyone', '#99aab5', 0, ?, 1, ?)`
      )
      .run(randomUUID(), serverId, memberPerms, Date.now());
  }

  /** Add a column to an existing table if it is missing (idempotent migration). */
  private ensureColumn(table: string, column: string, ddl: string): void {
    const rows = this.db.prepare(`PRAGMA table_info(${table})`).all() as { name: string }[];
    if (!rows.some((r) => r.name === column)) {
      this.db.exec(`ALTER TABLE ${table} ADD COLUMN ${column} ${ddl}`);
    }
  }

  private getSetting(key: string): string | null {
    const row = this.db.prepare('SELECT value FROM app_settings WHERE key = ?').get(key) as
      | { value: string }
      | undefined;
    return row?.value ?? null;
  }

  private setSetting(key: string, value: string): void {
    this.db
      .prepare(
        'INSERT INTO app_settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value'
      )
      .run(key, value);
  }

  getFirstUserId(): string | null {
    const row = this.db
      .prepare('SELECT id FROM users ORDER BY created_at ASC LIMIT 1')
      .get() as { id: string } | undefined;
    return row?.id ?? null;
  }

  getRegistrationPolicy(): RegistrationPolicy {
    const isFirstUser = this.countUsers() === 0;
    // Signup passcode gate removed: the host shares the link only with
    // people they know, and friendship/server membership gate access.
    const requiresPasscode = false;
    const googleEnabled = Boolean(
      process.env.GOOGLE_CLIENT_ID?.trim() && process.env.GOOGLE_CLIENT_SECRET?.trim()
    );
    return { requiresPasscode, isFirstUser, googleEnabled };
  }

  verifyJoinPasscode(candidate: string): boolean {
    const expected = (this.getSetting('join_passcode') ?? '').trim().toUpperCase();
    const supplied = candidate.trim().toUpperCase();
    if (!expected || !supplied) return false;
    const a = Buffer.from(expected, 'utf8');
    const b = Buffer.from(supplied, 'utf8');
    if (a.length !== b.length) return false;
    return timingSafeEqual(a, b);
  }

  getHostSecuritySettings(actorUserId: string): HostSecuritySettings {
    const isHost = this.getFirstUserId() === actorUserId;
    return {
      isHost,
      requirePasscode: this.getSetting('require_passcode') === '1',
      joinPasscode: isHost ? (this.getSetting('join_passcode') ?? '') : ''
    };
  }

  updateHostSecuritySettings(
    actorUserId: string,
    patch: { requirePasscode?: boolean; regeneratePasscode?: boolean; customPasscode?: string }
  ): HostSecuritySettings | null {
    if (this.getFirstUserId() !== actorUserId) return null;
    if (patch.requirePasscode !== undefined) {
      this.setSetting('require_passcode', patch.requirePasscode ? '1' : '0');
    }
    if (patch.regeneratePasscode) {
      this.setSetting('join_passcode', generateInviteCode());
    } else if (patch.customPasscode && patch.customPasscode.trim().length >= 4) {
      this.setSetting('join_passcode', patch.customPasscode.trim().slice(0, 32).toUpperCase());
    }
    return this.getHostSecuritySettings(actorUserId);
  }

  private mapUser(row: UserRow): PublicUser {
    return {
      id: row.id,
      username: row.username,
      displayName: row.display_name,
      avatarColor: row.avatar_color,
      avatarUrl: row.avatar_url,
      bannerUrl: row.banner_url ?? null,
      statusText: row.status_text,
      presence: row.presence as PresenceStatus,
      createdAt: row.created_at
    };
  }

  private mapServer(row: ServerRow): Server {
    return {
      id: row.id,
      name: row.name,
      iconColor: row.icon_color,
      ownerId: row.owner_id,
      inviteCode: row.invite_code,
      createdAt: row.created_at
    };
  }

  private mapChannel(row: ChannelRow): Channel {
    return {
      id: row.id,
      serverId: row.server_id,
      name: row.name,
      topic: row.topic,
      type: row.type as ChannelType,
      position: row.position,
      categoryId: row.category_id ?? null,
      slowmodeSeconds: row.slowmode_seconds ?? 0,
      isStage: Boolean(row.is_stage),
      isLocked: Boolean(row.is_locked)
    };
  }

  private mapCategory(row: CategoryRow): ServerCategory {
    return {
      id: row.id,
      serverId: row.server_id,
      name: row.name,
      position: row.position
    };
  }

  private mapRole(row: RoleRow): ServerRole {
    return {
      id: row.id,
      serverId: row.server_id,
      name: row.name,
      color: row.color,
      position: row.position,
      permissions: row.permissions,
      isDefault: Boolean(row.is_default)
    };
  }

  listRoles(serverId: string): ServerRole[] {
    const rows = this.db
      .prepare('SELECT * FROM server_roles WHERE server_id = ? ORDER BY position ASC, created_at ASC')
      .all(serverId) as unknown as RoleRow[];
    return rows.map((r) => this.mapRole(r));
  }

  getMemberRolesMap(serverId: string): Record<string, string[]> {
    const rows = this.db
      .prepare('SELECT user_id, role_id FROM member_roles WHERE server_id = ?')
      .all(serverId) as { user_id: string; role_id: string }[];
    const map: Record<string, string[]> = {};
    for (const row of rows) {
      (map[row.user_id] ??= []).push(row.role_id);
    }
    return map;
  }

  listChannelOverrides(serverId: string): ChannelPermissionOverride[] {
    const rows = this.db
      .prepare(
        `SELECT o.channel_id, o.role_id, o.permission, o.allowed
         FROM channel_permission_overrides o
         JOIN channels c ON c.id = o.channel_id
         WHERE c.server_id = ?`
      )
      .all(serverId) as unknown as OverrideRow[];
    return rows.map((r) => ({
      channelId: r.channel_id,
      roleId: r.role_id,
      permission: r.permission,
      allowed: Boolean(r.allowed)
    }));
  }

  /**
   * Effective permission bitmask for a member, optionally inside a channel
   * (channel overrides applied). Owners bypass; non-members get 0.
   */
  getEffectivePermissions(serverId: string, userId: string, channelId?: string | null): number {
    const server = this.getServerById(serverId);
    if (!server) return 0;
    if (server.ownerId === userId) return ALL_PERMISSIONS;
    if (!this.isServerMember(serverId, userId)) return 0;
    const memberRoles = this.getMemberRolesMap(serverId);
    return getEffectivePermissions(
      {
        roles: this.listRoles(serverId),
        memberRoles: { [userId]: memberRoles[userId] ?? [] },
        channelOverrides: this.listChannelOverrides(serverId),
        isOwner: false
      },
      userId,
      channelId ?? null
    );
  }

  hasPermission(
    serverId: string,
    userId: string,
    permission: number,
    channelId?: string | null
  ): boolean {
    return (this.getEffectivePermissions(serverId, userId, channelId) & permission) === permission;
  }

  // ---- Users & Sessions ----

  countUsers(): number {
    const row = this.db.prepare('SELECT COUNT(*) AS count FROM users').get() as { count: number };
    return row.count;
  }

  createUser(params: {
    username: string;
    displayName: string;
    passwordHash: string;
    email?: string | null;
    googleSub?: string | null;
    avatarUrl?: string | null;
  }): PublicUser {
    const now = Date.now();
    const id = randomUUID();
    const normalizedUsername = params.username.trim().toLowerCase();
    const displayName = params.displayName.trim() || params.username.trim();
    const avatarColor = pickColor(normalizedUsername);

    this.db
      .prepare(
        `INSERT INTO users (id, username, display_name, password_hash, avatar_color, avatar_url, status_text, presence, email, google_sub, created_at)
         VALUES (?, ?, ?, ?, ?, ?, '', 'online', ?, ?, ?)`
      )
      .run(
        id,
        normalizedUsername,
        displayName,
        params.passwordHash,
        avatarColor,
        params.avatarUrl ?? null,
        params.email?.trim().toLowerCase() || null,
        params.googleSub ?? null,
        now
      );

    // Seed starter server for the very first host user only. New accounts
    // start with NO servers — a host invites them (friends-only direct add
    // or invite link) once they are friends.
    const serverCount = (
      this.db.prepare('SELECT COUNT(*) AS count FROM servers').get() as { count: number }
    ).count;
    if (serverCount === 0) {
      this.createStarterServer(id);
    }

    return this.getUserById(id)!;
  }

  private createStarterServer(ownerId: string): void {
    const server = this.createServer({ name: 'Unicorn Lounge', ownerId, skipDefaultChannels: true });
    this.createChannel({
      serverId: server.id,
      name: 'general',
      topic: 'Main hangout chat — share clips, coordinate games, drop links',
      type: 'text'
    });
    this.createChannel({
      serverId: server.id,
      name: 'stream-chat',
      topic: 'Chat while watching 60 FPS native source streams',
      type: 'text'
    });
    this.createChannel({
      serverId: server.id,
      name: 'Voice Lounge',
      topic: 'Low-latency P2P voice & screen sharing',
      type: 'voice'
    });
    this.createChannel({
      serverId: server.id,
      name: '60FPS Game Stream',
      topic: 'High-bitrate native resolution stream room',
      type: 'voice'
    });
  }

  getUserCredentialsByUsername(username: string): { user: PublicUser; passwordHash: string } | null {
    const row = this.db
      .prepare('SELECT * FROM users WHERE username = ?')
      .get(username.trim().toLowerCase()) as UserRow | undefined;
    if (!row) return null;
    return { user: this.mapUser(row), passwordHash: row.password_hash };
  }

  getUserById(userId: string): PublicUser | null {
    const row = this.db.prepare('SELECT * FROM users WHERE id = ?').get(userId) as
      | UserRow
      | undefined;
    return row ? this.mapUser(row) : null;
  }

  getUserByGoogleSub(googleSub: string): PublicUser | null {
    const row = this.db.prepare('SELECT * FROM users WHERE google_sub = ?').get(googleSub) as
      | UserRow
      | undefined;
    return row ? this.mapUser(row) : null;
  }

  /** Internal only (email is never exposed via PublicUser). */
  getUserByEmail(email: string): PublicUser | null {
    const row = this.db
      .prepare('SELECT * FROM users WHERE UPPER(email) = UPPER(?)')
      .get(email.trim()) as UserRow | undefined;
    return row ? this.mapUser(row) : null;
  }

  linkGoogleAccount(userId: string, googleSub: string, email?: string | null): void {
    this.db
      .prepare(
        `UPDATE users
         SET google_sub = ?,
             email = COALESCE(email, ?)
         WHERE id = ?`
      )
      .run(googleSub, email?.trim().toLowerCase() || null, userId);
  }

  getUserByUsername(username: string): PublicUser | null {
    const row = this.db
      .prepare('SELECT * FROM users WHERE username = ?')
      .get(username.trim().toLowerCase()) as UserRow | undefined;
    return row ? this.mapUser(row) : null;
  }

  updateUserProfile(
    userId: string,
    updates: {
      displayName?: string;
      statusText?: string;
      presence?: PresenceStatus;
      avatarUrl?: string | null;
      bannerUrl?: string | null;
      avatarColor?: string;
    }
  ): PublicUser | null {
    const existing = this.getUserById(userId);
    if (!existing) return null;
    const displayName = updates.displayName !== undefined ? updates.displayName.trim() || existing.displayName : existing.displayName;
    const statusText = updates.statusText !== undefined ? updates.statusText.slice(0, 120) : existing.statusText;
    const presence = updates.presence ?? existing.presence;
    const avatarUrl = updates.avatarUrl !== undefined ? updates.avatarUrl : existing.avatarUrl;
    const bannerUrl = updates.bannerUrl !== undefined ? updates.bannerUrl : existing.bannerUrl;
    const avatarColor = updates.avatarColor !== undefined ? updates.avatarColor : existing.avatarColor;

    this.db
      .prepare(
        'UPDATE users SET display_name = ?, status_text = ?, presence = ?, avatar_url = ?, banner_url = ?, avatar_color = ? WHERE id = ?'
      )
      .run(displayName, statusText, presence, avatarUrl, bannerUrl, avatarColor, userId);
    return this.getUserById(userId);
  }

  createSession(token: string, userId: string): void {
    this.db
      .prepare('INSERT INTO sessions (token, user_id, created_at) VALUES (?, ?, ?)')
      .run(token, userId, Date.now());
  }

  getUserBySessionToken(token: string): PublicUser | null {
    const row = this.db
      .prepare(
        `SELECT u.* FROM sessions s
         JOIN users u ON u.id = s.user_id
         WHERE s.token = ?`
      )
      .get(token) as UserRow | undefined;
    return row ? this.mapUser(row) : null;
  }

  deleteSession(token: string): void {
    this.db.prepare('DELETE FROM sessions WHERE token = ?').run(token);
  }

  // ---- Friends & DMs ----

  listFriends(userId: string): FriendEntry[] {
    const rows = this.db
      .prepare(
        `SELECT f.id, f.requester_id, f.addressee_id, f.status
         FROM friendships f
         WHERE f.requester_id = ? OR f.addressee_id = ?
         ORDER BY f.created_at DESC`
      )
      .all(userId, userId) as {
      id: string;
      requester_id: string;
      addressee_id: string;
      status: string;
    }[];

    const entries: FriendEntry[] = [];
    for (const row of rows) {
      const peerId = row.requester_id === userId ? row.addressee_id : row.requester_id;
      const peer = this.getUserById(peerId);
      if (!peer) continue;

      let status: FriendStatus;
      if (row.status === 'accepted') {
        status = 'accepted';
      } else {
        status = row.requester_id === userId ? 'pending_outgoing' : 'pending_incoming';
      }

      const dmChannel = this.findDmChannel(userId, peerId);
      entries.push({
        id: row.id,
        user: peer,
        status,
        dmChannelId: dmChannel?.id ?? null
      });
    }
    return entries;
  }

  sendFriendRequest(requesterId: string, targetUsername: string): { ok: boolean; error?: string } {
    const cleaned = targetUsername.trim().replace(/^@+/, '');
    let target = this.getUserByUsername(cleaned);
    if (!target) {
      // Fall back to display-name lookup (what friends actually see in chat;
      // display names can collide, so the earliest account wins deterministically)
      const byDisplay = this.db
        .prepare(
          'SELECT * FROM users WHERE UPPER(display_name) = UPPER(?) ORDER BY created_at ASC LIMIT 1'
        )
        .get(cleaned) as UserRow | undefined;
      target = byDisplay ? this.mapUser(byDisplay) : null;
    }
    if (!target) {
      return { ok: false, error: 'User not found — check the spelling, or try their username' };
    }
    if (target.id === requesterId) return { ok: false, error: 'Cannot add yourself' };
    if (this.isBlockedBetween(requesterId, target.id)) {
      // Deliberately vague: a blocked user is not told they were blocked
      return { ok: false, error: 'This user is unavailable' };
    }

    const existing = this.db
      .prepare(
        `SELECT * FROM friendships
         WHERE (requester_id = ? AND addressee_id = ?)
            OR (requester_id = ? AND addressee_id = ?)`
      )
      .get(requesterId, target.id, target.id, requesterId) as
      | { id: string; requester_id: string; addressee_id: string; status: string }
      | undefined;

    if (existing) {
      if (existing.status === 'accepted') {
        return { ok: false, error: 'Already friends' };
      }
      if (existing.requester_id === target.id) {
        // Mutual request: auto-accept
        this.db.prepare("UPDATE friendships SET status = 'accepted' WHERE id = ?").run(existing.id);
        this.getOrCreateDmChannel(requesterId, target.id);
        return { ok: true };
      }
      return { ok: false, error: 'Friend request already sent' };
    }

    this.db
      .prepare(
        `INSERT INTO friendships (id, requester_id, addressee_id, status, created_at)
         VALUES (?, ?, ?, 'pending', ?)`
      )
      .run(randomUUID(), requesterId, target.id, Date.now());
    return { ok: true };
  }

  respondFriendRequest(friendshipId: string, userId: string, accept: boolean): boolean {
    const row = this.db.prepare('SELECT * FROM friendships WHERE id = ?').get(friendshipId) as
      | { id: string; requester_id: string; addressee_id: string; status: string }
      | undefined;
    if (!row) return false;
    if (row.addressee_id !== userId && row.requester_id !== userId) return false;

    if (!accept) {
      this.db.prepare('DELETE FROM friendships WHERE id = ?').run(friendshipId);
      return true;
    }

    if (row.addressee_id !== userId) return false;
    this.db.prepare("UPDATE friendships SET status = 'accepted' WHERE id = ?").run(friendshipId);
    this.getOrCreateDmChannel(row.requester_id, row.addressee_id);
    return true;
  }

  /** True only when an accepted friendship exists between the two users. */
  isAcceptedFriend(userA: string, userB: string): boolean {
    const row = this.db
      .prepare(
        `SELECT id FROM friendships
         WHERE status = 'accepted'
           AND ((requester_id = ? AND addressee_id = ?)
             OR (requester_id = ? AND addressee_id = ?))
         LIMIT 1`
      )
      .get(userA, userB, userB, userA) as { id: string } | undefined;
    return Boolean(row);
  }

  /** True when either user has blocked the other. */
  isBlockedBetween(userA: string, userB: string): boolean {
    const row = this.db
      .prepare(
        `SELECT blocker_id FROM blocked_users
         WHERE (blocker_id = ? AND blocked_id = ?)
            OR (blocker_id = ? AND blocked_id = ?)
         LIMIT 1`
      )
      .get(userA, userB, userB, userA) as { blocker_id: string } | undefined;
    return Boolean(row);
  }

  /** Delete any friendship row (pending or accepted) between two users. */
  removeFriend(userA: string, userB: string): boolean {
    const result = this.db
      .prepare(
        `DELETE FROM friendships
         WHERE (requester_id = ? AND addressee_id = ?)
            OR (requester_id = ? AND addressee_id = ?)`
      )
      .run(userA, userB, userB, userA);
    return result.changes > 0;
  }

  /**
   * Block a user: drops any friendship between the pair and records the
   * block so they cannot re-request, DM, or call until unblocked.
   */
  blockUser(blockerId: string, targetId: string): boolean {
    if (blockerId === targetId) return false;
    this.removeFriend(blockerId, targetId);
    this.db
      .prepare('INSERT OR IGNORE INTO blocked_users (blocker_id, blocked_id, created_at) VALUES (?, ?, ?)')
      .run(blockerId, targetId, Date.now());
    return true;
  }

  unblockUser(blockerId: string, targetId: string): boolean {
    const result = this.db
      .prepare('DELETE FROM blocked_users WHERE blocker_id = ? AND blocked_id = ?')
      .run(blockerId, targetId);
    return result.changes > 0;
  }

  listBlockedUsers(blockerId: string): PublicUser[] {
    const rows = this.db
      .prepare(
        `SELECT u.* FROM blocked_users b
         JOIN users u ON u.id = b.blocked_id
         WHERE b.blocker_id = ?
         ORDER BY b.created_at DESC`
      )
      .all(blockerId) as unknown as UserRow[];
    return rows.map((r) => this.mapUser(r));
  }

  findDmChannel(userA: string, userB: string): Channel | null {
    const row = this.db
      .prepare(
        `SELECT c.* FROM channels c
         JOIN dm_participants p1 ON p1.channel_id = c.id AND p1.user_id = ?
         JOIN dm_participants p2 ON p2.channel_id = c.id AND p2.user_id = ?
         WHERE c.type = 'dm'
         LIMIT 1`
      )
      .get(userA, userB) as ChannelRow | undefined;
    return row ? this.mapChannel(row) : null;
  }

  getOrCreateDmChannel(userA: string, userB: string): Channel {
    const existing = this.findDmChannel(userA, userB);
    if (existing) return existing;

    const id = randomUUID();
    const now = Date.now();
    this.db
      .prepare(
        `INSERT INTO channels (id, server_id, name, topic, type, position, created_at)
         VALUES (?, NULL, 'dm', '', 'dm', 0, ?)`
      )
      .run(id, now);
    this.db
      .prepare('INSERT INTO dm_participants (channel_id, user_id) VALUES (?, ?), (?, ?)')
      .run(id, userA, id, userB);

    return this.getChannelById(id)!;
  }

  listDmThreads(userId: string): DmThread[] {
    const rows = this.db
      .prepare(
        `SELECT c.id AS channel_id, other.user_id AS peer_id,
                COALESCE(MAX(m.created_at), c.created_at) AS last_at
         FROM channels c
         JOIN dm_participants self_p ON self_p.channel_id = c.id AND self_p.user_id = ?
         JOIN dm_participants other ON other.channel_id = c.id AND other.user_id != ?
         LEFT JOIN messages m ON m.channel_id = c.id
         WHERE c.type = 'dm'
         GROUP BY c.id, other.user_id
         ORDER BY last_at DESC`
      )
      .all(userId, userId) as { channel_id: string; peer_id: string; last_at: number }[];

    const result: DmThread[] = [];
    for (const row of rows) {
      const peer = this.getUserById(row.peer_id);
      if (!peer) continue;
      const lastMsg = this.db
        .prepare('SELECT content FROM messages WHERE channel_id = ? ORDER BY created_at DESC LIMIT 1')
        .get(row.channel_id) as { content: string } | undefined;
      result.push({
        channelId: row.channel_id,
        peer,
        lastMessageAt: row.last_at,
        lastMessagePreview: lastMsg?.content ?? null
      });
    }
    return result;
  }

  getDmParticipantIds(channelId: string): string[] {
    const rows = this.db
      .prepare('SELECT user_id FROM dm_participants WHERE channel_id = ?')
      .all(channelId) as { user_id: string }[];
    return rows.map((r) => r.user_id);
  }

  getDmPeerId(channelId: string, selfUserId: string): string | null {
    const row = this.db
      .prepare('SELECT user_id FROM dm_participants WHERE channel_id = ? AND user_id != ? LIMIT 1')
      .get(channelId, selfUserId) as { user_id: string } | undefined;
    return row?.user_id ?? null;
  }

  // ---- Servers & Channels ----

  createServer(params: { name: string; ownerId: string; iconColor?: string; skipDefaultChannels?: boolean }): Server {
    const id = randomUUID();
    const now = Date.now();
    const inviteCode = generateInviteCode();
    const iconColor = params.iconColor ?? pickColor(params.name);

    this.db
      .prepare(
        `INSERT INTO servers (id, name, icon_color, owner_id, invite_code, created_at)
         VALUES (?, ?, ?, ?, ?, ?)`
      )
      .run(id, params.name.trim(), iconColor, params.ownerId, inviteCode, now);

    this.db
      .prepare('INSERT INTO server_members (server_id, user_id, joined_at) VALUES (?, ?, ?)')
      .run(id, params.ownerId, now);

    this.insertDefaultRole(id);

    if (!params.skipDefaultChannels) {
      this.createChannel({ serverId: id, name: 'general', topic: 'General discussion', type: 'text' });
      this.createChannel({ serverId: id, name: 'Voice Room', topic: 'Hangout & stream', type: 'voice' });
    }

    return this.getServerById(id)!;
  }

  getServerById(serverId: string): Server | null {
    const row = this.db.prepare('SELECT * FROM servers WHERE id = ?').get(serverId) as
      | ServerRow
      | undefined;
    return row ? this.mapServer(row) : null;
  }

  getServerByInviteCode(inviteCode: string): Server | null {
    const row = this.db
      .prepare('SELECT * FROM servers WHERE UPPER(invite_code) = UPPER(?)')
      .get(inviteCode.trim()) as ServerRow | undefined;
    return row ? this.mapServer(row) : null;
  }

  joinServerByInvite(inviteCode: string, userId: string): ServerDetail | null {
    const server = this.getServerByInviteCode(inviteCode);
    if (!server) return null;
    this.db
      .prepare('INSERT OR IGNORE INTO server_members (server_id, user_id, joined_at) VALUES (?, ?, ?)')
      .run(server.id, userId, Date.now());
    return this.getServerDetail(server.id);
  }

  /**
   * Add an accepted friend directly to a server. The actor needs the
   * Manage Server permission (owner bypasses); targets must be friends.
   */
  addFriendToServer(
    serverId: string,
    actorUserId: string,
    targetUserId: string
  ): { ok: boolean; error?: string } {
    const target = this.getUserById(targetUserId);
    if (!target) return { ok: false, error: 'User not found' };
    if (!this.hasPermission(serverId, actorUserId, PERMISSIONS.MANAGE_SERVER)) {
      return { ok: false, error: 'You need the Manage Server permission to add members' };
    }
    if (!this.isAcceptedFriend(actorUserId, targetUserId)) {
      return {
        ok: false,
        error: 'You can only invite your friends to a server — add them as a friend first'
      };
    }
    this.db
      .prepare('INSERT OR IGNORE INTO server_members (server_id, user_id, joined_at) VALUES (?, ?, ?)')
      .run(serverId, targetUserId, Date.now());
    return { ok: true };
  }

  updateServer(
    serverId: string,
    patch: { name?: string; iconColor?: string }
  ): Server | null {
    const sets: string[] = [];
    const values: string[] = [];
    if (patch.name !== undefined) {
      sets.push('name = ?');
      values.push(patch.name);
    }
    if (patch.iconColor !== undefined) {
      sets.push('icon_color = ?');
      values.push(patch.iconColor);
    }
    if (sets.length === 0) return this.getServerById(serverId);
    this.db
      .prepare(`UPDATE servers SET ${sets.join(', ')} WHERE id = ?`)
      .run(...values, serverId);
    return this.getServerById(serverId);
  }

  deleteServer(serverId: string): void {
    // Foreign keys cascade to members, channels, roles, categories,
    // messages and pins.
    this.db.prepare('DELETE FROM servers WHERE id = ?').run(serverId);
  }

  regenerateInviteCode(serverId: string, actorUserId: string): Server | null {
    const server = this.getServerById(serverId);
    if (!server || server.ownerId !== actorUserId) return null;
    const code = generateInviteCode();
    this.db.prepare('UPDATE servers SET invite_code = ? WHERE id = ?').run(code, serverId);
    return this.getServerById(serverId);
  }

  listUserServers(userId: string): ServerDetail[] {
    const rows = this.db
      .prepare(
        `SELECT s.* FROM servers s
         JOIN server_members m ON m.server_id = s.id
         WHERE m.user_id = ?
         ORDER BY s.created_at ASC`
      )
      .all(userId) as unknown as ServerRow[];

    return rows.map((row) => this.getServerDetail(row.id)!);
  }

  getServerDetail(serverId: string): ServerDetail | null {
    const server = this.getServerById(serverId);
    if (!server) return null;

    const channelRows = this.db
      .prepare('SELECT * FROM channels WHERE server_id = ? ORDER BY type ASC, position ASC, created_at ASC')
      .all(serverId) as unknown as ChannelRow[];

    const memberRows = this.db
      .prepare(
        `SELECT u.* FROM users u
         JOIN server_members m ON m.user_id = u.id
         WHERE m.server_id = ?
         ORDER BY u.display_name COLLATE NOCASE ASC`
      )
      .all(serverId) as unknown as UserRow[];

    return {
      server,
      channels: channelRows.map((c) => this.mapChannel(c)),
      members: memberRows.map((u) => this.mapUser(u)),
      categories: this.listCategories(serverId),
      roles: this.listRoles(serverId),
      memberRoles: this.getMemberRolesMap(serverId),
      channelOverrides: this.listChannelOverrides(serverId)
    };
  }

  isServerMember(serverId: string, userId: string): boolean {
    const row = this.db
      .prepare('SELECT 1 FROM server_members WHERE server_id = ? AND user_id = ?')
      .get(serverId, userId);
    return Boolean(row);
  }

  getServerMemberIds(serverId: string): string[] {
    const rows = this.db
      .prepare('SELECT user_id FROM server_members WHERE server_id = ?')
      .all(serverId) as { user_id: string }[];
    return rows.map((r) => r.user_id);
  }

  createChannel(params: {
    serverId: string;
    name: string;
    topic?: string;
    type: 'text' | 'voice';
    categoryId?: string | null;
    slowmodeSeconds?: number;
    isStage?: boolean;
    isLocked?: boolean;
  }): Channel {
    const countRow = this.db
      .prepare('SELECT COUNT(*) AS count FROM channels WHERE server_id = ? AND type = ?')
      .get(params.serverId, params.type) as { count: number };
    const id = randomUUID();
    const sanitizedName =
      params.type === 'text'
        ? params.name
            .trim()
            .toLowerCase()
            .replace(/\s+/g, '-')
            .replace(/[^a-z0-9-_]/g, '') || 'channel'
        : params.name.trim() || 'Voice Room';

    this.db
      .prepare(
        `INSERT INTO channels (id, server_id, name, topic, type, position, category_id, slowmode_seconds, is_stage, is_locked, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`
      )
      .run(
        id,
        params.serverId,
        sanitizedName,
        params.topic ?? '',
        params.type,
        countRow.count,
        params.categoryId ?? null,
        Math.max(0, Math.floor(params.slowmodeSeconds ?? 0)),
        params.type === 'voice' && params.isStage ? 1 : 0,
        params.isLocked ? 1 : 0,
        Date.now()
      );

    return this.getChannelById(id)!;
  }

  deleteChannel(channelId: string, actorUserId: string): { serverId: string } | null {
    const channel = this.getChannelById(channelId);
    if (!channel || !channel.serverId) return null;
    if (!this.hasPermission(channel.serverId, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return null;
    this.db.prepare('DELETE FROM channels WHERE id = ?').run(channelId);
    return { serverId: channel.serverId };
  }

  // ---- Server Categories ----

  listCategories(serverId: string): ServerCategory[] {
    const rows = this.db
      .prepare('SELECT * FROM server_categories WHERE server_id = ? ORDER BY position ASC, created_at ASC')
      .all(serverId) as unknown as CategoryRow[];
    return rows.map((r) => this.mapCategory(r));
  }

  private isServerOwner(serverId: string, userId: string): boolean {
    const server = this.getServerById(serverId);
    return Boolean(server && server.ownerId === userId);
  }

  createCategory(serverId: string, name: string, actorUserId: string): ServerCategory | null {
    if (!this.hasPermission(serverId, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return null;
    const countRow = this.db
      .prepare('SELECT COUNT(*) AS count FROM server_categories WHERE server_id = ?')
      .get(serverId) as { count: number };
    const id = randomUUID();
    const trimmed = name.trim();
    if (!trimmed) return null;
    this.db
      .prepare(
        `INSERT INTO server_categories (id, server_id, name, position, created_at)
         VALUES (?, ?, ?, ?, ?)`
      )
      .run(id, serverId, trimmed, countRow.count, Date.now());
    const row = this.db.prepare('SELECT * FROM server_categories WHERE id = ?').get(id) as
      | CategoryRow
      | undefined;
    return row ? this.mapCategory(row) : null;
  }

  renameCategory(categoryId: string, name: string, actorUserId: string): ServerCategory | null {
    const row = this.db.prepare('SELECT * FROM server_categories WHERE id = ?').get(categoryId) as
      | CategoryRow
      | undefined;
    if (!row || !this.hasPermission(row.server_id, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return null;
    const trimmed = name.trim();
    if (!trimmed) return null;
    this.db.prepare('UPDATE server_categories SET name = ? WHERE id = ?').run(trimmed, categoryId);
    const updated = this.db.prepare('SELECT * FROM server_categories WHERE id = ?').get(categoryId) as
      | CategoryRow
      | undefined;
    return updated ? this.mapCategory(updated) : null;
  }

  deleteCategory(categoryId: string, actorUserId: string): string | null {
    const row = this.db.prepare('SELECT * FROM server_categories WHERE id = ?').get(categoryId) as
      | CategoryRow
      | undefined;
    if (!row || !this.hasPermission(row.server_id, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return null;
    // Channels fall back to the uncategorized group at the top of the sidebar
    this.db.prepare('UPDATE channels SET category_id = NULL WHERE category_id = ?').run(categoryId);
    this.db.prepare('DELETE FROM server_categories WHERE id = ?').run(categoryId);
    return row.server_id;
  }

  /**
   * Owner-only channel edit (name/topic/category). Passing categoryId=null
   * moves the channel back to the uncategorized group.
   */
  updateChannel(
    channelId: string,
    actorUserId: string,
    patch: {
      name?: string;
      topic?: string;
      categoryId?: string | null;
      slowmodeSeconds?: number;
      isStage?: boolean;
      isLocked?: boolean;
    }
  ): Channel | null {
    const channel = this.getChannelById(channelId);
    if (!channel || !channel.serverId) return null;
    if (!this.hasPermission(channel.serverId, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return null;

    if (patch.categoryId !== undefined && patch.categoryId !== null) {
      const cat = this.db
        .prepare('SELECT server_id FROM server_categories WHERE id = ?')
        .get(patch.categoryId) as { server_id: string } | undefined;
      if (!cat || cat.server_id !== channel.serverId) return null;
    }

    const name =
      patch.name !== undefined
        ? channel.type === 'text'
          ? patch.name.trim().toLowerCase().replace(/\s+/g, '-').replace(/[^a-z0-9-_]/g, '') || channel.name
          : patch.name.trim() || channel.name
        : channel.name;
    const topic = patch.topic !== undefined ? patch.topic : channel.topic;
    const categoryId = patch.categoryId !== undefined ? patch.categoryId : channel.categoryId;
    const slowmodeSeconds =
      patch.slowmodeSeconds !== undefined
        ? Math.max(0, Math.min(21600, Math.floor(patch.slowmodeSeconds)))
        : channel.slowmodeSeconds;
    const isStage =
      patch.isStage !== undefined ? (channel.type === 'voice' && patch.isStage ? 1 : 0) : channel.isStage ? 1 : 0;
    const isLocked =
      patch.isLocked !== undefined ? (patch.isLocked ? 1 : 0) : channel.isLocked ? 1 : 0;

    this.db
      .prepare(
        'UPDATE channels SET name = ?, topic = ?, category_id = ?, slowmode_seconds = ?, is_stage = ?, is_locked = ? WHERE id = ?'
      )
      .run(name, topic, categoryId, slowmodeSeconds, isStage, isLocked, channelId);
    return this.getChannelById(channelId);
  }

  // ---- Roles & Permissions ----

  private getRoleRow(roleId: string): RoleRow | null {
    const row = this.db.prepare('SELECT * FROM server_roles WHERE id = ?').get(roleId) as
      | RoleRow
      | undefined;
    return row ?? null;
  }

  createRole(
    serverId: string,
    params: { name: string; color?: string; permissions: number },
    actorUserId: string
  ): ServerRole | null {
    if (!this.hasPermission(serverId, actorUserId, PERMISSIONS.MANAGE_SERVER)) return null;
    const name = params.name.trim();
    if (!name) return null;
    const countRow = this.db
      .prepare('SELECT COUNT(*) AS count FROM server_roles WHERE server_id = ?')
      .get(serverId) as { count: number };
    const id = randomUUID();
    this.db
      .prepare(
        `INSERT INTO server_roles (id, server_id, name, color, position, permissions, is_default, created_at)
         VALUES (?, ?, ?, ?, ?, ?, 0, ?)`
      )
      .run(
        id,
        serverId,
        name.slice(0, 32),
        params.color?.trim() || '#99aab5',
        countRow.count,
        params.permissions & ALL_PERMISSIONS,
        Date.now()
      );
    const row = this.getRoleRow(id);
    return row ? this.mapRole(row) : null;
  }

  updateRole(
    roleId: string,
    actorUserId: string,
    patch: { name?: string; color?: string; permissions?: number }
  ): ServerRole | null {
    const row = this.getRoleRow(roleId);
    if (!row) return null;
    if (!this.hasPermission(row.server_id, actorUserId, PERMISSIONS.MANAGE_SERVER)) return null;
    const name = patch.name !== undefined ? patch.name.trim().slice(0, 32) || row.name : row.name;
    const color = patch.color !== undefined ? patch.color.trim() || row.color : row.color;
    const permissions =
      patch.permissions !== undefined ? patch.permissions & ALL_PERMISSIONS : row.permissions;
    this.db
      .prepare('UPDATE server_roles SET name = ?, color = ?, permissions = ? WHERE id = ?')
      .run(name, color, permissions, roleId);
    const updated = this.getRoleRow(roleId);
    return updated ? this.mapRole(updated) : null;
  }

  deleteRole(roleId: string, actorUserId: string): string | null {
    const row = this.getRoleRow(roleId);
    if (!row) return null;
    if (row.is_default) return null;
    if (!this.hasPermission(row.server_id, actorUserId, PERMISSIONS.MANAGE_SERVER)) return null;
    this.db.prepare('DELETE FROM member_roles WHERE role_id = ?').run(roleId);
    this.db.prepare('DELETE FROM channel_permission_overrides WHERE role_id = ?').run(roleId);
    this.db.prepare('DELETE FROM server_roles WHERE id = ?').run(roleId);
    return row.server_id;
  }

  setMemberRoles(serverId: string, targetUserId: string, roleIds: string[], actorUserId: string): boolean {
    if (!this.hasPermission(serverId, actorUserId, PERMISSIONS.MANAGE_SERVER)) return false;
    if (!this.isServerMember(serverId, targetUserId)) return false;
    const valid: string[] = [];
    for (const roleId of roleIds) {
      const role = this.getRoleRow(roleId);
      if (role && role.server_id === serverId && !role.is_default && !valid.includes(roleId)) {
        valid.push(roleId);
      }
    }
    this.db.prepare('DELETE FROM member_roles WHERE server_id = ? AND user_id = ?').run(serverId, targetUserId);
    for (const roleId of valid) {
      this.db
        .prepare('INSERT OR IGNORE INTO member_roles (server_id, user_id, role_id) VALUES (?, ?, ?)')
        .run(serverId, targetUserId, roleId);
    }
    return true;
  }

  /** Set (or clear, when allowed=null) a per-channel permission override for a role. */
  setChannelPermissionOverride(
    channelId: string,
    roleId: string,
    permission: number,
    allowed: boolean | null,
    actorUserId: string
  ): boolean {
    const channel = this.getChannelById(channelId);
    if (!channel?.serverId) return false;
    if (!this.hasPermission(channel.serverId, actorUserId, PERMISSIONS.MANAGE_CHANNELS)) return false;
    const validBits = [1, 2, 4, 8, 16, 32];
    if (!validBits.includes(permission)) return false;
    const role = this.getRoleRow(roleId);
    if (!role || role.server_id !== channel.serverId) return false;
    if (allowed === null) {
      this.db
        .prepare('DELETE FROM channel_permission_overrides WHERE channel_id = ? AND role_id = ? AND permission = ?')
        .run(channelId, roleId, permission);
      return true;
    }
    this.db
      .prepare(
        `INSERT INTO channel_permission_overrides (channel_id, role_id, permission, allowed)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(channel_id, role_id, permission) DO UPDATE SET allowed = excluded.allowed`
      )
      .run(channelId, roleId, permission, allowed ? 1 : 0);
    return true;
  }

  getChannelById(channelId: string): Channel | null {
    const row = this.db.prepare('SELECT * FROM channels WHERE id = ?').get(channelId) as
      | ChannelRow
      | undefined;
    return row ? this.mapChannel(row) : null;
  }

  canAccessChannel(channelId: string, userId: string): boolean {
    const channel = this.getChannelById(channelId);
    if (!channel) return false;
    if (channel.type === 'dm') {
      const row = this.db
        .prepare('SELECT 1 FROM dm_participants WHERE channel_id = ? AND user_id = ?')
        .get(channelId, userId);
      return Boolean(row);
    }
    if (!channel.serverId) return false;
    if (!this.isServerMember(channel.serverId, userId)) return false;
    // Per-channel View permission can hide a channel from specific roles
    return this.hasPermission(channel.serverId, userId, PERMISSIONS.VIEW_CHANNELS, channelId);
  }

  // ---- Messages & Reactions ----

  createMessage(params: {
    channelId: string;
    authorId: string;
    content: string;
    attachments?: Attachment[];
    replyToId?: string | null;
  }): Message {
    const id = randomUUID();
    const now = Date.now();
    this.db
      .prepare(
        `INSERT INTO messages (id, channel_id, author_id, content, attachments_json, reply_to_id, edited_at, created_at)
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?)`
      )
      .run(
        id,
        params.channelId,
        params.authorId,
        params.content,
        JSON.stringify(params.attachments ?? []),
        params.replyToId ?? null,
        now
      );

    return this.getMessageById(id)!;
  }

  getMessageById(messageId: string): Message | null {
    const row = this.db.prepare('SELECT * FROM messages WHERE id = ?').get(messageId) as
      | MessageRow
      | undefined;
    return row ? this.hydrateMessage(row) : null;
  }

  listMessages(channelId: string, limit = 80, beforeTimestamp?: number): Message[] {
    const clampedLimit = Math.min(200, Math.max(1, limit));
    const rows = (
      beforeTimestamp
        ? this.db
            .prepare(
              `SELECT * FROM messages
               WHERE channel_id = ? AND created_at < ?
               ORDER BY created_at DESC LIMIT ?`
            )
            .all(channelId, beforeTimestamp, clampedLimit)
        : this.db
            .prepare(
              `SELECT * FROM messages
               WHERE channel_id = ?
               ORDER BY created_at DESC LIMIT ?`
            )
            .all(channelId, clampedLimit)
    ) as unknown as MessageRow[];

    return rows.reverse().map((r) => this.hydrateMessage(r));
  }

  searchMessages(userId: string, query: string, limit = 25): Message[] {
    const q = query.trim();
    if (!q) return [];
    const channelIds: string[] = [];
    for (const detail of this.listUserServers(userId)) {
      for (const c of detail.channels) {
        if (c.type === 'text') channelIds.push(c.id);
      }
    }
    for (const t of this.listDmThreads(userId)) {
      channelIds.push(t.channelId);
    }
    if (!channelIds.length) return [];
    const escaped = q.replace(/[\\%_]/g, '\\$&');
    const placeholders = channelIds.map(() => '?').join(',');
    const rows = this.db
      .prepare(
        `SELECT * FROM messages
         WHERE channel_id IN (${placeholders}) AND content LIKE ? ESCAPE '\\'
         ORDER BY created_at DESC LIMIT ?`
      )
      .all(
        ...channelIds,
        `%${escaped}%`,
        Math.min(50, Math.max(1, limit))
      ) as unknown as MessageRow[];
    return rows.map((r) => this.hydrateMessage(r));
  }

  editMessage(messageId: string, actorUserId: string, newContent: string): Message | null {
    const row = this.db.prepare('SELECT * FROM messages WHERE id = ?').get(messageId) as
      | MessageRow
      | undefined;
    if (!row || row.author_id !== actorUserId) return null;
    this.db
      .prepare('UPDATE messages SET content = ?, edited_at = ? WHERE id = ?')
      .run(newContent, Date.now(), messageId);
    return this.getMessageById(messageId);
  }

  deleteMessage(messageId: string, actorUserId: string): { channelId: string } | null {
    const row = this.db.prepare('SELECT * FROM messages WHERE id = ?').get(messageId) as
      | MessageRow
      | undefined;
    if (!row) return null;
    const channel = this.getChannelById(row.channel_id);
    const server = channel?.serverId ? this.getServerById(channel.serverId) : null;
    const isOwner = server?.ownerId === actorUserId;
    if (row.author_id !== actorUserId && !isOwner) return null;

    this.db.prepare('DELETE FROM messages WHERE id = ?').run(messageId);
    return { channelId: row.channel_id };
  }

  toggleReaction(messageId: string, userId: string, emoji: string): Message | null {
    const existing = this.db
      .prepare('SELECT 1 FROM reactions WHERE message_id = ? AND user_id = ? AND emoji = ?')
      .get(messageId, userId, emoji);

    if (existing) {
      this.db
        .prepare('DELETE FROM reactions WHERE message_id = ? AND user_id = ? AND emoji = ?')
        .run(messageId, userId, emoji);
    } else {
      this.db
        .prepare('INSERT INTO reactions (message_id, user_id, emoji) VALUES (?, ?, ?)')
        .run(messageId, userId, emoji);
    }

    return this.getMessageById(messageId);
  }

  pinMessage(channelId: string, messageId: string, userId: string): void {
    this.db
      .prepare(
        'INSERT OR IGNORE INTO message_pins (channel_id, message_id, pinned_by, created_at) VALUES (?, ?, ?, ?)'
      )
      .run(channelId, messageId, userId, Date.now());
  }

  unpinMessage(channelId: string, messageId: string): void {
    this.db
      .prepare('DELETE FROM message_pins WHERE channel_id = ? AND message_id = ?')
      .run(channelId, messageId);
  }

  listPinnedMessages(channelId: string): Message[] {
    const rows = this.db
      .prepare(
        `SELECT m.* FROM message_pins p
         JOIN messages m ON m.id = p.message_id
         WHERE p.channel_id = ?
         ORDER BY p.created_at DESC`
      )
      .all(channelId) as unknown as MessageRow[];
    return rows.map((r) => this.hydrateMessage(r));
  }

  private hydrateMessage(row: MessageRow): Message {
    const author = this.getUserById(row.author_id)!;
    let attachments: Attachment[] = [];
    try {
      attachments = JSON.parse(row.attachments_json) as Attachment[];
    } catch {
      attachments = [];
    }

    let replyTo: MessageReplyPreview | null = null;
    if (row.reply_to_id) {
      const parent = this.db
        .prepare(
          `SELECT m.id, m.content, u.display_name
           FROM messages m JOIN users u ON u.id = m.author_id
           WHERE m.id = ?`
        )
        .get(row.reply_to_id) as { id: string; content: string; display_name: string } | undefined;
      if (parent) {
        replyTo = {
          id: parent.id,
          authorName: parent.display_name,
          content: parent.content.slice(0, 140)
        };
      }
    }

    const reactionRows = this.db
      .prepare('SELECT emoji, user_id FROM reactions WHERE message_id = ?')
      .all(row.id) as { emoji: string; user_id: string }[];
    const reactionMap = new Map<string, string[]>();
    for (const r of reactionRows) {
      const list = reactionMap.get(r.emoji) ?? [];
      list.push(r.user_id);
      reactionMap.set(r.emoji, list);
    }
    const reactions: ReactionSummary[] = Array.from(reactionMap.entries()).map(([emoji, userIds]) => ({
      emoji,
      count: userIds.length,
      userIds
    }));

    const pinnedRow = this.db
      .prepare('SELECT 1 FROM message_pins WHERE channel_id = ? AND message_id = ?')
      .get(row.channel_id, row.id) as { '1': number } | undefined;

    return {
      id: row.id,
      channelId: row.channel_id,
      authorId: row.author_id,
      author,
      content: row.content,
      attachments,
      replyToId: row.reply_to_id,
      replyTo,
      reactions,
      editedAt: row.edited_at,
      createdAt: row.created_at,
      pinned: Boolean(pinnedRow)
    };
  }
}
