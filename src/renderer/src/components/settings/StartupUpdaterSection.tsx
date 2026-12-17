import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowDownToLine,
  CheckCircle2,
  ExternalLink,
  FolderOpen,
  HardDriveDownload,
  Layers,
  Loader2,
  MousePointerClick,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import { APP_VERSION, INTERNAL_NEW_TAB_URL } from '@shared/constants';
import type { AppInstallStatus, SessionSnapshot } from '@shared/types';
import {
  useApi,
  useAppUpdate,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatBytes, formatDate, formatDateTime } from '../../utils/format';
import { isSafeHttpUrl } from '../../utils/navigation';
import { SafeMarkdownPreview } from '../panels/SafeMarkdownPreview';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

function normalizeValidHomepageUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return INTERNAL_NEW_TAB_URL;
  if (/^aether:\/\/[a-z0-9-]+([/?#].*)?$/i.test(trimmed)) {
    return trimmed;
  }
  if (/^https?:\/\//i.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      if ((parsed.protocol === 'http:' || parsed.protocol === 'https:') && parsed.hostname) {
        return parsed.toString();
      }
    } catch {
      return null;
    }
    return null;
  }
  return null;
}

function isValidDownloadDirectory(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (/[\u0000-\u001f\u007f<>"|?*]/.test(trimmed)) return false;
  return /^(?:[A-Za-z]:[\\/]|\\\\|\/|~(?:[\\/]|$))/.test(trimmed);
}

export const StartupSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { tabs } = useTabsCore();
  const { t, lang } = useI18n();

  const [downloadDirInput, setDownloadDirInput] = useState(settings.downloadDirectory ?? '');
  const [downloadDirError, setDownloadDirError] = useState('');
  const [homepageInput, setHomepageInput] = useState(
    settings.homepageUrl ?? INTERNAL_NEW_TAB_URL
  );
  const [homepageError, setHomepageError] = useState('');
  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');
  const [sessionError, setSessionError] = useState('');
  const [confirmDeleteSessionId, setConfirmDeleteSessionId] = useState<string | null>(null);

  const lastSavedHomepageRef = useRef(settings.homepageUrl ?? INTERNAL_NEW_TAB_URL);
  const lastSavedDownloadDirRef = useRef(settings.downloadDirectory ?? '');
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    const dir = settings.downloadDirectory ?? '';
    setDownloadDirInput(dir);
    lastSavedDownloadDirRef.current = dir;
    setDownloadDirError('');
  }, [settings.downloadDirectory]);

  useEffect(() => {
    const home = settings.homepageUrl ?? INTERNAL_NEW_TAB_URL;
    setHomepageInput(home);
    lastSavedHomepageRef.current = home;
    setHomepageError('');
  }, [settings.homepageUrl]);

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const loadSessions = useCallback(async () => {
    try {
      const list = await api.sessions.list();
      if (mountedRef.current) setSessions(list);
    } catch {
      if (mountedRef.current) setSessions([]);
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
        setDownloadDirError('');
        await api.settings.update({ downloadDirectory: result.path });
        lastSavedDownloadDirRef.current = result.path;
        onSettingSaved?.();
        showToast(t('settings.savedToast'), 'success');
      }
    } catch {
      showToast(t('settings.downloadDirectory'), 'error');
    }
  };

  const handleSaveDownloadDir = async (notifyOnInvalid = true) => {
    const trimmed = downloadDirInput.trim();
    if (!isValidDownloadDirectory(trimmed)) {
      const msg = t('settings.downloadDirectoryPlaceholder');
      setDownloadDirError(msg);
      if (notifyOnInvalid) showToast(t('settings.downloadDirectory'), 'error');
      return;
    }
    setDownloadDirError('');
    if (trimmed === lastSavedDownloadDirRef.current) return;
    await runSettingUpdate(async () => {
      await api.settings.update({ downloadDirectory: trimmed });
      lastSavedDownloadDirRef.current = trimmed;
      showToast(t('settings.savedToast'), 'success');
    });
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = sessionName.trim();
    if (!name) {
      setSessionError(t('sessions.namePlaceholder'));
      return;
    }
    const openList = tabs
      .filter((tb) => !tb.isPrivate)
      .map((tb) => ({ url: tb.url, title: tb.title }));
    if (openList.length === 0) {
      setSessionError(t('sessions.empty'));
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    setSessionError('');
    try {
      await api.sessions.save(name, openList);
      setSessionName('');
      await loadSessions();
      showToast(t('sessions.savedToast'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleSaveHomepage = async (notifyToast = true) => {
    const validated = normalizeValidHomepageUrl(homepageInput);
    if (!validated) {
      const msg = t('settings.invalidHomepageUrl');
      setHomepageError(msg);
      if (notifyToast) {
        showToast(msg, 'error');
      }
      return;
    }
    setHomepageError('');
    setHomepageInput(validated);
    if (validated === lastSavedHomepageRef.current) return;
    await runSettingUpdate(async () => {
      await api.settings.update({ homepageUrl: validated });
      lastSavedHomepageRef.current = validated;
      showToast(t('settings.savedToast'), 'success');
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
                })
              )
            }
            className="px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px]"
          >
            <option value="aether">{t('settings.newTabAether')}</option>
            <option value="blank">{t('settings.newTabBlank')}</option>
            {settings.newTabPage === 'custom' && (
              <option value="custom">{t('newtab.customBackdrop')}</option>
            )}
          </select>
        </SettingRow>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleSaveHomepage(true);
          }}
          className="pt-1 space-y-1.5"
        >
          <label htmlFor="settings-homepage-url" className="block text-[12px] text-chrome-muted">
            {t('settings.homepageUrl')}
          </label>
          <div className="flex gap-2">
            <input
              id="settings-homepage-url"
              aria-label={t('settings.homepageUrl')}
              value={homepageInput}
              onChange={(e) => {
                setHomepageInput(e.target.value);
                if (homepageError) setHomepageError('');
              }}
              onBlur={() => void handleSaveHomepage(false)}
              placeholder={t('settings.homepagePlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
            >
              {t('common.save')}
            </button>
          </div>
          {homepageError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{homepageError}</p>
          )}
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
            void handleSaveDownloadDir(true);
          }}
          className="pt-1 space-y-1.5"
        >
          <label htmlFor="settings-download-dir" className="block text-[12px] text-chrome-muted">
            {t('settings.downloadDirectory')}
          </label>
          <div className="flex flex-wrap gap-2">
            <input
              id="settings-download-dir"
              aria-label={t('settings.downloadDirectory')}
              value={downloadDirInput}
              onChange={(e) => {
                setDownloadDirInput(e.target.value);
                if (downloadDirError) setDownloadDirError('');
              }}
              onBlur={() => void handleSaveDownloadDir(false)}
              placeholder={t('settings.downloadDirectoryPlaceholder')}
              className="flex-1 min-w-[160px] px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="button"
              onClick={() => void handleBrowseDownloadDir()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium shrink-0"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              {t('settings.browseFolder')}
            </button>
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
            >
              {t('common.save')}
            </button>
          </div>
          {downloadDirError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{downloadDirError}</p>
          )}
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
          <Layers className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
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
          <MousePointerClick className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          {t('gestures.hint')}
        </p>
        {settings.mouseGesturesEnabled && (
          <div
            className={`grid gap-2 pt-1 text-[11px] text-chrome-muted ${
              compact ? 'grid-cols-1' : 'grid-cols-2'
            }`}
          >
            <div className="px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {t('gestures.back')}
            </div>
            <div className="px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {t('gestures.forward')}
            </div>
            <div className="px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {t('gestures.closeTab')}
            </div>
            <div className="px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {t('gestures.newTab')}
            </div>
          </div>
        )}
      </SettingCard>

      {/* Saved Sessions */}
      <SettingCard title={t('sessions.title')}>
        <form onSubmit={handleSaveSession} noValidate className="space-y-1.5">
          <div className="flex gap-2">
            <input
              required
              aria-label={t('sessions.namePlaceholder')}
              value={sessionName}
              onChange={(e) => {
                setSessionName(e.target.value);
                if (sessionError) setSessionError('');
              }}
              placeholder={t('sessions.namePlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
            />
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0"
            >
              {t('sessions.saveCurrent')}
            </button>
          </div>
          {sessionError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{sessionError}</p>
          )}
        </form>
        {sessions.length === 0 ? (
          <div className="text-[12px] text-chrome-muted py-2">{t('sessions.empty')}</div>
        ) : (
          <div className="space-y-2 pt-1">
            {sessions.map((s) => {
              const isConfirming = confirmDeleteSessionId === s.id;
              return (
                <div
                  key={s.id}
                  className="flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-[12px] font-semibold truncate">{s.name}</div>
                    <div className="text-[11px] text-chrome-muted">
                      {t('workspace.tabsCount', { count: s.tabs.length })} ·{' '}
                      {formatDate(s.createdAt, lang)}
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
                      className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold"
                    >
                      {t('sessions.restore')}
                    </button>
                    {isConfirming ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              await api.sessions.delete(s.id);
                              setConfirmDeleteSessionId(null);
                              await loadSessions();
                            } catch {
                              showToast(t('common.actionFailed'), 'error');
                            }
                          }}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                        >
                          {t('common.confirm')}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmDeleteSessionId(null)}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] text-chrome-muted text-[11px]"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${s.name}`}
                        onClick={() => setConfirmDeleteSessionId(s.id)}
                        className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </SettingCard>
    </>
  );
};

export const UpdaterAboutSection: React.FC<{ onSettingSaved?: () => void }> = ({
  onSettingSaved,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { updateState, checkForUpdates, downloadUpdate, installAndRestart } = useAppUpdate();
  const { t, lang } = useI18n();
  const tl = (key: string, fallback: string) => {
    const val = t(key);
    return val === key ? fallback : val;
  };

  const [installStatus, setInstallStatus] = useState<AppInstallStatus | null>(null);
  const [desktopShortcut, setDesktopShortcut] = useState(true);
  const [installingWindows, setInstallingWindows] = useState(false);
  const [checkingBusy, setCheckingBusy] = useState(false);
  const [downloadingBusy, setDownloadingBusy] = useState(false);
  const [restartingBusy, setRestartingBusy] = useState(false);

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

  const handleCheckUpdates = async () => {
    if (checkingBusy || updateState.status === 'checking' || updateState.status === 'downloading') {
      return;
    }
    setCheckingBusy(true);
    try {
      await checkForUpdates();
    } finally {
      setCheckingBusy(false);
    }
  };

  const handleDownloadUpdate = async () => {
    if (downloadingBusy || updateState.status === 'downloading') return;
    setDownloadingBusy(true);
    try {
      await downloadUpdate();
    } finally {
      setDownloadingBusy(false);
    }
  };

  const handleInstallRestart = async () => {
    if (restartingBusy) return;
    setRestartingBusy(true);
    try {
      await installAndRestart();
    } finally {
      setRestartingBusy(false);
    }
  };

  const handleInstallWindows = async () => {
    if (installingWindows) return;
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
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const clampedPercent = Math.min(100, Math.max(0, Math.round(updateState.percent)));

  return (
    <>
      <SectionTitle title={t('settings.about')} desc={t('updater.sectionDesc')} />

      <SettingCard title={t('updater.cardTitle')}>
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="font-display text-[15px] font-bold">
                Aether Browser v{updateState.currentVersion || APP_VERSION}
              </span>
              <span
                className={`px-2.5 py-0.5 rounded-full font-mono text-[11px] font-semibold ${
                  updateState.status === 'available' || updateState.status === 'ready'
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : updateState.status === 'error'
                      ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                      : updateState.status === 'up-to-date'
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                        : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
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
                  time: formatDateTime(updateState.checkedAt, lang),
                })}
              </div>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={
                checkingBusy ||
                downloadingBusy ||
                updateState.status === 'checking' ||
                updateState.status === 'downloading'
              }
              onClick={() => void handleCheckUpdates()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium disabled:opacity-50"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${
                  checkingBusy || updateState.status === 'checking' ? 'animate-spin' : ''
                }`}
              />
              {t('updater.checkNow')}
            </button>

            {(updateState.status === 'available' ||
              (updateState.status === 'error' && Boolean(updateState.downloadUrl))) && (
              <button
                type="button"
                disabled={downloadingBusy}
                onClick={() => void handleDownloadUpdate()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-50"
              >
                {downloadingBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <ArrowDownToLine className="w-3.5 h-3.5" />
                )}
                {t('updater.downloadBtn')}
              </button>
            )}

            {updateState.status === 'ready' && (
              <button
                type="button"
                disabled={restartingBusy}
                onClick={() => void handleInstallRestart()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-50"
              >
                {restartingBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <RefreshCw className="w-3.5 h-3.5" />
                )}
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
              <span className="font-mono text-[var(--aether-tonal-teal)]">{clampedPercent}%</span>
            </div>
            <div
              role="progressbar"
              aria-label={t('updater.downloadingTitle', {
                version: updateState.latestVersion ?? '',
              })}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={clampedPercent}
              className="w-full h-2 rounded-full bg-[var(--aether-tonal-surface)] overflow-hidden"
            >
              <div
                className="h-full w-full bg-[var(--aether-tonal-teal)] origin-left transition-transform duration-200"
                style={{ transform: `scaleX(${Math.max(0, Math.min(1, clampedPercent / 100))})` }}
              />
            </div>
          </div>
        )}

        {updateState.status === 'ready' && updateState.sha256Verified && (
          <div className="flex items-center gap-2 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[12px] font-medium">
            <CheckCircle2 className="w-4 h-4 shrink-0" />
            <span>{t('updater.shaVerified')}</span>
          </div>
        )}

        {(updateState.status === 'error' || Boolean(updateState.error)) && (
          <div className="p-3.5 rounded-[14px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] space-y-2">
            <div>{updateState.error || t('common.actionFailed')}</div>
            <p className="text-[11px] opacity-90">
              {tl(
                'updater.errorRecoveryHint',
                'Automatic update failed. Try again or download the latest release directly from GitHub.'
              )}
            </p>
            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <button
                type="button"
                disabled={
                  checkingBusy ||
                  downloadingBusy ||
                  updateState.status === 'checking' ||
                  updateState.status === 'downloading'
                }
                onClick={() => void handleCheckUpdates()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-50"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${checkingBusy ? 'animate-spin' : ''}`} />
                {t('error.retry')}
              </button>
              <button
                type="button"
                onClick={() =>
                  void api.tabs
                    .create({
                      url: 'https://github.com/MuharremDidici/aether-browser/releases/latest',
                      activate: true,
                    })
                    .catch(() => showToast(t('common.actionFailed'), 'error'))
                }
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-chrome text-[12px] font-medium"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                {tl('updater.openReleasesFallback', 'Open GitHub Releases')}
              </button>
            </div>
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

        <div className="flex items-start justify-between gap-4 py-1 pt-2 border-t border-[var(--aether-border)]">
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
          <div className="max-h-60 overflow-y-auto pr-1">
            <SafeMarkdownPreview
              content={updateState.releaseNotes}
              copyLabel={t('markdown.copyCode')}
              copiedLabel={t('markdown.copied')}
              onOpenLink={(url) =>
                void api.tabs
                  .create({ url, activate: true })
                  .catch(() => showToast(t('common.actionFailed'), 'error'))
              }
            />
          </div>
        </SettingCard>
      )}

      <SettingCard title={t('installer.title')}>
        <p className="text-[12px] text-chrome-muted">{t('installer.desc')}</p>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <span
              className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full font-mono text-[11px] font-semibold ${
                installStatus?.installed
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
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
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] hover:opacity-95 text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold disabled:opacity-50"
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
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium"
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
          <span className="font-mono text-[12px] text-chrome-muted">
            github.com/MuharremDidici/aether-browser
          </span>
          <button
            type="button"
            onClick={() =>
              void api.tabs
                .create({
                  url:
                    isSafeHttpUrl(updateState.releaseUrl) ??
                    'https://github.com/MuharremDidici/aether-browser/releases',
                  activate: true,
                })
                .catch(() => showToast(t('common.actionFailed'), 'error'))
            }
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            {t('updater.viewReleases')}
          </button>
        </div>
      </SettingCard>
    </>
  );
};
