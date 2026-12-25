import React, { useEffect, useState } from 'react';
import {
  ArrowDownToLine,
  CheckCircle2,
  ExternalLink,
  Loader2,
  RefreshCw,
} from 'lucide-react';
import { APP_VERSION } from '@shared/constants';
import type { AppInstallStatus } from '@shared/types';
import {
  useApi,
  useAppUpdate,
  useSettingsCore,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { formatBytes, formatDateTime } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { SafeMarkdownPreview } from '../panels/SafeMarkdownPreview';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';
import { StartupInstallerCards } from './StartupInstallerCards';

export const UpdaterAboutSection: React.FC<{ onSettingSaved?: () => void }> = ({
  onSettingSaved,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { updateState, checkForUpdates, downloadUpdate, installAndRestart } = useAppUpdate();
  const { t, lang } = useI18n();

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
      .catch((err) => {
        logIgnoredError('UpdaterAboutSection.getInstallStatus', err);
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
              <span className="font-display text-subhead font-bold">
                Aether Browser v{updateState.currentVersion || APP_VERSION}
              </span>
              <span
                className={`aether-badge font-mono ${
                  updateState.status === 'available' || updateState.status === 'ready'
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : updateState.status === 'error'
                      ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                      : updateState.status === 'up-to-date'
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                        : 'bg-tonal-tile text-chrome-muted shadow-ae-rest'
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
              <div className="text-micro text-chrome-muted">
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
              className="aether-btn-secondary"
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${
                  checkingBusy || updateState.status === 'checking' ? 'animate-spin motion-reduce:animate-none' : ''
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
                className="aether-btn-primary"
              >
                {downloadingBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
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
                className="aether-btn-primary"
              >
                {restartingBusy ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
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
            <div className="flex items-center justify-between text-micro text-chrome-muted tabular-nums">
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
                className="h-full w-full bg-[var(--aether-tonal-teal)] origin-left rtl:origin-right transition-transform duration-ae-state"
                style={{ transform: `scaleX(${Math.max(0, Math.min(1, clampedPercent / 100))})` }}
              />
            </div>
          </div>
        )}

        {updateState.status === 'ready' && updateState.sha256Verified && (
          <div className="flex items-center gap-2 px-3.5 py-2 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-caption font-medium">
            <CheckCircle2 className="w-4 h-4 shrink-0" />
            <span>{t('updater.shaVerified')}</span>
          </div>
        )}

        {(updateState.status === 'error' || Boolean(updateState.error)) && (
          <div className="p-3.5 rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-caption space-y-2">
            <div>{updateState.error || t('common.actionFailed')}</div>
            <p className="text-micro opacity-90">
              {tl(
                t,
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
                className="aether-btn-primary"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${checkingBusy ? 'animate-spin motion-reduce:animate-none' : ''}`} />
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
                    .catch((err) => {
                      logIgnoredError('UpdaterAboutSection.openReleasesFallback', err);
                      showToast(t('common.actionFailed'), 'error');
                    })
                }
                className="aether-btn-secondary"
              >
                <ExternalLink className="w-3.5 h-3.5" />
                {tl(t, 'updater.openReleasesFallback', 'Open GitHub Releases')}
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
            <div className="text-body">{t('updater.strictSignatureLabel')}</div>
            <p className="text-micro text-chrome-muted mt-0.5">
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
          <div className="max-h-60 overflow-y-auto pe-1">
            <SafeMarkdownPreview
              content={updateState.releaseNotes}
              copyLabel={t('markdown.copyCode')}
              copiedLabel={t('markdown.copied')}
              onOpenLink={(url) =>
                void api.tabs
                  .create({ url, activate: true })
                  .catch((err) => {
                    logIgnoredError('UpdaterAboutSection.openReleaseNoteLink', err);
                    showToast(t('common.actionFailed'), 'error');
                  })
              }
            />
          </div>
        </SettingCard>
      )}

      <StartupInstallerCards
        installStatus={installStatus}
        installingWindows={installingWindows}
        desktopShortcut={desktopShortcut}
        releaseUrl={updateState.releaseUrl}
        onInstallWindows={() => void handleInstallWindows()}
        onOpenDefaultApps={() => void handleOpenDefaultApps()}
        onDesktopShortcutChange={setDesktopShortcut}
        onOpenReleases={(url) =>
          void api.tabs
            .create({ url, activate: true })
            .catch((err) => {
              logIgnoredError('UpdaterAboutSection.openReleases', err);
              showToast(t('common.actionFailed'), 'error');
            })
        }
        t={t}
      />
    </>
  );
};
