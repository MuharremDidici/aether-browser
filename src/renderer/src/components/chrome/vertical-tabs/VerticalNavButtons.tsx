import React from 'react';
import {
  ArrowLeft,
  ArrowRight,
  PanelLeftClose,
  PanelLeftDashed,
  PanelLeftOpen,
  RotateCw,
  Search,
  X,
} from 'lucide-react';
import type { Tab } from '@shared/types';
import { useApi } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { PrivateModeBadge } from '../PrivateModeBadge';

interface VerticalNavButtonsProps {
  activeTab: Tab | null;
  activeTabId: string | null;
  verticalTabsCollapsed: boolean;
  isClassicVertical: boolean;
  isPrivateMode: boolean;
  filter: string;
  filterOpen: boolean;
  activePopover: string;
  sidebarAutoHide: boolean;
  onToggleFilter: () => void;
  onToggleCollapse: () => void;
  onToggleTabSearch: () => void;
}

export const VerticalNavButtons: React.FC<VerticalNavButtonsProps> = React.memo(
  ({
    activeTab,
    activeTabId,
    verticalTabsCollapsed,
    isClassicVertical,
    isPrivateMode,
    filter,
    filterOpen,
    activePopover,
    sidebarAutoHide,
    onToggleFilter,
    onToggleCollapse,
    onToggleTabSearch,
  }) => {
    const api = useApi();
    const { t } = useI18n();

    return (
      <>
        {!verticalTabsCollapsed && !isClassicVertical && (
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              disabled={!activeTab?.canGoBack}
              onClick={() => {
                if (activeTabId) void api.tabs.goBack(activeTabId);
              }}
              aria-label={t('toolbar.back')}
              title={t('toolbar.back')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              disabled={!activeTab?.canGoForward}
              onClick={() => {
                if (activeTabId) void api.tabs.goForward(activeTabId);
              }}
              aria-label={t('toolbar.forward')}
              title={t('toolbar.forward')}
              className="btn-ghost w-7 h-7 disabled:opacity-35"
            >
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={(e) => {
                if (!activeTabId) return;
                if (activeTab?.isLoading) void api.tabs.stop(activeTabId);
                else void api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
              }}
              aria-label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              title={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              className="btn-ghost w-7 h-7"
            >
              {activeTab?.isLoading ? (
                <X className="w-3.5 h-3.5" />
              ) : (
                <RotateCw className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        )}

        <div
          className={`flex items-center gap-0.5 ${
            verticalTabsCollapsed ? 'w-full flex-col justify-center gap-1' : 'shrink-0'
          }`}
        >
          {!verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.filterTabs')}
              aria-expanded={filterOpen || filter.trim().length > 0}
              title={`${t('tabs.filterTabs')} (Ctrl+Shift+A)`}
              onClick={onToggleFilter}
              className={`btn-ghost w-7 h-7 shrink-0 ${
                filterOpen || filter.trim() ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          )}
          <button
            type="button"
            title={verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')}
            aria-label={
              verticalTabsCollapsed ? t('tabs.expandVertical') : t('tabs.collapseVertical')
            }
            aria-expanded={!verticalTabsCollapsed}
            onClick={onToggleCollapse}
            className="btn-ghost w-7 h-7 shrink-0"
          >
            {verticalTabsCollapsed ? (
              <PanelLeftOpen className="w-4 h-4" />
            ) : (
              <PanelLeftClose className="w-4 h-4" />
            )}
          </button>
          {!verticalTabsCollapsed && (
            <button
              type="button"
              aria-label={t('compact.autoHideSidebar')}
              aria-pressed={sidebarAutoHide}
              title={t('compact.autoHideSidebarDesc')}
              onClick={() => void api.settings.update({ sidebarAutoHide: !sidebarAutoHide })}
              className={`btn-ghost w-7 h-7 shrink-0 ${
                sidebarAutoHide ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <PanelLeftDashed className="w-3.5 h-3.5" />
            </button>
          )}
          {verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.searchTabs')}
              aria-expanded={activePopover === 'tab-search'}
              title={`${t('tabs.searchTabs')} (Ctrl+Shift+A)`}
              onClick={onToggleTabSearch}
              className={`btn-ghost w-7 h-7 shrink-0 ${
                activePopover === 'tab-search' ? 'bg-accent-soft text-accent' : ''
              }`}
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          )}
          {verticalTabsCollapsed && isPrivateMode && (
            <PrivateModeBadge variant="compact" align="start" />
          )}
        </div>
      </>
    );
  }
);
VerticalNavButtons.displayName = 'VerticalNavButtons';
