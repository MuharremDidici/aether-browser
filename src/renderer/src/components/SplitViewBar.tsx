import React from 'react';
import { ArrowLeftRight, Columns2, X } from 'lucide-react';
import { useApi, useTabsCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { getDisplayTabTitle } from '../utils/format';

export const SplitViewBar: React.FC = React.memo(() => {
  const api = useApi();
  const { splitView, tabs } = useTabsCore();
  const { t } = useI18n();

  if (!splitView.enabled) return null;

  const leftTab = tabs.find((t) => t.id === splitView.leftTabId);
  const rightTab = tabs.find((t) => t.id === splitView.rightTabId);
  const leftTitle = leftTab ? getDisplayTabTitle(leftTab, t) : '—';
  const rightTitle = rightTab ? getDisplayTabTitle(rightTab, t) : '—';

  return (
    <div className="px-2 pt-1 shrink-0">
      <div className="flex flex-wrap sm:flex-nowrap items-center justify-between gap-x-2 gap-y-1 min-h-8 py-1 px-2.5 rounded-xl bg-chrome-surface border border-chrome text-[11.5px] surface-specular overflow-hidden">
        <div className="flex items-center gap-1.5 flex-1 min-w-0">
          <span className="inline-flex items-center justify-center w-5 h-5 rounded-md bg-accent-soft text-accent shrink-0">
            <Columns2 className="w-3 h-3" />
          </span>
          <button
            type="button"
            aria-pressed={splitView.activePane === 'left'}
            onClick={() => api.splitView.setActivePane('left')}
            title={`${t('split.left')}: ${leftTitle}`}
            className={`min-w-0 flex-1 max-w-[210px] px-2 py-0.5 rounded-lg truncate border transition-colors text-left ${
              splitView.activePane === 'left'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold shadow-sm'
                : 'bg-chrome-bg border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            {t('split.left')}: {leftTitle}
          </button>
          <button
            type="button"
            onClick={() => api.splitView.swap()}
            aria-label={t('split.swap')}
            title={t('split.swap')}
            className="btn-ghost w-6 h-6 text-chrome-secondary hover:text-chrome shrink-0"
          >
            <ArrowLeftRight className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-pressed={splitView.activePane === 'right'}
            onClick={() => api.splitView.setActivePane('right')}
            title={`${t('split.right')}: ${rightTitle}`}
            className={`min-w-0 flex-1 max-w-[210px] px-2 py-0.5 rounded-lg truncate border transition-colors text-left ${
              splitView.activePane === 'right'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold shadow-sm'
                : 'bg-chrome-bg border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            {t('split.right')}: {rightTitle}
          </button>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <span className="hidden md:inline text-[11px] text-chrome-muted mr-0.5">{t('split.ratio')}</span>
          <div className="inline-flex items-center rounded-lg bg-chrome-bg border border-chrome p-0.5">
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                aria-pressed={Math.abs(splitView.ratio - r) < 0.05}
                onClick={() => api.splitView.setRatio(r)}
                className={`px-1.5 sm:px-2 py-0.5 rounded-md text-[10.5px] tabular-nums transition-colors ${
                  Math.abs(splitView.ratio - r) < 0.05
                    ? 'bg-accent-soft text-accent font-semibold'
                    : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                {Math.round(r * 100)}/{Math.round((1 - r) * 100)}
              </button>
            ))}
          </div>
          <button
            type="button"
            aria-label={t('split.exit')}
            title={t('split.exit')}
            onClick={() => api.splitView.disable()}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span className="hidden sm:inline font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>
    </div>
  );
});
