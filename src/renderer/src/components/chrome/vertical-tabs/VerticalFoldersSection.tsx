import React, { useCallback, useState } from 'react';
import { ChevronDown, ChevronRight, Folder, FolderPlus, Rss } from 'lucide-react';
import type { Tab, TabFolder, Workspace } from '@shared/types';
import { getTabsInFolder, type TabFolderTreeNode } from '../../../store/tabIslands';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getGroupColorHex } from '../../../utils/theme';
import { VERTICAL_ROW_CONTAINMENT, type VerticalTabRowSharedProps } from './types';
import { VerticalTabRow } from './VerticalTabRow';

interface VerticalFoldersSectionProps {
  nestedAndLiveFoldersEnabled: boolean;
  folderTree: TabFolderTreeNode[];
  workspaceFoldersCount: number;
  filteredTabs: Tab[];
  activeWorkspace: Workspace | null;
  activeWorkspaceId: string;
  shared: VerticalTabRowSharedProps;
}

export const VerticalFoldersSection: React.FC<VerticalFoldersSectionProps> = React.memo(
  ({
    nestedAndLiveFoldersEnabled,
    folderTree,
    workspaceFoldersCount,
    filteredTabs,
    activeWorkspace,
    activeWorkspaceId,
    shared,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const [creatingFolderKind, setCreatingFolderKind] = useState<'folder' | 'live' | null>(null);
    const [newFolderName, setNewFolderName] = useState('');
    const [newLiveFeedUrl, setNewLiveFeedUrl] = useState('');

    const { verticalTabsCollapsed, isUnifiedStrip } = shared;

    const handleCreateFolder = useCallback(
      async (e: React.FormEvent) => {
        e.preventDefault();
        const name = newFolderName.trim();
        if (!name) return;
        const isLive = creatingFolderKind === 'live';
        const feedUrl = newLiveFeedUrl.trim();
        if (isLive && !/^https:\/\//i.test(feedUrl)) {
          showToast(t('spaces.liveFeedInvalid'), 'error');
          return;
        }
        const folder: TabFolder = {
          id: `fld-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          name,
          workspaceId: activeWorkspaceId,
          parentFolderId: null,
          color: activeWorkspace?.color ?? 'indigo',
          collapsed: false,
          order: workspaceFoldersCount,
          liveConfig: isLive
            ? {
                sourceType: 'rss',
                feedUrl,
                pollIntervalSecs: 300,
                lastPolledAt: 0,
                maxItems: 10,
                enabled: true,
              }
            : null,
        };
        try {
          await api.folders?.upsert(folder);
          setNewFolderName('');
          setNewLiveFeedUrl('');
          setCreatingFolderKind(null);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [
        newFolderName,
        creatingFolderKind,
        newLiveFeedUrl,
        activeWorkspaceId,
        activeWorkspace?.color,
        workspaceFoldersCount,
        api,
        showToast,
        t,
      ]
    );

    if (!nestedAndLiveFoldersEnabled && folderTree.length === 0) return null;

    const renderFolderNode = (node: TabFolderTreeNode): React.ReactNode => {
      const folder = node.folder;
      const folderTabs = getTabsInFolder(filteredTabs, folder.id);
      const isLive = Boolean(folder.liveConfig?.enabled);
      const unreadCount = isLive
        ? Math.max(folderTabs.length, folder.liveConfig?.maxItems ?? 0)
        : folderTabs.length;
      const folderHex = folder.color ? getGroupColorHex(folder.color) : 'var(--aether-accent)';
      return (
        <div
          key={folder.id}
          data-folder-id={folder.id}
          data-folder-depth={node.visualDepth}
          style={
            !verticalTabsCollapsed && node.visualDepth > 0
              ? { paddingLeft: `${node.visualDepth * 12}px` }
              : undefined
          }
          className="space-y-1"
        >
          <button
            type="button"
            aria-expanded={!folder.collapsed}
            onClick={() => void api.folders?.upsert({ ...folder, collapsed: !folder.collapsed })}
            title={isLive && folder.liveConfig ? folder.liveConfig.feedUrl : folder.name}
            className={`flex items-center gap-1.5 w-full px-2 py-1 rounded-[8px] border border-chrome bg-[var(--aether-tonal-surface)]/80 text-[11px] font-semibold text-chrome hover:bg-[var(--aether-tonal-surface)] transition-colors ${
              verticalTabsCollapsed ? 'justify-center px-0 w-9 mx-auto' : ''
            }`}
          >
            {!verticalTabsCollapsed &&
              (folder.collapsed ? (
                <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
              ) : (
                <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
              ))}
            {isLive ? (
              <Rss className="w-3.5 h-3.5 shrink-0" style={{ color: folderHex }} />
            ) : (
              <Folder className="w-3.5 h-3.5 shrink-0" style={{ color: folderHex }} />
            )}
            {!verticalTabsCollapsed && (
              <>
                <span className="truncate flex-1 text-left">{folder.name}</span>
                {unreadCount > 0 && (
                  <span
                    data-folder-badge={isLive ? 'live' : 'count'}
                    className={`px-1.5 py-0.5 rounded-full text-[11px] font-mono tabular-nums shrink-0 ${
                      isLive
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                        : 'bg-[var(--aether-tonal-surface-lowest)] text-chrome-muted'
                    }`}
                  >
                    {unreadCount}
                  </span>
                )}
              </>
            )}
          </button>
          {!folder.collapsed && (
            <>
              {folderTabs.map((tab) => (
                <VerticalTabRow
                  key={tab.id}
                  tab={tab}
                  shared={shared}
                  unifiedMode={isUnifiedStrip}
                  dragStyle={VERTICAL_ROW_CONTAINMENT}
                  dropIndicator={null}
                />
              ))}
              {node.children.map((child) => renderFolderNode(child))}
            </>
          )}
        </div>
      );
    };

    return (
      <div data-section="folders" className="space-y-1">
        {!verticalTabsCollapsed && nestedAndLiveFoldersEnabled && (
          <div className="flex items-center justify-between px-1.5">
            <div className="flex items-center gap-1">
              <button
                type="button"
                aria-label={t('spaces.newFolder')}
                title={t('spaces.newFolder')}
                onClick={() => setCreatingFolderKind((k) => (k === 'folder' ? null : 'folder'))}
                className="btn-ghost px-1.5 h-5 rounded text-[11px] text-chrome-muted hover:text-chrome gap-1"
              >
                <FolderPlus className="w-3 h-3" />
                <span>{t('spaces.newFolder')}</span>
              </button>
              <button
                type="button"
                aria-label={t('spaces.newLiveFolder')}
                title={t('spaces.newLiveFolder')}
                onClick={() => setCreatingFolderKind((k) => (k === 'live' ? null : 'live'))}
                className="btn-ghost px-1.5 h-5 rounded text-[11px] text-chrome-muted hover:text-chrome gap-1"
              >
                <Rss className="w-3 h-3" />
              </button>
            </div>
          </div>
        )}

        {!verticalTabsCollapsed && creatingFolderKind && (
          <form
            onSubmit={(e) => void handleCreateFolder(e)}
            className="mx-1 p-2 rounded-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5"
          >
            <input
              autoFocus
              aria-label={t('spaces.folderPlaceholder')}
              value={newFolderName}
              onChange={(e) => setNewFolderName(e.target.value)}
              placeholder={t('spaces.folderPlaceholder')}
              className="aether-input w-full px-2 py-1 text-[11px]"
            />
            {creatingFolderKind === 'live' && (
              <input
                aria-label={t('spaces.liveFeedUrl')}
                value={newLiveFeedUrl}
                onChange={(e) => setNewLiveFeedUrl(e.target.value)}
                placeholder={t('spaces.liveFeedUrl')}
                className="aether-input w-full px-2 py-1 text-[11px] font-mono"
              />
            )}
            <div className="flex items-center justify-end gap-1">
              <button
                type="button"
                onClick={() => setCreatingFolderKind(null)}
                className="px-2 py-0.5 rounded text-[11px] text-chrome-muted hover:text-chrome"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                className="px-2 py-0.5 rounded bg-accent text-[var(--aether-accent-fg)] text-[11px] font-semibold"
              >
                {t('common.save')}
              </button>
            </div>
          </form>
        )}

        {folderTree.map((node) => renderFolderNode(node))}
      </div>
    );
  }
);
VerticalFoldersSection.displayName = 'VerticalFoldersSection';
