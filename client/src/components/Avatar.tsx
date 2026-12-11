import type { PresenceStatus, PublicUser } from '@unicorn/shared';

interface AvatarProps {
  user: Pick<PublicUser, 'displayName' | 'username' | 'avatarColor' | 'avatarUrl' | 'presence'>;
  size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
  showPresence?: boolean;
  speaking?: boolean;
}

const SIZE_CLASSES: Record<NonNullable<AvatarProps['size']>, string> = {
  xs: 'h-6 w-6 text-[10px]',
  sm: 'h-8 w-8 text-xs',
  md: 'h-9 w-9 text-sm',
  lg: 'h-12 w-12 text-base',
  xl: 'h-16 w-16 text-xl'
};

const PRESENCE_COLOR: Record<PresenceStatus, string> = {
  online: 'bg-[var(--nx-green)]',
  idle: 'bg-[var(--nx-amber)]',
  dnd: 'bg-[var(--nx-red)]',
  invisible: 'bg-[var(--nx-text-placeholder)]',
  offline: 'bg-[var(--nx-text-placeholder)]'
};

export function Avatar({
  user,
  size = 'md',
  showPresence = true,
  speaking = false
}: AvatarProps) {
  const initials = (user.displayName || user.username || '?')
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((p) => p[0]?.toUpperCase() ?? '')
    .join('');

  return (
    <div
      className={`relative inline-flex shrink-0 items-center justify-center rounded-full font-semibold text-white select-none transition-shadow ${SIZE_CLASSES[size]} ${
        speaking ? 'ring-2 ring-[var(--nx-green)] ring-offset-2 ring-offset-[var(--nx-bg-sidebar)]' : ''
      }`}
      style={{ backgroundColor: user.avatarColor }}
    >
      {user.avatarUrl ? (
        <img
          src={user.avatarUrl}
          alt={user.displayName}
          className="h-full w-full rounded-full object-cover"
        />
      ) : (
        <span>{initials}</span>
      )}
      {showPresence && (
        <span
          className={`absolute -bottom-0.5 -right-0.5 h-3 w-3 rounded-full border-2 border-[var(--nx-bg-sidebar)] ${PRESENCE_COLOR[user.presence]}`}
          title={user.presence}
        />
      )}
    </div>
  );
}
