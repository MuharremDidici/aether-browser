import React, { useState } from 'react';
import { Loader2, Trash2 } from 'lucide-react';
import { useApi, useOverlayCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { Checkbox } from './Checkbox';
import { ModalShell } from './ModalShell';

export const ClearDataModal: React.FC = () => {
  const api = useApi();
  const { clearDataModalOpen, setClearDataModalOpen } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [range, setRange] = useState<'hour' | 'day' | 'week' | 'all'>('day');
  const [clearHistory, setClearHistory] = useState(true);
  const [clearCache, setClearCache] = useState(true);
  const [clearCookies, setClearCookies] = useState(false);
  const [clearDownloads, setClearDownloads] = useState(false);
  const [clearClosedTabs, setClearClosedTabs] = useState(true);
  const [busy, setBusy] = useState(false);

  if (!clearDataModalOpen) return null;

  const hasAnySelected =
    clearHistory || clearCache || clearCookies || clearDownloads || clearClosedTabs;

  const handleClear = async () => {
    if (!hasAnySelected || busy) return;
    setBusy(true);
    try {
      await api.security.clearBrowsingData({
        range,
        history: clearHistory,
        cache: clearCache,
        cookies: clearCookies,
        downloads: clearDownloads,
        closedTabs: clearClosedTabs,
      });
      setClearDataModalOpen(false);
      showToast(t('panic.doneToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <ModalShell
      isOpen={clearDataModalOpen}
      onClose={() => {
        if (!busy) setClearDataModalOpen(false);
      }}
      closeDisabled={busy}
      ariaLabel={t('settings.clearDataTitle')}
      maxWidthClassName="max-w-sm"
      scrim
      closeLabel={t('common.close')}
      icon={<Trash2 className="w-4 h-4 text-[var(--aether-danger-fg)]" />}
      title={t('settings.clearDataTitle')}
    >
      <div className="p-5 space-y-4">
        <div className="space-y-3 text-[12px]">
          <label className="block space-y-1.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-3.5 shadow-[var(--aether-shadow-rest)]">
            <span className="text-[11px] font-mono font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
              {t('history.timeRange')}
            </span>
            <select
              value={range}
              onChange={(e) => setRange(e.target.value as typeof range)}
              className="w-full px-3 py-2 rounded-[10px] bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            >
              <option value="hour">{t('history.lastHour')}</option>
              <option value="day">{t('history.last24Hours')}</option>
              <option value="week">{t('history.lastWeek')}</option>
              <option value="all">{t('history.allTime')}</option>
            </select>
          </label>

          <div className="space-y-2.5 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] p-3.5 shadow-[var(--aether-shadow-rest)]">
            <Checkbox
              checked={clearHistory}
              onChange={setClearHistory}
              label={t('menu.history')}
            />
            <Checkbox
              checked={clearCache}
              onChange={setClearCache}
              label={t('history.clearCache')}
            />
            <Checkbox
              checked={clearCookies}
              onChange={setClearCookies}
              label={t('history.clearCookies')}
            />
            <Checkbox
              checked={clearDownloads}
              onChange={setClearDownloads}
              label={t('menu.downloads')}
            />
            <Checkbox
              checked={clearClosedTabs}
              onChange={setClearClosedTabs}
              label={t('tabs.recentlyClosed')}
            />
          </div>
        </div>

        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            disabled={busy}
            onClick={() => setClearDataModalOpen(false)}
            className="px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)] transition-colors disabled:opacity-50"
          >
            {t('common.cancel')}
          </button>
          <button
            type="button"
            disabled={!hasAnySelected || busy}
            onClick={() => void handleClear()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold hover:opacity-90 transition-opacity disabled:opacity-40"
          >
            {busy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            <span>{t('settings.clearDataBtn')}</span>
          </button>
        </div>
      </div>
    </ModalShell>
  );
};
