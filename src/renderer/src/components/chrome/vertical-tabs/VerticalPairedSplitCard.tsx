import React from 'react';
import { SplitSquareHorizontal, X } from 'lucide-react';
import type { SplitViewState, Tab } from '@shared/types';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { isSplitViewShowingForTab } from '../../../utils/splitView';
import { SiteFavicon } from '../SiteFavicon';

interface VerticalPairedSplitCardProps {
  tabs: Tab[];
  splitView: SplitViewState;
  activeWorkspaceId: string;
  activeTabId: string | null;
}

export const VerticalPairedSplitCard: React.FC<VerticalPairedSplitCardProps> = React.memo(
  ({ tabs, splitView, activeWorkspaceId, activeTabId }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();

    if (!splitView.enabled) return null;
    const leftTab = tabs.find((x) => x.id === splitView.leftTabId);
    const rightTab = tabs.find((x) => x.id === splitView.rightTabId);
    if (
      !leftTab ||
      !rightTab ||
      leftTab.workspaceId !== activeWorkspaceId ||
      rightTab.workspaceId !== activeWorkspaceId
    ) {
      return null;
    }
    const isSplitShowing = isSplitViewShowingForTab(splitView, activeTabId);

    return (
      <div className="mb-2 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5">
        <div className="flex items-center justify-between gap-1.5 text-[11px]">
          <span className="inline-flex items-center gap-1 font-semibold text-chrome truncate">
            <SplitSquareHorizontal className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
            <span className="truncate">{t('shell.pairedSplitTitle')}</span>
          </span>
          <div className="flex items-center gap-1 shrink-0">
            <span
              className={`px-1.5 py-0.5 rounded font-semibold shrink-0 ${
                isSplitShowing
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted'
              }`}
            >
              {isSplitShowing ? t('shell.pairedSplitActive') : t('split.pairedPaused')}
            </span>
            <button
              type="button"
              aria-label={t('split.exit')}
              title={t('split.exit')}
              onClick={() =>
                void api.splitView
                  .disable()
                  .catch(() => showToast(t('common.actionFailed'), 'error'))
              }
              className="btn-ghost w-5 h-5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] shrink-0"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        </div>
        <div className="space-y-1">
          {[leftTab, rightTab].map((paneTab) => (
            <button
              key={paneTab.id}
              type="button"
              onClick={() => void api.tabs.activate(paneTab.id)}
              className={`w-full flex items-center gap-1.5 px-1.5 py-1 rounded-md text-[11px] text-left transition-colors ${
                paneTab.id === activeTabId
                  ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome font-medium shadow-sm'
                  : 'text-chrome-secondary hover:bg-chrome-hover/60'
              }`}
            >
              <SiteFavicon
                src={paneTab.favicon}
                className="w-3 h-3 rounded-sm object-contain shrink-0"
              />
              <span className="truncate flex-1">{paneTab.title || paneTab.url}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }
);
VerticalPairedSplitCard.displayName = 'VerticalPairedSplitCard';
