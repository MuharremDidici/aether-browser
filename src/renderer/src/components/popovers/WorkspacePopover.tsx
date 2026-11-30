import React, { useEffect, useState } from 'react';
import { Briefcase, Globe, Layers, Plus, RotateCcw, Save, Shield, Trash2 } from 'lucide-react';
import { TAB_GROUP_COLORS } from '@shared/constants';
import type { TabGroupColor } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import { aetherExtras, type SessionSnapshot } from '../../services/aetherClient';
import { useI18n } from '../../i18n';

export const WorkspacePopover: React.FC = () => {
  const {
    api,
    activePopover,
    setActivePopover,
    workspaces,
    activeWorkspaceId,
    workspaceTabs,
    tabs,
    showToast,
  } = useBrowser();
  const { t } = useI18n();

  const [creating, setCreating] = useState(false);
  const [name, setName] = useState('');
  const [color, setColor] = useState<TabGroupColor>('cyan');
  const [isPrivate, setIsPrivate] = useState(false);

  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');

  useEffect(() => {
    if (activePopover !== 'workspace') return;
    aetherExtras.listSessions().then(setSessions).catch(() => {});
  }, [activePopover]);

  if (activePopover !== 'workspace') return null;

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    const label = name.trim() || (isPrivate ? 'Private' : 'Workspace');
    const created = await api.workspaces.create(
      label,
      isPrivate ? 'shield' : 'layers',
      color,
      isPrivate
    );
    await api.workspaces.switch(created.id);
    setName('');
    setCreating(false);
    setIsPrivate(false);
    setActivePopover('none');
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const label = sessionName.trim() || `Session ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
    const fallbackTabs = workspaceTabs.map((tab) => ({ url: tab.url, title: tab.title }));
    await aetherExtras.saveSession(label, fallbackTabs);
    const updated = await aetherExtras.listSessions();
    setSessions(updated);
    setSessionName('');
    showToast(`${t('sessions.savedToast')}: ${label}`, 'success');
  };

  const renderIcon = (icon: string) => {
    if (icon === 'briefcase') return <Briefcase className="w-4 h-4" />;
    if (icon === 'shield') return <Shield className="w-4 h-4" />;
    if (icon === 'layers') return <Layers className="w-4 h-4" />;
    return <Globe className="w-4 h-4" />;
  };

  return (
    <div className="fixed inset-0 z-50" onClick={() => setActivePopover('none')}>
      <div
        className="surface-popover fixed top-11 left-2 w-80 max-h-[80vh] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome p-3.5 space-y-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
          {t('workspace.title')}
        </div>

        <div className="space-y-1">
          {workspaces.map((ws) => {
            const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
            const active = ws.id === activeWorkspaceId;
            return (
              <div
                key={ws.id}
                className={`group flex items-center gap-2 px-2.5 py-2 rounded-xl cursor-pointer ${
                  active ? 'bg-accent-soft text-chrome' : 'hover:bg-chrome-hover text-chrome'
                }`}
                onClick={async () => {
                  await api.workspaces.switch(ws.id);
                  setActivePopover('none');
                }}
              >
                <span
                  className="flex items-center justify-center w-7 h-7 rounded-lg text-white shrink-0"
                  style={{ backgroundColor: TAB_GROUP_COLORS[ws.color].hex }}
                >
                  {renderIcon(ws.icon)}
                </span>
                <div className="flex-1 min-w-0">
                  <div className="text-[13px] font-medium truncate flex items-center gap-1.5">
                    {ws.name}
                    {ws.isPrivate && (
                      <span className="text-[9px] px-1.5 py-0.2 rounded bg-violet-500/20 text-violet-300">
                        {t('workspace.ephemeral')}
                      </span>
                    )}
                  </div>
                  <div className="text-[10px] text-chrome-muted">
                    {t('workspace.tabsCount', { count })}
                  </div>
                </div>
                {workspaces.length > 1 && !active && (
                  <button
                    type="button"
                    aria-label={`${t('common.delete')} ${ws.name}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      api.workspaces.delete(ws.id);
                    }}
                    className="p-1 rounded opacity-0 group-hover:opacity-100 hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
            );
          })}
        </div>

        {!creating ? (
          <button
            type="button"
            onClick={() => setCreating(true)}
            className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-xl bg-chrome-bg hover:bg-chrome-hover border border-chrome text-[12px] font-medium"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('workspace.new')}
          </button>
        ) : (
          <form onSubmit={handleCreate} className="p-2.5 rounded-xl bg-chrome-bg border border-chrome space-y-2">
            <input
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t('workspace.namePlaceholder')}
              className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-surface border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <div className="flex items-center gap-1.5">
              {(Object.keys(TAB_GROUP_COLORS) as TabGroupColor[]).map((c) => (
                <button
                  key={c}
                  type="button"
                  onClick={() => setColor(c)}
                  className={`w-4 h-4 rounded-full ${color === c ? 'ring-2 ring-white scale-110' : ''}`}
                  style={{ backgroundColor: TAB_GROUP_COLORS[c].hex }}
                />
              ))}
            </div>
            <label className="flex items-center gap-2 text-[11px] text-chrome-muted cursor-pointer">
              <input
                type="checkbox"
                checked={isPrivate}
                onChange={(e) => setIsPrivate(e.target.checked)}
              />
              {t('workspace.privateSession')}
            </label>
            <div className="flex gap-1.5">
              <button
                type="submit"
                className="flex-1 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
              >
                {t('workspace.create')}
              </button>
              <button
                type="button"
                onClick={() => setCreating(false)}
                className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          </form>
        )}

        {/* Saved Session Snapshots */}
        <div className="pt-2.5 border-t border-chrome space-y-2">
          <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
            {t('sessions.title')}
          </div>

          <form onSubmit={handleSaveSession} className="flex gap-1.5">
            <input
              value={sessionName}
              onChange={(e) => setSessionName(e.target.value)}
              placeholder={t('sessions.namePlaceholder')}
              className="flex-1 px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
            />
            <button
              type="submit"
              title={t('sessions.saveCurrent')}
              className="px-2.5 py-1.5 rounded-xl bg-accent text-white text-[12px] font-medium hover:opacity-90 shrink-0"
            >
              <Save className="w-3.5 h-3.5" />
            </button>
          </form>

          {sessions.length === 0 ? (
            <div className="text-[11px] text-chrome-muted px-1 py-1">
              {t('sessions.empty')}
            </div>
          ) : (
            <div className="space-y-1 max-h-36 overflow-y-auto">
              {sessions.map((s) => (
                <div
                  key={s.id}
                  className="group flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="font-medium truncate">{s.name}</div>
                    <div className="text-[10px] text-chrome-muted">
                      {t('workspace.tabsCount', { count: s.tabs.length })}
                    </div>
                  </div>
                  <button
                    type="button"
                    title={t('sessions.restore')}
                    onClick={async () => {
                      await aetherExtras.restoreSession(s.id);
                      showToast(`${t('sessions.restoredToast')}: ${s.name}`, 'success');
                      setActivePopover('none');
                    }}
                    className="p-1.5 rounded-lg hover:bg-chrome-hover text-accent"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    title={t('common.delete')}
                    onClick={async () => {
                      await aetherExtras.deleteSession(s.id);
                      setSessions((prev) => prev.filter((x) => x.id !== s.id));
                    }}
                    className="p-1.5 rounded-lg hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
