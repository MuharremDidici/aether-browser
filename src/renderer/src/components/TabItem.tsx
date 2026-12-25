import React, { useCallback, useRef } from 'react';
import type { Tab } from '@shared/types';
import { getDisplayTabTitle } from '../utils/format';
import { useI18n } from '../i18n';
import { AetherPageMark, renderInternalPageIcon } from './chrome/SiteFavicon';
import { clearTabSelection, getSelectedTabIds } from './chrome/tab-item/tabSelectionStore';
import { TabItemHorizontal } from './chrome/tab-item/TabItemHorizontal';
import { TabItemVertical } from './chrome/tab-item/TabItemVertical';

export { getLocalizedWorkspaceName } from '../utils/workspace';
export { AetherPageMark, renderInternalPageIcon };
export {
  clearTabSelection,
  getSelectedTabIds,
  pruneTabSelection,
  resetTabSelectionForTests,
  selectTabRange,
  subscribeTabSelection,
  toggleTabSelection,
  useSelectedTabIds,
} from './chrome/tab-item/tabSelectionStore';

interface TabItemProps {
  tab: Tab;
  isActive: boolean;
  isSelected?: boolean;
  isInSplit: boolean;
  variant: 'horizontal' | 'vertical';
  capsule?: boolean;
  tabIndex?: number;
  collapsed?: boolean;
  favoriteTile?: boolean;
  reducedMotion?: boolean;
  groupColorHex?: string;
  islandColorHex?: string;
  workspaceColorHex?: string;
  unifiedMode?: boolean;
  inGroupContainer?: boolean;
  onActivate: (tabId: string) => void;
  onMultiSelect?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  onClose: (tabId: string) => void;
  onToggleMute: (tabId: string) => void;
  onSplitWithTab?: (tabId: string) => void;
  onContextMenu: (e: React.MouseEvent, tabId: string) => void;
  onPointerDownTab?: (e: React.PointerEvent<HTMLDivElement>, tab: Tab) => void;
  isDragging?: boolean;
  isDetaching?: boolean;
  dragStyle?: React.CSSProperties;
  dropIndicator?: 'before' | 'after' | null;
  onHoverStart?: (tab: Tab, rect: DOMRect) => void;
  onHoverEnd?: (tabId: string) => void;
}

export const TabItem: React.FC<TabItemProps> = React.memo(
  ({
    tab,
    isActive,
    isSelected = false,
    isInSplit,
    variant,
    capsule = false,
    tabIndex = 0,
    collapsed = false,
    favoriteTile = false,
    reducedMotion = false,
    groupColorHex,
    islandColorHex,
    workspaceColorHex,
    unifiedMode = false,
    inGroupContainer = false,
    onActivate,
    onMultiSelect,
    onClose,
    onToggleMute,
    onSplitWithTab,
    onContextMenu,
    onPointerDownTab,
    isDragging = false,
    isDetaching = false,
    dragStyle,
    dropIndicator = null,
    onHoverStart,
    onHoverEnd,
  }) => {
    const { t } = useI18n();
    const pointerActivatedTabIdRef = useRef<string | null>(null);

    const title = getDisplayTabTitle(tab, t);
    const isSleeping = Boolean(tab.isHibernated || tab.isSuspended);
    const sleepTooltip = tab.isHibernated
      ? t('tabs.hibernated')
      : tab.isSuspended
        ? t('eco.sleeping')
        : undefined;
    const accentLineColor = groupColorHex || islandColorHex || workspaceColorHex;

    const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button === 1 && !tab.isPinned) {
        e.preventDefault();
        return;
      }
      if (e.button !== 0) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest('.tab-action-btn')) return;
      if ((e.ctrlKey || e.metaKey || e.shiftKey) && onMultiSelect) {
        e.preventDefault();
        onMultiSelect(e, tab);
        return;
      }
      if (getSelectedTabIds().length > 0) {
        clearTabSelection();
      }
      if (!isActive) {
        pointerActivatedTabIdRef.current = tab.id;
        onActivate(tab.id);
      }
      onPointerDownTab?.(e, tab);
    };

    const handleClickActivate = useCallback(
      (tabId: string) => {
        if (pointerActivatedTabIdRef.current === tabId) {
          pointerActivatedTabIdRef.current = null;
          return;
        }
        if (!isActive) {
          onActivate(tabId);
        }
      },
      [isActive, onActivate]
    );

    const handleAuxClick = (e: React.MouseEvent) => {
      if (e.button === 1 && !tab.isPinned) {
        e.preventDefault();
        onClose(tab.id);
      }
    };

    const handleMouseEnter = (e: React.MouseEvent<HTMLDivElement>) => {
      onHoverStart?.(tab, e.currentTarget.getBoundingClientRect());
    };

    const handleMouseLeave = () => {
      onHoverEnd?.(tab.id);
    };

    const handleTriggerKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        onActivate(tab.id);
      }
    };

    if (variant === 'horizontal') {
      return (
        <TabItemHorizontal
          tab={tab}
          title={title}
          isActive={isActive}
          isSelected={isSelected}
          isInSplit={isInSplit}
          isSleeping={isSleeping}
          capsule={capsule}
          tabIndex={tabIndex}
          reducedMotion={reducedMotion}
          groupColorHex={groupColorHex}
          islandColorHex={islandColorHex}
          workspaceColorHex={workspaceColorHex}
          unifiedMode={unifiedMode}
          accentLineColor={accentLineColor}
          sleepTooltip={sleepTooltip}
          isDragging={isDragging}
          isDetaching={isDetaching}
          dragStyle={dragStyle}
          dropIndicator={dropIndicator}
          onPointerDown={handlePointerDown}
          onAuxClick={handleAuxClick}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onContextMenu={onContextMenu}
          onTriggerKeyDown={handleTriggerKeyDown}
          onActivate={handleClickActivate}
          onClose={onClose}
          onToggleMute={onToggleMute}
          t={t}
        />
      );
    }

    return (
      <TabItemVertical
        tab={tab}
        title={title}
        isActive={isActive}
        isSelected={isSelected}
        isInSplit={isInSplit}
        isSleeping={isSleeping}
        tabIndex={tabIndex}
        collapsed={collapsed}
        favoriteTile={favoriteTile}
        reducedMotion={reducedMotion}
        groupColorHex={groupColorHex}
        islandColorHex={islandColorHex}
        workspaceColorHex={workspaceColorHex}
        unifiedMode={unifiedMode}
        inGroupContainer={inGroupContainer}
        sleepTooltip={sleepTooltip}
        isDragging={isDragging}
        isDetaching={isDetaching}
        dragStyle={dragStyle}
        dropIndicator={dropIndicator}
        onPointerDown={handlePointerDown}
        onAuxClick={handleAuxClick}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onContextMenu={onContextMenu}
        onTriggerKeyDown={handleTriggerKeyDown}
        onActivate={onActivate}
        onClose={onClose}
        onToggleMute={onToggleMute}
        onSplitWithTab={onSplitWithTab}
        t={t}
      />
    );
  }
);

TabItem.displayName = 'TabItem';
