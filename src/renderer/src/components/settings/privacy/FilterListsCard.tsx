import React from 'react';
import { Plus, RefreshCw, X } from 'lucide-react';
import type { FilterListInfo, FilterListsStatus } from '@shared/types';
import { useI18n } from '../../../i18n';
import { formatDate, formatNumber } from '../../../utils/format';
import { normalizeTimestampMs } from '../../vault/vaultUtils';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

interface FilterListsCardProps {
  filterStatus: FilterListsStatus | null;
  disabledFilterLists: string[];
  customFilterUrls: string[];
  customFilterUrlInput: string;
  updatingLists: boolean;
  pendingListIds: Record<string, boolean>;
  customFilterBusy: boolean;
  onCustomFilterUrlInputChange: (value: string) => void;
  onUpdateLists: () => Promise<void>;
  onToggleList: (fl: FilterListInfo, enabled: boolean) => Promise<void>;
  onAddCustomUrl: (e: React.FormEvent) => Promise<void>;
  onRemoveCustomUrl: (url: string) => Promise<void>;
}

export const FilterListsCard: React.FC<FilterListsCardProps> = ({
  filterStatus,
  disabledFilterLists,
  customFilterUrls,
  customFilterUrlInput,
  updatingLists,
  pendingListIds,
  customFilterBusy,
  onCustomFilterUrlInputChange,
  onUpdateLists,
  onToggleList,
  onAddCustomUrl,
  onRemoveCustomUrl,
}) => {
  const { t, lang } = useI18n();

  return (
    <SettingCard title={t('filters.title')}>
      <div className="flex flex-wrap items-center justify-between gap-2 pb-1">
        <span className="font-mono text-caption font-semibold text-[var(--aether-tonal-teal)] tabular-nums">
          {filterStatus
            ? t('filters.rulesActive', { count: formatNumber(filterStatus.totalRules, lang) })
            : '—'}
        </span>
        <button
          type="button"
          disabled={updatingLists}
          onClick={() => void onUpdateLists()}
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-50"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${updatingLists ? 'animate-spin motion-reduce:animate-none' : ''}`} />
          {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
        </button>
      </div>
      {filterStatus && filterStatus.lists.length > 0 && (
        <div className="divide-y divide-[var(--aether-border)] rounded-ae-lg bg-tonal-tile shadow-ae-rest overflow-hidden">
          {filterStatus.lists.map((fl) => {
            const isEnabled = fl.enabled ?? !disabledFilterLists.includes(fl.id);
            const updatedMs = normalizeTimestampMs(fl.updatedAt);
            return (
              <div
                key={fl.id}
                className="flex items-center justify-between gap-2 px-3.5 py-2.5 text-caption"
              >
                <div className="min-w-0 flex-1">
                  <div className={`font-medium truncate ${isEnabled ? '' : 'opacity-50'}`}>
                    {fl.name}
                  </div>
                  <div className="text-micro font-mono text-chrome-muted tabular-nums">
                    {fl.ruleCount > 0 ? formatNumber(fl.ruleCount, lang) : t('common.active')}
                    {updatedMs > 0 ? ` · ${formatDate(updatedMs, lang)}` : ''}
                  </div>
                </div>
                <ToggleSwitch
                  size="sm"
                  disabled={Boolean(pendingListIds[fl.id])}
                  ariaLabel={fl.name}
                  checked={isEnabled}
                  onChange={(v) => void onToggleList(fl, v)}
                />
              </div>
            );
          })}
        </div>
      )}

      <form
        onSubmit={(e) => void onAddCustomUrl(e)}
        className="pt-2 space-y-2 border-t border-[var(--aether-border)]"
      >
        <label
          htmlFor="settings-custom-filter-url"
          className="block text-micro font-medium text-chrome-muted"
        >
          {t('filters.customListUrlLabel')}
        </label>
        <div className="flex gap-2">
          <input
            id="settings-custom-filter-url"
            aria-label={t('filters.customListUrlLabel')}
            value={customFilterUrlInput}
            onChange={(e) => onCustomFilterUrlInputChange(e.target.value)}
            disabled={customFilterBusy}
            placeholder={t('filters.customListPlaceholder')}
            className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          />
          <button
            type="submit"
            disabled={customFilterBusy}
            className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold shrink-0 disabled:opacity-50"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('common.add')}
          </button>
        </div>
        {customFilterUrls.length > 0 && (
          <div className="space-y-1.5">
            {customFilterUrls.map((url) => (
              <div
                key={url}
                className="flex items-center justify-between gap-2 px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
              >
                <span className="truncate">{url}</span>
                <button
                  type="button"
                  disabled={customFilterBusy}
                  aria-label={`${t('common.delete')} ${url}`}
                  onClick={() => void onRemoveCustomUrl(url)}
                  className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0 disabled:opacity-50"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
            ))}
          </div>
        )}
      </form>
    </SettingCard>
  );
};
