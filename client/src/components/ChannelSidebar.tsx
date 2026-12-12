import { useEffect, useState, type MouseEvent } from 'react';
import { createPortal } from 'react-dom';
import {
  ChevronDown,
  Hash,
  HeadphoneOff,
  Headphones,
  Lock,
  Mic,
  MicOff,
  MonitorUp,
  PhoneOff,
  Plus,
  Radio,
  Settings,
  Trash2,
  UserPlus,
  Users,
  Video,
  VideoOff,
  Volume2,
  X
} from 'lucide-react';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';
import { PERMISSIONS, hasPermission, type Channel } from '@unicorn/shared';

export function ChannelSidebar() {
  const {
    user,
    viewMode,
    servers,
    activeServerId,
    activeTextChannelId,
    dmThreads,
    friends,
    unreadChannels,
    mentionCounts,
    voiceChannelId,
    voiceChannelName,
    voiceParticipantsByChannel,
    muted,
    deafened,
    isStreaming,
    localStreamMeta,
    localCameraStream,
    setCameraEnabled,
    showVoiceStage,
    selectChannel,
    joinVoiceChannel,
    leaveVoiceChannel,
    toggleMute,
    toggleDeafen,
    stopScreenShare,
    setShowVoiceStage,
    setActiveModal,
    setViewHome,
    openChannelSettings,
    openCreateChannel,
    openUserContextMenu,
    moveVoiceUser,
    watchStream,
    setFocusedStreamerId,
    refreshWorkspace,
    showToast
  } = useAppStore();

  const currentServer = servers.find((s) => s.server.id === activeServerId) ?? null;
  const permInput = currentServer
    ? {
        roles: currentServer.roles ?? [],
        memberRoles: currentServer.memberRoles ?? {},
        channelOverrides: currentServer.channelOverrides ?? [],
        isOwner: currentServer.server.ownerId === user?.id
      }
    : null;
  const canViewChannel = (ch: Channel) =>
    !permInput || !user || hasPermission(permInput, user.id, PERMISSIONS.VIEW_CHANNELS, ch.id);
  const canManageServer = Boolean(
    permInput && user && hasPermission(permInput, user.id, PERMISSIONS.MANAGE_SERVER)
  );
  const textChannels = (currentServer?.channels.filter((c) => c.type === 'text') ?? []).filter(
    canViewChannel
  );
  const voiceChannels = (currentServer?.channels.filter((c) => c.type === 'voice') ?? []).filter(
    canViewChannel
  );
  const categories = currentServer?.categories ?? [];
  const isServerOwner = Boolean(currentServer && user && currentServer.server.ownerId === user.id);
  const pendingCount = friends.filter((f) => f.status === 'pending_incoming').length;

  const [collapsedCategories, setCollapsedCategories] = useState<Record<string, boolean>>({});
  const [dragOverChannelId, setDragOverChannelId] = useState<string | null>(null);
  const [confirmDeleteCategoryId, setConfirmDeleteCategoryId] = useState<string | null>(null);

  const [menu, setMenu] = useState<{ x: number; y: number; channel?: Channel } | null>(null);
  const canManageChannels = Boolean(permInput && user && hasPermission(permInput, user.id, PERMISSIONS.MANAGE_CHANNELS));

  useEffect(() => { setMenu(null); }, [activeServerId, viewMode]);
  useEffect(() => {
    if (!menu) return;
    const close = (event: KeyboardEvent) => { if (event.key === 'Escape') setMenu(null); };
    window.addEventListener('keydown', close);
    return () => window.removeEventListener('keydown', close);
  }, [menu]);

  function openServerMenu(event: MouseEvent, channel?: Channel) {
    if (channel && !canManageChannels) return;
    event.preventDefault();
    event.stopPropagation();
    const bounds = event.currentTarget.getBoundingClientRect();
    setMenu({
      x: event.clientX || bounds.left,
      y: event.clientY || bounds.bottom,
      channel
    });
  }

  function deleteControl(channel: Channel) {
    return isServerOwner && (
      <button type="button" aria-label={'Delete ' + channel.name} title="Delete channel"
        onClick={() => openChannelSettings(channel.id, true)}
        className="shrink-0 rounded p-1 text-[var(--nx-text-faint)] hover:text-[var(--nx-red-bright)]">
        <X className="h-3.5 w-3.5" />
      </button>
    );
  }

  async function toggleChannelLock(channel: Channel) {
    try {
      await api.updateChannel(channel.id, { isLocked: !channel.isLocked });
      await refreshWorkspace();
      showToast(channel.isLocked ? 'Channel unlocked' : 'Channel locked');
    } catch (error) {
      showToast((error as Error).message, 'error');
    }
  }

  function menuAction(label: string, action: () => void) {
    return <button type="button"
      className="w-full rounded-md px-3 py-2 text-left text-sm text-[var(--nx-text-body)] hover:bg-[var(--nx-bg-hover)]"
      onClick={() => { setMenu(null); action(); }}>{label}</button>;
  }

  function renderMenu() {
    if (!menu || !currentServer) return null;
    const channel = menu.channel;
    return createPortal(
      <div className="fixed inset-0 z-40" onClick={() => setMenu(null)}
        onContextMenu={(event) => { event.preventDefault(); setMenu(null); }}>
        <div className="nx-glass nx-toast-in absolute w-56 rounded-xl border p-1.5 shadow-xl"
          aria-label={channel ? 'Channel actions' : 'Server actions'}
          onClick={(event) => event.stopPropagation()}
          style={{ left: Math.max(8, Math.min(menu.x, window.innerWidth - 232)), top: Math.max(8, Math.min(menu.y, window.innerHeight - 200)) }}>
          <div className="truncate px-3 py-1 text-xs text-[var(--nx-text-muted)]">{channel?.name ?? currentServer.server.name}</div>
          {channel ? <>
            {menuAction('Edit channel', () => openChannelSettings(channel.id))}
            {menuAction(channel.isLocked ? 'Unlock channel' : 'Lock channel', () => void toggleChannelLock(channel))}
          </> : <>
            {currentServer.server.inviteCode && menuAction('Copy invite code', () => {
              if (!navigator.clipboard) { setActiveModal('invite'); return; }
              void navigator.clipboard.writeText(currentServer.server.inviteCode)
                .then(() => showToast('Invite code copied'))
                .catch(() => setActiveModal('invite'));
            })}
            {canManageServer && menuAction('Roles & permissions', () => setActiveModal('serverSettings', 'members'))}
            {canManageServer && menuAction('Server settings', () => setActiveModal('serverSettings'))}
            {canManageChannels && menuAction('Create channel', () => openCreateChannel())}
          </>}
        </div>
      </div>, document.body
    );
  }

  function renderTextChannel(ch: Channel) {
    const isActive = activeTextChannelId === ch.id && !showVoiceStage;
    const unread = unreadChannels[ch.id] ?? 0;
    const mentions = mentionCounts[ch.id] ?? 0;
    return (
      <div key={ch.id} className="group flex items-center gap-0.5" onContextMenu={(event) => openServerMenu(event, ch)}>
        <button
          type="button"
          onClick={() => void selectChannel(ch.id)}
          className={`flex flex-1 min-w-0 items-center justify-between rounded-md px-2 py-1.5 text-sm transition cursor-pointer ${
            isActive
              ? 'bg-[var(--nx-bg-active)] font-medium text-white'
              : unread > 0
                ? 'font-semibold text-white hover:bg-[var(--nx-bg-hover)]'
                : 'text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-[var(--nx-text-body)]'
          }`}
        >
          <span className="flex min-w-0 items-center gap-2">
            <Hash className="h-4 w-4 shrink-0 text-[var(--nx-text-placeholder)]" />
            <span className="truncate">{ch.name}</span>
            {ch.isLocked && (
              <Lock className="h-3 w-3 shrink-0 text-[var(--nx-amber)]" aria-label="Locked" />
            )}
            {ch.slowmodeSeconds > 0 && (
              <span className="shrink-0 text-[10px] text-[var(--nx-text-faint)]">
                ⏳{ch.slowmodeSeconds}s
              </span>
            )}
          </span>
          {(unread > 0 || mentions > 0) && (
            <span className="rounded-full bg-[var(--nx-red)] px-1.5 text-[10px] font-bold text-white">
              {mentions > 0 ? mentions : unread}
            </span>
          )}
        </button>
        {deleteControl(ch)}
      </div>
    );
  }

  function renderVoiceChannel(ch: Channel) {
    const isJoined = voiceChannelId === ch.id;
    const participants = voiceParticipantsByChannel[ch.id] ?? [];
    return (
      <div
        key={ch.id}
        className={
          dragOverChannelId === ch.id
            ? 'rounded-md bg-[var(--nx-accent)]/10 ring-2 ring-[var(--nx-accent)]'
            : undefined
        }
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
          setDragOverChannelId(ch.id);
        }}
        onDragLeave={() => {
          setDragOverChannelId((cur) => (cur === ch.id ? null : cur));
        }}
        onDrop={(e) => {
          e.preventDefault();
          setDragOverChannelId(null);
          const targetUserId = e.dataTransfer.getData('text/plain');
          if (targetUserId) {
            moveVoiceUser(targetUserId, ch.id);
          }
        }}
      >
        <div className="group flex items-center gap-0.5" onContextMenu={(event) => openServerMenu(event, ch)}>
          <button
            type="button"
            onClick={() => void joinVoiceChannel(ch)}
            className={`flex flex-1 min-w-0 items-center justify-between rounded-md px-2 py-1.5 text-sm transition cursor-pointer ${
              isJoined
                ? 'bg-[var(--nx-bg-active)]/80 font-medium text-[var(--nx-green)]'
                : 'text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-[var(--nx-text-body)]'
            }`}
          >
            <span className="flex min-w-0 items-center gap-2">
              {ch.isStage ? (
                <Radio className="h-4 w-4 shrink-0 text-[var(--nx-amber)]" />
              ) : (
                <Volume2 className="h-4 w-4 shrink-0" />
              )}
              <span className="truncate">{ch.name}</span>
              {ch.isStage && (
                <span className="rounded bg-[var(--nx-amber)]/20 px-1 py-px text-[9px] font-bold text-[var(--nx-amber)]">
                  STAGE
                </span>
              )}
              {ch.isLocked && (
                <Lock className="h-3 w-3 shrink-0 text-[var(--nx-amber)]" aria-label="Locked" />
              )}
            </span>
            {participants.length > 0 && (
              <span className="text-[11px] text-[var(--nx-text-faint)]">{participants.length}</span>
            )}
          </button>
          {deleteControl(ch)}
        </div>

        {participants.length > 0 && (
          <div className="mt-0.5 space-y-0.5 pl-6 pr-1">
            {participants.map((p) => (
              <div
                key={p.userId}
                draggable
                onDragStart={(e) => {
                  e.dataTransfer.setData('text/plain', p.userId);
                  e.dataTransfer.effectAllowed = 'move';
                }}
                onClick={async () => {
                  await joinVoiceChannel(ch);
                  if (p.streaming) {
                    if (p.userId === user?.id) {
                      setFocusedStreamerId(p.userId);
                    } else {
                      watchStream(p.userId);
                    }
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  openUserContextMenu(p.userId, e.clientX, e.clientY);
                }}
                title="Drag to move to another voice channel"
                className="flex cursor-grab items-center justify-between rounded px-1.5 py-1 text-xs text-[var(--nx-text-muted)] hover:bg-[var(--nx-bg-hover)] active:cursor-grabbing"
              >
                <div className="flex min-w-0 items-center gap-2">
                  <Avatar user={p.user} size="xs" showPresence={false} speaking={p.speaking} />
                  <span className="truncate">{p.user.displayName}</span>
                </div>
                <div className="flex items-center gap-1">
                  {p.streaming && (
                    <span className="inline-flex items-center gap-0.5 rounded bg-[var(--nx-red)] px-1.5 py-0.5 text-[9px] font-bold text-white">
                      LIVE {p.streamMeta?.fps ?? 60}
                    </span>
                  )}
                  {p.deafened ? (
                    <HeadphoneOff className="h-3 w-3 text-[var(--nx-red)]" />
                  ) : p.muted ? (
                    <MicOff className="h-3 w-3 text-[var(--nx-red)]" />
                  ) : null}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }

  async function handleDeleteCategory(categoryId: string) {
    if (!currentServer) return;
    try {
      await api.deleteCategory(currentServer.server.id, categoryId);
      await refreshWorkspace();
      showToast('Category deleted — its channels are now uncategorized');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  return (
    <aside className="nx-pane flex h-full w-36 shrink-0 flex-col border-r select-none sm:w-60">
      {renderMenu()}
      {/* Header */}
      {viewMode === 'server' && currentServer ? (
        <div onContextMenu={(event) => openServerMenu(event)} className="nx-pane flex h-12 shrink-0 items-center justify-between border-b px-3">
          <button type="button" title="Server actions" aria-haspopup="true"
            onClick={(event) => openServerMenu(event)}
            className="flex min-w-0 items-center gap-1 rounded text-left text-[15px] font-bold text-white">
            <span className="truncate">{currentServer.server.name}</span>
            <ChevronDown aria-hidden className="h-3.5 w-3.5 shrink-0 text-[var(--nx-text-muted)]" />
          </button>
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => setActiveModal('invite')}
              title="Invite people" aria-label="Invite people"
              className="rounded p-1 text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white cursor-pointer"
            >
              <UserPlus className="h-4 w-4" />
            </button>
          </div>
        </div>
      ) : (
        <div className="flex h-12 shrink-0 items-center justify-between border-b border-[var(--nx-bg-deep)] px-4">
          <h2 className="text-[15px] font-bold text-white">Direct Messages</h2>
        </div>
      )}

      {/* Channel / DM List */}
      <div className="flex-1 overflow-y-auto px-2 py-3 space-y-4">
        {viewMode === 'home' ? (
          <>
            <button
              type="button"
              onClick={() => {
                setViewHome();
                useAppStore.setState({ activeTextChannelId: null });
              }}
              className={`flex w-full items-center justify-between rounded-md px-2.5 py-2 text-sm font-medium transition cursor-pointer ${
                activeTextChannelId === null
                  ? 'bg-[var(--nx-bg-active)] text-white'
                  : 'text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-[var(--nx-text-body)]'
              }`}
            >
              <span className="flex items-center gap-2.5">
                <Users className="h-4 w-4" />
                Friends
              </span>
              {pendingCount > 0 && (
                <span className="rounded-full bg-[var(--nx-red)] px-1.5 py-0.5 text-[10px] font-bold text-white">
                  {pendingCount}
                </span>
              )}
            </button>

            <div>
              <div className="mb-1.5 px-2 text-[11px] font-bold uppercase tracking-wider text-[var(--nx-text-faint)]">
                Direct Messages
              </div>
              <div className="space-y-0.5">
                {dmThreads.length === 0 && (
                  <p className="px-2 py-2 text-xs text-[var(--nx-text-placeholder)]">
                    No direct messages yet. Add a friend to start chatting or calling!
                  </p>
                )}
                {dmThreads.map((thread) => {
                  const isActive = activeTextChannelId === thread.channelId && !showVoiceStage;
                  const unread = unreadChannels[thread.channelId] ?? 0;
                  return (
                    <button
                      key={thread.channelId}
                      type="button"
                      onClick={() => void selectChannel(thread.channelId)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openUserContextMenu(thread.peer.id, e.clientX, e.clientY);
                      }}
                      className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-left transition cursor-pointer ${
                        isActive
                          ? 'bg-[var(--nx-bg-active)] text-white'
                          : 'text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-[var(--nx-text-body)]'
                      }`}
                    >
                      <div className="flex min-w-0 items-center gap-2.5">
                        <Avatar user={thread.peer} size="sm" />
                        <div className="min-w-0">
                          <div className="truncate text-sm font-medium">
                            {thread.peer.displayName}
                          </div>
                          {thread.lastMessagePreview && (
                            <div className="truncate text-[11px] text-[var(--nx-text-placeholder)]">
                              {thread.lastMessagePreview}
                            </div>
                          )}
                        </div>
                      </div>
                      {unread > 0 && (
                        <span className="ml-1 rounded-full bg-[var(--nx-red)] px-1.5 text-[10px] font-bold text-white">
                          {unread}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          </>
        ) : categories.length > 0 ? (
          <>
            {/* Uncategorized channels first (no header), then grouped categories */}
            <div className="space-y-0.5">
              {textChannels.filter((c) => !c.categoryId).map(renderTextChannel)}
            </div>
            <div className="space-y-1">
              {voiceChannels.filter((c) => !c.categoryId).map(renderVoiceChannel)}
            </div>

            {categories.map((cat) => {
              const collapsed = Boolean(collapsedCategories[cat.id]);
              const catText = textChannels.filter((c) => c.categoryId === cat.id);
              const catVoice = voiceChannels.filter((c) => c.categoryId === cat.id);
              return (
                <div key={cat.id} className="pt-1">
                  <div className="mb-1 flex items-center justify-between px-2">
                    <button
                      type="button"
                      onClick={() =>
                        setCollapsedCategories((prev) => ({ ...prev, [cat.id]: !prev[cat.id] }))
                      }
                      className="flex min-w-0 items-center gap-1 text-[11px] font-bold uppercase tracking-wider text-[var(--nx-text-faint)] hover:text-white cursor-pointer"
                    >
                      <ChevronDown
                        className={`h-3.5 w-3.5 shrink-0 transition-transform ${collapsed ? '-rotate-90' : ''}`}
                      />
                      <span className="truncate">{cat.name}</span>
                    </button>
                    {isServerOwner && (
                      <div className="flex shrink-0 items-center gap-0.5">
                        {confirmDeleteCategoryId === cat.id ? (
                          <button
                            type="button"
                            onClick={() => {
                              setConfirmDeleteCategoryId(null);
                              void handleDeleteCategory(cat.id);
                            }}
                            title="Confirm Delete Category (channels become uncategorized)"
                            className="rounded bg-[var(--nx-red)] px-1.5 py-0.5 text-[10px] font-bold text-white cursor-pointer"
                          >
                            Sure?
                          </button>
                        ) : (
                          <button
                            type="button"
                            onClick={() => setConfirmDeleteCategoryId(cat.id)}
                            title="Delete Category"
                            className="rounded p-0.5 text-[var(--nx-text-faint)] hover:text-[var(--nx-red)] cursor-pointer"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        )}
                        <button
                          type="button"
                          onClick={() => openCreateChannel(cat.id)}
                          title="Create Channel in Category"
                          className="rounded p-0.5 text-[var(--nx-text-faint)] hover:text-white cursor-pointer"
                        >
                          <Plus className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    )}
                  </div>
                  {!collapsed && (
                    <>
                      <div className="space-y-0.5">{catText.map(renderTextChannel)}</div>
                      <div className="space-y-1">{catVoice.map(renderVoiceChannel)}</div>
                    </>
                  )}
                </div>
              );
            })}

            {isServerOwner && (
              <button
                type="button"
                onClick={() => setActiveModal('createCategory')}
                className="flex w-full items-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-medium text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-white cursor-pointer"
              >
                <Plus className="h-3.5 w-3.5" /> Create Category
              </button>
            )}
          </>
        ) : (
          <>
            {/* Text Channels */}
            <div>
              <div className="mb-1 flex items-center justify-between px-2 text-[11px] font-bold uppercase tracking-wider text-[var(--nx-text-faint)]">
                <span>Text Channels</span>
                <button
                  type="button"
                  onClick={() => setActiveModal('createChannel')}
                  className="hover:text-white cursor-pointer"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              </div>
              <div className="space-y-0.5">{textChannels.map(renderTextChannel)}</div>
            </div>

            {/* Voice & Stream Channels */}
            <div>
              <div className="mb-1 flex items-center justify-between px-2 text-[11px] font-bold uppercase tracking-wider text-[var(--nx-text-faint)]">
                <span>Voice &amp; Stream</span>
                <button
                  type="button"
                  onClick={() => setActiveModal('createChannel')}
                  className="hover:text-white cursor-pointer"
                >
                  <Plus className="h-3.5 w-3.5" />
                </button>
              </div>

              <div className="space-y-1">{voiceChannels.map(renderVoiceChannel)}</div>
            </div>
            {isServerOwner && (
              <button
                type="button"
                onClick={() => setActiveModal('createCategory')}
                className="flex w-full items-center gap-1.5 rounded-md px-2 py-1.5 text-xs font-medium text-[var(--nx-text-faint)] hover:bg-[var(--nx-bg-hover)] hover:text-white cursor-pointer"
              >
                <Plus className="h-3.5 w-3.5" /> Create Category
              </button>
            )}
          </>
        )}
      </div>

      {/* Connected Voice & Stream Status Bar */}
      {voiceChannelId && (
        <div className="border-t border-[var(--nx-bg-deep)] bg-[var(--nx-bg-elevated)] px-3 py-2.5">
          <div className="flex items-center justify-between gap-2">
            <button
              type="button"
              onClick={() => setShowVoiceStage(true)}
              className="min-w-0 text-left cursor-pointer group"
            >
              <div className="flex items-center gap-1.5 text-xs font-bold text-[var(--nx-green)]">
                <Radio className="h-3.5 w-3.5 animate-pulse" />
                Voice Connected
              </div>
              <div className="truncate text-[11px] text-[var(--nx-text-faint)] group-hover:underline">
                {voiceChannelName}
              </div>
            </button>

            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => (isStreaming ? stopScreenShare() : setActiveModal('goLive'))}
                title={
                  isStreaming
                    ? `Stop Streaming (${localStreamMeta?.fps} FPS)`
                    : 'Share Screen (Source 60 FPS)'
                }
                className={`rounded-md p-1.5 transition cursor-pointer ${
                  isStreaming
                    ? 'bg-[var(--nx-green)] text-white hover:bg-[var(--nx-green-hover)]'
                    : 'bg-[var(--nx-bg-main)] text-[var(--nx-text-body)] hover:bg-[var(--nx-bg-active)]'
                }`}
              >
                <MonitorUp className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => {
                  void setCameraEnabled(!localCameraStream).catch((err) => {
                    showToast(err instanceof Error ? err.message : 'Camera failed to start', 'error');
                  });
                }}
                title={localCameraStream ? 'Turn Camera Off' : 'Turn Camera On'}
                className={`rounded-md p-1.5 transition cursor-pointer ${
                  localCameraStream
                    ? 'bg-[var(--nx-green)] text-white hover:bg-[var(--nx-green-hover)]'
                    : 'bg-[var(--nx-bg-main)] text-[var(--nx-text-body)] hover:bg-[var(--nx-bg-active)]'
                }`}
              >
                {localCameraStream ? <Video className="h-4 w-4" /> : <VideoOff className="h-4 w-4" />}
              </button>
              <button
                type="button"
                onClick={leaveVoiceChannel}
                title="Disconnect"
                className="rounded-md bg-[var(--nx-bg-main)] p-1.5 text-[var(--nx-red)] transition hover:bg-[var(--nx-red)] hover:text-white cursor-pointer"
              >
                <PhoneOff className="h-4 w-4" />
              </button>
            </div>
          </div>
        </div>
      )}

      {/* User Controls Footer */}
      {user && (
        <div className="flex h-[54px] shrink-0 items-center justify-between border-t border-[var(--nx-bg-deep)] bg-[var(--nx-bg-elevated)] px-2.5">
          <button
            type="button"
            onClick={() => setActiveModal('settings')}
            className="flex min-w-0 items-center gap-2 rounded-md px-1 py-1 text-left hover:bg-white/5 cursor-pointer"
          >
            <Avatar user={user} size="sm" />
            <div className="min-w-0">
              <div className="truncate text-xs font-semibold text-white">{user.displayName}</div>
              <div className="truncate text-[11px] text-[var(--nx-text-faint)]">
                {user.statusText || `@${user.username}`}
              </div>
            </div>
          </button>

          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={toggleMute}
              title={muted ? 'Unmute Mic' : 'Mute Mic'}
              className={`rounded-md p-1.5 transition cursor-pointer ${
                muted
                  ? 'text-[var(--nx-red)] hover:bg-white/10'
                  : 'text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white'
              }`}
            >
              {muted ? <MicOff className="h-4 w-4" /> : <Mic className="h-4 w-4" />}
            </button>
            <button
              type="button"
              onClick={toggleDeafen}
              title={deafened ? 'Undeafen' : 'Deafen'}
              className={`rounded-md p-1.5 transition cursor-pointer ${
                deafened
                  ? 'text-[var(--nx-red)] hover:bg-white/10'
                  : 'text-[var(--nx-text-muted)] hover:bg-white/10 hover:text-white'
              }`}
            >
              {deafened ? <HeadphoneOff className="h-4 w-4" /> : <Headphones className="h-4 w-4" />}
            </button>
            <button
              type="button"
              onClick={() => setActiveModal('settings')}
              title="Voice, Stream & Host Settings"
              className="rounded-md p-1.5 text-[var(--nx-text-muted)] transition hover:bg-white/10 hover:text-white cursor-pointer"
            >
              <Settings className="h-4 w-4" />
            </button>
          </div>
        </div>
      )}
    </aside>
  );
}
