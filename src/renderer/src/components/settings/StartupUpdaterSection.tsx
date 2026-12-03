import React, { useCallback, useEffect, useState } from 'react';
import {
  ArrowDownToLine,
  CheckCircle2,
  ExternalLink,
  FolderOpen,
  HardDriveDownload,
  Layers,
  MousePointerClick,
  RefreshCw,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { APP_VERSION, INTERNAL_NEW_TAB_URL } from '@shared/constants';
import type { AppInstallStatus, SessionSnapshot } from '@shared/types';
import {
  useAppUpdate,
  useSettings,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatBytes } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

export const StartupSection: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { tabs } = useTabsCore();
  const { t } = useI18n();

  const [downloadDirInput, setDownloadDirInput] = useState(settings.downloadDirectory ?? '');
  const [homepageInput, setHomepageInput] = useState(
    settings.homepageUrl ?? INTERNAL_NEW_TAB_URL,
  );
  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');

  useEffect(() => {
    setDownloadDirInput(settings.downloadDirectory ?? '');
  }, [settings.downloadDirectory]);

  useEffect(() => {
    setHomepageInput(settings.homepageUrl ?? INTERNAL_NEW_TAB_URL);
  }, [settings.homepageUrl]);

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const loadSessions = useCallback(async () => {
    try {
      const list = await api.sessions.list();
      setSessions(list);
    } catch {
      setSessions([]);
    }
  }, [api]);

  useEffect(() => {
    void loadSessions();
  }, [loadSessions]);

  const handleBrowseDownloadDir = async () => {
    try {
      const result = await api.dialog.pickFolder(downloadDirInput.trim() || undefined);
      if (!result.canceled && result.path) {
        setDownloadDirInput(result.path);
        await api.settings.update({ downloadDirectory: result.path });
        showToast(t('settings.downloadDirectory'), 'success');
      }
    } catch {
      showToast(t('settings.downloadDirectory'), 'error');
    }
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = sessionName.trim();
    if (!name) return;
    const openList = tabs
      .filter((tb) => !tb.isPrivate)
      .map((tb) => ({ url: tb.url, title: tb.title }));
    try {
      await api.sessions.save(name, openList);
      setSessionName('');
      await loadSessions();
      showToast(t('sessions.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSaveHomepage = async () => {
    const nextUrl = homepageInput.trim() || INTERNAL_NEW_TAB_URL;
    setHomepageInput(nextUrl);
    if (nextUrl === (settings.homepageUrl ?? INTERNAL_NEW_TAB_URL)) return;
    await runSettingUpdate(async () => {
      await api.settings.update({ homepageUrl: nextUrl });
      showToast(t('settings.homepageUrl'), 'success');
    });
  };

  return (
    <>
      <SectionTitle title={t('settings.startup')} desc={t('settings.startupDesc')} />
      <SettingCard title={t('settings.sessionBehavior')}>
        <SettingRow label={t('settings.restoreSession')}>
          <ToggleSwitch
            ariaLabel={t('settings.restoreSession')}
            checked={settings.restoreSessionOnStartup}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ restoreSessionOnStartup: v }))
            }
          />
        </SettingRow>
        <SettingRow label={t('settings.newTabPage')}>
          <select
            aria-label={t('settings.newTabPage')}
            value={settings.newTabPage ?? 'aether'}
            onChange={(e) =>
              void runSettingUpdate(() =>
                api.settings.update({
                  newTabPage: e.target.value as typeof settings.newTabPage,
                }),
              )
            }
            className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
          >
            <option value="aether">{t('settings.newTabAether')}</option>
            <option value="blank">{t('settings.newTabBlank')}</option>
            {settings.newTabPage === 'custom' && (
              <option value="custom">custom</option>
            )}
          </select>
        </SettingRow>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleSaveHomepage();
          }}
          className="pt-1 space-y-1.5"
        >
          <label className="block text-[12px] text-chrome-muted">
            {t('settings.homepageUrl')}
          </label>
          <div className="flex gap-2">
            <input
              aria-label={t('settings.homepageUrl')}
              value={homepageInput}
              onChange={(e) => setHomepageInput(e.target.value)}
              onBlur={() => void handleSaveHomepage()}
              placeholder={t('settings.homepagePlaceholder')}
              className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
            />
            <button
              type="submit"
              className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium shrink-0"
            >
              {t('common.save')}
            </button>
          </div>
        </form>
        <SettingRow label={t('settings.askDownload')}>
          <ToggleSwitch
            ariaLabel={t('settings.askDownload')}
            checked={settings.askWhereToSave}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ askWhereToSave: v }))
            }
          />
        </SettingRow>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void runSettingUpdate(async () => {
              await api.settings.update({ downloadDirectory: downloadDirInput.trim() });
              showToast(t('settings.downloadDirectory'), 'success');
            });
          }}
          className="pt-1 space-y-1.5"
        >
          <label className="block text-[12px] text-chrome-muted">
            {t('settings.downloadDirectory')}
          </label>
          <div className="flex gap-2">
            <input
              value={downloadDirInput}
              onChange={(e) => setDownloadDirInput(e.target.value)}
              onBlur={() => {
                if (downloadDirInput.trim() !== (settings.downloadDirectory ?? '')) {
                  void runSettingUpdate(() =>
                    api.settings.update({ downloadDirectory: downloadDirInput.trim() }),
                  );
                }
              }}
              placeholder={t('settings.downloadDirectoryPlaceholder')}
              className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
            />
            <button
              type="button"
              onClick={() => void handleBrowseDownloadDir()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium shrink-0"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              {t('settings.browseFolder')}
            </button>
            <button
              type="submit"
              className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium shrink-0"
            >
              {t('common.save')}
            </button>
          </div>
        </form>
      </SettingCard>

      {/* Tab Islands & Mouse Gestures */}
      <SettingCard title={t('islands.title')}>
        <SettingRow label={t('islands.autoGroup')}>
          <ToggleSwitch
            ariaLabel={t('islands.autoGroup')}
            checked={Boolean(settings.autoTabIslands)}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ autoTabIslands: v }))
            }
          />
        </SettingRow>
        <p className="text-[11px] text-chrome-muted flex items-center gap-1.5">
          <Layers className="w-3.5 h-3.5 text-accent shrink-0" />
          {t('islands.autoGroupDesc')}
        </p>
      </SettingCard>

      <SettingCard title={t('gestures.title')}>
        <SettingRow label={t('gestures.enable')}>
          <ToggleSwitch
            ariaLabel={t('gestures.enable')}
            checked={Boolean(settings.mouseGesturesEnabled)}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ mouseGesturesEnabled: v }))
            }
          />
        </SettingRow>
        <p className="text-[11px] text-chrome-muted flex items-center gap-1.5">
          <MousePointerClick className="w-3.5 h-3.5 text-accent shrink-0" />
          {t('gestures.hint')}
        </p>
        {settings.mouseGesturesEnabled && (
          <div className="grid grid-cols-2 gap-1.5 pt-1 text-[11px] text-chrome-muted">
            <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
              {t('gestures.back')}
            </div>
            <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
              {t('gestures.forward')}
            </div>
            <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
              {t('gestures.closeTab')}
            </div>
            <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
              {t('gestures.newTab')}
            </div>
          </div>
        )}
      </SettingCard>

      {/* Saved Sessions */}
      <SettingCard title={t('sessions.title')}>
        <form onSubmit={handleSaveSession} className="flex gap-2">
          <input
            required
            value={sessionName}
            onChange={(e) => setSessionName(e.target.value)}
            placeholder={t('sessions.namePlaceholder')}
            className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
          />
          <button
            type="submit"
            className="px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium shrink-0"
          >
            {t('sessions.saveCurrent')}
          </button>
        </form>
        {sessions.length === 0 ? (
          <div className="text-[12px] text-chrome-muted py-2">{t('sessions.empty')}</div>
        ) : (
          <div className="space-y-1.5 pt-1">
            {sessions.map((s) => (
              <div
                key={s.id}
                className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome"
              >
                <div className="min-w-0 flex-1">
                  <div className="text-[12px] font-semibold truncate">{s.name}</div>
                  <div className="text-[10px] text-chrome-muted">
                    {t('workspace.tabsCount', { count: s.tabs.length })} ·{' '}
                    {new Date(s.createdAt).toLocaleDateString()}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={async () => {
                      try {
                        await api.sessions.restore(s.id);
                        showToast(t('sessions.restoredToast'), 'success');
                      } catch {
                        showToast(t('common.actionFailed'), 'error');
                      }
                    }}
                    className="px-2.5 py-1 rounded-lg bg-accent-soft text-accent text-[11px] font-medium"
                  >
                    {t('sessions.restore')}
                  </button>
                  <button
                    type="button"
                    aria-label={`${t('common.delete')} ${s.name}`}
                    onClick={async () => {
                      try {
                        await api.sessions.delete(s.id);
                        await loadSessions();
                      } catch {
                        showToast(t('common.actionFailed'), 'error');
                      }
                    }}
                    className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </SettingCard>
    </>
  );
};

export const UpdaterAboutSection: React.FC = () => {
  const { api, settings } = useSettings();
  const { showToast } = useToast();
  const { updateState, checkForUpdates, downloadUpdate, installAndRestart } = useAppUpdate();
  const { t } = useI18n();

  const [installStatus, setInstallStatus] = useState<AppInstallStatus | null>(null);
  const [desktopShortcut, setDesktopShortcut] = useState(true);
  const [installingWindows, setInstallingWindows] = useState(false);

  useEffect(() => {
    let active = true;
    api.app
      .getInstallStatus()
      .then((status) => {
        if (active) setInstallStatus(status);
      })
      .catch(() => {
        // ignore if unsupported
      });
    return () => {
      active = false;
    };
  }, [api]);

  const handleInstallWindows = async () => {
    setInstallingWindows(true);
    try {
      const next = await api.app.installToWindows(desktopShortcut);
      setInstallStatus(next);
      showToast(t('installer.installSuccess'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setInstallingWindows(false);
    }
  };

  const handleOpenDefaultApps = async () => {
    try {
      await api.app.openDefaultApps();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      <SectionTitle title={t('settings.about')} desc={t('updater.sectionDesc')} />

      <SettingCard title={t('updater.cardTitle')}>
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <span className="text-[15px] font-bold">
                Aether Browser v{updateState.currentVersion || APP_VERSION}
              </span>
              <span
                className={`px-2 py-0.5 rounded-full text-[11px] font-semibold ${
                  updateState.status === 'available' || updateState.status === 'ready'
                    ? 'bg-accent-soft text-accent'
                    : updateState.status === 'error'
                      ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                      : updateState.status === 'up-to-date'
                        ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                        : 'bg-chrome-elevated text-chrome-muted'
                }`}
              >
                {updateState.status === 'checking'
                  ? t('updater.statusChecking')
                  : updateState.status === 'available'
                    ? t('updater.availableTitle', {
                        version: updateState.latestVersion ?? '',
                      })
                    : updateState.status === 'downloading'
                      ? t('updater.downloadingTitle', {
                          version: updateState.latestVersion ?? '',
                        })
                      : updateState.status === 'ready'
                        ? t('updater.readyTitle', {
                            version: updateState.latestVersion ?? '',
                          })
                        : updateState.status === 'up-to-date'
                          ? t('updater.statusUpToDate')
                          : updateState.status === 'error'
                            ? t('updater.statusError')
                            : t('updater.statusIdle')}
              </span>
            </div>
            {updateState.checkedAt ? (
              <div className="text-[11px] text-chrome-muted">
                {t('updater.lastChecked', {
                  time: new Date(updateState.checkedAt).toLocaleString(),
                })}
              </div>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={
                updateState.status === 'checking' || updateState.status === 'downloading'
              }
              onClick={() => void checkForUpdates()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${
                  updateState.status === 'checking' ? 'animate-spin' : ''
                }`}
              />
              {t('updater.checkNow')}
            </button>

            {(updateState.status === 'available' ||
              (updateState.status === 'error' && Boolean(updateState.downloadUrl))) && (
              <button
                type="button"
                onClick={() => void downloadUpdate()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold"
              >
                <ArrowDownToLine className="w-3.5 h-3.5" />
                {t('updater.downloadBtn')}
              </button>
            )}

            {updateState.status === 'ready' && (
              <button
                type="button"
                onClick={() => void installAndRestart()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold"
              >
                <Sparkles className="w-3.5 h-3.5" />
                {t('updater.restartBtn')}
              </button>
            )}
          </div>
        </div>

        {updateState.status === 'downloading' && (
          <div className="space-y-1.5 pt-2">
            <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
              <span>
                {formatBytes(updateState.downloadedBytes)} /{' '}
                {updateState.totalBytes > 0 ? formatBytes(updateState.totalBytes) : '—'}
              </span>
              <span>{updateState.percent}%</span>
            </div>
            <div className="w-full h-2 rounded-full bg-chrome-bg border border-chrome overflow-hidden">
              <div
                className="h-full bg-accent transition-[width] duration-200"
                style={{ width: `${Math.min(100, Math.max(4, updateState.percent))}%` }}
              />
            </div>
          </div>
        )}

        {updateState.status === 'ready' && updateState.sha256Verified && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[12px] font-medium">
            <CheckCircle2 className="w-4 h-4 shrink-0" />
            <span>{t('updater.shaVerified')}</span>
          </div>
        )}

        {updateState.status === 'error' && updateState.error && (
          <div className="px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[12px]">
            {updateState.error}
          </div>
        )}

        <SettingRow label={t('updater.autoCheckLabel')}>
          <ToggleSwitch
            ariaLabel={t('updater.autoCheckLabel')}
            checked={settings.autoCheckUpdates !== false}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ autoCheckUpdates: v }))
            }
          />
        </SettingRow>

        <div className="flex items-start justify-between gap-4 py-1 pt-2 border-t border-chrome">
          <div className="min-w-0">
            <div className="text-[13px]">{t('updater.strictSignatureLabel')}</div>
            <p className="text-[11px] text-chrome-muted mt-0.5">
              {t('updater.strictSignatureDesc')}
            </p>
          </div>
          <ToggleSwitch
            ariaLabel={t('updater.strictSignatureLabel')}
            checked={settings.strictUpdateSignature !== false}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ strictUpdateSignature: v }))
            }
          />
        </div>
      </SettingCard>

      {updateState.releaseNotes && (
        <SettingCard
          title={
            updateState.releaseName || `v${updateState.latestVersion ?? APP_VERSION}`
          }
        >
          <pre className="whitespace-pre-wrap font-sans text-[12px] leading-relaxed text-chrome-muted max-h-60 overflow-y-auto">
            {updateState.releaseNotes}
          </pre>
        </SettingCard>
      )}

      <SettingCard title={t('installer.title')}>
        <p className="text-[12px] text-chrome-muted">{t('installer.desc')}</p>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <span
              className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold ${
                installStatus?.installed
                  ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                  : 'bg-chrome-elevated text-chrome-muted'
              }`}
            >
              {installStatus?.installed
                ? t('installer.statusInstalled')
                : t('installer.statusPortable')}
            </span>
            {installStatus?.installPath && (
              <div className="text-[11px] text-chrome-muted font-mono truncate">
                {t('installer.installPathLabel')}: {installStatus.installPath}
              </div>
            )}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={installingWindows}
              onClick={() => void handleInstallWindows()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent hover:opacity-90 text-[var(--aether-accent-fg)] text-[12px] font-semibold disabled:opacity-50"
            >
              <HardDriveDownload className="w-3.5 h-3.5" />
              {installingWindows
                ? t('installer.installing')
                : installStatus?.installed
                  ? t('installer.reinstallBtn')
                  : t('installer.installBtn')}
            </button>
            <button
              type="button"
              onClick={() => void handleOpenDefaultApps()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              {t('installer.defaultAppsBtn')}
            </button>
          </div>
        </div>
        <SettingRow label={t('installer.desktopShortcut')}>
          <ToggleSwitch
            ariaLabel={t('installer.desktopShortcut')}
            checked={desktopShortcut}
            onChange={setDesktopShortcut}
          />
        </SettingRow>
      </SettingCard>

      <SettingCard title={t('updater.linksTitle')}>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-[12px] text-chrome-muted">
            github.com/MuharremDidici/aether-browser
          </span>
          <button
            type="button"
            onClick={() =>
              api.tabs.create({
                url:
                  updateState.releaseUrl ||
                  'https://github.com/MuharremDidici/aether-browser/releases',
                activate: true,
              })
            }
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            {t('updater.viewReleases')}
          </button>
        </div>
      </SettingCard>
    </>
  );
};
