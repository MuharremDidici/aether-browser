import React, { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  AppWindow,
  ArrowLeft,
  ArrowRight,
  Columns2,
  Copy,
  Eye,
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
} from 'lucide-react';
import { BOOKMARKS_BAR_FOLDER_ID } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { TabGroupColor } from '@shared/types';
import {
  SettingsCoreContext,
  useActiveTab,
  useApi,
  useBookmarks,
  useCapabilities,
  useModalOverlayState,
  useOverlayActions,
  useTabsActions,
  useTabsList,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import { computeTabMoveTarget, moveTabByOffset } from '../hooks/useTabDrag';
import { getDisplayTabTitle, isInternalUrl } from '../utils/format';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { clearTabSelection, useSelectedTabIds } from './TabItem';
import {
  TabContextMenuFolders,
  TabContextMenuGroups,
  TabContextMenuItem,
  TabContextMenuWorkspaces,
} from './chrome/tab-context-menu/TabContextMenuSubmenus';

export const TabContextMenu: React.FC = () => {
  const api = useApi();
  const capabilities = useCapabilities();
  const {
    tabs,
    workspaceTabs,
    tabGroups,
    tabFolders = [],
    workspaces,
    activeWorkspaceId,
  } = useTabsList();
  const { activeTabId } = useActiveTab();
  const { closeTabsToRight } = useTabsActions();
  const { bookmarks, refreshBookmarks } = useBookmarks();
  const { tabContextMenu } = useModalOverlayState();
  const { setTabContextMenu, registerDismissHandler, openGlance } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const settingsCore = useContext(SettingsCoreContext);
  const selectedTabIds = useSelectedTabIds();

  const shortcuts = useMemo(
    () => resolveEffectiveShortcuts(settingsCore?.settings?.shortcutOverrides),
    [settingsCore?.settings?.shortcutOverrides]
  );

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
  useModalInert(Boolean(tabContextMenu), menuRef);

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

  const workspaceGroups = tabGroups.filter((g) => g.workspaceId === tab.workspaceId);
  const workspaceFolders = tabFolders.filter((f) => f.workspaceId === tab.workspaceId);
  const otherWorkspaces = workspaces.filter((w) => w.id !== tab.workspaceId);
  const tabIndex = workspaceTabs.findIndex((x) => x.id === tab.id);
  const leftClosableIds =
    tabIndex > 0 ? workspaceTabs.slice(0, tabIndex).filter((x) => !x.isPinned).map((x) => x.id) : [];
  const hasTabsToRight =
    tabIndex !== -1 && workspaceTabs.slice(tabIndex + 1).some((x) => !x.isPinned);
  const canMoveEarlier = computeTabMoveTarget(workspaceTabs, tab.id, -1) !== null;
  const canMoveLater = computeTabMoveTarget(workspaceTabs, tab.id, 1) !== null;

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
      const created = await api.groups.create(name, groupColor, tab.workspaceId || activeWorkspaceId);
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
          aria-modal={creatingGroup ? 'true' : undefined}
          aria-label={getDisplayTabTitle(tab, t)}
          data-aether-cutout="true"
          data-cutout-interactive="true"
          className="aether-pop-in surface-popover fixed w-64 max-h-[82vh] overflow-y-auto rounded-ae-2xl bg-tonal-surface-low p-1.5 text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          style={{ left: Math.max(8, menuX), top: Math.max(8, menuY) }}
          onClick={(e) => e.stopPropagation()}
          onKeyDown={handleMenuKeyDown}
        >
          {isMultiSelect && (
            <div className="px-2.5 py-1.5 mb-1 border-b border-tonal-surface-high flex items-center justify-between text-caption font-mono tabular-nums font-semibold text-tonal-teal">
              <span>{targetTabs.length} {t('tabs.openTabs')}</span>
              <button
                type="button"
                role={itemRole}
                onClick={() => {
                  clearTabSelection();
                  close();
                }}
                className="text-caption font-sans text-chrome-muted hover:text-chrome"
              >
                {t('common.clear')}
              </button>
            </div>
          )}

          <TabContextMenuItem
            icon={<RotateCw className="w-3.5 h-3.5" />}
            label={t('ctx.reloadTab')}
            shortcut={shortcuts['nav.reload'] || undefined}
            role={itemRole}
            onClick={() => {
              void Promise.all(
                targetTabs.map((item) => Promise.resolve(api.tabs.reload(item.id, false)))
              ).catch(() => showToast(t('common.actionFailed'), 'error'));
              close();
            }}
          />
          {!isMultiSelect && (
            <TabContextMenuItem
              icon={
                <Star
                  className={`w-3.5 h-3.5 ${
                    existingBookmark ? 'text-[var(--aether-warning-fg)] fill-current' : ''
                  }`}
                />
              }
              label={t('ctx.bookmarkTab')}
              shortcut={shortcuts['tools.bookmark'] || undefined}
              role={itemRole}
              disabled={!canBookmark}
              onClick={() => void handleBookmarkTab()}
            />
          )}
          {!isMultiSelect && (
            <TabContextMenuItem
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
          <TabContextMenuItem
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
          <TabContextMenuItem
            icon={
              tab.isMuted ? (
                <Volume2 className="w-3.5 h-3.5" />
              ) : (
                <VolumeX className="w-3.5 h-3.5" />
              )
            }
            label={tab.isMuted ? t('tabs.unmute') : t('tabs.mute')}
            shortcut={shortcuts['tab.mute'] || undefined}
            role={itemRole}
            onClick={() => {
              void Promise.all(
                targetTabs.map((item) => Promise.resolve(api.tabs.toggleMute(item.id)))
              ).catch(() => showToast(t('common.actionFailed'), 'error'));
              close();
            }}
          />
          <TabContextMenuItem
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
            <>
              <div className="my-1 h-px mx-1.5 bg-tonal-surface-high" />
              <TabContextMenuItem
                icon={<ArrowLeft className="w-3.5 h-3.5 rtl:rotate-180" />}
                label={t('tabs.moveEarlier')}
                role={itemRole}
                disabled={!canMoveEarlier}
                onClick={() => {
                  moveTabByOffset(workspaceTabs, tab.id, -1, (from, to, after) =>
                    fireAndForgetIpc(api.tabs.reorder(from, to, after), {
                      label: 'TabContextMenu.reorderEarlier',
                      notify: showToast,
                      errorMessage: t('common.actionFailed'),
                    })
                  );
                  close();
                }}
              />
              <TabContextMenuItem
                icon={<ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" />}
                label={t('tabs.moveLater')}
                role={itemRole}
                disabled={!canMoveLater}
                onClick={() => {
                  moveTabByOffset(workspaceTabs, tab.id, 1, (from, to, after) =>
                    fireAndForgetIpc(api.tabs.reorder(from, to, after), {
                      label: 'TabContextMenu.reorderLater',
                      notify: showToast,
                      errorMessage: t('common.actionFailed'),
                    })
                  );
                  close();
                }}
              />
              <TabContextMenuItem
                icon={<Columns2 className="w-3.5 h-3.5" />}
                label={t('tabs.openSplit')}
                shortcut={shortcuts['view.splitView'] || undefined}
                role={itemRole}
                onClick={() => {
                  void Promise.resolve(api.splitView.enable(undefined, tab.id)).catch(() =>
                    showToast(t('common.actionFailed'), 'error')
                  );
                  close();
                }}
              />
              {capabilities.glanceEnabled && (
                <TabContextMenuItem
                  icon={<Eye className="w-3.5 h-3.5 text-tonal-teal" />}
                  label={t('glance.title')}
                  shortcut={shortcuts['view.glance'] || undefined}
                  role={itemRole}
                  disabled={!canBookmark}
                  onClick={() => {
                    close();
                    void openGlance?.(tab.url, tab.id);
                  }}
                />
              )}
              <TabContextMenuItem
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
              <TabContextMenuItem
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
            </>
          )}

          <TabContextMenuWorkspaces
            api={api}
            tab={tab}
            targetTabs={targetTabs}
            otherWorkspaces={otherWorkspaces}
            isMultiSelect={isMultiSelect}
            showContainers={showContainers}
            setShowContainers={setShowContainers}
            itemRole={itemRole}
            close={close}
            showToast={showToast}
            t={t}
          />

          <TabContextMenuFolders
            api={api}
            tab={tab}
            targetTabs={targetTabs}
            workspaceFolders={workspaceFolders}
            isMultiSelect={isMultiSelect}
            showFolders={showFolders}
            setShowFolders={setShowFolders}
            itemRole={itemRole}
            close={close}
            showToast={showToast}
            t={t}
          />

          <TabContextMenuGroups
            api={api}
            tab={tab}
            targetTabs={targetTabs}
            workspaceGroups={workspaceGroups}
            isMultiSelect={isMultiSelect}
            creatingGroup={creatingGroup}
            setCreatingGroup={setCreatingGroup}
            groupName={groupName}
            setGroupName={setGroupName}
            groupColor={groupColor}
            setGroupColor={setGroupColor}
            handleCreateGroup={handleCreateGroup}
            itemRole={itemRole}
            close={close}
            showToast={showToast}
            t={t}
          />

          <div className="my-1 h-px mx-1.5 bg-tonal-surface-high" />

          <TabContextMenuItem
            icon={<RotateCcw className="w-3.5 h-3.5" />}
            label={t('tabs.reopenClosed')}
            shortcut={shortcuts['tab.reopen'] || undefined}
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
              <TabContextMenuItem
                icon={<X className="w-3.5 h-3.5" />}
                label={t('tabs.closeLeft')}
                role={itemRole}
                disabled={leftClosableIds.length === 0}
                onClick={() => void handleCloseToLeft()}
              />
              <TabContextMenuItem
                icon={<X className="w-3.5 h-3.5" />}
                label={t('tabs.closeToRight')}
                role={itemRole}
                disabled={!hasTabsToRight}
                onClick={() => void handleCloseToRight()}
              />
              <TabContextMenuItem
                icon={<X className="w-3.5 h-3.5" />}
                label={t('tabs.closeOthers')}
                role={itemRole}
                disabled={
                  workspaceTabs.length <= 1 ||
                  workspaceTabs.every((x) => targetTabs.some((sel) => sel.id === x.id) || x.isPinned)
                }
                onClick={() => void handleCloseOthers()}
              />
              <TabContextMenuItem
                icon={<Copy className="w-3.5 h-3.5" />}
                label={t('tabs.closeDuplicates')}
                role={itemRole}
                disabled={duplicateTabIds.length === 0}
                onClick={() => void handleCloseDuplicates()}
              />
            </>
          )}
          {closableSelectedIds.length > 0 && (
            <TabContextMenuItem
              icon={<X className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />}
              label={
                isMultiSelect
                  ? `${t('tabs.closeTab')} (${closableSelectedIds.length})`
                  : t('tabs.closeTab')
              }
              shortcut={!isMultiSelect ? shortcuts['tab.close'] || undefined : undefined}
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
              className="mt-1.5 p-2 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-status-danger-border space-y-2"
            >
              <p className="text-caption font-semibold text-[var(--aether-danger-fg)] text-center">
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
                  className="aether-btn-danger flex-1 py-1 px-2 text-caption rounded-ae-md"
                >
                  {t('tabs.closeTab')}
                </button>
                <button
                  type="button"
                  onClick={() => setPendingBulkClose(null)}
                  className="aether-btn-secondary flex-1 py-1 px-2 text-caption rounded-ae-md"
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
