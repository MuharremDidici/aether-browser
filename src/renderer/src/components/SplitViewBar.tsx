import React from 'react';
import { ArrowLeftRight, Columns2, X } from 'lucide-react';
import { useSettings, useTabsCore } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const SplitViewBar: React.FC = React.memo(() => {
  const { api } = useSettings();
  const { splitView, tabs } = useTabsCore();
  const { t } = useI18n();

  if (!splitView.enabled) return null;

  const leftTab = tabs.find((t) => t.id === splitView.leftTabId);
  const rightTab = tabs.find((t) => t.id === splitView.rightTabId);

  return (
    <div className="px-2 pt-1 shrink-0">
      <div className="flex items-center justify-between h-8 px-2.5 rounded-xl bg-chrome-surface border border-chrome text-[11.5px] surface-specular">
        <div className="flex items-center gap-1.5 min-w-0">
          <span className="inline-flex items-center justify-center w-5 h-5 rounded-md bg-accent-soft text-accent shrink-0">
            <Columns2 className="w-3 h-3" />
          </span>
          <button
            type="button"
            onClick={() => api.splitView.setActivePane('left')}
            className={`px-2.5 py-0.5 rounded-lg truncate max-w-[210px] border transition-colors ${
              splitView.activePane === 'left'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold shadow-sm'
                : 'bg-chrome-bg border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            {t('split.left')}: {leftTab?.title || '—'}
          </button>
          <button
            type="button"
            onClick={() => api.splitView.swap()}
            aria-label={t('split.swap')}
            title={t('split.swap')}
            className="btn-ghost w-6 h-6 text-chrome-secondary hover:text-chrome"
          >
            <ArrowLeftRight className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => api.splitView.setActivePane('right')}
            className={`px-2.5 py-0.5 rounded-lg truncate max-w-[210px] border transition-colors ${
              splitView.activePane === 'right'
                ? 'bg-accent text-[var(--aether-accent-fg)] border-transparent font-semibold shadow-sm'
                : 'bg-chrome-bg border-chrome text-chrome-secondary hover:bg-chrome-hover hover:text-chrome'
            }`}
          >
            {t('split.right')}: {rightTab?.title || '—'}
          </button>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          <span className="hidden sm:inline text-[11px] text-chrome-muted mr-0.5">{t('split.ratio')}</span>
          <div className="inline-flex items-center rounded-lg bg-chrome-bg border border-chrome p-0.5">
            {[0.35, 0.5, 0.65].map((r) => (
              <button
                key={r}
                type="button"
                onClick={() => api.splitView.setRatio(r)}
                className={`px-2 py-0.5 rounded-md text-[10.5px] tabular-nums transition-colors ${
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
            onClick={() => api.splitView.disable()}
            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
            <span className="font-medium">{t('split.exit')}</span>
          </button>
        </div>
      </div>
    </div>
  );
});
