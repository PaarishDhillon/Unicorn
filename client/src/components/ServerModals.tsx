import { useEffect, useState } from 'react';
import { Check, Copy, Hash, RefreshCw, ShieldCheck, Volume2, X } from 'lucide-react';
import { hasPermission, PERMISSION_OPTIONS, PERMISSIONS } from '@unicorn/shared';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

const SLOWMODE_OPTIONS = [
  { value: 0, label: 'Off' },
  { value: 5, label: '5 seconds' },
  { value: 15, label: '15 seconds' },
  { value: 30, label: '30 seconds' },
  { value: 60, label: '1 minute' },
  { value: 300, label: '5 minutes' }
] as const;

export function ServerModals() {
  const {
    user,
    activeModal,
    servers,
    activeServerId,
    serverNetworkInfo,
    hostSecurity,
    channelSettingsId,
    confirmChannelDeleteOnOpen,
    serverSettingsTab,
    setServerSettingsTab,
    openChannelSettings,
    openCreateChannel,
    createChannelCategoryId,
    setActiveModal,
    refreshWorkspace,
    refreshServerInfo,
    selectServer,
    selectChannel,
    showToast
  } = useAppStore();

  useEffect(() => {
    if (activeModal === 'invite') {
      void refreshServerInfo();
    }
  }, [activeModal, refreshServerInfo]);

  const [nameInput, setNameInput] = useState('');
  const [topicInput, setTopicInput] = useState('');
  const [channelType, setChannelType] = useState<'text' | 'voice'>('text');
  const [channelCategoryId, setChannelCategoryId] = useState<string>('');
  const [categoryInput, setCategoryInput] = useState('');
  const [settingsName, setSettingsName] = useState('');
  const [settingsTopic, setSettingsTopic] = useState('');
  const [settingsCategoryId, setSettingsCategoryId] = useState<string>('');
  const [createSlowmode, setCreateSlowmode] = useState(0);
  const [settingsSlowmode, setSettingsSlowmode] = useState(0);
  const [createIsStage, setCreateIsStage] = useState(false);
  const [settingsIsStage, setSettingsIsStage] = useState(false);
  const [createIsLocked, setCreateIsLocked] = useState(false);
  const [settingsIsLocked, setSettingsIsLocked] = useState(false);
  const [roleDrafts, setRoleDrafts] = useState<
    Record<string, { name: string; color: string; permissions: number }>
  >({});
  const [newRoleName, setNewRoleName] = useState('');
  const [newRoleColor, setNewRoleColor] = useState('var(--nx-accent)');
  const [newRolePerms, setNewRolePerms] = useState(
    PERMISSIONS.VIEW_CHANNELS | PERMISSIONS.SEND_MESSAGES | PERMISSIONS.CONNECT_VOICE | PERMISSIONS.STREAM
  );
  const [confirmDeleteRoleId, setConfirmDeleteRoleId] = useState<string | null>(null);
  const [serverNameInput, setServerNameInput] = useState('');
  const [serverIconColor, setServerIconColor] = useState('#5865f2');
  const [confirmDeleteServer, setConfirmDeleteServer] = useState(false);
  const [confirmDeleteChannel, setConfirmDeleteChannel] = useState(false);
  const [inviteInput, setInviteInput] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);

  // When the create-channel modal opens, prefill its category (sidebar "+" per category)
  useEffect(() => {
    if (activeModal === 'createChannel') {
      setChannelCategoryId(createChannelCategoryId ?? '');
    }
  }, [activeModal, createChannelCategoryId]);

  // When channel settings opens, load the target channel's current values
  useEffect(() => {
    if (activeModal !== 'channelSettings' || !channelSettingsId) return;
    const ch = servers.flatMap((s) => s.channels).find((c) => c.id === channelSettingsId);
    if (ch) {
      setSettingsName(ch.name);
      setSettingsTopic(ch.topic);
      setSettingsCategoryId(ch.categoryId ?? '');
      setSettingsSlowmode(ch.slowmodeSeconds ?? 0);
      setSettingsIsStage(ch.isStage ?? false);
      setSettingsIsLocked(ch.isLocked ?? false);
      setConfirmDeleteChannel(confirmChannelDeleteOnOpen);
    }
  }, [activeModal, channelSettingsId, confirmChannelDeleteOnOpen, servers]);

  // When server settings opens, snapshot role drafts from server detail
  useEffect(() => {
    if (activeModal !== 'serverSettings') return;
    const detail = servers.find((s) => s.server.id === activeServerId);
    if (detail?.roles) {
      const drafts: Record<string, { name: string; color: string; permissions: number }> = {};
      for (const r of detail.roles) {
        drafts[r.id] = { name: r.name, color: r.color, permissions: r.permissions };
      }
      setRoleDrafts(drafts);
      setConfirmDeleteRoleId(null);
    }
    if (detail) {
      setServerNameInput(detail.server.name);
      setServerIconColor(detail.server.iconColor);
      setConfirmDeleteServer(false);
    }
    // Runs on open only; refreshes while editing would clobber drafts
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeModal, activeServerId]);

  if (
    activeModal !== 'createServer' &&
    activeModal !== 'joinServer' &&
    activeModal !== 'createChannel' &&
    activeModal !== 'createCategory' &&
    activeModal !== 'channelSettings' &&
    activeModal !== 'serverSettings' &&
    activeModal !== 'invite'
  ) {
    return null;
  }

  const settingsChannel = channelSettingsId
    ? (servers.flatMap((s) => s.channels).find((c) => c.id === channelSettingsId) ?? null)
    : null;
  const activeServerDetail = servers.find((s) => s.server.id === activeServerId) ?? null;
  const activeCategories = activeServerDetail?.categories ?? [];
  const settingsServerDetail = settingsChannel?.serverId
    ? (servers.find((s) => s.server.id === settingsChannel.serverId) ?? null)
    : null;
  const channelRoles = settingsServerDetail?.roles ?? [];
  const channelOverrides = (settingsServerDetail?.channelOverrides ?? []).filter(
    (o) => o.channelId === settingsChannel?.id
  );

  const currentServer = servers.find((s) => s.server.id === activeServerId)?.server ?? null;

  async function handleCreateServer(e: React.FormEvent) {
    e.preventDefault();
    if (!nameInput.trim()) return;
    setSubmitting(true);
    try {
      const { detail } = await api.createServer(nameInput.trim());
      await refreshWorkspace();
      selectServer(detail.server.id);
      setActiveModal(null);
      showToast(`Created ${detail.server.name}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleJoinServer(e: React.FormEvent) {
    e.preventDefault();
    if (!inviteInput.trim()) return;
    setSubmitting(true);
    try {
      const { detail } = await api.joinServer(inviteInput.trim());
      await refreshWorkspace();
      selectServer(detail.server.id);
      setActiveModal(null);
      showToast(`Joined ${detail.server.name}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleCreateChannel(e: React.FormEvent) {
    e.preventDefault();
    if (!activeServerId || !nameInput.trim()) return;
    setSubmitting(true);
    try {
      const { channel } = await api.createChannel(activeServerId, {
        name: nameInput.trim(),
        topic: topicInput.trim(),
        type: channelType,
        categoryId: channelCategoryId || null,
        slowmodeSeconds: channelType === 'text' ? createSlowmode : 0,
        isStage: channelType === 'voice' ? createIsStage : false,
        isLocked: createIsLocked
      });
      await refreshWorkspace();
      if (channel.type === 'text') {
        await selectChannel(channel.id);
      }
      setActiveModal(null);
      showToast(`Created ${channel.name}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleCreateCategory(e: React.FormEvent) {
    e.preventDefault();
    if (!activeServerId || !categoryInput.trim()) return;
    setSubmitting(true);
    try {
      const { category } = await api.createCategory(activeServerId, categoryInput.trim());
      await refreshWorkspace();
      setCategoryInput('');
      setActiveModal(null);
      showToast(`Created category ${category.name}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSaveChannelSettings(e: React.FormEvent) {
    e.preventDefault();
    if (!settingsChannel) return;
    setSubmitting(true);
    try {
      await api.updateChannel(settingsChannel.id, {
        name: settingsName.trim() || undefined,
        topic: settingsTopic,
        categoryId: settingsCategoryId || null,
        slowmodeSeconds: settingsSlowmode,
        isStage: settingsIsStage,
        isLocked: settingsIsLocked
      });
      await refreshWorkspace();
      setActiveModal(null);
      showToast('Channel updated');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleDeleteChannel() {
    if (!settingsChannel) return;
    setSubmitting(true);
    try {
      await api.deleteChannel(settingsChannel.id);
      await refreshWorkspace();
      setActiveModal(null);
      showToast('Channel deleted');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleCreateRole(e: React.FormEvent) {
    e.preventDefault();
    if (!activeServerId || !newRoleName.trim()) return;
    setSubmitting(true);
    try {
      await api.createRole(activeServerId, {
        name: newRoleName.trim(),
        color: newRoleColor,
        permissions: newRolePerms
      });
      await refreshWorkspace();
      setNewRoleName('');
      showToast('Role created');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSaveRole(roleId: string) {
    if (!activeServerId) return;
    const draft = roleDrafts[roleId];
    if (!draft) return;
    setSubmitting(true);
    try {
      await api.updateRole(activeServerId, roleId, draft);
      await refreshWorkspace();
      showToast('Role saved');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleDeleteRole(roleId: string) {
    if (!activeServerId) return;
    setSubmitting(true);
    try {
      await api.deleteRole(activeServerId, roleId);
      await refreshWorkspace();
      showToast('Role deleted');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleToggleMemberRole(userId: string, roleId: string) {
    if (!activeServerId || !activeServerDetail) return;
    const current = activeServerDetail.memberRoles?.[userId] ?? [];
    const next = current.includes(roleId)
      ? current.filter((r) => r !== roleId)
      : [...current, roleId];
    try {
      await api.setMemberRoles(activeServerId, userId, next);
      await refreshWorkspace();
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleSetChannelOverride(
    roleId: string,
    permission: number,
    value: 'inherit' | 'allow' | 'deny'
  ) {
    if (!settingsChannel) return;
    try {
      await api.setChannelPermission(settingsChannel.id, {
        roleId,
        permission,
        allowed: value === 'inherit' ? null : value === 'allow'
      });
      await refreshWorkspace();
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleRegenerateInvite() {
    if (!currentServer) return;
    try {
      await api.regenerateInvite(currentServer.id);
      await refreshWorkspace();
      showToast('Invite code refreshed');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  function copyValue(val: string) {
    void navigator.clipboard.writeText(val);
    setCopied(val);
    window.setTimeout(() => setCopied(null), 1600);
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs nx-backdrop">
      <div
        className={`w-full rounded-2xl border border-white/10 bg-[var(--nx-bg-sidebar)] p-6 shadow-2xl ${
          activeModal === 'serverSettings' ? 'max-w-3xl max-h-[88vh] overflow-y-auto' : 'max-w-md'
        }`}
      >
        <div className="mb-4 flex items-center justify-between">
          <h3 className="text-lg font-bold text-white">
            {activeModal === 'createServer' && 'Create a Server'}
            {activeModal === 'joinServer' && 'Join a Server'}
            {activeModal === 'createChannel' && 'Create Channel'}
            {activeModal === 'createCategory' && 'Create Category'}
            {activeModal === 'channelSettings' && (confirmChannelDeleteOnOpen ? 'Delete Channel' : 'Channel Settings')}
            {activeModal === 'serverSettings' && 'Server Settings'}
            {activeModal === 'invite' && `Invite Friends to ${currentServer?.name ?? 'Server'}`}
          </h3>
          <button
            type="button"
            onClick={() => setActiveModal(null)}
            className="rounded-lg p-1 text-[var(--nx-text-faint)] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        {activeModal === 'createServer' && (
          <form onSubmit={(e) => void handleCreateServer(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Server Name
              </label>
              <input
                type="text"
                required
                value={nameInput}
                onChange={(e) => setNameInput(e.target.value)}
                placeholder="e.g. Squad 60FPS"
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[var(--nx-accent)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
            >
              Create Server
            </button>
          </form>
        )}

        {activeModal === 'joinServer' && (
          <form onSubmit={(e) => void handleJoinServer(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Invite Code
              </label>
              <input
                type="text"
                required
                value={inviteInput}
                onChange={(e) => setInviteInput(e.target.value)}
                placeholder="e.g. A1B2C3D4"
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm uppercase text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[var(--nx-green)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-green-hover)] cursor-pointer"
            >
              Join Server
            </button>
          </form>
        )}

        {activeModal === 'createChannel' && (
          <form onSubmit={(e) => void handleCreateChannel(e)} className="space-y-4">
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => setChannelType('text')}
                className={`flex items-center gap-2 rounded-lg border px-3 py-2.5 text-sm font-medium cursor-pointer ${
                  channelType === 'text'
                    ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                    : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
                }`}
              >
                <Hash className="h-4 w-4" /> Text Channel
              </button>
              <button
                type="button"
                onClick={() => setChannelType('voice')}
                className={`flex items-center gap-2 rounded-lg border px-3 py-2.5 text-sm font-medium cursor-pointer ${
                  channelType === 'voice'
                    ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                    : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
                }`}
              >
                <Volume2 className="h-4 w-4" /> Voice &amp; Stream
              </button>
            </div>
            {channelType === 'voice' && (
              <button
                type="button"
                onClick={() => setCreateIsStage((v) => !v)}
                className={`flex w-full items-center justify-between rounded-lg border px-3 py-2.5 text-sm cursor-pointer ${
                  createIsStage
                    ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                    : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
                }`}
              >
                <span className="text-left">
                  <span className="block font-medium">Stage Channel</span>
                  <span className="block text-xs opacity-80">
                    Host promotes speakers; everyone else listens muted
                  </span>
                </span>
                <span
                  className={`relative h-5 w-9 shrink-0 rounded-full transition ${createIsStage ? 'bg-[var(--nx-accent)]' : 'bg-white/15'}`}
                >
                  <span
                    className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${createIsStage ? 'left-[18px]' : 'left-0.5'}`}
                  />
                </span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setCreateIsLocked((v) => !v)}
              className={`flex w-full items-center justify-between rounded-lg border px-3 py-2.5 text-sm cursor-pointer ${
                createIsLocked
                  ? 'border-[var(--nx-amber)] bg-[var(--nx-amber)]/15 text-white'
                  : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
              }`}
            >
              <span className="text-left">
                <span className="block font-medium">Lock Channel</span>
                <span className="block text-xs opacity-80">
                  Only managers can {channelType === 'voice' ? 'join' : 'send messages'} — everyone
                  can still see it
                </span>
              </span>
              <span
                className={`relative h-5 w-9 shrink-0 rounded-full transition ${createIsLocked ? 'bg-[var(--nx-amber)]' : 'bg-white/15'}`}
              >
                <span
                  className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${createIsLocked ? 'left-[18px]' : 'left-0.5'}`}
                />
              </span>
            </button>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Channel Name
              </label>
              <input
                type="text"
                required
                value={nameInput}
                onChange={(e) => setNameInput(e.target.value)}
                placeholder={channelType === 'text' ? 'clips' : 'Ranked 60FPS'}
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Topic (optional)
              </label>
              <input
                type="text"
                value={topicInput}
                onChange={(e) => setTopicInput(e.target.value)}
                placeholder="What's this channel for?"
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            {channelType === 'text' && (
              <div>
                <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                  Slowmode
                </label>
                <select
                  value={createSlowmode}
                  onChange={(e) => setCreateSlowmode(Number(e.target.value))}
                  className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                >
                  {SLOWMODE_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </div>
            )}
            {activeCategories.length > 0 && (
              <div>
                <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                  Category
                </label>
                <select
                  value={channelCategoryId}
                  onChange={(e) => setChannelCategoryId(e.target.value)}
                  className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                >
                  <option value="">No category</option>
                  {activeCategories.map((cat) => (
                    <option key={cat.id} value={cat.id}>
                      {cat.name}
                    </option>
                  ))}
                </select>
              </div>
            )}
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[var(--nx-accent)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
            >
              Create Channel
            </button>
          </form>
        )}

        {activeModal === 'createCategory' && (
          <form onSubmit={(e) => void handleCreateCategory(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Category Name
              </label>
              <input
                type="text"
                required
                value={categoryInput}
                onChange={(e) => setCategoryInput(e.target.value)}
                placeholder="e.g. Game Night"
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
              <p className="mt-1.5 text-xs text-[var(--nx-text-faint)]">
                Channels you move into this category will be grouped under it in the sidebar.
                Deleting a category keeps its channels (they become uncategorized).
              </p>
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[var(--nx-accent)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
            >
              Create Category
            </button>
          </form>
        )}

        {activeModal === 'channelSettings' && settingsChannel && confirmChannelDeleteOnOpen && (
          <div className="space-y-4">
            <p className="text-sm text-[var(--nx-text-body)]">Delete <strong>{settingsChannel.name}</strong>? This permanently removes the channel and its messages.</p>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => setActiveModal(null)}
                className="rounded-lg px-3 py-2 text-sm hover:bg-white/10">Cancel</button>
              <button type="button" disabled={submitting} onClick={() => void handleDeleteChannel()}
                className="rounded-lg bg-[var(--nx-red)] px-3 py-2 text-sm font-semibold text-white disabled:opacity-50">Delete channel</button>
            </div>
          </div>
        )}

        {activeModal === 'channelSettings' && settingsChannel && !confirmChannelDeleteOnOpen && (
          <form onSubmit={(e) => void handleSaveChannelSettings(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Channel Name
              </label>
              <input
                type="text"
                required
                value={settingsName}
                onChange={(e) => setSettingsName(e.target.value)}
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Topic
              </label>
              <input
                type="text"
                value={settingsTopic}
                onChange={(e) => setSettingsTopic(e.target.value)}
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                Category
              </label>
              <select
                value={settingsCategoryId}
                onChange={(e) => setSettingsCategoryId(e.target.value)}
                className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
              >
                <option value="">No category</option>
                {activeCategories.map((cat) => (
                  <option key={cat.id} value={cat.id}>
                    {cat.name}
                  </option>
                ))}
              </select>
            </div>
            {settingsChannel.type === 'text' && (
              <div>
                <label className="mb-1 block text-xs font-bold uppercase text-[var(--nx-text-muted)]">
                  Slowmode
                </label>
                <select
                  value={settingsSlowmode}
                  onChange={(e) => setSettingsSlowmode(Number(e.target.value))}
                  className="w-full rounded-lg bg-[var(--nx-bg-rail)] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                >
                  {SLOWMODE_OPTIONS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
                <p className="mt-1.5 text-xs text-[var(--nx-text-faint)]">
                  Members must wait this long between messages. The server owner is exempt.
                </p>
              </div>
            )}
            {settingsChannel.type === 'voice' && (
              <button
                type="button"
                onClick={() => setSettingsIsStage((v) => !v)}
                className={`flex w-full items-center justify-between rounded-lg border px-3 py-2.5 text-sm cursor-pointer ${
                  settingsIsStage
                    ? 'border-[var(--nx-accent)] bg-[var(--nx-accent)]/20 text-white'
                    : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
                }`}
              >
                <span className="text-left">
                  <span className="block font-medium">Stage Channel</span>
                  <span className="block text-xs opacity-80">
                    Host promotes speakers; everyone else listens muted
                  </span>
                </span>
                <span
                  className={`relative h-5 w-9 shrink-0 rounded-full transition ${settingsIsStage ? 'bg-[var(--nx-accent)]' : 'bg-white/15'}`}
                >
                  <span
                    className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${settingsIsStage ? 'left-[18px]' : 'left-0.5'}`}
                  />
                </span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setSettingsIsLocked((v) => !v)}
              className={`flex w-full items-center justify-between rounded-lg border px-3 py-2.5 text-sm cursor-pointer ${
                settingsIsLocked
                  ? 'border-[var(--nx-amber)] bg-[var(--nx-amber)]/15 text-white'
                  : 'border-white/10 bg-[var(--nx-bg-rail)] text-[var(--nx-text-muted)]'
              }`}
            >
              <span className="text-left">
                <span className="block font-medium">Lock Channel</span>
                <span className="block text-xs opacity-80">
                  Only managers can {settingsChannel.type === 'voice' ? 'join' : 'send messages'} —
                  everyone can still see it
                </span>
              </span>
              <span
                className={`relative h-5 w-9 shrink-0 rounded-full transition ${settingsIsLocked ? 'bg-[var(--nx-amber)]' : 'bg-white/15'}`}
              >
                <span
                  className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${settingsIsLocked ? 'left-[18px]' : 'left-0.5'}`}
                />
              </span>
            </button>
            <div className="space-y-2 border-t border-white/10 pt-4">
              <div className="text-xs font-bold uppercase text-[var(--nx-text-muted)]">Channel Permissions</div>
              <p className="text-xs text-[var(--nx-text-faint)]">
                Per-role overrides for this channel. An explicit allow beats a deny. Changes apply immediately.
              </p>
              {(settingsChannel.type === 'text'
                ? PERMISSION_OPTIONS.filter(
                    (o) => o.bit === PERMISSIONS.VIEW_CHANNELS || o.bit === PERMISSIONS.SEND_MESSAGES
                  )
                : PERMISSION_OPTIONS.filter(
                    (o) =>
                      o.bit === PERMISSIONS.VIEW_CHANNELS ||
                      o.bit === PERMISSIONS.CONNECT_VOICE ||
                      o.bit === PERMISSIONS.STREAM
                  )
              ).map((perm) => (
                <div key={perm.bit}>
                  <div className="mb-1 text-xs font-semibold text-white">{perm.label}</div>
                  <div className="space-y-1">
                    {channelRoles.map((role) => {
                      const ov = channelOverrides.find(
                        (o) => o.roleId === role.id && o.permission === perm.bit
                      );
                      const current = ov ? (ov.allowed ? 'allow' : 'deny') : 'inherit';
                      return (
                        <div key={role.id} className="flex items-center justify-between gap-2">
                          <span className="flex min-w-0 items-center gap-1.5 text-xs text-[var(--nx-text-body)]">
                            <span
                              className="h-2.5 w-2.5 shrink-0 rounded-full"
                              style={{ backgroundColor: role.color }}
                            />
                            <span className="truncate">
                              {role.name}
                              {role.isDefault ? ' (everyone)' : ''}
                            </span>
                          </span>
                          <span className="flex shrink-0 rounded-lg bg-[var(--nx-bg-rail)] p-0.5 text-[11px] font-medium">
                            {(['inherit', 'allow', 'deny'] as const).map((v) => (
                              <button
                                key={v}
                                type="button"
                                onClick={() => void handleSetChannelOverride(role.id, perm.bit, v)}
                                className={`rounded-md px-2 py-1 capitalize cursor-pointer ${
                                  current === v
                                    ? v === 'allow'
                                      ? 'bg-[var(--nx-green)] text-white'
                                      : v === 'deny'
                                        ? 'bg-[var(--nx-red)] text-white'
                                        : 'bg-[var(--nx-accent)] text-white'
                                    : 'text-[var(--nx-text-faint)] hover:text-white'
                                }`}
                              >
                                {v}
                              </button>
                            ))}
                          </span>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))}
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[var(--nx-accent)] py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
            >
              Save Changes
            </button>
            <button
              type="button"
              disabled={submitting}
              onClick={() => {
                if (confirmDeleteChannel) {
                  void handleDeleteChannel();
                } else {
                  setConfirmDeleteChannel(true);
                }
              }}
              className="w-full rounded-lg bg-[var(--nx-red)]/15 py-2.5 text-sm font-semibold text-[var(--nx-red)] hover:bg-[var(--nx-red)] hover:text-white cursor-pointer"
            >
              {confirmDeleteChannel ? 'Click Again to Delete Channel' : 'Delete Channel'}
            </button>
          </form>
        )}

        {activeModal === 'serverSettings' && activeServerDetail && (
          <div className="flex flex-col gap-4 sm:flex-row">
            <nav aria-label="Server settings sections" className="flex shrink-0 flex-wrap gap-1 sm:w-36 sm:flex-col sm:border-r sm:border-white/10 sm:pr-3">
              {([
                ['overview', 'Overview'],
                ['channels', 'Channels'],
                ['members', 'Members & roles'],
                ['invites', 'Invites'],
                ['danger', 'Danger zone']
              ] as const).map(([tab, label]) => (tab !== 'danger' || activeServerDetail.server.ownerId === user?.id) && (
                <button key={tab} type="button" aria-current={serverSettingsTab === tab ? 'page' : undefined}
                  className={'rounded-lg px-3 py-2 text-left text-sm hover:bg-[var(--nx-bg-hover)] ' + (serverSettingsTab === tab ? 'bg-[var(--nx-bg-active)] text-white' : 'text-[var(--nx-text-muted)]')}
                  onClick={() => { setConfirmDeleteServer(false); setServerSettingsTab(tab); }}>{label}</button>
              ))}
            </nav>
            <section aria-label="Server settings" className="min-w-0 flex-1 space-y-4">
            {serverSettingsTab === 'channels' && user && (() => {
              const permissions = { roles: activeServerDetail.roles ?? [], memberRoles: activeServerDetail.memberRoles ?? {},
                channelOverrides: activeServerDetail.channelOverrides ?? [], isOwner: activeServerDetail.server.ownerId === user.id };
              const canManage = hasPermission(permissions, user.id, PERMISSIONS.MANAGE_CHANNELS);
              return <div className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="font-semibold text-white">Channels</h3>
                  {canManage && <button type="button" className="rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-sm text-white"
                      onClick={() => openCreateChannel()}>Create channel</button>}
                </div>
                {activeServerDetail.channels.filter((channel) => hasPermission(permissions, user.id, PERMISSIONS.VIEW_CHANNELS, channel.id)).map((channel) =>
                  <div key={channel.id} className="nx-pane flex items-center gap-2 rounded-lg border px-3 py-2 text-sm">
                    {channel.type === 'voice' ? <Volume2 size={16} /> : <Hash size={16} />}
                    <span className="min-w-0 flex-1 truncate">{channel.name}</span>
                    {channel.isLocked && <span className="text-xs text-[var(--nx-text-muted)]">Locked</span>}
                    {canManage && <button type="button" className="rounded px-2 py-1 hover:bg-[var(--nx-bg-hover)]"
                        onClick={() => openChannelSettings(channel.id)}>Edit</button>}
                  </div>)}
              </div>;
            })()}
            {serverSettingsTab === 'invites' && currentServer && (
              <div className="nx-pane space-y-3 rounded-xl border p-4">
                <h3 className="font-semibold text-white">Invites</h3>
                {currentServer.inviteCode && <div className="flex flex-wrap items-center justify-between gap-2">
                  <code>{currentServer.inviteCode}</code>
                  <button type="button" className="rounded-lg bg-[var(--nx-bg-hover)] px-3 py-2 text-sm"
                    onClick={() => void copyValue(currentServer.inviteCode)}>
                    {copied === currentServer.inviteCode ? 'Copied' : 'Copy code'}
                  </button>
                </div>}
                <button type="button" className="rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-sm text-white"
                  onClick={() => setActiveModal('invite')}>Open invite panel</button>
              </div>
            )}
            {serverSettingsTab === 'overview' && (
            <form
              onSubmit={async (e) => {
                e.preventDefault();
                try {
                  await api.updateServer(activeServerDetail.server.id, {
                    name: serverNameInput.trim() || undefined,
                    iconColor: serverIconColor
                  });
                  await refreshWorkspace();
                  showToast('Server updated');
                } catch (err) {
                  showToast((err as Error).message, 'error');
                }
              }}
              className="space-y-3 rounded-xl bg-[var(--nx-bg-rail)] p-3.5"
            >
              <div className="text-xs font-bold uppercase text-[var(--nx-text-muted)]">Server</div>
              <div className="flex gap-2">
                <input
                  type="text"
                  required
                  value={serverNameInput}
                  onChange={(e) => setServerNameInput(e.target.value)}
                  placeholder="Server name"
                  className="min-w-0 flex-1 rounded-lg bg-[var(--nx-bg-deep)] px-3 py-2 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                />
                <input
                  type="color"
                  value={serverIconColor}
                  onChange={(e) => setServerIconColor(e.target.value)}
                  title="Icon color"
                  className="h-10 w-12 shrink-0 cursor-pointer rounded-lg bg-transparent"
                />
              </div>
              <button
                type="submit"
                disabled={submitting}
                className="rounded-lg bg-[var(--nx-accent)] px-3.5 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
              >
                Save Server
              </button>
            </form>
            )}

            {serverSettingsTab === 'danger' && activeServerDetail.server.ownerId === user?.id && (
              <div className="space-y-2 rounded-xl border border-[var(--nx-red)]/40 bg-[var(--nx-bg-rail)] p-3.5">
                <div className="text-xs font-bold uppercase text-[var(--nx-red)]">Danger Zone</div>
                <p className="text-xs text-[var(--nx-text-faint)]">
                  Deleting this server permanently removes every channel, message, and member
                  role. This cannot be undone.
                </p>
                {confirmDeleteServer ? (
                  <div className="flex gap-2">
                    <button
                      type="button"
                      onClick={async () => {
                        try {
                          await api.deleteServer(activeServerDetail.server.id);
                          setActiveModal(null);
                          await refreshWorkspace();
                          showToast('Server deleted');
                        } catch (err) {
                          showToast((err as Error).message, 'error');
                        }
                      }}
                      className="rounded-lg bg-[var(--nx-red)] px-3.5 py-2 text-sm font-semibold text-white hover:opacity-90 cursor-pointer"
                    >
                      Confirm delete permanently
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmDeleteServer(false)}
                      className="rounded-lg bg-white/10 px-3.5 py-2 text-sm font-medium text-white hover:bg-white/15 cursor-pointer"
                    >
                      Cancel
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    onClick={() => setConfirmDeleteServer(true)}
                    className="rounded-lg bg-[var(--nx-red)]/15 px-3.5 py-2 text-sm font-semibold text-[var(--nx-red-bright)] hover:bg-[var(--nx-red)]/25 cursor-pointer"
                  >
                    Delete Server
                  </button>
                )}
              </div>
            )}

            {serverSettingsTab === 'members' && <div className="space-y-4">
            <p className="text-xs text-[var(--nx-text-faint)]">
              Roles decide what members can do. The server owner always has every permission. The
              default Everyone role applies to all members — edit it to lock the whole server down,
              or grant exceptions with custom roles.
            </p>

            <form onSubmit={(e) => void handleCreateRole(e)} className="space-y-3 rounded-xl bg-[var(--nx-bg-rail)] p-3.5">
              <div className="text-xs font-bold uppercase text-[var(--nx-text-muted)]">Create Role</div>
              <div className="flex gap-2">
                <input
                  type="text"
                  required
                  value={newRoleName}
                  onChange={(e) => setNewRoleName(e.target.value)}
                  placeholder="Role name (e.g. Moderator)"
                  className="min-w-0 flex-1 rounded-lg bg-[var(--nx-bg-deep)] px-3 py-2 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                />
                <input
                  type="color"
                  value={newRoleColor}
                  onChange={(e) => setNewRoleColor(e.target.value)}
                  title="Role color"
                  className="h-10 w-12 shrink-0 cursor-pointer rounded-lg bg-transparent"
                />
              </div>
              <div className="grid grid-cols-2 gap-1.5">
                {PERMISSION_OPTIONS.map((o) => (
                  <label key={o.bit} className="flex cursor-pointer items-center gap-2 text-xs text-[var(--nx-text-body)]">
                    <input
                      type="checkbox"
                      checked={(newRolePerms & o.bit) !== 0}
                      onChange={(e) =>
                        setNewRolePerms((p) => (e.target.checked ? p | o.bit : p & ~o.bit))
                      }
                      className="accent-[var(--nx-accent)]"
                    />
                    {o.label}
                  </label>
                ))}
              </div>
              <button
                type="submit"
                disabled={submitting}
                className="rounded-lg bg-[var(--nx-accent)] px-3.5 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
              >
                Create Role
              </button>
            </form>

            {(activeServerDetail.roles ?? []).map((role) => {
              const draft = roleDrafts[role.id] ?? {
                name: role.name,
                color: role.color,
                permissions: role.permissions
              };
              const setDraft = (patch: Partial<typeof draft>) =>
                setRoleDrafts((prev) => ({ ...prev, [role.id]: { ...draft, ...patch } }));
              return (
                <div key={role.id} className="space-y-2.5 rounded-xl bg-[var(--nx-bg-rail)] p-3.5">
                  <div className="flex items-center gap-2">
                    <input
                      type="color"
                      value={draft.color}
                      onChange={(e) => setDraft({ color: e.target.value })}
                      title="Role color"
                      className="h-8 w-10 shrink-0 cursor-pointer bg-transparent"
                    />
                    <input
                      type="text"
                      value={draft.name}
                      onChange={(e) => setDraft({ name: e.target.value })}
                      className="min-w-0 flex-1 rounded-lg bg-[var(--nx-bg-deep)] px-3 py-2 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[var(--nx-accent)]"
                    />
                    {role.isDefault && (
                      <span className="shrink-0 rounded bg-white/10 px-1.5 py-0.5 text-[10px] font-bold uppercase text-[var(--nx-text-muted)]">
                        Everyone
                      </span>
                    )}
                  </div>
                  <div className="grid grid-cols-2 gap-1.5">
                    {PERMISSION_OPTIONS.map((o) => (
                      <label
                        key={o.bit}
                        className="flex cursor-pointer items-center gap-2 text-xs text-[var(--nx-text-body)]"
                        title={o.hint}
                      >
                        <input
                          type="checkbox"
                          checked={(draft.permissions & o.bit) !== 0}
                          onChange={(e) =>
                            setDraft({
                              permissions: e.target.checked
                                ? draft.permissions | o.bit
                                : draft.permissions & ~o.bit
                            })
                          }
                          className="accent-[var(--nx-accent)]"
                        />
                        {o.label}
                      </label>
                    ))}
                  </div>
                  <div className="flex gap-2">
                    <button
                      type="button"
                      disabled={submitting}
                      onClick={() => void handleSaveRole(role.id)}
                      className="rounded-lg bg-[var(--nx-accent)] px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
                    >
                      Save Role
                    </button>
                    {!role.isDefault &&
                      (confirmDeleteRoleId === role.id ? (
                        <button
                          type="button"
                          disabled={submitting}
                          onClick={() => void handleDeleteRole(role.id)}
                          className="rounded-lg bg-[var(--nx-red)] px-3.5 py-1.5 text-xs font-semibold text-white cursor-pointer"
                        >
                          Click Again to Delete
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={submitting}
                          onClick={() => setConfirmDeleteRoleId(role.id)}
                          className="rounded-lg bg-white/5 px-3.5 py-1.5 text-xs font-semibold text-[var(--nx-red)] hover:bg-[var(--nx-red)]/15 cursor-pointer"
                        >
                          Delete Role
                        </button>
                      ))}
                  </div>
                </div>
              );
            })}

            <div className="space-y-2">
              <div className="text-xs font-bold uppercase text-[var(--nx-text-muted)]">Members</div>
              {activeServerDetail.members.map((m) => {
                const isOwner = m.id === activeServerDetail.server.ownerId;
                const assigned = activeServerDetail.memberRoles?.[m.id] ?? [];
                return (
                  <div
                    key={m.id}
                    className="flex flex-wrap items-center gap-1.5 rounded-lg bg-[var(--nx-bg-rail)] px-3 py-2"
                  >
                    <span
                      className="h-2.5 w-2.5 shrink-0 rounded-full"
                      style={{ backgroundColor: m.avatarColor }}
                    />
                    <span className="text-sm font-medium text-white">{m.displayName}</span>
                    {isOwner ? (
                      <span className="text-xs text-[var(--nx-amber)]">Host — all permissions</span>
                    ) : (
                      <span className="flex flex-wrap gap-1">
                        {(activeServerDetail.roles ?? [])
                          .filter((r) => !r.isDefault)
                          .map((r) => (
                            <button
                              key={r.id}
                              type="button"
                              onClick={() => void handleToggleMemberRole(m.id, r.id)}
                              title={assigned.includes(r.id) ? `Remove ${r.name}` : `Add ${r.name}`}
                              className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium cursor-pointer ${
                                assigned.includes(r.id)
                                  ? 'bg-[var(--nx-accent)] text-white'
                                  : 'bg-white/5 text-[var(--nx-text-muted)] hover:text-white'
                              }`}
                            >
                              <span
                                className="h-2 w-2 rounded-full"
                                style={{ backgroundColor: r.color }}
                              />
                              {r.name}
                            </button>
                          ))}
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
            </div>}
            </section>
          </div>
        )}

        {activeModal === 'invite' && currentServer && (
          <div className="space-y-4">
            <div className="rounded-xl bg-[var(--nx-bg-rail)] p-3.5">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold uppercase text-[var(--nx-text-faint)]">Server Invite Code</span>
                {currentServer.ownerId === user?.id && (
                  <button
                    type="button"
                    onClick={() => void handleRegenerateInvite()}
                    className="inline-flex items-center gap-1 text-xs text-[var(--nx-link)] hover:underline cursor-pointer"
                  >
                    <RefreshCw className="h-3 w-3" /> New Code
                  </button>
                )}
              </div>
              <div className="mt-2 flex items-center justify-between gap-2">
                <code className="text-base font-bold tracking-widest text-white">
                  {currentServer.inviteCode}
                </code>
                <button
                  type="button"
                  onClick={() => copyValue(currentServer.inviteCode)}
                  className="inline-flex items-center gap-1 rounded-lg bg-[var(--nx-accent)] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                >
                  {copied === currentServer.inviteCode ? (
                    <>
                      <Check className="h-3.5 w-3.5" /> Copied
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5" /> Copy Code
                    </>
                  )}
                </button>
              </div>
            </div>

            {serverNetworkInfo && (
              <div className="space-y-2">
                <div className="text-xs font-bold uppercase text-[var(--nx-text-faint)]">
                  One-Click Friend Invite Links
                </div>
                {serverNetworkInfo.urls
                  .filter((u) => u.kind !== 'local')
                  .map((u) => {
                    const link = `${u.url}/?invite=${currentServer.inviteCode}`;
                    return (
                      <div
                        key={u.url}
                        className={`flex items-center justify-between rounded-lg px-3 py-2 text-xs ${
                          u.kind === 'tunnel'
                            ? 'border border-[var(--nx-green)]/40 bg-[var(--nx-green)]/10'
                            : 'bg-[var(--nx-bg-rail)]'
                        }`}
                      >
                        <div className="min-w-0 pr-2">
                          <div className="font-semibold text-white">{u.label}</div>
                          <div className="truncate font-mono text-[var(--nx-link)]">{link}</div>
                        </div>
                        <button
                          type="button"
                          onClick={() => copyValue(link)}
                          className="shrink-0 rounded bg-[var(--nx-accent)] px-2.5 py-1 font-medium text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                        >
                          {copied === link ? 'Copied' : 'Copy'}
                        </button>
                      </div>
                    );
                  })}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
