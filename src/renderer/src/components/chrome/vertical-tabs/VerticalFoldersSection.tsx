import React, { useCallback, useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Folder,
  FolderPlus,
  RefreshCw,
  Rss,
  Trash2,
} from 'lucide-react';
import type { Tab, TabFolder, Workspace } from '@shared/types';
import { getTabsInFolder, type TabFolderTreeNode } from '../../../store/tabIslands';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { tl, useI18n } from '../../../i18n';
import { isSafeNavigationUrl } from '../../../utils/format';
import { getGroupColorHex } from '../../../utils/theme';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { VERTICAL_ROW_CONTAINMENT, type VerticalTabRowSharedProps } from './types';
import { VerticalTabRow } from './VerticalTabRow';

interface VerticalFoldersSectionProps {
  nestedAndLiveFoldersEnabled: boolean;
  folderTree: TabFolderTreeNode[];
  workspaceFoldersCount: number;
  filteredTabs: Tab[];
  activeWorkspace: Workspace | null;
  activeWorkspaceId: string;
  isNarrowWidth: boolean;
  shared: VerticalTabRowSharedProps;
}

function flattenFolderOptions(
  nodes: TabFolderTreeNode[]
): Array<{ id: string; name: string; depth: number }> {
  const out: Array<{ id: string; name: string; depth: number }> = [];
  for (const node of nodes) {
    out.push({ id: node.folder.id, name: node.folder.name, depth: node.visualDepth });
    if (node.children.length > 0) {
      out.push(...flattenFolderOptions(node.children));
    }
  }
  return out;
}

export const VerticalFoldersSection: React.FC<VerticalFoldersSectionProps> = React.memo(
  ({
    nestedAndLiveFoldersEnabled,
    folderTree,
    workspaceFoldersCount,
    filteredTabs,
    activeWorkspace,
    activeWorkspaceId,
    isNarrowWidth,
    shared,
  }) => {
    const api = useApi();
    const { showToast } = useToast();
    const { t } = useI18n();
    const [creatingFolderKind, setCreatingFolderKind] = useState<'folder' | 'live' | null>(null);
    const [newFolderName, setNewFolderName] = useState('');
    const [newParentFolderId, setNewParentFolderId] = useState('');
    const [newLiveFeedUrl, setNewLiveFeedUrl] = useState('');
    const [confirmDeleteFolderId, setConfirmDeleteFolderId] = useState<string | null>(null);
    const [refreshingFolderId, setRefreshingFolderId] = useState<string | null>(null);

    const { verticalTabsCollapsed, isUnifiedStrip } = shared;
    const parentOptions = useMemo(() => flattenFolderOptions(folderTree), [folderTree]);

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
          parentFolderId: newParentFolderId || null,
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
          setNewParentFolderId('');
          setNewLiveFeedUrl('');
          setCreatingFolderKind(null);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [
        newFolderName,
        newParentFolderId,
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

    const handleDeleteFolder = useCallback(
      async (folderId: string) => {
        try {
          await api.folders?.delete(folderId);
          setConfirmDeleteFolderId(null);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [api, showToast, t]
    );

    const handleRefreshLiveFolder = useCallback(
      async (folderId: string) => {
        if (!api.folders?.refreshLive || refreshingFolderId === folderId) return;
        setRefreshingFolderId(folderId);
        try {
          await api.folders.refreshLive(folderId);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        } finally {
          setRefreshingFolderId(null);
        }
      },
      [api, refreshingFolderId, showToast, t]
    );

    if (!nestedAndLiveFoldersEnabled && folderTree.length === 0) return null;

    const renderFolderNode = (node: TabFolderTreeNode): React.ReactNode => {
      const folder = node.folder;
      const folderTabs = getTabsInFolder(filteredTabs, folder.id);
      const isLive = Boolean(folder.liveConfig?.enabled);
      const liveItems = folder.liveItems ?? [];
      const unreadLiveCount = liveItems.filter((item) => item.unread).length;
      const badgeCount = isLive
        ? unreadLiveCount > 0
          ? unreadLiveCount
          : liveItems.length > 0
            ? liveItems.length
            : folderTabs.length
        : folderTabs.length;
      const folderHex = folder.color ? getGroupColorHex(folder.color) : 'var(--aether-accent)';
      const isConfirmingDelete = confirmDeleteFolderId === folder.id;

      return (
        <div
          key={folder.id}
          data-folder-id={folder.id}
          data-folder-depth={node.visualDepth}
          style={
            !verticalTabsCollapsed && node.visualDepth > 0
              ? { paddingInlineStart: `${node.visualDepth * 12}px` }
              : undefined
          }
          className={`space-y-1 ${
            !verticalTabsCollapsed && node.visualDepth > 0
              ? 'border-s border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] ms-2'
              : ''
          }`}
        >
          <div className="group flex items-center gap-0.5">
            <button
              type="button"
              aria-expanded={!folder.collapsed}
              onClick={() =>
                fireAndForgetIpc(
                  api.folders?.upsert({ ...folder, collapsed: !folder.collapsed }),
                  { label: 'VerticalFoldersSection.toggleCollapse' }
                )
              }
              title={isLive && folder.liveConfig ? folder.liveConfig.feedUrl : folder.name}
              className={`flex items-center gap-1.5 flex-1 min-w-0 rounded-ae-lg border border-transparent text-caption font-semibold text-chrome hover:bg-chrome-hover hover:border-[color-mix(in_srgb,var(--aether-border)_75%,transparent)] transition-[background-color,border-color,color] ${
                verticalTabsCollapsed ? 'justify-center px-0 h-8 w-9 mx-auto' : 'h-8 px-2'
              }`}
            >
              {!verticalTabsCollapsed &&
                (folder.collapsed ? (
                  <ChevronRight
                    className="w-3 h-3 text-chrome-muted shrink-0 rtl:rotate-180"
                    strokeWidth={1.75}
                  />
                ) : (
                  <ChevronDown
                    className="w-3 h-3 text-chrome-muted shrink-0"
                    strokeWidth={1.75}
                  />
                ))}
              {isLive ? (
                <Rss
                  className="w-3.5 h-3.5 shrink-0"
                  style={{ color: folderHex }}
                  strokeWidth={1.75}
                />
              ) : (
                <Folder
                  className="w-3.5 h-3.5 shrink-0"
                  style={{ color: folderHex }}
                  strokeWidth={1.75}
                />
              )}
              {!verticalTabsCollapsed && (
                <>
                  <span className="truncate flex-1 text-start">{folder.name}</span>
                  {badgeCount > 0 && (
                    <span
                      data-folder-badge={isLive ? 'live' : 'count'}
                      className={`px-1.5 py-0.5 rounded-full text-micro font-mono font-medium tabular-nums leading-none shrink-0 ${
                        isLive
                          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                          : 'bg-[var(--aether-tonal-surface)] text-chrome-muted'
                      }`}
                    >
                      {badgeCount}
                    </span>
                  )}
                </>
              )}
            </button>

            {!verticalTabsCollapsed && isLive && Boolean(api.folders?.refreshLive) && (
              <button
                type="button"
                aria-label={tl(t, 'spaces.refreshLiveFolder', `Refresh ${folder.name}`, {
                  name: folder.name,
                })}
                title={tl(t, 'spaces.refreshLiveFolder', `Refresh ${folder.name}`, {
                  name: folder.name,
                })}
                disabled={refreshingFolderId === folder.id}
                onClick={() => void handleRefreshLiveFolder(folder.id)}
                className="btn-ghost w-6 h-6 rounded-ae-md text-chrome-muted hover:text-chrome shrink-0 opacity-0 group-hover:opacity-100 focus:opacity-100"
              >
                <RefreshCw
                  className={`w-3 h-3 ${refreshingFolderId === folder.id ? 'animate-spin motion-reduce:animate-none' : ''}`}
                  strokeWidth={1.75}
                />
              </button>
            )}

            {!verticalTabsCollapsed && Boolean(api.folders?.delete) && !isConfirmingDelete && (
              <button
                type="button"
                aria-label={`${t('common.delete')} ${folder.name}`}
                title={`${t('common.delete')} ${folder.name}`}
                onClick={() => setConfirmDeleteFolderId(folder.id)}
                className="btn-ghost w-6 h-6 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0 opacity-0 group-hover:opacity-100 focus:opacity-100"
              >
                <Trash2 className="w-3 h-3" strokeWidth={1.75} />
              </button>
            )}
          </div>

          {!verticalTabsCollapsed && isConfirmingDelete && (
            <div className="flex items-center justify-end gap-1 px-2 py-1 rounded-ae-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)]">
              <button
                type="button"
                onClick={() => void handleDeleteFolder(folder.id)}
                className="px-2 py-0.5 rounded-ae-xs bg-[var(--aether-danger-fg)] text-[var(--aether-bg)] text-caption font-semibold"
              >
                {t('common.delete')}
              </button>
              <button
                type="button"
                onClick={() => setConfirmDeleteFolderId(null)}
                className="px-2 py-0.5 rounded-ae-xs text-caption text-chrome-muted hover:text-chrome"
              >
                {t('common.cancel')}
              </button>
            </div>
          )}

          {!folder.collapsed && (
            <>
              {isLive &&
                !verticalTabsCollapsed &&
                liveItems.map((item) => {
                  const safeUrl = isSafeNavigationUrl(item.url) ? item.url : null;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      disabled={!safeUrl}
                      title={item.summary || item.url}
                      onClick={() => {
                        if (!safeUrl) return;
                        void api.tabs
                          .create({ url: safeUrl, workspaceId: activeWorkspaceId, activate: true })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                      className="w-full flex items-center gap-1.5 ps-5 pe-2 py-1 rounded-ae-md text-start text-caption text-chrome-secondary hover:text-chrome hover:bg-chrome-hover disabled:opacity-50"
                    >
                      <span
                        className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                          item.unread ? 'bg-[var(--aether-tonal-teal)]' : 'bg-chrome-muted/40'
                        }`}
                      />
                      <span className="truncate flex-1">{item.title}</span>
                      <ExternalLink className="w-3 h-3 shrink-0 opacity-60" />
                    </button>
                  );
                })}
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
          <div className="flex items-center justify-between gap-1 px-1 pt-0.5">
            <div className="flex items-center gap-0.5 min-w-0">
              <button
                type="button"
                aria-label={t('spaces.newFolder')}
                title={t('spaces.newFolder')}
                onClick={() => setCreatingFolderKind((k) => (k === 'folder' ? null : 'folder'))}
                className={`btn-ghost h-6 rounded-ae-md text-caption font-medium gap-1 shrink-0 ${
                  creatingFolderKind === 'folder'
                    ? 'bg-accent-soft text-accent px-1.5'
                    : 'text-chrome-muted hover:text-chrome px-1.5'
                }`}
              >
                <FolderPlus className="w-3 h-3 shrink-0" strokeWidth={1.75} />
                {!isNarrowWidth && <span className="truncate">{t('spaces.newFolder')}</span>}
              </button>
              <button
                type="button"
                aria-label={t('spaces.newLiveFolder')}
                title={t('spaces.newLiveFolder')}
                onClick={() => setCreatingFolderKind((k) => (k === 'live' ? null : 'live'))}
                className={`btn-ghost w-6 h-6 rounded-ae-md shrink-0 ${
                  creatingFolderKind === 'live'
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <Rss className="w-3 h-3" strokeWidth={1.75} />
              </button>
            </div>
            {folderTree.length > 0 && (
              <span className="font-mono text-micro tabular-nums text-chrome-muted px-1 shrink-0">
                {folderTree.length}
              </span>
            )}
          </div>
        )}

        {!verticalTabsCollapsed && creatingFolderKind && (
          <form
            onSubmit={(e) => void handleCreateFolder(e)}
            className="mx-1 p-2 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-chrome space-y-1.5"
          >
            <input
              autoFocus
              aria-label={t('spaces.folderPlaceholder')}
              value={newFolderName}
              onChange={(e) => setNewFolderName(e.target.value)}
              placeholder={t('spaces.folderPlaceholder')}
              className="aether-input w-full px-2 py-1 text-caption"
            />
            {parentOptions.length > 0 && (
              <select
                aria-label={tl(t, 'spaces.parentFolderLabel', 'Parent folder')}
                value={newParentFolderId}
                onChange={(e) => setNewParentFolderId(e.target.value)}
                className="aether-input w-full px-2 py-1 text-caption"
              >
                <option value="">{tl(t, 'spaces.topLevelFolder', 'Top-level folder')}</option>
                {parentOptions.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {`${'— '.repeat(Math.min(3, opt.depth))}${opt.name}`}
                  </option>
                ))}
              </select>
            )}
            {creatingFolderKind === 'live' && (
              <input
                aria-label={t('spaces.liveFeedUrl')}
                value={newLiveFeedUrl}
                onChange={(e) => setNewLiveFeedUrl(e.target.value)}
                placeholder={t('spaces.liveFeedUrl')}
                className="aether-input w-full px-2 py-1 text-caption font-mono"
              />
            )}
            <div className="flex items-center justify-end gap-1">
              <button
                type="button"
                onClick={() => {
                  setCreatingFolderKind(null);
                  setNewParentFolderId('');
                }}
                className="px-2 py-0.5 rounded-ae-xs text-caption text-chrome-muted hover:text-chrome"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                className="px-2 py-0.5 rounded-ae-xs bg-accent text-[var(--aether-accent-fg)] text-caption font-semibold"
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
