import React, { useCallback, useRef, useState } from 'react';
import { Fingerprint, Lock, Settings, ShieldCheck, VenetianMask } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { useApi, useSidebarState, useTabsList, useToast } from '../store/useBrowserStore';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { useI18n } from '../i18n';
import { getLocalizedWorkspaceName } from './TabItem';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';

import { logIgnoredError } from '../utils/logIgnoredError';

export interface LockedSpaceGateProps {
  workspace?: Workspace | null;
  onUnlocked?: () => void;
}

export const LockedSpaceGate: React.FC<LockedSpaceGateProps> = ({
  workspace: workspaceProp,
  onUnlocked,
}) => {
  const api = useApi();
  const { activeWorkspace, workspaces, lockedWorkspaceIds } = useTabsList();
  const { sidebarPanel, setSidebarPanel } = useSidebarState();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [unlocking, setUnlocking] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);

  const ws = workspaceProp !== undefined ? workspaceProp : activeWorkspace;
  const isLocked = Boolean(
    ws && (ws.lockedByBiometric || lockedWorkspaceIds?.includes(ws.id))
  );

  const trapActive = Boolean(ws && isLocked && sidebarPanel !== 'settings');
  // Relax focus trap only while the user opened the Settings sidebar escape hatch; block Escape leak while locked.
  useFocusTrap(trapActive, dialogRef, { escapeDisabled: true });
  useModalInert(trapActive, dialogRef);

  const handleUnlock = useCallback(async () => {
    if (!ws || unlocking) return;
    setUnlocking(true);
    try {
      const res = await api.workspaces.unlock?.(ws.id);
      if (res?.ok && !res.locked) {
        onUnlocked?.();
      } else {
        const outcome = (res?.outcome ?? '').toLowerCase();
        const messageKey =
          outcome === 'cancelled' || outcome === 'canceled'
            ? 'spaces.unlockCancelled'
            : outcome === 'locked-out' || outcome === 'locked_out' || outcome === 'lockout'
              ? 'spaces.unlockLockedOut'
              : outcome === 'unavailable' || outcome === 'vault-password-unavailable'
                ? 'spaces.unlockUnavailable'
                : 'common.actionFailed';
        showToast(t(messageKey), 'error');
      }
    } catch (err) {
      logIgnoredError('LockedSpaceGate.unlock', err);
      showToast(t('spaces.unlockUnavailable'), 'error');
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
      aria-modal={trapActive ? true : false}
      aria-label={t('spaces.lockedTitle')}
      tabIndex={-1}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      onKeyDown={(e) => {
        if (trapActive && e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
        }
      }}
      className="absolute inset-0 z-chromeOverlay flex items-center justify-center p-6 bg-chrome-bg/95 focus-visible:outline-none"
    >
      <div className="w-full max-w-sm rounded-ae-xl bg-tonal-surface-low border border-chrome shadow-ae-modal p-6 text-center space-y-4">
        <div className="mx-auto w-12 h-12 rounded-ae-xl flex items-center justify-center bg-tonal-surface border border-chrome relative">
          <Lock className="w-5 h-5 text-accent" />
          <span
            aria-hidden="true"
            className="absolute -bottom-1 -end-1 w-3.5 h-3.5 rounded-full border-2 border-tonal-surface-low"
            style={{ backgroundColor: wsColor }}
          />
        </div>

        <div className="space-y-1">
          <div className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-surface text-micro font-semibold text-chrome-secondary">
            <ShieldCheck className="w-3 h-3 text-accent" />
            <span>{displayName}</span>
          </div>
          <h2 className="text-title font-semibold text-chrome">{t('spaces.lockedTitle')}</h2>
          <p className="text-caption text-chrome-muted leading-relaxed">
            {t('spaces.lockedDesc')}
          </p>
        </div>

        <div className="flex flex-col gap-2 pt-1">
          <button
            type="button"
            disabled={unlocking}
            onClick={() => void handleUnlock()}
            className="inline-flex items-center justify-center gap-2 w-full py-2 px-4 rounded-ae-xl bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:opacity-95 disabled:opacity-50"
          >
            <Fingerprint className="w-4 h-4" />
            <span>{t('spaces.biometricUnlock')}</span>
          </button>
          {fallbackUnlockedWs ? (
            <button
              type="button"
              disabled={unlocking}
              onClick={() =>
                fireAndForgetIpc(api.workspaces.switch(fallbackUnlockedWs.id), {
                  label: 'LockedSpaceGate.switchWorkspace',
                  notify: (msg, tone) => showToast(msg, tone),
                  errorMessage: t('common.actionFailed'),
                })
              }
              className="aether-btn-secondary w-full py-1.5 px-3 rounded-ae-xl text-caption"
            >
              {getLocalizedWorkspaceName(fallbackUnlockedWs, t)}
            </button>
          ) : (
            <div className="grid grid-cols-2 gap-2 pt-1 border-t border-chrome">
              <button
                type="button"
                disabled={unlocking}
                onClick={() => setSidebarPanel('settings')}
                className="aether-btn-secondary py-1.5 px-2.5 rounded-ae-xl text-caption"
              >
                <Settings className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate">{t('settings.title')}</span>
              </button>
              <button
                type="button"
                disabled={unlocking}
                onClick={() =>
                  fireAndForgetIpc(api.window.newWindow({ isPrivate: true }), {
                    label: 'LockedSpaceGate.newPrivateWindow',
                    notify: (msg, tone) => showToast(msg, tone),
                    errorMessage: t('common.actionFailed'),
                  })
                }
                className="aether-btn-secondary py-1.5 px-2.5 rounded-ae-xl text-caption"
              >
                <VenetianMask className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate">{t('private.newWindow')}</span>
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};

LockedSpaceGate.displayName = 'LockedSpaceGate';
