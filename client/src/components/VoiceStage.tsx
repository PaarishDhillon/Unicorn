import { useEffect, useMemo, useRef, useState } from 'react';
import {
  BITRATE_PRESETS_KBPS,
  FPS_OPTIONS,
  RESOLUTION_OPTIONS,
  type StreamFps,
  type StreamResolution
} from '@unicorn/shared';
import {
  Activity,
  Eye,
  EyeOff,
  HeadphoneOff,
  Maximize2,
  MessageSquare,
  Minimize2,
  MicOff,
  MonitorOff,
  MonitorUp,
  PictureInPicture2,
  Radio,
  Video,
  VideoOff,
  Volume2,
  VolumeX
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { audioEngine } from '../webrtc/audioEngine';
import { Avatar } from './Avatar';

export function VoiceStage() {
  const {
    user,
    servers,
    voiceChannelId,
    voiceChannelName,
    voiceParticipantsByChannel,
    isStreaming,
    localStreamMeta,
    localScreenStream,
    localCameraStream,
    watchedStreamerIds,
    focusedStreamerId,
    remoteScreenStreams,
    remoteCameraStreams,
    setCameraEnabled,
    telemetry,
    peerStatuses,
    audioPrefs,
    deafened,
    toggleDeafen,
    setShowVoiceStage,
    setActiveModal,
    updateScreenShare,
    stopScreenShare,
    watchStream,
    unwatchStream,
    setFocusedStreamerId,
    setStageSpeaker,
    openUserContextMenu,
    userVolumes,
    streamVolumes,
    setUserVolume,
    setStreamVolume,
    showToast
  } = useAppStore();

  const participants = voiceChannelId ? voiceParticipantsByChannel[voiceChannelId] ?? [] : [];
  const activeStreamers = participants.filter((p) => p.streaming && p.streamMeta);

  // Stage channel state (owner promotes speakers; audience listens muted)
  const stageChannel = voiceChannelId
    ? (servers.flatMap((s) => s.channels).find((c) => c.id === voiceChannelId) ?? null)
    : null;
  const isStageChannel = Boolean(stageChannel?.isStage);
  const myStageRole = participants.find((p) => p.userId === user?.id)?.stageRole ?? null;
  const isAudience = myStageRole === 'audience';
  const stageServer = stageChannel?.serverId
    ? (servers.find((s) => s.server.id === stageChannel.serverId) ?? null)
    : null;
  const isStageOwner = Boolean(stageServer && user && stageServer.server.ownerId === user.id);

  const [showStats, setShowStats] = useState(true);
  const [streamMuted, setStreamMuted] = useState(false);
  const [autoplayMuted, setAutoplayMuted] = useState(false);
  const [volumeOpenFor, setVolumeOpenFor] = useState<string | null>(null);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [isPseudoFullscreen, setIsPseudoFullscreen] = useState(false);
  const [pendingFullscreenFor, setPendingFullscreenFor] = useState<string | null>(null);

  const theaterContainerRef = useRef<HTMLDivElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);

  // Determine which stream to render in the main theater
  const effectiveFocusedId = useMemo(() => {
    if (focusedStreamerId) {
      if (focusedStreamerId === user?.id && localScreenStream) return focusedStreamerId;
      if (watchedStreamerIds.includes(focusedStreamerId)) return focusedStreamerId;
    }
    if (watchedStreamerIds.length > 0) return watchedStreamerIds[0];
    if (isStreaming && user) return user.id;
    return null;
  }, [focusedStreamerId, user, localScreenStream, watchedStreamerIds, isStreaming]);

  // Per-streamer remembered stream volume (defaults to 100%)
  const streamVolume = effectiveFocusedId ? (streamVolumes[effectiveFocusedId] ?? 1) : 1;

  const isViewingOwnPreview = Boolean(effectiveFocusedId && effectiveFocusedId === user?.id);
  const focusedStream: MediaStream | null = isViewingOwnPreview
    ? localScreenStream
    : effectiveFocusedId
      ? remoteScreenStreams[effectiveFocusedId] ?? null
      : null;

  const focusedParticipant = participants.find((p) => p.userId === effectiveFocusedId) ?? null;

  useEffect(() => {
    const el = videoRef.current;
    if (!el) return;
    if (el.srcObject !== focusedStream) {
      el.srcObject = focusedStream;
      setAutoplayMuted(false);
    }
    const effectiveMuted = isViewingOwnPreview || deafened || streamMuted || autoplayMuted;
    el.muted = effectiveMuted;
    el.volume = isViewingOwnPreview ? 0 : streamVolume;

    const sinkEl = el as HTMLVideoElement & { setSinkId?: (id: string) => Promise<void> };
    if (typeof sinkEl.setSinkId === 'function') {
      const targetSink =
        audioPrefs.outputDeviceId && audioPrefs.outputDeviceId !== 'default'
          ? audioPrefs.outputDeviceId
          : '';
      void sinkEl.setSinkId(targetSink).catch(() => undefined);
    }

    if (!isViewingOwnPreview && effectiveFocusedId) {
      audioEngine.setUserVolume(`screen:${effectiveFocusedId}`, effectiveMuted ? 0 : streamVolume);
    }
    if (focusedStream) {
      void el.play().catch(() => {
        // Browser autoplay blocked unmuted video; start playback muted and prompt unmute.
        // If even that fails (track not producing frames yet), keep retrying
        // on every gesture until actually playing — a one-shot retry gets
        // consumed while the video is still black.
        el.muted = true;
        setAutoplayMuted(true);
        const retryPlay = () => {
          if (!el.paused) {
            window.removeEventListener('pointerdown', retryPlay);
            window.removeEventListener('keydown', retryPlay);
            return;
          }
          void el
            .play()
            .then(() => {
              window.removeEventListener('pointerdown', retryPlay);
              window.removeEventListener('keydown', retryPlay);
            })
            .catch(() => undefined);
        };
        void el.play().catch(() => {
          window.addEventListener('pointerdown', retryPlay);
          window.addEventListener('keydown', retryPlay);
        });
      });
    }
  }, [
    focusedStream,
    effectiveFocusedId,
    isViewingOwnPreview,
    deafened,
    streamMuted,
    autoplayMuted,
    streamVolume,
    audioPrefs.outputDeviceId
  ]);

  // Gather telemetry for the focused stream
  const focusedTelemetry = useMemo(() => {
    if (!effectiveFocusedId) return null;
    if (isViewingOwnPreview) {
      // Pick first outbound telemetry if a watcher exists
      const outbound = Object.values(telemetry).find((t) => t.role === 'sender');
      if (outbound) return outbound;
      // Fallback to local track capture settings before any watcher connects
      const track = localScreenStream?.getVideoTracks()[0];
      const s = track?.getSettings();
      if (!s) return null;
      return {
        role: 'sender' as const,
        targetUserId: effectiveFocusedId,
        fps: Math.round((s.frameRate ?? localStreamMeta?.fps ?? 0) * 10) / 10,
        width: s.width ?? 0,
        height: s.height ?? 0,
        bitrateMbps: 0,
        rttMs: 0,
        packetLossPct: 0,
        jitterMs: 0,
        codec: localStreamMeta?.codec ?? 'auto',
        encoderImpl: 'Waiting for viewer',
        encodeTimeMs: 0,
        framesDropped: 0,
        timestamp: Date.now()
      };
    }
    return telemetry[`screen:in:${effectiveFocusedId}`] ?? null;
  }, [effectiveFocusedId, isViewingOwnPreview, telemetry, localScreenStream, localStreamMeta]);

  // Track fullscreen state so the button can swap between enter/exit labels
  useEffect(() => {
    const onChange = () => setIsFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener('fullscreenchange', onChange);
    return () => document.removeEventListener('fullscreenchange', onChange);
  }, []);

  // Esc exits pseudo-fullscreen; leaving the stream also clears it
  useEffect(() => {
    if (!isPseudoFullscreen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setIsPseudoFullscreen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [isPseudoFullscreen]);
  useEffect(() => {
    if (!effectiveFocusedId) setIsPseudoFullscreen(false);
  }, [effectiveFocusedId]);

  const isAnyFullscreen = isFullscreen || isPseudoFullscreen;

  async function enterFullscreen(el: HTMLElement) {
    // Electron's requestFullscreen() can resolve without actually entering
    // fullscreen, so go straight to pseudo-fullscreen there (the window is
    // already maximized, so fixed inset-0 looks/networks identically).
    if (window.unicornDesktop?.isElectron) {
      setIsPseudoFullscreen(true);
      return;
    }
    try {
      await el.requestFullscreen();
      // Safety net: if the browser silently no-opped, fall back to pseudo
      window.setTimeout(() => {
        if (!document.fullscreenElement) {
          setIsPseudoFullscreen(true);
        }
      }, 300);
    } catch {
      // Native fullscreen unavailable/rejected: CSS pseudo-fullscreen always works
      setIsPseudoFullscreen(true);
    }
  }

  async function toggleFullscreen() {
    const el = theaterContainerRef.current;
    if (!el) return;
    if (isPseudoFullscreen) {
      setIsPseudoFullscreen(false);
      return;
    }
    if (document.fullscreenElement) {
      await document.exitFullscreen().catch(() => undefined);
      return;
    }
    await enterFullscreen(el);
  }

  // "Watch in fullscreen" from a stream card: focus that stream in the
  // theater first, then go fullscreen once it becomes the focused stream.
  useEffect(() => {
    if (!pendingFullscreenFor || effectiveFocusedId !== pendingFullscreenFor) return;
    const el = theaterContainerRef.current;
    if (!el) return;
    setPendingFullscreenFor(null);
    if (!document.fullscreenElement && !isPseudoFullscreen) {
      void enterFullscreen(el);
    }
  }, [pendingFullscreenFor, effectiveFocusedId]);

  function watchInFullscreen(userId: string) {
    if (userId === user?.id) {
      setFocusedStreamerId(userId);
    } else {
      watchStream(userId);
    }
    setPendingFullscreenFor(userId);
  }

  async function togglePiP() {
    const el = videoRef.current;
    if (!el || !document.pictureInPictureEnabled) return;
    if (document.pictureInPictureElement) {
      await document.exitPictureInPicture();
    } else {
      await el.requestPictureInPicture();
    }
  }

  function handleUserVolumeChange(userId: string, pct: number) {
    setUserVolume(userId, pct / 100);
  }

  return (
    <div className="flex h-full flex-1 flex-col bg-[#1a1b1e]">
      {/* Header */}
      <header className="flex h-12 shrink-0 items-center justify-between border-b border-white/10 bg-[var(--nx-bg-sidebar)] px-4">
        <div className="flex items-center gap-2.5">
          <Radio className="h-4 w-4 text-[var(--nx-green)]" />
          <span className="font-bold text-white">{voiceChannelName ?? 'Voice Channel'}</span>
          <span className="rounded-full bg-white/10 px-2 py-0.5 text-xs text-[var(--nx-text-muted)]">
            {participants.length} connected
          </span>
          {isStageChannel && (
            <span className="rounded-full bg-[var(--nx-amber)]/20 px-2 py-0.5 text-xs font-semibold text-[var(--nx-amber)]">
              Stage • {isAudience ? 'Audience' : 'Speaker'}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowStats((s) => !s)}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition cursor-pointer ${
              showStats ? 'bg-[var(--nx-accent)]/25 text-white' : 'bg-white/5 text-[var(--nx-text-muted)] hover:text-white'
            }`}
          >
            <Activity className="h-3.5 w-3.5" />
            Telemetry HUD
          </button>

          {!isStreaming ? (
            <button
              type="button"
              disabled={isAudience}
              onClick={() => setActiveModal('goLive')}
              title={isAudience ? 'Audience members cannot stream — ask the host to promote you' : undefined}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--nx-accent)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
            >
              <MonitorUp className="h-3.5 w-3.5" />
              Share Screen (60 FPS)
            </button>
          ) : (
            <button
              type="button"
              onClick={stopScreenShare}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--nx-red)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-red-hover)] cursor-pointer"
            >
              <MonitorOff className="h-3.5 w-3.5" />
              Stop Stream
            </button>
          )}

          <button
            type="button"
            disabled={isAudience}
            onClick={() => {
              void setCameraEnabled(!localCameraStream).catch((err) => {
                showToast(err instanceof Error ? err.message : 'Camera failed to start', 'error');
              });
            }}
            title={isAudience ? 'Audience members cannot use camera — ask the host to promote you' : undefined}
            className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold text-white cursor-pointer disabled:opacity-50 ${
              localCameraStream ? 'bg-[var(--nx-red)] hover:bg-[var(--nx-red-hover)]' : 'bg-white/10 hover:bg-white/20'
            }`}
          >
            {localCameraStream ? <VideoOff className="h-3.5 w-3.5" /> : <Video className="h-3.5 w-3.5" />}
            {localCameraStream ? 'Camera Off' : 'Camera'}
          </button>

          <button
            type="button"
            onClick={() => setShowVoiceStage(false)}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--nx-bg-input)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-bg-active)] cursor-pointer"
          >
            <MessageSquare className="h-3.5 w-3.5" />
            Text Chat
          </button>
        </div>
      </header>

      {/* Main Content */}
      <div className="flex flex-1 flex-col overflow-y-auto p-4 gap-4">
        {deafened && (
          <div className="flex items-center justify-between rounded-xl border border-[var(--nx-red)]/30 bg-[var(--nx-red)]/10 px-4 py-2.5 text-sm text-[var(--nx-red-bright)]">
            <span>You're deafened — you can't hear voice or stream audio right now.</span>
            <button
              type="button"
              onClick={toggleDeafen}
              className="rounded-lg bg-[var(--nx-red)] px-2.5 py-1 text-xs font-semibold text-white hover:bg-[var(--nx-red-hover)] cursor-pointer"
            >
              Undeafen
            </button>
          </div>
        )}

        {isStageChannel && isAudience && (
          <div className="rounded-xl border border-[var(--nx-amber)]/30 bg-[var(--nx-amber)]/10 px-4 py-2.5 text-sm text-[var(--nx-amber)]">
            You're in the audience — you're muted. The server host can promote you to speaker.
          </div>
        )}

        {/* Stream Theater */}
        {effectiveFocusedId && (
          <div
            ref={theaterContainerRef}
            className={`stream-theater relative flex flex-col overflow-hidden rounded-2xl border border-white/10 bg-black shadow-2xl ${isPseudoFullscreen ? 'stream-theater-pseudo' : ''}`}
          >
            <div
              className="stream-theater-video relative aspect-video max-h-[64vh] w-full cursor-pointer bg-black flex items-center justify-center"
              onClick={() => void toggleFullscreen()}
              title="Click to toggle fullscreen"
            >
              {focusedStream ? (
                <video
                  ref={videoRef}
                  autoPlay
                  playsInline
                  className="h-full w-full object-contain"
                />
              ) : (
                <div className="text-sm text-[var(--nx-text-faint)]">Connecting P2P video stream...</div>
              )}

              {/* Live Badge */}
              <div className="absolute left-3 top-3 flex flex-wrap items-center gap-2">
                <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--nx-red)] px-2 py-0.5 text-[11px] font-bold text-white shadow">
                  <span className="h-1.5 w-1.5 rounded-full bg-white animate-pulse" />
                  LIVE
                </span>
                <span className="rounded-md bg-black/70 px-2.5 py-0.5 text-xs font-semibold text-white backdrop-blur">
                  {focusedParticipant?.user.displayName ?? 'Stream'} •{' '}
                  {focusedParticipant?.streamMeta?.sourceName ?? 'Screen'}
                </span>
                {!isViewingOwnPreview && effectiveFocusedId && (
                  <span className="rounded-md bg-black/70 px-2 py-0.5 text-[11px] font-medium text-[var(--nx-text-body)] backdrop-blur">
                    {peerStatuses[`screen:in:${effectiveFocusedId}`] === 'p2p'
                      ? 'Direct P2P'
                      : peerStatuses[`screen:in:${effectiveFocusedId}`] === 'relay'
                        ? 'Tunnel Relay (NAT Bypass)'
                        : 'Connecting...'}
                  </span>
                )}
              </div>

              {autoplayMuted && !isViewingOwnPreview && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    setAutoplayMuted(false);
                    setStreamMuted(false);
                    if (videoRef.current) {
                      videoRef.current.muted = false;
                      void videoRef.current.play().catch(() => undefined);
                    }
                  }}
                  className="absolute bottom-4 left-1/2 -translate-x-1/2 rounded-full bg-[var(--nx-accent)] px-4 py-1.5 text-xs font-semibold text-white shadow-lg hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                >
                  Click to Unmute Stream Audio
                </button>
              )}

              {deafened && !isViewingOwnPreview && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    toggleDeafen();
                  }}
                  title="Deafen mutes all voice and stream audio. Click to undeafen."
                  className={`absolute left-1/2 -translate-x-1/2 rounded-full bg-[var(--nx-red)] px-4 py-1.5 text-xs font-semibold text-white shadow-lg hover:bg-[var(--nx-red-hover)] cursor-pointer ${
                    autoplayMuted ? 'bottom-16' : 'bottom-4'
                  }`}
                >
                  You're deafened — click to undeafen &amp; hear audio
                </button>
              )}

              {/* Telemetry Stats HUD */}
              {showStats && focusedTelemetry && (
                <div className="absolute right-3 top-3 w-56 rounded-xl border border-white/15 bg-black/75 p-3 text-[11px] text-[var(--nx-text-body)] backdrop-blur-md shadow-lg">
                  <div className="mb-1.5 flex items-center justify-between border-b border-white/10 pb-1">
                    <span className="font-bold uppercase tracking-wider text-[var(--nx-text-faint)]">
                      Stream Telemetry
                    </span>
                    <span
                      className={`font-bold ${
                        focusedTelemetry.fps >= 55
                          ? 'text-[var(--nx-green)]'
                          : focusedTelemetry.fps >= 28
                            ? 'text-[var(--nx-amber)]'
                            : 'text-[var(--nx-red)]'
                      }`}
                    >
                      {focusedTelemetry.fps} FPS
                    </span>
                  </div>
                  <div className="space-y-1 font-mono">
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Resolution</span>
                      <span>
                        {focusedTelemetry.width > 0
                          ? `${focusedTelemetry.width}×${focusedTelemetry.height}`
                          : 'Negotiating'}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Bitrate</span>
                      <span>{focusedTelemetry.bitrateMbps} Mbps</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Ping (RTT)</span>
                      <span>{focusedTelemetry.rttMs} ms</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Loss / Jitter</span>
                      <span>
                        {focusedTelemetry.packetLossPct}% / {focusedTelemetry.jitterMs}ms
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Codec</span>
                      <span className="truncate max-w-[115px]">{focusedTelemetry.codec}</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[var(--nx-text-faint)]">Pipeline</span>
                      <span className="truncate max-w-[115px]" title={focusedTelemetry.encoderImpl}>
                        {focusedTelemetry.encoderImpl}
                      </span>
                    </div>
                    {focusedTelemetry.role === 'sender' && focusedTelemetry.encodeTimeMs > 0 && (
                      <div className="flex justify-between">
                        <span className="text-[var(--nx-text-faint)]">Encode/Frame</span>
                        <span>{focusedTelemetry.encodeTimeMs} ms</span>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>

            {/* Theater Bottom Controls */}
            <div className="flex flex-wrap items-center justify-between gap-3 bg-[var(--nx-bg-rail)] px-4 py-2.5">
              <div className="flex items-center gap-3">
                {!isViewingOwnPreview ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setStreamMuted((m) => !m)}
                      className="rounded p-1 text-[var(--nx-text-body)] hover:bg-white/10 cursor-pointer"
                      title={streamMuted ? 'Unmute Stream Audio' : 'Mute Stream Audio'}
                    >
                      {streamMuted ? (
                        <VolumeX className="h-4 w-4 text-[var(--nx-red)]" />
                      ) : (
                        <Volume2 className="h-4 w-4" />
                      )}
                    </button>
                    <input
                      type="range"
                      min={0}
                      max={100}
                      value={streamMuted ? 0 : Math.round(streamVolume * 100)}
                      onChange={(e) => {
                        setStreamMuted(false);
                        if (effectiveFocusedId) {
                          setStreamVolume(effectiveFocusedId, Number(e.target.value) / 100);
                        }
                      }}
                      className="w-24 accent-[var(--nx-accent)]"
                      title="Stream Audio Volume"
                    />
                    <button
                      type="button"
                      onClick={() => unwatchStream(effectiveFocusedId)}
                      className="inline-flex items-center gap-1 rounded-md bg-white/10 px-2.5 py-1 text-xs font-medium text-white hover:bg-white/20 cursor-pointer"
                    >
                      <EyeOff className="h-3.5 w-3.5" />
                      Leave Stream
                    </button>
                  </>
                ) : (
                  <div className="flex flex-wrap items-center gap-2 text-xs">
                    <span className="font-semibold text-[var(--nx-text-faint)]">Live FPS:</span>
                    {FPS_OPTIONS.map((fps) => (
                      <button
                        key={fps}
                        type="button"
                        onClick={() => void updateScreenShare({ fps: fps as StreamFps })}
                        className={`rounded px-2 py-1 font-semibold cursor-pointer ${
                          localStreamMeta?.fps === fps
                            ? 'bg-[var(--nx-accent)] text-white'
                            : 'bg-[var(--nx-bg-sidebar)] text-[var(--nx-text-muted)] hover:text-white'
                        }`}
                      >
                        {fps}
                      </button>
                    ))}
                    <span className="ml-2 font-semibold text-[var(--nx-text-faint)]">Bitrate:</span>
                    <select
                      value={localStreamMeta?.maxBitrateKbps ?? 25000}
                      onChange={(e) =>
                        void updateScreenShare({ maxBitrateKbps: Number(e.target.value) })
                      }
                      className="rounded bg-[var(--nx-bg-sidebar)] px-2 py-1 text-xs text-white outline-none"
                    >
                      {BITRATE_PRESETS_KBPS.map((b) => (
                        <option key={b.kbps} value={b.kbps}>
                          {b.label}
                        </option>
                      ))}
                    </select>
                    <span className="ml-2 font-semibold text-[var(--nx-text-faint)]">Quality:</span>
                    <select
                      value={localStreamMeta?.resolution ?? 'source'}
                      onChange={(e) =>
                        void updateScreenShare({ resolution: e.target.value as StreamResolution })
                      }
                      className="rounded bg-[var(--nx-bg-sidebar)] px-2 py-1 text-xs text-white outline-none"
                      title="Stream resolution (applies live)"
                    >
                      {RESOLUTION_OPTIONS.map((r) => (
                        <option key={r.value} value={r.value}>
                          {r.label}
                        </option>
                      ))}
                    </select>
                    <button
                      type="button"
                      onClick={() =>
                        void updateScreenShare({
                          includeSystemAudio: !(localStreamMeta?.includeSystemAudio ?? false)
                        })
                      }
                      title="Toggle system audio sharing (applies live)"
                      className={`ml-2 inline-flex items-center gap-1 rounded px-2 py-1 font-semibold cursor-pointer ${
                        localStreamMeta?.includeSystemAudio
                          ? 'bg-[var(--nx-accent)] text-white'
                          : 'bg-[var(--nx-bg-sidebar)] text-[var(--nx-text-muted)] hover:text-white'
                      }`}
                    >
                      {localStreamMeta?.includeSystemAudio ? (
                        <Volume2 className="h-3.5 w-3.5" />
                      ) : (
                        <VolumeX className="h-3.5 w-3.5" />
                      )}
                      Sound
                    </button>
                  </div>
                )}
              </div>

              <div className="flex items-center gap-2">
                {/* Switcher if multiple streams */}
                {activeStreamers.map((s) => (
                  <button
                    key={s.userId}
                    type="button"
                    onClick={() =>
                      s.userId === user?.id
                        ? setFocusedStreamerId(s.userId)
                        : watchStream(s.userId)
                    }
                    className={`rounded-md px-2.5 py-1 text-xs font-medium cursor-pointer ${
                      effectiveFocusedId === s.userId
                        ? 'bg-[var(--nx-accent)] text-white'
                        : 'bg-[var(--nx-bg-sidebar)] text-[var(--nx-text-muted)] hover:text-white'
                    }`}
                  >
                    {s.user.displayName} (
                    {s.streamMeta?.kind === 'camera'
                      ? 'Camera • 30 FPS'
                      : `${s.streamMeta?.fps} FPS`}
                    )
                  </button>
                ))}
                <button
                  type="button"
                  onClick={() => void togglePiP()}
                  title="Picture-in-Picture"
                  className="rounded p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <PictureInPicture2 className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  onClick={() => void toggleFullscreen()}
                  title={isAnyFullscreen ? 'Exit Fullscreen' : 'View Stream in Fullscreen'}
                  className="inline-flex items-center gap-1.5 rounded-md bg-[var(--nx-accent)] px-2.5 py-1 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                >
                  {isAnyFullscreen ? (
                    <Minimize2 className="h-3.5 w-3.5" />
                  ) : (
                    <Maximize2 className="h-3.5 w-3.5" />
                  )}
                  {isAnyFullscreen ? 'Exit Fullscreen' : 'Fullscreen'}
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Active Live Streams Banner when not yet watching */}
        {activeStreamers.length > 0 && (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
            {activeStreamers.map((s) => {
              const isSelf = s.userId === user?.id;
              const isWatching = watchedStreamerIds.includes(s.userId);
              const meta = s.streamMeta!;
              return (
                <div
                  key={s.userId}
                  className="flex cursor-pointer items-center justify-between rounded-xl border border-white/10 bg-[var(--nx-bg-sidebar)] p-3 hover:border-white/25"
                  title={isSelf ? 'Preview stream' : isWatching ? 'Focus stream' : 'Watch stream'}
                  onClick={() => {
                    if (isSelf) {
                      setFocusedStreamerId(s.userId);
                    } else {
                      watchStream(s.userId);
                    }
                  }}
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <Avatar user={s.user} size="md" showPresence={false} speaking={s.speaking} />
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-sm font-semibold text-white">
                          {s.user.displayName}
                        </span>
                        <span className="rounded bg-[var(--nx-red)] px-1.5 py-0.5 text-[10px] font-bold text-white">
                          LIVE
                        </span>
                      </div>
                      <div className="truncate text-xs text-[var(--nx-text-faint)]">
                        {meta.kind === 'camera' ? (
                          <>Camera • 30 FPS • {meta.maxBitrateKbps / 1000} Mbps</>
                        ) : (
                          <>
                            {meta.resolution === 'source'
                              ? meta.actualWidth && meta.actualHeight
                                ? `${meta.actualWidth}×${meta.actualHeight}`
                                : 'Source'
                              : meta.resolution}{' '}
                            • {meta.fps} FPS • {meta.maxBitrateKbps / 1000} Mbps
                          </>
                        )}
                      </div>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    {!isSelf ? (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          if (isWatching) {
                            unwatchStream(s.userId);
                          } else {
                            watchStream(s.userId);
                          }
                        }}
                        className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition cursor-pointer ${
                          isWatching
                            ? 'bg-[var(--nx-bg-input)] text-white hover:bg-[var(--nx-bg-active)]'
                            : 'bg-[var(--nx-green)] text-white hover:bg-[var(--nx-green-hover)]'
                        }`}
                      >
                        {isWatching ? (
                          <>
                            <EyeOff className="h-3.5 w-3.5" /> Watching
                          </>
                        ) : (
                          <>
                            <Eye className="h-3.5 w-3.5" /> Watch Stream
                          </>
                        )}
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setFocusedStreamerId(s.userId);
                        }}
                        className="rounded-lg bg-[var(--nx-bg-input)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-bg-active)] cursor-pointer"
                      >
                        Preview
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        watchInFullscreen(s.userId);
                      }}
                      title="Watch in Fullscreen"
                      className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--nx-accent)] px-2.5 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                    >
                      <Maximize2 className="h-3.5 w-3.5" />
                      Fullscreen
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {/* Participant Voice Cards */}
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
          {participants.map((p) => {
            const isSelf = p.userId === user?.id;
            const volPct = Math.round((userVolumes[p.userId] ?? 1) * 100);
            const showVol = volumeOpenFor === p.userId;
            const cameraStream = isSelf
              ? localCameraStream
              : remoteCameraStreams[p.userId] ?? null;

            return (
              <div
                key={p.userId}
                className={`relative flex flex-col items-center justify-center rounded-2xl border bg-[var(--nx-bg-elevated)] p-5 transition ${
                  p.speaking
                    ? 'border-[var(--nx-green)] shadow-[0_0_20px_rgba(35,165,90,0.2)]'
                    : 'border-white/10'
                } ${p.streaming ? 'cursor-pointer hover:border-white/25' : ''}`}
                title={p.streaming && p.streamMeta?.kind !== 'camera' ? 'Watch stream' : undefined}
                onClick={
                  p.streaming && p.streamMeta?.kind !== 'camera'
                    ? () => {
                        if (isSelf) {
                          setFocusedStreamerId(p.userId);
                        } else {
                          watchStream(p.userId);
                        }
                      }
                    : undefined
                }
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData('text/plain', p.userId);
                  e.dataTransfer.effectAllowed = 'move';
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  openUserContextMenu(p.userId, e.clientX, e.clientY);
                }}
              >
                {cameraStream ? (
                  <video
                    ref={(el) => {
                      if (el && el.srcObject !== cameraStream) el.srcObject = cameraStream;
                    }}
                    autoPlay
                    playsInline
                    muted
                    className={`h-28 w-44 rounded-xl bg-black object-cover ${isSelf ? '-scale-x-100' : ''}`}
                  />
                ) : (
                  <Avatar user={p.user} size="xl" showPresence={false} speaking={p.speaking} />
                )}
                <div className="mt-3 flex items-center gap-1.5">
                  <span className="truncate text-sm font-semibold text-white">
                    {p.user.displayName}
                  </span>
                  {p.deafened ? (
                    <HeadphoneOff className="h-3.5 w-3.5 text-[var(--nx-red)]" />
                  ) : p.muted ? (
                    <MicOff className="h-3.5 w-3.5 text-[var(--nx-red)]" />
                  ) : null}
                  {isStageChannel && p.stageRole && (
                    <span className="rounded bg-white/10 px-1 py-px text-[9px] font-bold uppercase text-[var(--nx-text-muted)]">
                      {p.stageRole}
                    </span>
                  )}
                </div>
                <span className="mt-0.5 text-[11px] text-[var(--nx-text-faint)]">
                  {p.streamMeta?.kind === 'camera'
                    ? 'Camera'
                    : p.streaming
                    ? `Streaming ${p.streamMeta?.fps} FPS`
                    : p.speaking
                      ? 'Speaking'
                      : !isSelf && peerStatuses[`voice:${p.userId}`] === 'relay'
                        ? 'Voice • Tunnel Relay'
                        : !isSelf && peerStatuses[`voice:${p.userId}`] === 'p2p'
                          ? 'Voice • Direct P2P'
                          : !isSelf && peerStatuses[`voice:${p.userId}`] === 'connecting'
                            ? 'Connecting...'
                            : 'Connected'}
                </span>

                {isStageChannel && isStageOwner && !isSelf && (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setStageSpeaker(p.userId, p.stageRole !== 'speaker');
                    }}
                    className="mt-3 w-full rounded-lg bg-[var(--nx-accent)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                  >
                    {p.stageRole === 'speaker' ? 'Move to Audience' : 'Make Speaker'}
                  </button>
                )}

                {!isSelf && (
                  <div className="mt-3 w-full">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setVolumeOpenFor(showVol ? null : p.userId);
                      }}
                      className="mx-auto flex items-center gap-1 rounded bg-white/5 px-2 py-1 text-[11px] text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
                    >
                      <Volume2 className="h-3 w-3" /> {volPct}%
                    </button>
                    {showVol && (
                      <div className="mt-2 px-2" onClick={(e) => e.stopPropagation()}>
                        <input
                          type="range"
                          min={0}
                          max={200}
                          value={volPct}
                          onChange={(e) => handleUserVolumeChange(p.userId, Number(e.target.value))}
                          className="w-full accent-[var(--nx-accent)]"
                        />
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
