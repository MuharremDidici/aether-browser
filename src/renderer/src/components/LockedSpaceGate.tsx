import React, { useCallback, useState } from 'react';
import { Fingerprint, Lock, Settings, ShieldCheck, VenetianMask } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { useApi, useSidebarState, useToast, useWorkspacesSelector } from '../store/useBrowserStore';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { useI18n } from '../i18n';
import { getLocalizedWorkspaceName } from './TabItem';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { ModalShell } from './ModalShell';
import { Button, ChromeIcon } from './ui';
import { logIgnoredError } from '../utils/logIgnoredError';

const NOOP_CLOSE = () => {};

export interface LockedSpaceGateProps {
  workspace?: Workspace | null;
  onUnlocked?: () => void;
}

export const LockedSpaceGate: React.FC<LockedSpaceGateProps> = ({
  workspace: workspaceProp,
  onUnlocked,
}) => {
  const api = useApi();
  const { activeWorkspace, workspaces, lockedWorkspaceIds } = useWorkspacesSelector();
  const { sidebarPanel, setSidebarPanel } = useSidebarState();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [unlocking, setUnlocking] = useState(false);

  const ws = workspaceProp !== undefined ? workspaceProp : activeWorkspace;
  const isLocked = Boolean(
    ws && (ws.lockedByBiometric || lockedWorkspaceIds?.includes(ws.id))
  );

  // Relax focus trap only while the user opened the Settings sidebar escape hatch; block Escape leak while locked.
  const trapActive = Boolean(ws && isLocked && sidebarPanel !== 'settings');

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

  const gateCardBody = (
    <div className="p-6 text-center space-y-4">
      <div className="mx-auto w-12 h-12 rounded-ae-xl flex items-center justify-center bg-tonal-surface border border-chrome relative">
        <ChromeIcon icon={Lock} size={20} className="text-accent shrink-0" />
        <span
          aria-hidden="true"
          className="absolute -bottom-1 -end-1 w-3.5 h-3.5 rounded-full border-2 border-tonal-surface-low"
          style={{ backgroundColor: wsColor }}
        />
      </div>

      <div className="space-y-1">
        <div className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full bg-tonal-surface text-micro font-semibold text-chrome-secondary">
          <ChromeIcon icon={ShieldCheck} size={12} className="text-accent shrink-0" />
          <span>{displayName}</span>
        </div>
        <h2 className="text-title font-semibold text-chrome">{t('spaces.lockedTitle')}</h2>
        <p className="text-caption text-chrome-muted leading-relaxed">
          {t('spaces.lockedDesc')}
        </p>
      </div>

      <div className="flex flex-col gap-2 pt-1">
        <Button
          variant="primary"
          size="md"
          fullWidth
          disabled={unlocking}
          onClick={() => void handleUnlock()}
          className="rounded-ae-xl"
        >
          <ChromeIcon icon={Fingerprint} size={16} />
          <span>{t('spaces.biometricUnlock')}</span>
        </Button>
        {fallbackUnlockedWs ? (
          <Button
            variant="secondary"
            size="sm"
            fullWidth
            disabled={unlocking}
            onClick={() =>
              fireAndForgetIpc(api.workspaces.switch(fallbackUnlockedWs.id), {
                label: 'LockedSpaceGate.switchWorkspace',
                notify: (msg, tone) => showToast(msg, tone),
                errorMessage: t('common.actionFailed'),
              })
            }
            className="rounded-ae-xl"
          >
            {getLocalizedWorkspaceName(fallbackUnlockedWs, t)}
          </Button>
        ) : (
          <div className="grid grid-cols-2 gap-2 pt-1 border-t border-chrome">
            <Button
              variant="secondary"
              size="sm"
              disabled={unlocking}
              onClick={() => setSidebarPanel('settings')}
              className="rounded-ae-xl"
            >
              <ChromeIcon icon={Settings} size={14} />
              <span className="truncate">{t('settings.title')}</span>
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={unlocking}
              onClick={() =>
                fireAndForgetIpc(api.window.newWindow({ isPrivate: true }), {
                  label: 'LockedSpaceGate.newPrivateWindow',
                  notify: (msg, tone) => showToast(msg, tone),
                  errorMessage: t('common.actionFailed'),
                })
              }
              className="rounded-ae-xl"
            >
              <ChromeIcon icon={VenetianMask} size={14} />
              <span className="truncate">{t('private.newWindow')}</span>
            </Button>
          </div>
        )}
      </div>
    </div>
  );

  if (!trapActive) {
    return (
      <div
        role="region"
        aria-label={t('spaces.lockedTitle')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="absolute inset-0 z-chromeOverlay flex items-center justify-center p-6 bg-chrome-bg/95"
      >
        <div className="w-full max-w-sm rounded-ae-xl bg-tonal-surface-low border border-chrome shadow-ae-modal">
          {gateCardBody}
        </div>
      </div>
    );
  }

  return (
    <div
      className="contents"
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          e.stopPropagation();
        }
      }}
    >
      <ModalShell
        isOpen={true}
        onClose={NOOP_CLOSE}
        closeDisabled={true}
        scrim={false}
        ariaLabel={t('spaces.lockedTitle')}
        overlayClassName="inset-0 bg-chrome-bg/95 p-6"
        maxWidthClassName="max-w-sm"
        className="rounded-ae-xl"
      >
        {gateCardBody}
      </ModalShell>
    </div>
  );
};

LockedSpaceGate.displayName = 'LockedSpaceGate';
