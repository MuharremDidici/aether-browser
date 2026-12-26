import React from 'react';
import { ChevronDown, ChevronRight, MoreHorizontal, Plus, Ungroup } from 'lucide-react';
import type { Tab, TabGroup } from '@shared/types';
import { tl, useI18n } from '../../../i18n';
import { deriveIslandDisplayLabel } from '../../../store/tabIslands';
import { getDisplayTabTitle } from '../../../utils/format';
import { SiteFavicon } from '../SiteFavicon';

interface VerticalTabGroupHeaderProps {
  group: TabGroup;
  totalCount: number;
  hex: string;
  memberTabs?: Tab[];
  isGroupCollapsed: boolean;
  verticalTabsCollapsed: boolean;
  isDropTarget?: boolean;
  dragStyle?: React.CSSProperties;
  onToggleCollapsed: () => void;
  onContextMenu: (e: React.MouseEvent) => void;
  onOpenMenu?: (x: number, y: number) => void;
  onCreateTabInGroup?: (groupId: string) => void;
}

export const VerticalTabGroupHeader: React.FC<VerticalTabGroupHeaderProps> = React.memo(
  ({
    group,
    totalCount,
    hex,
    memberTabs,
    isGroupCollapsed,
    verticalTabsCollapsed,
    isDropTarget = false,
    dragStyle,
    onToggleCollapsed,
    onContextMenu,
    onOpenMenu,
    onCreateTabInGroup,
  }) => {
    const { t } = useI18n();
    const previewTabs = isGroupCollapsed && memberTabs ? memberTabs.slice(0, 3) : [];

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
          className="flex items-center justify-center gap-0.5 w-9 h-7 mx-auto rounded-ae-lg hover:bg-chrome-hover transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          {isDropTarget ? (
            <Plus className="w-3.5 h-3.5 shrink-0 text-chrome" strokeWidth={1.75} style={{ color: hex }} />
          ) : (
            <>
              <span
                className="w-2.5 h-2.5 rounded-full shrink-0"
                style={{ backgroundColor: hex }}
              />
              <span className="text-micro font-bold text-chrome-muted tabular-nums">
                {totalCount}
              </span>
            </>
          )}
        </button>
      );
    }

    return (
      <div
        style={dragStyle}
        onContextMenu={onContextMenu}
        className="group/grp relative flex items-center gap-1 w-full px-1.5 py-1 rounded-ae-md transition-colors"
      >
        <button
          type="button"
          aria-expanded={!isGroupCollapsed}
          onClick={onToggleCollapsed}
          onContextMenu={onContextMenu}
          className="flex items-center gap-1.5 flex-1 min-w-0 text-start rounded-ae-sm py-0.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
        >
          {isGroupCollapsed ? (
            <ChevronRight className="w-3 h-3 text-chrome-muted shrink-0 rtl:rotate-180" strokeWidth={1.75} />
          ) : (
            <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" strokeWidth={1.75} />
          )}
          <span
            aria-hidden="true"
            className="w-2 h-2 rounded-full shrink-0"
            style={{ backgroundColor: hex }}
          />
          <span className="truncate flex-1 min-w-0 text-caption font-semibold leading-[1.3] text-chrome">
            {group.name}
          </span>
          {previewTabs.length > 0 && !isDropTarget && (
            <span
              aria-hidden="true"
              className="flex items-center shrink-0 ms-0.5 group-hover/grp:opacity-0 group-focus-within/grp:opacity-0 transition-opacity"
            >
              {previewTabs.map((memberTab, idx) => (
                <span
                  key={memberTab.id}
                  style={{
                    zIndex: previewTabs.length - idx,
                    boxShadow: `0 0 0 1.5px color-mix(in srgb, ${hex} 10%, var(--aether-tonal-surface-low))`,
                  }}
                  className={`inline-flex items-center justify-center w-4 h-4 rounded-ae-sm bg-tonal-surface-lowest shrink-0 ${
                    idx > 0 ? '-ms-1.5' : ''
                  }`}
                >
                  <SiteFavicon
                    src={memberTab.favicon}
                    url={memberTab.url}
                    title={getDisplayTabTitle(memberTab, t)}
                    size="xs"
                  />
                </span>
              ))}
            </span>
          )}
        </button>

        <div className="relative flex items-center justify-end shrink-0 min-w-[22px] h-5">
          {isDropTarget ? (
            <span
              aria-hidden="true"
              className="inline-flex items-center justify-center w-5 h-5 rounded-full text-chrome"
              style={{
                backgroundColor: `color-mix(in srgb, ${hex} 22%, var(--aether-tonal-surface-lowest))`,
                color: hex,
              }}
            >
              <Plus className="w-3 h-3" strokeWidth={1.75} />
            </span>
          ) : (
            <>
              <span
                className="font-mono text-micro font-semibold tabular-nums leading-none px-1.5 py-[3px] rounded-full text-chrome-secondary transition-opacity group-hover/grp:opacity-0 group-focus-within/grp:opacity-0"
                style={{
                  backgroundColor: `color-mix(in srgb, ${hex} 16%, transparent)`,
                }}
              >
                {totalCount}
              </span>
              <div className="pointer-events-none absolute end-0 top-1/2 -translate-y-1/2 flex items-center gap-0.5 opacity-0 group-hover/grp:opacity-100 group-hover/grp:pointer-events-auto group-focus-within/grp:opacity-100 group-focus-within/grp:pointer-events-auto transition-opacity">
                {onCreateTabInGroup && (
                  <button
                    type="button"
                    aria-label={`${t('tabs.newTab')} — ${group.name}`}
                    title={t('tabs.newTab')}
                    onPointerDown={(e) => e.stopPropagation()}
                    onClick={(e) => {
                      e.stopPropagation();
                      onCreateTabInGroup(group.id);
                    }}
                    className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-chrome-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                  >
                    <Plus className="w-3 h-3" strokeWidth={1.75} />
                  </button>
                )}
                <button
                  type="button"
                  aria-label={`${t('tabs.tabGroup')}: ${group.name}`}
                  title={t('tabs.tabGroup')}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (onOpenMenu) {
                      const r = e.currentTarget.getBoundingClientRect();
                      onOpenMenu(r.left, r.bottom + 4);
                    } else {
                      onContextMenu(e);
                    }
                  }}
                  className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-chrome-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                >
                  <MoreHorizontal className="w-3 h-3" strokeWidth={1.75} />
                </button>
              </div>
            </>
          )}
        </div>
      </div>
    );
  }
);
VerticalTabGroupHeader.displayName = 'VerticalTabGroupHeader';

interface VerticalIslandHeaderProps {
  islandKey: string;
  displayLabel?: string;
  count: number;
  colorHex: string;
  memberTabs?: Tab[];
  isCollapsed: boolean;
  verticalTabsCollapsed?: boolean;
  dragStyle?: React.CSSProperties;
  onToggleCollapsed: () => void;
  onUngroup: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
  onOpenMenu?: (x: number, y: number) => void;
}

export const VerticalIslandHeader: React.FC<VerticalIslandHeaderProps> = React.memo(
  ({
    islandKey,
    displayLabel,
    count,
    colorHex,
    memberTabs,
    isCollapsed,
    verticalTabsCollapsed = false,
    dragStyle,
    onToggleCollapsed,
    onUngroup,
    onContextMenu,
    onOpenMenu,
  }) => {
    const { t } = useI18n();
    const resolvedLabel =
      displayLabel?.trim() || deriveIslandDisplayLabel(islandKey, memberTabs ?? []);
    const ungroupLabel = tl(t, 'islands.ungroupAction', t('islands.ungroup'));
    const previewTabs = isCollapsed && memberTabs ? memberTabs.slice(0, 3) : [];

    if (verticalTabsCollapsed) {
      return (
        <button
          type="button"
          title={`${resolvedLabel} (${count})`}
          aria-label={`${resolvedLabel} (${count})`}
          aria-expanded={!isCollapsed}
          style={dragStyle}
          onClick={onToggleCollapsed}
          onContextMenu={onContextMenu}
          className="flex items-center justify-center gap-0.5 w-9 h-7 mx-auto rounded-ae-lg hover:bg-chrome-hover transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          <span
            className="w-2.5 h-2.5 rounded-full shrink-0"
            style={{ backgroundColor: colorHex }}
          />
          <span className="text-micro font-bold text-chrome-muted tabular-nums">{count}</span>
        </button>
      );
    }

    return (
      <div
        style={dragStyle}
        onContextMenu={onContextMenu}
        className="group/grp relative flex items-center gap-1 w-full px-1.5 py-1 rounded-ae-md transition-colors"
      >
        <button
          type="button"
          aria-expanded={!isCollapsed}
          title={`${isCollapsed ? t('islands.expand') : t('islands.collapse')}: ${resolvedLabel} (${count})`}
          onClick={onToggleCollapsed}
          onContextMenu={onContextMenu}
          className="flex items-center gap-1.5 flex-1 min-w-0 text-start rounded-ae-sm py-0.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
        >
          {isCollapsed ? (
            <ChevronRight
              className="w-3 h-3 text-chrome-muted shrink-0 rtl:rotate-180"
              strokeWidth={1.75}
            />
          ) : (
            <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" strokeWidth={1.75} />
          )}
          <span
            aria-hidden="true"
            className="w-2 h-2 rounded-full shrink-0"
            style={{ backgroundColor: colorHex }}
          />
          <span className="truncate flex-1 min-w-0 text-caption font-semibold leading-[1.3] text-chrome">
            {resolvedLabel}
          </span>
          {previewTabs.length > 0 && (
            <span
              aria-hidden="true"
              className="flex items-center shrink-0 ms-0.5 group-hover/grp:opacity-0 group-focus-within/grp:opacity-0 transition-opacity"
            >
              {previewTabs.map((memberTab, idx) => (
                <span
                  key={memberTab.id}
                  style={{
                    zIndex: previewTabs.length - idx,
                    boxShadow: `0 0 0 1.5px color-mix(in srgb, ${colorHex} 10%, var(--aether-tonal-surface-low))`,
                  }}
                  className={`inline-flex items-center justify-center w-4 h-4 rounded-ae-sm bg-tonal-surface-lowest shrink-0 ${
                    idx > 0 ? '-ms-1.5' : ''
                  }`}
                >
                  <SiteFavicon
                    src={memberTab.favicon}
                    url={memberTab.url}
                    title={getDisplayTabTitle(memberTab, t)}
                    size="xs"
                  />
                </span>
              ))}
            </span>
          )}
        </button>

        <div className="relative flex items-center justify-end shrink-0 min-w-[22px] h-5">
          <span
            className="font-mono text-micro font-semibold tabular-nums leading-none px-1.5 py-[3px] rounded-full text-chrome-secondary transition-opacity group-hover/grp:opacity-0 group-focus-within/grp:opacity-0"
            style={{
              backgroundColor: `color-mix(in srgb, ${colorHex} 16%, transparent)`,
            }}
          >
            {count}
          </span>
          <div className="pointer-events-none absolute end-0 top-1/2 -translate-y-1/2 flex items-center gap-0.5 opacity-0 group-hover/grp:opacity-100 group-hover/grp:pointer-events-auto group-focus-within/grp:opacity-100 group-focus-within/grp:pointer-events-auto transition-opacity">
            <button
              type="button"
              aria-label={ungroupLabel}
              title={ungroupLabel}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onUngroup();
              }}
              className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-chrome-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              <Ungroup className="w-3 h-3" strokeWidth={1.75} />
            </button>
            {onOpenMenu && (
              <button
                type="button"
                aria-label={`${t('islands.title')}: ${resolvedLabel}`}
                title={t('islands.title')}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  const r = e.currentTarget.getBoundingClientRect();
                  onOpenMenu(r.left, r.bottom + 4);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-chrome-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                <MoreHorizontal className="w-3 h-3" strokeWidth={1.75} />
              </button>
            )}
          </div>
        </div>
      </div>
    );
  }
);
VerticalIslandHeader.displayName = 'VerticalIslandHeader';
