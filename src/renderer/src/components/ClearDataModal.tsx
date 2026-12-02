import React, { useEffect, useState } from 'react';
import { Trash2, X } from 'lucide-react';
import { useOverlay, useSettings, useTelemetry } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const ClearDataModal: React.FC = () => {
  const { api } = useSettings();
  const { clearDataModalOpen, setClearDataModalOpen, pushModalOverlay, popModalOverlay } =
    useOverlay();
  const { showToast } = useTelemetry();
  const { t } = useI18n();

  const [range, setRange] = useState<'hour' | 'day' | 'week' | 'all'>('day');
  const [clearHistory, setClearHistory] = useState(true);
  const [clearCache, setClearCache] = useState(true);
  const [clearCookies, setClearCookies] = useState(false);
  const [clearDownloads, setClearDownloads] = useState(false);
  const [clearClosedTabs, setClearClosedTabs] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!clearDataModalOpen) return;
    pushModalOverlay();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setClearDataModalOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      popModalOverlay();
    };
  }, [clearDataModalOpen, pushModalOverlay, popModalOverlay, setClearDataModalOpen]);

  if (!clearDataModalOpen) return null;

  const hasAnySelected =
    clearHistory || clearCache || clearCookies || clearDownloads || clearClosedTabs;

  const handleClear = async () => {
    if (!hasAnySelected) return;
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
      showToast(t('settings.clearDataTitle'), 'success');
    } catch {
      showToast(t('settings.clearDataTitle'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center"
      onClick={() => setClearDataModalOpen(false)}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('settings.clearDataTitle')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover w-full max-w-sm mx-4 rounded-2xl bg-chrome-surface border border-chrome p-5 space-y-4"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <h2 className="text-[15px] font-bold flex items-center gap-2">
            <Trash2 className="w-4 h-4 text-rose-400" />
            {t('settings.clearDataTitle')}
          </h2>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setClearDataModalOpen(false)}
            className="p-1 rounded hover:bg-chrome-hover"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="space-y-2.5 text-[12px]">
          <label className="block space-y-1">
            <span className="text-[11px] text-chrome-muted">{t('history.timeRange')}</span>
            <select
              value={range}
              onChange={(e) => setRange(e.target.value as typeof range)}
              className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome outline-none focus:border-accent"
            >
              <option value="hour">{t('history.lastHour')}</option>
              <option value="day">{t('history.last24Hours')}</option>
              <option value="week">{t('history.lastWeek')}</option>
              <option value="all">{t('history.allTime')}</option>
            </select>
          </label>

          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearHistory}
              onChange={(e) => setClearHistory(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            {t('menu.history')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearCache}
              onChange={(e) => setClearCache(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            {t('history.clearCache')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearCookies}
              onChange={(e) => setClearCookies(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            {t('history.clearCookies')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearDownloads}
              onChange={(e) => setClearDownloads(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            {t('menu.downloads')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearClosedTabs}
              onChange={(e) => setClearClosedTabs(e.target.checked)}
              className="accent-[var(--aether-accent)]"
            />
            {t('tabs.recentlyClosed')}
          </label>
        </div>

        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={() => setClearDataModalOpen(false)}
            className="px-3.5 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
          >
            {t('common.cancel')}
          </button>
          <button
            type="button"
            disabled={!hasAnySelected || busy}
            onClick={handleClear}
            className="px-3.5 py-1.5 rounded-lg bg-rose-600 text-white text-[12px] font-semibold hover:bg-rose-500 disabled:opacity-40"
          >
            {t('settings.clearDataBtn')}
          </button>
        </div>
      </div>
    </div>
  );
};
