import { PERMISSIONS, hasPermission, type PublicUser } from '@unicorn/shared';
import { X } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

export function ProfileCard({ profile }: { profile: PublicUser }) {
  const { servers, user, voiceParticipantsByChannel } = useAppStore();
  const mutual = servers.filter((server) =>
    server.members.some((member) => member.id === profile.id));
  const voiceChannel = mutual.flatMap((server) => server.channels.filter((channel) =>
    user && channel.type === 'voice' &&
    hasPermission({
      roles: server.roles ?? [], memberRoles: server.memberRoles ?? {},
      channelOverrides: server.channelOverrides ?? [], isOwner: server.server.ownerId === user.id
    }, user.id, PERMISSIONS.VIEW_CHANNELS, channel.id)
  )).find((channel) => voiceParticipantsByChannel[channel.id]?.some((peer) => peer.user.id === profile.id));
  const presence = { online: 'Online', idle: 'Idle', dnd: 'Do not disturb', invisible: 'Offline', offline: 'Offline' }[profile.presence] ?? 'Offline';
  return (
    <article className="nx-glass overflow-hidden rounded-xl border">
      <div className="h-24" style={{ background: 'linear-gradient(135deg, ' + profile.avatarColor + ', var(--nx-bg-rail))' }}>
        {profile.bannerUrl && <img src={profile.bannerUrl} alt="" className="h-full w-full object-cover" />}
      </div>
      <div className="relative -mt-7 space-y-3 px-4 pb-4">
        <div className="flex items-end gap-2">
          <div className="rounded-full ring-4 ring-[var(--nx-bg-elevated)]"><Avatar user={profile} size="xl" /></div>
          <span className="mb-1 rounded-full bg-[var(--nx-bg-input)] px-2 py-1 text-xs text-[var(--nx-text-muted)]">{presence}</span>
        </div>
        <div>
          <h3 className="break-words text-xl font-bold text-white">{profile.displayName}</h3>
          <p className="break-words text-sm text-[var(--nx-text-muted)]">@{profile.username}</p>
        </div>
        {(profile.statusText || voiceChannel) && (
          <div className="nx-pane space-y-1 rounded-lg border p-3 text-sm">
            <h4 className="text-xs font-semibold text-[var(--nx-text-muted)]">Activity</h4>
            {profile.statusText && <p className="break-words">{profile.statusText}</p>}
            {voiceChannel && <p>In voice · {voiceChannel.name}</p>}
          </div>
        )}
        <div className="space-y-1 border-t border-white/10 pt-3 text-xs text-[var(--nx-text-muted)]">
          {profile.createdAt > 0 && <p>Member since {new Date(profile.createdAt).toLocaleDateString()}</p>}
          {mutual.length > 0 && <p>{mutual.length} mutual {mutual.length === 1 ? 'server' : 'servers'}</p>}
        </div>
      </div>
    </article>
  );
}

export function DmProfileSidebar({ profile }: { profile: PublicUser }) {
  const { toggleDmProfile, openUserProfile } = useAppStore();
  return (
    <aside aria-label="Direct message profile" className="nx-pane absolute inset-y-0 right-0 z-10 flex w-64 max-w-full flex-col border-l shadow-xl md:relative md:z-auto md:w-[264px] md:shrink-0 md:shadow-none">
      <header className="flex h-12 shrink-0 items-center justify-between border-b border-white/10 px-3">
        <h2 className="text-sm font-semibold text-white">Profile</h2>
        <button type="button" aria-label="Hide profile" onClick={toggleDmProfile} className="rounded-md p-1.5 hover:bg-[var(--nx-bg-hover)]"><X size={16} /></button>
      </header>
      <div className="space-y-3 overflow-y-auto p-3">
        <ProfileCard profile={profile} />
        <button type="button" onClick={() => openUserProfile(profile.id)}
          className="w-full rounded-lg bg-[var(--nx-accent)] px-3 py-2 text-sm font-semibold text-white hover:bg-[var(--nx-accent-hover)]">View full profile</button>
      </div>
    </aside>
  );
}
