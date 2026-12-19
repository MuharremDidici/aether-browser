import React from 'react';
import { ChevronDown, ChevronRight, X } from 'lucide-react';
import type { TabGroup } from '@shared/types';
import { useI18n } from '../../../i18n';

interface VerticalTabGroupHeaderProps {
  group: TabGroup;
  totalCount: number;
  hex: string;
  isGroupCollapsed: boolean;
  verticalTabsCollapsed: boolean;
  dragStyle?: React.CSSProperties;
  onToggleCollapsed: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
}

export const VerticalTabGroupHeader: React.FC<VerticalTabGroupHeaderProps> = React.memo(
  ({
    group,
    totalCount,
    hex,
    isGroupCollapsed,
    verticalTabsCollapsed,
    dragStyle,
    onToggleCollapsed,
    onContextMenu,
  }) => {
    if (verticalTabsCollapsed) {
      return (
        <button
          type="button"
          title={`${group.name} (${totalCount})`}
          aria-label={`${group.name} (${totalCount})`}
          aria-expanded={!isGroupCollapsed}
          style={dragStyle}
          onClick={onToggleCollapsed}
          onContextMenu={onContextMenu}
          className="flex items-center justify-center gap-0.5 w-9 h-7 mx-auto rounded-lg hover:bg-chrome-hover transition-colors"
        >
          <span
            className="w-2.5 h-2.5 rounded-full shrink-0"
            style={{ backgroundColor: hex }}
          />
          <span className="text-[11px] font-bold text-chrome-muted tabular-nums">
            {totalCount}
          </span>
        </button>
      );
    }

    return (
      <button
        type="button"
        aria-expanded={!isGroupCollapsed}
        style={{
          backgroundColor: `${hex}24`,
          borderColor: `${hex}45`,
          ...dragStyle,
        }}
        onClick={onToggleCollapsed}
        onContextMenu={onContextMenu}
        className="flex items-center gap-1.5 w-full px-2 py-1 rounded-[8px] border text-[11px] font-semibold text-chrome hover:opacity-90 transition-opacity"
      >
        {isGroupCollapsed ? (
          <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
        ) : (
          <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
        )}
        <span className="w-2 h-2 rounded-full shrink-0" style={{ backgroundColor: hex }} />
        <span className="truncate flex-1 text-left">{group.name}</span>
        <span className="text-[11px] text-chrome-muted tabular-nums">{totalCount}</span>
      </button>
    );
  }
);
VerticalTabGroupHeader.displayName = 'VerticalTabGroupHeader';

interface VerticalIslandHeaderProps {
  islandKey: string;
  count: number;
  colorHex: string;
  isCollapsed: boolean;
  dragStyle?: React.CSSProperties;
  onToggleCollapsed: () => void;
  onUngroup: () => void;
}

export const VerticalIslandHeader: React.FC<VerticalIslandHeaderProps> = React.memo(
  ({
    islandKey,
    count,
    colorHex,
    isCollapsed,
    dragStyle,
    onToggleCollapsed,
    onUngroup,
  }) => {
    const { t } = useI18n();
    const shortLabel = islandKey.split('.')[0] || islandKey;

    return (
      <div
        className="flex items-center gap-1 px-1.5 py-0.5 rounded-[7px] border"
        style={{
          backgroundColor: `${colorHex}24`,
          borderColor: `${colorHex}45`,
          ...dragStyle,
        }}
      >
        <button
          type="button"
          aria-expanded={!isCollapsed}
          title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${islandKey} (${count})`}
          onClick={onToggleCollapsed}
          className="flex items-center gap-1.5 flex-1 min-w-0 text-left text-[11px] font-semibold text-chrome hover:text-accent"
        >
          {isCollapsed ? (
            <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0" />
          ) : (
            <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
          )}
          <span
            className="w-2 h-2 rounded-full shrink-0"
            style={{ backgroundColor: colorHex }}
          />
          <span className="truncate capitalize">{shortLabel}</span>
          <span className="text-[11px] text-chrome-muted tabular-nums shrink-0">{count}</span>
        </button>
        <button
          type="button"
          aria-label={t('islands.ungroup')}
          title={t('islands.ungroup')}
          onClick={(e) => {
            e.stopPropagation();
            onUngroup();
          }}
          className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
        >
          <X className="w-3 h-3" />
        </button>
      </div>
    );
  }
);
VerticalIslandHeader.displayName = 'VerticalIslandHeader';
