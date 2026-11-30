import React, { useState } from 'react';
import { Trash2, X } from 'lucide-react';
import { useBrowser } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';

export const ClearDataModal: React.FC = () => {
  const { clearDataModalOpen, setClearDataModalOpen, showToast } = useBrowser();
  const { t } = useI18n();
  const [range, setRange] = useState<'hour' | 'day' | 'week' | 'all'>('day');
  const [clearHistory, setClearHistory] = useState(true);
  const [clearCache, setClearCache] = useState(true);
  const [clearCookies, setClearCookies] = useState(false);

  if (!clearDataModalOpen) return null;

  const handleClear = async () => {
    await aetherExtras.clearBrowsingData({
      range,
      history: clearHistory,
      cache: clearCache,
      cookies: clearCookies,
    });
    setClearDataModalOpen(false);
    showToast(t('settings.clearDataTitle'), 'success');
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60"
      onClick={() => setClearDataModalOpen(false)}
    >
      <div
        className="w-full max-w-sm mx-4 rounded-2xl bg-chrome-surface border border-chrome shadow-2xl p-5 space-y-4"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <h2 className="text-[15px] font-bold flex items-center gap-2">
            <Trash2 className="w-4 h-4 text-rose-400" />
            {t('settings.clearDataTitle')}
          </h2>
          <button
            type="button"
            onClick={() => setClearDataModalOpen(false)}
            className="p-1 rounded hover:bg-chrome-hover"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="space-y-2.5 text-[12px]">
          <select
            value={range}
            onChange={(e) => setRange(e.target.value as typeof range)}
            className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome outline-none"
          >
            <option value="hour">{t('history.lastHour')}</option>
            <option value="day">{t('history.last24Hours')}</option>
            <option value="week">{t('history.lastWeek')}</option>
            <option value="all">{t('history.allTime')}</option>
          </select>

          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearHistory}
              onChange={(e) => setClearHistory(e.target.checked)}
            />
            {t('menu.history')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearCache}
              onChange={(e) => setClearCache(e.target.checked)}
            />
            {t('history.clearCache')}
          </label>
          <label className="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              checked={clearCookies}
              onChange={(e) => setClearCookies(e.target.checked)}
            />
            {t('history.clearCookies')}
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
            onClick={handleClear}
            className="px-3.5 py-1.5 rounded-lg bg-rose-600 text-white text-[12px] font-semibold hover:bg-rose-500"
          >
            {t('settings.clearDataBtn')}
          </button>
        </div>
      </div>
    </div>
  );
};
