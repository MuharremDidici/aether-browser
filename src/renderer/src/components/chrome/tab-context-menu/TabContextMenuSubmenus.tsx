import React from 'react';
import { ExternalLink, Folder, FolderPlus, Layers, XCircle } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type { Tab, TabFolder, TabGroup, TabGroupColor, Workspace } from '@shared/types';
import { tl } from '../../../i18n';
import { getGroupColorHex } from '../../../utils/theme';
import { GROUP_COLOR_I18N_KEYS, getLocalizedWorkspaceName } from '../../../utils/workspace';
import { clearTabSelection } from '../../TabItem';

export const TabContextMenuItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  role?: 'menuitem';
  disabled?: boolean;
  onClick: () => void;
}> = ({ icon, label, role = 'menuitem', disabled = false, onClick }) => (
  <button
    type="button"
    role={role}
    disabled={disabled}
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-ae-lg text-start transition-colors ${
      disabled ? 'opacity-40 cursor-not-allowed' : 'hover:bg-[var(--aether-tonal-surface-high)]'
    }`}
  >
    <span className="text-chrome-muted shrink-0">{icon}</span>
    <span className="truncate">{label}</span>
  </button>
);

interface TabContextMenuWorkspacesProps {
  api: AetherAPI;
  tab: Tab;
  targetTabs: Tab[];
  otherWorkspaces: Workspace[];
  isMultiSelect: boolean;
  showContainers: boolean;
  setShowContainers: React.Dispatch<React.SetStateAction<boolean>>;
  itemRole?: 'menuitem';
  close: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const TabContextMenuWorkspaces: React.FC<TabContextMenuWorkspacesProps> = ({
  api,
  tab,
  targetTabs,
  otherWorkspaces,
  isMultiSelect,
  showContainers,
  setShowContainers,
  itemRole,
  close,
  showToast,
  t,
}) => {
  if (otherWorkspaces.length === 0) return null;
  return (
    <>
      <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
      <button
        type="button"
        role={itemRole}
        aria-expanded={showContainers}
        onClick={() => setShowContainers((s) => !s)}
        className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
      >
        <span className="flex items-center gap-2.5">
          <Layers className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
          <span>{t('containers.title')}</span>
        </span>
        <span className={`text-micro text-chrome-muted ${showContainers ? '' : 'inline-block rtl:rotate-180'}`}>
          {showContainers ? '▾' : '▸'}
        </span>
      </button>
      {showContainers && (
        <div className="px-1 pb-1 space-y-0.5">
          {otherWorkspaces.map((ws) => {
            const wsLabel = getLocalizedWorkspaceName(ws, t);
            return (
              <div
                key={ws.id}
                className="flex items-center gap-1 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] px-2 py-1 transition-colors"
              >
                <button
                  type="button"
                  role={itemRole}
                  onClick={async () => {
                    try {
                      await Promise.all(
                        targetTabs.map((item) => api.tabs.moveToWorkspace(item.id, ws.id))
                      );
                      clearTabSelection();
                      showToast(wsLabel, 'info');
                      close();
                    } catch {
                      showToast(t('common.actionFailed'), 'error');
                    }
                  }}
                  className="flex items-center gap-2 flex-1 min-w-0 min-h-6 text-start"
                >
                  <span
                    className="w-2.5 h-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: getGroupColorHex(ws.color) }}
                  />
                  <span className="truncate text-micro font-medium">{wsLabel}</span>
                </button>
                {!isMultiSelect && (
                  <button
                    type="button"
                    role={itemRole}
                    aria-label={`${t('common.open')} → ${wsLabel}`}
                    title={`${t('common.open')} → ${wsLabel}`}
                    onClick={async () => {
                      try {
                        const created = await api.tabs.create({
                          url: tab.url,
                          workspaceId: ws.id,
                          isPrivate: ws.isPrivate,
                          activate: true,
                        });
                        await api.workspaces.switch(ws.id, created.id);
                        close();
                      } catch {
                        showToast(t('common.actionFailed'), 'error');
                      }
                    }}
                    className="min-w-6 min-h-6 flex items-center justify-center rounded-ae-xs text-chrome-muted hover:text-accent shrink-0"
                  >
                    <ExternalLink className="w-3 h-3" />
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </>
  );
};

interface TabContextMenuFoldersProps {
  api: AetherAPI;
  tab: Tab;
  targetTabs: Tab[];
  workspaceFolders: TabFolder[];
  isMultiSelect: boolean;
  showFolders: boolean;
  setShowFolders: React.Dispatch<React.SetStateAction<boolean>>;
  itemRole?: 'menuitem';
  close: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const TabContextMenuFolders: React.FC<TabContextMenuFoldersProps> = ({
  api,
  tab,
  targetTabs,
  workspaceFolders,
  isMultiSelect,
  showFolders,
  setShowFolders,
  itemRole,
  close,
  showToast,
  t,
}) => {
  if ((workspaceFolders.length === 0 && !tab.folderId) || !api.tabs.setFolder) {
    return null;
  }
  return (
    <>
      <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
      <button
        type="button"
        role={itemRole}
        aria-expanded={showFolders}
        onClick={() => setShowFolders((s) => !s)}
        className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
      >
        <span className="flex items-center gap-2.5">
          <Folder className="w-3.5 h-3.5 text-chrome-muted" />
          <span>{tl(t, 'tabs.moveToFolder', 'Move to Folder')}</span>
        </span>
        <span className={`text-micro text-chrome-muted ${showFolders ? '' : 'inline-block rtl:rotate-180'}`}>
          {showFolders ? '▾' : '▸'}
        </span>
      </button>
      {showFolders && (
        <div className="px-1 pb-1 space-y-0.5">
          {workspaceFolders.map((folder) => {
            const assigned = tab.folderId === folder.id;
            return (
              <button
                key={folder.id}
                type="button"
                role={itemRole}
                onClick={() => {
                  const nextFolderId = !isMultiSelect && assigned ? null : folder.id;
                  void Promise.all(
                    targetTabs.map((item) =>
                      Promise.resolve(api.tabs.setFolder?.(item.id, nextFolderId))
                    )
                  )
                    .then(() => {
                      clearTabSelection();
                      close();
                    })
                    .catch(() => showToast(t('common.actionFailed'), 'error'));
                }}
                className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
              >
                <span
                  className="w-2.5 h-2.5 rounded-full shrink-0"
                  style={{
                    backgroundColor: folder.color
                      ? getGroupColorHex(folder.color)
                      : 'var(--aether-accent)',
                  }}
                />
                <span className="truncate flex-1 text-micro">{folder.name}</span>
                {assigned && (
                  <span className="text-micro px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
                    {t('common.active')}
                  </span>
                )}
              </button>
            );
          })}
          {tab.folderId && (
            <TabContextMenuItem
              icon={<XCircle className="w-3.5 h-3.5" />}
              label={tl(t, 'tabs.removeFromFolder', 'Remove from Folder')}
              role={itemRole}
              onClick={() => {
                void Promise.all(
                  targetTabs.map((item) => Promise.resolve(api.tabs.setFolder?.(item.id, null)))
                )
                  .then(() => {
                    clearTabSelection();
                    close();
                  })
                  .catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
            />
          )}
        </div>
      )}
    </>
  );
};

interface TabContextMenuGroupsProps {
  api: AetherAPI;
  tab: Tab;
  targetTabs: Tab[];
  workspaceGroups: TabGroup[];
  isMultiSelect: boolean;
  creatingGroup: boolean;
  setCreatingGroup: React.Dispatch<React.SetStateAction<boolean>>;
  groupName: string;
  setGroupName: React.Dispatch<React.SetStateAction<string>>;
  groupColor: TabGroupColor;
  setGroupColor: React.Dispatch<React.SetStateAction<TabGroupColor>>;
  handleCreateGroup: (e: React.FormEvent) => Promise<void>;
  itemRole?: 'menuitem';
  close: () => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const TabContextMenuGroups: React.FC<TabContextMenuGroupsProps> = ({
  api,
  tab,
  targetTabs,
  workspaceGroups,
  isMultiSelect,
  creatingGroup,
  setCreatingGroup,
  groupName,
  setGroupName,
  groupColor,
  setGroupColor,
  handleCreateGroup,
  itemRole,
  close,
  showToast,
  t,
}) => (
  <>
    <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
    <div className="px-2.5 py-1 text-micro font-semibold text-chrome-secondary">
      {t('tabs.tabGroup')}
    </div>
    {workspaceGroups.map((g) => (
      <button
        key={g.id}
        type="button"
        role={itemRole}
        onClick={() => {
          const nextGroupId = !isMultiSelect && tab.groupId === g.id ? null : g.id;
          void Promise.all(
            targetTabs.map((item) => Promise.resolve(api.tabs.setGroup(item.id, nextGroupId)))
          ).catch(() => showToast(t('common.actionFailed'), 'error'));
          clearTabSelection();
          close();
        }}
        className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] text-start transition-colors"
      >
        <span
          className="w-2.5 h-2.5 rounded-full shrink-0"
          style={{ backgroundColor: getGroupColorHex(g.color) }}
        />
        <span className="truncate flex-1">{g.name}</span>
        {tab.groupId === g.id && (
          <span className="text-micro px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium">
            {t('common.active')}
          </span>
        )}
      </button>
    ))}

    {tab.groupId && (
      <TabContextMenuItem
        icon={<XCircle className="w-3.5 h-3.5" />}
        label={t('tabs.removeFromGroup')}
        role={itemRole}
        onClick={() => {
          void Promise.all(
            targetTabs.map((item) => Promise.resolve(api.tabs.setGroup(item.id, null)))
          ).catch(() => showToast(t('common.actionFailed'), 'error'));
          clearTabSelection();
          close();
        }}
      />
    )}

    {!creatingGroup ? (
      <TabContextMenuItem
        icon={<FolderPlus className="w-3.5 h-3.5" />}
        label={t('tabs.newGroup')}
        role={itemRole}
        onClick={() => setCreatingGroup(true)}
      />
    ) : (
      <form onSubmit={handleCreateGroup} className="px-2.5 py-1.5 space-y-2">
        <input
          autoFocus
          value={groupName}
          onChange={(e) => setGroupName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              setCreatingGroup(false);
              setGroupName('');
            }
          }}
          placeholder={t('tabs.groupNamePlaceholder')}
          aria-label={t('tabs.groupNamePlaceholder')}
          className="w-full px-2.5 py-1.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
        />
        <div className="flex items-center gap-0.5 flex-wrap">
          {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => {
            const colorLabel = t(GROUP_COLOR_I18N_KEYS[c]) || TAB_GROUP_COLORS[c]?.label || c;
            const hex = getGroupColorHex(c);
            return (
              <button
                key={c}
                type="button"
                aria-label={colorLabel}
                aria-pressed={groupColor === c}
                onClick={() => setGroupColor(c)}
                title={colorLabel}
                className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center rounded-full focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              >
                <span
                  aria-hidden="true"
                  className={`w-4 h-4 rounded-full ${
                    groupColor === c ? 'ring-2 ring-[var(--aether-text)] scale-110' : ''
                  }`}
                  style={{ backgroundColor: hex }}
                />
              </button>
            );
          })}
        </div>
        <button
          type="submit"
          className="w-full py-1.5 rounded-ae-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 transition-opacity"
        >
          {t('tabs.createAssign')}
        </button>
      </form>
    )}
  </>
);
