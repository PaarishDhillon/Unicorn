import { useEffect, useRef, useState } from 'react';
import { Search, X } from 'lucide-react';
import type { Message } from '@unicorn/shared';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

export function SearchModal() {
  const { servers, dmThreads, setActiveModal, jumpToMessage } = useAppStore();
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<Message[]>([]);
  const [searched, setSearched] = useState(false);
  const [selected, setSelected] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    inputRef.current?.focus();
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === 'Escape') setActiveModal(null);
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [setActiveModal]);

  async function submit() {
    const q = query.trim();
    if (!q) return;
    try {
      const found = await api.searchMessages(q);
      setResults(found);
      setSelected(0);
      setSearched(true);
    } catch {
      setResults([]);
      setSearched(true);
    }
  }

  function channelLabel(message: Message): string {
    const thread = dmThreads.find((t) => t.channelId === message.channelId);
    if (thread) return `@${thread.peer.displayName}`;
    for (const srv of servers) {
      const ch = srv.channels.find((c) => c.id === message.channelId);
      if (ch) return `#${ch.name}`;
    }
    return '';
  }

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/70 p-4 pt-[10vh] backdrop-blur-xs nx-backdrop"
      onClick={() => setActiveModal(null)}
    >
      <div
        className="flex max-h-[75vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-white/10 bg-[var(--nx-bg-elevated)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-white/10 px-4 py-3">
          <Search className="h-4 w-4 text-[var(--nx-text-faint)]" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown' && results.length > 0) {
                e.preventDefault();
                setSelected((i) => (i + 1) % results.length);
              } else if (e.key === 'ArrowUp' && results.length > 0) {
                e.preventDefault();
                setSelected((i) => (i - 1 + results.length) % results.length);
              } else if (e.key === 'Enter') {
                if (results.length > 0) {
                  const picked = results[selected] ?? results[0];
                  setActiveModal(null);
                  jumpToMessage(picked);
                } else {
                  void submit();
                }
              }
            }}
            placeholder="Search messages you can access…"
            className="flex-1 bg-transparent text-[15px] text-white placeholder-[var(--nx-text-placeholder)] outline-none"
          />
          <button
            type="button"
            onClick={() => setActiveModal(null)}
            className="rounded p-1 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <div className="min-h-40 flex-1 overflow-y-auto p-2">
          {!searched && (
            <div className="px-3 py-6 text-center text-sm text-[var(--nx-text-faint)]">
              Type a query and press Enter — searches messages you can access.
            </div>
          )}
          {searched && results.length === 0 && (
            <div className="px-3 py-6 text-center text-sm text-[var(--nx-text-faint)]">
              No matches
            </div>
          )}
          {results.map((msg, ix) => (
            <button
              key={msg.id}
              type="button"
              onMouseEnter={() => setSelected(ix)}
              onClick={() => {
                setActiveModal(null);
                jumpToMessage(msg);
              }}
              className={`flex w-full cursor-pointer flex-col gap-0.5 rounded-lg px-2.5 py-2 text-left ${
                ix === selected ? 'bg-[var(--nx-bg-active)]' : 'hover:bg-[var(--nx-bg-hover)]'
              }`}
            >
              <span className="flex items-baseline gap-2">
                <span className="text-sm font-semibold text-white">
                  {msg.author.displayName}
                </span>
                <span className="text-[11px] text-[var(--nx-text-faint)]">
                  {new Date(msg.createdAt).toLocaleTimeString([], {
                    hour: '2-digit',
                    minute: '2-digit'
                  })}
                </span>
                <span className="text-[11px] text-[var(--nx-text-faint)]">
                  {channelLabel(msg)}
                </span>
              </span>
              <span className="truncate text-sm text-[var(--nx-text-muted)]">
                {msg.content || '[attachment]'}
              </span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
