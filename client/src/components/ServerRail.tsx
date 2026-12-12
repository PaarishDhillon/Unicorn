import { useState } from 'react';
import { createPortal } from 'react-dom';
import { Compass, Plus } from 'lucide-react';
import unicornMark from '../../../nexus-exe/assets/icons/horn.svg?url';
import { useAppStore } from '../store/useAppStore';

export function ServerRail() {
  const {
    servers,
    viewMode,
    activeServerId,
    friends,
    voiceParticipantsByChannel,
    unreadChannels,
    mentionCounts,
    setViewHome,
    selectServer,
    setActiveModal
  } = useAppStore();

  const incomingCount = friends.filter((f) => f.status === 'pending_incoming').length;

  // Instant Discord-style rail tooltips (portal escapes the rail's
  // scroll clipping; native `title` tooltips are too slow/delayed).
  const [tip, setTip] = useState<{ label: string; top: number } | null>(null);
  const tipHandlers = (label: string) => ({
    onMouseEnter: (e: React.MouseEvent<HTMLElement>) => {
      const r = e.currentTarget.getBoundingClientRect();
      setTip({ label, top: r.top + r.height / 2 });
    },
    onMouseLeave: () => setTip(null)
  });

  return (
    <nav className="flex h-full w-[72px] shrink-0 flex-col items-center gap-2 nx-pane border-r py-3 select-none overflow-y-auto">
      {/* Home / DMs button */}
      <div className="relative flex w-full items-center justify-center">
        {viewMode === 'home' && (
          <span className="absolute left-0 h-10 w-1 rounded-r-full bg-white" />
        )}
        <button
          type="button"
          onClick={setViewHome}
          aria-label="Direct Messages & Friends"
          {...tipHandlers('Direct Messages & Friends')}
          className={`relative flex h-12 w-12 items-center justify-center transition-all cursor-pointer ${
            viewMode === 'home'
              ? 'rounded-2xl bg-[var(--nx-accent)] text-white'
              : 'rounded-[24px] bg-[var(--nx-bg-main)] text-[var(--nx-text-body)] hover:rounded-2xl hover:bg-[var(--nx-accent)] hover:text-white'
          }`}
        >
          <span aria-hidden className="h-6 w-6 bg-current" style={{ mask: 'url(' + unicornMark + ') center / contain no-repeat' }} />
          {incomingCount > 0 && (
            <span className="absolute -bottom-1 -right-1 flex h-5 min-w-5 items-center justify-center rounded-full border-2 border-[var(--nx-bg-rail)] bg-[var(--nx-red)] px-1 text-[10px] font-bold text-white">
              {incomingCount}
            </span>
          )}
        </button>
      </div>

      <div className="mx-auto my-0.5 h-[2px] w-8 rounded-full bg-[var(--nx-bg-hover)]" />

      {/* Servers */}
      {servers.map(({ server, channels }) => {
        const isActive = viewMode === 'server' && activeServerId === server.id;
        const initials = server.name
          .split(/\s+/)
          .slice(0, 2)
          .map((w) => w[0]?.toUpperCase() ?? '')
          .join('');
        const hasLiveVoice = channels.some(
          (c) => c.type === 'voice' && (voiceParticipantsByChannel[c.id]?.length ?? 0) > 0
        );
        const serverMentions = channels.reduce(
          (sum, c) => sum + (mentionCounts[c.id] ?? 0),
          0
        );
        const serverUnread = channels.some((c) => (unreadChannels[c.id] ?? 0) > 0);

        return (
          <div key={server.id} className="relative flex w-full items-center justify-center">
            {isActive && <span className="absolute left-0 h-10 w-1 rounded-r-full bg-white" />}
            <button
              type="button"
              onClick={() => selectServer(server.id)}
              aria-label={server.name}
              {...tipHandlers(server.name)}
              style={{ backgroundColor: isActive ? 'var(--nx-accent)' : 'color-mix(in srgb, ' + server.iconColor + ' 45%, var(--nx-bg-rail))' }}
              className={`relative flex h-12 w-12 items-center justify-center text-sm font-bold text-white transition-all cursor-pointer ${
                isActive
                  ? 'rounded-2xl shadow-lg'
                  : 'rounded-[24px] bg-[var(--nx-bg-main)] hover:rounded-2xl hover:bg-[var(--nx-accent)]'
              }`}
            >
              {initials}
              {hasLiveVoice && (
                <span className="absolute -bottom-0.5 -right-0.5 h-3.5 w-3.5 rounded-full border-2 border-[var(--nx-bg-rail)] bg-[var(--nx-green)]" />
              )}
              {serverMentions > 0 ? (
                <span className="absolute -top-1 -right-1 flex h-5 min-w-5 items-center justify-center rounded-full border-2 border-[var(--nx-bg-rail)] bg-[var(--nx-red)] px-1 text-[10px] font-bold text-white">
                  {serverMentions > 99 ? '99+' : serverMentions}
                </span>
              ) : (
                serverUnread &&
                !hasLiveVoice && (
                  <span className="absolute -bottom-0.5 -right-0.5 h-3 w-3 rounded-full border-2 border-[var(--nx-bg-rail)] bg-[var(--nx-red)]" />
                )
              )}
            </button>
          </div>
        );
      })}

      {/* Add / Join Server */}
      <button
        type="button"
        onClick={() => setActiveModal('createServer')}
        aria-label="Create a Server"
        {...tipHandlers('Create a Server')}
        className="flex h-12 w-12 items-center justify-center rounded-[24px] bg-[var(--nx-bg-main)] text-[var(--nx-green)] transition-all hover:rounded-2xl hover:bg-[var(--nx-green)] hover:text-white cursor-pointer"
      >
        <Plus className="h-5 w-5" />
      </button>

      <button
        type="button"
        onClick={() => setActiveModal('joinServer')}
        aria-label="Join Server via Invite Code"
        {...tipHandlers('Join Server via Invite Code')}
        className="flex h-12 w-12 items-center justify-center rounded-[24px] bg-[var(--nx-bg-main)] text-[var(--nx-green)] transition-all hover:rounded-2xl hover:bg-[var(--nx-green)] hover:text-white cursor-pointer"
      >
        <Compass className="h-5 w-5" />
      </button>

      {tip &&
        createPortal(
          <div
            className="pointer-events-none fixed left-[84px] z-[100] -translate-y-1/2 rounded-md bg-black px-2.5 py-1.5 text-xs font-semibold whitespace-nowrap text-white shadow-xl"
            style={{ top: tip.top }}
          >
            {tip.label}
          </div>,
          document.body
        )}
    </nav>
  );
}
