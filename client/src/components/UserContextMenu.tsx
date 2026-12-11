import { useEffect, useState } from 'react';
import { Ban, Check, MessageSquare, PhoneCall, Plus, User, UserMinus, UserPlus, Users } from 'lucide-react';
import { PERMISSIONS, hasPermission } from '@unicorn/shared';
import { api } from '../api/client';
import { useAppStore } from '../store/useAppStore';

/** Right-click menu for any user (members, friends, message authors, voice participants). */
export function UserContextMenu() {
  const {
    user,
    contextMenu,
    closeUserContextMenu,
    openUserProfile,
    friends,
    dmThreads,
    servers,
    messagesByChannel,
    refreshWorkspace,
    selectChannel,
    startDirectCall,
    showToast,
    voiceChannelId,
    voiceParticipantsByChannel,
    userVolumes,
    streamVolumes,
    setUserVolume,
    setStreamVolume
  } = useAppStore();

  const [showServers, setShowServers] = useState(false);

  useEffect(() => {
    if (contextMenu) setShowServers(false);
  }, [contextMenu]);

  // Close on Escape / scroll / resize while open
  useEffect(() => {
    if (!contextMenu) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeUserContextMenu();
    };
    const onScroll = () => closeUserContextMenu();
    window.addEventListener('keydown', onKey);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onScroll);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onScroll);
    };
  }, [contextMenu, closeUserContextMenu]);

  if (!contextMenu) return null;

  const profile =
    (user?.id === contextMenu.userId ? user : null) ??
    friends.find((f) => f.user.id === contextMenu.userId)?.user ??
    dmThreads.find((t) => t.peer.id === contextMenu.userId)?.peer ??
    servers.flatMap((s) => s.members).find((m) => m.id === contextMenu.userId) ??
    Object.values(messagesByChannel)
      .flat()
      .find((m) => m.authorId === contextMenu.userId)?.author ??
    null;

  if (!profile) return null;

  const isSelf = user?.id === profile.id;
  const friendship = friends.find((f) => f.user.id === profile.id);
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
  const targetParticipant = voiceChannelId
    ? (voiceParticipantsByChannel[voiceChannelId] ?? []).find((p) => p.userId === profile.id)
    : undefined;
  const left = Math.min(contextMenu.x, window.innerWidth - 232);
  const top = Math.min(contextMenu.y, window.innerHeight - 400);

  async function handleOpenDm(startCall: boolean) {
    closeUserContextMenu();
    try {
      const { channel } = await api.openDm(profile!.id);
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

  async function handleAddFriend() {
    closeUserContextMenu();
    try {
      await api.sendFriendRequest(profile!.username);
      await refreshWorkspace();
      showToast('Friend request sent!');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleAccept() {
    if (!friendship) return;
    closeUserContextMenu();
    try {
      await api.respondFriendRequest(friendship.id, true);
      await refreshWorkspace();
      showToast('Friend added!');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleRemove() {
    closeUserContextMenu();
    try {
      await api.removeFriend(profile!.id);
      await refreshWorkspace();
      showToast('Friend removed');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleInvite(serverId: string, serverName: string) {
    closeUserContextMenu();
    try {
      await api.addMemberToServer(serverId, profile!.id);
      await refreshWorkspace();
      showToast(`Added ${profile!.displayName} to ${serverName}`);
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  async function handleBlock() {
    closeUserContextMenu();
    try {
      await api.blockUser(profile!.id);
      await refreshWorkspace();
      showToast('User blocked');
    } catch (err) {
      showToast((err as Error).message, 'error');
    }
  }

  const itemClass =
    'flex w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-left text-sm text-[var(--nx-text-body)] hover:bg-[var(--nx-accent)] hover:text-white cursor-pointer';

  return (
    <>
      <div className="fixed inset-0 z-[59]" onClick={closeUserContextMenu} onContextMenu={(e) => {
        e.preventDefault();
        closeUserContextMenu();
      }} />
      <div
        className="fixed z-[60] w-56 rounded-xl border border-white/10 bg-[var(--nx-bg-deep)] p-1.5 shadow-2xl"
        style={{ left, top }}
        role="menu"
      >
        <div className="px-2.5 pb-1.5 pt-1">
          <div className="truncate text-sm font-semibold text-white">{profile.displayName}</div>
          <div className="truncate text-xs text-[var(--nx-text-faint)]">@{profile.username}</div>
        </div>
        <div className="my-1 h-px bg-white/10" />
        <button
          type="button"
          className={itemClass}
          onClick={() => {
            closeUserContextMenu();
            openUserProfile(profile.id);
          }}
        >
          <User className="h-4 w-4" /> View Profile
        </button>
        {!isSelf && friendship?.status === 'accepted' && (
          <>
            <button type="button" className={itemClass} onClick={() => void handleOpenDm(false)}>
              <MessageSquare className="h-4 w-4" /> Message
            </button>
            <button type="button" className={itemClass} onClick={() => void handleOpenDm(true)}>
              <PhoneCall className="h-4 w-4" /> Voice Call
            </button>
            <button
              type="button"
              className={itemClass}
              onClick={() => setShowServers((v) => !v)}
            >
              <Users className="h-4 w-4" /> Invite to Server
            </button>
            {showServers &&
              manageableServers.map((s) => (
                <button
                  key={s.server.id}
                  type="button"
                  className={`${itemClass} pl-8`}
                  onClick={() => void handleInvite(s.server.id, s.server.name)}
                >
                  <Plus className="h-4 w-4" /> {s.server.name}
                </button>
              ))}
            {showServers && manageableServers.length === 0 && (
              <div className="px-2.5 py-1.5 pl-8 text-xs text-[var(--nx-text-faint)]">
                No servers you manage where they aren't already a member
              </div>
            )}
            <button type="button" className={`${itemClass} hover:bg-[var(--nx-red)]`} onClick={() => void handleRemove()}>
              <UserMinus className="h-4 w-4" /> Remove Friend
            </button>
          </>
        )}
        {targetParticipant && !isSelf && (
          <>
            <div className="my-1 h-px bg-white/10" />
            <div className="px-2.5 py-1.5">
              <div className="flex items-center justify-between text-xs text-[var(--nx-text-muted)]">
                <span>User Volume</span>
                <span>{Math.round((userVolumes[profile.id] ?? 1) * 100)}%</span>
              </div>
              <input
                type="range"
                min={0}
                max={200}
                value={Math.round((userVolumes[profile.id] ?? 1) * 100)}
                onChange={(e) => setUserVolume(profile.id, Number(e.target.value) / 100)}
                className="mt-1 w-full accent-[var(--nx-accent)]"
              />
            </div>
            {targetParticipant.streaming && (
              <div className="px-2.5 py-1.5">
                <div className="flex items-center justify-between text-xs text-[var(--nx-text-muted)]">
                  <span>Stream Volume</span>
                  <span>{Math.round((streamVolumes[profile.id] ?? 1) * 100)}%</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={100}
                  value={Math.round((streamVolumes[profile.id] ?? 1) * 100)}
                  onChange={(e) => setStreamVolume(profile.id, Number(e.target.value) / 100)}
                  className="mt-1 w-full accent-[var(--nx-accent)]"
                />
              </div>
            )}
          </>
        )}
        {!isSelf && friendship?.status === 'pending_incoming' && (
          <button type="button" className={itemClass} onClick={() => void handleAccept()}>
            <Check className="h-4 w-4" /> Accept Friend Request
          </button>
        )}
        {!isSelf && !friendship && (
          <button type="button" className={itemClass} onClick={() => void handleAddFriend()}>
            <UserPlus className="h-4 w-4" /> Add Friend
          </button>
        )}
        {!isSelf && friendship?.status === 'pending_outgoing' && (
          <div className="px-2.5 py-1.5 text-sm text-[var(--nx-text-faint)]">Friend Request Sent</div>
        )}
        {!isSelf && (
          <>
            <div className="my-1 h-px bg-white/10" />
            <button type="button" className={`${itemClass} hover:bg-[var(--nx-red)]`} onClick={() => void handleBlock()}>
              <Ban className="h-4 w-4" /> Block User
            </button>
          </>
        )}
      </div>
    </>
  );
}
