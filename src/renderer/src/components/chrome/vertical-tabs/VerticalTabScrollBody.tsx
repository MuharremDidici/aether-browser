import React from 'react';
import { Layers, Plus, Search } from 'lucide-react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { SplitViewState, Tab, TabGroup, Workspace } from '@shared/types';
import { useSettingsCore } from '../../../store/useBrowserStore';
import type { TabFolderTreeNode } from '../../../store/tabIslands';
import { useI18n } from '../../../i18n';
import { PinnedTabsGrid } from './PinnedTabsGrid';
import type { VerticalTabRowSharedProps, VerticalUnpinnedEntry } from './types';
import {
  handleVerticalTabListKeyDown,
  type PairedSplitTabs,
} from './useVerticalTabListState';
import { VerticalFoldersSection } from './VerticalFoldersSection';
import { VerticalPairedSplitCard } from './VerticalPairedSplitCard';
import { VerticalQuickLinks } from './VerticalQuickLinks';
import { VerticalTodayArchive } from './VerticalTodayArchive';
import { VerticalUnpinnedList } from './VerticalUnpinnedList';

interface VerticalTabScrollBodyProps {
  listRef: React.RefObject<HTMLDivElement | null>;
  verticalTabsCollapsed: boolean;
  externalDropPreview: { active: boolean; ratio?: number };
  filter: string;
  autoTabIslands: boolean;
  ungroupedDomains: string[];
  onRegroupAllIslands: () => void;
  filteredTabs: Tab[];
  todayTabCount: number;
  essentialsTabs: Tab[];
  pinnedTabs: Tab[];
  pinnedIds: string[];
  essentialsAndTodayEnabled: boolean;
  nestedAndLiveFoldersEnabled: boolean;
  todayAutoArchiveHours: number;
  folderTree: TabFolderTreeNode[];
  workspaceFoldersCount: number;
  verticalUnpinnedEntries: VerticalUnpinnedEntry[];
  visibleUnpinnedIds: string[];
  collapsedDomains: Record<string, boolean>;
  pairedSplitTabs: PairedSplitTabs | null;
  splitView: SplitViewState;
  activeWorkspace: Workspace | null;
  activeWorkspaceId: string;
  activeTab?: Tab | null;
  activeTabId: string | null;
  isNarrowWidth: boolean;
  shared: VerticalTabRowSharedProps;
  onToggleIslandCollapsed: (domain: string) => void;
  onUngroupIslandDomain: (domain: string) => void;
  onOpenGroupContextMenu: (group: TabGroup, x: number, y: number) => void;
  onNewTab: () => Promise<void>;
}

export const VerticalTabScrollBody: React.FC<VerticalTabScrollBodyProps> = React.memo(
  ({
    listRef,
    verticalTabsCollapsed,
    externalDropPreview,
    filter,
    autoTabIslands,
    ungroupedDomains,
    onRegroupAllIslands,
    filteredTabs,
    todayTabCount,
    essentialsTabs,
    pinnedTabs,
    pinnedIds,
    essentialsAndTodayEnabled,
    nestedAndLiveFoldersEnabled,
    todayAutoArchiveHours,
    folderTree,
    workspaceFoldersCount,
    verticalUnpinnedEntries,
    visibleUnpinnedIds,
    collapsedDomains,
    pairedSplitTabs,
    splitView,
    activeWorkspace,
    activeWorkspaceId,
    activeTab = null,
    activeTabId,
    isNarrowWidth,
    shared,
    onToggleIslandCollapsed,
    onUngroupIslandDomain,
    onOpenGroupContextMenu,
    onNewTab,
  }) => {
    const { t } = useI18n();
    const { settings } = useSettingsCore();
    const newTabShortcut =
      resolveEffectiveShortcuts(settings.shortcutOverrides)['tab.new'] || 'Ctrl+T';

    return (
      <div
        ref={listRef}
        className={`relative flex-1 min-h-0 overflow-y-auto py-2 space-y-2 transition-colors ${
          verticalTabsCollapsed ? 'px-1.5' : isNarrowWidth ? 'px-1.5' : 'px-2.5'
        } ${externalDropPreview.active ? 'ring-2 ring-inset ring-accent bg-accent-soft rounded-ae-xl' : ''}`}
      >
        {externalDropPreview.active && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute start-2 end-2 h-0.5 bg-accent rounded-full shadow-ae-focus z-chromeOverlay"
            style={{
              top: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
            }}
          />
        )}
        {filter.trim() && filteredTabs.length === 0 && (
          <div className="mx-0.5 px-3 py-6 rounded-ae-xl bg-[color-mix(in_srgb,var(--aether-tonal-surface)_60%,transparent)] border border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] flex flex-col items-center gap-1.5 text-center text-micro text-chrome-muted">
            <Search className="w-4 h-4 opacity-70" strokeWidth={1.75} />
            <span>{t('tabs.noFilterMatches')}</span>
          </div>
        )}
        {autoTabIslands && ungroupedDomains.length > 0 && !verticalTabsCollapsed && (
          <div className="flex justify-end px-0.5">
            <button
              type="button"
              onClick={onRegroupAllIslands}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-ae-sm text-caption font-medium text-accent hover:bg-accent-soft transition-colors duration-ae-micro ease-ae-out"
            >
              <Layers className="w-3 h-3" strokeWidth={1.75} />
              <span>{t('islands.regroupAll')}</span>
            </button>
          </div>
        )}

        <VerticalQuickLinks
          activeTab={activeTab}
          verticalTabsCollapsed={verticalTabsCollapsed}
          isNarrowWidth={isNarrowWidth}
          ecoReducedMotion={shared.ecoReducedMotion}
        />

        <div
          role="tablist"
          aria-orientation="vertical"
          aria-label={t('tabs.verticalListAria')}
          onKeyDown={(e) =>
            handleVerticalTabListKeyDown(e, listRef.current, {
              tabs: filteredTabs,
              onReorder: shared.onReorder,
              onClose: shared.onClose,
            })
          }
          className="space-y-1.5"
        >
          <PinnedTabsGrid
            essentialsTabs={essentialsTabs}
            pinnedTabs={pinnedTabs}
            pinnedIds={pinnedIds}
            isNarrowWidth={isNarrowWidth}
            essentialsAndTodayEnabled={essentialsAndTodayEnabled}
            shared={shared}
          />
          <VerticalFoldersSection
            nestedAndLiveFoldersEnabled={nestedAndLiveFoldersEnabled}
            folderTree={folderTree}
            workspaceFoldersCount={workspaceFoldersCount}
            filteredTabs={filteredTabs}
            activeWorkspace={activeWorkspace}
            activeWorkspaceId={activeWorkspaceId}
            isNarrowWidth={isNarrowWidth}
            shared={shared}
          />
          {!verticalTabsCollapsed && (
            <VerticalTodayArchive
              essentialsAndTodayEnabled={essentialsAndTodayEnabled}
              todayAutoArchiveHours={todayAutoArchiveHours}
              activeWorkspaceId={activeWorkspaceId}
              todayTabCount={todayTabCount}
              activeTab={activeTab}
            />
          )}
          {!verticalTabsCollapsed && (
            <VerticalPairedSplitCard
              pairedSplitTabs={pairedSplitTabs}
              splitView={splitView}
              activeTabId={activeTabId}
              focusableTabId={shared.focusableTabId}
              isNarrowWidth={isNarrowWidth}
              ecoReducedMotion={shared.ecoReducedMotion}
              onActivateTab={shared.onActivate}
              onContextMenuTab={shared.onContextMenu}
              onHoverStart={shared.onHoverStart}
              onHoverEnd={shared.onHoverEnd}
            />
          )}
          <VerticalUnpinnedList
            entries={verticalUnpinnedEntries}
            visibleUnpinnedIds={visibleUnpinnedIds}
            collapsedDomains={collapsedDomains}
            shared={shared}
            onToggleIslandCollapsed={onToggleIslandCollapsed}
            onUngroupIslandDomain={onUngroupIslandDomain}
            onOpenGroupContextMenu={onOpenGroupContextMenu}
          />
        </div>

        <button
          type="button"
          onClick={() => void onNewTab()}
          className={`flex items-center gap-2 h-[var(--aether-vertical-row-h,36px)] rounded-ae-lg border border-transparent text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-[background-color,border-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.985] ${
            verticalTabsCollapsed ? 'justify-center w-9 mx-auto' : 'w-full px-2.5'
          }`}
          title={`${t('tabs.newTab')} (${newTabShortcut})`}
        >
          <Plus className="w-3.5 h-3.5 shrink-0 opacity-80" strokeWidth={1.75} />
          {!verticalTabsCollapsed && (
            <>
              <span className="truncate">{t('tabs.newTab')}</span>
              {!isNarrowWidth && (
                <kbd className="aether-kbd ms-auto shrink-0 opacity-75">{newTabShortcut}</kbd>
              )}
            </>
          )}
        </button>
      </div>
    );
  }
);
VerticalTabScrollBody.displayName = 'VerticalTabScrollBody';
