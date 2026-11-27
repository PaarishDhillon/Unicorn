import { useEffect, useState } from 'react';
import {
  BITRATE_PRESETS_KBPS,
  CODEC_OPTIONS,
  FPS_OPTIONS,
  RESOLUTION_OPTIONS,
  type DesktopSourceInfo,
  type StreamQualityConfig
} from '@unicorn/shared';
import { Monitor, RefreshCw, Sparkles, Volume2, X, Zap } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';

export function GoLiveModal() {
  const {
    streamDefaults,
    updateStreamDefaults,
    startScreenShare,
    setActiveModal,
    showToast
  } = useAppStore();

  const isElectron = Boolean(window.unicornDesktop?.isElectron);
  const [sources, setSources] = useState<DesktopSourceInfo[]>([]);
  const [selectedSourceId, setSelectedSourceId] = useState<string>('');
  const [loadingSources, setLoadingSources] = useState(false);

  const [config, setConfig] = useState<StreamQualityConfig>({ ...streamDefaults });
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function loadSources() {
    if (!window.unicornDesktop) return;
    setLoadingSources(true);
    try {
      const list = await window.unicornDesktop.getDesktopSources();
      setSources(list);
      if (list.length > 0 && !list.some((s) => s.id === selectedSourceId)) {
        setSelectedSourceId(list[0].id);
        setConfig((c) => ({ ...c, sourceName: list[0].name }));
      }
    } finally {
      setLoadingSources(false);
    }
  }

  useEffect(() => {
    if (isElectron) {
      void loadSources();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isElectron]);

  async function handleStart() {
    setError(null);
    setStarting(true);
    try {
      updateStreamDefaults(config);
      await startScreenShare(config, isElectron ? selectedSourceId : undefined);
      setActiveModal(null);
      showToast(`Live at ${config.resolution === 'source' ? 'Native Source' : config.resolution} • ${config.fps} FPS`);
    } catch (err) {
      const msg = (err as Error).message || 'Screen capture cancelled';
      setError(msg);
    } finally {
      setStarting(false);
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs">
      <div className="flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-white/10 bg-[#2b2d31] shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-white/10 px-6 py-4">
          <div>
            <div className="flex items-center gap-2">
              <h3 className="text-lg font-bold text-white">Go Live — Local Source Stream</h3>
              <span className="inline-flex items-center gap-1 rounded-full bg-[#23a55a]/20 px-2.5 py-0.5 text-[11px] font-semibold text-[#3ba55d]">
                <Sparkles className="h-3 w-3" /> Free • No Caps
              </span>
            </div>
            <p className="mt-0.5 text-xs text-[#949ba4]">
              Processed directly on your GPU and sent P2P to friends watching your stream.
            </p>
          </div>
          <button
            type="button"
            onClick={() => setActiveModal(null)}
            className="rounded-lg p-1.5 text-[#949ba4] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto px-6 py-5 space-y-5">
          {/* Electron Native Source Picker */}
          {isElectron && (
            <div>
              <div className="mb-2 flex items-center justify-between">
                <span className="text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                  Select Screen or Window
                </span>
                <button
                  type="button"
                  onClick={() => void loadSources()}
                  className="inline-flex items-center gap-1 text-xs text-[#949ba4] hover:text-white cursor-pointer"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${loadingSources ? 'animate-spin' : ''}`} />
                  Refresh
                </button>
              </div>
              <div className="grid max-h-56 grid-cols-2 gap-2.5 overflow-y-auto pr-1 sm:grid-cols-3">
                {sources.map((src) => {
                  const selected = src.id === selectedSourceId;
                  return (
                    <button
                      key={src.id}
                      type="button"
                      onClick={() => {
                        setSelectedSourceId(src.id);
                        setConfig((c) => ({ ...c, sourceName: src.name }));
                      }}
                      className={`flex flex-col overflow-hidden rounded-xl border text-left transition cursor-pointer ${
                        selected
                          ? 'border-[#5865f2] bg-[#5865f2]/15 ring-2 ring-[#5865f2]'
                          : 'border-white/10 bg-[#1e1f22] hover:border-white/25'
                      }`}
                    >
                      <div className="relative aspect-video w-full bg-black">
                        <img
                          src={src.thumbnailDataUrl}
                          alt={src.name}
                          className="h-full w-full object-cover"
                        />
                        <span className="absolute left-1.5 top-1.5 rounded bg-black/75 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-white">
                          {src.kind}
                        </span>
                      </div>
                      <div className="flex items-center gap-1.5 px-2.5 py-2">
                        {src.appIconDataUrl ? (
                          <img src={src.appIconDataUrl} alt="" className="h-4 w-4 shrink-0" />
                        ) : (
                          <Monitor className="h-3.5 w-3.5 shrink-0 text-[#949ba4]" />
                        )}
                        <span className="truncate text-xs font-medium text-[#dbdee1]">
                          {src.name}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Resolution & FPS */}
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            <div>
              <label className="mb-2 block text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                Resolution
              </label>
              <div className="grid grid-cols-2 gap-2">
                {RESOLUTION_OPTIONS.map((opt) => {
                  const active = config.resolution === opt.value;
                  return (
                    <button
                      key={opt.value}
                      type="button"
                      onClick={() => setConfig((c) => ({ ...c, resolution: opt.value }))}
                      className={`rounded-lg border px-3 py-2 text-left transition cursor-pointer ${
                        active
                          ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                          : 'border-white/10 bg-[#1e1f22] text-[#b5bac1] hover:border-white/25'
                      } ${opt.value === 'source' ? 'col-span-2' : ''}`}
                    >
                      <div className="flex items-center justify-between text-xs font-bold">
                        <span>{opt.label}</span>
                        {opt.value === 'source' && (
                          <span className="rounded bg-[#23a55a]/25 px-1.5 py-0.5 text-[10px] text-[#3ba55d]">
                            BEST QUALITY
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 text-[11px] text-[#949ba4]">{opt.description}</div>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="space-y-4">
              <div>
                <label className="mb-2 block text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                  Frame Rate (Smooth 60 FPS)
                </label>
                <div className="grid grid-cols-2 gap-2">
                  {FPS_OPTIONS.map((fps) => {
                    const active = config.fps === fps;
                    return (
                      <button
                        key={fps}
                        type="button"
                        onClick={() => setConfig((c) => ({ ...c, fps }))}
                        className={`rounded-lg border py-2.5 text-center transition cursor-pointer ${
                          active
                            ? 'border-[#5865f2] bg-[#5865f2] text-white font-bold shadow-md'
                            : 'border-white/10 bg-[#1e1f22] text-[#b5bac1] hover:border-white/25'
                        }`}
                      >
                        <div className="text-sm font-bold">{fps}</div>
                        <div className="text-[10px] opacity-80">FPS</div>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div>
                <label className="mb-2 block text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                  Max Bitrate (Local / P2P)
                </label>
                <div className="grid grid-cols-3 gap-2">
                  {BITRATE_PRESETS_KBPS.map((b) => {
                    const active = config.maxBitrateKbps === b.kbps;
                    return (
                      <button
                        key={b.kbps}
                        type="button"
                        onClick={() => setConfig((c) => ({ ...c, maxBitrateKbps: b.kbps }))}
                        className={`rounded-lg border px-2.5 py-2 text-left transition cursor-pointer ${
                          active
                            ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                            : 'border-white/10 bg-[#1e1f22] text-[#b5bac1] hover:border-white/25'
                        }`}
                      >
                        <div className="text-xs font-bold">{b.label}</div>
                        <div className="text-[10px] text-[#949ba4]">{b.hint}</div>
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>

          {/* Codec, Priority & Audio */}
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            <div>
              <label className="mb-2 block text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                Hardware Video Codec
              </label>
              <select
                value={config.codec}
                onChange={(e) =>
                  setConfig((c) => ({ ...c, codec: e.target.value as StreamQualityConfig['codec'] }))
                }
                className="w-full rounded-lg border border-white/10 bg-[#1e1f22] px-3 py-2 text-sm text-white outline-none focus:border-[#5865f2]"
              >
                {CODEC_OPTIONS.map((c) => (
                  <option key={c.value} value={c.value}>
                    {c.label} — {c.description}
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label className="mb-2 block text-xs font-bold uppercase tracking-wider text-[#b5bac1]">
                Encoder Priority
              </label>
              <div className="grid grid-cols-2 gap-2">
                <button
                  type="button"
                  onClick={() =>
                    setConfig((c) => ({ ...c, degradationPreference: 'maintain-framerate' }))
                  }
                  className={`rounded-lg border px-3 py-2 text-left text-xs transition cursor-pointer ${
                    config.degradationPreference === 'maintain-framerate'
                      ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                      : 'border-white/10 bg-[#1e1f22] text-[#b5bac1]'
                  }`}
                >
                  <div className="font-bold">Smooth 60 FPS</div>
                  <div className="text-[10px] text-[#949ba4]">Games &amp; video</div>
                </button>
                <button
                  type="button"
                  onClick={() =>
                    setConfig((c) => ({ ...c, degradationPreference: 'maintain-resolution' }))
                  }
                  className={`rounded-lg border px-3 py-2 text-left text-xs transition cursor-pointer ${
                    config.degradationPreference === 'maintain-resolution'
                      ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                      : 'border-white/10 bg-[#1e1f22] text-[#b5bac1]'
                  }`}
                >
                  <div className="font-bold">Sharp Native Text</div>
                  <div className="text-[10px] text-[#949ba4]">Code &amp; desktop</div>
                </button>
              </div>
            </div>
          </div>

          {/* System Audio Toggle */}
          <label className="flex items-center justify-between rounded-xl border border-white/10 bg-[#1e1f22] px-4 py-3 cursor-pointer">
            <div className="flex items-center gap-3">
              <Volume2 className="h-5 w-5 text-[#5865f2]" />
              <div>
                <div className="text-sm font-semibold text-white">Share System / Game Audio</div>
                <div className="text-xs text-[#949ba4]">
                  Stereo 48kHz Opus loopback audio (320 kbps) alongside voice chat
                </div>
              </div>
            </div>
            <input
              type="checkbox"
              checked={config.includeSystemAudio}
              onChange={(e) => setConfig((c) => ({ ...c, includeSystemAudio: e.target.checked }))}
              className="h-4 w-4 accent-[#5865f2]"
            />
          </label>

          {error && (
            <div className="rounded-lg bg-[#f23f43]/15 px-3.5 py-2 text-xs text-[#ff7b7e] ring-1 ring-[#f23f43]/30">
              {error}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-white/10 bg-[#232428] px-6 py-4">
          <div className="flex items-center gap-2 text-xs text-[#949ba4]">
            <Zap className="h-4 w-4 text-[#f0b232]" />
            <span>
              {config.resolution === 'source' ? 'Native Source' : config.resolution} • {config.fps}{' '}
              FPS • {config.maxBitrateKbps / 1000} Mbps
            </span>
          </div>
          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={() => setActiveModal(null)}
              className="rounded-lg px-4 py-2 text-sm font-medium text-[#dbdee1] hover:bg-white/10 cursor-pointer"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={starting || (isElectron && !selectedSourceId)}
              onClick={() => void handleStart()}
              className="rounded-lg bg-[#5865f2] px-5 py-2 text-sm font-semibold text-white transition hover:bg-[#4752c4] disabled:opacity-50 cursor-pointer"
            >
              {starting ? 'Starting Capture...' : 'Go Live'}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
