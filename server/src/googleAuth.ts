import { randomBytes } from 'node:crypto';

export interface GoogleProfile {
  sub: string;
  email?: string;
  email_verified?: boolean | string;
  name?: string;
  picture?: string;
}

const DEFAULT_TOKEN_URL = 'https://oauth2.googleapis.com/token';
const DEFAULT_USERINFO_URL = 'https://openidconnect.googleapis.com/v1/userinfo';
export const GOOGLE_AUTH_URL = 'https://accounts.google.com/o/oauth2/v2/auth';

/** Null when Google sign-in is not configured on this server. */
export function getGoogleClientConfig(): { clientId: string; clientSecret: string } | null {
  const clientId = process.env.GOOGLE_CLIENT_ID?.trim();
  const clientSecret = process.env.GOOGLE_CLIENT_SECRET?.trim();
  if (!clientId || !clientSecret) return null;
  return { clientId, clientSecret };
}

export function getGoogleRedirectUri(req: {
  protocol: string;
  get(name: string): string | undefined;
}): string {
  const configured = process.env.GOOGLE_REDIRECT_URI?.trim();
  if (configured) return configured;
  const forwarded = req.get('x-forwarded-proto')?.split(',')[0]?.trim();
  const proto = forwarded || req.protocol || 'https';
  const host = req.get('host') ?? 'localhost';
  return `${proto}://${host}/api/auth/google/callback`;
}

export function getGoogleTokenUrl(): string {
  return process.env.GOOGLE_TOKEN_URL?.trim() || DEFAULT_TOKEN_URL;
}

export function getGoogleUserinfoUrl(): string {
  return process.env.GOOGLE_USERINFO_URL?.trim() || DEFAULT_USERINFO_URL;
}

// ---- OAuth state nonces (single-process server; 10 minute expiry) ----
const pendingStates = new Map<string, number>();
const STATE_TTL_MS = 10 * 60 * 1000;

export function createGoogleState(): string {
  const now = Date.now();
  for (const [state, expires] of pendingStates) {
    if (expires < now) pendingStates.delete(state);
  }
  const state = randomBytes(24).toString('hex');
  pendingStates.set(state, now + STATE_TTL_MS);
  return state;
}

export function consumeGoogleState(state: string | undefined): boolean {
  if (!state) return false;
  const expires = pendingStates.get(state);
  pendingStates.delete(state);
  return Boolean(expires && expires > Date.now());
}

/** Exchange an authorization code for the user's Google profile. */
export async function exchangeCodeForProfile(
  config: { clientId: string; clientSecret: string },
  redirectUri: string,
  code: string
): Promise<GoogleProfile> {
  const tokenRes = await fetch(getGoogleTokenUrl(), {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({
      code,
      client_id: config.clientId,
      client_secret: config.clientSecret,
      redirect_uri: redirectUri,
      grant_type: 'authorization_code'
    })
  });
  if (!tokenRes.ok) {
    throw new Error(`Google token exchange failed (${tokenRes.status})`);
  }
  const tokenJson = (await tokenRes.json()) as { access_token?: string };
  if (!tokenJson.access_token) {
    throw new Error('Google token exchange returned no access token');
  }

  const infoRes = await fetch(getGoogleUserinfoUrl(), {
    headers: { Authorization: `Bearer ${tokenJson.access_token}` }
  });
  if (!infoRes.ok) {
    throw new Error(`Google userinfo failed (${infoRes.status})`);
  }
  const profile = (await infoRes.json()) as GoogleProfile;
  if (!profile.sub) {
    throw new Error('Google profile missing subject id');
  }
  return profile;
}

/** Derive a valid Unicorn username from a Google profile (caller handles collisions). */
export function deriveGoogleUsername(profile: GoogleProfile, isTaken: (u: string) => boolean): string {
  const localPart = profile.email?.split('@')[0] ?? '';
  const slug = localPart
    .toLowerCase()
    .replace(/[^a-z0-9_.-]/g, '')
    .replace(/^[._-]+|[._-]+$/g, '')
    .slice(0, 20);
  const base = slug || 'user';
  if (!isTaken(base)) return base;
  for (let attempt = 0; attempt < 10; attempt++) {
    const suffix = randomBytes(2).toString('hex');
    const candidate = `${base.slice(0, 18)}-${suffix}`;
    if (!isTaken(candidate)) return candidate;
  }
  return `${base.slice(0, 14)}-${randomBytes(4).toString('hex')}`;
}
