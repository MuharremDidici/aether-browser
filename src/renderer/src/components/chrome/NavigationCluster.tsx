import React, { useCallback, useEffect, useRef, useState } from 'react';
import { ArrowLeft, ArrowRight, Clock, RotateCw, X } from 'lucide-react';
import type { HistoryEntry } from '@shared/types';
import { useActiveTab, useApi, useOverlayActions, useTabsList } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';
import { SiteFavicon } from './SiteFavicon';
import { NavButton } from './ToolbarPrimitives';

export interface NavigationClusterProps {
  children?: React.ReactNode;
  className?: string;
}

/**
 * Shared Back / Forward / Reload(+Stop) navigation cluster with long-press and
 * right-click session history dropdown.
 */
export const NavigationCluster: React.FC<NavigationClusterProps> = React.memo(
  ({ children, className = '' }) => {
    const api = useApi();
    const { activeTab, activeTabId } = useActiveTab();
    const { activeWorkspace, activeWorkspaceId } = useTabsList();
    const { registerDismissHandler } = useOverlayActions();
    const { t } = useI18n();

    const [navHistoryMenu, setNavHistoryMenu] = useState<'back' | 'forward' | null>(null);
    const [navHistoryItems, setNavHistoryItems] = useState<HistoryEntry[]>([]);
    const backBtnRef = useRef<HTMLButtonElement>(null);
    const forwardBtnRef = useRef<HTMLButtonElement>(null);
    const longPressTimerRef = useRef<number | null>(null);
    const longPressTriggeredRef = useRef(false);

    const clearLongPress = useCallback(() => {
      if (longPressTimerRef.current !== null) {
        window.clearTimeout(longPressTimerRef.current);
        longPressTimerRef.current = null;
      }
    }, []);

    useEffect(() => clearLongPress, [clearLongPress]);

    useEffect(() => {
      if (!registerDismissHandler) return;
      return registerDismissHandler(() => setNavHistoryMenu(null));
    }, [registerDismissHandler]);

    const openNavHistoryMenu = useCallback(
      async (dir: 'back' | 'forward') => {
        setNavHistoryMenu(dir);
        try {
          let items: HistoryEntry[] = [];
          if (activeTabId && api.tabs.getNavHistory) {
            items = await api.tabs.getNavHistory(activeTabId, dir);
          }
          const isPrivateSession = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
          if (items.length === 0 && !isPrivateSession) {
            const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
            items = await api.history.query('', 12, wsFilter);
          }
          setNavHistoryItems(items);
        } catch {
          setNavHistoryItems([]);
        }
      },
      [
        api,
        activeTabId,
        activeTab?.isPrivate,
        activeWorkspace?.isPrivate,
        activeWorkspace?.strictIsolation,
        activeWorkspaceId,
      ]
    );

    const startLongPress = (dir: 'back' | 'forward', disabled: boolean) => {
      if (disabled) return;
      clearLongPress();
      longPressTriggeredRef.current = false;
      longPressTimerRef.current = window.setTimeout(() => {
        longPressTimerRef.current = null;
        longPressTriggeredRef.current = true;
        void openNavHistoryMenu(dir);
      }, 450);
    };

    return (
      <>
        <div className={`app-no-drag flex items-center gap-0.5 shrink-0 ${className}`}>
          <NavButton
            buttonRef={backBtnRef}
            label={t('toolbar.back')}
            disabled={!activeTab?.canGoBack}
            ariaExpanded={navHistoryMenu === 'back'}
            onPointerDown={(e) => {
              if (e.button === 0) startLongPress('back', !activeTab?.canGoBack);
            }}
            onPointerUp={clearLongPress}
            onPointerLeave={clearLongPress}
            onPointerCancel={clearLongPress}
            onContextMenu={(e) => {
              if (!activeTab?.canGoBack) return;
              e.preventDefault();
              void openNavHistoryMenu('back');
            }}
            onClick={() => {
              if (longPressTriggeredRef.current) {
                longPressTriggeredRef.current = false;
                return;
              }
              if (activeTabId) void api.tabs.goBack(activeTabId);
            }}
          >
            <ArrowLeft className="w-4 h-4 rtl:rotate-180" />
          </NavButton>

          <NavButton
            buttonRef={forwardBtnRef}
            label={t('toolbar.forward')}
            disabled={!activeTab?.canGoForward}
            ariaExpanded={navHistoryMenu === 'forward'}
            onPointerDown={(e) => {
              if (e.button === 0) startLongPress('forward', !activeTab?.canGoForward);
            }}
            onPointerUp={clearLongPress}
            onPointerLeave={clearLongPress}
            onPointerCancel={clearLongPress}
            onContextMenu={(e) => {
              if (!activeTab?.canGoForward) return;
              e.preventDefault();
              void openNavHistoryMenu('forward');
            }}
            onClick={() => {
              if (longPressTriggeredRef.current) {
                longPressTriggeredRef.current = false;
                return;
              }
              if (activeTabId) void api.tabs.goForward(activeTabId);
            }}
          >
            <ArrowRight className="w-4 h-4 rtl:rotate-180" />
          </NavButton>

          <NavButton
            label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
            onClick={(e) => {
              if (!activeTabId) return;
              if (activeTab?.isLoading) void api.tabs.stop(activeTabId);
              else void api.tabs.reload(activeTabId, e.shiftKey || e.ctrlKey || e.metaKey);
            }}
            onMouseDown={(e) => {
              if (e.button === 1) e.preventDefault();
            }}
            onAuxClick={(e) => {
              if (e.button === 1 && activeTabId) {
                e.preventDefault();
                void api.tabs.duplicate(activeTabId);
              }
            }}
          >
            {activeTab?.isLoading ? (
              <X className="w-4 h-4" />
            ) : (
              <RotateCw className="w-3.5 h-3.5" />
            )}
          </NavButton>

          {children}
        </div>

        <AnchoredPopover
          isOpen={navHistoryMenu !== null}
          onClose={() => setNavHistoryMenu(null)}
          anchorRef={navHistoryMenu === 'forward' ? forwardBtnRef : backBtnRef}
          align="start"
          widthClassName="w-72 max-w-[calc(100vw-16px)]"
          ariaLabel={t('history.title')}
          title={t('history.title')}
          icon={<Clock className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />}
        >
          <div className="p-1.5 space-y-0.5 text-caption text-chrome">
            {navHistoryItems.length === 0 ? (
              <div className="px-3 py-3 text-chrome-muted text-micro">{t('history.empty')}</div>
            ) : (
              navHistoryItems.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  onClick={(e) => {
                    setNavHistoryMenu(null);
                    if (e.ctrlKey || e.metaKey) {
                      void api.tabs.create({ url: entry.url, activate: false });
                    } else if (activeTabId) {
                      void api.tabs.navigate(activeTabId, entry.url);
                    } else {
                      void api.tabs.create({ url: entry.url, activate: true });
                    }
                  }}
                  onMouseDown={(e) => {
                    if (e.button === 1) e.preventDefault();
                  }}
                  onAuxClick={(e) => {
                    if (e.button === 1) {
                      e.preventDefault();
                      setNavHistoryMenu(null);
                      void api.tabs.create({ url: entry.url, activate: false });
                    }
                  }}
                  className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
                >
                  <SiteFavicon src={entry.favicon} />
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium">{entry.title || entry.url}</div>
                    <div className="truncate font-mono text-micro text-chrome-muted">{entry.url}</div>
                  </div>
                </button>
              ))
            )}
          </div>
        </AnchoredPopover>
      </>
    );
  }
);

NavigationCluster.displayName = 'NavigationCluster';
