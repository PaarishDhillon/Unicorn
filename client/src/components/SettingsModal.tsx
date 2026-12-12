import { useEffect, useRef, useState } from 'react';
import {
  BITRATE_PRESETS_KBPS,
  CODEC_OPTIONS,
  FPS_OPTIONS,
  RESOLUTION_OPTIONS,
  type PresenceStatus,
  type StreamCodec,
  type StreamFps,
  type StreamResolution
} from '@unicorn/shared';
import { Check, Copy, LogOut, Mic, MonitorPlay, Network, Palette, RefreshCw, ShieldCheck, User, X } from 'lucide-react';
import { applyTheme, getStoredTheme, THEMES } from '../themes';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

export function SettingsModal() {
  const {
    user,
    audioPrefs,
    streamDefaults,
    iceSettings,
    serverNetworkInfo,
    hostSecurity,
    setActiveModal,
    updateAudioPrefs,
    updateStreamDefaults,
    updateIceSettings,
    refreshServerInfo,
    refreshHostSecurity,
    logout,
    showToast
  } = useAppStore();

  const [tab, setTab] = useState<'profile' | 'voice' | 'stream' | 'network' | 'appearance'>('voice');
  const [themeId, setThemeId] = useState<string>(() => getStoredTheme());
  const [displayName, setDisplayName] = useState(user?.displayName ?? '');
  const [statusText, setStatusText] = useState(user?.statusText ?? '');
  const [presence, setPresence] = useState<Exclude<PresenceStatus, 'offline'>>(
    user?.presence === 'idle' || user?.presence === 'dnd' || user?.presence === 'invisible'
      ? user.presence
      : 'online'
  );
  const [bannerUrl, setBannerUrl] = useState<string | null>(user?.bannerUrl ?? null);
  const bannerInputRef = useRef<HTMLInputElement | null>(null);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [copiedUrl, setCopiedUrl] = useState<string | null>(null);
  const [customIceInput, setCustomIceInput] = useState(iceSettings.customIceServers.join(', '));
  const [turnUrlInput, setTurnUrlInput] = useState(iceSettings.turnUrl ?? '');
  const [turnUserInput, setTurnUserInput] = useState(iceSettings.turnUsername ?? '');
  const [turnCredInput, setTurnCredInput] = useState(iceSettings.turnCredential ?? '');
  const [capturingPtt, setCapturingPtt] = useState(false);

  useEffect(() => {
    void refreshServerInfo();
    if (navigator.mediaDevices?.enumerateDevices) {
      void navigator.mediaDevices.enumerateDevices().then(setDevices).catch(() => undefined);
    }
  }, [refreshServerInfo]);

  useEffect(() => {
    if (!capturingPtt) return;
    function onKeyDown(e: KeyboardEvent) {
      e.preventDefault();
      updateAudioPrefs({ pttKey: e.code });
      setCapturingPtt(false);
    }
    window.addEventListener('keydown', onKeyDown, { once: true });
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [capturingPtt, updateAudioPrefs]);

  const audioInputs = devices.filter((d) => d.kind === 'audioinput');
  const audioOutputs = devices.filter((d) => d.kind === 'audiooutput');

  async function handleSaveProfile(e: React.FormEvent) {
    e.preventDefault();
    try {
      await useAppStore.getState().updatePresence(presence, statusText);
      const { user: updated } = await api.updateProfile({ displayName, statusText, presence, bannerUrl });
      useAppStore.setState({ user: updated });
      showToast('Profile saved');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleBannerFile(file: File | null) {
    if (!file) return;
    try {
      const { attachment } = await api.uploadFile(file);
      const { user: updated } = await api.updateProfile({ bannerUrl: attachment.url });
      setBannerUrl(updated.bannerUrl);
      useAppStore.setState({ user: updated });
      showToast('Banner updated');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleRemoveBanner() {
    try {
      const { user: updated } = await api.updateProfile({ bannerUrl: null });
      setBannerUrl(null);
      useAppStore.setState({ user: updated });
      showToast('Banner removed');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  function copyAddress(url: string) {
    void navigator.clipboard.writeText(url);
    setCopiedUrl(url);
    window.setTimeout(() => setCopiedUrl(null), 1800);
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs nx-backdrop">
      <div className="flex h-[82vh] w-full max-w-4xl overflow-hidden rounded-2xl border border-white/10 bg-[var(--nx-bg-sidebar)] shadow-2xl">
        {/* Sidebar Tabs */}
        <div className="flex w-52 shrink-0 flex-col justify-between bg-[var(--nx-bg-rail)] p-3">
          <div className="space-y-1">
            <div className="px-2.5 py-1.5 text-[11px] font-bold uppercase tracking-wider text-[var(--nx-text-faint)]">
              User Settings
            </div>
            {(
              [
                ['profile', 'My Profile', User],
                ['voice', 'Voice & Audio', Mic],
                ['stream', 'Stream', MonitorPlay],
                ['network', 'Host & Network', Network],
                ['appearance', 'Appearance', Palette]
              ] as const
            ).map(([key, label, Icon]) => (
              <button
                key={key}
                type="button"
                onClick={() => setTab(key)}
                className={`flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-sm font-medium transition cursor-pointer ${
                  tab === key
                    ? 'bg-[var(--nx-bg-active)] text-white'
                    : 'text-[var(--nx-text-muted)] hover:bg-[var(--nx-bg-hover)] hover:text-white'
                }`}
              >
                <Icon className="h-4 w-4" />
                {label}
              </button>
            ))}
          </div>

          <button
            type="button"
            onClick={() => {
              setActiveModal(null);
              void logout();
            }}
            className="flex w-full items-center gap-2 rounded-lg px-2.5 py-2 text-sm font-medium text-[var(--nx-red)] hover:bg-[var(--nx-red)]/15 cursor-pointer"
          >
            <LogOut className="h-4 w-4" />
            Log Out
          </button>
        </div>

        {/* Main Content */}
        <div className="flex flex-1 flex-col overflow-hidden bg-[var(--nx-bg-main)]">
          <div className="flex items-center justify-between border-b border-white/10 px-6 py-4">
            <h3 className="text-lg font-bold text-white capitalize">
              {tab === 'voice'
                ? 'Voice & Audio'
                : tab === 'stream'
                  ? 'Streaming Defaults (Free & Unlocked)'
                  : tab === 'network'
                    ? 'Local Host & P2P Network'
                    : tab === 'appearance'
                      ? 'Appearance'
                      : 'My Profile'}
            </h3>
            <button
              type="button"
              onClick={() => setActiveModal(null)}
              className="rounded-lg p-1.5 text-[var(--nx-text-faint)] hover:bg-white/10 hover:text-white cursor-pointer"
            >
              <X className="h-5 w-5" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-6 space-y-6">
            {tab === 'profile' && (
              <form onSubmit={(e) => void handleSaveProfile(e)} className="max-w-md space-y-4">
                <div>
                  <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                    Profile Banner
                  </label>
                  <div className="overflow-hidden rounded-xl border border-white/10">
                    {bannerUrl ? (
                      <img src={bannerUrl} alt="Profile banner" className="h-28 w-full object-cover" />
                    ) : (
                      <div className="flex h-28 w-full items-center justify-center bg-gradient-to-r from-[var(--nx-accent)]/40 via-[var(--nx-bg-rail)] to-[var(--nx-green)]/30 text-xs text-[var(--nx-text-faint)]">
                        No banner set
                      </div>
                    )}
                  </div>
                  <input
                    ref={bannerInputRef}
                    type="file"
                    accept="image/*"
                    className="hidden"
                    onChange={(e) => {
                      void handleBannerFile(e.target.files?.[0] ?? null);
                      e.target.value = '';
                    }}
                  />
                  <div className="mt-2 flex gap-2">
                    <button
                      type="button"
                      onClick={() => bannerInputRef.current?.click()}
                      className="rounded-lg bg-[var(--nx-accent)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                    >
                      Upload Banner
                    </button>
                    {bannerUrl && (
                      <button
                        type="button"
                        onClick={() => void handleRemoveBanner()}
                        className="rounded-lg bg-white/5 px-3 py-1.5 text-xs font-semibold text-[var(--nx-red)] hover:bg-[var(--nx-red)]/15 cursor-pointer"
                      >
                        Remove
                      </button>
                    )}
                  </div>
                </div>
                <div>
                  <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                    Display Name
                  </label>
                  <input
                    type="text"
                    value={displayName}
                    onChange={(e) => setDisplayName(e.target.value)}
                    className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                    Custom Status
                  </label>
                  <input
                    type="text"
                    value={statusText}
                    onChange={(e) => setStatusText(e.target.value)}
                    placeholder="Playing Valorant at 60 FPS..."
                    className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                    Presence
                  </label>
                  <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                    {(
                      [
                        ['online', 'Online', 'bg-[var(--nx-green)]'],
                        ['idle', 'Idle', 'bg-[var(--nx-amber)]'],
                        ['dnd', 'Do Not Disturb', 'bg-[var(--nx-red)]'],
                        ['invisible', 'Invisible', 'bg-[var(--nx-text-placeholder)]']
                      ] as const
                    ).map(([val, lbl, dot]) => (
                      <button
                        key={val}
                        type="button"
                        onClick={() => setPresence(val)}
                        className={`flex items-center gap-2 rounded-lg border px-3 py-2 text-xs font-medium cursor-pointer ${
                          presence === val
                            ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                            : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
                        }`}
                      >
                        <span className={`h-2.5 w-2.5 rounded-full ${dot}`} />
                        {lbl}
                      </button>
                    ))}
                  </div>
                </div>
                <button
                  type="submit"
                  className="rounded-lg bg-[var(--nx-accent)] px-4 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                >
                  Save Profile
                </button>
              </form>
            )}

            {tab === 'voice' && (
              <div className="max-w-xl space-y-5">
                <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                  <div>
                    <label className="mb-1.5 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Input Device (Microphone)
                    </label>
                    <select
                      aria-label="Input device (microphone)"
                      value={audioPrefs.inputDeviceId}
                      onChange={(e) => updateAudioPrefs({ inputDeviceId: e.target.value })}
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none ring-1 ring-white/10"
                    >
                      <option value="default">System Default</option>
                      {audioInputs.map((d) => (
                        <option key={d.deviceId} value={d.deviceId}>
                          {d.label || `Mic (${d.deviceId.slice(0, 6)})`}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div>
                    <label className="mb-1.5 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Output Device (Headset / Speakers)
                    </label>
                    <select
                      aria-label="Output device (speakers)"
                      value={audioPrefs.outputDeviceId}
                      onChange={(e) => updateAudioPrefs({ outputDeviceId: e.target.value })}
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none ring-1 ring-white/10"
                    >
                      <option value="default">System Default</option>
                      {audioOutputs.map((d) => (
                        <option key={d.deviceId} value={d.deviceId}>
                          {d.label || `Speaker (${d.deviceId.slice(0, 6)})`}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                {/* Mic Input Sensitivity & Live Level */}
                <div className="rounded-xl border border-white/10 bg-[var(--nx-bg-sidebar)] p-4 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="text-sm font-semibold text-white">Voice Activity Mode</span>
                    <label className="flex items-center gap-2 text-xs text-[var(--nx-text-muted)] cursor-pointer">
                      <input
                        type="checkbox"
                        checked={audioPrefs.pttEnabled}
                        onChange={(e) => updateAudioPrefs({ pttEnabled: e.target.checked })}
                        className="accent-[var(--nx-accent)]"
                      />
                      Use Push-to-Talk
                    </label>
                  </div>

                  {audioPrefs.pttEnabled ? (
                    <div className="flex items-center justify-between rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5">
                      <span className="text-xs text-[var(--nx-text-muted)]">Push-to-Talk Keybind</span>
                      <button
                        type="button"
                        onClick={() => setCapturingPtt(true)}
                        className="rounded-md bg-[var(--nx-accent)] px-3 py-1 text-xs font-bold text-white cursor-pointer"
                      >
                        {capturingPtt ? 'Press any key...' : audioPrefs.pttKey}
                      </button>
                    </div>
                  ) : (
                    <div className="space-y-2">
                      <div className="flex justify-between text-xs text-[var(--nx-text-faint)]">
                        <span>Noise Gate Threshold</span>
                        <span>{audioPrefs.vadThreshold}%</span>
                      </div>
                      <input
                        type="range"
                        aria-label="Noise gate threshold"
                        min={2}
                        max={60}
                        step={1}
                        value={audioPrefs.vadThreshold}
                        onChange={(e) =>
                          updateAudioPrefs({ vadThreshold: Number(e.target.value) })
                        }
                        className="w-full accent-[var(--nx-accent)]"
                      />
                      <div className="flex items-center gap-2 text-xs text-[var(--nx-text-muted)]">
                        <button type="button" aria-label="Decrease noise gate threshold"
                          className="rounded-md bg-[var(--nx-bg-input)] px-3 py-1.5 hover:bg-[var(--nx-bg-hover)]"
                          disabled={audioPrefs.vadThreshold <= 2}
                          onClick={() => updateAudioPrefs({ vadThreshold: Math.max(2, audioPrefs.vadThreshold - 1) })}>−</button>
                        <span className="flex-1">Lower values pick up quieter sounds.</span>
                        <button type="button" aria-label="Increase noise gate threshold"
                          className="rounded-md bg-[var(--nx-bg-input)] px-3 py-1.5 hover:bg-[var(--nx-bg-hover)]"
                          disabled={audioPrefs.vadThreshold >= 60}
                          onClick={() => updateAudioPrefs({ vadThreshold: Math.min(60, audioPrefs.vadThreshold + 1) })}>+</button>
                      </div>
                    </div>
                  )}
                </div>

                {/* Audio Processing Toggles */}
                <div className="space-y-2.5">
                  {(
                    [
                      ['echoCancellation', 'Echo Cancellation', 'Reduces speaker feedback'],
                      ['noiseSuppression', 'Noise Suppression', 'Filters background fan/keyboard noise'],
                      ['autoGainControl', 'Automatic Gain Control', 'Balances mic loudness'],
                      ['soundEffects', 'Voice & Call Sound Cues', 'Subtle chimes on join, leave, mute']
                    ] as const
                  ).map(([key, title, desc]) => (
                    <label
                      key={key}
                      className="flex items-center justify-between rounded-xl border border-white/10 bg-[var(--nx-bg-sidebar)] px-4 py-3 cursor-pointer"
                    >
                      <div>
                        <div className="text-sm font-medium text-white">{title}</div>
                        <div className="text-xs text-[var(--nx-text-faint)]">{desc}</div>
                      </div>
                      <input
                        type="checkbox"
                        checked={audioPrefs[key]}
                        onChange={(e) => updateAudioPrefs({ [key]: e.target.checked })}
                        className="h-4 w-4 accent-[var(--nx-accent)]"
                      />
                    </label>
                  ))}
                </div>
              </div>
            )}

            {tab === 'stream' && (
              <div className="max-w-xl space-y-4">
                <p className="text-xs text-[var(--nx-text-faint)]">
                  Configure your default Go Live settings. All native resolution &amp; 60 FPS options
                  are 100% free and processed locally on your machine.
                </p>

                <div className="grid grid-cols-2 gap-4">
                  <div>
                    <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Default Resolution
                    </label>
                    <select
                      value={streamDefaults.resolution}
                      onChange={(e) =>
                        updateStreamDefaults({ resolution: e.target.value as StreamResolution })
                      }
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none"
                    >
                      {RESOLUTION_OPTIONS.map((r) => (
                        <option key={r.value} value={r.value}>
                          {r.label}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div>
                    <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Default FPS
                    </label>
                    <select
                      value={streamDefaults.fps}
                      onChange={(e) =>
                        updateStreamDefaults({ fps: Number(e.target.value) as StreamFps })
                      }
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none"
                    >
                      {FPS_OPTIONS.map((f) => (
                        <option key={f} value={f}>
                          {f} FPS
                        </option>
                      ))}
                    </select>
                  </div>

                  <div>
                    <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Max Bitrate
                    </label>
                    <select
                      value={streamDefaults.maxBitrateKbps}
                      onChange={(e) =>
                        updateStreamDefaults({ maxBitrateKbps: Number(e.target.value) })
                      }
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none"
                    >
                      {BITRATE_PRESETS_KBPS.map((b) => (
                        <option key={b.kbps} value={b.kbps}>
                          {b.label} ({b.hint})
                        </option>
                      ))}
                    </select>
                  </div>

                  <div>
                    <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                      Preferred Codec
                    </label>
                    <select
                      value={streamDefaults.codec}
                      onChange={(e) =>
                        updateStreamDefaults({ codec: e.target.value as StreamCodec })
                      }
                      className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-sm text-white outline-none"
                    >
                      {CODEC_OPTIONS.map((c) => (
                        <option key={c.value} value={c.value}>
                          {c.label}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              </div>
            )}

            {tab === 'appearance' && (
              <div className="max-w-2xl space-y-4">
                <p className="text-sm text-[var(--nx-text-muted)]">
                  Pick the whole app's color identity. Every theme is free here — no Nitro required.
                  Changes apply instantly and are remembered on this device.
                </p>
                <div className="grid grid-cols-2 gap-3">
                  {THEMES.map((theme) => {
                    const selected = themeId === theme.id;
                    return (
                      <button
                        key={theme.id}
                        type="button"
                        onClick={() => {
                          applyTheme(theme.id);
                          setThemeId(theme.id);
                        }}
                        className={`rounded-xl border-2 p-3 text-left cursor-pointer transition ${
                          selected
                            ? 'border-[var(--nx-horn)] bg-[var(--nx-bg-sidebar)]'
                            : 'border-white/10 bg-[var(--nx-bg-sidebar)] hover:border-white/25'
                        }`}
                      >
                        <div
                          className="flex h-14 flex-col overflow-hidden rounded-lg"
                          style={{ background: theme.swatch.main }}
                        >
                          <div style={{ background: theme.swatch.sidebar }} className="h-2.5 shrink-0" />
                          <div className="flex items-center gap-2 px-2 pt-2">
                            <div
                              className="h-3 w-3 shrink-0 rounded-full"
                              style={{ background: theme.swatch.horn }}
                            />
                            <div
                              className="h-2 flex-1 rounded-full"
                              style={{ background: theme.swatch.accent }}
                            />
                          </div>
                        </div>
                        <div className="mt-2 text-sm font-semibold text-white">{theme.name}</div>
                        <div
                          className={`text-xs ${selected ? 'text-[var(--nx-green)]' : 'text-[var(--nx-text-faint)]'}`}
                        >
                          {selected ? '✓ Active' : 'Tap to apply'}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>
            )}

            {tab === 'network' && (
              <div className="max-w-xl space-y-5">
                <div className="rounded-xl border border-white/10 bg-[var(--nx-bg-sidebar)] p-4">
                  <h4 className="text-sm font-bold text-white">Share Your Local Host With Friends</h4>
                  <p className="mt-1 text-xs text-[var(--nx-text-faint)]">
                    Friends on your Wi-Fi/LAN or Tailscale mesh can paste any address below into Chrome,
                    Edge, or the Unicorn Desktop App to join free with P2P WebRTC media.
                  </p>
                  <p className="mt-2 text-xs text-[var(--nx-text-muted)]">
                    {serverNetworkInfo?.iceServers?.length
                      ? `Server ICE relay configured: ${serverNetworkInfo.iceServers
                          .flatMap((s) => s.urls)
                          .join(', ')} — direct calls will use it across NATs.`
                      : 'Server TURN relay: not configured on this host — cross-NAT calls use the built-in relay fallback. Hosts can set UNICORN_TURN_URL / UNICORN_TURN_USERNAME / UNICORN_TURN_CREDENTIAL (e.g. coturn) to enable direct relaying.'}
                  </p>
                  <div className="mt-3 space-y-2">
                    {serverNetworkInfo?.urls.map((entry) => (
                      <div
                        key={entry.url}
                        className="flex items-center justify-between rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2"
                      >
                        <div>
                          <div className="text-xs font-semibold text-white">{entry.label}</div>
                          <div className="font-mono text-xs text-[var(--nx-link)]">{entry.url}</div>
                        </div>
                        <button
                          type="button"
                          onClick={() => copyAddress(entry.url)}
                          className="inline-flex items-center gap-1 rounded-md bg-[var(--nx-bg-input)] px-2.5 py-1 text-xs font-medium text-white hover:bg-[var(--nx-bg-active)] cursor-pointer"
                        >
                          {copiedUrl === entry.url ? (
                            <>
                              <Check className="h-3.5 w-3.5 text-[var(--nx-green)]" /> Copied
                            </>
                          ) : (
                            <>
                              <Copy className="h-3.5 w-3.5" /> Copy
                            </>
                          )}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>

                <div className="rounded-xl border border-white/10 bg-[var(--nx-bg-sidebar)] p-4 space-y-3">
                  <label className="flex items-center justify-between cursor-pointer">
                    <div>
                      <div className="text-sm font-semibold text-white">
                        Enable Public STUN NAT Traversal
                      </div>
                      <div className="text-xs text-[var(--nx-text-faint)]">
                        Helps direct P2P connections across home routers (disable for strict LAN-only)
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={iceSettings.usePublicStun}
                      onChange={(e) => updateIceSettings({ usePublicStun: e.target.checked })}
                      className="h-4 w-4 accent-[var(--nx-accent)]"
                    />
                  </label>

                  <div className="space-y-3 border-t border-white/10 pt-3">
                    <div>
                      <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                        TURN Relay Server (Optional — bypasses strict ISP Symmetric NAT)
                      </label>
                      <input
                        type="text"
                        value={turnUrlInput}
                        onChange={(e) => setTurnUrlInput(e.target.value)}
                        placeholder="turn:your-turn-server.com:3478"
                        className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-xs text-white outline-none ring-1 ring-white/10"
                      />
                    </div>
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        value={turnUserInput}
                        onChange={(e) => setTurnUserInput(e.target.value)}
                        placeholder="TURN username"
                        className="rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-xs text-white outline-none ring-1 ring-white/10"
                      />
                      <input
                        type="password"
                        value={turnCredInput}
                        onChange={(e) => setTurnCredInput(e.target.value)}
                        placeholder="TURN password / credential"
                        className="rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-xs text-white outline-none ring-1 ring-white/10"
                      />
                    </div>
                    <div>
                      <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                        Extra STUN URLs (comma-separated)
                      </label>
                      <div className="flex gap-2">
                        <input
                          type="text"
                          value={customIceInput}
                          onChange={(e) => setCustomIceInput(e.target.value)}
                          placeholder="stun:stun.example.com:3478"
                          className="flex-1 rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2 text-xs text-white outline-none ring-1 ring-white/10"
                        />
                        <button
                          type="button"
                          onClick={() => {
                            updateIceSettings({
                              turnUrl: turnUrlInput.trim(),
                              turnUsername: turnUserInput.trim(),
                              turnCredential: turnCredInput,
                              customIceServers: customIceInput
                                .split(',')
                                .map((s) => s.trim())
                                .filter(Boolean)
                            });
                            showToast('ICE / TURN settings updated');
                          }}
                          className="rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-xs font-semibold text-white cursor-pointer"
                        >
                          Save
                        </button>
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
