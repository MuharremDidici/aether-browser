import React, { useCallback, useRef, useState } from 'react';
import { Fingerprint, Lock, ShieldCheck } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { useApi, useTabsCore, useToast } from '../store/useBrowserStore';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useI18n } from '../i18n';
import { getLocalizedWorkspaceName } from './TabItem';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';

export interface LockedSpaceGateProps {
  workspace?: Workspace | null;
  onUnlocked?: () => void;
}

export const LockedSpaceGate: React.FC<LockedSpaceGateProps> = ({
  workspace: workspaceProp,
  onUnlocked,
}) => {
  const api = useApi();
  const { activeWorkspace, workspaces, lockedWorkspaceIds } = useTabsCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [unlocking, setUnlocking] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);

  const ws = workspaceProp !== undefined ? workspaceProp : activeWorkspace;
  const isLocked = Boolean(
    ws && (ws.lockedByBiometric || lockedWorkspaceIds?.includes(ws.id))
  );

  useFocusTrap(Boolean(ws && isLocked), dialogRef);

  const handleUnlock = useCallback(async () => {
    if (!ws || unlocking) return;
    setUnlocking(true);
    try {
      const res = await api.workspaces.unlock?.(ws.id);
      if (res?.ok && !res.locked) {
        onUnlocked?.();
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setUnlocking(false);
    }
  }, [ws, unlocking, api, onUnlocked, showToast, t]);

  if (!ws || !isLocked) return null;

  const displayName = getLocalizedWorkspaceName(ws, t);
  const wsColor = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);
  const fallbackUnlockedWs = workspaces.find(
    (other) =>
      other.id !== ws.id &&
      !other.lockedByBiometric &&
      !lockedWorkspaceIds?.includes(other.id)
  );

  return (
    <div
      ref={dialogRef}
      role="dialog"
      aria-modal="true"
      aria-label={t('spaces.lockedTitle')}
      tabIndex={-1}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      className="absolute inset-0 z-30 flex items-center justify-center p-6 bg-chrome-bg/95 focus-visible:outline-none"
    >
      <div className="w-full max-w-sm rounded-r-xl bg-[var(--aether-tonal-surface-low)] border border-chrome shadow-[var(--aether-shadow-modal)] p-6 text-center space-y-4">
        <div className="mx-auto w-12 h-12 rounded-r-xl flex items-center justify-center bg-[var(--aether-tonal-surface)] border border-chrome relative">
          <Lock className="w-5 h-5 text-accent" />
          <span
            aria-hidden="true"
            className="absolute -bottom-1 -end-1 w-3.5 h-3.5 rounded-full border-2 border-[var(--aether-tonal-surface-low)]"
            style={{ backgroundColor: wsColor }}
          />
        </div>

        <div className="space-y-1">
          <div className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] text-[11px] font-semibold text-chrome-secondary">
            <ShieldCheck className="w-3 h-3 text-accent" />
            <span>{displayName}</span>
          </div>
          <h2 className="text-[16px] font-semibold text-chrome">{t('spaces.lockedTitle')}</h2>
          <p className="text-[12px] text-chrome-muted leading-relaxed">
            {t('spaces.lockedDesc')}
          </p>
        </div>

        <div className="flex flex-col gap-2 pt-1">
          <button
            type="button"
            disabled={unlocking}
            onClick={() => void handleUnlock()}
            className="inline-flex items-center justify-center gap-2 w-full py-2 px-4 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Fingerprint className="w-4 h-4" />
            <span>{t('spaces.biometricUnlock')}</span>
          </button>
          {fallbackUnlockedWs && (
            <button
              type="button"
              disabled={unlocking}
              onClick={() => void api.workspaces.switch(fallbackUnlockedWs.id)}
              className="aether-btn-secondary w-full py-1.5 px-3 rounded-xl text-[12px]"
            >
              {getLocalizedWorkspaceName(fallbackUnlockedWs, t)}
            </button>
          )}
        </div>
      </div>
    </div>
  );
};

LockedSpaceGate.displayName = 'LockedSpaceGate';
