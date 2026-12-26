import React, { useEffect, useRef, useState } from 'react';
import { Lock } from 'lucide-react';
import type { Workspace } from '@shared/types';
import { useApi } from '../../../store/useBrowserStore';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';
import { useI18n } from '../../../i18n';
import { getGroupColorHex, normalizeHexColor } from '../../../utils/theme';
import { getLocalizedWorkspaceName } from '../../TabItem';
import { renderWorkspaceIcon } from '../ToolbarPrimitives';

interface VerticalWorkspaceRailProps {
  workspaces: Workspace[];
  activeWorkspaceId: string;
  tabCountByWorkspace?: ReadonlyMap<string, number>;
  verticalTabsCollapsed?: boolean;
  isNarrowWidth: boolean;
  onCycleWorkspaceByWheel: (e: React.WheelEvent<HTMLElement>) => void;
}

export const VerticalWorkspaceRail: React.FC<VerticalWorkspaceRailProps> = React.memo(
  ({
    workspaces,
    activeWorkspaceId,
    tabCountByWorkspace,
    verticalTabsCollapsed = false,
    isNarrowWidth,
    onCycleWorkspaceByWheel,
  }) => {
    const api = useApi();
    const { t } = useI18n();
    const [hoveredWsId, setHoveredWsId] = useState<string | null>(null);
    const activeBtnRef = useRef<HTMLButtonElement | null>(null);

    useEffect(() => {
      const el = activeBtnRef.current;
      if (el && typeof el.scrollIntoView === 'function') {
        el.scrollIntoView({ behavior: 'auto', block: 'nearest', inline: 'nearest' });
      }
    }, [activeWorkspaceId, workspaces.length, verticalTabsCollapsed]);

    if (workspaces.length === 0) return null;

    return (
      <div
        role="group"
        aria-label={t('workspace.title')}
        data-space-rail="true"
        onWheel={onCycleWorkspaceByWheel}
        className={
          verticalTabsCollapsed
            ? 'w-full flex flex-col items-center gap-1 max-h-[168px] overflow-y-auto no-scrollbar'
            : 'flex-1 min-w-0 flex items-center gap-0.5 overflow-x-auto no-scrollbar'
        }
      >
        {workspaces.map((ws) => {
          const isSelectedWs = ws.id === activeWorkspaceId;
          const isHoveredWs = !isSelectedWs && hoveredWsId === ws.id;
          const wsColor = normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color);
          const wsLabel = getLocalizedWorkspaceName(ws, t);
          const tabCount = !ws.lockedByBiometric ? tabCountByWorkspace?.get(ws.id) : undefined;
          const wsTooltip = tabCount !== undefined ? `${wsLabel} · ${tabCount}` : wsLabel;

          return (
            <button
              key={ws.id}
              ref={isSelectedWs ? activeBtnRef : undefined}
              type="button"
              aria-label={wsLabel}
              aria-pressed={isSelectedWs}
              onClick={() => {
                if (!isSelectedWs) {
                  fireAndForgetIpc(api.workspaces.switch(ws.id), {
                    label: 'VerticalWorkspaceRail.switchWorkspace',
                  });
                }
              }}
              onMouseEnter={() => setHoveredWsId(ws.id)}
              onMouseLeave={() => setHoveredWsId((prev) => (prev === ws.id ? null : prev))}
              onFocus={() => setHoveredWsId(ws.id)}
              onBlur={() => setHoveredWsId((prev) => (prev === ws.id ? null : prev))}
              title={wsTooltip}
              style={
                isSelectedWs
                  ? {
                      backgroundColor: `color-mix(in srgb, ${wsColor} 11%, var(--aether-tonal-tile))`,
                      borderColor: `color-mix(in srgb, ${wsColor} 28%, var(--aether-border))`,
                    }
                  : isHoveredWs
                    ? {
                        backgroundColor: `color-mix(in srgb, ${wsColor} 12%, transparent)`,
                        color: wsColor,
                      }
                    : undefined
              }
              className={`relative rounded-ae-lg border transition-[background-color,border-color,color,transform] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                verticalTabsCollapsed
                  ? `w-8 h-7 shrink-0 flex items-center justify-center active:scale-[0.94] ${
                      isSelectedWs
                        ? 'bg-tonal-tile shadow-ae-rest'
                        : 'border-transparent text-chrome-muted'
                    }`
                  : isSelectedWs
                    ? `flex-1 ${
                        isNarrowWidth ? 'min-w-[58px] px-1.5 gap-1' : 'min-w-[72px] px-2 gap-1.5'
                      } h-7 flex items-center justify-start bg-tonal-tile shadow-ae-rest active:scale-[0.97]`
                    : 'w-7 h-7 shrink-0 flex items-center justify-center border-transparent text-chrome-muted active:scale-[0.94]'
              }`}
            >
              <span
                aria-hidden="true"
                className="inline-flex items-center justify-center shrink-0"
                style={isSelectedWs ? { color: wsColor } : undefined}
              >
                {renderWorkspaceIcon(ws.icon, 'w-3.5 h-3.5 shrink-0')}
              </span>
              {!verticalTabsCollapsed && isSelectedWs && (
                <span className="truncate min-w-0 text-caption font-semibold leading-none tracking-[-0.01em] text-chrome">
                  {wsLabel}
                </span>
              )}
              {ws.lockedByBiometric &&
                (!verticalTabsCollapsed && isSelectedWs ? (
                  <Lock
                    aria-hidden="true"
                    className="w-3 h-3 shrink-0 text-chrome-muted ms-auto"
                    strokeWidth={1.75}
                  />
                ) : (
                  <Lock
                    aria-hidden="true"
                    className="w-2.5 h-2.5 shrink-0 text-chrome-muted absolute top-0 end-0"
                    strokeWidth={1.75}
                  />
                ))}
            </button>
          );
        })}
      </div>
    );
  }
);
VerticalWorkspaceRail.displayName = 'VerticalWorkspaceRail';
