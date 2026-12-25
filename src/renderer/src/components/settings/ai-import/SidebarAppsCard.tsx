import React, { useState } from 'react';
import { PanelLeft, Plus, Trash2 } from 'lucide-react';
import { DEFAULT_SIDEBAR_APPS } from '@shared/constants';
import type { SidebarApp } from '@shared/types';
import { useApi, useSettingsCore, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

export const SidebarAppsCard: React.FC<{
  compact: boolean;
  onSettingSaved?: () => void;
}> = ({ compact, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const sidebarApps: SidebarApp[] = settings.sidebarApps ?? DEFAULT_SIDEBAR_APPS;
  const defaultSidebarIds = new Set(DEFAULT_SIDEBAR_APPS.map((a) => a.id));

  const [appName, setAppName] = useState('');
  const [appUrl, setAppUrl] = useState('');
  const [appError, setAppError] = useState('');

  const handleToggleSidebarApp = async (id: string, enabled: boolean) => {
    try {
      const next = sidebarApps.map((a) => (a.id === id ? { ...a, enabled } : a));
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleAddSidebarApp = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = appName.trim();
    let url = appUrl.trim();
    if (!name || !url) {
      setAppError(!name ? t('newtab.siteNamePlaceholder') : t('newtab.invalidUrl'));
      return;
    }
    setAppError('');
    if (!/^https?:\/\//i.test(url)) url = `https://${url}`;
    try {
      const parsed = new URL(url);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        setAppError(t('newtab.invalidUrl'));
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      url = parsed.toString();
    } catch {
      setAppError(t('newtab.invalidUrl'));
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    const next: SidebarApp[] = [
      ...sidebarApps,
      { id: `app-${Date.now()}`, name, url, icon: 'globe', enabled: true },
    ];
    try {
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
      setAppName('');
      setAppUrl('');
      setAppError('');
      showToast(`${t('sidebarApps.title')}: ${name}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteSidebarApp = async (id: string) => {
    try {
      const next = sidebarApps.filter((a) => a.id !== id);
      await api.settings.update({ sidebarApps: next });
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <SettingCard title={t('sidebarApps.title')}>
      <p className="text-caption text-chrome-muted -mt-1">{t('sidebarApps.desc')}</p>
      <div className="space-y-2">
        {sidebarApps.map((app) => (
          <div
            key={app.id}
            className="flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest"
          >
            <div className="min-w-0 flex-1">
              <div className="text-caption font-semibold truncate flex items-center gap-1.5">
                <PanelLeft className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0 rtl:rotate-180" />
                {app.name}
              </div>
              <div className="text-micro text-chrome-muted truncate">{app.url}</div>
            </div>
            <div className="flex items-center gap-2 shrink-0">
              {!defaultSidebarIds.has(app.id) && (
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${app.name}`}
                  onClick={() => void handleDeleteSidebarApp(app.id)}
                  className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              )}
              <ToggleSwitch
                ariaLabel={app.name}
                checked={app.enabled}
                onChange={(v) => void handleToggleSidebarApp(app.id, v)}
              />
            </div>
          </div>
        ))}
      </div>

      <form
        onSubmit={handleAddSidebarApp}
        className="pt-2 border-t border-[var(--aether-border)] space-y-2"
      >
        <div className={`grid gap-2 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
          <input
            required
            value={appName}
            onChange={(e) => {
              setAppName(e.target.value);
              if (appError) setAppError('');
            }}
            placeholder={t('newtab.siteNamePlaceholder')}
            aria-label={t('newtab.siteNamePlaceholder')}
            className="px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          />
          <input
            required
            value={appUrl}
            onChange={(e) => {
              setAppUrl(e.target.value);
              if (appError) setAppError('');
            }}
            placeholder="https://..."
            aria-label={t('common.urlLabel')}
            className="aether-input"
          />
        </div>
        {appError && <p className="text-micro text-[var(--aether-danger-fg)]">{appError}</p>}
        <button
          type="submit"
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('sidebarApps.addCustom')}
        </button>
      </form>
    </SettingCard>
  );
};
