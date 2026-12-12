import { Fragment, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import {
  MAX_MESSAGE_LENGTH,
  PERMISSIONS,
  QUICK_REACTIONS,
  hasPermission,
  type Attachment,
  type Message
} from '@unicorn/shared';
import {
  FileText,
  Hash,
  MonitorUp,
  Paperclip,
  Pencil,
  PhoneCall,
  Pin,
  Reply,
  Search,
  Send,
  SmilePlus,
  Trash2,
  Users,
  X
} from 'lucide-react';
import { api, resolveAssetUrl } from '../api/client';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

function renderInlineMarkdown(text: string): ReactNode[] {
  const tokenRegex = /(\*\*[^*]+\*\*|\*[^*]+\*|`[^`]+`|https?:\/\/[^\s<]+|@[\w.-]+)/g;
  const parts: ReactNode[] = [];
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let key = 0;

  while ((match = tokenRegex.exec(text)) !== null) {
    if (match.index > lastIndex) {
      parts.push(text.slice(lastIndex, match.index));
    }
    const token = match[0];
    if (token.startsWith('**') && token.endsWith('**')) {
      parts.push(
        <strong key={key++} className="font-semibold text-white">
          {token.slice(2, -2)}
        </strong>
      );
    } else if (token.startsWith('*') && token.endsWith('*')) {
      parts.push(
        <em key={key++} className="italic">
          {token.slice(1, -1)}
        </em>
      );
    } else if (token.startsWith('`') && token.endsWith('`')) {
      parts.push(
        <code
          key={key++}
          className="rounded bg-[var(--nx-bg-rail)] px-1.5 py-0.5 font-mono text-[13px] text-[var(--nx-text-body)]"
        >
          {token.slice(1, -1)}
        </code>
      );
    } else if (token.startsWith('@') && (match.index === 0 || /\s|\(/.test(text[match.index - 1]))) {
      parts.push(
        <span
          key={key++}
          className="rounded bg-[var(--nx-accent)]/30 px-0.5 font-medium text-white"
        >
          {token}
        </span>
      );
    } else if (token.startsWith('http://') || token.startsWith('https://')) {
      parts.push(
        <a
          key={key++}
          href={token}
          target="_blank"
          rel="noreferrer"
          className="text-[var(--nx-link)] hover:underline break-all"
        >
          {token}
        </a>
      );
    }
    lastIndex = match.index + token.length;
  }

  if (lastIndex < text.length) {
    parts.push(text.slice(lastIndex));
  }
  return parts;
}

function RichMessageContent({ content }: { content: string }) {
  const segments = content.split(/(```[\s\S]*?```)/g);
  return (
    <div className="max-w-[78ch] space-y-1.5 text-[15px] leading-relaxed text-[var(--nx-text-body)] break-words">
      {segments.map((seg, i) => {
        if (seg.startsWith('```') && seg.endsWith('```')) {
          const inner = seg.slice(3, -3).replace(/^[a-zA-Z0-9_-]+\n/, '');
          return (
            <pre
              key={i}
              className="overflow-x-auto rounded-lg border border-white/10 bg-[var(--nx-bg-rail)] p-3 font-mono text-[13px] text-[var(--nx-text-body)]"
            >
              <code>{inner}</code>
            </pre>
          );
        }
        return (
          <p key={i} className="whitespace-pre-wrap">
            {renderInlineMarkdown(seg)}
          </p>
        );
      })}
    </div>
  );
}

export function ChatArea() {
  const {
    user,
    serverUrl,
    viewMode,
    servers,
    activeServerId,
    activeTextChannelId,
    dmThreads,
    messagesByChannel,
    typingByChannel,
    replyingTo,
    voiceChannelId,
    showMemberList,
    setReplyingTo,
    sendMessage,
    editMessage,
    deleteMessage,
    toggleReaction,
    togglePin,
    emitTyping,
    toggleMemberList,
    showDmProfile,
    toggleDmProfile,
    setShowVoiceStage,
    startDirectCall,
    openUserContextMenu,
    openUserProfile,
    showToast,
    setActiveModal,
    pendingJump,
    jumpToMessage,
    readMarkerByChannel
  } = useAppStore();

  const [input, setInput] = useState('');
  const draftsRef = useRef<Map<string, string>>(new Map());
  const prevChannelRef = useRef<string | null>(null);
  const [cursorPos, setCursorPos] = useState(0);
  const [mentionSel, setMentionSel] = useState(0);
  const [mentionClosed, setMentionClosed] = useState(false);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);
  const [pendingAttachments, setPendingAttachments] = useState<Attachment[]>([]);
  const [uploading, setUploading] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState('');
  const [reactionPickerFor, setReactionPickerFor] = useState<string | null>(null);
  const [lightboxUrl, setLightboxUrl] = useState<string | null>(null);
  const [showPins, setShowPins] = useState(false);
  const [pinsList, setPinsList] = useState<Message[]>([]);

  const bottomRef = useRef<HTMLDivElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const currentServer = servers.find((s) => s.server.id === activeServerId) ?? null;
  const activeChannel =
    currentServer?.channels.find((c) => c.id === activeTextChannelId) ?? null;
  const activeDmThread =
    dmThreads.find((t) => t.channelId === activeTextChannelId) ?? null;
  const channelLockedForMe = Boolean(
    activeChannel?.isLocked &&
      currentServer &&
      user &&
      !hasPermission(
        {
          roles: currentServer.roles ?? [],
          memberRoles: currentServer.memberRoles ?? {},
          channelOverrides: currentServer.channelOverrides ?? [],
          isOwner: currentServer.server.ownerId === user.id
        },
        user.id,
        PERMISSIONS.MANAGE_CHANNELS,
        activeChannel.id
      )
  );

  const messages = activeTextChannelId ? messagesByChannel[activeTextChannelId] ?? [] : [];
  const readMarkerTs = activeTextChannelId
    ? readMarkerByChannel[activeTextChannelId] ?? 0
    : 0;
  const typingUsers = useMemo(() => {
    if (!activeTextChannelId) return [];
    const now = Date.now();
    return (typingByChannel[activeTextChannelId] ?? []).filter((t) => t.expiresAt > now);
  }, [activeTextChannelId, typingByChannel]);

  // Slowmode countdown derived from own last message in this channel
  const slowmodeSeconds = activeChannel?.slowmodeSeconds ?? 0;
  const isServerOwner = currentServer?.server.ownerId === user?.id;
  const [nowTick, setNowTick] = useState(Date.now());
  useEffect(() => {
    if (!slowmodeSeconds || isServerOwner) return;
    const t = window.setInterval(() => setNowTick(Date.now()), 250);
    return () => window.clearInterval(t);
  }, [slowmodeSeconds, isServerOwner]);
  const lastOwnMessageAt = useMemo(() => {
    let last: number | null = null;
    for (const m of messages) {
      if (m.authorId === user?.id) last = m.createdAt;
    }
    return last;
  }, [messages, user?.id]);
  const slowmodeRemaining =
    slowmodeSeconds > 0 && !isServerOwner && lastOwnMessageAt
      ? Math.max(0, Math.ceil((slowmodeSeconds * 1000 - (nowTick - lastOwnMessageAt)) / 1000))
      : 0;

  const [nearBottom, setNearBottom] = useState(true);
  const nearBottomRef = useRef(true);

  useEffect(() => {
    if (nearBottomRef.current) {
      bottomRef.current?.scrollIntoView({ behavior: 'smooth' });
    }
  }, [activeTextChannelId, messages.length]);

  useEffect(() => {
    nearBottomRef.current = true;
    setNearBottom(true);
  }, [activeTextChannelId]);

  // Advance the read marker only while actually at the bottom.
  useEffect(() => {
    if (!nearBottom || !activeTextChannelId || messages.length === 0) return;
    const lastTs = messages[messages.length - 1].createdAt;
    if (lastTs > readMarkerTs) {
      useAppStore.setState((state) => ({
        readMarkerByChannel: {
          ...state.readMarkerByChannel,
          [activeTextChannelId]: lastTs
        }
      }));
    }
  }, [nearBottom, messages, activeTextChannelId, readMarkerTs]);

  // Per-channel composer drafts: stash on switch away, restore on arrival.
  useEffect(() => {
    const prev = prevChannelRef.current;
    if (prev && prev !== activeTextChannelId) {
      if (input.trim()) draftsRef.current.set(prev, input);
      else draftsRef.current.delete(prev);
      setInput(draftsRef.current.get(activeTextChannelId ?? '') ?? '');
    }
    prevChannelRef.current = activeTextChannelId;
    // input intentionally excluded: only channel switches move drafts
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTextChannelId]);

  const [highlightId, setHighlightId] = useState<string | null>(null);
  const jumpPagesRef = useRef(0);
  useEffect(() => {
    if (!pendingJump || pendingJump.channelId !== activeTextChannelId) return;
    const el = document.getElementById(`msg-${pendingJump.messageId}`);
    if (el) {
      el.scrollIntoView({ block: 'center' });
      setHighlightId(pendingJump.messageId);
      useAppStore.setState({ pendingJump: null });
      jumpPagesRef.current = 0;
      const t = window.setTimeout(() => setHighlightId(null), 3000);
      return () => window.clearTimeout(t);
    }
    if (messages.length > 0 && jumpPagesRef.current < 20) {
      jumpPagesRef.current += 1;
      const oldest = messages[0];
      void api
        .listMessages(activeTextChannelId!, oldest.createdAt + 1)
        .then(({ messages: older }) => {
          if (older.length === 0) return;
          useAppStore.setState((state) => ({
            messagesByChannel: {
              ...state.messagesByChannel,
              [activeTextChannelId!]: [
                ...older.filter(
                  (m) => !state.messagesByChannel[activeTextChannelId!]?.some((x) => x.id === m.id)
                ),
                ...(state.messagesByChannel[activeTextChannelId!] ?? [])
              ]
            }
          }));
        })
        .catch(() => undefined);
    }
    return undefined;
  }, [pendingJump, messages, activeTextChannelId]);

  // @mention autocomplete (mirrors the desktop app): token ends at cursor.
  const mentionMatch = useMemo(() => {
    const upto = input.slice(0, cursorPos);
    const m = upto.match(/@([\w.-]*)$/);
    if (!m) return null;
    const at = upto.length - m[0].length;
    if (at > 0 && !/[\s(]/.test(upto[at - 1])) return null;
    return { query: m[1].toLowerCase(), start: at, end: cursorPos };
  }, [input, cursorPos]);

  const mentionSuggestions = useMemo(() => {
    if (!mentionMatch || activeDmThread) return [];
    const out: { label: string; insert: string }[] = [];
    if ('everyone'.startsWith(mentionMatch.query)) {
      out.push({ label: 'everyone', insert: '@everyone' });
    }
    for (const mem of currentServer?.members ?? []) {
      if (mem.id === user?.id) continue;
      if (
        !mentionMatch.query ||
        mem.username.toLowerCase().includes(mentionMatch.query) ||
        mem.displayName.toLowerCase().includes(mentionMatch.query)
      ) {
        out.push({ label: mem.displayName, insert: `@${mem.username}` });
      }
      if (out.length >= 8) break;
    }
    return out.slice(0, 8);
  }, [mentionMatch, currentServer, user?.id, activeDmThread]);

  useEffect(() => {
    setShowPins(false);
  }, [activeTextChannelId]);

  useEffect(() => {
    if (!showPins) return;
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === 'Escape') setShowPins(false);
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [showPins]);

  useEffect(() => {
    setMentionSel(0);
    setMentionClosed(false);
  }, [mentionMatch?.query]);

  const showMentions = !mentionClosed && mentionSuggestions.length > 0;

  function applyMention(ix: number) {
    const suggestion = mentionSuggestions[ix];
    if (!suggestion || !mentionMatch) return;
    const next =
      input.slice(0, mentionMatch.start) +
      suggestion.insert +
      ' ' +
      input.slice(mentionMatch.end);
    const pos = mentionMatch.start + suggestion.insert.length + 1;
    setInput(next);
    setCursorPos(pos);
    requestAnimationFrame(() => {
      const el = inputRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(pos, pos);
      }
    });
  }

  async function handleFileSelect(files: FileList | null) {
    if (!files || files.length === 0) return;
    setUploading(true);
    try {
      const uploaded: Attachment[] = [];
      for (const file of Array.from(files)) {
        const { attachment } = await api.uploadFile(file);
        uploaded.push(attachment);
      }
      setPendingAttachments((prev) => [...prev, ...uploaded]);
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setUploading(false);
    }
  }

  async function handleSend() {
    if (!input.trim() && pendingAttachments.length === 0) return;
    const text = input;
    const atts = pendingAttachments;
    setInput('');
    setPendingAttachments([]);
    try {
      await sendMessage(text, atts);
    } catch (err) {
      setInput(text);
      setPendingAttachments(atts);
      showToast((err as Error).message, 'error');
    }
  }

  function handleSaveEdit(msg: Message) {
    if (!editDraft.trim()) return;
    editMessage(msg.id, editDraft.trim());
    setEditingId(null);
    setEditDraft('');
  }

  const headerTitle = activeDmThread
    ? activeDmThread.peer.displayName
    : activeChannel
      ? activeChannel.name
      : 'Chat';

  return (
    <div
      className="relative flex h-full min-w-0 flex-1 flex-col"
      onDragOver={(e) => e.preventDefault()}
      onDrop={(e) => {
        e.preventDefault();
        void handleFileSelect(e.dataTransfer.files);
      }}
    >
      {/* Header */}
      <header className="nx-pane flex h-12 shrink-0 items-center justify-between gap-2 border-b px-3 sm:px-4">
        <div className="flex min-w-0 items-center gap-2.5">
          {activeDmThread ? (
            <Avatar user={activeDmThread.peer} size="xs" />
          ) : (
            <Hash className="h-5 w-5 shrink-0 text-[var(--nx-text-placeholder)]" />
          )}
          <span className="truncate font-bold text-white">{headerTitle}</span>
          {activeChannel?.topic && (
            <span className="hidden truncate border-l border-white/10 pl-2.5 text-xs text-[var(--nx-text-faint)] md:inline">
              {activeChannel.topic}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          {voiceChannelId && (
            <button
              type="button"
              onClick={() => setShowVoiceStage(true)}
              className="inline-flex items-center gap-1.5 rounded-lg bg-[var(--nx-green)]/20 px-2.5 py-1 text-xs font-semibold text-[var(--nx-green-bright)] hover:bg-[var(--nx-green)]/30 cursor-pointer"
            >
              <MonitorUp className="h-3.5 w-3.5" />
              View Voice / Stream
            </button>
          )}
          {activeDmThread && (
            <button
              type="button"
              onClick={() =>
                startDirectCall(activeDmThread.peer.id, activeDmThread.channelId)
              }
              title="Start Voice & Stream Call"
              className="rounded-lg p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
            >
              <PhoneCall className="h-4 w-4" />
            </button>
          )}
          {activeTextChannelId && (
            <button
              type="button"
              onClick={() => {
                const opening = !showPins;
                setShowPins(opening);
                if (opening) {
                  void api
                    .listPins(activeTextChannelId)
                    .then(setPinsList)
                    .catch(() => setPinsList([]));
                }
              }}
              title="Pinned Messages"
              className={`rounded-lg p-1.5 transition cursor-pointer ${
                showPins ? 'text-white bg-white/10' : 'text-[var(--nx-text-muted)] hover:bg-white/10'
              }`}
            >
              <Pin className="h-4 w-4" />
            </button>
          )}
          <button
            type="button"
            onClick={() => setActiveModal('search')}
            title="Search messages"
            className="rounded-lg p-1.5 text-[var(--nx-text-muted)] transition hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <Search className="h-4 w-4" />
          </button>
          {activeDmThread && (
            <button type="button" onClick={toggleDmProfile} aria-pressed={showDmProfile}
              aria-label={showDmProfile ? 'Hide profile' : 'Show profile'}
              className={'rounded-lg p-1.5 transition hover:bg-white/10 ' + (showDmProfile ? 'bg-white/10 text-white' : 'text-[var(--nx-text-muted)]')}>
              <Users className="h-4 w-4" />
            </button>
          )}
          {viewMode === 'server' && (
            <button
              type="button"
              onClick={toggleMemberList}
              title="Toggle Member List"
              className={`rounded-lg p-1.5 transition cursor-pointer ${
                showMemberList ? 'text-white bg-white/10' : 'text-[var(--nx-text-muted)] hover:bg-white/10'
              }`}
            >
              <Users className="h-4 w-4" />
            </button>
          )}
        </div>
      </header>

      {showPins && (
        <>
          <div className="fixed inset-0 z-20" onClick={() => setShowPins(false)} />
          <div className="absolute right-3 top-14 z-30 flex max-h-[60vh] w-96 flex-col gap-1 overflow-y-auto rounded-xl border border-white/10 bg-[var(--nx-bg-elevated)] p-3 shadow-2xl">
          <div className="pb-1 text-sm font-bold text-white">📌 Pinned Messages</div>
          {pinsList.length === 0 && (
            <div className="py-4 text-center text-sm text-[var(--nx-text-faint)]">
              No pinned messages in this channel yet.
            </div>
          )}
          {pinsList.map((pin) => (
            <div
              key={pin.id}
              className="flex cursor-pointer items-start gap-2 rounded-lg px-2 py-2 hover:bg-white/5"
              onClick={() => {
                setShowPins(false);
                jumpToMessage(pin);
              }}
            >
              <div className="min-w-0 flex-1">
                <div className="flex items-baseline gap-2">
                  <span className="truncate text-sm font-semibold text-white">
                    {pin.author.displayName}
                  </span>
                  <span className="text-[11px] text-[var(--nx-text-faint)]">
                    {new Date(pin.createdAt).toLocaleTimeString([], {
                      hour: '2-digit',
                      minute: '2-digit'
                    })}
                  </span>
                </div>
                <div className="truncate text-sm text-[var(--nx-text-muted)]">
                  {pin.content || '[attachment]'}
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  void togglePin(pin);
                  setPinsList((list) => list.filter((m) => m.id !== pin.id));
                }}
                className="shrink-0 rounded-md bg-white/5 px-2 py-1 text-xs font-medium text-[var(--nx-text-muted)] hover:bg-[var(--nx-red)]/20 hover:text-white cursor-pointer"
              >
                Unpin
              </button>
            </div>
          ))}
          </div>
        </>
      )}

      {/* Messages Feed */}
      <div
        className="flex-1 overflow-y-auto px-4 py-4 space-y-1"
        onScroll={(e) => {
          const el = e.currentTarget;
          const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 140;
          nearBottomRef.current = atBottom;
          setNearBottom(atBottom);
        }}
      >
        {messages.length === 0 && (
          <div className="py-10 text-center">
            <div className="mx-auto mb-3 flex h-14 w-14 items-center justify-center rounded-full bg-[var(--nx-bg-active)] text-white">
              <Hash className="h-7 w-7" />
            </div>
            <h3 className="text-lg font-bold text-white">Welcome to #{headerTitle}!</h3>
            <p className="mt-1 text-sm text-[var(--nx-text-faint)]">
              Start the conversation or drop images, videos, and clips directly here.
            </p>
          </div>
        )}

        {messages.map((msg, idx) => {
          const prev = idx > 0 ? messages[idx - 1] : null;
          const isGrouped =
            prev &&
            prev.authorId === msg.authorId &&
            !msg.replyTo &&
            msg.createdAt - prev.createdAt < 5 * 60 * 1000;
          const isOwn = msg.authorId === user?.id;
          const timeStr = new Date(msg.createdAt).toLocaleTimeString([], {
            hour: '2-digit',
            minute: '2-digit'
          });

          const showNewDivider =
            readMarkerTs > 0 &&
            prev !== null &&
            prev.createdAt <= readMarkerTs &&
            msg.createdAt > readMarkerTs;
          return (
            <Fragment key={msg.id}>
              {showNewDivider && (
                <div className="my-2 flex items-center gap-2 px-2">
                  <span className="text-[11px] font-bold tracking-wide text-[var(--nx-red)]">
                    NEW
                  </span>
                  <span className="h-px flex-1 bg-[var(--nx-red)]/60" />
                </div>
              )}
            <div
              id={`msg-${msg.id}`}
              onDoubleClick={() => {
                if (isOwn) {
                  setEditingId(msg.id);
                  setEditDraft(msg.content);
                }
              }}
              className={`group relative rounded-md px-2 py-1 hover:bg-[var(--nx-bg-hover)] ${
                highlightId === msg.id ? 'bg-[var(--nx-accent)]/25' : ''
              } ${
                isGrouped ? 'mt-0' : 'mt-3 pt-1'
              }`}
            >
              {/* Hover Action Toolbar */}
              <div className="absolute -top-3 right-3 hidden items-center gap-0.5 rounded-lg border border-white/10 bg-[var(--nx-bg-elevated)] p-0.5 shadow-lg group-hover:flex z-10">
                <button
                  type="button"
                  onClick={() =>
                    setReactionPickerFor(reactionPickerFor === msg.id ? null : msg.id)
                  }
                  title="Add Reaction"
                  className="rounded p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <SmilePlus className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => setReplyingTo(msg)}
                  title="Reply"
                  className="rounded p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <Reply className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void togglePin(msg)}
                  title={msg.pinned ? 'Unpin' : 'Pin'}
                  className={`rounded p-1.5 hover:bg-white/10 cursor-pointer ${
                    msg.pinned ? 'text-[var(--nx-horn)]' : 'text-[var(--nx-text-muted)] hover:text-white'
                  }`}
                >
                  <Pin className="h-3.5 w-3.5" />
                </button>
                {isOwn && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        setEditingId(msg.id);
                        setEditDraft(msg.content);
                      }}
                      title="Edit"
                      className="rounded p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => deleteMessage(msg.id, msg.channelId)}
                      title="Delete"
                      className="rounded p-1.5 text-[var(--nx-red)] hover:bg-[var(--nx-red)]/15 cursor-pointer"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </>
                )}
              </div>

              {reactionPickerFor === msg.id && (
                <div className="absolute right-3 top-6 z-20 flex gap-1 rounded-xl border border-white/10 bg-[var(--nx-bg-rail)] p-1.5 shadow-xl">
                  {QUICK_REACTIONS.map((emoji) => (
                    <button
                      key={emoji}
                      type="button"
                      onClick={() => {
                        toggleReaction(msg.id, msg.channelId, emoji);
                        setReactionPickerFor(null);
                      }}
                      className="rounded p-1 text-base hover:bg-white/10 cursor-pointer"
                    >
                      {emoji}
                    </button>
                  ))}
                </div>
              )}

              {/* Quoted Reply */}
              {msg.replyTo && (
                <div
                  className="mb-1 flex cursor-pointer items-center gap-2 pl-12 text-xs text-[var(--nx-text-faint)] hover:text-[var(--nx-text-body)]"
                  title="Jump to original message"
                  onClick={() =>
                    msg.replyTo && jumpToMessage({ id: msg.replyTo.id, channelId: msg.channelId })
                  }
                >
                  <span className="h-2 w-4 rounded-tl border-l-2 border-t-2 border-[#4e5058]" />
                  <span className="font-semibold text-[var(--nx-text-body)]">{msg.replyTo.authorName}</span>
                  <span className="truncate">{msg.replyTo.content}</span>
                </div>
              )}

              <div className="flex items-start gap-3">
                {isGrouped ? (
                  <span className="w-9 shrink-0 pt-1 text-center text-[10px] text-transparent group-hover:text-[var(--nx-text-faint)] select-none">
                    {timeStr}
                  </span>
                ) : (
                  <div
                    className="cursor-pointer pt-0.5"
                    title="View Profile"
                    onClick={() => openUserProfile(msg.authorId)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      openUserContextMenu(msg.authorId, e.clientX, e.clientY);
                    }}
                  >
                    <Avatar user={msg.author} size="md" showPresence={false} />
                  </div>
                )}

                <div className="min-w-0 flex-1">
                  {!isGrouped && (
                    <div
                      className="flex items-baseline gap-2"
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openUserContextMenu(msg.authorId, e.clientX, e.clientY);
                      }}
                    >
                      <span
                        className="cursor-pointer font-semibold text-white hover:underline"
                        title="View Profile"
                        onClick={() => openUserProfile(msg.authorId)}
                      >
                        {msg.author.displayName}
                      </span>
                      <span className="text-[11px] text-[var(--nx-text-faint)]">{timeStr}</span>
                    </div>
                  )}

                  {editingId === msg.id ? (
                    <div className="mt-1 space-y-1.5">
                      <input
                        type="text"
                        value={editDraft}
                        onChange={(e) => setEditDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') handleSaveEdit(msg);
                          if (e.key === 'Escape') setEditingId(null);
                        }}
                        autoFocus
                        className="w-full rounded-lg bg-[var(--nx-bg-input)] px-3 py-1.5 text-sm text-white outline-none ring-1 ring-[var(--nx-accent)]"
                      />
                      <div className="flex gap-2 text-xs text-[var(--nx-text-faint)]">
                        <button
                          type="button"
                          onClick={() => handleSaveEdit(msg)}
                          className="text-[var(--nx-link)] hover:underline cursor-pointer"
                        >
                          Save
                        </button>
                        <button
                          type="button"
                          onClick={() => setEditingId(null)}
                          className="hover:underline cursor-pointer"
                        >
                          Cancel
                        </button>
                      </div>
                    </div>
                  ) : (
                    msg.content && (
                      <div className="flex items-baseline gap-1.5">
                        <RichMessageContent content={msg.content} />
                        {msg.editedAt && (
                          <span className="text-[10px] text-[var(--nx-text-faint)]">(edited)</span>
                        )}
                        {msg.pinned && (
                          <span className="text-[10px] text-[var(--nx-horn)]">📌 pinned</span>
                        )}
                      </div>
                    )
                  )}

                  {/* Attachments */}
                  {msg.attachments.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-2">
                      {msg.attachments.map((att) => {
                        const fullUrl = resolveAssetUrl(serverUrl, att.url);
                        if (att.mimeType.startsWith('image/')) {
                          return (
                            <img
                              key={att.id}
                              src={fullUrl}
                              alt={att.filename}
                              onClick={() => setLightboxUrl(fullUrl)}
                              className="max-h-72 max-w-sm rounded-lg border border-white/10 object-cover cursor-pointer hover:opacity-95"
                            />
                          );
                        }
                        if (att.mimeType.startsWith('video/')) {
                          return (
                            <video
                              key={att.id}
                              src={fullUrl}
                              controls
                              className="max-h-72 max-w-md rounded-lg border border-white/10"
                            />
                          );
                        }
                        return (
                          <a
                            key={att.id}
                            href={fullUrl}
                            target="_blank"
                            rel="noreferrer"
                            className="flex items-center gap-2 rounded-lg border border-white/10 bg-[var(--nx-bg-sidebar)] px-3 py-2 text-xs text-[var(--nx-link)] hover:bg-[var(--nx-bg-hover)]"
                          >
                            <FileText className="h-4 w-4 shrink-0" />
                            <span className="truncate max-w-[200px]">{att.filename}</span>
                          </a>
                        );
                      })}
                    </div>
                  )}

                  {/* Reactions */}
                  {msg.reactions.length > 0 && (
                    <div className="mt-1.5 flex flex-wrap gap-1.5">
                      {msg.reactions.map((r) => {
                        const reactedBySelf = user ? r.userIds.includes(user.id) : false;
                        return (
                          <button
                            key={r.emoji}
                            type="button"
                            onClick={() => toggleReaction(msg.id, msg.channelId, r.emoji)}
                            className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-xs transition cursor-pointer ${
                              reactedBySelf
                                ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                                : 'border-white/10 bg-[var(--nx-bg-sidebar)] text-[var(--nx-text-muted)] hover:border-white/25'
                            }`}
                          >
                            <span>{r.emoji}</span>
                            <span className="font-semibold">{r.count}</span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              </div>
            </div>
            </Fragment>
          );
        })}
        <div ref={bottomRef} />
      </div>

      {!nearBottom && messages.length > 0 && (
        <button
          type="button"
          onClick={() => {
            nearBottomRef.current = true;
            setNearBottom(true);
            bottomRef.current?.scrollIntoView({ behavior: 'smooth' });
          }}
          className="absolute right-4 bottom-28 z-20 rounded-full bg-[var(--nx-accent)] px-3 py-1.5 text-xs font-semibold text-white shadow-lg transition hover:bg-[var(--nx-accent-hover)] cursor-pointer"
        >
          ↓ New messages
        </button>
      )}

      {/* Composer */}
      <div className="shrink-0 px-4 pb-4">
        <div className="mb-1 flex h-5 items-center gap-1.5 px-1 text-xs text-[var(--nx-text-muted)]">
          {typingUsers.length > 0 && (
            <>
              <span className="flex gap-1" aria-hidden="true">
                {[0, 1, 2].map((i) => (
                  <span
                    key={i}
                    className="typing-dot inline-block h-1.5 w-1.5 rounded-full bg-[var(--nx-text-muted)]"
                  />
                ))}
              </span>
              <span>
                <span className="font-semibold text-white">
                  {typingUsers.map((t) => t.displayName).join(', ')}
                </span>{' '}
                {typingUsers.length === 1 ? 'is' : 'are'} typing…
              </span>
            </>
          )}
        </div>

        {replyingTo && (
          <div className="flex items-center justify-between rounded-t-xl bg-[var(--nx-bg-sidebar)] px-3.5 py-2 text-xs text-[var(--nx-text-muted)]">
            <span>
              Replying to{' '}
              <strong className="text-white">{replyingTo.author.displayName}</strong>
            </span>
            <button
              type="button"
              onClick={() => setReplyingTo(null)}
              className="text-[var(--nx-text-faint)] hover:text-white cursor-pointer"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        )}

        {pendingAttachments.length > 0 && (
          <div className="flex flex-wrap gap-2 bg-[var(--nx-bg-sidebar)] px-3.5 py-2 border-b border-white/5">
            {pendingAttachments.map((att) => (
              <div
                key={att.id}
                className="flex items-center gap-2 rounded-lg bg-[var(--nx-bg-rail)] px-2.5 py-1 text-xs text-white"
              >
                <span className="truncate max-w-[160px]">{att.filename}</span>
                <button
                  type="button"
                  onClick={() =>
                    setPendingAttachments((list) => list.filter((x) => x.id !== att.id))
                  }
                  className="text-[var(--nx-text-faint)] hover:text-[var(--nx-red)] cursor-pointer"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>
        )}

        {showMentions && (
          <div className="mb-1 flex flex-col gap-1 rounded-xl border border-white/10 bg-[var(--nx-bg-elevated)] p-1.5">
            {mentionSuggestions.map((suggestion, ix) => (
              <button
                key={suggestion.insert}
                type="button"
                onMouseDown={(e) => {
                  e.preventDefault();
                  applyMention(ix);
                }}
                onMouseEnter={() => setMentionSel(ix)}
                className={`flex cursor-pointer items-baseline gap-2 rounded-lg px-2.5 py-1.5 text-left ${
                  ix === mentionSel
                    ? 'bg-[var(--nx-bg-active)]'
                    : 'bg-[var(--nx-bg-main)] hover:bg-[var(--nx-bg-hover)]'
                }`}
              >
                <span className="text-sm font-semibold text-white">{suggestion.label}</span>
                <span className="text-xs text-[var(--nx-text-faint)]">{suggestion.insert}</span>
              </button>
            ))}
          </div>
        )}

        <div
          className={`flex items-center gap-2 bg-[var(--nx-bg-input)] px-3 py-2 ${
            replyingTo || pendingAttachments.length > 0 ? 'rounded-b-xl' : 'rounded-xl'
          }`}
        >
          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="hidden"
            onChange={(e) => {
              void handleFileSelect(e.target.files);
              e.target.value = '';
            }}
          />
          <button
            type="button"
            disabled={uploading}
            onClick={() => fileInputRef.current?.click()}
            title="Attach File, Image or Clip (up to 50 MB)"
            className="rounded-lg p-1.5 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <Paperclip className={`h-5 w-5 ${uploading ? 'animate-pulse text-[var(--nx-accent)]' : ''}`} />
          </button>

          <textarea
            ref={inputRef}
            rows={1}
            value={input}
            onChange={(e) => {
              setInput(e.target.value);
              setCursorPos(e.target.selectionStart ?? e.target.value.length);
              emitTyping();
            }}
            onSelect={(e) => {
              setCursorPos(e.currentTarget.selectionStart ?? input.length);
            }}
            onKeyDown={(e) => {
              if (showMentions) {
                if (e.key === 'ArrowDown') {
                  e.preventDefault();
                  setMentionSel((i) => (i + 1) % mentionSuggestions.length);
                  return;
                }
                if (e.key === 'ArrowUp') {
                  e.preventDefault();
                  setMentionSel(
                    (i) => (i - 1 + mentionSuggestions.length) % mentionSuggestions.length
                  );
                  return;
                }
                if (e.key === 'Escape') {
                  setMentionClosed(true);
                  return;
                }
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  applyMention(mentionSel);
                  return;
                }
              }
              if (e.key === 'Enter' && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
            disabled={slowmodeRemaining > 0 || channelLockedForMe}
            placeholder={
              channelLockedForMe
                ? 'This channel is locked — only managers can send messages'
                : slowmodeRemaining > 0
                  ? `Slowmode — wait ${slowmodeRemaining}s`
                  : `Message ${activeDmThread ? `@${activeDmThread.peer.username}` : `#${headerTitle}`}`
            }
            className="max-h-36 flex-1 resize-none bg-transparent text-[15px] text-white placeholder-[var(--nx-text-placeholder)] outline-none disabled:opacity-60"
          />

          {MAX_MESSAGE_LENGTH - input.length < 1000 && (
            <span
              className={`text-xs tabular-nums ${
                MAX_MESSAGE_LENGTH - input.length < 100
                  ? 'font-semibold text-[var(--nx-red-bright)]'
                  : MAX_MESSAGE_LENGTH - input.length < 500
                    ? 'text-[var(--nx-amber)]'
                    : 'text-[var(--nx-text-faint)]'
              }`}
              title="Characters remaining"
            >
              {MAX_MESSAGE_LENGTH - input.length}
            </span>
          )}

          <button
            type="button"
            disabled={slowmodeRemaining > 0 || channelLockedForMe}
            onClick={() => void handleSend()}
            className="rounded-lg bg-[var(--nx-accent)] p-2 text-white transition hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
            title={
              channelLockedForMe
                ? 'This channel is locked'
                : slowmodeRemaining > 0
                  ? `Slowmode — wait ${slowmodeRemaining}s`
                  : 'Send Message'
            }
          >
            <Send className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Image Lightbox */}
      {lightboxUrl && (
        <div
          onClick={() => setLightboxUrl(null)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-6"
        >
          <img src={lightboxUrl} alt="Preview" className="max-h-full max-w-full rounded-xl" />
        </div>
      )}
    </div>
  );
}
