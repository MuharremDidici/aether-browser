import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  AppWindow,
  Columns2,
  Copy,
  ExternalLink,
  Folder,
  FolderPlus,
  Layers,
  Link2,
  Moon,
  Pin,
  RotateCcw,
  RotateCw,
  Star,
  Sun,
  Volume2,
  VolumeX,
  X,
  XCircle,
} from 'lucide-react';
import { BOOKMARKS_BAR_FOLDER_ID, TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroupColor } from '@shared/types';
import {
  useApi,
  useBookmarks,
  useOverlayCore,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import { tl, useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { getDisplayTabTitle, isInternalUrl } from '../utils/format';
import { getGroupColorHex } from '../utils/theme';
import { GROUP_COLOR_I18N_KEYS, getLocalizedWorkspaceName } from '../utils/workspace';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { clearTabSelection, useSelectedTabIds } from './TabItem';

export const TabContextMenu: React.FC = () => {
  const api = useApi();
  const {
    tabs,
    workspaceTabs,
    activeTabId,
    tabGroups,
    tabFolders = [],
    workspaces,
    activeWorkspaceId,
    closeTabsToRight,
  } = useTabsCore();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { tabContextMenu, setTabContextMenu, registerDismissHandler } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const selectedTabIds = useSelectedTabIds();

  const [creatingGroup, setCreatingGroup] = useState(false);
  const [groupName, setGroupName] = useState('');
  const [groupColor, setGroupColor] = useState<TabGroupColor>('indigo');
  const [showContainers, setShowContainers] = useState(false);
  const [showFolders, setShowFolders] = useState(false);
  const [pendingBulkClose, setPendingBulkClose] = useState<{
    count: number;
    run: () => Promise<void>;
  } | null>(null);
  const [clampedPos, setClampedPos] = useState<{ left: number; top: number } | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useFocusTrap(Boolean(tabContextMenu), menuRef, {
    onEscape: () => setTabContextMenu(null),
  });

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => setTabContextMenu(null));
  }, [registerDismissHandler, setTabContextMenu]);

  useEffect(() => {
    if (!tabContextMenu) {
      setCreatingGroup(false);
      setGroupName('');
      setShowContainers(false);
      setShowFolders(false);
      setPendingBulkClose(null);
      setClampedPos(null);
    }
  }, [tabContextMenu]);

  useLayoutEffect(() => {
    if (!tabContextMenu || !menuRef.current) return;
    const r = menuRef.current.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const left = Math.max(8, Math.min(tabContextMenu.x, vw - r.width - 8));
    const top = Math.max(8, Math.min(tabContextMenu.y, vh - r.height - 8));
    setClampedPos({ left, top });
  }, [tabContextMenu, showContainers, showFolders, creatingGroup]);

  const tab = tabContextMenu ? tabs.find((x) => x.id === tabContextMenu.tabId) ?? null : null;

  const duplicateTabIds = useMemo(() => {
    if (!tab) return [];
    const seen = new Set<string>();
    const dups: string[] = [];
    // Prefer preserving pinned tabs and the active tab before collecting duplicates
    const ordered = [...workspaceTabs].sort((a, b) => {
      if (a.isPinned !== b.isPinned) return a.isPinned ? -1 : 1;
      if (a.id === activeTabId) return -1;
      if (b.id === activeTabId) return 1;
      return 0;
    });
    for (const item of ordered) {
      const key = item.url.trim().toLowerCase();
      if (!key) continue;
      if (seen.has(key)) {
        if (!item.isPinned) dups.push(item.id);
      } else {
        seen.add(key);
      }
    }
    return dups;
  }, [tab, workspaceTabs, activeTabId]);

  if (!tabContextMenu || !tab) return null;

  const isMultiSelect = selectedTabIds.length > 1 && selectedTabIds.includes(tab.id);
  const targetTabs = isMultiSelect
    ? workspaceTabs.filter((x) => selectedTabIds.includes(x.id))
    : [tab];

  const workspaceGroups = tabGroups.filter((g) => g.workspaceId === activeWorkspaceId);
  const workspaceFolders = tabFolders.filter((f) => f.workspaceId === tab.workspaceId);
  const otherWorkspaces = workspaces.filter((w) => w.id !== tab.workspaceId);
  const tabIndex = workspaceTabs.findIndex((x) => x.id === tab.id);
  const leftClosableIds =
    tabIndex > 0 ? workspaceTabs.slice(0, tabIndex).filter((x) => !x.isPinned).map((x) => x.id) : [];
  const hasTabsToRight =
    tabIndex !== -1 && workspaceTabs.slice(tabIndex + 1).some((x) => !x.isPinned);

  const close = () => setTabContextMenu(null);

  const canBookmark = !isInternalUrl(tab.url);
  const existingBookmark = bookmarks.find((b) => b.url === tab.url);

  const handleBookmarkTab = async () => {
    if (!canBookmark) return;
    try {
      if (existingBookmark) {
        await api.bookmarks.remove(existingBookmark.id);
        showToast(t('toolbar.removeBookmark'), 'info');
      } else {
        await api.bookmarks.add({
          title: tab.title || tab.url,
          url: tab.url,
          favicon: tab.favicon,
          folder: BOOKMARKS_BAR_FOLDER_ID,
        });
        showToast(t('toolbar.bookmarkPage'), 'success');
      }
      await refreshBookmarks();
      close();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const menuX = clampedPos?.left ?? Math.max(8, Math.min(tabContextMenu.x, window.innerWidth - 248));
  const menuY = clampedPos?.top ?? Math.max(8, Math.min(tabContextMenu.y, window.innerHeight - 400));

  const requestBulkClose = (count: number, run: () => Promise<void>) => {
    if (count >= 3) {
      setPendingBulkClose({ count, run });
      return;
    }
    void run();
  };

  const handleCloseOthers = async () => {
    const others = workspaceTabs
      .filter((x) => !targetTabs.some((sel) => sel.id === x.id) && !x.isPinned)
      .map((x) => x.id);
    if (others.length === 0) {
      close();
      return;
    }
    requestBulkClose(others.length, async () => {
      try {
        const closed = await api.tabs.closeMany(others);
        clearTabSelection();
        showToast(t('tabs.closedCountToast', { count: closed || others.length }), 'info');
        close();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    });
  };

  const handleCloseToLeft = async () => {
    if (leftClosableIds.length === 0) return;
    requestBulkClose(leftClosableIds.length, async () => {
      try {
        const closed = await api.tabs.closeMany(leftClosableIds);
        clearTabSelection();
        showToast(t('tabs.closedCountToast', { count: closed || leftClosableIds.length }), 'info');
        close();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    });
  };

  const handleCloseToRight = async () => {
    const rightCount =
      tabIndex !== -1
        ? workspaceTabs.slice(tabIndex + 1).filter((x) => !x.isPinned).length
        : 0;
    requestBulkClose(rightCount, async () => {
      try {
        const closed = await closeTabsToRight(tab.id);
        clearTabSelection();
        if (closed > 0) {
          showToast(t('tabs.closedCountToast', { count: closed }), 'info');
        }
        close();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    });
  };

  const handleCloseDuplicates = async () => {
    if (duplicateTabIds.length === 0) return;
    requestBulkClose(duplicateTabIds.length, async () => {
      try {
        const closed = await api.tabs.closeMany(duplicateTabIds);
        clearTabSelection();
        showToast(t('tabs.closedCountToast', { count: closed || duplicateTabIds.length }), 'info');
        close();
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    });
  };

  const handleCreateGroup = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = groupName.trim() || t('tabs.tabGroup');
    try {
      const created = await api.groups.create(name, groupColor, activeWorkspaceId);
      await Promise.all(targetTabs.map((item) => api.tabs.setGroup(item.id, created.id)));
      clearTabSelection();
      showToast(`${t('tabs.tabGroup')}: ${created.name}`, 'info');
      close();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target?.tagName === 'INPUT') return;
    const container = menuRef.current;
    if (!container) return;
    const items = Array.from(container.querySelectorAll<HTMLButtonElement>('button:not(:disabled)'));
    if (items.length === 0) return;
    e.preventDefault();
    const currentIdx = target ? items.indexOf(target as HTMLButtonElement) : -1;
    let nextIdx = 0;
    if (e.key === 'ArrowDown') {
      nextIdx = currentIdx === -1 ? 0 : (currentIdx + 1) % items.length;
    } else if (e.key === 'ArrowUp') {
      nextIdx = currentIdx <= 0 ? items.length - 1 : currentIdx - 1;
    } else if (e.key === 'Home') {
      nextIdx = 0;
    } else if (e.key === 'End') {
      nextIdx = items.length - 1;
    }
    items[nextIdx]?.focus();
  };

  const closableSelectedIds = targetTabs.filter((x) => !x.isPinned).map((x) => x.id);
  const itemRole = creatingGroup ? undefined : 'menuitem';

  return (
    <FloatingLayerPortal>
    <div
      className="fixed inset-0 z-popover"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div
        ref={menuRef}
        tabIndex={-1}
        role={creatingGroup ? 'dialog' : 'menu'}
        aria-label={getDisplayTabTitle(tab, t)}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="aether-pop-in surface-popover fixed w-64 max-h-[82vh] overflow-y-auto rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] p-1.5 text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        style={{ left: Math.max(8, menuX), top: Math.max(8, menuY) }}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleMenuKeyDown}
      >
        {isMultiSelect && (
          <div className="px-2.5 py-1.5 mb-1 border-b border-[var(--aether-tonal-surface-high)] flex items-center justify-between text-micro font-mono tabular-nums font-semibold text-[var(--aether-tonal-teal)]">
            <span>{targetTabs.length} {t('tabs.openTabs')}</span>
            <button
              type="button"
              role={itemRole}
              onClick={() => {
                clearTabSelection();
                close();
              }}
              className="text-micro font-sans text-chrome-muted hover:text-chrome"
            >
              {t('common.clear')}
            </button>
          </div>
        )}

        <MenuItem
          icon={<RotateCw className="w-3.5 h-3.5" />}
          label={t('ctx.reloadTab')}
          role={itemRole}
          onClick={() => {
            void Promise.all(
              targetTabs.map((item) => Promise.resolve(api.tabs.reload(item.id, false)))
            ).catch(() => showToast(t('common.actionFailed'), 'error'));
            close();
          }}
        />
        {!isMultiSelect && (
          <MenuItem
            icon={
              <Star
                className={`w-3.5 h-3.5 ${
                  existingBookmark ? 'text-[var(--aether-warning-fg)] fill-current' : ''
                }`}
              />
            }
            label={t('ctx.bookmarkTab')}
            role={itemRole}
            disabled={!canBookmark}
            onClick={() => void handleBookmarkTab()}
          />
        )}
        {!isMultiSelect && (
          <MenuItem
            icon={<Copy className="w-3.5 h-3.5" />}
            label={t('tabs.duplicate')}
            role={itemRole}
            onClick={() => {
              void Promise.resolve(api.tabs.duplicate(tab.id)).catch(() =>
                showToast(t('common.actionFailed'), 'error')
              );
              close();
            }}
          />
        )}
        <MenuItem
          icon={<Pin className="w-3.5 h-3.5" />}
          label={tab.isPinned ? t('tabs.unpin') : t('tabs.pin')}
          role={itemRole}
          onClick={() => {
            void Promise.all(
              targetTabs.map((item) => Promise.resolve(api.tabs.togglePin(item.id)))
            ).catch(() => showToast(t('common.actionFailed'), 'error'));
            clearTabSelection();
            close();
          }}
        />
        <MenuItem
          icon={
            tab.isMuted ? (
              <Volume2 className="w-3.5 h-3.5" />
            ) : (
              <VolumeX className="w-3.5 h-3.5" />
            )
          }
          label={tab.isMuted ? t('tabs.unmute') : t('tabs.mute')}
          role={itemRole}
          onClick={() => {
            void Promise.all(
              targetTabs.map((item) => Promise.resolve(api.tabs.toggleMute(item.id)))
            ).catch(() => showToast(t('common.actionFailed'), 'error'));
            close();
          }}
        />
        <MenuItem
          icon={
            tab.isHibernated ? (
              <Sun className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
            ) : (
              <Moon className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" />
            )
          }
          label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
          role={itemRole}
          onClick={() => {
            void Promise.all(
              targetTabs.map((item) =>
                Promise.resolve(
                  item.isHibernated ? api.tabs.wake(item.id) : api.tabs.hibernate(item.id)
                )
              )
            ).catch(() => showToast(t('common.actionFailed'), 'error'));
            close();
          }}
        />
        {!isMultiSelect && (
          <MenuItem
            icon={<Columns2 className="w-3.5 h-3.5" />}
            label={t('tabs.openSplit')}
            role={itemRole}
            onClick={() => {
              void Promise.resolve(api.splitView.enable(undefined, tab.id)).catch(() =>
                showToast(t('common.actionFailed'), 'error')
              );
              close();
            }}
          />
        )}
        {!isMultiSelect && (
          <MenuItem
            icon={<AppWindow className="w-3.5 h-3.5" />}
            label={t('tabs.moveToNewWindow')}
            role={itemRole}
            disabled={tabs.length <= 1}
            onClick={async () => {
              try {
                await api.tabs.detachToWindow(tab.id);
                close();
              } catch {
                showToast(t('common.actionFailed'), 'error');
              }
            }}
          />
        )}
        {!isMultiSelect && (
          <MenuItem
            icon={<Link2 className="w-3.5 h-3.5" />}
            label={t('tabs.copyUrl')}
            role={itemRole}
            disabled={!canBookmark}
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(tab.url);
                showToast(t('tabs.copiedUrl'), 'success');
                close();
              } catch {
                showToast(t('common.actionFailed'), 'error');
              }
            }}
          />
        )}

        {/* Reopen / Move Tab in Container / Workspace */}
        {otherWorkspaces.length > 0 && (
          <>
            <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
            <button
              type="button"
              role={itemRole}
              aria-expanded={showContainers}
              onClick={() => setShowContainers((s) => !s)}
              className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
            >
              <span className="flex items-center gap-2.5">
                <Layers className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
                <span>{t('containers.title')}</span>
              </span>
              <span className={`text-micro text-chrome-muted ${showContainers ? '' : 'inline-block rtl:rotate-180'}`}>
                {showContainers ? '▾' : '▸'}
              </span>
            </button>
            {showContainers && (
              <div className="px-1 pb-1 space-y-0.5">
                {otherWorkspaces.map((ws) => {
                  const wsLabel = getLocalizedWorkspaceName(ws, t);
                  return (
                  <div
                    key={ws.id}
                    className="flex items-center gap-1 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] px-2 py-1 transition-colors"
                  >
                    <button
                      type="button"
                      role={itemRole}
                      onClick={async () => {
                        try {
                          await Promise.all(
                            targetTabs.map((item) => api.tabs.moveToWorkspace(item.id, ws.id))
                          );
                          clearTabSelection();
                          showToast(wsLabel, 'info');
                          close();
                        } catch {
                          showToast(t('common.actionFailed'), 'error');
                        }
                      }}
                      className="flex items-center gap-2 flex-1 min-w-0 text-start"
                    >
                      <span
                        className="w-2.5 h-2.5 rounded-full shrink-0"
                        style={{ backgroundColor: getGroupColorHex(ws.color) }}
                      />
                      <span className="truncate text-micro font-medium">{wsLabel}</span>
                    </button>
                    {!isMultiSelect && (
                      <button
                        type="button"
                        role={itemRole}
                        aria-label={`${t('common.open')} → ${wsLabel}`}
                        title={`${t('common.open')} → ${wsLabel}`}
                        onClick={async () => {
                          try {
                            const created = await api.tabs.create({
                              url: tab.url,
                              workspaceId: ws.id,
                              isPrivate: ws.isPrivate,
                              activate: true,
                            });
                            await api.workspaces.switch(ws.id, created.id);
                            close();
                          } catch {
                            showToast(t('common.actionFailed'), 'error');
                          }
                        }}
                        className="p-1 rounded-ae-xs text-chrome-muted hover:text-accent shrink-0"
                      >
                        <ExternalLink className="w-3 h-3" />
                      </button>
                    )}
                  </div>
                  );
                })}
              </div>
            )}
          </>
        )}

        {/* Move to Folder submenu */}
        {(workspaceFolders.length > 0 || Boolean(tab.folderId)) && Boolean(api.tabs.setFolder) && (
          <>
            <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
            <button
              type="button"
              role={itemRole}
              aria-expanded={showFolders}
              onClick={() => setShowFolders((s) => !s)}
              className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
            >
              <span className="flex items-center gap-2.5">
                <Folder className="w-3.5 h-3.5 text-chrome-muted" />
                <span>{tl(t, 'tabs.moveToFolder', 'Move to Folder')}</span>
              </span>
              <span className={`text-micro text-chrome-muted ${showFolders ? '' : 'inline-block rtl:rotate-180'}`}>
                {showFolders ? '▾' : '▸'}
              </span>
            </button>
            {showFolders && (
              <div className="px-1 pb-1 space-y-0.5">
                {workspaceFolders.map((folder) => {
                  const assigned = tab.folderId === folder.id;
                  return (
                    <button
                      key={folder.id}
                      type="button"
                      role={itemRole}
                      onClick={() => {
                        const nextFolderId = !isMultiSelect && assigned ? null : folder.id;
                        void Promise.all(
                          targetTabs.map((item) =>
                            Promise.resolve(api.tabs.setFolder?.(item.id, nextFolderId))
                          )
                        )
                          .then(() => {
                            clearTabSelection();
                            close();
                          })
                          .catch(() => showToast(t('common.actionFailed'), 'error'));
                      }}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
                    >
                      <span
                        className="w-2.5 h-2.5 rounded-full shrink-0"
                        style={{
                          backgroundColor: folder.color
                            ? getGroupColorHex(folder.color)
                            : 'var(--aether-accent)',
                        }}
                      />
                      <span className="truncate flex-1 text-micro">{folder.name}</span>
                      {assigned && (
                        <span className="text-micro px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                          {t('common.active')}
                        </span>
                      )}
                    </button>
                  );
                })}
                {tab.folderId && (
                  <MenuItem
                    icon={<XCircle className="w-3.5 h-3.5" />}
                    label={tl(t, 'tabs.removeFromFolder', 'Remove from Folder')}
                    role={itemRole}
                    onClick={() => {
                      void Promise.all(
                        targetTabs.map((item) => Promise.resolve(api.tabs.setFolder?.(item.id, null)))
                      )
                        .then(() => {
                          clearTabSelection();
                          close();
                        })
                        .catch(() => showToast(t('common.actionFailed'), 'error'));
                    }}
                  />
                )}
              </div>
            )}
          </>
        )}

        <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />

        {/* Tab Group section */}
        <div className="px-2.5 py-1 text-micro font-semibold text-chrome-secondary">
          {t('tabs.tabGroup')}
        </div>
        {workspaceGroups.map((g) => (
          <button
            key={g.id}
            type="button"
            role={itemRole}
            onClick={() => {
              const nextGroupId = !isMultiSelect && tab.groupId === g.id ? null : g.id;
              void Promise.all(
                targetTabs.map((item) => Promise.resolve(api.tabs.setGroup(item.id, nextGroupId)))
              ).catch(() => showToast(t('common.actionFailed'), 'error'));
              clearTabSelection();
              close();
            }}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
          >
            <span
              className="w-2.5 h-2.5 rounded-full shrink-0"
              style={{ backgroundColor: getGroupColorHex(g.color) }}
            />
            <span className="truncate flex-1">{g.name}</span>
            {tab.groupId === g.id && (
              <span className="text-micro px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                {t('common.active')}
              </span>
            )}
          </button>
        ))}

        {tab.groupId && (
          <MenuItem
            icon={<XCircle className="w-3.5 h-3.5" />}
            label={t('tabs.removeFromGroup')}
            role={itemRole}
            onClick={() => {
              void Promise.all(
                targetTabs.map((item) => Promise.resolve(api.tabs.setGroup(item.id, null)))
              ).catch(() => showToast(t('common.actionFailed'), 'error'));
              clearTabSelection();
              close();
            }}
          />
        )}

        {!creatingGroup ? (
          <MenuItem
            icon={<FolderPlus className="w-3.5 h-3.5" />}
            label={t('tabs.newGroup')}
            role={itemRole}
            onClick={() => setCreatingGroup(true)}
          />
        ) : (
          <form onSubmit={handleCreateGroup} className="px-2.5 py-1.5 space-y-2">
            <input
              autoFocus
              value={groupName}
              onChange={(e) => setGroupName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault();
                  e.stopPropagation();
                  setCreatingGroup(false);
                  setGroupName('');
                }
              }}
              placeholder={t('tabs.groupNamePlaceholder')}
              aria-label={t('tabs.groupNamePlaceholder')}
              className="w-full px-2.5 py-1.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            />
            <div className="flex items-center gap-1.5 flex-wrap">
              {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
                const colorLabel = t(GROUP_COLOR_I18N_KEYS[c]) || TAB_GROUP_COLORS[c]?.label || c;
                const hex = getGroupColorHex(c);
                return (
                  <button
                    key={c}
                    type="button"
                    aria-label={colorLabel}
                    aria-pressed={groupColor === c}
                    onClick={() => setGroupColor(c)}
                    className={`w-4 h-4 rounded-full ${
                      groupColor === c ? 'ring-2 ring-[var(--aether-text)] scale-110' : ''
                    }`}
                    style={{ backgroundColor: hex }}
                    title={colorLabel}
                  />
                );
              })}
            </div>
            <button
              type="submit"
              className="w-full py-1.5 rounded-ae-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 transition-opacity"
            >
              {t('tabs.createAssign')}
            </button>
          </form>
        )}

        <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />

        <MenuItem
          icon={<RotateCcw className="w-3.5 h-3.5" />}
          label={t('tabs.reopenClosed')}
          role={itemRole}
          onClick={() => {
            void Promise.resolve(api.tabs.reopenClosed()).catch(() =>
              showToast(t('common.actionFailed'), 'error')
            );
            close();
          }}
        />
        {!isMultiSelect && (
          <>
            <MenuItem
              icon={<X className="w-3.5 h-3.5" />}
              label={t('tabs.closeLeft')}
              role={itemRole}
              disabled={leftClosableIds.length === 0}
              onClick={() => void handleCloseToLeft()}
            />
            <MenuItem
              icon={<X className="w-3.5 h-3.5" />}
              label={t('tabs.closeToRight')}
              role={itemRole}
              disabled={!hasTabsToRight}
              onClick={() => void handleCloseToRight()}
            />
            <MenuItem
              icon={<X className="w-3.5 h-3.5" />}
              label={t('tabs.closeOthers')}
              role={itemRole}
              disabled={
                workspaceTabs.length <= 1 ||
                workspaceTabs.every((x) => targetTabs.some((sel) => sel.id === x.id) || x.isPinned)
              }
              onClick={() => void handleCloseOthers()}
            />
            <MenuItem
              icon={<Copy className="w-3.5 h-3.5" />}
              label={t('tabs.closeDuplicates')}
              role={itemRole}
              disabled={duplicateTabIds.length === 0}
              onClick={() => void handleCloseDuplicates()}
            />
          </>
        )}
        {closableSelectedIds.length > 0 && (
          <MenuItem
            icon={<X className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />}
            label={
              isMultiSelect
                ? `${t('tabs.closeTab')} (${closableSelectedIds.length})`
                : t('tabs.closeTab')
            }
            role={itemRole}
            onClick={() => {
              requestBulkClose(closableSelectedIds.length, async () => {
                try {
                  if (closableSelectedIds.length === 1) {
                    await api.tabs.close(closableSelectedIds[0]!);
                  } else {
                    await api.tabs.closeMany(closableSelectedIds);
                  }
                  clearTabSelection();
                  close();
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              });
            }}
          />
        )}
        {pendingBulkClose && (
          <div
            role="alert"
            className="mt-1.5 p-2 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] space-y-2"
          >
            <p className="text-micro font-semibold text-[var(--aether-danger-fg)] text-center">
              {t('tabGroup.closeGroupConfirm', { count: pendingBulkClose.count })}
            </p>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => {
                  const action = pendingBulkClose.run;
                  setPendingBulkClose(null);
                  void action();
                }}
                className="aether-btn-danger flex-1 py-1 px-2 text-micro rounded-ae-md"
              >
                {t('tabs.closeTab')}
              </button>
              <button
                type="button"
                onClick={() => setPendingBulkClose(null)}
                className="aether-btn-secondary flex-1 py-1 px-2 text-micro rounded-ae-md"
              >
                {t('common.cancel')}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
    </FloatingLayerPortal>
  );
};

const MenuItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  role?: 'menuitem';
  disabled?: boolean;
  onClick: () => void;
}> = ({ icon, label, role = 'menuitem', disabled = false, onClick }) => (
  <button
    type="button"
    role={role}
    disabled={disabled}
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-ae-lg text-start transition-colors ${
      disabled ? 'opacity-40 cursor-not-allowed' : 'hover:bg-[var(--aether-tonal-surface-high)]'
    }`}
  >
    <span className="text-chrome-muted shrink-0">{icon}</span>
    <span className="truncate">{label}</span>
  </button>
);
