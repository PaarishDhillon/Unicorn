import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import WebSocket from 'ws';
import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import { createUnicornApp } from './app.js';

test('Unicorn server REST + DB + rooms integration', async (t) => {
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'unicorn-test-'));
  const unicorn = createUnicornApp({
    port: 0,
    host: '127.0.0.1',
    dbPath: path.join(tempDir, 'test.db'),
    uploadDir: path.join(tempDir, 'uploads')
  });

  const port = await unicorn.start();
  const baseUrl = `http://127.0.0.1:${port}/api`;

  t.after(async () => {
    await unicorn.close();
    fs.rmSync(tempDir, { recursive: true, force: true });
  });

  // 1. Register host user (first user needs no passcode)
  const regHostRes = await fetch(`${baseUrl}/auth/register`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username: 'hostuser', displayName: 'Host', password: 'password123' })
  });
  assert.equal(regHostRes.status, 201);
  const hostData = (await regHostRes.json()) as { token: string; user: { id: string } };
  assert.ok(hostData.token);

  // 2. Registration is open — no passcode gate; new accounts start server-less
  const regStrangerRes = await fetch(`${baseUrl}/auth/register`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username: 'stranger', displayName: 'Stranger', password: 'password123' })
  });
  assert.equal(regStrangerRes.status, 201);
  const strangerAccount = (await regStrangerRes.json()) as { token: string; user: { id: string } };
  assert.ok(strangerAccount.token);

  // Fetch host security (passcode gate removed — defaults off) and register friend1
  const secRes = await fetch(`${baseUrl}/host-security`, {
    headers: { Authorization: `Bearer ${hostData.token}` }
  });
  assert.equal(secRes.status, 200);
  const secJson = (await secRes.json()) as {
    isHost: boolean;
    requirePasscode: boolean;
    joinPasscode: string;
  };
  assert.equal(secJson.isHost, true);
  assert.equal(secJson.requirePasscode, false);
  assert.ok(secJson.joinPasscode.length >= 4);

  const regFriendRes = await fetch(`${baseUrl}/auth/register`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      username: 'friend1',
      displayName: 'Friend One',
      password: 'password123'
    })
  });
  assert.equal(regFriendRes.status, 201);
  const friendData = (await regFriendRes.json()) as { token: string; user: { id: string } };

  // 3. New accounts start with NO servers (no auto-join); host's lounge has starter channels
  const friendServersRes = await fetch(`${baseUrl}/servers`, {
    headers: { Authorization: `Bearer ${friendData.token}` }
  });
  const friendServersJson = (await friendServersRes.json()) as { servers: unknown[] };
  assert.equal(friendServersJson.servers.length, 0);

  const serversRes = await fetch(`${baseUrl}/servers`, {
    headers: { Authorization: `Bearer ${hostData.token}` }
  });
  assert.equal(serversRes.status, 200);
  const serversJson = (await serversRes.json()) as {
    servers: { server: { id: string; name: string }; channels: { id: string; type: string }[] }[];
  };
  assert.equal(serversJson.servers.length, 1);
  assert.equal(serversJson.servers[0].server.name, 'Unicorn Lounge');
  const textChannel = serversJson.servers[0].channels.find((c) => c.type === 'text');
  const voiceChannel = serversJson.servers[0].channels.find((c) => c.type === 'voice');
  assert.ok(textChannel && voiceChannel);

  // 4. Friend request & accept + DM
  const reqFriendRes = await fetch(`${baseUrl}/friends/request`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${hostData.token}`
    },
    body: JSON.stringify({ username: 'friend1' })
  });
  assert.equal(reqFriendRes.status, 200);

  const listFriendsRes = await fetch(`${baseUrl}/friends`, {
    headers: { Authorization: `Bearer ${friendData.token}` }
  });
  const listFriendsJson = (await listFriendsRes.json()) as {
    friends: { id: string; status: string }[];
  };
  assert.equal(listFriendsJson.friends.length, 1);
  assert.equal(listFriendsJson.friends[0].status, 'pending_incoming');

  const acceptRes = await fetch(`${baseUrl}/friends/${listFriendsJson.friends[0].id}/respond`, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      Authorization: `Bearer ${friendData.token}`
    },
    body: JSON.stringify({ accept: true })
  });
  assert.equal(acceptRes.status, 200);

  // 5. DB message + reaction + reply
  const msg1 = unicorn.db.createMessage({
    channelId: textChannel.id,
    authorId: hostData.user.id,
    content: 'Testing 60fps stream room!'
  });
  const msg2 = unicorn.db.createMessage({
    channelId: textChannel.id,
    authorId: friendData.user.id,
    content: 'Joining now',
    replyToId: msg1.id
  });
  assert.equal(msg2.replyTo?.id, msg1.id);
  const reacted = unicorn.db.toggleReaction(msg1.id, friendData.user.id, '🔥');
  assert.equal(reacted?.reactions[0]?.count, 1);

  // 6. Voice & 60FPS stream state manager
  const hostPublic = unicorn.db.getUserById(hostData.user.id)!;
  const friendPublic = unicorn.db.getUserById(friendData.user.id)!;
  unicorn.rooms.joinVoiceChannel(voiceChannel.id, hostPublic);
  unicorn.rooms.joinVoiceChannel(voiceChannel.id, friendPublic);

  const streamMeta = unicorn.rooms.startStream(hostPublic.id, {
    resolution: 'source',
    fps: 60,
    maxBitrateKbps: 25000,
    codec: 'H264',
    degradationPreference: 'maintain-framerate',
    includeSystemAudio: true,
    sourceName: 'Game Window',
    actualWidth: 2560,
    actualHeight: 1440
  });
  assert.equal(streamMeta?.fps, 60);
  assert.equal(streamMeta?.resolution, 'source');
  assert.equal(streamMeta?.kind, 'screen');

  const cameraMeta = unicorn.rooms.startStream(hostPublic.id, {
    kind: 'camera',
    resolution: '720p',
    fps: 30,
    maxBitrateKbps: 2500,
    codec: 'H264',
    degradationPreference: 'maintain-framerate',
    includeSystemAudio: false,
    sourceName: 'Camera'
  });
  assert.equal(cameraMeta?.kind, 'camera');

  const watched = unicorn.rooms.addStreamWatcher(voiceChannel.id, hostPublic.id, friendPublic.id);
  assert.equal(watched?.watcherCount, 1);

  // 7. Friends-only access control: DMs, blocking, remove-friend
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const call = async (method: string, urlPath: string, token?: string, body?: unknown) => {
    const res = await fetch(`${baseUrl}${urlPath}`, {
      method,
      headers: {
        'Content-Type': 'application/json',
        ...(token ? { Authorization: `Bearer ${token}` } : {})
      },
      body: body ? JSON.stringify(body) : undefined
    });
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const json: any = await res.json().catch(() => ({}));
    return { status: res.status, json };
  };

  // Register a second non-host user with the invite passcode
  const regOutsider = await call('POST', '/auth/register', undefined, {
    username: 'outsider',
    displayName: 'Outsider',
    password: 'password123',
    passcode: secJson.joinPasscode
  });
  assert.equal(regOutsider.status, 201);
  const outsider = regOutsider.json as { token: string; user: { id: string } };

  // Holding an account is not enough: no DM with host while not friends
  const deniedDm = await call('POST', '/dm/open', outsider.token, { peerId: hostData.user.id });
  assert.equal(deniedDm.status, 403);

  // A pending request is not friendship yet — DMs stay closed
  const sentReq = await call('POST', '/friends/request', outsider.token, { username: 'hostuser' });
  assert.equal(sentReq.status, 200);
  const pendingDm = await call('POST', '/dm/open', outsider.token, { peerId: hostData.user.id });
  assert.equal(pendingDm.status, 403);

  // Host accepts -> DM opens
  const hostFriends = await call('GET', '/friends', hostData.token);
  const incoming = (hostFriends.json.friends as { id: string; status: string }[]).find(
    (f) => f.status === 'pending_incoming'
  );
  assert.ok(incoming);
  const acceptOutsider = await call(
    'POST',
    `/friends/${incoming!.id}/respond`,
    hostData.token,
    { accept: true }
  );
  assert.equal(acceptOutsider.status, 200);
  const okDm = await call('POST', '/dm/open', outsider.token, { peerId: hostData.user.id });
  assert.equal(okDm.status, 200);

  // Outsider never joined the voice channel -> cannot watch the host stream
  assert.equal(unicorn.rooms.addStreamWatcher(voiceChannel.id, hostPublic.id, outsider.user.id), null);

  // Block: friendship dropped; DM and friend requests both cut off
  const blockRes = await call('POST', '/friends/block', hostData.token, { peerId: outsider.user.id });
  assert.equal(blockRes.status, 200);
  const blockedDm = await call('POST', '/dm/open', outsider.token, { peerId: hostData.user.id });
  assert.equal(blockedDm.status, 403);
  const blockedReq = await call('POST', '/friends/request', outsider.token, { username: 'hostuser' });
  assert.equal(blockedReq.status, 400);

  // Blocked list shows the user; unblocking restores the ability to request
  const blockedList = await call('GET', '/friends/blocked', hostData.token);
  assert.equal(blockedList.status, 200);
  assert.ok((blockedList.json.users as { id: string }[]).some((u) => u.id === outsider.user.id));
  const unblockRes = await call('POST', '/friends/unblock', hostData.token, {
    peerId: outsider.user.id
  });
  assert.equal(unblockRes.status, 200);
  const reReq = await call('POST', '/friends/request', outsider.token, { username: 'hostuser' });
  assert.equal(reReq.status, 200);

  // Removing a friend revokes DM access again
  const removeRes = await call('POST', '/friends/remove', hostData.token, {
    peerId: friendData.user.id
  });
  assert.equal(removeRes.status, 200);
  const revokedDm = await call('POST', '/dm/open', friendData.token, { peerId: hostData.user.id });
  assert.equal(revokedDm.status, 403);

  // 8. Categories: owner creates, channel lands in it, delete uncategorizes
  const starterServerId = serversJson.servers[0].server.id;
  const catRes = await call('POST', `/servers/${starterServerId}/categories`, hostData.token, {
    name: 'Game Night'
  });
  assert.equal(catRes.status, 201);
  const catId = catRes.json.category.id as string;
  assert.ok(catId);

  const chRes = await call('POST', `/servers/${starterServerId}/channels`, hostData.token, {
    name: 'ranked-queue',
    type: 'text',
    categoryId: catId
  });
  assert.equal(chRes.status, 201);
  assert.equal(chRes.json.channel.categoryId, catId);

  // Non-owner cannot create categories
  const outsiderCat = await call('POST', `/servers/${starterServerId}/categories`, outsider.token, {
    name: 'Nope'
  });
  assert.equal(outsiderCat.status, 403);

  // Deleting the category keeps the channel, now uncategorized
  const delCat = await call('DELETE', `/servers/${starterServerId}/categories/${catId}`, hostData.token);
  assert.equal(delCat.status, 200);
  const afterServers = await call('GET', '/servers', hostData.token);
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const moved = (afterServers.json.servers[0].channels as any[]).find(
    (c) => c.id === chRes.json.channel.id
  );
  assert.ok(moved);
  assert.equal(moved.categoryId, null);

  // 9. Slowmode: rooms slot gate + owner-only persistence via PATCH
  assert.equal(unicorn.rooms.consumeSlowmodeSlot(hostPublic.id, textChannel.id, 0), 0);
  assert.equal(unicorn.rooms.consumeSlowmodeSlot(friendData.user.id, textChannel.id, 30), 0);
  const blockedFor = unicorn.rooms.consumeSlowmodeSlot(friendData.user.id, textChannel.id, 30);
  assert.ok(blockedFor > 0 && blockedFor <= 30);

  const patchSlow = await call('PATCH', `/channels/${textChannel.id}`, hostData.token, {
    slowmodeSeconds: 30
  });
  assert.equal(patchSlow.status, 200);
  assert.equal(patchSlow.json.channel.slowmodeSeconds, 30);

  const patchSlowDenied = await call('PATCH', `/channels/${textChannel.id}`, outsider.token, {
    slowmodeSeconds: 0
  });
  assert.equal(patchSlowDenied.status, 403);

  // 10. Profile banner persists through PATCH /users/me
  const bannerRes = await call('PATCH', '/users/me', hostData.token, {
    bannerUrl: '/uploads/test-banner.png'
  });
  assert.equal(bannerRes.status, 200);
  assert.equal(bannerRes.json.user.bannerUrl, '/uploads/test-banner.png');
  const meRes = await call('GET', '/auth/me', hostData.token);
  assert.equal(meRes.status, 200);
  assert.equal(meRes.json.user.bannerUrl, '/uploads/test-banner.png');

  // 11. Auto-idle presence + DND call screening
  assert.equal(unicorn.rooms.isUserIdle('never-seen-user'), true);
  unicorn.rooms.addUserSocket(hostData.user.id, 'test-socket-1');
  unicorn.rooms.touchUserActivity(hostData.user.id, Date.now() - 6 * 60 * 1000);
  assert.equal(unicorn.rooms.isUserIdle(hostData.user.id), true);
  const idleMe = await call('GET', '/auth/me', hostData.token);
  assert.equal(idleMe.json.user.presence, 'idle');
  unicorn.rooms.touchUserActivity(hostData.user.id);
  const activeMe = await call('GET', '/auth/me', hostData.token);
  assert.equal(activeMe.json.user.presence, 'online');
  unicorn.rooms.removeUserSocket(hostData.user.id, 'test-socket-1');

  // DND: accept outsider friendship (pending from section 7), set DND,
  // then a real socket call:ring must be refused without ringing
  const hostFriends2 = await call('GET', '/friends', hostData.token);
  const incoming2 = (hostFriends2.json.friends as { id: string; status: string }[]).find(
    (f) => f.status === 'pending_incoming'
  );
  assert.ok(incoming2);
  const accept2 = await call('POST', `/friends/${incoming2!.id}/respond`, hostData.token, {
    accept: true
  });
  assert.equal(accept2.status, 200);
  const dndPatch = await call('PATCH', '/users/me', outsider.token, { presence: 'dnd' });
  assert.equal(dndPatch.status, 200);
  const dmForCall = await call('POST', '/dm/open', hostData.token, { peerId: outsider.user.id });
  assert.equal(dmForCall.status, 200);

  const { io: ioClient } = await import('socket.io-client');
  const hostSocket = ioClient(`http://127.0.0.1:${port}`, {
    auth: { token: hostData.token },
    transports: ['websocket']
  });
  try {
    await new Promise<void>((resolve, reject) => {
      hostSocket.on('connect', () => resolve());
      hostSocket.on('connect_error', (err: Error) => reject(err));
    });
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const ringRes: any = await hostSocket
      .timeout(5000)
      .emitWithAck('call:ring', { channelId: dmForCall.json.channel.id, calleeId: outsider.user.id });
    assert.equal(ringRes.ok, false);
    assert.match(String(ringRes.error), /Do Not Disturb/);
  } finally {
    hostSocket.disconnect();
  }
  const backOnline = await call('PATCH', '/users/me', outsider.token, { presence: 'online' });
  assert.equal(backOnline.status, 200);

  // 12. Stage channels: create/patch + rooms audience enforcement
  const stageRes = await call('POST', `/servers/${starterServerId}/channels`, hostData.token, {
    name: 'Town Hall',
    type: 'voice',
    isStage: true
  });
  assert.equal(stageRes.status, 201);
  assert.equal(stageRes.json.channel.isStage, true);
  const stageId = stageRes.json.channel.id as string;

  const outsiderPublic = unicorn.db.getUserById(outsider.user.id)!;
  const joinedStage = unicorn.rooms.joinVoiceChannel(stageId, outsiderPublic, {
    stageRole: 'audience'
  });
  assert.equal(joinedStage.participant.stageRole, 'audience');
  const forcedMuted = unicorn.rooms.updateVoiceState(outsider.user.id, {
    muted: false,
    deafened: false,
    speaking: true
  });
  assert.equal(forcedMuted?.muted, true);
  assert.equal(forcedMuted?.speaking, false);

  const promoted = unicorn.rooms.setStageSpeaker(stageId, outsider.user.id, true);
  assert.equal(promoted?.stageRole, 'speaker');
  assert.equal(unicorn.rooms.isStageSpeaker(stageId, outsider.user.id), true);
  const unmuted = unicorn.rooms.updateVoiceState(outsider.user.id, {
    muted: false,
    deafened: false,
    speaking: true
  });
  assert.equal(unmuted?.muted, false);
  assert.equal(unmuted?.speaking, true);

  // 13. Roles & permissions: default role, lock-down, deny/allow overrides
  // Permission bits: VIEW=1 SEND=2 CONNECT=4 STREAM=8 MANAGE_CHANNELS=16 MANAGE_SERVER=32
  const serversWithRoles = await call('GET', '/servers', hostData.token);
  const allRoles = serversWithRoles.json.servers[0].roles as {
    id: string;
    name: string;
    isDefault: boolean;
    permissions: number;
  }[];
  const everyone = allRoles.find((r) => r.isDefault);
  assert.ok(everyone);
  // Default role = VIEW|SEND|CONNECT|STREAM (15); management stays owner-only
  assert.equal(everyone!.permissions, 15);

  const roleRes = await call('POST', `/servers/${starterServerId}/roles`, hostData.token, {
    name: 'Quiet',
    color: '#f0b232',
    permissions: 1 | 4 | 8 // VIEW | CONNECT | STREAM (no SEND)
  });
  assert.equal(roleRes.status, 201);
  const quietRoleId = roleRes.json.role.id as string;
  // Outsider is an accepted friend (section 11) but no longer auto-joins
  // servers — host adds them via the friend-invite endpoint first
  const addOutsider = await call('POST', `/servers/${starterServerId}/members`, hostData.token, {
    userId: outsider.user.id
  });
  assert.equal(addOutsider.status, 200);
  const assignRes = await call(
    'POST',
    `/servers/${starterServerId}/members/${outsider.user.id}/roles`,
    hostData.token,
    { roleIds: [quietRoleId] }
  );
  assert.equal(assignRes.status, 200);

  // Lock Everyone down to VIEW|CONNECT|STREAM (13): no SEND, no management
  const everyoneUpdate = await call(
    'PATCH',
    `/servers/${starterServerId}/roles/${everyone!.id}`,
    hostData.token,
    { permissions: 13 }
  );
  assert.equal(everyoneUpdate.status, 200);
  assert.equal(unicorn.db.hasPermission(starterServerId, outsider.user.id, 2), false);

  // Channel override: allow SEND for Quiet in the text channel (allow beats missing base)
  const ovRes = await call('PUT', `/channels/${textChannel.id}/permissions`, hostData.token, {
    roleId: quietRoleId,
    permission: 2,
    allowed: true
  });
  assert.equal(ovRes.status, 200);
  assert.equal(unicorn.db.hasPermission(starterServerId, outsider.user.id, 2, textChannel.id), true);

  // Deny VIEW for Everyone in the voice channel: outsider loses access, owner keeps it
  const denyView = await call('PUT', `/channels/${voiceChannel.id}/permissions`, hostData.token, {
    roleId: everyone!.id,
    permission: 1,
    allowed: false
  });
  assert.equal(denyView.status, 200);
  assert.equal(unicorn.db.canAccessChannel(voiceChannel.id, outsider.user.id), false);
  assert.equal(unicorn.db.canAccessChannel(voiceChannel.id, hostData.user.id), true);

  // Non-managers cannot create channels or roles; default role is undeletable
  const badChannel = await call('POST', `/servers/${starterServerId}/channels`, outsider.token, {
    name: 'nope',
    type: 'text'
  });
  assert.equal(badChannel.status, 403);
  const badRole = await call('POST', `/servers/${starterServerId}/roles`, outsider.token, {
    name: 'Nope',
    permissions: 63
  });
  assert.equal(badRole.status, 403);
  const delEveryone = await call(
    'DELETE',
    `/servers/${starterServerId}/roles/${everyone!.id}`,
    hostData.token
  );
  assert.equal(delEveryone.status, 403);

  // 14. Google OAuth (stubbed Google endpoints) + auth rate limiting
  delete process.env.GOOGLE_CLIENT_ID;
  delete process.env.GOOGLE_CLIENT_SECRET;
  const policyOff = await call('GET', '/auth/policy');
  assert.equal(policyOff.json.googleEnabled, false);
  const googleOff = await fetch(`${baseUrl}/auth/google`, { redirect: 'manual' });
  assert.equal(googleOff.status, 503);

  // Public mode: host disables the invite-passcode gate for new sign-ups
  const publicMode = await call('PATCH', '/host-security', hostData.token, {
    requirePasscode: false
  });
  assert.equal(publicMode.status, 200);

  const stubGoogle = http.createServer((req, res) => {
    if (req.url === '/token' && req.method === 'POST') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ access_token: 'stub-access-token' }));
      return;
    }
    if (req.url === '/userinfo') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(
        JSON.stringify({
          sub: 'google-sub-123',
          email: 'google.user@gmail.com',
          email_verified: true,
          name: 'Google User',
          picture: 'https://example.com/avatar.png'
        })
      );
      return;
    }
    res.writeHead(404);
    res.end();
  });
  await new Promise<void>((resolve) => stubGoogle.listen(0, '127.0.0.1', () => resolve()));
  const stubPort = (stubGoogle.address() as import('node:net').AddressInfo).port;
  const origin = baseUrl.replace(/\/api$/, '');
  process.env.GOOGLE_CLIENT_ID = 'test-client-id';
  process.env.GOOGLE_CLIENT_SECRET = 'test-client-secret';
  process.env.GOOGLE_TOKEN_URL = `http://127.0.0.1:${stubPort}/token`;
  process.env.GOOGLE_USERINFO_URL = `http://127.0.0.1:${stubPort}/userinfo`;
  process.env.GOOGLE_REDIRECT_URI = `${origin}/api/auth/google/callback`;
  try {
    const policyOn = await call('GET', '/auth/policy');
    assert.equal(policyOn.json.googleEnabled, true);

    async function googleLogin(): Promise<string> {
      const start = await fetch(`${baseUrl}/auth/google`, { redirect: 'manual' });
      assert.equal(start.status, 302);
      const state = new URL(start.headers.get('location')!).searchParams.get('state');
      assert.ok(state);
      const cb = await fetch(
        `${origin}/api/auth/google/callback?code=stub-code&state=${state}`,
        { redirect: 'manual' }
      );
      assert.equal(cb.status, 302);
      const token = new URL(cb.headers.get('location')!).searchParams.get('auth_token');
      assert.ok(token);
      return token!;
    }

    const gToken1 = await googleLogin();
    const gMe = await call('GET', '/auth/me', gToken1);
    assert.equal(gMe.status, 200);
    assert.equal(gMe.json.user.username, 'google.user');
    assert.equal(gMe.json.user.avatarUrl, 'https://example.com/avatar.png');

    // Second Google login resolves to the same account (no duplicate)
    const gToken2 = await googleLogin();
    const gMe2 = await call('GET', '/auth/me', gToken2);
    assert.equal(gMe2.json.user.id, gMe.json.user.id);

    // Bad state is rejected back to the client with an error
    const badCb = await fetch(`${origin}/api/auth/google/callback?code=x&state=bogus`, {
      redirect: 'manual'
    });
    assert.equal(badCb.status, 302);
    assert.match(badCb.headers.get('location') ?? '', /auth_error=/);
  } finally {
    stubGoogle.close();
    delete process.env.GOOGLE_CLIENT_ID;
    delete process.env.GOOGLE_CLIENT_SECRET;
    delete process.env.GOOGLE_TOKEN_URL;
    delete process.env.GOOGLE_USERINFO_URL;
    delete process.env.GOOGLE_REDIRECT_URI;
  }

  // Auth rate limiting: a burst of bad logins eventually gets HTTP 429
  let sawRateLimit = false;
  for (let i = 0; i < 40; i++) {
    const r = await call('POST', '/auth/login', undefined, {
      username: 'hostuser',
      password: 'wrong-password'
    });
    if (r.status === 429) {
      sawRateLimit = true;
      break;
    }
  }
  assert.equal(sawRateLimit, true);

  // 15. Friend request by display name (friend1 was removed in section 7;
  // host's display name is 'Host', username is 'hostuser')
  const byDisplayReq = await call('POST', '/friends/request', friendData.token, {
    username: 'Host'
  });
  assert.equal(byDisplayReq.status, 200);
  const hostFriends3 = await call('GET', '/friends', hostData.token);
  assert.ok(
    (
      hostFriends3.json.friends as { status: string; user: { id: string } }[]
    ).some((f) => f.status === 'pending_incoming' && f.user.id === friendData.user.id)
  );

  // 16. Invite-to-server: friends only + manager-gated; no auto-join for new accounts
  // Host cannot add the stranger before they are friends (and stranger has no servers yet)
  const strangerServers0 = await call('GET', '/servers', strangerAccount.token);
  assert.equal(strangerServers0.json.servers.length, 0);
  const addStrangerEarly = await call('POST', `/servers/${starterServerId}/members`, hostData.token, {
    userId: strangerAccount.user.id
  });
  assert.equal(addStrangerEarly.status, 403);

  // Stranger sends a friend request; host accepts
  const strangerReq = await call('POST', '/friends/request', strangerAccount.token, {
    username: 'hostuser'
  });
  assert.equal(strangerReq.status, 200);
  const hostInbox = await call('GET', '/friends', hostData.token);
  const strangerIncoming = (
    hostInbox.json.friends as { id: string; status: string; user: { id: string } }[]
  ).find((f) => f.status === 'pending_incoming' && f.user.id === strangerAccount.user.id);
  assert.ok(strangerIncoming);
  const acceptStranger = await call(
    'POST',
    `/friends/${strangerIncoming!.id}/respond`,
    hostData.token,
    { accept: true }
  );
  assert.equal(acceptStranger.status, 200);

  // Now the host can add their friend directly; stranger gains the lounge
  const addStranger = await call('POST', `/servers/${starterServerId}/members`, hostData.token, {
    userId: strangerAccount.user.id
  });
  assert.equal(addStranger.status, 200);
  const strangerServers = await call('GET', '/servers', strangerAccount.token);
  assert.ok(
    (strangerServers.json.servers as { server: { id: string } }[]).some(
      (s) => s.server.id === starterServerId
    )
  );

  // A non-manager cannot add members, even to a friend
  const badAdd = await call('POST', `/servers/${starterServerId}/members`, friendData.token, {
    userId: strangerAccount.user.id
  });
  assert.equal(badAdd.status, 403);

  // 17. Locked channels + drag-move permission gates (real sockets)
  const lockedVoiceRes = await call('POST', `/servers/${starterServerId}/channels`, hostData.token, {
    name: 'Staff Only',
    type: 'voice',
    isLocked: true
  });
  assert.equal(lockedVoiceRes.status, 201);
  assert.equal(lockedVoiceRes.json.channel.isLocked, true);
  const lockedVoiceId = lockedVoiceRes.json.channel.id as string;

  const lockedTextRes = await call('POST', `/servers/${starterServerId}/channels`, hostData.token, {
    name: 'announcements',
    type: 'text',
    isLocked: true
  });
  assert.equal(lockedTextRes.status, 201);
  const lockedTextId = lockedTextRes.json.channel.id as string;

  const loungeBRes = await call('POST', `/servers/${starterServerId}/channels`, hostData.token, {
    name: 'Lounge B',
    type: 'voice'
  });
  assert.equal(loungeBRes.status, 201);
  const loungeBId = loungeBRes.json.channel.id as string;

  async function connectSocket(token: string) {
    const s = ioClient(`http://127.0.0.1:${port}`, {
      auth: { token },
      transports: ['websocket']
    });
    await new Promise<void>((resolve, reject) => {
      s.on('connect', () => resolve());
      s.on('connect_error', (err: Error) => reject(err));
    });
    return s;
  }

  const outsiderSocket = await connectSocket(outsider.token);
  const hostSocket2 = await connectSocket(hostData.token);
  const friendSocket = await connectSocket(friendData.token);
  try {
    // Member cannot join a locked voice channel; the owner can
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const joinLocked: any = await outsiderSocket.timeout(5000).emitWithAck('voice:join', lockedVoiceId);
    assert.equal(joinLocked.ok, false);
    assert.match(String(joinLocked.error), /locked/i);

    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const joinLockedOwner: any = await hostSocket2.timeout(5000).emitWithAck('voice:join', lockedVoiceId);
    assert.equal(joinLockedOwner.ok, true);

    // Member cannot send in a locked text channel
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const sendLocked: any = await outsiderSocket.timeout(5000).emitWithAck('message:send', {
      channelId: lockedTextId,
      content: 'hello?'
    });
    assert.equal(sendLocked.ok, false);
    assert.match(String(sendLocked.error), /locked/i);

    // Move flow: outsider joins an open voice channel first
    // (the starter voice channel has a View deny from section 13, so use Lounge B)
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const joinOpen: any = await outsiderSocket.timeout(5000).emitWithAck('voice:join', loungeBId);
    assert.equal(joinOpen.ok, true);

    // Moving them into the locked channel is refused (target lacks Manage Channels)
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const moveToLocked: any = await hostSocket2.timeout(5000).emitWithAck('voice:move', {
      targetUserId: outsider.user.id,
      toChannelId: lockedVoiceId
    });
    assert.equal(moveToLocked.ok, false);
    assert.match(String(moveToLocked.error), /locked/i);

    // Moving them to an open channel succeeds and notifies their client
    const movedPromise = new Promise<{ channelId: string }>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('voice:moved not received')), 3000);
      outsiderSocket.once('voice:moved', (p: { channelId: string }) => {
        clearTimeout(timer);
        resolve(p);
      });
    });
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const moveOk: any = await hostSocket2.timeout(5000).emitWithAck('voice:move', {
      targetUserId: outsider.user.id,
      toChannelId: voiceChannel.id
    });
    assert.equal(moveOk.ok, true);
    const movedEvent = await movedPromise;
    assert.equal(movedEvent.channelId, voiceChannel.id);

    // A member without Move Members cannot move anyone
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const moveDenied: any = await friendSocket.timeout(5000).emitWithAck('voice:move', {
      targetUserId: outsider.user.id,
      toChannelId: voiceChannel.id
    });
    assert.equal(moveDenied.ok, false);
    assert.match(String(moveDenied.error), /Move Members/);
  } finally {
    outsiderSocket.disconnect();
    hostSocket2.disconnect();
    friendSocket.disconnect();
  }

  // 18. Plain WebSocket transport: chat send/receive + typing across clients
  async function wsConnect(token: string): Promise<WebSocket> {
    const ws = new WebSocket(`${origin}/ws?token=${token}`);
    await new Promise<void>((resolve, reject) => {
      ws.once('open', () => resolve());
      ws.once('error', reject);
    });
    return ws;
  }
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  function wsNextEvent(ws: WebSocket, event: string, timeoutMs = 4000): Promise<any> {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        ws.off('message', onMsg);
        reject(new Error(`timed out waiting for ${event}`));
      }, timeoutMs);
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const onMsg = (data: any) => {
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        const frame: any = JSON.parse(data.toString());
        if (frame.event === event) {
          clearTimeout(timer);
          ws.off('message', onMsg);
          resolve(frame.payload);
        }
      };
      ws.on('message', onMsg);
    });
  }
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  function wsRequest(ws: WebSocket, event: string, payload: unknown, ackId: string): Promise<any> {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        ws.off('message', onMsg);
        reject(new Error('ack timeout'));
      }, 4000);
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const onMsg = (data: any) => {
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        const frame: any = JSON.parse(data.toString());
        if (frame.event === '__ack' && frame.ackId === ackId) {
          clearTimeout(timer);
          ws.off('message', onMsg);
          resolve(frame.payload);
        }
      };
      ws.on('message', onMsg);
      ws.send(JSON.stringify({ event, payload, ackId }));
    });
  }

  const hostWs = await wsConnect(hostData.token);
  const outsiderWs = await wsConnect(outsider.token);
  try {
    hostWs.send(JSON.stringify({ event: 'channel:join', payload: textChannel.id }));
    outsiderWs.send(JSON.stringify({ event: 'channel:join', payload: textChannel.id }));
    // Let both joins land server-side before sending (avoids a join/send race)
    await new Promise((resolve) => setTimeout(resolve, 200));

    const receivedPromise = wsNextEvent(outsiderWs, 'message:new');
    const ackRes = await wsRequest(
      hostWs,
      'message:send',
      { channelId: textChannel.id, content: 'hello from websocket' },
      'ack-1'
    );
    assert.equal(ackRes.ok, true);
    assert.equal(ackRes.message.content, 'hello from websocket');
    const received = await receivedPromise;
    assert.equal(received.content, 'hello from websocket');
    assert.equal(received.author.username, 'hostuser');

    const typingPromise = wsNextEvent(outsiderWs, 'typing:user');
    hostWs.send(JSON.stringify({ event: 'typing:start', payload: textChannel.id }));
    const typing = await typingPromise;
    assert.equal(typing.userId, hostData.user.id);

    const emptyAck = await wsRequest(
      hostWs,
      'message:send',
      { channelId: textChannel.id, content: '   ' },
      'ack-2'
    );
    assert.equal(emptyAck.ok, false);
  } finally {
    hostWs.close();
    outsiderWs.close();
  }

  await assert.rejects(async () => {
    const bad = new WebSocket(`${origin}/ws?token=bogus`);
    await new Promise<void>((resolve, reject) => {
      bad.once('open', () => resolve());
      bad.once('error', reject);
    });
    bad.close();
  });

  // 19. WS voice: join ack/participants + rtc offer relay gating
  const voiceHostWs = await wsConnect(hostData.token);
  const voiceOutsiderWs = await wsConnect(outsider.token);
  try {
    const joinAck = await wsRequest(voiceOutsiderWs, 'voice:join', loungeBId, 'vj-1');
    assert.equal(joinAck.ok, true);
    assert.ok(
      (joinAck.participants as { userId: string }[]).some((p) => p.userId === outsider.user.id)
    );

    const hostJoinAck = await wsRequest(voiceHostWs, 'voice:join', loungeBId, 'vj-2');
    assert.equal(hostJoinAck.ok, true);

    const offerPromise = wsNextEvent(voiceOutsiderWs, 'rtc:offer');
    voiceHostWs.send(
      JSON.stringify({
        event: 'rtc:offer',
        payload: {
          toUserId: outsider.user.id,
          channelId: loungeBId,
          streamKind: 'voice',
          sdp: { type: 'offer', sdp: 'test-sdp' }
        }
      })
    );
    const offer = await offerPromise;
    assert.equal(offer.fromUserId, hostData.user.id);
    assert.equal(offer.sdp.sdp, 'test-sdp');

    // A non-friend outside the channel cannot be signaled (friend1: removed in §7, re-requested §15)
    const friendWs = await wsConnect(friendData.token);
    try {
      const blockedOffer = wsNextEvent(friendWs, 'rtc:offer', 700);
      voiceHostWs.send(
        JSON.stringify({
          event: 'rtc:offer',
          payload: {
            toUserId: friendData.user.id,
            channelId: loungeBId,
            streamKind: 'voice',
            sdp: { type: 'offer', sdp: 'should-not-arrive' }
          }
        })
      );
      await assert.rejects(blockedOffer);
    } finally {
      friendWs.close();
    }

    // 20. WS streams: start/watch over /ws + voice:move permission gate
    const startedPromise = wsNextEvent(voiceOutsiderWs, 'stream:started');
    voiceHostWs.send(
      JSON.stringify({
        event: 'stream:start',
        payload: {
          resolution: '720p',
          fps: 30,
          maxBitrateKbps: 2500,
          codec: 'H264',
          degradationPreference: 'maintain-framerate',
          includeSystemAudio: false,
          sourceName: 'Screen'
        }
      })
    );
    const started = await startedPromise;
    assert.equal(started.userId, hostData.user.id);
    assert.equal(started.channelId, loungeBId);

    const watcherPromise = wsNextEvent(voiceHostWs, 'stream:watcher-joined');
    voiceOutsiderWs.send(
      JSON.stringify({
        event: 'stream:watch',
        payload: { channelId: loungeBId, streamerUserId: hostData.user.id }
      })
    );
    const watcher = await watcherPromise;
    assert.equal(watcher.watcherUserId, outsider.user.id);
    assert.equal(watcher.streamerUserId, hostData.user.id);

    const moveAck = await wsRequest(
      voiceOutsiderWs,
      'voice:move',
      { targetUserId: hostData.user.id, toChannelId: lockedVoiceId },
      'vm-1'
    );
    assert.equal(moveAck.ok, false);
    assert.match(String(moveAck.error), /move members/i);

    voiceHostWs.send(JSON.stringify({ event: 'stream:stop', payload: null }));

    // 21. Profile avatar color update
    const colorRes = await call('PATCH', '/users/me', hostData.token, {
      avatarColor: '#112233'
    });
    assert.equal(colorRes.status, 200);
    assert.equal(colorRes.json.user.avatarColor, '#112233');
    const badColor = await call('PATCH', '/users/me', hostData.token, {
      avatarColor: 'not-a-color'
    });
    assert.equal(badColor.status, 400);
    const avatarUrlRes = await call('PATCH', '/users/me', hostData.token, {
      avatarUrl: '/uploads/test-avatar.png'
    });
    assert.equal(avatarUrlRes.status, 200);
    assert.equal(avatarUrlRes.json.user.avatarUrl, '/uploads/test-avatar.png');

    // 22. Search only returns messages from channels the user can access
    const searchHost = await call('GET', '/search?q=websocket', hostData.token);
    assert.equal(searchHost.status, 200);
    assert.ok(
      (searchHost.json.results as { content: string }[]).some((m) =>
        m.content.includes('websocket')
      )
    );
    const searchOutsider = await call('GET', '/search?q=websocket', friendData.token);
    assert.equal(searchOutsider.status, 200);
    assert.equal((searchOutsider.json.results as unknown[]).length, 0);

    // 23. WS relay:voice between two clients sharing a voice channel
    const relayPromise = wsNextEvent(voiceOutsiderWs, 'relay:voice');
    voiceHostWs.send(
      JSON.stringify({
        event: 'relay:voice',
        payload: {
          toUserId: outsider.user.id,
          channelId: loungeBId,
          pcm: { data: [1, 2, 3, 4] },
          sampleRate: 48000,
          channels: 1,
          codec: 'opus',
          timestamp: 123
        }
      })
    );
    const relayed = await relayPromise;
    assert.equal(relayed.fromUserId, hostData.user.id);
    assert.equal(relayed.codec, 'opus');

    // 24. Create server with a chosen icon color
    const colored = await call('POST', '/servers', hostData.token, {
      name: 'Color Test',
      iconColor: '#223344'
    });
    assert.equal(colored.status, 201);
    assert.equal(colored.json.detail.server.iconColor, '#223344');
  } finally {
    voiceHostWs.close();
    voiceOutsiderWs.close();
  }

  // 25. Plain-WS DM calls: ring/incoming/accept/hangup mirror + non-friend rejection
  // (host <-> stranger are accepted friends since section 16)
  const dmRes = await call('POST', '/dm/open', strangerAccount.token, {
    peerId: hostData.user.id
  });
  assert.equal(dmRes.status, 200);
  const dmChannelId = dmRes.json.channel.id as string;

  const aWs = await wsConnect(strangerAccount.token);
  const bWs = await wsConnect(hostData.token);
  try {
    // Ringing a non-DM peer is rejected (no ringing strangers)
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const badRing: any = await wsRequest(
      aWs,
      'call:ring',
      { calleeId: friendData.user.id, channelId: dmChannelId },
      'call-bad'
    );
    assert.equal(badRing.ok, false);

    const incomingPromise = wsNextEvent(bWs, 'call:incoming');
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const ringAck: any = await wsRequest(
      aWs,
      'call:ring',
      { calleeId: hostData.user.id, channelId: dmChannelId },
      'call-1'
    );
    assert.equal(ringAck.ok, true);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const incoming: any = await incomingPromise;
    assert.equal(incoming.callId, ringAck.call.callId);
    assert.equal(incoming.caller.id, strangerAccount.user.id);
    assert.equal(incoming.status, 'ringing');

    const acceptedPromise = wsNextEvent(aWs, 'call:accepted');
    bWs.send(JSON.stringify({ event: 'call:accept', payload: incoming.callId }));
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const accepted: any = await acceptedPromise;
    assert.equal(accepted.status, 'active');

    const endedPromise = wsNextEvent(bWs, 'call:ended');
    aWs.send(JSON.stringify({ event: 'call:hangup', payload: incoming.callId }));
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const ended: any = await endedPromise;
    assert.equal(ended.reason, 'hangup');
  } finally {
    aWs.close();
    bWs.close();
  }

  // 26. Plain-WS relay screen: request mirror + frame cross-transport (base64) + ack
  const relayHostWs = await wsConnect(hostData.token);
  const relayOutWs = await wsConnect(outsider.token);
  try {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const rj1: any = await wsRequest(relayHostWs, 'voice:join', loungeBId, 'rj-1');
    assert.equal(rj1.ok, true);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const rj2: any = await wsRequest(relayOutWs, 'voice:join', loungeBId, 'rj-2');
    assert.equal(rj2.ok, true);

    const reqPromise = wsNextEvent(relayHostWs, 'relay:screen-request');
    relayOutWs.send(
      JSON.stringify({
        event: 'relay:screen-request',
        payload: { streamerUserId: hostData.user.id, channelId: loungeBId, active: true }
      })
    );
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const relayReq: any = await reqPromise;
    assert.equal(relayReq.fromUserId, outsider.user.id);
    assert.equal(relayReq.active, true);

    const rawBytes = Buffer.from([0, 1, 2, 250, 255, 7]);
    const framePromise = wsNextEvent(relayOutWs, 'relay:screen-frame');
    relayHostWs.send(
      JSON.stringify({
        event: 'relay:screen-frame',
        payload: {
          toUserId: outsider.user.id,
          channelId: loungeBId,
          kind: 'key',
          seq: 7,
          codec: 'avc1.640033',
          width: 1280,
          height: 720,
          timestamp: 42,
          data: rawBytes.toString('base64')
        }
      })
    );
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const relayFrame: any = await framePromise;
    assert.equal(relayFrame.fromUserId, hostData.user.id);
    assert.equal(relayFrame.seq, 7);
    assert.deepEqual(Buffer.from(relayFrame.data, 'base64'), rawBytes);

    const ackPromise = wsNextEvent(relayHostWs, 'relay:screen-ack');
    relayOutWs.send(
      JSON.stringify({
        event: 'relay:screen-ack',
        payload: { toUserId: hostData.user.id, channelId: loungeBId, seq: 7, timestamp: 42 }
      })
    );
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const relayAck: any = await ackPromise;
    assert.equal(relayAck.seq, 7);
    assert.equal(relayAck.fromUserId, outsider.user.id);
  } finally {
    relayHostWs.close();
    relayOutWs.close();
  }

  // 27. Plain-WS relay screen-audio: ws->ws base64 round-trip + ws->socket.io binary
  const audioHostWs = await wsConnect(hostData.token);
  const audioOutWs = await wsConnect(outsider.token);
  const { io: ioClient2 } = await import('socket.io-client');
  const outSocket = ioClient2(`http://127.0.0.1:${port}`, {
    auth: { token: outsider.token },
    transports: ['websocket']
  });
  try {
    await new Promise<void>((resolve, reject) => {
      outSocket.on('connect', () => resolve());
      outSocket.on('connect_error', (err: Error) => reject(err));
    });
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const aj1: any = await wsRequest(audioHostWs, 'voice:join', loungeBId, 'aj-1');
    assert.equal(aj1.ok, true);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const aj2: any = await wsRequest(audioOutWs, 'voice:join', loungeBId, 'aj-2');
    assert.equal(aj2.ok, true);

    const opusBytes = Buffer.from([0xfc, 0x9a, 0x11, 0x22, 200, 255, 0, 7]);
    const audioPromise = wsNextEvent(audioOutWs, 'relay:screen-audio');
    const audioSioPromise = new Promise<any>((resolve) => outSocket.once('relay:screen-audio', resolve));
    audioHostWs.send(
      JSON.stringify({
        event: 'relay:screen-audio',
        payload: {
          toUserId: outsider.user.id,
          channelId: loungeBId,
          pcm: opusBytes.toString('base64'),
          sampleRate: 48000,
          channels: 2,
          codec: 'opus',
          timestamp: 99
        }
      })
    );
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const relayAudio: any = await audioPromise;
    assert.equal(relayAudio.fromUserId, hostData.user.id);
    assert.equal(relayAudio.codec, 'opus');
    assert.equal(relayAudio.sampleRate, 48000);
    assert.deepEqual(Buffer.from(relayAudio.pcm, 'base64'), opusBytes);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const sioAudio: any = await audioSioPromise;
    assert.equal(sioAudio.fromUserId, hostData.user.id);
    assert.deepEqual(Buffer.from(sioAudio.pcm), opusBytes);
  } finally {
    outSocket.disconnect();
    audioHostWs.close();
    audioOutWs.close();
  }

  // 28. Server-info ICE: absent by default, TURN/STUN from env when set
  const noTurn = await call('GET', '/server-info', hostData.token);
  assert.equal(noTurn.status, 200);
  assert.equal(noTurn.json.iceServers, undefined);
  process.env.UNICORN_TURN_URL = 'turn:turn.example.com:3478';
  process.env.UNICORN_TURN_USERNAME = 'unicorn';
  process.env.UNICORN_TURN_CREDENTIAL = 's3cret';
  process.env.UNICORN_STUN_URL = 'stun:stun.example.com:3478';
  try {
    const withTurn = await call('GET', '/server-info', hostData.token);
    assert.equal(withTurn.status, 200);
    const ice = withTurn.json.iceServers as Array<Record<string, unknown>>;
    assert.ok(Array.isArray(ice));
    const turn = ice.find((e) => Array.isArray(e.urls) && (e.urls as string[]).includes('turn:turn.example.com:3478'));
    assert.ok(turn, 'TURN entry present');
    assert.equal(turn.username, 'unicorn');
    assert.equal(turn.credential, 's3cret');
    const stun = ice.find((e) => Array.isArray(e.urls) && (e.urls as string[]).includes('stun:stun.example.com:3478'));
    assert.ok(stun, 'STUN entry present');
  } finally {
    delete process.env.UNICORN_TURN_URL;
    delete process.env.UNICORN_TURN_USERNAME;
    delete process.env.UNICORN_TURN_CREDENTIAL;
    delete process.env.UNICORN_STUN_URL;
  }

  // 29. Mentions: @username + @everyone emit message:mention to members
  // (plain-WS), never to the author.
  const mentionHostWs = await wsConnect(hostData.token);
  const mentionWs = await wsConnect(outsider.token);
  try {
    mentionHostWs.send(
      JSON.stringify({ event: 'channel:join', payload: textChannel.id })
    );
    mentionWs.send(JSON.stringify({ event: 'channel:join', payload: textChannel.id }));
    await new Promise((resolve) => setTimeout(resolve, 200));

    const mentionPromise = wsNextEvent(mentionWs, 'message:mention');
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const ack: any = await wsRequest(
      mentionHostWs,
      'message:send',
      {
        channelId: textChannel.id,
        content: `hey @${unicorn.db.getUserById(outsider.user.id)?.username} and @everyone check this`
      },
      'mention-1'
    );
    assert.equal(ack.ok, true);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const mention: any = await mentionPromise;
    assert.equal(mention.channelId, textChannel.id);
    assert.equal(mention.authorId, hostData.user.id);
    assert.equal(
      mention.authorName,
      unicorn.db.getUserById(hostData.user.id)?.displayName
    );
    assert.match(mention.content, /@everyone/);
    // The author never receives a self-mention.
    await assert.rejects(wsNextEvent(mentionHostWs, 'message:mention', 400));
  } finally {
    mentionHostWs.close();
    mentionWs.close();
  }

  // 30. Pins: author pins own message; non-manager cannot pin others'; manager
  // (owner) can; list + unpin + broadcast events.
  const pinHostWs = await wsConnect(hostData.token);
  const pinOutWs = await wsConnect(outsider.token);
  try {
    pinHostWs.send(JSON.stringify({ event: 'channel:join', payload: textChannel.id }));
    pinOutWs.send(JSON.stringify({ event: 'channel:join', payload: textChannel.id }));
    await new Promise((resolve) => setTimeout(resolve, 200));

    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const hostMsgAck: any = await wsRequest(
      pinHostWs,
      'message:send',
      { channelId: textChannel.id, content: 'pin me please' },
      'pin-1'
    );
    assert.equal(hostMsgAck.ok, true);
    const hostMessageId = hostMsgAck.message.id as string;
    assert.equal(hostMsgAck.message.pinned, false);

    // Outsider (not author, no MANAGE_CHANNELS) is denied.
    const denied = await call(
      'POST',
      `/channels/${textChannel.id}/messages/${hostMessageId}/pin`,
      outsider.token
    );
    assert.equal(denied.status, 403);

    // Author pins; outsider gets the broadcast.
    const pinnedPromise = wsNextEvent(pinOutWs, 'message:pinned');
    const pinRes = await call(
      'POST',
      `/channels/${textChannel.id}/messages/${hostMessageId}/pin`,
      hostData.token
    );
    assert.equal(pinRes.status, 201);
    assert.equal(pinRes.json.pinned, true);
    assert.equal(pinRes.json.message.pinned, true);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const pinnedEvent: any = await pinnedPromise;
    assert.equal(pinnedEvent.id, hostMessageId);
    assert.equal(pinnedEvent.pinned, true);

    const list = await call('GET', `/channels/${textChannel.id}/pins`, outsider.token);
    assert.equal(list.status, 200);
    assert.ok(
      (list.json.pins as Array<{ id: string }>).some((m) => m.id === hostMessageId)
    );
    const fetched = await call(
      'GET',
      `/channels/${textChannel.id}/messages?limit=5`,
      outsider.token
    );
    assert.equal(
      (fetched.json.messages as Array<{ id: string; pinned: boolean }>).find(
        (m) => m.id === hostMessageId
      )?.pinned,
      true
    );

    // Owner (manager) unpins someone else's message is covered by author case;
    // here the author unpins and the broadcast fires.
    const unpinnedPromise = wsNextEvent(pinOutWs, 'message:unpinned');
    const unpinRes = await call(
      'DELETE',
      `/channels/${textChannel.id}/messages/${hostMessageId}/pin`,
      hostData.token
    );
    assert.equal(unpinRes.status, 200);
    assert.equal(unpinRes.json.pinned, false);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const unpinnedEvent: any = await unpinnedPromise;
    assert.equal(unpinnedEvent.messageId, hostMessageId);
    const listAfter = await call('GET', `/channels/${textChannel.id}/pins`, outsider.token);
    assert.ok(
      !(listAfter.json.pins as Array<{ id: string }>).some((m) => m.id === hostMessageId)
    );
  } finally {
    pinHostWs.close();
    pinOutWs.close();
  }

  // 31. DM pins broadcast to both participants' user rooms (not channel room)
  const dmPinHostWs = await wsConnect(hostData.token);
  const dmPinOutWs = await wsConnect(outsider.token);
  try {
    const dmChannelId = dmForCall.json.channel.id as string;
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const dmAck: any = await wsRequest(
      dmPinHostWs,
      'message:send',
      { channelId: dmChannelId, content: 'dm pin me' },
      'dmpin-1'
    );
    assert.equal(dmAck.ok, true);
    const dmMessageId = dmAck.message.id as string;

    const dmPinnedPromise = wsNextEvent(dmPinOutWs, 'message:pinned');
    const dmPinRes = await call(
      'POST',
      `/channels/${dmChannelId}/messages/${dmMessageId}/pin`,
      hostData.token
    );
    assert.equal(dmPinRes.status, 201);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const dmPinned: any = await dmPinnedPromise;
    assert.equal(dmPinned.id, dmMessageId);
    assert.equal(dmPinned.pinned, true);

    const dmUnpinnedPromise = wsNextEvent(dmPinOutWs, 'message:unpinned');
    const dmUnpinRes = await call(
      'DELETE',
      `/channels/${dmChannelId}/messages/${dmMessageId}/pin`,
      hostData.token
    );
    assert.equal(dmUnpinRes.status, 200);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const dmUnpinned: any = await dmUnpinnedPromise;
    assert.equal(dmUnpinned.messageId, dmMessageId);

    // The other DM participant may pin the host's message too.
    const dmPeerPinPromise = wsNextEvent(dmPinHostWs, 'message:pinned');
    const dmPeerPinRes = await call(
      'POST',
      `/channels/${dmChannelId}/messages/${dmMessageId}/pin`,
      outsider.token
    );
    assert.equal(dmPeerPinRes.status, 201);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const dmPeerPinned: any = await dmPeerPinPromise;
    assert.equal(dmPeerPinned.id, dmMessageId);
  } finally {
    dmPinHostWs.close();
    dmPinOutWs.close();
  }

  // 32. Server rename/icon/delete: perm gates, validation, broadcast, cascade
  const doomed = await call('POST', '/servers', hostData.token, { name: 'Doomed Server' });
  assert.equal(doomed.status, 201);
  const doomedId = doomed.json.detail.server.id as string;
  const doomedInvite = doomed.json.detail.server.inviteCode as string;
  const joinRes = await call('POST', '/servers/join', outsider.token, {
    inviteCode: doomedInvite
  });
  assert.equal(joinRes.status, 200);

  const deniedRename = await call('PATCH', `/servers/${doomedId}`, outsider.token, {
    name: 'Hijacked'
  });
  assert.equal(deniedRename.status, 403);

  const badColor = await call('PATCH', `/servers/${doomedId}`, hostData.token, {
    iconColor: 'red'
  });
  assert.equal(badColor.status, 400);

  const renamed = await call('PATCH', `/servers/${doomedId}`, hostData.token, {
    name: 'Renamed Server',
    iconColor: '#112233'
  });
  assert.equal(renamed.status, 200);
  assert.equal(renamed.json.server.name, 'Renamed Server');
  assert.equal(renamed.json.server.iconColor, '#112233');

  const deniedDelete = await call('DELETE', `/servers/${doomedId}`, outsider.token);
  assert.equal(deniedDelete.status, 403);

  const delWs = await wsConnect(outsider.token);
  try {
    const delPromise = wsNextEvent(delWs, 'server:deleted');
    const delRes = await call('DELETE', `/servers/${doomedId}`, hostData.token);
    assert.equal(delRes.status, 200);
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const delEvent: any = await delPromise;
    assert.equal(delEvent.serverId, doomedId);
  } finally {
    delWs.close();
  }
  const afterDel = await call('GET', '/servers', hostData.token);
  assert.ok(
    !(afterDel.json.servers as Array<{ server: { id: string } }>).some(
      (s) => s.server.id === doomedId
    )
  );
});
