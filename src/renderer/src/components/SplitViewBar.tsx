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
    <div className="flex items-center justify-between h-7 px-3 bg-chrome-elevated border-b border-chrome text-[11px] shrink-0">
      <div className="flex items-center gap-2 min-w-0">
        <Columns2 className="w-3.5 h-3.5 text-accent shrink-0" />
        <button
          type="button"
          onClick={() => api.splitView.setActivePane('left')}
          className={`px-2 py-0.5 rounded truncate max-w-[200px] ${
            splitView.activePane === 'left'
              ? 'bg-accent text-[var(--aether-accent-fg)] font-medium'
              : 'text-chrome-muted hover:bg-chrome-hover'
          }`}
        >
          {t('split.left')}: {leftTab?.title || '—'}
        </button>
        <button
          type="button"
          onClick={() => api.splitView.swap()}
          aria-label={t('split.swap')}
          title={t('split.swap')}
          className="p-1 rounded hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
        >
          <ArrowLeftRight className="w-3 h-3" />
        </button>
        <button
          type="button"
          onClick={() => api.splitView.setActivePane('right')}
          className={`px-2 py-0.5 rounded truncate max-w-[200px] ${
            splitView.activePane === 'right'
              ? 'bg-accent text-[var(--aether-accent-fg)] font-medium'
              : 'text-chrome-muted hover:bg-chrome-hover'
          }`}
        >
          {t('split.right')}: {rightTab?.title || '—'}
        </button>
      </div>

      <div className="flex items-center gap-2 shrink-0">
        <span className="text-chrome-muted">{t('split.ratio')}</span>
        {[0.35, 0.5, 0.65].map((r) => (
          <button
            key={r}
            type="button"
            onClick={() => api.splitView.setRatio(r)}
            className={`px-1.5 py-0.5 rounded ${
              Math.abs(splitView.ratio - r) < 0.05
                ? 'bg-accent-soft text-accent font-semibold'
                : 'text-chrome-muted hover:bg-chrome-hover'
            }`}
          >
            {Math.round(r * 100)}/{Math.round((1 - r) * 100)}
          </button>
        ))}
        <button
          type="button"
          onClick={() => api.splitView.disable()}
          className="flex items-center gap-1 px-2 py-0.5 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-[var(--aether-danger-fg)]"
        >
          <X className="w-3 h-3" />
          {t('split.exit')}
        </button>
      </div>
    </div>
  );
});
