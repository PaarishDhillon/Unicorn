import { useEffect, useState } from 'react';
import { Ban, Check, MessageSquare, PhoneCall, UserMinus, UserPlus, Users, X } from 'lucide-react';
import type { PublicUser } from '@unicorn/shared';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

export function FriendsPanel() {
  const { friends, refreshWorkspace, selectChannel, startDirectCall, openUserProfile, openUserContextMenu, showToast } =
    useAppStore();
  const [tab, setTab] = useState<'online' | 'all' | 'pending' | 'add' | 'blocked'>('online');
  const [friendUsername, setFriendUsername] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [blockedUsers, setBlockedUsers] = useState<PublicUser[]>([]);
  const [confirmKey, setConfirmKey] = useState<string | null>(null);

  async function fetchBlocked() {
    try {
      const { users } = await api.listBlocked();
      setBlockedUsers(users);
    } catch {
      // Blocked list is best-effort; ignore failures
    }
  }

  useEffect(() => {
    void fetchBlocked();
  }, []);

  // Two-click confirm for destructive actions (remove/block): first click
  // arms the button for 3s, second click executes.
  function armOrRun(key: string, action: () => void) {
    if (confirmKey === key) {
      setConfirmKey(null);
      action();
      return;
    }
    setConfirmKey(key);
    window.setTimeout(() => {
      setConfirmKey((cur) => (cur === key ? null : cur));
    }, 3000);
  }

  async function handleRemoveFriend(peerId: string) {
    try {
      await api.removeFriend(peerId);
      await refreshWorkspace();
      showToast('Friend removed');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleBlockUser(peerId: string) {
    try {
      await api.blockUser(peerId);
      await refreshWorkspace();
      await fetchBlocked();
      showToast('User blocked');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleUnblockUser(peerId: string) {
    try {
      await api.unblockUser(peerId);
      await refreshWorkspace();
      await fetchBlocked();
      showToast('User unblocked');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  const accepted = friends.filter((f) => f.status === 'accepted');
  const online = accepted.filter((f) => f.user.presence !== 'offline');
  const pending = friends.filter((f) => f.status !== 'accepted');

  async function handleAddFriend(e: React.FormEvent) {
    e.preventDefault();
    if (!friendUsername.trim()) return;
    setSubmitting(true);
    try {
      await api.sendFriendRequest(friendUsername.trim().replace(/^@+/, ''));
      setFriendUsername('');
      await refreshWorkspace();
      showToast('Friend request sent!');
    } catch (err) {
      showToast((err as Error).message, 'error');
    } finally {
      setSubmitting(false);
    }
  }

  async function handleRespond(id: string, accept: boolean) {
    try {
      await api.respondFriendRequest(id, accept);
      await refreshWorkspace();
      showToast(accept ? 'Friend added!' : 'Request removed');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleOpenDm(peerId: string, startCall = false) {
    try {
      const { channel } = await api.openDm(peerId);
      await refreshWorkspace();
      await selectChannel(channel.id);
      if (startCall) {
        startDirectCall(peerId, channel.id);
      }
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  const list = tab === 'online' ? online : tab === 'all' ? accepted : pending;

  return (
    <div className="flex h-full flex-1 flex-col bg-[#313338]">
      <header className="flex h-12 shrink-0 items-center gap-4 border-b border-[#1f2023] px-5">
        <div className="flex items-center gap-2 font-bold text-white">
          <Users className="h-5 w-5 text-[#949ba4]" />
          <span>Friends</span>
        </div>

        <div className="h-5 w-[1px] bg-white/10" />

        <div className="flex items-center gap-1.5 text-sm">
          {(
            [
              ['online', `Online (${online.length})`],
              ['all', `All (${accepted.length})`],
              ['pending', `Pending (${pending.length})`],
              ['blocked', `Blocked (${blockedUsers.length})`]
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              onClick={() => setTab(key)}
              className={`rounded-md px-2.5 py-1 font-medium transition cursor-pointer ${
                tab === key
                  ? 'bg-[#404249] text-white'
                  : 'text-[#b5bac1] hover:bg-[#383a40] hover:text-white'
              }`}
            >
              {label}
            </button>
          ))}
          <button
            type="button"
            onClick={() => setTab('add')}
            className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 font-semibold transition cursor-pointer ${
              tab === 'add'
                ? 'bg-[#23a55a]/20 text-[#3ba55d]'
                : 'bg-[#23a55a] text-white hover:bg-[#1e8e4c]'
            }`}
          >
            <UserPlus className="h-3.5 w-3.5" />
            Add Friend
          </button>
        </div>
      </header>

      <div className="flex-1 overflow-y-auto p-6">
        {tab === 'blocked' ? (
          <div className="max-w-3xl space-y-2">
            {blockedUsers.length === 0 && (
              <div className="rounded-xl border border-white/5 bg-[#2b2d31] p-8 text-center text-sm text-[#949ba4]">
                No blocked users. Blocked people cannot send you friend requests, DMs, or calls.
              </div>
            )}
            {blockedUsers.map((blocked) => (
              <div
                key={blocked.id}
                className="flex items-center justify-between rounded-xl border border-white/5 bg-[#2b2d31]/60 px-4 py-3 hover:bg-[#383a40]"
              >
                <div className="flex items-center gap-3">
                  <Avatar user={blocked} size="md" />
                  <div>
                    <div className="text-sm font-semibold text-white">
                      {blocked.displayName}{' '}
                      <span className="text-xs font-normal text-[#949ba4]">@{blocked.username}</span>
                    </div>
                    <div className="text-xs text-[#949ba4]">Blocked</div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void handleUnblockUser(blocked.id)}
                  title="Unblock"
                  className="rounded-full bg-[#232428] px-3 py-1.5 text-xs font-semibold text-[#b5bac1] hover:text-white cursor-pointer"
                >
                  Unblock
                </button>
              </div>
            ))}
          </div>
        ) : tab === 'add' ? (
          <div className="max-w-lg">
            <h3 className="text-base font-bold uppercase tracking-wide text-white">Add Friend</h3>
            <p className="mt-1 text-sm text-[#949ba4]">
              Enter a friend&apos;s username or display name registered on this Unicorn server.
            </p>
            <form onSubmit={(e) => void handleAddFriend(e)} className="mt-4 flex gap-2">
              <input
                type="text"
                value={friendUsername}
                onChange={(e) => setFriendUsername(e.target.value)}
                placeholder="Enter a username (e.g. alex)"
                className="flex-1 rounded-xl border border-white/10 bg-[#1e1f22] px-4 py-2.5 text-sm text-white outline-none focus:border-[#5865f2]"
              />
              <button
                type="submit"
                disabled={submitting || !friendUsername.trim()}
                className="rounded-xl bg-[#5865f2] px-4 py-2.5 text-sm font-semibold text-white hover:bg-[#4752c4] disabled:opacity-50 cursor-pointer"
              >
                Send Request
              </button>
            </form>
          </div>
        ) : (
          <div className="max-w-3xl space-y-2">
            {list.length === 0 && (
              <div className="rounded-xl border border-white/5 bg-[#2b2d31] p-8 text-center text-sm text-[#949ba4]">
                {tab === 'online'
                  ? 'No friends are online right now.'
                  : tab === 'pending'
                    ? 'No pending friend requests.'
                    : 'No friends added yet. Click "Add Friend" above!'}
              </div>
            )}

            {list.map((entry) => (
              <div
                key={entry.id}
                className="flex items-center justify-between rounded-xl border border-white/5 bg-[#2b2d31]/60 px-4 py-3 hover:bg-[#383a40]"
                onContextMenu={(e) => {
                  e.preventDefault();
                  openUserContextMenu(entry.user.id, e.clientX, e.clientY);
                }}
              >
                <div
                  className="flex cursor-pointer items-center gap-3"
                  onClick={() => openUserProfile(entry.user.id)}
                  title="View Profile"
                >
                  <Avatar user={entry.user} size="md" />
                  <div>
                    <div className="text-sm font-semibold text-white">
                      {entry.user.displayName}{' '}
                      <span className="text-xs font-normal text-[#949ba4]">
                        @{entry.user.username}
                      </span>
                    </div>
                    <div className="text-xs text-[#949ba4]">
                      {entry.status === 'pending_incoming'
                        ? 'Incoming Friend Request'
                        : entry.status === 'pending_outgoing'
                          ? 'Outgoing Friend Request'
                          : entry.user.statusText || entry.user.presence}
                    </div>
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  {entry.status === 'accepted' ? (
                    <>
                      <button
                        type="button"
                        onClick={() => void handleOpenDm(entry.user.id, false)}
                        title="Direct Message"
                        className="rounded-full bg-[#232428] p-2 text-[#b5bac1] hover:text-white cursor-pointer"
                      >
                        <MessageSquare className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleOpenDm(entry.user.id, true)}
                        title="Start 1-on-1 Voice & Stream Call"
                        className="rounded-full bg-[#232428] p-2 text-[#23a55a] hover:bg-[#23a55a] hover:text-white cursor-pointer"
                      >
                        <PhoneCall className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          armOrRun(`${entry.id}:remove`, () => void handleRemoveFriend(entry.user.id))
                        }
                        title="Remove Friend"
                        className={`rounded-full p-2 cursor-pointer ${
                          confirmKey === `${entry.id}:remove`
                            ? 'bg-[#f23f43] text-white'
                            : 'bg-[#232428] text-[#b5bac1] hover:text-[#f23f43]'
                        }`}
                      >
                        {confirmKey === `${entry.id}:remove` ? (
                          <span className="px-1 text-[11px] font-bold">Sure?</span>
                        ) : (
                          <UserMinus className="h-4 w-4" />
                        )}
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          armOrRun(`${entry.id}:block`, () => void handleBlockUser(entry.user.id))
                        }
                        title="Block User"
                        className={`rounded-full p-2 cursor-pointer ${
                          confirmKey === `${entry.id}:block`
                            ? 'bg-[#f23f43] text-white'
                            : 'bg-[#232428] text-[#b5bac1] hover:text-[#f23f43]'
                        }`}
                      >
                        {confirmKey === `${entry.id}:block` ? (
                          <span className="px-1 text-[11px] font-bold">Sure?</span>
                        ) : (
                          <Ban className="h-4 w-4" />
                        )}
                      </button>
                    </>
                  ) : entry.status === 'pending_incoming' ? (
                    <>
                      <button
                        type="button"
                        onClick={() => void handleRespond(entry.id, true)}
                        title="Accept"
                        className="rounded-full bg-[#23a55a]/20 p-2 text-[#23a55a] hover:bg-[#23a55a] hover:text-white cursor-pointer"
                      >
                        <Check className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleRespond(entry.id, false)}
                        title="Decline"
                        className="rounded-full bg-[#f23f43]/20 p-2 text-[#f23f43] hover:bg-[#f23f43] hover:text-white cursor-pointer"
                      >
                        <X className="h-4 w-4" />
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => void handleRespond(entry.id, false)}
                      title="Cancel Request"
                      className="rounded-full bg-[#232428] p-2 text-[#949ba4] hover:text-[#f23f43] cursor-pointer"
                    >
                      <X className="h-4 w-4" />
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
