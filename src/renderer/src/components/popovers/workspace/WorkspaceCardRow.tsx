import React from 'react';
import { Lock, Palette, Pencil, Trash2, Unlock } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { getContrastTextColor, getGroupColorHex, normalizeHexColor } from '../../../utils/theme';
import { getLocalizedWorkspaceName } from '../../../utils/workspace';
import { renderWorkspaceIcon } from '../../chrome/ToolbarPrimitives';

interface WorkspaceCardRowProps {
  ws: Workspace;
  tabCount: number;
  active: boolean;
  canDelete: boolean;
  confirmDelete: boolean;
  onSwitch: () => void;
  onToggleBiometricLock: () => void;
  onStartEdit: () => void;
  onRequestDelete: () => void;
  onConfirmDelete: () => void;
  onCancelDelete: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WorkspaceCardRow: React.FC<WorkspaceCardRowProps> = ({
  ws,
  tabCount,
  active,
  canDelete,
  confirmDelete,
  onSwitch,
  onToggleBiometricLock,
  onStartEdit,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  t,
}) => {
  const displayName = getLocalizedWorkspaceName(ws, t);
  const wsHex = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);

  return (
    <div
      className={`group relative flex items-center gap-2.5 px-3 py-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] transition-colors text-chrome ${
        active
          ? 'ring-1 ring-[var(--aether-tonal-indigo)]/55'
          : 'hover:bg-[var(--aether-tonal-surface)]'
      }`}
    >
      <button
        type="button"
        onClick={onSwitch}
        className="flex-1 min-w-0 flex items-center gap-2.5 text-start cursor-pointer rounded-r-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
      >
        <span
          className="flex items-center justify-center w-8 h-8 rounded-r-md shrink-0 shadow-[var(--aether-shadow-rest)]"
          style={{ backgroundColor: wsHex, color: getContrastTextColor(wsHex) }}
        >
          {renderWorkspaceIcon(ws.icon, 'w-4 h-4')}
        </span>
        <div className="flex-1 min-w-0">
          <div className="flex items-center gap-1.5 min-w-0">
            <span className="text-[12.5px] font-semibold truncate">{displayName}</span>
            {(Boolean(ws.themeOverride) || Boolean(ws.accentOverride)) && (
              <span
                className="inline-flex items-center text-[var(--aether-tonal-teal)] shrink-0"
                title={t('workspace.customThemeBadge')}
              >
                <Palette className="w-3 h-3" />
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5 mt-0.5 flex-wrap">
            {ws.isPrivate ? (
              <span className="aether-badge bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]">
                {t('containers.ephemeralBadge')}
              </span>
            ) : ws.strictIsolation ? (
              <span className="aether-badge bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]">
                {t('containers.strictBadge')}
              </span>
            ) : (
              <span className="text-[11px] text-chrome-muted">
                {t('containers.isolatedBadge')}
              </span>
            )}
          </div>
        </div>
        <span
          className={`aether-badge font-mono tabular-nums shrink-0 ${
            active
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
          }`}
        >
          {t('workspace.tabsCount', { count: tabCount })}
        </span>
      </button>

      <div className="flex items-center gap-0.5 shrink-0">
        <button
          type="button"
          title={ws.lockedByBiometric ? t('spaces.biometricUnlock') : t('spaces.biometricLock')}
          aria-label={`${ws.lockedByBiometric ? t('spaces.biometricUnlock') : t('spaces.biometricLock')}: ${displayName}`}
          onClick={onToggleBiometricLock}
          className={`btn-ghost w-7 h-7 ${
            ws.lockedByBiometric
              ? 'text-accent opacity-100'
              : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100'
          }`}
        >
          {ws.lockedByBiometric ? (
            <Unlock className="w-3.5 h-3.5" />
          ) : (
            <Lock className="w-3.5 h-3.5" />
          )}
        </button>
        <button
          type="button"
          title={t('containers.rename')}
          aria-label={`${t('containers.rename')} ${displayName}`}
          onClick={onStartEdit}
          className="btn-ghost w-7 h-7 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100"
        >
          <Pencil className="w-3.5 h-3.5" />
        </button>
        {canDelete &&
          (confirmDelete ? (
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onClick={onConfirmDelete}
                className="px-2 py-1 rounded-r-md bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold hover:opacity-90"
              >
                {t('common.delete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-1.5 py-1 rounded-r-md bg-[var(--aether-tonal-surface)] text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              aria-label={`${t('common.delete')} ${displayName}`}
              onClick={onRequestDelete}
              className="btn-ghost w-7 h-7 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          ))}
      </div>
    </div>
  );
};
