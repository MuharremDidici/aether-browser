import React, { useEffect, useState } from 'react';
import { ChevronDown, ChevronRight, FolderPlus, Trash2, Ungroup } from 'lucide-react';
import type { Tab, TabGroupColor } from '@shared/types';
import {
  useApi,
  useOverlayActions,
  useToast,
  useWorkspacesSelector,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { Button, ChromeIcon, Menu, MenuDivider, MenuItem } from '../ui';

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
  const { activeWorkspaceId } = useWorkspacesSelector();
  const { registerDismissHandler } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [confirmCloseAll, setConfirmCloseAll] = useState(false);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(onClose);
  }, [registerDismissHandler, onClose]);

  useEffect(() => {
    if (state) {
      setConfirmCloseAll(false);
    }
  }, [state]);

  if (!state) return null;

  const closableIds = state.tabs.filter((tab) => !tab.isPinned).map((tab) => tab.id);
  const ungroupLabel = t('islands.ungroupAction');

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

  return (
    <Menu
      isOpen={Boolean(state)}
      onClose={onClose}
      ariaLabel={state.displayLabel}
      position={{ x: state.x, y: state.y }}
      widthClassName="w-56 max-w-[calc(100vw-16px)]"
      bodyClassName="p-2 text-caption text-chrome"
    >
      <div
        role="presentation"
        className="flex items-center gap-2 px-2 pb-1.5 mb-0.5 border-b border-tonal-surface-high"
      >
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

      <MenuItem
        icon={
          <ChromeIcon
            icon={state.isCollapsed ? ChevronRight : ChevronDown}
            size={14}
            className={state.isCollapsed ? 'text-chrome-muted rtl:rotate-180' : 'text-chrome-muted'}
          />
        }
        onSelect={() => onToggleCollapsed(state.islandKey)}
      >
        {state.isCollapsed ? t('islands.expand') : t('islands.collapse')}
      </MenuItem>

      <MenuItem
        icon={<ChromeIcon icon={FolderPlus} size={14} className="text-chrome-muted" />}
        closeOnSelect={false}
        onSelect={() => void handleSaveAsGroup()}
      >
        {t('islands.convertToGroup')}
      </MenuItem>

      <MenuItem
        icon={<ChromeIcon icon={Ungroup} size={14} className="text-chrome-muted" />}
        onSelect={() => onUngroup(state.islandKey)}
      >
        {ungroupLabel}
      </MenuItem>

      {closableIds.length > 0 && (
        <>
          <MenuDivider />
          {confirmCloseAll ? (
            <div className="px-2 py-1.5 rounded-ae-lg bg-[var(--aether-danger-bg)] space-y-1.5">
              <div className="text-micro font-semibold text-[var(--aether-danger-fg)]">
                {t('tabGroup.closeGroupConfirm', { count: closableIds.length })}
              </div>
              <div className="flex items-center gap-1.5">
                <Button
                  variant="danger"
                  size="xs"
                  fullWidth
                  onClick={() => void handleCloseIslandTabs()}
                >
                  {t('common.close')}
                </Button>
                <Button
                  variant="secondary"
                  size="xs"
                  fullWidth
                  onClick={() => setConfirmCloseAll(false)}
                >
                  {t('common.cancel')}
                </Button>
              </div>
            </div>
          ) : (
            <MenuItem
              danger
              closeOnSelect={false}
              icon={<ChromeIcon icon={Trash2} size={14} />}
              onSelect={() => setConfirmCloseAll(true)}
            >
              {t('common.close')} (
              <span className="font-mono tabular-nums">{closableIds.length}</span>)
            </MenuItem>
          )}
        </>
      )}
    </Menu>
  );
};
