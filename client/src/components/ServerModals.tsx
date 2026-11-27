import { useEffect, useState } from 'react';
import { Check, Copy, Hash, RefreshCw, ShieldCheck, Volume2, X } from 'lucide-react';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

export function ServerModals() {
  const {
    user,
    activeModal,
    servers,
    activeServerId,
    serverNetworkInfo,
    hostSecurity,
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
  const [inviteInput, setInviteInput] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [copied, setCopied] = useState<string | null>(null);

  if (
    activeModal !== 'createServer' &&
    activeModal !== 'joinServer' &&
    activeModal !== 'createChannel' &&
    activeModal !== 'invite'
  ) {
    return null;
  }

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
        type: channelType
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
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs">
      <div className="w-full max-w-md rounded-2xl border border-white/10 bg-[#2b2d31] p-6 shadow-2xl">
        <div className="mb-4 flex items-center justify-between">
          <h3 className="text-lg font-bold text-white">
            {activeModal === 'createServer' && 'Create a Server'}
            {activeModal === 'joinServer' && 'Join a Server'}
            {activeModal === 'createChannel' && 'Create Channel'}
            {activeModal === 'invite' && `Invite Friends to ${currentServer?.name ?? 'Server'}`}
          </h3>
          <button
            type="button"
            onClick={() => setActiveModal(null)}
            className="rounded-lg p-1 text-[#949ba4] hover:bg-white/10 hover:text-white cursor-pointer"
          >
            <X className="h-5 w-5" />
          </button>
        </div>

        {activeModal === 'createServer' && (
          <form onSubmit={(e) => void handleCreateServer(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[#b5bac1]">
                Server Name
              </label>
              <input
                type="text"
                required
                value={nameInput}
                onChange={(e) => setNameInput(e.target.value)}
                placeholder="e.g. Squad 60FPS"
                className="w-full rounded-lg bg-[#1e1f22] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[#5865f2]"
              />
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[#5865f2] py-2.5 text-sm font-semibold text-white hover:bg-[#4752c4] cursor-pointer"
            >
              Create Server
            </button>
          </form>
        )}

        {activeModal === 'joinServer' && (
          <form onSubmit={(e) => void handleJoinServer(e)} className="space-y-4">
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[#b5bac1]">
                Invite Code
              </label>
              <input
                type="text"
                required
                value={inviteInput}
                onChange={(e) => setInviteInput(e.target.value)}
                placeholder="e.g. A1B2C3D4"
                className="w-full rounded-lg bg-[#1e1f22] px-3.5 py-2.5 text-sm uppercase text-white outline-none ring-1 ring-white/10 focus:ring-[#5865f2]"
              />
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[#23a55a] py-2.5 text-sm font-semibold text-white hover:bg-[#1e8e4c] cursor-pointer"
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
                    ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                    : 'border-white/10 bg-[#1e1f22] text-[#b5bac1]'
                }`}
              >
                <Hash className="h-4 w-4" /> Text Channel
              </button>
              <button
                type="button"
                onClick={() => setChannelType('voice')}
                className={`flex items-center gap-2 rounded-lg border px-3 py-2.5 text-sm font-medium cursor-pointer ${
                  channelType === 'voice'
                    ? 'border-[#5865f2] bg-[#5865f2]/20 text-white'
                    : 'border-white/10 bg-[#1e1f22] text-[#b5bac1]'
                }`}
              >
                <Volume2 className="h-4 w-4" /> Voice &amp; Stream
              </button>
            </div>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[#b5bac1]">
                Channel Name
              </label>
              <input
                type="text"
                required
                value={nameInput}
                onChange={(e) => setNameInput(e.target.value)}
                placeholder={channelType === 'text' ? 'clips' : 'Ranked 60FPS'}
                className="w-full rounded-lg bg-[#1e1f22] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[#5865f2]"
              />
            </div>
            <div>
              <label className="mb-1 block text-xs font-bold uppercase text-[#b5bac1]">
                Topic (optional)
              </label>
              <input
                type="text"
                value={topicInput}
                onChange={(e) => setTopicInput(e.target.value)}
                placeholder="What's this channel for?"
                className="w-full rounded-lg bg-[#1e1f22] px-3.5 py-2.5 text-sm text-white outline-none ring-1 ring-white/10 focus:ring-[#5865f2]"
              />
            </div>
            <button
              type="submit"
              disabled={submitting}
              className="w-full rounded-lg bg-[#5865f2] py-2.5 text-sm font-semibold text-white hover:bg-[#4752c4] cursor-pointer"
            >
              Create Channel
            </button>
          </form>
        )}

        {activeModal === 'invite' && currentServer && (
          <div className="space-y-4">
            <div className="rounded-xl bg-[#1e1f22] p-3.5">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold uppercase text-[#949ba4]">Server Invite Code</span>
                {currentServer.ownerId === user?.id && (
                  <button
                    type="button"
                    onClick={() => void handleRegenerateInvite()}
                    className="inline-flex items-center gap-1 text-xs text-[#00a8fc] hover:underline cursor-pointer"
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
                  className="inline-flex items-center gap-1 rounded-lg bg-[#5865f2] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#4752c4] cursor-pointer"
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

            {hostSecurity?.isHost && (
              <div className="rounded-xl border border-white/10 bg-[#1e1f22] p-3.5">
                <div className="flex items-center justify-between">
                  <span className="inline-flex items-center gap-1.5 text-xs font-bold uppercase text-[#23a55a]">
                    <ShieldCheck className="h-3.5 w-3.5" />
                    Signup Passcode {hostSecurity.requirePasscode ? '(Required)' : '(Disabled)'}
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      void api
                        .updateHostSecurity({ regeneratePasscode: true })
                        .then(() => useAppStore.getState().refreshHostSecurity())
                    }
                    className="inline-flex items-center gap-1 text-xs text-[#00a8fc] hover:underline cursor-pointer"
                  >
                    <RefreshCw className="h-3 w-3" /> New Passcode
                  </button>
                </div>
                <div className="mt-2 flex items-center justify-between gap-2">
                  <code className="text-base font-bold tracking-widest text-white">
                    {hostSecurity.joinPasscode}
                  </code>
                  <button
                    type="button"
                    onClick={() => copyValue(hostSecurity.joinPasscode)}
                    className="inline-flex items-center gap-1 rounded-lg bg-[#383a40] px-3 py-1.5 text-xs font-semibold text-white hover:bg-[#464850] cursor-pointer"
                  >
                    {copied === hostSecurity.joinPasscode ? (
                      <>
                        <Check className="h-3.5 w-3.5 text-[#23a55a]" /> Copied
                      </>
                    ) : (
                      <>
                        <Copy className="h-3.5 w-3.5" /> Copy
                      </>
                    )}
                  </button>
                </div>
              </div>
            )}

            {serverNetworkInfo && (
              <div className="space-y-2">
                <div className="text-xs font-bold uppercase text-[#949ba4]">
                  One-Click Friend Invite Links
                </div>
                {serverNetworkInfo.urls
                  .filter((u) => u.kind !== 'local')
                  .map((u) => {
                    const passQuery =
                      hostSecurity?.isHost && hostSecurity.requirePasscode && hostSecurity.joinPasscode
                        ? `&pass=${encodeURIComponent(hostSecurity.joinPasscode)}`
                        : '';
                    const link = `${u.url}/?invite=${currentServer.inviteCode}${passQuery}`;
                    return (
                      <div
                        key={u.url}
                        className={`flex items-center justify-between rounded-lg px-3 py-2 text-xs ${
                          u.kind === 'tunnel'
                            ? 'border border-[#23a55a]/40 bg-[#23a55a]/10'
                            : 'bg-[#1e1f22]'
                        }`}
                      >
                        <div className="min-w-0 pr-2">
                          <div className="font-semibold text-white">{u.label}</div>
                          <div className="truncate font-mono text-[#00a8fc]">{link}</div>
                        </div>
                        <button
                          type="button"
                          onClick={() => copyValue(link)}
                          className="shrink-0 rounded bg-[#5865f2] px-2.5 py-1 font-medium text-white hover:bg-[#4752c4] cursor-pointer"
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
