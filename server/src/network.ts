import fs from 'node:fs';
import os from 'node:os';
import type { IceServerInfo, ServerAddressEntry, ServerNetworkInfo } from '@unicorn/shared';

/**
 * ICE servers from the environment (optional): UNICORN_TURN_URL (+ optional
 * UNICORN_TURN_USERNAME / UNICORN_TURN_CREDENTIAL) for deployments behind a
 * TURN relay (e.g. coturn), and UNICORN_STUN_URL for a self-hosted STUN.
 * Clients merge these with their local settings.
 */
function resolveIceServersFromEnv(): IceServerInfo[] {
  const servers: IceServerInfo[] = [];
  const stunUrl = process.env.UNICORN_STUN_URL?.trim();
  if (stunUrl) {
    servers.push({ urls: [stunUrl] });
  }
  const turnUrl = process.env.UNICORN_TURN_URL?.trim();
  if (turnUrl) {
    const entry: IceServerInfo = { urls: [turnUrl] };
    const username = process.env.UNICORN_TURN_USERNAME?.trim();
    const credential = process.env.UNICORN_TURN_CREDENTIAL?.trim();
    if (username) entry.username = username;
    if (credential) entry.credential = credential;
    servers.push(entry);
  }
  return servers;
}

function isTailscaleIp(ip: string): boolean {
  const parts = ip.split('.').map(Number);
  if (parts.length !== 4 || parts.some(Number.isNaN)) return false;
  // CGNAT 100.64.0.0/10 used by Tailscale
  return parts[0] === 100 && parts[1] >= 64 && parts[1] <= 127;
}

function resolvePublicTunnelUrl(publicUrlFile?: string): string | null {
  const envUrl = (process.env.UNICORN_PUBLIC_URL ?? process.env.NEXUS_PUBLIC_URL)?.trim();
  if (envUrl) return envUrl.replace(/\/+$/, '');
  if (publicUrlFile && fs.existsSync(publicUrlFile)) {
    const text = fs.readFileSync(publicUrlFile, 'utf8').trim();
    if (text) return text.replace(/\/+$/, '');
  }
  return null;
}

export function getServerNetworkInfo(port: number, publicUrlFile?: string): ServerNetworkInfo {
  const urls: ServerAddressEntry[] = [];

  const tunnelUrl = resolvePublicTunnelUrl(publicUrlFile);
  if (tunnelUrl) {
    urls.push({
      label: 'Internet HTTPS Tunnel (Share Outside Wi-Fi)',
      url: tunnelUrl,
      kind: 'tunnel'
    });
  }

  urls.push({
    label: 'This PC (Localhost)',
    url: `http://localhost:${port}`,
    kind: 'local'
  });

  const interfaces = os.networkInterfaces();
  const seenIps = new Set<string>();

  for (const [ifaceName, addrs] of Object.entries(interfaces)) {
    if (!addrs) continue;
    for (const addr of addrs) {
      if (addr.family !== 'IPv4' || addr.internal) continue;
      if (seenIps.has(addr.address)) continue;
      seenIps.add(addr.address);

      if (isTailscaleIp(addr.address)) {
        urls.push({
          label: `Tailscale (${ifaceName})`,
          url: `http://${addr.address}:${port}`,
          kind: 'tailscale'
        });
      } else {
        urls.push({
          label: `LAN (${ifaceName})`,
          url: `http://${addr.address}:${port}`,
          kind: 'lan'
        });
      }
    }
  }

  const iceServers = resolveIceServersFromEnv();
  return {
    port,
    hostname: os.hostname(),
    urls,
    ...(iceServers.length > 0 ? { iceServers } : {})
  };
}
