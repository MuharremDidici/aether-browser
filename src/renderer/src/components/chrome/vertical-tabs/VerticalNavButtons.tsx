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
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { Tab } from '@shared/types';
import { useApi, useSettingsCore } from '../../../store/useBrowserStore';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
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
    const { settings } = useSettingsCore();
    const { t } = useI18n();
    const tabSearchShortcut =
      resolveEffectiveShortcuts(settings.shortcutOverrides)['tab.search'] || 'Ctrl+Shift+A';

    return (
      <>
        {!verticalTabsCollapsed && !isClassicVertical && (
          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              disabled={!activeTab?.canGoBack}
              onClick={() => {
                if (activeTabId) {
                  fireAndForgetIpc(api.tabs.goBack(activeTabId), {
                    label: 'VerticalNavButtons.goBack',
                  });
                }
              }}
              aria-label={t('toolbar.back')}
              title={t('toolbar.back')}
              className="btn-ghost w-7 h-7 rounded-ae-md text-chrome-secondary hover:text-chrome disabled:opacity-30 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
            >
              <ArrowLeft className="w-3.5 h-3.5 rtl:rotate-180" strokeWidth={1.75} />
            </button>
            <button
              type="button"
              disabled={!activeTab?.canGoForward}
              onClick={() => {
                if (activeTabId) {
                  fireAndForgetIpc(api.tabs.goForward(activeTabId), {
                    label: 'VerticalNavButtons.goForward',
                  });
                }
              }}
              aria-label={t('toolbar.forward')}
              title={t('toolbar.forward')}
              className="btn-ghost w-7 h-7 rounded-ae-md text-chrome-secondary hover:text-chrome disabled:opacity-30 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
            >
              <ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" strokeWidth={1.75} />
            </button>
            <button
              type="button"
              onClick={(e) => {
                if (!activeTabId) return;
                if (activeTab?.isLoading) {
                  fireAndForgetIpc(api.tabs.stop(activeTabId), {
                    label: 'VerticalNavButtons.stop',
                  });
                } else {
                  fireAndForgetIpc(
                    api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey),
                    { label: 'VerticalNavButtons.reload' }
                  );
                }
              }}
              aria-label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              title={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              className="btn-ghost w-7 h-7 rounded-ae-md text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out"
            >
              {activeTab?.isLoading ? (
                <X className="w-3.5 h-3.5" strokeWidth={1.75} />
              ) : (
                <RotateCw className="w-3.5 h-3.5" strokeWidth={1.75} />
              )}
            </button>
          </div>
        )}

        <div
          className={`flex items-center ${
            verticalTabsCollapsed ? 'w-full flex-col justify-center gap-1' : 'gap-0.5 shrink-0'
          }`}
        >
          {!verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.filterTabs')}
              aria-expanded={filterOpen || filter.trim().length > 0}
              title={t('tabs.filterTabs')}
              onClick={onToggleFilter}
              className={`btn-ghost w-7 h-7 rounded-ae-md shrink-0 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out ${
                filterOpen || filter.trim()
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-secondary hover:text-chrome'
              }`}
            >
              <Search className="w-3.5 h-3.5" strokeWidth={1.75} />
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
            className={`btn-ghost rounded-ae-md shrink-0 text-chrome-secondary hover:text-chrome active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out ${
              verticalTabsCollapsed ? 'w-8 h-7' : 'w-7 h-7'
            }`}
          >
            {verticalTabsCollapsed ? (
              <PanelLeftOpen className="w-4 h-4 rtl:scale-x-[-1]" strokeWidth={1.75} />
            ) : (
              <PanelLeftClose className="w-4 h-4 rtl:scale-x-[-1]" strokeWidth={1.75} />
            )}
          </button>
          {!verticalTabsCollapsed && (
            <button
              type="button"
              aria-label={t('compact.autoHideSidebar')}
              aria-pressed={sidebarAutoHide}
              title={t('compact.autoHideSidebarDesc')}
              onClick={() =>
                fireAndForgetIpc(api.settings.update({ sidebarAutoHide: !sidebarAutoHide }), {
                  label: 'VerticalNavButtons.toggleAutoHide',
                })
              }
              className={`btn-ghost w-7 h-7 rounded-ae-md shrink-0 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out ${
                sidebarAutoHide
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-secondary hover:text-chrome'
              }`}
            >
              <PanelLeftDashed className="w-3.5 h-3.5 rtl:scale-x-[-1]" strokeWidth={1.75} />
            </button>
          )}
          {verticalTabsCollapsed && (
            <button
              type="button"
              data-tab-search-trigger="true"
              aria-label={t('tabs.searchTabs')}
              aria-expanded={activePopover === 'tab-search'}
              title={`${t('tabs.searchTabs')} (${tabSearchShortcut})`}
              onClick={onToggleTabSearch}
              className={`btn-ghost w-8 h-7 rounded-ae-md shrink-0 active:scale-[0.94] transition-[background-color,color,transform] duration-ae-micro ease-ae-out ${
                activePopover === 'tab-search'
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-secondary hover:text-chrome'
              }`}
            >
              <Search className="w-3.5 h-3.5" strokeWidth={1.75} />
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
