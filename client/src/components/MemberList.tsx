import { MessageSquare, PhoneCall } from 'lucide-react';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

export function MemberList() {
  const {
    user,
    servers,
    activeServerId,
    refreshWorkspace,
    selectChannel,
    startDirectCall,
    showToast
  } = useAppStore();

  const currentServer = servers.find((s) => s.server.id === activeServerId);
  if (!currentServer) return null;

  const online = currentServer.members.filter((m) => m.presence !== 'offline');
  const offline = currentServer.members.filter((m) => m.presence === 'offline');

  async function openDmWith(peerId: string, startCall = false) {
    try {
      const { channel } = await api.openDm(peerId);
      await refreshWorkspace();
      useAppStore.setState({ viewMode: 'home' });
      await selectChannel(channel.id);
      if (startCall) {
        startDirectCall(peerId, channel.id);
      }
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  return (
    <aside className="hidden h-full w-60 shrink-0 flex-col border-l border-[#1f2023] bg-[#2b2d31] p-3 overflow-y-auto lg:flex select-none">
      <div className="mb-2 px-1 text-[11px] font-bold uppercase tracking-wider text-[#949ba4]">
        Online — {online.length}
      </div>
      <div className="space-y-1 mb-5">
        {online.map((m) => (
          <div
            key={m.id}
            className="group flex items-center justify-between rounded-md px-2 py-1.5 hover:bg-[#35373c]"
          >
            <div className="flex min-w-0 items-center gap-2.5">
              <Avatar user={m} size="sm" />
              <div className="min-w-0">
                <div className="truncate text-sm font-medium text-[#dbdee1]">
                  {m.displayName}
                  {m.id === currentServer.server.ownerId && (
                    <span className="ml-1 text-[10px] text-[#f0b232]" title="Server Host">
                      ★
                    </span>
                  )}
                </div>
                {m.statusText && (
                  <div className="truncate text-[11px] text-[#949ba4]">{m.statusText}</div>
                )}
              </div>
            </div>

            {m.id !== user?.id && (
              <div className="hidden items-center gap-1 group-hover:flex">
                <button
                  type="button"
                  onClick={() => void openDmWith(m.id, false)}
                  title="Message"
                  className="rounded p-1 text-[#b5bac1] hover:bg-white/10 hover:text-white cursor-pointer"
                >
                  <MessageSquare className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => void openDmWith(m.id, true)}
                  title="Direct Call"
                  className="rounded p-1 text-[#23a55a] hover:bg-[#23a55a]/20 cursor-pointer"
                >
                  <PhoneCall className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
          </div>
        ))}
      </div>

      {offline.length > 0 && (
        <>
          <div className="mb-2 px-1 text-[11px] font-bold uppercase tracking-wider text-[#949ba4]">
            Offline — {offline.length}
          </div>
          <div className="space-y-1 opacity-60">
            {offline.map((m) => (
              <div
                key={m.id}
                className="flex items-center gap-2.5 rounded-md px-2 py-1.5 hover:bg-[#35373c]"
              >
                <Avatar user={m} size="sm" />
                <div className="min-w-0">
                  <div className="truncate text-sm font-medium text-[#949ba4]">
                    {m.displayName}
                  </div>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </aside>
  );
}
