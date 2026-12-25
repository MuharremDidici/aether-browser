import React, { useEffect, useRef, useState } from 'react';
import { FolderOpen, Layers, MousePointerClick } from 'lucide-react';
import { INTERNAL_NEW_TAB_URL } from '@shared/constants';
import {
  CapabilityGate,
  useApi,
  useCapabilities,
  useSettingsCore,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';
import { StartupSessionsCard } from './StartupSessionsCard';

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
  const capabilities = useCapabilities();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [downloadDirInput, setDownloadDirInput] = useState(settings.downloadDirectory ?? '');
  const [downloadDirError, setDownloadDirError] = useState('');
  const [homepageInput, setHomepageInput] = useState(
    settings.homepageUrl ?? INTERNAL_NEW_TAB_URL
  );
  const [homepageError, setHomepageError] = useState('');

  const lastSavedHomepageRef = useRef(settings.homepageUrl ?? INTERNAL_NEW_TAB_URL);
  const lastSavedDownloadDirRef = useRef(settings.downloadDirectory ?? '');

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
            className="aether-input w-auto text-caption"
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
          <label htmlFor="settings-homepage-url" className="block text-caption text-chrome-muted">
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
              className="aether-input flex-1 min-w-0 text-caption font-mono"
            />
            <button type="submit" className="aether-btn-primary shrink-0">
              {t('common.save')}
            </button>
          </div>
          {homepageError && (
            <p className="text-micro text-[var(--aether-danger-fg)]">{homepageError}</p>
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
        <SettingRow label={tl(t, 'settings.todayAutoArchiveHours', 'Auto-archive Today tabs after')}>
          <select
            aria-label={tl(t, 'settings.todayAutoArchiveHours', 'Auto-archive Today tabs after')}
            value={settings.todayAutoArchiveHours ?? 24}
            onChange={(e) =>
              void runSettingUpdate(() =>
                api.settings.update({ todayAutoArchiveHours: Number(e.target.value) })
              )
            }
            className="aether-input w-auto text-caption font-mono tabular-nums"
          >
            {[12, 24, 48, 72, 168].map((hours) => (
              <option key={hours} value={hours}>
                {hours}h
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow
          label={tl(t, 'settings.globalLauncherEnabled', 'Global Quick Launcher')}
          description={tl(
            t,
            'settings.globalLauncherDesc',
            'Enable opening the command palette with the global launcher shortcut.'
          )}
        >
          <ToggleSwitch
            ariaLabel={tl(t, 'settings.globalLauncherEnabled', 'Global Quick Launcher')}
            checked={settings.globalLauncherEnabled ?? true}
            onChange={(v) =>
              void runSettingUpdate(() => api.settings.update({ globalLauncherEnabled: v }))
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
          <label htmlFor="settings-download-dir" className="block text-caption text-chrome-muted">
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
              className="aether-input flex-1 min-w-[160px] text-caption font-mono"
            />
            <button
              type="button"
              onClick={() => void handleBrowseDownloadDir()}
              className="aether-btn-secondary shrink-0"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              {t('settings.browseFolder')}
            </button>
            <button type="submit" className="aether-btn-primary shrink-0">
              {t('common.save')}
            </button>
          </div>
          {downloadDirError && (
            <p className="text-micro text-[var(--aether-danger-fg)]">{downloadDirError}</p>
          )}
        </form>
      </SettingCard>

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
        <p className="text-micro text-chrome-muted flex items-center gap-1.5">
          <Layers className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          {t('islands.autoGroupDesc')}
        </p>
        <div className="flex flex-wrap gap-1.5 pt-1">
          <CapabilityGate feature="spacesEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Spaces
            </span>
          </CapabilityGate>
          <CapabilityGate feature="spaceRouterEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Space Router
            </span>
          </CapabilityGate>
          <CapabilityGate feature="tunnelUiEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Tunnel UI
            </span>
          </CapabilityGate>
          <CapabilityGate feature="aggressiveShieldDefault">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Aggressive Shield
            </span>
          </CapabilityGate>
          <CapabilityGate feature="ecoHudEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Eco HUD
            </span>
          </CapabilityGate>
          <CapabilityGate feature="gameDetectionEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Game Detection
            </span>
          </CapabilityGate>
          <CapabilityGate feature="workCanvasEnabled">
            <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
              Work Canvas
            </span>
          </CapabilityGate>
          <span className="sr-only">
            {tl(t, 'settings.capabilitiesTitle', 'Active persona capabilities')}:{' '}
            {capabilities.persona ?? settings.personaPreset ?? 'minimal'}
          </span>
        </div>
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
        <p className="text-micro text-chrome-muted flex items-center gap-1.5">
          <MousePointerClick className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          {t('gestures.hint')}
        </p>
        {settings.mouseGesturesEnabled && (
          <div
            className={`grid gap-2 pt-1 text-micro text-chrome-muted ${
              compact ? 'grid-cols-1' : 'grid-cols-2'
            }`}
          >
            <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
              {t('gestures.back')}
            </div>
            <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
              {t('gestures.forward')}
            </div>
            <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
              {t('gestures.closeTab')}
            </div>
            <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
              {t('gestures.newTab')}
            </div>
          </div>
        )}
      </SettingCard>

      <StartupSessionsCard />
    </>
  );
};
