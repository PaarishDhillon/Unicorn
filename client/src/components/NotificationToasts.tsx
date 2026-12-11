import { AtSign, MessageSquare, MonitorUp, UserPlus, X } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';

/** Bottom-right notification popups — click one to jump straight to its context. */
export function NotificationToasts() {
  const {
    notifications,
    dismissNotification,
    dmThreads,
    selectChannel,
    setViewHome,
    closeUserContextMenu,
    servers,
    joinVoiceChannel
  } = useAppStore();

  if (notifications.length === 0) return null;

  function handleOpen(id: string, kind: string, channelId?: string) {
    dismissNotification(id);
    closeUserContextMenu();
    if (kind === 'friend_request') {
      setViewHome();
      return;
    }
    if (kind === 'live' && channelId) {
      const voiceChannel = servers
        .flatMap((s) => s.channels)
        .find((c) => c.id === channelId && c.type === 'voice');
      if (voiceChannel) {
        void joinVoiceChannel(voiceChannel);
      }
      return;
    }
    if (channelId) {
      if (dmThreads.some((t) => t.channelId === channelId)) {
        useAppStore.setState({ viewMode: 'home' });
      }
      void selectChannel(channelId);
    }
  }

  return (
    <div className="pointer-events-none fixed bottom-5 right-5 z-[70] flex w-80 flex-col gap-2">
      {notifications.map((n) => (
        <div
          key={n.id}
          className="nx-toast-in pointer-events-auto flex cursor-pointer items-start gap-3 rounded-xl border border-white/10 bg-[var(--nx-bg-deep)]/95 p-3 shadow-2xl backdrop-blur"
          onClick={() => handleOpen(n.id, n.kind, n.channelId)}
        >
          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-[var(--nx-accent)]/20 text-[#8b95ff]">
            {n.kind === 'friend_request' ? (
              <UserPlus className="h-4 w-4" />
            ) : n.kind === 'live' ? (
              <MonitorUp className="h-4 w-4" />
            ) : n.kind === 'mention' ? (
              <AtSign className="h-4 w-4" />
            ) : (
              <MessageSquare className="h-4 w-4" />
            )}
          </span>
          <div className="min-w-0 flex-1">
            <div className="truncate text-sm font-semibold text-white">{n.title}</div>
            {n.body && <div className="truncate text-xs text-[var(--nx-text-muted)]">{n.body}</div>}
          </div>
          <button
            type="button"
            title="Dismiss"
            className="shrink-0 rounded p-0.5 text-[var(--nx-text-faint)] hover:text-white cursor-pointer"
            onClick={(e) => {
              e.stopPropagation();
              dismissNotification(n.id);
            }}
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      ))}
    </div>
  );
}
