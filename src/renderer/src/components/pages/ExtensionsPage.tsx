import React, { useMemo, useState } from 'react';
import {
  Archive,
  FolderOpen,
  FolderPlus,
  Puzzle,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import type { InstalledExtension } from '@shared/types';
import { useApi, useExtensions, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { isSafeChromeImageSrc } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';

type InstallMode = 'unpacked' | 'archive' | null;

interface ExtensionCardProps {
  ext: InstalledExtension;
  onToggle: (id: string, enabled: boolean) => void;
  onRemove: (id: string) => void;
}

const ExtensionCard: React.FC<ExtensionCardProps> = React.memo(({ ext, onToggle, onRemove }) => {
  const { t } = useI18n();
  const hasSafeIcon = Boolean(ext.iconUrl && isSafeChromeImageSrc(ext.iconUrl));

  return (
    <div
      className={`p-4 rounded-[12px] bg-chrome-surface border space-y-3 transition-[border-color,background-color] duration-150 ${
        ext.enabled ? 'border-chrome hover:border-chrome-strong' : 'border-chrome opacity-80'
      }`}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-start gap-3 min-w-0 flex-1">
          <div className="w-10 h-10 rounded-xl bg-accent-soft border border-chrome flex items-center justify-center shrink-0 overflow-hidden">
            {hasSafeIcon ? (
              <img
                src={ext.iconUrl}
                alt={ext.name}
                className="w-6 h-6 object-contain"
              />
            ) : (
              <Puzzle className="w-5 h-5 text-accent" />
            )}
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2 flex-wrap">
              <h3 className="text-[13.5px] font-semibold text-chrome truncate">{ext.name}</h3>
              <span className="aether-badge bg-chrome-bg border border-chrome text-chrome-secondary">
                {t('extensions.version', { version: ext.version })}
              </span>
              <span className="aether-badge bg-accent-soft text-accent">
                {t('extensions.manifestVersion', { version: ext.manifestVersion })}
              </span>
              <span
                className={`aether-badge ${
                  ext.enabled
                    ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                    : 'bg-chrome-elevated text-chrome-muted'
                }`}
              >
                {ext.enabled ? t('extensions.enabled') : t('extensions.disabled')}
              </span>
            </div>
            {ext.description && (
              <p className="text-[12px] text-chrome-secondary mt-1 line-clamp-2">
                {ext.description}
              </p>
            )}
            <div className="text-[11px] text-chrome-muted mt-1.5 font-mono truncate">
              <span className="font-sans font-medium text-chrome-secondary mr-1">
                {t('extensions.installPath')}:
              </span>
              {ext.installPath}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <ToggleSwitch
            checked={ext.enabled}
            onChange={(next) => onToggle(ext.id, next)}
            ariaLabel={`${ext.name} ${ext.enabled ? t('extensions.enabled') : t('extensions.disabled')}`}
          />
          <button
            type="button"
            aria-label={`${t('extensions.remove')} ${ext.name}`}
            title={t('extensions.remove')}
            onClick={() => onRemove(ext.id)}
            className="aether-btn-danger px-2.5 py-1.5 text-[11.5px]"
          >
            <Trash2 className="w-3.5 h-3.5" />
            <span>{t('extensions.remove')}</span>
          </button>
        </div>
      </div>

      <div className="pt-2 border-t border-chrome flex items-center gap-1.5 flex-wrap">
        <span className="text-[11px] font-semibold text-chrome-muted mr-1">
          {t('extensions.permissions')}:
        </span>
        {ext.permissions && ext.permissions.length > 0 ? (
          ext.permissions.map((perm) => (
            <span
              key={perm}
              className="aether-badge bg-chrome-bg border border-chrome text-chrome-secondary font-mono text-[10.5px]"
            >
              {perm}
            </span>
          ))
        ) : (
          <span className="text-[11px] text-chrome-muted">{t('extensions.noPermissions')}</span>
        )}
      </div>
    </div>
  );
});
ExtensionCard.displayName = 'ExtensionCard';

export const ExtensionsPage: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const {
    extensions,
    extensionsLoading,
    installUnpackedExtension,
    installArchiveExtension,
    toggleExtension,
    removeExtension,
  } = useExtensions();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [search, setSearch] = useState('');
  const [installMode, setInstallMode] = useState<InstallMode>(null);
  const [installPath, setInstallPath] = useState('');
  const [installing, setInstalling] = useState(false);

  const extensionsEnabled = settings.extensionsEnabled ?? true;

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return extensions;
    return extensions.filter(
      (ext) =>
        ext.name.toLowerCase().includes(q) ||
        ext.description.toLowerCase().includes(q) ||
        ext.id.toLowerCase().includes(q)
    );
  }, [extensions, search]);

  const handleGlobalToggle = async (next: boolean) => {
    try {
      await api.settings.update({ extensionsEnabled: next });
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleBrowse = async () => {
    if (installMode === 'unpacked') {
      if (typeof api.dialog?.pickFolder === 'function') {
        try {
          const picked = await api.dialog.pickFolder();
          if (!picked.canceled && picked.path) {
            setInstallPath(picked.path);
          }
          return;
        } catch {
          // Fall through to native extension picker
        }
      }
      setInstalling(true);
      try {
        const res = await installUnpackedExtension();
        if (res && !res.canceled && res.extension) {
          showToast(t('extensions.installedToast', { name: res.extension.name }), 'success');
          setInstallMode(null);
          setInstallPath('');
        }
      } finally {
        setInstalling(false);
      }
      return;
    }

    if (installMode === 'archive') {
      setInstalling(true);
      try {
        const res = await installArchiveExtension();
        if (res && !res.canceled && res.extension) {
          showToast(t('extensions.installedToast', { name: res.extension.name }), 'success');
          setInstallMode(null);
          setInstallPath('');
        }
      } finally {
        setInstalling(false);
      }
    }
  };

  const handleInstallSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = installPath.trim();
    if (!trimmed || !installMode || installing) return;
    setInstalling(true);
    try {
      const res =
        installMode === 'unpacked'
          ? await installUnpackedExtension(trimmed)
          : await installArchiveExtension(trimmed);
      if (res && !res.canceled && res.extension) {
        showToast(t('extensions.installedToast', { name: res.extension.name }), 'success');
        setInstallMode(null);
        setInstallPath('');
      } else if (res && !res.canceled) {
        setInstallMode(null);
        setInstallPath('');
      }
    } finally {
      setInstalling(false);
    }
  };

  const handleToggleExtension = async (id: string, enabled: boolean) => {
    await toggleExtension(id, enabled);
  };

  const handleRemoveExtension = async (id: string) => {
    const ok = await removeExtension(id);
    if (ok) {
      showToast(t('extensions.removedToast'), 'info');
    }
  };

  return (
    <div className="w-full h-full overflow-y-auto bg-chrome-bg text-chrome">
      <div className="max-w-4xl mx-auto px-6 py-7 space-y-5">
        {/* Page Header */}
        <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-10 h-10 rounded-2xl bg-accent-soft text-accent flex items-center justify-center shrink-0">
              <Puzzle className="w-5 h-5" />
            </div>
            <div className="min-w-0">
              <h1 className="text-[20px] font-bold tracking-tight text-chrome truncate">
                {t('extensions.title')}
              </h1>
              <p className="text-[12.5px] text-chrome-muted truncate">
                {t('extensions.subtitle')}
              </p>
            </div>
          </div>

          <div className="inline-flex items-center rounded-[8px] border border-chrome overflow-hidden shrink-0">
            <button
              type="button"
              onClick={() => {
                setInstallMode((prev) => (prev === 'unpacked' ? null : 'unpacked'));
                setInstallPath('');
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-medium transition-colors border-r border-chrome ${
                installMode === 'unpacked'
                  ? 'bg-accent-soft text-accent'
                  : 'bg-chrome-surface hover:bg-chrome-hover text-chrome'
              }`}
            >
              <FolderPlus className="w-3.5 h-3.5 text-accent" />
              <span>{t('extensions.installUnpacked')}</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setInstallMode((prev) => (prev === 'archive' ? null : 'archive'));
                setInstallPath('');
              }}
              className={`inline-flex items-center gap-1.5 px-3 py-1.5 text-[12px] font-semibold transition-colors ${
                installMode === 'archive'
                  ? 'bg-accent text-[var(--aether-accent-fg)]'
                  : 'bg-accent text-[var(--aether-accent-fg)] hover:opacity-90'
              }`}
            >
              <Archive className="w-3.5 h-3.5" />
              <span>{t('extensions.installArchive')}</span>
            </button>
          </div>
        </div>

        {/* Inline Install Path / Picker Panel */}
        {installMode !== null && (
          <form
            onSubmit={(e) => void handleInstallSubmit(e)}
            className="surface-specular p-4 rounded-2xl bg-chrome-surface border border-accent space-y-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-[12.5px] font-semibold text-accent">
                {installMode === 'unpacked' ? (
                  <FolderPlus className="w-4 h-4" />
                ) : (
                  <Archive className="w-4 h-4" />
                )}
                <span>
                  {installMode === 'unpacked'
                    ? t('extensions.installUnpacked')
                    : t('extensions.installArchive')}
                </span>
              </div>
              <button
                type="button"
                aria-label={t('common.cancel')}
                onClick={() => {
                  setInstallMode(null);
                  setInstallPath('');
                }}
                className="btn-ghost w-7 h-7"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex flex-col sm:flex-row items-stretch sm:items-center gap-2">
              <input
                autoFocus
                type="text"
                aria-label={t('extensions.installPath')}
                value={installPath}
                onChange={(e) => setInstallPath(e.target.value)}
                placeholder={
                  installMode === 'unpacked'
                    ? 'C:\\Extensions\\my-mv3-extension'
                    : 'C:\\Downloads\\extension.zip'
                }
                className="aether-input flex-1 font-mono text-[12px]"
              />
              <button
                type="button"
                disabled={installing}
                onClick={() => void handleBrowse()}
                className="aether-btn-secondary shrink-0"
              >
                <FolderOpen className="w-3.5 h-3.5 text-chrome-muted" />
                <span>{t('settings.browseFolder')}</span>
              </button>
              <button
                type="submit"
                disabled={installing || !installPath.trim()}
                className="aether-btn-primary shrink-0"
              >
                <span>{t('common.add')}</span>
              </button>
            </div>
          </form>
        )}

        {/* Search Filter */}
        <div className="relative flex items-center">
          <Search className="w-4 h-4 text-chrome-muted absolute left-3 pointer-events-none" />
          <input
            type="search"
            aria-label={t('common.search')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('common.search')}
            className="aether-input pl-9 pr-3"
          />
        </div>

        {/* Global Toggle */}
        <div className="p-4 rounded-[12px] bg-chrome-surface border border-chrome flex items-center justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <ShieldCheck className="w-4 h-4 text-accent mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="text-[13px] font-semibold text-chrome">
                {t('extensions.globalToggle')}
              </div>
              <p className="text-[11.5px] text-chrome-muted mt-0.5">
                {t('extensions.globalToggleDesc')}
              </p>
            </div>
          </div>
          <ToggleSwitch
            checked={extensionsEnabled}
            onChange={(next) => void handleGlobalToggle(next)}
            ariaLabel={t('extensions.globalToggle')}
          />
        </div>

        {/* Extension List / Empty State */}
        {extensionsLoading && extensions.length === 0 ? (
          <div className="py-12 flex items-center justify-center">
            <div className="w-5 h-5 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
          </div>
        ) : filtered.length === 0 ? (
          <div className="p-8 rounded-[12px] bg-chrome-surface border border-chrome text-center space-y-2">
            <div className="w-10 h-10 rounded-[12px] bg-accent-soft text-accent flex items-center justify-center mx-auto">
              <Puzzle className="w-5 h-5" />
            </div>
            <div className="text-[13.5px] font-semibold text-chrome">{t('extensions.empty')}</div>
            <p className="text-[12px] text-chrome-muted max-w-md mx-auto">
              {t('extensions.emptyDesc')}
            </p>
          </div>
        ) : (
          <div className="space-y-3">
            {filtered.map((ext) => (
              <ExtensionCard
                key={ext.id}
                ext={ext}
                onToggle={(id, enabled) => void handleToggleExtension(id, enabled)}
                onRemove={(id) => void handleRemoveExtension(id)}
              />
            ))}
          </div>
        )}

        {/* Quiet Private Mode Footer Note */}
        <p className="text-[11.5px] text-chrome-muted pt-1">
          {t('extensions.privateNotice')}
        </p>
      </div>
    </div>
  );
};
ExtensionsPage.displayName = 'ExtensionsPage';
