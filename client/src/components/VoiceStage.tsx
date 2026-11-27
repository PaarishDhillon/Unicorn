import { useEffect, useMemo, useRef, useState } from 'react';
import { BITRATE_PRESETS_KBPS, FPS_OPTIONS, type StreamFps } from '@unicorn/shared';
import {
  Activity,
  Eye,
  EyeOff,
  HeadphoneOff,
  Maximize2,
  MessageSquare,
  MicOff,
  MonitorOff,
  MonitorUp,
  PictureInPicture2,
  Radio,
  Volume2,
  VolumeX
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { audioEngine } from '../webrtc/audioEngine';
import { Avatar } from './Avatar';

export function VoiceStage() {
  const {
    user,
    voiceChannelId,
    voiceChannelName,
    voiceParticipantsByChannel,
    isStreaming,
    localStreamMeta,
    localScreenStream,
    watchedStreamerIds,
    focusedStreamerId,
    remoteScreenStreams,
    telemetry,
    peerStatuses,
    audioPrefs,
    deafened,
    setShowVoiceStage,
    setActiveModal,
    updateScreenShare,
    stopScreenShare,
    watchStream,
    unwatchStream,
    setFocusedStreamerId
  } = useAppStore();

  const participants = voiceChannelId ? voiceParticipantsByChannel[voiceChannelId] ?? [] : [];
  const activeStreamers = participants.filter((p) => p.streaming && p.streamMeta);

  const [showStats, setShowStats] = useState(true);
  const [streamVolume, setStreamVolume] = useState(1);
  const [streamMuted, setStreamMuted] = useState(false);
  const [autoplayMuted, setAutoplayMuted] = useState(false);
  const [userVolumes, setUserVolumes] = useState<Record<string, number>>({});
  const [volumeOpenFor, setVolumeOpenFor] = useState<string | null>(null);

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
        // Browser autoplay blocked unmuted video; start playback muted and prompt unmute
        el.muted = true;
        setAutoplayMuted(true);
        void el.play().catch(() => undefined);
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

  async function toggleFullscreen() {
    const el = theaterContainerRef.current;
    if (!el) return;
    if (document.fullscreenElement) {
      await document.exitFullscreen();
    } else {
      await el.requestFullscreen();
    }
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
    const ratio = pct / 100;
    audioEngine.setUserVolume(userId, ratio);
    setUserVolumes((prev) => ({ ...prev, [userId]: pct }));
  }

  return (
    <div className="flex h-full flex-1 flex-col bg-[#1a1b1e]">
      {/* Header */}
      <header className="flex h-12 shrink-0 items-center justify-between border-b border-white/10 bg-[#2b2d31] px-4">
        <div className="flex items-center gap-2.5">
          <Radio className="h-4 w-4 text-[#23a55a]" />
          <span className="font-bold text-white">{voiceChannelName ?? 'Voice Channel'}</span>
          <span className="rounded-full bg-white/10 px-2 py-0.5 text-xs text-[#b5bac1]">
            {participants.length} connected
          </span>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowStats((s) => !s)}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition cursor-pointer ${
              showStats ? 'bg-[#5865f2]/25 text-white' : 'bg-white/5 text-[#b5bac1] hover:text-white'
            }`}
          >
            <Activity className="h-3.5 w-3.5" />
            Telemetry HUD
          </button>

          {!isStreaming ? (
            <button
              type="button"
              onClick={() => setActiveModal('goLive')}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[#5865f2] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#4752c4] cursor-pointer"
            >
              <MonitorUp className="h-3.5 w-3.5" />
              Share Screen (60 FPS)
            </button>
          ) : (
            <button
              type="button"
              onClick={stopScreenShare}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[#f23f43] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#d83538] cursor-pointer"
            >
              <MonitorOff className="h-3.5 w-3.5" />
              Stop Stream
            </button>
          )}

          <button
            type="button"
            onClick={() => setShowVoiceStage(false)}
            className="inline-flex items-center gap-1.5 rounded-lg bg-[#383a40] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#464850] cursor-pointer"
          >
            <MessageSquare className="h-3.5 w-3.5" />
            Text Chat
          </button>
        </div>
      </header>

      {/* Main Content */}
      <div className="flex flex-1 flex-col overflow-y-auto p-4 gap-4">
        {/* Stream Theater */}
        {effectiveFocusedId && (
          <div
            ref={theaterContainerRef}
            className="relative flex flex-col overflow-hidden rounded-2xl border border-white/10 bg-black shadow-2xl"
          >
            <div className="relative aspect-video max-h-[64vh] w-full bg-black flex items-center justify-center">
              {focusedStream ? (
                <video
                  ref={videoRef}
                  autoPlay
                  playsInline
                  className="h-full w-full object-contain"
                />
              ) : (
                <div className="text-sm text-[#949ba4]">Connecting P2P video stream...</div>
              )}

              {/* Live Badge */}
              <div className="absolute left-3 top-3 flex flex-wrap items-center gap-2">
                <span className="inline-flex items-center gap-1.5 rounded-md bg-[#f23f43] px-2 py-0.5 text-[11px] font-bold text-white shadow">
                  <span className="h-1.5 w-1.5 rounded-full bg-white animate-pulse" />
                  LIVE
                </span>
                <span className="rounded-md bg-black/70 px-2.5 py-0.5 text-xs font-semibold text-white backdrop-blur">
                  {focusedParticipant?.user.displayName ?? 'Stream'} •{' '}
                  {focusedParticipant?.streamMeta?.sourceName ?? 'Screen'}
                </span>
                {!isViewingOwnPreview && effectiveFocusedId && (
                  <span className="rounded-md bg-black/70 px-2 py-0.5 text-[11px] font-medium text-[#dbdee1] backdrop-blur">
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
                  onClick={() => {
                    setAutoplayMuted(false);
                    setStreamMuted(false);
                    if (videoRef.current) {
                      videoRef.current.muted = false;
                      void videoRef.current.play().catch(() => undefined);
                    }
                  }}
                  className="absolute bottom-4 left-1/2 -translate-x-1/2 rounded-full bg-[#5865f2] px-4 py-1.5 text-xs font-semibold text-white shadow-lg hover:bg-[#4752c4] cursor-pointer"
                >
                  Click to Unmute Stream Audio
                </button>
              )}

              {/* Telemetry Stats HUD */}
              {showStats && focusedTelemetry && (
                <div className="absolute right-3 top-3 w-56 rounded-xl border border-white/15 bg-black/75 p-3 text-[11px] text-[#dbdee1] backdrop-blur-md shadow-lg">
                  <div className="mb-1.5 flex items-center justify-between border-b border-white/10 pb-1">
                    <span className="font-bold uppercase tracking-wider text-[#949ba4]">
                      Stream Telemetry
                    </span>
                    <span
                      className={`font-bold ${
                        focusedTelemetry.fps >= 55
                          ? 'text-[#23a55a]'
                          : focusedTelemetry.fps >= 28
                            ? 'text-[#f0b232]'
                            : 'text-[#f23f43]'
                      }`}
                    >
                      {focusedTelemetry.fps} FPS
                    </span>
                  </div>
                  <div className="space-y-1 font-mono">
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Resolution</span>
                      <span>
                        {focusedTelemetry.width > 0
                          ? `${focusedTelemetry.width}×${focusedTelemetry.height}`
                          : 'Negotiating'}
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Bitrate</span>
                      <span>{focusedTelemetry.bitrateMbps} Mbps</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Ping (RTT)</span>
                      <span>{focusedTelemetry.rttMs} ms</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Loss / Jitter</span>
                      <span>
                        {focusedTelemetry.packetLossPct}% / {focusedTelemetry.jitterMs}ms
                      </span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Codec</span>
                      <span className="truncate max-w-[115px]">{focusedTelemetry.codec}</span>
                    </div>
                    <div className="flex justify-between">
                      <span className="text-[#949ba4]">Pipeline</span>
                      <span className="truncate max-w-[115px]" title={focusedTelemetry.encoderImpl}>
                        {focusedTelemetry.encoderImpl}
                      </span>
                    </div>
                    {focusedTelemetry.role === 'sender' && focusedTelemetry.encodeTimeMs > 0 && (
                      <div className="flex justify-between">
                        <span className="text-[#949ba4]">Encode/Frame</span>
                        <span>{focusedTelemetry.encodeTimeMs} ms</span>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>

            {/* Theater Bottom Controls */}
            <div className="flex flex-wrap items-center justify-between gap-3 bg-[#1e1f22] px-4 py-2.5">
              <div className="flex items-center gap-3">
                {!isViewingOwnPreview ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setStreamMuted((m) => !m)}
                      className="rounded p-1 text-[#dbdee1] hover:bg-white/10 cursor-pointer"
                      title={streamMuted ? 'Unmute Stream Audio' : 'Mute Stream Audio'}
                    >
                      {streamMuted ? (
                        <VolumeX className="h-4 w-4 text-[#f23f43]" />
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
                        setStreamVolume(Number(e.target.value) / 100);
                      }}
                      className="w-24 accent-[#5865f2]"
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
                    <span className="font-semibold text-[#949ba4]">Live FPS:</span>
                    {FPS_OPTIONS.map((fps) => (
                      <button
                        key={fps}
                        type="button"
                        onClick={() => void updateScreenShare({ fps: fps as StreamFps })}
                        className={`rounded px-2 py-1 font-semibold cursor-pointer ${
                          localStreamMeta?.fps === fps
                            ? 'bg-[#5865f2] text-white'
                            : 'bg-[#2b2d31] text-[#b5bac1] hover:text-white'
                        }`}
                      >
                        {fps}
                      </button>
                    ))}
                    <span className="ml-2 font-semibold text-[#949ba4]">Bitrate:</span>
                    <select
                      value={localStreamMeta?.maxBitrateKbps ?? 25000}
                      onChange={(e) =>
                        void updateScreenShare({ maxBitrateKbps: Number(e.target.value) })
                      }
                      className="rounded bg-[#2b2d31] px-2 py-1 text-xs text-white outline-none"
                    >
                      {BITRATE_PRESETS_KBPS.map((b) => (
                        <option key={b.kbps} value={b.kbps}>
                          {b.label}
                        </option>
                      ))}
                    </select>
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
                        ? 'bg-[#5865f2] text-white'
                        : 'bg-[#2b2d31] text-[#b5bac1] hover:text-white'
                    }`}
                  >
                    {s.user.displayName} ({s.streamMeta?.fps} FPS)
                  </button>
                ))}
                <button
                  type="button"
                  onClick={() => void togglePiP()}
                  title="Picture-in-Picture"
                  className="rounded p-1.5 text-[#b5bac1] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <PictureInPicture2 className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  onClick={() => void toggleFullscreen()}
                  title="Fullscreen"
                  className="rounded p-1.5 text-[#b5bac1] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <Maximize2 className="h-4 w-4" />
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
                  className="flex items-center justify-between rounded-xl border border-white/10 bg-[#2b2d31] p-3"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <Avatar user={s.user} size="md" showPresence={false} speaking={s.speaking} />
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-sm font-semibold text-white">
                          {s.user.displayName}
                        </span>
                        <span className="rounded bg-[#f23f43] px-1.5 py-0.5 text-[10px] font-bold text-white">
                          LIVE
                        </span>
                      </div>
                      <div className="truncate text-xs text-[#949ba4]">
                        {meta.resolution === 'source'
                          ? meta.actualWidth && meta.actualHeight
                            ? `${meta.actualWidth}×${meta.actualHeight}`
                            : 'Source'
                          : meta.resolution}{' '}
                        • {meta.fps} FPS • {meta.maxBitrateKbps / 1000} Mbps
                      </div>
                    </div>
                  </div>
                  {!isSelf ? (
                    <button
                      type="button"
                      onClick={() =>
                        isWatching ? unwatchStream(s.userId) : watchStream(s.userId)
                      }
                      className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition cursor-pointer ${
                        isWatching
                          ? 'bg-[#383a40] text-white hover:bg-[#464850]'
                          : 'bg-[#23a55a] text-white hover:bg-[#1e8e4c]'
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
                      onClick={() => setFocusedStreamerId(s.userId)}
                      className="rounded-lg bg-[#383a40] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#464850] cursor-pointer"
                    >
                      Preview
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {/* Participant Voice Cards */}
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
          {participants.map((p) => {
            const isSelf = p.userId === user?.id;
            const volPct = userVolumes[p.userId] ?? Math.round(audioEngine.getUserVolume(p.userId) * 100);
            const showVol = volumeOpenFor === p.userId;

            return (
              <div
                key={p.userId}
                className={`relative flex flex-col items-center justify-center rounded-2xl border bg-[#232428] p-5 transition ${
                  p.speaking
                    ? 'border-[#23a55a] shadow-[0_0_20px_rgba(35,165,90,0.2)]'
                    : 'border-white/10'
                }`}
              >
                <Avatar user={p.user} size="xl" showPresence={false} speaking={p.speaking} />
                <div className="mt-3 flex items-center gap-1.5">
                  <span className="truncate text-sm font-semibold text-white">
                    {p.user.displayName}
                  </span>
                  {p.deafened ? (
                    <HeadphoneOff className="h-3.5 w-3.5 text-[#f23f43]" />
                  ) : p.muted ? (
                    <MicOff className="h-3.5 w-3.5 text-[#f23f43]" />
                  ) : null}
                </div>
                <span className="mt-0.5 text-[11px] text-[#949ba4]">
                  {p.streaming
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

                {!isSelf && (
                  <div className="mt-3 w-full">
                    <button
                      type="button"
                      onClick={() => setVolumeOpenFor(showVol ? null : p.userId)}
                      className="mx-auto flex items-center gap-1 rounded bg-white/5 px-2 py-1 text-[11px] text-[#b5bac1] hover:bg-white/10 hover:text-white cursor-pointer"
                    >
                      <Volume2 className="h-3 w-3" /> {volPct}%
                    </button>
                    {showVol && (
                      <div className="mt-2 px-2">
                        <input
                          type="range"
                          min={0}
                          max={200}
                          value={volPct}
                          onChange={(e) => handleUserVolumeChange(p.userId, Number(e.target.value))}
                          className="w-full accent-[#5865f2]"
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
