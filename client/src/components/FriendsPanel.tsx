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
    <div className="flex h-full flex-1 flex-col bg-[var(--nx-bg-main)]">
      <header className="flex h-12 shrink-0 items-center gap-4 border-b border-[var(--nx-bg-deep)] px-5">
        <div className="flex items-center gap-2 font-bold text-white">
          <Users className="h-5 w-5 text-[var(--nx-text-faint)]" />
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
                  ? 'bg-[var(--nx-bg-active)] text-white'
                  : 'text-[var(--nx-text-muted)] hover:bg-[var(--nx-bg-input)] hover:text-white'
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
                ? 'bg-[var(--nx-green)]/20 text-[var(--nx-green-bright)]'
                : 'bg-[var(--nx-green)] text-white hover:bg-[var(--nx-green-hover)]'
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
              <div className="rounded-xl border border-white/5 bg-[var(--nx-bg-sidebar)] p-8 text-center text-sm text-[var(--nx-text-faint)]">
                No blocked users. Blocked people cannot send you friend requests, DMs, or calls.
              </div>
            )}
            {blockedUsers.map((blocked) => (
              <div
                key={blocked.id}
                className="flex items-center justify-between rounded-xl border border-white/5 bg-[var(--nx-bg-sidebar)]/60 px-4 py-3 hover:bg-[var(--nx-bg-input)]"
              >
                <div className="flex items-center gap-3">
                  <Avatar user={blocked} size="md" />
                  <div>
                    <div className="text-sm font-semibold text-white">
                      {blocked.displayName}{' '}
                      <span className="text-xs font-normal text-[var(--nx-text-faint)]">@{blocked.username}</span>
                    </div>
                    <div className="text-xs text-[var(--nx-text-faint)]">Blocked</div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => void handleUnblockUser(blocked.id)}
                  title="Unblock"
                  className="rounded-full bg-[var(--nx-bg-elevated)] px-3 py-1.5 text-xs font-semibold text-[var(--nx-text-muted)] hover:text-white cursor-pointer"
                >
                  Unblock
                </button>
              </div>
            ))}
          </div>
        ) : tab === 'add' ? (
          <div className="max-w-lg">
            <h3 className="text-base font-bold uppercase tracking-wide text-white">Add Friend</h3>
            <p className="mt-1 text-sm text-[var(--nx-text-faint)]">
              Enter a friend&apos;s username or display name registered on this Unicorn server.
            </p>
            <form onSubmit={(e) => void handleAddFriend(e)} className="mt-4 flex gap-2">
              <input
                type="text"
                value={friendUsername}
                onChange={(e) => setFriendUsername(e.target.value)}
                placeholder="Enter a username (e.g. alex)"
                className="flex-1 rounded-xl border border-white/10 bg-[var(--nx-bg-rail)] px-4 py-2.5 text-sm text-white outline-none focus:border-[var(--nx-accent)]"
              />
              <button
                type="submit"
                disabled={submitting || !friendUsername.trim()}
                className="rounded-xl bg-[var(--nx-accent)] px-4 py-2.5 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] disabled:opacity-50 cursor-pointer"
              >
                Send Request
              </button>
            </form>
          </div>
        ) : (
          <div className="max-w-3xl space-y-2">
            {list.length === 0 && (
              <div className="rounded-xl border border-white/5 bg-[var(--nx-bg-sidebar)] p-8 text-center text-sm text-[var(--nx-text-faint)]">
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
                className="flex items-center justify-between rounded-xl border border-white/5 bg-[var(--nx-bg-sidebar)]/60 px-4 py-3 hover:bg-[var(--nx-bg-input)]"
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
                      <span className="text-xs font-normal text-[var(--nx-text-faint)]">
                        @{entry.user.username}
                      </span>
                    </div>
                    <div className="text-xs text-[var(--nx-text-faint)]">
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
                        className="rounded-full bg-[var(--nx-bg-elevated)] p-2 text-[var(--nx-text-muted)] hover:text-white cursor-pointer"
                      >
                        <MessageSquare className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleOpenDm(entry.user.id, true)}
                        title="Start 1-on-1 Voice & Stream Call"
                        className="rounded-full bg-[var(--nx-bg-elevated)] p-2 text-[var(--nx-green)] hover:bg-[var(--nx-green)] hover:text-white cursor-pointer"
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
                            ? 'bg-[var(--nx-red)] text-white'
                            : 'bg-[var(--nx-bg-elevated)] text-[var(--nx-text-muted)] hover:text-[var(--nx-red)]'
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
                            ? 'bg-[var(--nx-red)] text-white'
                            : 'bg-[var(--nx-bg-elevated)] text-[var(--nx-text-muted)] hover:text-[var(--nx-red)]'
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
                        className="rounded-full bg-[var(--nx-green)]/20 p-2 text-[var(--nx-green)] hover:bg-[var(--nx-green)] hover:text-white cursor-pointer"
                      >
                        <Check className="h-4 w-4" />
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleRespond(entry.id, false)}
                        title="Decline"
                        className="rounded-full bg-[var(--nx-red)]/20 p-2 text-[var(--nx-red)] hover:bg-[var(--nx-red)] hover:text-white cursor-pointer"
                      >
                        <X className="h-4 w-4" />
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => void handleRespond(entry.id, false)}
                      title="Cancel Request"
                      className="rounded-full bg-[var(--nx-bg-elevated)] p-2 text-[var(--nx-text-faint)] hover:text-[var(--nx-red)] cursor-pointer"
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
