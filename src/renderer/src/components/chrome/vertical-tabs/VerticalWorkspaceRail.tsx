import React from 'react';
import { Lock, Search, X } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { useApi } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { getGroupColorHex, normalizeHexColor } from '../../../utils/theme';
import { getLocalizedWorkspaceName } from '../../TabItem';
import { renderWorkspaceIcon } from '../ToolbarPrimitives';

interface VerticalWorkspaceRailProps {
  workspaces: Workspace[];
  activeWorkspaceId: string;
  isNarrowWidth: boolean;
  filter: string;
  filterOpen: boolean;
  filterInputRef: React.RefObject<HTMLInputElement | null>;
  onCycleWorkspaceByWheel: (e: React.WheelEvent<HTMLElement>) => void;
  onFilterChange: (value: string) => void;
  onCloseFilter: () => void;
}

export const VerticalWorkspaceRail: React.FC<VerticalWorkspaceRailProps> = React.memo(
  ({
    workspaces,
    activeWorkspaceId,
    isNarrowWidth,
    filter,
    filterOpen,
    filterInputRef,
    onCycleWorkspaceByWheel,
    onFilterChange,
    onCloseFilter,
  }) => {
    const api = useApi();
    const { t } = useI18n();

    return (
      <>
        {!isNarrowWidth && workspaces.length > 1 && (
          <div
            role="group"
            aria-label={t('workspace.title')}
            data-space-rail="true"
            onWheel={onCycleWorkspaceByWheel}
            className="flex items-center gap-1 p-1 rounded-lg bg-[var(--aether-tonal-surface)] overflow-x-auto no-scrollbar"
          >
            {workspaces.map((ws) => {
              const isSelectedWs = ws.id === activeWorkspaceId;
              const wsColor = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);
              const wsLabel = getLocalizedWorkspaceName(ws, t);
              return (
                <button
                  key={ws.id}
                  type="button"
                  aria-label={wsLabel}
                  aria-pressed={isSelectedWs}
                  onClick={() => {
                    if (!isSelectedWs) void api.workspaces.switch(ws.id);
                  }}
                  title={wsLabel}
                  className={`relative flex items-center justify-center gap-1 min-w-[28px] h-6 px-1.5 rounded-md text-[11px] font-semibold shrink-0 transition-[background-color,color] ${
                    isSelectedWs
                      ? 'bg-[var(--aether-tonal-surface-lowest)] text-chrome shadow-sm'
                      : 'text-chrome-muted hover:text-chrome'
                  }`}
                >
                  <span
                    className="w-1.5 h-1.5 rounded-full shrink-0"
                    style={{ backgroundColor: wsColor }}
                  />
                  {renderWorkspaceIcon(ws.icon, 'w-3 h-3 shrink-0')}
                  {ws.lockedByBiometric && <Lock className="w-2.5 h-2.5 shrink-0" />}
                </button>
              );
            })}
          </div>
        )}
        {(filterOpen || filter.trim().length > 0) && (
          <div className="flex items-center gap-1.5 h-7 px-2.5 rounded-lg bg-chrome-input/80 border border-chrome focus-within:border-accent focus-within:bg-chrome-surface focus-within:shadow-[0_0_0_2px_var(--aether-accent-ring)] transition-[border-color,background-color,box-shadow]">
            <Search className="w-3 h-3 text-chrome-muted shrink-0" />
            <input
              ref={filterInputRef}
              value={filter}
              onChange={(e) => onFilterChange(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.stopPropagation();
                  onCloseFilter();
                }
              }}
              placeholder={t('tabs.filterTabs')}
              aria-label={t('tabs.filterTabs')}
              className="w-full bg-transparent text-[11.5px] text-chrome outline-none placeholder:text-chrome-muted"
            />
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={onCloseFilter}
              className="p-0.5 rounded text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        )}
      </>
    );
  }
);
VerticalWorkspaceRail.displayName = 'VerticalWorkspaceRail';
