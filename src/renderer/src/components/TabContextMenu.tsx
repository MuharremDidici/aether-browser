import React, { useEffect, useState } from 'react';
import {
  Columns2,
  Copy,
  FolderPlus,
  Moon,
  Pin,
  RotateCcw,
  Sun,
  Volume2,
  VolumeX,
  X,
  XCircle,
} from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroupColor } from '@shared/types';
import { useBrowser } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

export const TabContextMenu: React.FC = () => {
  const {
    api,
    tabs,
    workspaceTabs,
    tabGroups,
    activeWorkspaceId,
    tabContextMenu,
    setTabContextMenu,
    showToast,
  } = useBrowser();
  const { t } = useI18n();
  const [creatingGroup, setCreatingGroup] = useState(false);
  const [groupName, setGroupName] = useState('');
  const [groupColor, setGroupColor] = useState<TabGroupColor>('indigo');

  useEffect(() => {
    if (!tabContextMenu) {
      setCreatingGroup(false);
      setGroupName('');
    }
  }, [tabContextMenu]);

  if (!tabContextMenu) return null;
  const tab = tabs.find((t) => t.id === tabContextMenu.tabId);
  if (!tab) return null;

  const workspaceGroups = tabGroups.filter((g) => g.workspaceId === activeWorkspaceId);

  const close = () => setTabContextMenu(null);

  const menuX = Math.min(tabContextMenu.x, window.innerWidth - 230);
  const menuY = Math.min(tabContextMenu.y, window.innerHeight - 360);

  const handleCloseOthers = async () => {
    const others = workspaceTabs.filter((t) => t.id !== tab.id && !t.isPinned);
    for (const o of others) {
      await api.tabs.close(o.id);
    }
    close();
  };

  const handleCreateGroup = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = groupName.trim() || 'Group';
    const created = await api.groups.create(name, groupColor, activeWorkspaceId);
    await api.tabs.setGroup(tab.id, created.id);
    showToast(`Added to group "${created.name}"`);
    close();
  };

  return (
    <div
      className="fixed inset-0 z-50"
      onClick={close}
      onContextMenu={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div
        className="fixed w-56 rounded-xl bg-chrome-surface border border-chrome shadow-2xl py-1.5 text-[12px] text-chrome"
        style={{ left: Math.max(8, menuX), top: Math.max(8, menuY) }}
        onClick={(e) => e.stopPropagation()}
      >
        <MenuItem
          icon={<Copy className="w-3.5 h-3.5" />}
          label={t('tabs.duplicate')}
          onClick={() => {
            api.tabs.duplicate(tab.id);
            close();
          }}
        />
        <MenuItem
          icon={<Pin className="w-3.5 h-3.5" />}
          label={tab.isPinned ? t('tabs.unpin') : t('tabs.pin')}
          onClick={() => {
            api.tabs.togglePin(tab.id);
            close();
          }}
        />
        <MenuItem
          icon={tab.isMuted ? <Volume2 className="w-3.5 h-3.5" /> : <VolumeX className="w-3.5 h-3.5" />}
          label={tab.isMuted ? t('tabs.unmute') : t('tabs.mute')}
          onClick={() => {
            api.tabs.toggleMute(tab.id);
            close();
          }}
        />
        <MenuItem
          icon={tab.isHibernated ? <Sun className="w-3.5 h-3.5 text-amber-400" /> : <Moon className="w-3.5 h-3.5 text-amber-400" />}
          label={tab.isHibernated ? t('tabs.wake') : t('tabs.hibernate')}
          onClick={() => {
            if (tab.isHibernated) api.tabs.wake(tab.id);
            else api.tabs.hibernate(tab.id);
            close();
          }}
        />
        <MenuItem
          icon={<Columns2 className="w-3.5 h-3.5" />}
          label={t('tabs.openSplit')}
          onClick={() => {
            api.splitView.enable(undefined, tab.id);
            close();
          }}
        />

        <div className="my-1 border-t border-chrome" />

        {/* Tab Group section */}
        <div className="px-2.5 py-1 text-[10px] uppercase tracking-wider text-chrome-muted font-semibold">
          {t('tabs.tabGroup')}
        </div>
        {workspaceGroups.map((g) => (
          <button
            key={g.id}
            type="button"
            onClick={() => {
              api.tabs.setGroup(tab.id, tab.groupId === g.id ? null : g.id);
              close();
            }}
            className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-chrome-hover text-left"
          >
            <span
              className="w-2.5 h-2.5 rounded-full shrink-0"
              style={{ backgroundColor: TAB_GROUP_COLORS[g.color].hex }}
            />
            <span className="truncate flex-1">{g.name}</span>
            {tab.groupId === g.id && <span className="text-[10px] text-accent">Active</span>}
          </button>
        ))}

        {tab.groupId && (
          <MenuItem
            icon={<XCircle className="w-3.5 h-3.5" />}
            label="Remove from Group"
            onClick={() => {
              api.tabs.setGroup(tab.id, null);
              close();
            }}
          />
        )}

        {!creatingGroup ? (
          <MenuItem
            icon={<FolderPlus className="w-3.5 h-3.5" />}
            label="New Group..."
            onClick={() => setCreatingGroup(true)}
          />
        ) : (
          <form onSubmit={handleCreateGroup} className="px-2.5 py-1.5 space-y-2">
            <input
              autoFocus
              value={groupName}
              onChange={(e) => setGroupName(e.target.value)}
              placeholder="Group name"
              className="w-full px-2 py-1 rounded bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5 flex-wrap">
              {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => (
                <button
                  key={c}
                  type="button"
                  onClick={() => setGroupColor(c)}
                  className={`w-4 h-4 rounded-full ${groupColor === c ? 'ring-2 ring-white scale-110' : ''}`}
                  style={{ backgroundColor: TAB_GROUP_COLORS[c].hex }}
                  title={TAB_GROUP_COLORS[c].label}
                />
              ))}
            </div>
            <button
              type="submit"
              className="w-full py-1 rounded bg-accent text-white text-[11px] font-medium hover:opacity-90"
            >
              Create & Assign
            </button>
          </form>
        )}

        <div className="my-1 border-t border-chrome" />

        <MenuItem
          icon={<RotateCcw className="w-3.5 h-3.5" />}
          label="Reopen Closed Tab"
          onClick={() => {
            api.tabs.reopenClosed();
            close();
          }}
        />
        <MenuItem
          icon={<X className="w-3.5 h-3.5" />}
          label="Close Other Tabs"
          onClick={handleCloseOthers}
        />
        {!tab.isPinned && (
          <MenuItem
            icon={<X className="w-3.5 h-3.5 text-rose-400" />}
            label="Close Tab"
            onClick={() => {
              api.tabs.close(tab.id);
              close();
            }}
          />
        )}
      </div>
    </div>
  );
};

const MenuItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  onClick: () => void;
}> = ({ icon, label, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className="w-full flex items-center gap-2.5 px-3 py-1.5 hover:bg-chrome-hover text-left transition-colors"
  >
    <span className="text-chrome-muted">{icon}</span>
    <span>{label}</span>
  </button>
);
