import { useEffect, useMemo, useRef, useState } from 'react';
import { Hash, X } from 'lucide-react';
import { PERMISSIONS, hasPermission } from '@unicorn/shared';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

interface QuickEntry {
  key: string;
  title: string;
  subtitle: string;
  serverId?: string;
  channelId?: string;
  dmChannelId?: string;
  peer?: { id: string; displayName: string; avatarColor?: string; avatarUrl?: string | null };
}

export function QuickSwitchModal() {
  const {
    user,
    servers,
    dmThreads,
    activeServerId,
    selectServer,
    selectChannel,
    setViewHome,
    setActiveModal
  } = useAppStore();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setOpen((v) => !v);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        setActiveModal('search');
      } else if ((e.ctrlKey || e.metaKey) && e.key === '/') {
        e.preventDefault();
        setActiveModal('shortcuts');
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelected(0);
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  const entries = useMemo<QuickEntry[]>(() => {
    const q = query.trim().toLowerCase();
    const out: QuickEntry[] = [];
    const push = (e: QuickEntry) => {
      if (
        !q ||
        e.title.toLowerCase().includes(q) ||
        e.subtitle.toLowerCase().includes(q)
      ) {
        out.push(e);
      }
    };
    const ordered = [...servers].sort((a, b) =>
      a.server.id === activeServerId ? -1 : b.server.id === activeServerId ? 1 : 0
    );
    outer: for (const srv of ordered) {
      const permInput = {
        roles: srv.roles ?? [],
        memberRoles: srv.memberRoles ?? {},
        channelOverrides: srv.channelOverrides ?? [],
        isOwner: srv.server.ownerId === user?.id
      };
      for (const ch of srv.channels) {
        if (ch.type !== 'text') continue;
        if (user && !hasPermission(permInput, user.id, PERMISSIONS.VIEW_CHANNELS, ch.id)) {
          continue;
        }
        push({
          key: `ch-${ch.id}`,
          title: `#${ch.name}`,
          subtitle: srv.server.name,
          serverId: srv.server.id,
          channelId: ch.id
        });
        if (out.length >= 12) break outer;
      }
    }
    if (out.length < 12) {
      for (const thread of dmThreads) {
        push({
          key: `dm-${thread.channelId}`,
          title: `@${thread.peer.displayName}`,
          subtitle: 'Direct Message',
          dmChannelId: thread.channelId,
          peer: {
            id: thread.peer.id,
            displayName: thread.peer.displayName,
            avatarColor: thread.peer.avatarColor,
            avatarUrl: thread.peer.avatarUrl
          }
        });
        if (out.length >= 12) break;
      }
    }
    return out;
  }, [query, servers, dmThreads, activeServerId, user]);

  useEffect(() => {
    setSelected(0);
  }, [query]);

  if (!open) return null;

  const activate = (entry: QuickEntry) => {
    setOpen(false);
    if (entry.dmChannelId) {
      setViewHome();
      void selectChannel(entry.dmChannelId);
    } else if (entry.serverId && entry.channelId) {
      selectServer(entry.serverId);
      void selectChannel(entry.channelId);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/70 p-4 pt-[12vh] backdrop-blur-xs nx-backdrop"
      onClick={() => setOpen(false)}
    >
      <div
        className="w-full max-w-lg overflow-hidden rounded-2xl border border-white/10 bg-[var(--nx-bg-elevated)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-white/10 px-4 py-3">
          <Hash className="h-4 w-4 text-[var(--nx-text-faint)]" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setSelected((i) => (entries.length ? (i + 1) % entries.length : 0));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setSelected((i) =>
                  entries.length ? (i - 1 + entries.length) % entries.length : 0
                );
              } else if (e.key === 'Enter') {
                const entry = entries[selected];
                if (entry) activate(entry);
              } else if (e.key === 'Escape') {
                setOpen(false);
              }
            }}
            placeholder="Jump to channel or DM…"
            className="flex-1 bg-transparent text-[15px] text-white placeholder-[var(--nx-text-placeholder)] outline-none"
          />
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="rounded p-1 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="max-h-80 overflow-y-auto p-2">
          {entries.length === 0 && (
            <div className="px-3 py-6 text-center text-sm text-[var(--nx-text-faint)]">
              No matches
            </div>
          )}
          {entries.map((entry, ix) => (
            <button
              key={entry.key}
              type="button"
              onMouseEnter={() => setSelected(ix)}
              onClick={() => activate(entry)}
              className={`flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-2.5 py-2 text-left ${
                ix === selected ? 'bg-[var(--nx-bg-active)]' : 'hover:bg-[var(--nx-bg-hover)]'
              }`}
            >
              {entry.dmChannelId && entry.peer ? (
                <Avatar
                  user={{
                    username: entry.peer.displayName,
                    displayName: entry.peer.displayName,
                    avatarColor: entry.peer.avatarColor ?? '#5865f2',
                    avatarUrl: entry.peer.avatarUrl ?? null,
                    presence: 'online'
                  }}
                  size="sm"
                />
              ) : (
                <Hash className="h-4 w-4 shrink-0 text-[var(--nx-text-faint)]" />
              )}
              <span className="truncate text-sm font-medium text-white">{entry.title}</span>
              <span className="truncate text-xs text-[var(--nx-text-faint)]">
                {entry.subtitle}
              </span>
            </button>
          ))}
        </div>
        <div className="border-t border-white/10 px-4 py-2 text-[11px] text-[var(--nx-text-faint)]">
          ↑↓ navigate • Enter opens • Esc closes
        </div>
      </div>
    </div>
  );
}
