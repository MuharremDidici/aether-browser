import React, { useEffect, useMemo, useState } from 'react';
import {
  Archive,
  FolderOpen,
  FolderPlus,
  Info,
  Pin,
  PinOff,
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
import { logIgnoredError } from '../../utils/logIgnoredError';
import { ToggleSwitch } from '../ToggleSwitch';
import { EmptyState } from '../ui/EmptyState';
import { PageHeader } from '../ui/PageHeader';

type InstallMode = 'unpacked' | 'archive' | null;

function isSafeExtensionIconSrc(src?: string | null): src is string {
  if (typeof src !== 'string') return false;
  const trimmed = src.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return false;
  if (/^(?:aether-chrome:\/\/localhost|https:\/\/aether-chrome\.localhost)\/ext-icon\//i.test(trimmed)) {
    return true;
  }
  return isSafeChromeImageSrc(trimmed);
}

interface ExtensionCardProps {
  ext: InstalledExtension;
  pinned: boolean;
  onToggle: (id: string, enabled: boolean) => void;
  onPin: (id: string, pinned: boolean) => void;
  onRemove: (id: string) => void;
}

const ExtensionCard: React.FC<ExtensionCardProps> = React.memo(
  ({ ext, pinned, onToggle, onPin, onRemove }) => {
    const { t } = useI18n();
    const [iconFailed, setIconFailed] = useState(false);
    const [confirmingRemove, setConfirmingRemove] = useState(false);
    useEffect(() => {
      setIconFailed(false);
    }, [ext.iconUrl]);
    const hasSafeIcon = !iconFailed && isSafeExtensionIconSrc(ext.iconUrl);
    const resolvedChromiumId =
      ext.chromiumId ||
      (ext.chromiumIdsByProfile ? Object.values(ext.chromiumIdsByProfile)[0] : undefined) ||
      null;

    return (
      <div
        className={`p-4 rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] space-y-3 transition-opacity ${
          ext.enabled ? '' : 'opacity-80'
        }`}
      >
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex items-start gap-3 min-w-[220px] flex-1">
            <div className="w-10 h-10 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex items-center justify-center shrink-0 overflow-hidden">
              {hasSafeIcon ? (
                <img
                  src={ext.iconUrl}
                  alt={ext.name}
                  onError={() => setIconFailed(true)}
                  className="w-6 h-6 object-contain"
                />
              ) : (
                <Puzzle className="w-5 h-5 text-[var(--aether-tonal-indigo)]" />
              )}
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <h3 className="text-body font-semibold text-chrome truncate">{ext.name}</h3>
                <span className="aether-badge bg-tonal-tile shadow-ae-rest font-mono text-chrome-secondary">
                  {t('extensions.version', { version: ext.version })}
                </span>
                <span className="aether-badge bg-tonal-teal-soft text-tonal-on-teal-soft font-mono">
                  {t('extensions.manifestVersion', { version: ext.manifestVersion })}
                </span>
                {resolvedChromiumId && (
                  <span
                    data-testid={`ext-chromium-id-${ext.id}`}
                    title={resolvedChromiumId}
                    className="aether-badge bg-tonal-surface text-chrome-secondary font-mono text-micro"
                  >
                    ID: {resolvedChromiumId}
                  </span>
                )}
                <span
                  className={`aether-badge font-mono ${
                    ext.enabled
                      ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                      : 'bg-tonal-surface text-chrome-muted'
                  }`}
                >
                  {ext.enabled ? t('extensions.enabled') : t('extensions.disabled')}
                </span>
              </div>
              {ext.description && (
                <p className="text-caption text-chrome-secondary mt-1 line-clamp-2">
                  {ext.description}
                </p>
              )}
              <div className="text-micro text-chrome-muted mt-1.5 font-mono truncate">
                <span className="font-sans font-medium text-chrome-secondary me-1">
                  {t('extensions.installPath')}:
                </span>
                {ext.installPath}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              aria-pressed={pinned}
              aria-label={`${t('extensions.pinToToolbar')}: ${ext.name}`}
              title={pinned ? t('extensions.unpinFromToolbar') : t('extensions.pinToToolbar')}
              onClick={() => onPin(ext.id, !pinned)}
              className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg text-micro font-medium transition-colors ${
                pinned
                  ? 'bg-tonal-indigo text-tonal-on-indigo font-semibold'
                  : 'bg-tonal-tile hover:bg-tonal-surface text-chrome-secondary shadow-ae-rest'
              }`}
            >
              {pinned ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
              <span>{pinned ? t('extensions.pinnedBadge') : t('extensions.pinToToolbar')}</span>
            </button>
            <ToggleSwitch
              checked={ext.enabled}
              onChange={(next) => onToggle(ext.id, next)}
              ariaLabel={`${ext.name} ${ext.enabled ? t('extensions.enabled') : t('extensions.disabled')}`}
            />
            {confirmingRemove ? (
              <div className="inline-flex items-center gap-1">
                <button
                  type="button"
                  aria-label={t('extensions.removeConfirm', { name: ext.name })}
                  onClick={() => {
                    setConfirmingRemove(false);
                    onRemove(ext.id);
                  }}
                  className="aether-btn-danger px-2.5 py-1.5 text-micro"
                >
                  {t('extensions.removeConfirm', { name: ext.name })}
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  onClick={() => setConfirmingRemove(false)}
                  className="p-1.5 rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            ) : (
              <button
                type="button"
                aria-label={`${t('extensions.remove')} ${ext.name}`}
                title={t('extensions.remove')}
                onClick={() => setConfirmingRemove(true)}
                className="aether-btn-danger px-2.5 py-1.5 text-micro"
              >
                <Trash2 className="w-3.5 h-3.5" />
                <span>{t('extensions.remove')}</span>
              </button>
            )}
          </div>
        </div>

        {confirmingRemove && (
          <p role="alert" className="text-micro text-status-danger-fg bg-status-danger-bg border border-status-danger-border rounded-ae-lg px-3 py-2">
            {t('extensions.removeConfirmDesc')}
          </p>
        )}

        <div className="pt-2.5 border-t border-chrome flex items-center gap-1.5 flex-wrap">
          <span className="text-micro font-semibold text-chrome-muted me-1">
            {t('extensions.permissions')}:
          </span>
          {ext.permissions && ext.permissions.length > 0 ? (
            ext.permissions.map((perm) => (
              <span
                key={perm}
                className="aether-badge bg-tonal-tile shadow-ae-rest text-chrome-secondary font-mono text-micro"
              >
                {perm}
              </span>
            ))
          ) : (
            <span className="text-micro text-chrome-muted">{t('extensions.noPermissions')}</span>
          )}
        </div>
      </div>
    );
  }
);
ExtensionCard.displayName = 'ExtensionCard';

export const ExtensionsPage: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const {
    extensions,
    extensionsLoading,
    refreshExtensions,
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
  const [pinOverrides, setPinOverrides] = useState<Record<string, boolean>>({});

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

  const handlePinExtension = async (id: string, pinned: boolean) => {
    if (typeof api.extensions?.pin !== 'function') {
      showToast(t('common.actionFailed'), 'error');
      return;
    }
    setPinOverrides((prev) => ({ ...prev, [id]: pinned }));
    try {
      await api.extensions.pin(id, pinned);
      await refreshExtensions()
        .then(() => {
          setPinOverrides((prev) => {
            if (!(id in prev)) return prev;
            const next = { ...prev };
            delete next[id];
            return next;
          });
        })
        .catch((err) => logIgnoredError('ExtensionsPage.refreshExtensions', err));
    } catch {
      setPinOverrides((prev) => {
        if (!(id in prev)) return prev;
        const next = { ...prev };
        delete next[id];
        return next;
      });
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleRemoveExtension = async (id: string) => {
    const ok = await removeExtension(id);
    if (ok) {
      setPinOverrides((prev) => {
        if (!(id in prev)) return prev;
        const next = { ...prev };
        delete next[id];
        return next;
      });
      showToast(t('extensions.removedToast'), 'info');
    }
  };

  return (
    <div className="w-full h-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome">
      <a
        href="#extensions-main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:start-2 focus:z-toast focus:px-3 focus:py-1.5 focus:rounded-ae-lg focus:bg-[var(--aether-tonal-indigo)] focus:text-[var(--aether-tonal-on-indigo)] focus:text-caption focus:font-semibold focus:shadow-ae-raised"
      >
        {t('common.skipToContent')}
      </a>
      <div className="max-w-[1180px] mx-auto px-5 py-5 sm:px-7 sm:py-6 space-y-5">
        <PageHeader
          icon={<Puzzle className="w-4 h-4" />}
          title={t('extensions.title')}
          subtitle={t('extensions.subtitle')}
          actions={
            <>
              <button
                type="button"
                onClick={() => {
                  setInstallMode((prev) => (prev === 'unpacked' ? null : 'unpacked'));
                  setInstallPath('');
                }}
                className={`inline-flex items-center gap-1.5 px-3.5 py-2 rounded-ae-lg text-caption font-medium transition-colors ${
                  installMode === 'unpacked'
                    ? 'bg-tonal-teal-soft text-tonal-on-teal-soft font-semibold'
                    : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome'
                }`}
              >
                <FolderPlus className="w-3.5 h-3.5" />
                <span>{t('extensions.installUnpacked')}</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setInstallMode((prev) => (prev === 'archive' ? null : 'archive'));
                  setInstallPath('');
                }}
                className="aether-btn-primary px-3.5 py-2"
              >
                <Archive className="w-3.5 h-3.5" />
                <span>{t('extensions.installArchive')}</span>
              </button>
            </>
          }
        />

        {/* Inline Install Path / Picker Panel */}
        {installMode !== null && (
          <form
            onSubmit={(e) => void handleInstallSubmit(e)}
            className="p-4 rounded-ae-2xl bg-tonal-surface-low space-y-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-caption font-medium text-tonal-teal">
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
                className="aether-input flex-1 font-mono text-caption"
              />
              <button
                type="button"
                disabled={installing}
                onClick={() => void handleBrowse()}
                className="aether-btn-secondary px-3.5 py-2 shrink-0"
              >
                <FolderOpen className="w-3.5 h-3.5 text-chrome-muted" />
                <span>{t('settings.browseFolder')}</span>
              </button>
              <button
                type="submit"
                disabled={installing || !installPath.trim()}
                className="aether-btn-primary px-4 py-2 shrink-0"
              >
                <span>{t('common.add')}</span>
              </button>
            </div>
          </form>
        )}

        {/* Search Filter */}
        <div className="flex items-center gap-2 h-10 px-3.5 rounded-ae-lg bg-tonal-surface-low border border-transparent focus-within:bg-tonal-tile focus-within:border-accent focus-within:shadow-ae-rest">
          <Search className="w-4 h-4 text-chrome-muted shrink-0" />
          <input
            type="search"
            aria-label={t('common.search')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('common.search')}
            className="flex-1 min-w-0 bg-transparent text-body text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
          />
        </div>

        {/* Global Toggle */}
        <div className="p-4 rounded-ae-2xl bg-tonal-surface-low flex items-center justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <ShieldCheck className="w-4 h-4 text-tonal-teal mt-0.5 shrink-0" />
            <div className="min-w-0">
              <div className="text-body font-semibold text-chrome">
                {t('extensions.globalToggle')}
              </div>
              <p className="text-micro text-chrome-muted mt-0.5">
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
        <div id="extensions-main-content" tabIndex={-1} className="focus:outline-none">
        {extensionsLoading && extensions.length === 0 ? (
          <div className="py-12 flex items-center justify-center">
            <div className="w-5 h-5 rounded-full border-2 border-[var(--aether-tonal-indigo)] border-t-transparent animate-spin motion-reduce:animate-none" />
          </div>
        ) : filtered.length === 0 ? (
          <div className="rounded-ae-2xl bg-tonal-surface-low">
            <EmptyState
              icon={<Puzzle className="w-5 h-5" />}
              title={t('extensions.empty')}
              description={t('extensions.emptyDesc')}
            />
          </div>
        ) : (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
            {filtered.map((ext) => (
              <ExtensionCard
                key={ext.id}
                ext={ext}
                pinned={pinOverrides[ext.id] ?? Boolean(ext.pinnedToToolbar)}
                onToggle={(id, enabled) => void handleToggleExtension(id, enabled)}
                onPin={(id, pinned) => void handlePinExtension(id, pinned)}
                onRemove={(id) => void handleRemoveExtension(id)}
              />
            ))}
          </div>
        )}
        </div>

        {/* Honest WebView2 Capability & Chrome Web Store Notice */}
        <div
          data-testid="extensions-webview2-notice"
          className="p-4 rounded-ae-xl bg-tonal-surface-low flex items-start gap-2.5 text-micro text-chrome-secondary"
        >
          <Info className="w-4 h-4 text-tonal-teal mt-0.5 shrink-0" />
          <div className="space-y-0.5">
            <div className="font-semibold text-chrome">{t('extensions.mv3RuntimeNoticeTitle')}</div>
            <p className="text-chrome-muted leading-relaxed">
              {t('extensions.mv3RuntimeNoticeBody')}
            </p>
          </div>
        </div>

        {/* Quiet Private Mode Footer Note */}
        <p className="text-micro text-chrome-muted pt-1">
          {t('extensions.privateNotice')}
        </p>
      </div>
    </div>
  );
};
ExtensionsPage.displayName = 'ExtensionsPage';
