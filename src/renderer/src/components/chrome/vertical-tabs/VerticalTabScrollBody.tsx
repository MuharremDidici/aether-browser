import React from 'react';
import { Layers, Plus } from 'lucide-react';
import type { SplitViewState, Tab, TabGroup, Workspace } from '@shared/types';
import type { TabFolderTreeNode } from '../../../store/tabIslands';
import { useI18n } from '../../../i18n';
import { PinnedTabsGrid } from './PinnedTabsGrid';
import type { VerticalTabRowSharedProps, VerticalUnpinnedEntry } from './types';
import { handleVerticalTabListKeyDown } from './useVerticalTabListState';
import { VerticalFoldersSection } from './VerticalFoldersSection';
import { VerticalPairedSplitCard } from './VerticalPairedSplitCard';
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
  tabs: Tab[];
  filteredTabs: Tab[];
  baseTabCount: number;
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
  splitView: SplitViewState;
  activeWorkspace: Workspace | null;
  activeWorkspaceId: string;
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
    tabs,
    filteredTabs,
    baseTabCount,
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
    splitView,
    activeWorkspace,
    activeWorkspaceId,
    activeTabId,
    isNarrowWidth,
    shared,
    onToggleIslandCollapsed,
    onUngroupIslandDomain,
    onOpenGroupContextMenu,
    onNewTab,
  }) => {
    const { t } = useI18n();

    return (
      <div
        ref={listRef}
        className={`relative flex-1 overflow-y-auto py-2.5 space-y-1.5 rounded-lg transition-colors ${
          verticalTabsCollapsed ? 'px-1' : 'px-2'
        } ${externalDropPreview.active ? 'ring-2 ring-inset ring-accent bg-accent-soft/50' : ''}`}
      >
        {externalDropPreview.active && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute left-2 right-2 h-0.5 bg-accent rounded-full shadow-[0_0_8px_var(--aether-accent)] z-40"
            style={{
              top: `calc(${Math.max(0.02, Math.min(0.98, externalDropPreview.ratio ?? 0.5)) * 100}%)`,
            }}
          />
        )}
        {filter.trim() && filteredTabs.length === 0 && (
          <div className="px-2 py-6 text-center text-[11px] text-chrome-muted">
            {t('tabs.noFilterMatches')}
          </div>
        )}
        {autoTabIslands && ungroupedDomains.length > 0 && !verticalTabsCollapsed && (
          <div className="flex justify-end px-1">
            <button
              type="button"
              onClick={onRegroupAllIslands}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-medium text-accent hover:bg-accent-soft transition-colors"
            >
              <Layers className="w-3 h-3" />
              <span>{t('islands.regroupAll')}</span>
            </button>
          </div>
        )}

        {!verticalTabsCollapsed && (
          <>
            <VerticalPairedSplitCard
              tabs={tabs}
              splitView={splitView}
              activeWorkspaceId={activeWorkspaceId}
              activeTabId={activeTabId}
            />
            <VerticalTodayArchive
              essentialsAndTodayEnabled={essentialsAndTodayEnabled}
              todayAutoArchiveHours={todayAutoArchiveHours}
              activeWorkspaceId={activeWorkspaceId}
              baseTabCount={baseTabCount}
            />
          </>
        )}

        <div
          role="tablist"
          aria-orientation="vertical"
          onKeyDown={(e) => handleVerticalTabListKeyDown(e, listRef.current)}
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
            shared={shared}
          />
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
          className={`flex items-center gap-2.5 h-9 rounded-xl text-[12px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors ${
            verticalTabsCollapsed ? 'justify-center w-9 mx-auto' : 'w-full px-2.5'
          }`}
          title={`${t('tabs.newTab')} (Ctrl+T)`}
        >
          <Plus className="w-4 h-4 shrink-0" />
          {!verticalTabsCollapsed && (
            <>
              <span className="truncate">{t('tabs.newTab')}</span>
              <span className="ml-auto font-mono text-[11px] text-chrome-muted bg-[var(--aether-tonal-surface)] px-1.5 py-0.5 rounded shrink-0">
                Ctrl+T
              </span>
            </>
          )}
        </button>
      </div>
    );
  }
);
VerticalTabScrollBody.displayName = 'VerticalTabScrollBody';
