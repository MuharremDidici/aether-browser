import React, { useCallback, useEffect, useState } from 'react';
import { AlertTriangle, Check, ShieldAlert, X } from 'lucide-react';
import type { CheckpointChallenge } from '@shared/types';
import { useApi, useCapabilities, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { ModalShell } from './ModalShell';
import { logIgnoredError } from '../utils/logIgnoredError';

export interface CheckpointModalProps {
  challenge?: CheckpointChallenge | null;
  onResolved?: () => void;
}

export const CheckpointModal: React.FC<CheckpointModalProps> = ({
  challenge: challengeProp,
  onResolved,
}) => {
  const api = useApi();
  const capabilities = useCapabilities();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [ipcChallenge, setIpcChallenge] = useState<CheckpointChallenge | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (challengeProp !== undefined) return;
    let active = true;
    const unsubCheckpoint = api.on.pilotCheckpoint?.((next) => {
      if (active) setIpcChallenge(next ?? null);
    });
    const unsubStatus = api.on.pilotStatusUpdated?.((status) => {
      if (active) setIpcChallenge(status?.pendingCheckpoint ?? null);
    });
    api.pilot
      ?.getStatus()
      .then((status) => {
        if (active) {
          setIpcChallenge(status?.pendingCheckpoint ?? null);
        }
      })
      .catch((err) => logIgnoredError('CheckpointModal.getStatus', err));
    return () => {
      active = false;
      unsubCheckpoint?.();
      unsubStatus?.();
    };
  }, [api, challengeProp]);

  const activeChallenge = challengeProp !== undefined ? challengeProp : ipcChallenge;

  const handleApprove = useCallback(async () => {
    if (!activeChallenge || busy) return;
    setBusy(true);
    try {
      await api.pilot?.checkpointApprove(activeChallenge.id);
      if (challengeProp === undefined) setIpcChallenge(null);
      onResolved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  }, [activeChallenge, busy, api, challengeProp, onResolved, showToast, t]);

  const handleReject = useCallback(async () => {
    if (!activeChallenge || busy) return;
    setBusy(true);
    try {
      await api.pilot?.checkpointReject(activeChallenge.id);
      if (challengeProp === undefined) setIpcChallenge(null);
      onResolved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  }, [activeChallenge, busy, api, challengeProp, onResolved, showToast, t]);

  if (capabilities.aiPosture === 'pure' || !activeChallenge) {
    return null;
  }

  const isTier3 = activeChallenge.riskTier >= 3;

  return (
    <ModalShell
      isOpen={true}
      onClose={() => void handleReject()}
      role="alertdialog"
      ariaLabel={t('pilot.checkpointTitle')}
      title={t('pilot.checkpointTitle')}
      subtitle={t('pilot.checkpointDesc')}
      closeDisabled={busy}
      maxWidthClassName="max-w-lg"
      scrim={true}
      icon={
        <div
          className={`w-7 h-7 rounded-ae-md flex items-center justify-center ${
            isTier3
              ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
              : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
          }`}
        >
          <ShieldAlert className="w-4 h-4" />
        </div>
      }
      footer={
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleReject()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md border border-[var(--aether-danger-border)] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-caption font-semibold hover:opacity-90 disabled:opacity-45"
          >
            <X className="w-3.5 h-3.5" />
            <span>{t('pilot.checkpointReject')}</span>
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleApprove()}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-45"
          >
            <Check className="w-3.5 h-3.5" />
            <span>{t('pilot.checkpointApprove')}</span>
          </button>
        </div>
      }
    >
      <div className="p-5 space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <span
            className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-micro font-semibold border ${
              isTier3
                ? 'bg-[var(--aether-danger-bg)] border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
                : 'bg-[var(--aether-warning-bg)] border-[var(--aether-warning-border)] text-[var(--aether-warning-fg)]'
            }`}
          >
            <AlertTriangle className="w-3 h-3" />
            {t('pilot.checkpointRiskTier', { tier: activeChallenge.riskTier })}
          </span>
          <span className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-surface)] border border-chrome text-micro font-mono font-semibold text-chrome">
            {activeChallenge.actionKind}
          </span>
        </div>

        <div className="p-3 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5">
          <div className="text-micro font-mono text-chrome-muted break-all">
            {activeChallenge.origin}
          </div>
          {activeChallenge.targetLabel && (
            <div className="text-caption font-semibold text-chrome">
              {activeChallenge.targetLabel}
            </div>
          )}
          <p className="text-caption text-chrome leading-relaxed">
            {activeChallenge.summary}
          </p>
        </div>
      </div>
    </ModalShell>
  );
};

CheckpointModal.displayName = 'CheckpointModal';
