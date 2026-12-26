import React, { useMemo } from 'react';
import { ChevronDown, ChevronLeft, ChevronRight, Layers, Plus } from 'lucide-react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import { isRtlLocaleCode, useI18n } from '../../i18n';
import { moveTabByOffset } from '../../hooks/useTabDrag';
import { getSplitPaneTabIds } from '../../utils/splitView';
import { TabDragGhost, TabHoverCard } from '../TabHoverCard';
import { TabGroupContextMenu } from '../TabGroupContextMenu';
import { TabIslandContextMenu } from './TabIslandContextMenu';
import { useHorizontalTabStrip } from './horizontal-tabs/useHorizontalTabStrip';
import {
  buildHorizontalPinnedTabs,
  buildHorizontalUnpinnedItems,
} from './horizontal-tabs/HorizontalTabGroupItems';

export interface HorizontalTabStripProps {
  /** Render floating capsule tabs (`UnifiedIslandBar`) vs connected deck tabs (`Titlebar`). */
  capsule?: boolean;
  className?: string;
}

/**
 * Shared horizontal tab strip with pinned tabs, manual groups, domain islands,
 * drag-reorder/detach, scroll chevrons, hover preview cards, and keyboard roving tabIndex.
 */
export const HorizontalTabStrip: React.FC<HorizontalTabStripProps> = React.memo(
  ({ capsule = false, className = '' }) => {
    const { t, lang } = useI18n();
    const s = useHorizontalTabStrip();
    const effectiveShortcuts = useMemo(
      () => resolveEffectiveShortcuts(s.settings.shortcutOverrides),
      [s.settings.shortcutOverrides]
    );
    const newTabShortcut = effectiveShortcuts['tab.new'] || 'Ctrl+T';
    const tabSearchShortcut = effectiveShortcuts['tab.search'] || 'Ctrl+Shift+A';
    const isRtl = isRtlLocaleCode(lang);

    const renderedHorizontalItems = useMemo(
      () =>
        buildHorizontalUnpinnedItems({
          api: s.api,
          capsule,
          ecoReducedMotion: s.ecoReducedMotion,
          unpinnedTabs: s.unpinnedTabs,
          visibleUnpinnedIds: s.visibleUnpinnedIds,
          groupMap: s.groupMap,
          activeTabId: s.activeTabId,
          focusableTabId: s.focusableTabId,
          selectedSet: s.selectedSet,
          splitView: s.splitView,
          autoTabIslands: s.settings.autoTabIslands,
          ungroupedDomains: s.ungroupedDomains,
          collapsedIslands: s.collapsedIslands,
          toggleIslandCollapsed: s.toggleIslandCollapsed,
          ungroupIslandDomain: s.ungroupIslandDomain,
          workspaceColorHex: s.workspaceColorHex,
          workspaceColorById: s.workspaceColorById,
          isUnifiedStrip: s.isUnifiedStrip,
          onActivate: s.handleActivate,
          onMultiSelect: s.handleMultiSelect,
          onClose: s.handleClose,
          onToggleMute: s.handleToggleMute,
          onContextMenu: s.handleContextMenu,
          setTabContextMenu: s.setTabContextMenu,
          setGroupContextMenu: s.setGroupContextMenu,
          setIslandContextMenu: s.setIslandContextMenu,
          dragState: s.dragState,
          onPointerDownTab: s.handleTabPointerDown,
          onHoverStart: s.handleHoverStart,
          onHoverEnd: s.handleHoverEnd,
          t,
        }),
      [
        s.api,
        capsule,
        s.ecoReducedMotion,
        s.unpinnedTabs,
        s.visibleUnpinnedIds,
        s.groupMap,
        s.activeTabId,
        s.focusableTabId,
        s.selectedSet,
        s.splitView,
        s.settings.autoTabIslands,
        s.ungroupedDomains,
        s.collapsedIslands,
        s.toggleIslandCollapsed,
        s.ungroupIslandDomain,
        s.workspaceColorHex,
        s.workspaceColorById,
        s.isUnifiedStrip,
        s.handleActivate,
        s.handleMultiSelect,
        s.handleClose,
        s.handleToggleMute,
        s.handleContextMenu,
        s.setTabContextMenu,
        s.setGroupContextMenu,
        s.setIslandContextMenu,
        s.dragState,
        s.handleTabPointerDown,
        s.handleHoverStart,
        s.handleHoverEnd,
        t,
      ]
    );

    const renderedPinnedTabs = useMemo(
      () =>
        buildHorizontalPinnedTabs({
          capsule,
          pinnedTabs: s.pinnedTabs,
          pinnedIds: s.pinnedIds,
          activeTabId: s.activeTabId,
          focusableTabId: s.focusableTabId,
          selectedSet: s.selectedSet,
          splitView: s.splitView,
          ecoReducedMotion: s.ecoReducedMotion,
          workspaceColorHex: s.workspaceColorHex,
          workspaceColorById: s.workspaceColorById,
          isUnifiedStrip: s.isUnifiedStrip,
          onActivate: s.handleActivate,
          onMultiSelect: s.handleMultiSelect,
          onClose: s.handleClose,
          onToggleMute: s.handleToggleMute,
          onContextMenu: s.handleContextMenu,
          onPointerDownTab: s.handleTabPointerDown,
          dragState: s.dragState,
          onHoverStart: s.handleHoverStart,
          onHoverEnd: s.handleHoverEnd,
        }),
      [
        capsule,
        s.pinnedTabs,
        s.pinnedIds,
        s.activeTabId,
        s.focusableTabId,
        s.selectedSet,
        s.splitView,
        s.ecoReducedMotion,
        s.workspaceColorHex,
        s.workspaceColorById,
        s.isUnifiedStrip,
        s.handleActivate,
        s.handleMultiSelect,
        s.handleClose,
        s.handleToggleMute,
        s.handleContextMenu,
        s.handleTabPointerDown,
        s.dragState,
        s.handleHoverStart,
        s.handleHoverEnd,
      ]
    );

    return (
      <>
        <div
          className={`relative flex flex-1 h-full ${
            capsule ? 'items-center min-w-[120px] gap-1' : 'items-end min-w-0 gap-0.5'
          } ${className}`}
        >
          {(isRtl ? s.scrollState.canRight : s.scrollState.canLeft) && (
            <button
              type="button"
              aria-label={isRtl ? t('tabs.scrollRight') : t('tabs.scrollLeft')}
              title={isRtl ? t('tabs.scrollRight') : t('tabs.scrollLeft')}
              onClick={() =>
                s.tabStripRef.current?.scrollBy({
                  left: isRtl ? 220 : -220,
                  behavior: s.ecoReducedMotion ? 'auto' : 'smooth',
                })
              }
              className={`app-no-drag btn-ghost w-6 min-w-6 min-h-6 rounded-ae-lg shrink-0 hover:bg-tonal-surface-high ${
                capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-5px)] mb-[2px]'
              }`}
            >
              <ChevronLeft className="w-3.5 h-3.5 rtl:rotate-180" strokeWidth={1.75} />
            </button>
          )}
          <div
            ref={s.tabStripRef}
            onWheel={(e) => {
              const el = s.tabStripRef.current;
              if (!el || el.scrollWidth <= el.clientWidth) return;
              if (Math.abs(e.deltaY) > 0) {
                e.preventDefault();
                const rtl =
                  typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
                el.scrollLeft += rtl ? -e.deltaY : e.deltaY;
              }
            }}
            onAuxClick={async (e) => {
              if (e.button !== 1) return;
              const target = e.target as HTMLElement | null;
              if (target?.closest('[role="tab"], button')) return;
              e.preventDefault();
              await s.api.tabs.create({ activate: true });
              s.focusOmnibox();
            }}
            className={`relative flex min-w-0 flex-1 h-full overflow-x-auto no-scrollbar px-1 rounded-ae-lg transition-colors ${
              capsule ? 'items-center gap-1' : 'items-end gap-0.5'
            } ${s.externalDropPreview.active ? 'ring-2 ring-inset ring-accent bg-accent-soft/50' : ''}`}
          >
            {s.externalDropPreview.active && (
              <div
                aria-hidden="true"
                className={`pointer-events-none absolute w-0.5 bg-accent rounded-full shadow-ae-focus z-chromeOverlay ${
                  capsule ? 'top-1.5 bottom-1.5' : 'top-1 bottom-1'
                }`}
                style={{
                  insetInlineStart: `calc(${Math.max(0.02, Math.min(0.98, s.externalDropPreview.ratio ?? 0.5)) * 100}%)`,
                }}
              />
            )}

            <div
              role="tablist"
              aria-orientation="horizontal"
              aria-label={t('tabs.tabListLabel')}
              onKeyDown={(e) => {
                const strip = s.tabStripRef.current;
                if (!strip) return;
                const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
                if (!current) return;
                const currentTabId = current.closest<HTMLElement>('[data-tab-id]')?.dataset.tabId;
                const rtl =
                  typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';

                // UX-04: Delete closes the focused non-pinned tab
                if (e.key === 'Delete' && currentTabId) {
                  const targetTab = s.stripTabs.find((item) => item.id === currentTabId);
                  if (targetTab && !targetTab.isPinned) {
                    e.preventDefault();
                    void s.handleClose(targetTab.id);
                  }
                  return;
                }

                // UX-04: Alt+Shift+ArrowLeft/Right reorders the focused tab (mirrored in RTL)
                if (
                  e.altKey &&
                  e.shiftKey &&
                  (e.key === 'ArrowLeft' || e.key === 'ArrowRight') &&
                  currentTabId
                ) {
                  e.preventDefault();
                  const offset =
                    e.key === 'ArrowRight' ? (rtl ? -1 : 1) : rtl ? 1 : -1;
                  moveTabByOffset(s.stripTabs, currentTabId, offset, s.handleReorder);
                  return;
                }

                if (
                  e.key !== 'ArrowLeft' &&
                  e.key !== 'ArrowRight' &&
                  e.key !== 'Home' &&
                  e.key !== 'End'
                ) {
                  return;
                }
                const tabsEls = Array.from(strip.querySelectorAll<HTMLElement>('[role="tab"]'));
                if (tabsEls.length === 0) return;
                const idx = tabsEls.indexOf(current);
                if (idx === -1) return;
                e.preventDefault();
                let nextIdx = idx;
                if (e.key === 'ArrowRight') {
                  nextIdx = rtl
                    ? (idx - 1 + tabsEls.length) % tabsEls.length
                    : (idx + 1) % tabsEls.length;
                } else if (e.key === 'ArrowLeft') {
                  nextIdx = rtl
                    ? (idx + 1) % tabsEls.length
                    : (idx - 1 + tabsEls.length) % tabsEls.length;
                } else if (e.key === 'Home') {
                  nextIdx = 0;
                } else if (e.key === 'End') {
                  nextIdx = tabsEls.length - 1;
                }
                tabsEls[nextIdx]?.focus();
              }}
              className={
                capsule ? 'flex items-center gap-1 shrink-0' : 'flex items-end gap-0.5 h-full shrink-0'
              }
            >
              {renderedPinnedTabs}

              {s.pinnedTabs.length > 0 && s.unpinnedTabs.length > 0 && (
                <div
                  className={`w-px h-4 bg-[var(--aether-border-strong)] shrink-0 ${
                    capsule ? 'mx-0.5' : 'mb-2 mx-1'
                  }`}
                />
              )}

              {renderedHorizontalItems}
            </div>

            {s.settings.autoTabIslands && s.ungroupedDomains.length > 0 && (
              <button
                type="button"
                aria-label={t('islands.regroupAll')}
                title={t('islands.regroupAll')}
                onClick={s.regroupAllIslands}
                className={`app-no-drag btn-ghost px-1.5 rounded-ae-lg text-caption gap-1 shrink-0 hover:bg-tonal-surface-high ${
                  capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-7px)] mb-[3px]'
                }`}
              >
                <Layers className="w-3 h-3 text-tonal-teal" strokeWidth={1.75} />
                {!capsule && <span className="hidden xl:inline">{t('islands.regroupAll')}</span>}
              </button>
            )}

            <button
              type="button"
              aria-label={t('tabs.newTab')}
              title={`${t('tabs.newTab')} (${newTabShortcut})`}
              onClick={async () => {
                await s.api.tabs.create({ activate: true });
                s.focusOmnibox();
              }}
              className={`app-no-drag sticky end-0 z-chromeOverlay btn-ghost w-7 h-7 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface-low)_95%,transparent)] text-chrome-secondary hover:text-chrome hover:bg-tonal-surface-high shrink-0 ${
                capsule ? 'ms-0.5' : 'mb-[3px] ms-1'
              }`}
            >
              <Plus className="w-4 h-4" strokeWidth={1.75} />
            </button>
            {capsule && (
              <button
                type="button"
                data-tab-search-trigger="true"
                aria-label={t('tabs.searchTabs')}
                aria-expanded={s.activePopover === 'tab-search'}
                title={`${t('tabs.searchTabs')} (${tabSearchShortcut})`}
                onClick={() =>
                  s.setActivePopover(s.activePopover === 'tab-search' ? 'none' : 'tab-search')
                }
                className={`app-no-drag btn-ghost w-7 h-7 rounded-ae-lg shrink-0 hover:bg-tonal-surface-high ${
                  s.activePopover === 'tab-search'
                    ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                    : 'text-chrome-muted hover:text-chrome'
                }`}
              >
                <ChevronDown className="w-3.5 h-3.5" strokeWidth={1.75} />
              </button>
            )}
          </div>
          {(isRtl ? s.scrollState.canLeft : s.scrollState.canRight) && (
            <button
              type="button"
              aria-label={isRtl ? t('tabs.scrollLeft') : t('tabs.scrollRight')}
              title={isRtl ? t('tabs.scrollLeft') : t('tabs.scrollRight')}
              onClick={() =>
                s.tabStripRef.current?.scrollBy({
                  left: isRtl ? -220 : 220,
                  behavior: s.ecoReducedMotion ? 'auto' : 'smooth',
                })
              }
              className={`app-no-drag btn-ghost w-6 min-w-6 min-h-6 rounded-ae-lg shrink-0 hover:bg-tonal-surface-high ${
                capsule ? 'h-7' : 'h-[calc(var(--aether-tab-h,34px)-5px)] mb-[2px]'
              }`}
            >
              <ChevronRight className="w-3.5 h-3.5 rtl:rotate-180" strokeWidth={1.75} />
            </button>
          )}
          <div className="min-w-[32px] h-full shrink-0" />
        </div>

        {s.hoveredTab && s.hoverInfo && !s.dragState && (
          <TabHoverCard
            tab={s.hoveredTab}
            anchorRect={s.hoverInfo.rect}
            orientation="horizontal"
            workspace={s.workspaces.find((w) => w.id === s.hoveredTab!.workspaceId) ?? null}
            isInSplit={
              s.splitView.enabled && getSplitPaneTabIds(s.splitView).includes(s.hoveredTab.id)
            }
          />
        )}

        {s.dragState?.isDetaching && (
          <TabDragGhost
            tab={s.dragState.tab}
            clientX={s.dragState.clientX}
            clientY={s.dragState.clientY}
            isDetaching={s.dragState.isDetaching}
          />
        )}

        <TabGroupContextMenu
          state={s.groupContextMenu}
          onClose={() => s.setGroupContextMenu(null)}
        />
        <TabIslandContextMenu
          state={s.islandContextMenu}
          onClose={() => s.setIslandContextMenu(null)}
          onToggleCollapsed={s.toggleIslandCollapsed}
          onUngroup={s.ungroupIslandDomain}
        />
      </>
    );
  }
);

HorizontalTabStrip.displayName = 'HorizontalTabStrip';
