import { Check, MessageSquare, PhoneCall, Plus, UserPlus, X } from 'lucide-react';
import { PERMISSIONS, hasPermission } from '@unicorn/shared';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

export function UserProfileModal() {
  const {
    user,
    profileUserId,
    closeUserProfile,
    friends,
    dmThreads,
    servers,
    messagesByChannel,
    refreshWorkspace,
    selectChannel,
    startDirectCall,
    showToast
  } = useAppStore();

  if (!profileUserId) return null;

  const profile =
    (user?.id === profileUserId ? user : null) ??
    friends.find((f) => f.user.id === profileUserId)?.user ??
    dmThreads.find((t) => t.peer.id === profileUserId)?.peer ??
    servers.flatMap((s) => s.members).find((m) => m.id === profileUserId) ??
    Object.values(messagesByChannel)
      .flat()
      .find((m) => m.authorId === profileUserId)?.author ??
    null;

  if (!profile) return null;

  const isSelf = user?.id === profile.id;
  const friendship = friends.find((f) => f.user.id === profile.id);
  const mutualServers = servers.filter((s) => s.members.some((m) => m.id === profile.id)).length;
  const manageableServers = servers.filter((s) => {
    if (s.members.some((m) => m.id === profile.id)) return false;
    if (s.server.ownerId === user?.id) return true;
    if (!user) return false;
    return hasPermission(
      {
        roles: s.roles ?? [],
        memberRoles: s.memberRoles ?? {},
        channelOverrides: [],
        isOwner: false
      },
      user.id,
      PERMISSIONS.MANAGE_SERVER
    );
  });
  const memberSince = new Date(profile.createdAt).toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric'
  });

  async function handleOpenDm(startCall: boolean) {
    try {
      const { channel } = await api.openDm(profile!.id);
      closeUserProfile();
      await refreshWorkspace();
      useAppStore.setState({ viewMode: 'home' });
      await selectChannel(channel.id);
      if (startCall) {
        startDirectCall(profile!.id, channel.id);
      }
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleInvite(serverId: string, serverName: string) {
    try {
      await api.addMemberToServer(serverId, profile!.id);
      await refreshWorkspace();
      showToast(`Added ${profile!.displayName} to ${serverName}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleAddFriend() {
    try {
      await api.sendFriendRequest(profile!.username);
      await refreshWorkspace();
      showToast('Friend request sent!');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleAcceptRequest() {
    if (!friendship) return;
    try {
      await api.respondFriendRequest(friendship.id, true);
      await refreshWorkspace();
      showToast('Friend added!');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-xs nx-backdrop"
      onClick={closeUserProfile}
    >
      <div
        className="w-full max-w-sm overflow-hidden rounded-2xl border border-white/10 bg-[var(--nx-bg-rail)] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Banner */}
        <div className="relative h-28 w-full" style={{ backgroundColor: profile.avatarColor }}>
          {profile.bannerUrl ? (
            <img src={profile.bannerUrl} alt="" className="h-full w-full object-cover" />
          ) : (
            <div className="h-full w-full bg-gradient-to-r from-black/40 via-transparent to-black/40" />
          )}
          <button
            type="button"
            onClick={closeUserProfile}
            title="Close"
            className="absolute right-2 top-2 rounded-full bg-black/50 p-1.5 text-white hover:bg-black/80 cursor-pointer"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="px-4 pb-4">
          <div className="-mt-10 mb-2 w-fit rounded-full ring-[6px] ring-[var(--nx-bg-rail)]">
            <Avatar user={profile} size="xl" />
          </div>

          <div className="text-lg font-bold leading-tight text-white">{profile.displayName}</div>
          <div className="text-sm text-[var(--nx-text-muted)]">
            @{profile.username}
            <span className="text-[var(--nx-text-faint)]"> • {profile.presence}</span>
          </div>
          {profile.statusText && <div className="mt-1 text-sm text-[var(--nx-text-body)]">{profile.statusText}</div>}

          <div className="mt-3 space-y-1 rounded-xl bg-[var(--nx-bg-deep)] p-3 text-xs text-[var(--nx-text-muted)]">
            <div>
              <span className="font-bold uppercase text-[var(--nx-text-faint)]">Member since </span>
              {memberSince}
            </div>
            <div>
              <span className="font-bold uppercase text-[var(--nx-text-faint)]">Mutual servers </span>
              {mutualServers}
            </div>
          </div>

          {!isSelf && (
            <div className="mt-3 space-y-2">
              {friendship?.status === 'accepted' ? (
                <>
                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => void handleOpenDm(false)}
                    className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                  >
                    <MessageSquare className="h-4 w-4" /> Message
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleOpenDm(true)}
                    className="inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg bg-[var(--nx-green)] px-3 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-green-hover)] cursor-pointer"
                  >
                    <PhoneCall className="h-4 w-4" /> Call
                  </button>
                </div>
                  {manageableServers.length > 0 && (
                    <div className="space-y-1.5">
                      <div className="text-[11px] font-bold uppercase text-[var(--nx-text-faint)]">
                        Invite to server
                      </div>
                      {manageableServers.map((s) => (
                        <button
                          key={s.server.id}
                          type="button"
                          onClick={() => void handleInvite(s.server.id, s.server.name)}
                          className="inline-flex w-full items-center gap-1.5 rounded-lg bg-white/5 px-3 py-2 text-sm font-medium text-[var(--nx-text-body)] hover:bg-white/10 hover:text-white cursor-pointer"
                        >
                          <Plus className="h-4 w-4" /> {s.server.name}
                        </button>
                      ))}
                    </div>
                  )}
                </>
              ) : friendship?.status === 'pending_incoming' ? (
                <button
                  type="button"
                  onClick={() => void handleAcceptRequest()}
                  className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg bg-[var(--nx-green)] px-3 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-green-hover)] cursor-pointer"
                >
                  <Check className="h-4 w-4" /> Accept Friend Request
                </button>
              ) : friendship?.status === 'pending_outgoing' ? (
                <button
                  type="button"
                  disabled
                  className="w-full rounded-lg bg-white/5 px-3 py-2 text-sm font-semibold text-[var(--nx-text-faint)]"
                >
                  Friend Request Sent
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => void handleAddFriend()}
                  className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)] cursor-pointer"
                >
                  <UserPlus className="h-4 w-4" /> Add Friend
                </button>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
