import test from 'node:test';
import assert from 'node:assert/strict';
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

  // 2. Verify registration passcode gate rejects uninvited registration
  const blockedRes = await fetch(`${baseUrl}/auth/register`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ username: 'stranger', displayName: 'Stranger', password: 'password123' })
  });
  assert.equal(blockedRes.status, 403);

  // Fetch host passcode and register friend1 cleanly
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
  assert.equal(secJson.requirePasscode, true);
  assert.ok(secJson.joinPasscode.length >= 4);

  const regFriendRes = await fetch(`${baseUrl}/auth/register`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      username: 'friend1',
      displayName: 'Friend One',
      password: 'password123',
      passcode: secJson.joinPasscode
    })
  });
  assert.equal(regFriendRes.status, 201);
  const friendData = (await regFriendRes.json()) as { token: string; user: { id: string } };

  // 3. List servers and verify starter channels exist
  const serversRes = await fetch(`${baseUrl}/servers`, {
    headers: { Authorization: `Bearer ${friendData.token}` }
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

  const watched = unicorn.rooms.addStreamWatcher(voiceChannel.id, hostPublic.id, friendPublic.id);
  assert.equal(watched?.watcherCount, 1);
});
