import { useEffect, useState } from 'react';
import { MonitorPlay, Server, Wifi, Sparkles, CheckCircle2, AlertCircle } from 'lucide-react';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

export function ServerConnectScreen() {
  const { serverUrl, setServerUrl, loginSuccess } = useAppStore();
  const isElectron = Boolean(window.unicornDesktop?.isElectron);

  const [mode, setMode] = useState<'login' | 'register'>('login');
  const [urlInput, setUrlInput] = useState(
    serverUrl || (isElectron ? 'http://127.0.0.1:3001' : window.location.origin)
  );
  const [serverStatus, setServerStatus] = useState<'idle' | 'checking' | 'ok' | 'error'>('idle');
  const [localHosting, setLocalHosting] = useState(false);

  const [username, setUsername] = useState('');
  const [displayName, setDisplayName] = useState('');
  const [password, setPassword] = useState('');
  const [googleEnabled, setGoogleEnabled] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const inv = params.get('invite');
    if (inv) {
      sessionStorage.setItem('unicorn_pending_invite', inv);
      setMode('register');
    }
  }, []);

  useEffect(() => {
    if (!isElectron) {
      void checkHealth('');
      return;
    }
    void window.unicornDesktop!.localServerControl.status().then((st) => {
      setLocalHosting(st.running);
      if (st.running) {
        const localUrl = `http://127.0.0.1:${st.port}`;
        setUrlInput(localUrl);
        setServerUrl(localUrl);
        void checkHealth(localUrl);
      } else {
        void checkHealth(urlInput);
      }
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function checkHealth(targetUrl: string): Promise<boolean> {
    setServerStatus('checking');
    try {
      await api.health(targetUrl);
      setServerStatus('ok');
      try {
        const policy = await api.getRegistrationPolicy(targetUrl);
        setGoogleEnabled(policy.googleEnabled ?? false);
      } catch {
        setGoogleEnabled(false);
      }
      return true;
    } catch {
      setServerStatus('error');
      return false;
    }
  }

  async function handleStartLocalServer() {
    if (!window.unicornDesktop) return;
    setError(null);
    const res = await window.unicornDesktop.localServerControl.start();
    if (res.running) {
      setLocalHosting(true);
      const localUrl = `http://127.0.0.1:${res.port}`;
      setUrlInput(localUrl);
      setServerUrl(localUrl);
      await checkHealth(localUrl);
    } else {
      setError(res.error ?? 'Failed to start local server');
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    setSubmitting(true);

    try {
      const target = isElectron ? urlInput.trim() : serverUrl;
      if (isElectron) {
        setServerUrl(target);
      }
      const reachable = await checkHealth(target);
      if (!reachable) {
        throw new Error(
          isElectron
            ? 'Cannot reach server. Click "Host on This PC" or verify your friend\'s URL.'
            : 'Cannot reach Unicorn host server.'
        );
      }

      const authRes =
        mode === 'register'
          ? await api.register({
              username,
              displayName: displayName || username,
              password
            })
          : await api.login({ username, password });

      await loginSuccess(authRes.token, authRes.user);

      const pendingInvite =
        sessionStorage.getItem('unicorn_pending_invite') ??
        sessionStorage.getItem('nexus_pending_invite');
      if (pendingInvite) {
        sessionStorage.removeItem('unicorn_pending_invite');
        sessionStorage.removeItem('nexus_pending_invite');
        await api.joinServer(pendingInvite).catch(() => undefined);
        await useAppStore.getState().refreshWorkspace();
      }
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setSubmitting(false);
    }
  }

  function handleGoogle() {
    const base = (api.getServerUrl() || window.location.origin).replace(/\/+$/, '');
    window.location.href = `${base}/api/auth/google`;
  }

  return (
    <div className="flex h-full w-full flex-col bg-[var(--nx-bg-rail)] text-[var(--nx-text-body)]">
      {isElectron && (
        <div className="app-drag-region flex h-8 shrink-0 items-center justify-between bg-[var(--nx-bg-deep)] px-4 text-xs font-medium text-[var(--nx-text-faint)]">
          <span>Unicorn Desktop</span>
        </div>
      )}

      <div className="flex flex-1 items-center justify-center overflow-y-auto p-4">
        <div className="grid w-full max-w-4xl grid-cols-1 overflow-hidden rounded-2xl border border-white/10 bg-[var(--nx-bg-sidebar)] shadow-2xl md:grid-cols-5">
          {/* Left Hero Column */}
          <div className="flex flex-col justify-between bg-gradient-to-br from-[var(--nx-accent)] via-[var(--nx-accent-hover)] to-[#2c3284] p-7 text-white md:col-span-2">
            <div>
              <div className="mb-4 inline-flex items-center gap-2 rounded-full bg-white/15 px-3 py-1 text-xs font-semibold backdrop-blur">
                <Sparkles className="h-3.5 w-3.5" />
                100% Free • Local GPU • Zero Bloat
              </div>
              <h1 className="text-2xl font-bold tracking-tight">Unicorn</h1>
              <p className="mt-2 text-sm text-white/85 leading-relaxed">
                Stream your games &amp; desktop to friends at{' '}
                <span className="font-semibold text-white">Native Source Quality</span> at a smooth{' '}
                <span className="font-semibold text-white">60 FPS</span> — powered directly by your
                PC and P2P WebRTC.
              </p>
            </div>

            <div className="mt-6 space-y-3 text-xs text-white/90">
              <div className="flex items-start gap-2.5">
                <MonitorPlay className="mt-0.5 h-4 w-4 shrink-0" />
                <span>Unthrottled up to 50 Mbps bitrate, stereo system audio &amp; telemetry HUD</span>
              </div>
              <div className="flex items-start gap-2.5">
                <Wifi className="mt-0.5 h-4 w-4 shrink-0" />
                <span>Self-host on LAN, Tailscale, or port-forward with no cloud paywalls</span>
              </div>
              <div className="flex items-start gap-2.5">
                <Server className="mt-0.5 h-4 w-4 shrink-0" />
                <span>Full voice channels, DMs, rich chat &amp; 1-on-1 calls — no quests or shop</span>
              </div>
            </div>
          </div>

          {/* Right Form Column */}
          <div className="p-7 md:col-span-3">
            {isElectron && (
              <div className="mb-5 rounded-xl border border-white/10 bg-[var(--nx-bg-rail)] p-3.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold uppercase tracking-wider text-[var(--nx-text-faint)]">
                    Host Server Connection
                  </span>
                  <div className="flex items-center gap-1.5 text-xs">
                    {serverStatus === 'ok' ? (
                      <span className="inline-flex items-center gap-1 text-[var(--nx-green)]">
                        <CheckCircle2 className="h-3.5 w-3.5" /> Online
                      </span>
                    ) : serverStatus === 'error' ? (
                      <span className="inline-flex items-center gap-1 text-[var(--nx-red)]">
                        <AlertCircle className="h-3.5 w-3.5" /> Offline
                      </span>
                    ) : (
                      <span className="text-[var(--nx-text-faint)]">Checking...</span>
                    )}
                  </div>
                </div>

                <div className="mt-2.5 flex gap-2">
                  <input
                    type="text"
                    value={urlInput}
                    onChange={(e) => setUrlInput(e.target.value)}
                    onBlur={() => void checkHealth(urlInput)}
                    placeholder="http://127.0.0.1:3001 or friend's IP"
                    className="flex-1 rounded-lg bg-[var(--nx-bg-sidebar)] px-3 py-1.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                  />
                  {!localHosting && (
                    <button
                      type="button"
                      onClick={() => void handleStartLocalServer()}
                      className="shrink-0 rounded-lg bg-[var(--nx-green)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-green-hover)] transition cursor-pointer"
                    >
                      Host on This PC
                    </button>
                  )}
                </div>
              </div>
            )}

            <div className="mb-5 flex gap-2 rounded-lg bg-[var(--nx-bg-rail)] p-1">
              <button
                type="button"
                onClick={() => {
                  setMode('login');
                  setError(null);
                }}
                className={`flex-1 rounded-md py-1.5 text-sm font-semibold transition cursor-pointer ${
                  mode === 'login' ? 'bg-[var(--nx-accent)] text-white' : 'text-[var(--nx-text-faint)] hover:text-white'
                }`}
              >
                Sign In
              </button>
              <button
                type="button"
                onClick={() => {
                  setMode('register');
                  setError(null);
                }}
                className={`flex-1 rounded-md py-1.5 text-sm font-semibold transition cursor-pointer ${
                  mode === 'register'
                    ? 'bg-[var(--nx-accent)] text-white'
                    : 'text-[var(--nx-text-faint)] hover:text-white'
                }`}
              >
                Create Account
              </button>
            </div>

            <form onSubmit={(e) => void handleSubmit(e)} className="space-y-4">
              <div>
                <label className="mb-1 block text-xs font-semibold uppercase tracking-wide text-[var(--nx-text-muted)]">
                  Username
                </label>
                <input
                  type="text"
                  required
                  value={username}
                  onChange={(e) => setUsername(e.target.value)}
                  placeholder="e.g. paarish"
                  className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                />
              </div>

              {mode === 'register' && (
                <div>
                  <label className="mb-1 block text-xs font-semibold uppercase tracking-wide text-[var(--nx-text-muted)]">
                    Display Name
                  </label>
                  <input
                    type="text"
                    value={displayName}
                    onChange={(e) => setDisplayName(e.target.value)}
                    placeholder="How friends see you"
                    className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                  />
                </div>
              )}

              <div>
                <label className="mb-1 block text-xs font-semibold uppercase tracking-wide text-[var(--nx-text-muted)]">
                  Password
                </label>
                <input
                  type="password"
                  required
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="••••••••"
                  className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                />
              </div>

              {error && (
                <div className="rounded-lg bg-[var(--nx-red)]/15 px-3 py-2 text-xs text-[var(--nx-red-bright)] ring-1 ring-[var(--nx-red)]/30">
                  {error}
                </div>
              )}

              <button
                type="submit"
                disabled={submitting}
                className="w-full rounded-lg bg-[var(--nx-accent)] py-2.5 text-sm font-semibold text-white transition hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
              >
                {submitting
                  ? 'Connecting...'
                  : mode === 'register'
                    ? 'Create Account & Join'
                    : 'Sign In'}
              </button>
            </form>

            {googleEnabled && (
              <div className="mt-4">
                <div className="flex items-center gap-3 text-xs text-[var(--nx-text-faint)]">
                  <span className="h-px flex-1 bg-white/10" />
                  <span>or</span>
                  <span className="h-px flex-1 bg-white/10" />
                </div>
                <button
                  type="button"
                  onClick={handleGoogle}
                  className="mt-3 flex w-full items-center justify-center gap-2.5 rounded-lg bg-white py-2.5 text-sm font-semibold text-[var(--nx-bg-rail)] transition hover:bg-[var(--nx-text-body)] cursor-pointer"
                >
                  <span className="text-base font-bold leading-none text-[#4285F4]">G</span>
                  Continue with Google
                </button>
                <p className="mt-2 text-center text-[11px] text-[var(--nx-text-placeholder)]">
                  Sign in with your Google account — no Unicorn password needed
                </p>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
