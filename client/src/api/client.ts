import type {
  Attachment,
  Channel,
  DmThread,
  FriendEntry,
  HostSecuritySettings,
  Message,
  PresenceStatus,
  PublicUser,
  RegistrationPolicy,
  Server,
  ServerCategory,
  ServerDetail,
  ServerRole,
  ServerNetworkInfo,
  VoiceParticipant
} from '@unicorn/shared';

function readStorage(key: string, legacyKey?: string): string | null {
  if (typeof localStorage === 'undefined') return null;
  const val = localStorage.getItem(key);
  if (val !== null) return val;
  return legacyKey ? localStorage.getItem(legacyKey) : null;
}

function writeStorage(key: string, value: string | null, legacyKey?: string): void {
  if (typeof localStorage === 'undefined') return;
  if (value) {
    localStorage.setItem(key, value);
  } else {
    localStorage.removeItem(key);
  }
  if (legacyKey) {
    localStorage.removeItem(legacyKey);
  }
}

export function resolveInitialServerUrl(): string {
  const saved = readStorage('unicorn_server_url', 'nexus_server_url');
  if (saved && saved.trim()) return saved.replace(/\/+$/, '');
  if (typeof window !== 'undefined' && window.location.protocol === 'file:') {
    return 'http://127.0.0.1:3001';
  }
  // In Vite dev or web browser served from server, relative '' works via same-origin / Vite proxy
  return '';
}

export function resolveAssetUrl(serverUrl: string, pathOrUrl: string): string {
  if (!pathOrUrl) return '';
  if (/^https?:\/\//i.test(pathOrUrl) || pathOrUrl.startsWith('data:') || pathOrUrl.startsWith('blob:')) {
    return pathOrUrl;
  }
  const base = serverUrl.replace(/\/+$/, '');
  const rel = pathOrUrl.startsWith('/') ? pathOrUrl : `/${pathOrUrl}`;
  return `${base}${rel}`;
}

export class UnicornApiClient {
  private serverUrl = resolveInitialServerUrl();
  private token: string | null = readStorage('unicorn_token', 'nexus_token');

  getServerUrl(): string {
    return this.serverUrl;
  }

  setServerUrl(url: string): void {
    const clean = url.trim().replace(/\/+$/, '');
    this.serverUrl = clean;
    writeStorage('unicorn_server_url', clean || null, 'nexus_server_url');
  }

  getToken(): string | null {
    return this.token;
  }

  setToken(token: string | null): void {
    this.token = token;
    writeStorage('unicorn_token', token, 'nexus_token');
  }

  private async request<T>(path: string, init: RequestInit = {}): Promise<T> {
    const headers = new Headers(init.headers);
    if (this.token) {
      headers.set('Authorization', `Bearer ${this.token}`);
    }
    if (init.body && !(init.body instanceof FormData) && !headers.has('Content-Type')) {
      headers.set('Content-Type', 'application/json');
    }

    const base = this.serverUrl;
    const res = await fetch(`${base}${path}`, { ...init, headers });
    const text = await res.text();
    let json: unknown = {};
    if (text) {
      try {
        json = JSON.parse(text);
      } catch {
        json = { error: text };
      }
    }
    if (!res.ok) {
      const msg =
        typeof json === 'object' && json !== null && 'error' in json
          ? String((json as { error: unknown }).error)
          : `Request failed (${res.status})`;
      throw new Error(msg);
    }
    return json as T;
  }

  health(overrideUrl?: string): Promise<{ ok: boolean; name: string }> {
    const target = overrideUrl !== undefined ? overrideUrl.trim().replace(/\/+$/, '') : this.serverUrl;
    return fetch(`${target}/api/health`).then(async (r) => {
      if (!r.ok) throw new Error(`Server returned ${r.status}`);
      return r.json();
    });
  }

  setPin(channelId: string, messageId: string, pinned: boolean): Promise<unknown> {
    return this.request(`/channels/${channelId}/messages/${messageId}/pin`, {
      method: pinned ? 'POST' : 'DELETE'
    });
  }

  searchMessages(query: string): Promise<Message[]> {
    return this.request<{ results: Message[] }>(
      `/api/search?q=${encodeURIComponent(query)}`
    ).then((r) => r.results);
  }

  listPins(channelId: string): Promise<Message[]> {
    return this.request<{ pins: Message[] }>(`/channels/${channelId}/pins`).then(
      (r) => r.pins
    );
  }

  updateServer(
    serverId: string,
    patch: { name?: string; iconColor?: string }
  ): Promise<unknown> {
    return this.request(`/api/servers/${serverId}`, {
      method: 'PATCH',
      body: JSON.stringify(patch)
    });
  }

  deleteServer(serverId: string): Promise<unknown> {
    return this.request(`/api/servers/${serverId}`, { method: 'DELETE' });
  }

  getServerInfo(): Promise<ServerNetworkInfo> {
    return this.request('/api/server-info');
  }

  getRegistrationPolicy(overrideUrl?: string): Promise<RegistrationPolicy> {
    const target = overrideUrl !== undefined ? overrideUrl.trim().replace(/\/+$/, '') : this.serverUrl;
    return fetch(`${target}/api/auth/policy`).then(async (r) => {
      if (!r.ok) throw new Error(`Server returned ${r.status}`);
      return r.json();
    });
  }

  getHostSecurity(): Promise<HostSecuritySettings> {
    return this.request('/api/host-security');
  }

  updateHostSecurity(patch: {
    requirePasscode?: boolean;
    regeneratePasscode?: boolean;
    customPasscode?: string;
  }): Promise<HostSecuritySettings> {
    return this.request('/api/host-security', {
      method: 'PATCH',
      body: JSON.stringify(patch)
    });
  }

  register(payload: {
    username: string;
    displayName?: string;
    password: string;
  }): Promise<{ token: string; user: PublicUser }> {
    return this.request('/api/auth/register', {
      method: 'POST',
      body: JSON.stringify(payload)
    });
  }

  login(payload: { username: string; password: string }): Promise<{ token: string; user: PublicUser }> {
    return this.request('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify(payload)
    });
  }

  logout(): Promise<{ ok: boolean }> {
    return this.request('/api/auth/logout', { method: 'POST' });
  }

  me(): Promise<{ user: PublicUser }> {
    return this.request('/api/auth/me');
  }

  updateProfile(payload: {
    displayName?: string;
    statusText?: string;
    presence?: Exclude<PresenceStatus, 'offline'>;
    bannerUrl?: string | null;
  }): Promise<{ user: PublicUser }> {
    return this.request('/api/users/me', {
      method: 'PATCH',
      body: JSON.stringify(payload)
    });
  }

  listFriends(): Promise<{ friends: FriendEntry[] }> {
    return this.request('/api/friends');
  }

  sendFriendRequest(username: string): Promise<{ ok: boolean }> {
    return this.request('/api/friends/request', {
      method: 'POST',
      body: JSON.stringify({ username })
    });
  }

  respondFriendRequest(friendshipId: string, accept: boolean): Promise<{ ok: boolean }> {
    return this.request(`/api/friends/${friendshipId}/respond`, {
      method: 'POST',
      body: JSON.stringify({ accept })
    });
  }

  removeFriend(peerId: string): Promise<{ ok: boolean }> {
    return this.request('/api/friends/remove', {
      method: 'POST',
      body: JSON.stringify({ peerId })
    });
  }

  blockUser(peerId: string): Promise<{ ok: boolean }> {
    return this.request('/api/friends/block', {
      method: 'POST',
      body: JSON.stringify({ peerId })
    });
  }

  unblockUser(peerId: string): Promise<{ ok: boolean }> {
    return this.request('/api/friends/unblock', {
      method: 'POST',
      body: JSON.stringify({ peerId })
    });
  }

  listBlocked(): Promise<{ users: PublicUser[] }> {
    return this.request('/api/friends/blocked');
  }

  listDmThreads(): Promise<{ threads: DmThread[] }> {
    return this.request('/api/dm');
  }

  openDm(peerId: string): Promise<{ channel: Channel; peer: PublicUser }> {
    return this.request('/api/dm/open', {
      method: 'POST',
      body: JSON.stringify({ peerId })
    });
  }

  listServers(): Promise<{
    servers: ServerDetail[];
    voiceStates: Record<string, VoiceParticipant[]>;
  }> {
    return this.request('/api/servers');
  }

  createServer(name: string): Promise<{ detail: ServerDetail }> {
    return this.request('/api/servers', {
      method: 'POST',
      body: JSON.stringify({ name })
    });
  }

  joinServer(inviteCode: string): Promise<{ detail: ServerDetail }> {
    return this.request('/api/servers/join', {
      method: 'POST',
      body: JSON.stringify({ inviteCode })
    });
  }

  addMemberToServer(serverId: string, userId: string): Promise<{ ok: boolean }> {
    return this.request(`/api/servers/${serverId}/members`, {
      method: 'POST',
      body: JSON.stringify({ userId })
    });
  }

  regenerateInvite(serverId: string): Promise<{ server: Server }> {
    return this.request(`/api/servers/${serverId}/invite/regenerate`, {
      method: 'POST'
    });
  }

  createChannel(
    serverId: string,
    payload: {
      name: string;
      topic?: string;
      type: 'text' | 'voice';
      categoryId?: string | null;
      slowmodeSeconds?: number;
      isStage?: boolean;
      isLocked?: boolean;
    }
  ): Promise<{ channel: Channel }> {
    return this.request(`/api/servers/${serverId}/channels`, {
      method: 'POST',
      body: JSON.stringify(payload)
    });
  }

  createCategory(serverId: string, name: string): Promise<{ category: ServerCategory }> {
    return this.request(`/api/servers/${serverId}/categories`, {
      method: 'POST',
      body: JSON.stringify({ name })
    });
  }

  renameCategory(
    serverId: string,
    categoryId: string,
    name: string
  ): Promise<{ category: ServerCategory }> {
    return this.request(`/api/servers/${serverId}/categories/${categoryId}`, {
      method: 'PATCH',
      body: JSON.stringify({ name })
    });
  }

  deleteCategory(serverId: string, categoryId: string): Promise<{ ok: boolean }> {
    return this.request(`/api/servers/${serverId}/categories/${categoryId}`, {
      method: 'DELETE'
    });
  }

  updateChannel(
    channelId: string,
    payload: {
      name?: string;
      topic?: string;
      categoryId?: string | null;
      slowmodeSeconds?: number;
      isStage?: boolean;
      isLocked?: boolean;
    }
  ): Promise<{ channel: Channel }> {
    return this.request(`/api/channels/${channelId}`, {
      method: 'PATCH',
      body: JSON.stringify(payload)
    });
  }

  createRole(
    serverId: string,
    payload: { name: string; color?: string; permissions: number }
  ): Promise<{ role: ServerRole }> {
    return this.request(`/api/servers/${serverId}/roles`, {
      method: 'POST',
      body: JSON.stringify(payload)
    });
  }

  updateRole(
    serverId: string,
    roleId: string,
    payload: { name?: string; color?: string; permissions?: number }
  ): Promise<{ role: ServerRole }> {
    return this.request(`/api/servers/${serverId}/roles/${roleId}`, {
      method: 'PATCH',
      body: JSON.stringify(payload)
    });
  }

  deleteRole(serverId: string, roleId: string): Promise<{ ok: boolean }> {
    return this.request(`/api/servers/${serverId}/roles/${roleId}`, {
      method: 'DELETE'
    });
  }

  setMemberRoles(serverId: string, userId: string, roleIds: string[]): Promise<{ ok: boolean }> {
    return this.request(`/api/servers/${serverId}/members/${userId}/roles`, {
      method: 'POST',
      body: JSON.stringify({ roleIds })
    });
  }

  setChannelPermission(
    channelId: string,
    payload: { roleId: string; permission: number; allowed: boolean | null }
  ): Promise<{ ok: boolean }> {
    return this.request(`/api/channels/${channelId}/permissions`, {
      method: 'PUT',
      body: JSON.stringify(payload)
    });
  }

  deleteChannel(channelId: string): Promise<{ ok: boolean }> {
    return this.request(`/api/channels/${channelId}`, {
      method: 'DELETE'
    });
  }

  listMessages(channelId: string, before?: number): Promise<{ messages: Message[] }> {
    const qs = before ? `?before=${before}` : '';
    return this.request(`/api/channels/${channelId}/messages${qs}`);
  }

  uploadFile(file: File): Promise<{ attachment: Attachment }> {
    const form = new FormData();
    form.append('file', file);
    return this.request('/api/upload', {
      method: 'POST',
      body: form
    });
  }
}

export const api = new UnicornApiClient();
