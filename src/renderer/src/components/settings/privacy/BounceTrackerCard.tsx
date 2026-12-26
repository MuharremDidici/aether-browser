import React, { useCallback, useEffect, useState } from 'react';
import { Plus, Shield, Trash2, X } from 'lucide-react';
import type { BounceTrackerStatus } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { tl, useI18n } from '../../../i18n';
import { formatNumber } from '../../../utils/format';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { SettingCard } from '../SettingsPrimitives';

export const BounceTrackerCard: React.FC<{ onSettingSaved?: () => void }> = ({ onSettingSaved }) => {
  const api = useApi();
  const { showToast } = useToast();
  const { t, lang } = useI18n();
  const [status, setStatus] = useState<BounceTrackerStatus | null>(null);
  const [originInput, setOriginInput] = useState('');
  const [busy, setBusy] = useState(false);

  const loadStatus = useCallback(async () => {
    if (typeof api.security.getBounceStatus !== 'function') return;
    try {
      const next = await api.security.getBounceStatus();
      setStatus(next);
    } catch (err) {
      logIgnoredError('BounceTrackerCard.loadStatus', err);
    }
  }, [api]);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  if (typeof api.security.getBounceStatus !== 'function') return null;

  const handlePurge = async () => {
    if (busy || typeof api.security.purgeBounceTrackers !== 'function') return;
    setBusy(true);
    try {
      const res = await api.security.purgeBounceTrackers();
      setStatus(res.status);
      showToast(
        tl(t, 'privacy.bouncePurgedToast', `Purged ${res.count} bounce tracker(s)`, {
          count: res.count,
        }),
        'shield'
      );
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleAddProtected = async (e: React.FormEvent) => {
    e.preventDefault();
    const raw = originInput.trim();
    if (!raw || busy || typeof api.security.addBounceProtectedOrigin !== 'function') return;
    setBusy(true);
    try {
      const next = await api.security.addBounceProtectedOrigin(raw);
      setStatus(next);
      setOriginInput('');
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveProtected = async (origin: string) => {
    if (busy || typeof api.security.removeBounceProtectedOrigin !== 'function') return;
    setBusy(true);
    try {
      const res = await api.security.removeBounceProtectedOrigin(origin);
      setStatus(res.status);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingCard
      title={tl(t, 'privacy.bounceTitle', 'Bounce Tracker Protection')}
      description={tl(
        t,
        'privacy.bounceDesc',
        'Detects and clears cookies/storage from redirect tracking domains without breaking protected sign-in origins.'
      )}
      headerAction={
        <button
          type="button"
          disabled={busy || typeof api.security.purgeBounceTrackers !== 'function'}
          onClick={() => void handlePurge()}
          className="aether-btn-secondary px-3 py-1.5 text-caption shrink-0"
        >
          <Trash2 className="w-3.5 h-3.5" />
          {tl(t, 'privacy.bouncePurgeBtn', 'Purge Trackers')}
        </button>
      }
    >
      <div className="grid grid-cols-3 gap-2 text-center">
        <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <div className="font-mono font-bold tabular-nums text-caption text-chrome">
            {formatNumber(status?.pendingCount ?? 0, lang)}
          </div>
          <div className="text-caption text-chrome-muted">
            {tl(t, 'privacy.bouncePending', 'Pending')}
          </div>
        </div>
        <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <div className="font-mono font-bold tabular-nums text-caption text-chrome">
            {formatNumber(status?.totalFlagged ?? 0, lang)}
          </div>
          <div className="text-caption text-chrome-muted">
            {tl(t, 'privacy.bounceFlagged', 'Flagged')}
          </div>
        </div>
        <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <div className="font-mono font-bold tabular-nums text-caption text-[var(--aether-tonal-teal)]">
            {formatNumber(status?.totalPurged ?? 0, lang)}
          </div>
          <div className="text-caption text-chrome-muted">
            {tl(t, 'privacy.bouncePurged', 'Purged')}
          </div>
        </div>
      </div>

      <form onSubmit={(e) => void handleAddProtected(e)} className="flex gap-2 pt-1">
        <input
          aria-label={tl(t, 'privacy.bounceProtectedLabel', 'Protected origin')}
          value={originInput}
          onChange={(e) => setOriginInput(e.target.value)}
          placeholder="https://sso.example.com"
          className="aether-input flex-1 min-w-0 text-caption font-mono"
        />
        <button type="submit" disabled={busy || !originInput.trim()} className="aether-btn-primary shrink-0">
          <Plus className="w-3.5 h-3.5" />
          {t('common.add')}
        </button>
      </form>

      {(status?.protectedOrigins?.length ?? 0) === 0 ? (
        <p className="text-caption text-chrome-muted">
          {tl(t, 'privacy.bounceProtectedEmpty', 'No protected origins configured.')}
        </p>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          {status?.protectedOrigins.map((origin) => (
            <span
              key={origin}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
            >
              <Shield className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
              <span>{origin}</span>
              <button
                type="button"
                aria-label={`${t('common.delete')} ${origin}`}
                onClick={() => void handleRemoveProtected(origin)}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            </span>
          ))}
        </div>
      )}
    </SettingCard>
  );
};
