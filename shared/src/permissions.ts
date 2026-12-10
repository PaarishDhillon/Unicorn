import { ALL_PERMISSIONS } from './constants.js';
import type { ChannelPermissionOverride, ServerRole } from './types.js';

export interface EffectivePermissionsInput {
  roles: ServerRole[];
  /** userId -> assigned (non-default) role IDs */
  memberRoles: Record<string, string[]>;
  channelOverrides: ChannelPermissionOverride[];
  isOwner: boolean;
}

/**
 * Effective permissions for a member, optionally within a channel.
 * Base = union of the default role + assigned roles. Channel overrides then
 * apply deny-first, allow-second (an explicit allow beats a deny, matching
 * the practical expectations of server owners). Owners always have all.
 */
export function getEffectivePermissions(
  input: EffectivePermissionsInput,
  userId: string,
  channelId?: string | null
): number {
  if (input.isOwner) return ALL_PERMISSIONS;

  const assigned = new Set(input.memberRoles[userId] ?? []);
  const applicable = input.roles.filter((r) => r.isDefault || assigned.has(r.id));

  let base = 0;
  for (const role of applicable) {
    base |= role.permissions;
  }
  if (!channelId) return base;

  const applicableIds = new Set(applicable.map((r) => r.id));
  let deny = 0;
  let allow = 0;
  for (const override of input.channelOverrides) {
    if (override.channelId !== channelId || !applicableIds.has(override.roleId)) continue;
    if (override.allowed) {
      allow |= override.permission;
    } else {
      deny |= override.permission;
    }
  }
  return (base & ~deny) | allow;
}

export function hasPermission(
  input: EffectivePermissionsInput,
  userId: string,
  permission: number,
  channelId?: string | null
): boolean {
  return (getEffectivePermissions(input, userId, channelId) & permission) === permission;
}
