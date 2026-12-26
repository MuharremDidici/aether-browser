import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, ChevronRight, FolderPlus, Trash2, Ungroup } from 'lucide-react';
import type { Tab, TabGroupColor } from '@shared/types';
import { useApi, useOverlayActions, useTabsList, useToast } from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { useModalInert } from '../../hooks/useModalInert';
import { FloatingLayerPortal } from '../FloatingLayerPortal';

export interface IslandContextMenuState {
  islandKey: string;
  displayLabel: string;
  colorHex: string;
  tabs: Tab[];
  isCollapsed: boolean;
  x: number;
  y: number;
}

const COLOR_VAR_TO_GROUP_COLOR: ReadonlyArray<{ needle: string; color: TabGroupColor }> = [
  { needle: '--aether-group-blue', color: 'indigo' },
  { needle: '--aether-group-emerald', color: 'emerald' },
  { needle: '--aether-group-cyan', color: 'cyan' },
  { needle: '--aether-group-amber', color: 'amber' },
  { needle: '--aether-group-rose', color: 'rose' },
  { needle: '--aether-group-purple', color: 'violet' },
  { needle: '--aether-group-orange', color: 'orange' },
  { needle: '--aether-group-slate', color: 'slate' },
];

function inferGroupColor(colorHex: string): TabGroupColor {
  for (const entry of COLOR_VAR_TO_GROUP_COLOR) {
    if (colorHex.includes(entry.needle)) return entry.color;
  }
  return 'indigo';
}

export const TabIslandContextMenu: React.FC<{
  state: IslandContextMenuState | null;
  onClose: () => void;
  onToggleCollapsed: (islandKey: string) => void;
  onUngroup: (islandKey: string) => void;
}> = ({ state, onClose, onToggleCollapsed, onUngroup }) => {
  const api = useApi();
  const { activeWorkspaceId } = useTabsList();
  const { registerDismissHandler } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const menuRef = useRef<HTMLDivElement>(null);
  const [confirmCloseAll, setConfirmCloseAll] = useState(false);
  const [clampedPos, setClampedPos] = useState<{ left: number; top: number } | null>(null);

  useFocusTrap(Boolean(state), menuRef, { onEscape: onClose });
  useModalInert(Boolean(state), menuRef);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(onClose);
  }, [registerDismissHandler, onClose]);

  useEffect(() => {
    if (state) {
      setConfirmCloseAll(false);
      setClampedPos(null);
    }
  }, [state]);

  useLayoutEffect(() => {
    if (!state || !menuRef.current) return;
    const r = menuRef.current.getBoundingClientRect();
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    setClampedPos({
      left: Math.max(8, Math.min(state.x, vw - r.width - 8)),
      top: Math.max(8, Math.min(state.y, vh - r.height - 8)),
    });
  }, [state, confirmCloseAll]);

  if (!state) return null;

  const closableIds = state.tabs.filter((tab) => !tab.isPinned).map((tab) => tab.id);
  const ungroupLabel = tl(t, 'islands.ungroupAction', t('islands.ungroup'));

  const handleSaveAsGroup = async () => {
    try {
      const wsId = state.tabs[0]?.workspaceId ?? activeWorkspaceId;
      const created = await api.groups.create(
        state.displayLabel,
        inferGroupColor(state.colorHex),
        wsId
      );
      if (created?.id) {
        await Promise.all(state.tabs.map((tab) => api.tabs.setGroup(tab.id, created.id)));
      }
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleCloseIslandTabs = async () => {
    try {
      if (closableIds.length > 0) {
        await api.tabs.closeMany(closableIds);
      }
      onClose();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const left = clampedPos?.left ?? Math.max(8, Math.min(state.x, window.innerWidth - 236));
  const top = clampedPos?.top ?? Math.max(8, Math.min(state.y, window.innerHeight - 200));

  return (
    <FloatingLayerPortal>
      <div
        className="fixed inset-0 z-popover"
        onMouseDown={(e) => {
          if (e.target === e.currentTarget) onClose();
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          onClose();
        }}
      >
        <div
          ref={menuRef}
          tabIndex={-1}
          role="dialog"
          aria-modal="true"
          aria-label={state.displayLabel}
          data-aether-cutout="true"
          data-cutout-interactive="true"
          style={{ left, top }}
          onClick={(e) => e.stopPropagation()}
          className="surface-popover fixed w-52 rounded-ae-2xl bg-tonal-surface-low p-2.5 text-caption text-chrome space-y-1.5"
        >
          <div className="flex items-center gap-2 px-1.5 pb-1 border-b border-tonal-surface-high">
            <span
              aria-hidden="true"
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: state.colorHex }}
            />
            <span className="font-semibold truncate flex-1">{state.displayLabel}</span>
            <span className="font-mono text-micro tabular-nums text-chrome-muted shrink-0">
              {state.tabs.length}
            </span>
          </div>

          <div className="space-y-0.5">
            <button
              type="button"
              onClick={() => {
                onToggleCollapsed(state.islandKey);
                onClose();
              }}
              className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
            >
              {state.isCollapsed ? (
                <ChevronRight
                  className="w-3.5 h-3.5 text-chrome-muted rtl:rotate-180"
                  strokeWidth={1.75}
                />
              ) : (
                <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" strokeWidth={1.75} />
              )}
              <span>{state.isCollapsed ? t('islands.expand') : t('islands.collapse')}</span>
            </button>

            <button
              type="button"
              onClick={() => void handleSaveAsGroup()}
              className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
            >
              <FolderPlus className="w-3.5 h-3.5 text-chrome-muted" strokeWidth={1.75} />
              <span>{t('tabs.newGroup')}</span>
            </button>

            <button
              type="button"
              onClick={() => {
                onUngroup(state.islandKey);
                onClose();
              }}
              className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
            >
              <Ungroup className="w-3.5 h-3.5 text-chrome-muted" strokeWidth={1.75} />
              <span>{ungroupLabel}</span>
            </button>
          </div>

          {closableIds.length > 0 && (
            <div className="pt-1 border-t border-tonal-surface-high">
              {confirmCloseAll ? (
                <div className="px-2 py-1.5 rounded-ae-lg bg-[var(--aether-danger-bg)] space-y-1.5">
                  <div className="text-micro font-semibold text-[var(--aether-danger-fg)]">
                    {t('tabGroup.closeGroupConfirm', { count: closableIds.length })}
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleCloseIslandTabs()}
                      className="aether-btn-danger flex-1 px-2 py-1 text-micro rounded-ae-md"
                    >
                      {t('common.close')}
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmCloseAll(false)}
                      className="aether-btn-secondary flex-1 px-2 py-1 text-micro rounded-ae-md"
                    >
                      {t('common.cancel')}
                    </button>
                  </div>
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => setConfirmCloseAll(true)}
                  className="w-full flex items-center gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-start transition-colors"
                >
                  <Trash2 className="w-3.5 h-3.5" strokeWidth={1.75} />
                  <span>
                    {t('common.close')} (
                    <span className="font-mono tabular-nums">{closableIds.length}</span>)
                  </span>
                </button>
              )}
            </div>
          )}
        </div>
      </div>
    </FloatingLayerPortal>
  );
};
