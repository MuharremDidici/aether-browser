import React from 'react';
import { ExternalLink, HardDriveDownload } from 'lucide-react';
import type { AppInstallStatus } from '@shared/types';
import { isSafeHttpUrl } from '../../utils/navigation';
import { ToggleSwitch } from '../ToggleSwitch';
import { SettingCard, SettingRow } from './SettingsPrimitives';

export interface StartupInstallerCardsProps {
  installStatus: AppInstallStatus | null;
  installingWindows: boolean;
  desktopShortcut: boolean;
  releaseUrl?: string | null;
  onInstallWindows: () => void;
  onOpenDefaultApps: () => void;
  onDesktopShortcutChange: (enabled: boolean) => void;
  onOpenReleases: (url: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const StartupInstallerCards: React.FC<StartupInstallerCardsProps> = ({
  installStatus,
  installingWindows,
  desktopShortcut,
  releaseUrl,
  onInstallWindows,
  onOpenDefaultApps,
  onDesktopShortcutChange,
  onOpenReleases,
  t,
}) => (
  <>
    <SettingCard title={t('installer.title')}>
      <p className="text-caption text-chrome-muted">{t('installer.desc')}</p>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-1 min-w-0">
          <span
            className={`aether-badge font-mono ${
              installStatus?.installed
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-tonal-tile text-chrome-muted shadow-ae-rest'
            }`}
          >
            {installStatus?.installed
              ? t('installer.statusInstalled')
              : t('installer.statusPortable')}
          </span>
          {installStatus?.installPath && (
            <div className="text-micro text-chrome-muted font-mono truncate">
              {t('installer.installPathLabel')}: {installStatus.installPath}
            </div>
          )}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={installingWindows}
            onClick={onInstallWindows}
            className="aether-btn-primary"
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
            onClick={onOpenDefaultApps}
            className="aether-btn-secondary"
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
          onChange={onDesktopShortcutChange}
        />
      </SettingRow>
    </SettingCard>

    <SettingCard title={t('updater.linksTitle')}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="font-mono text-caption text-chrome-muted">
          github.com/MuharremDidici/aether-browser
        </span>
        <button
          type="button"
          onClick={() =>
            onOpenReleases(
              isSafeHttpUrl(releaseUrl) ??
                'https://github.com/MuharremDidici/aether-browser/releases'
            )
          }
          className="aether-btn-secondary"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          {t('updater.viewReleases')}
        </button>
      </div>
    </SettingCard>
  </>
);
