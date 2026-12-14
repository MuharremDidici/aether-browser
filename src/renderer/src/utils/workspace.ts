import type { TabGroupColor, Workspace } from '@shared/types';

export const GROUP_COLOR_I18N_KEYS: Record<TabGroupColor, string> = {
  indigo: 'groups.colorIndigo',
  emerald: 'groups.colorEmerald',
  amber: 'groups.colorAmber',
  rose: 'groups.colorRose',
  cyan: 'groups.colorCyan',
  violet: 'groups.colorViolet',
  orange: 'groups.colorOrange',
  slate: 'groups.colorSlate',
};

export function getLocalizedWorkspaceName(
  ws: Workspace | null | undefined,
  t: (key: string) => string
): string {
  if (!ws) return t('containers.personal');
  if (ws.id === 'ws-default' && ws.name === 'Personal') return t('containers.personal');
  if (ws.id === 'ws-work' && ws.name === 'Work') return t('containers.work');
  if (ws.id === 'ws-research' && ws.name === 'Research') return t('containers.research');
  if (ws.id === 'ws-private' && ws.name === 'Private') return t('containers.private');
  return ws.name;
}

export function getLocalizedGroupColorName(
  color: TabGroupColor,
  t: (key: string) => string
): string {
  return t(GROUP_COLOR_I18N_KEYS[color]);
}
