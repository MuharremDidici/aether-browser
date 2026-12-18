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
import { ToggleSwitch } from '../ToggleSwitch';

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
        className={`p-5 rounded-[18px] bg-[var(--aether-tonal-surface-low)] space-y-3 transition-opacity ${
          ext.enabled ? '' : 'opacity-80'
        }`}
      >
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-3 min-w-0 flex-1">
            <div className="w-10 h-10 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] flex items-center justify-center shrink-0 overflow-hidden">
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
                <h3 className="text-[13.5px] font-semibold text-chrome truncate">{ext.name}</h3>
                <span className="aether-badge bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] font-mono text-chrome-secondary">
                  {t('extensions.version', { version: ext.version })}
                </span>
                <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono">
                  {t('extensions.manifestVersion', { version: ext.manifestVersion })}
                </span>
                {resolvedChromiumId && (
                  <span
                    data-testid={`ext-chromium-id-${ext.id}`}
                    title={resolvedChromiumId}
                    className="aether-badge bg-[var(--aether-tonal-surface)] text-chrome-secondary font-mono text-[10.5px]"
                  >
                    ID: {resolvedChromiumId}
                  </span>
                )}
                <span
                  className={`aether-badge font-mono ${
                    ext.enabled
                      ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                      : 'bg-[var(--aether-tonal-surface)] text-chrome-muted'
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
            <button
              type="button"
              aria-pressed={pinned}
              aria-label={`Pin to Toolbar: ${ext.name}`}
              title={pinned ? 'Unpin from Toolbar' : 'Pin to Toolbar'}
              onClick={() => onPin(ext.id, !pinned)}
              className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-[12px] text-[11.5px] font-medium transition-colors ${
                pinned
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                  : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary shadow-[var(--aether-shadow-rest)]'
              }`}
            >
              {pinned ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
              <span>{pinned ? 'Pinned' : 'Pin to Toolbar'}</span>
            </button>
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
              className="aether-btn-danger px-2.5 py-1.5 rounded-[12px] text-[11.5px]"
            >
              <Trash2 className="w-3.5 h-3.5" />
              <span>{t('extensions.remove')}</span>
            </button>
          </div>
        </div>

        <div className="pt-2.5 border-t border-[var(--aether-border)] flex items-center gap-1.5 flex-wrap">
          <span className="text-[11px] font-semibold text-chrome-muted mr-1">
            {t('extensions.permissions')}:
          </span>
          {ext.permissions && ext.permissions.length > 0 ? (
            ext.permissions.map((perm) => (
              <span
                key={perm}
                className="aether-badge bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome-secondary font-mono text-[10.5px]"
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
    setPinOverrides((prev) => ({ ...prev, [id]: pinned }));
    try {
      if (typeof api.extensions?.pin === 'function') {
        await api.extensions.pin(id, pinned);
        await refreshExtensions().catch(() => {});
      }
    } catch {
      setPinOverrides((prev) => {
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
      showToast(t('extensions.removedToast'), 'info');
    }
  };

  return (
    <div className="w-full h-full overflow-y-auto bg-[var(--aether-tonal-surface-lowest)] text-chrome">
      <div className="max-w-4xl mx-auto px-6 py-7 space-y-5">
        {/* Page Header */}
        <div className="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
          <div className="flex items-center gap-3 min-w-0">
            <div className="w-10 h-10 rounded-[14px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
              <Puzzle className="w-5 h-5" />
            </div>
            <div className="min-w-0">
              <h1 className="font-display text-[22px] font-bold tracking-[-0.025em] text-chrome truncate">
                {t('extensions.title')}
              </h1>
              <p className="text-[12.5px] text-chrome-muted truncate">
                {t('extensions.subtitle')}
              </p>
            </div>
          </div>

          <div className="inline-flex items-center gap-2 shrink-0">
            <button
              type="button"
              onClick={() => {
                setInstallMode((prev) => (prev === 'unpacked' ? null : 'unpacked'));
                setInstallPath('');
              }}
              className={`inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] text-[12px] font-medium transition-colors ${
                installMode === 'unpacked'
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                  : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome'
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
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12px] font-semibold transition-opacity"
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
            className="p-5 rounded-[18px] bg-[var(--aether-tonal-surface-low)] space-y-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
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
                className="flex-1 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] font-mono text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
              />
              <button
                type="button"
                disabled={installing}
                onClick={() => void handleBrowse()}
                className="inline-flex items-center justify-center gap-1.5 px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome shrink-0 disabled:opacity-50"
              >
                <FolderOpen className="w-3.5 h-3.5 text-chrome-muted" />
                <span>{t('settings.browseFolder')}</span>
              </button>
              <button
                type="submit"
                disabled={installing || !installPath.trim()}
                className="inline-flex items-center justify-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 shrink-0 disabled:opacity-45"
              >
                <span>{t('common.add')}</span>
              </button>
            </div>
          </form>
        )}

        {/* Search Filter */}
        <div className="flex items-center gap-2 h-10 px-3.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] border border-transparent focus-within:bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] focus-within:border-accent focus-within:shadow-[var(--aether-shadow-rest)]">
          <Search className="w-4 h-4 text-chrome-muted shrink-0" />
          <input
            type="search"
            aria-label={t('common.search')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t('common.search')}
            className="flex-1 min-w-0 bg-transparent text-[13px] text-chrome outline-none placeholder:text-chrome-muted"
          />
        </div>

        {/* Global Toggle */}
        <div className="p-5 rounded-[18px] bg-[var(--aether-tonal-surface-low)] flex items-center justify-between gap-4">
          <div className="flex items-start gap-2.5 min-w-0">
            <ShieldCheck className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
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
            <div className="w-5 h-5 rounded-full border-2 border-[var(--aether-tonal-indigo)] border-t-transparent animate-spin" />
          </div>
        ) : filtered.length === 0 ? (
          <div className="p-8 rounded-[18px] bg-[var(--aether-tonal-surface-low)] text-center space-y-2.5">
            <div className="w-11 h-11 rounded-[14px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center mx-auto">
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
                pinned={pinOverrides[ext.id] ?? Boolean(ext.pinnedToToolbar)}
                onToggle={(id, enabled) => void handleToggleExtension(id, enabled)}
                onPin={(id, pinned) => void handlePinExtension(id, pinned)}
                onRemove={(id) => void handleRemoveExtension(id)}
              />
            ))}
          </div>
        )}

        {/* Honest WebView2 Capability & Chrome Web Store Notice */}
        <div
          data-testid="extensions-webview2-notice"
          className="p-4 rounded-[16px] bg-[var(--aether-tonal-surface-low)] flex items-start gap-2.5 text-[11.5px] text-chrome-secondary"
        >
          <Info className="w-4 h-4 text-[var(--aether-tonal-teal)] mt-0.5 shrink-0" />
          <div className="space-y-0.5">
            <div className="font-semibold text-chrome">WebView2 MV3 Runtime Notice</div>
            <p className="text-chrome-muted leading-relaxed">
              Aether loads unpacked MV3 folders and packaged .zip / .crx archives through Windows
              WebView2. Direct 1-click Chrome Web Store installs, automatic CWS updates, and
              unsupported Chromium-only APIs (action popups, chrome.sidePanel, and certain
              background hooks) are not available in WebView2.
            </p>
          </div>
        </div>

        {/* Quiet Private Mode Footer Note */}
        <p className="text-[11.5px] text-chrome-muted pt-1">
          {t('extensions.privateNotice')}
        </p>
      </div>
    </div>
  );
};
ExtensionsPage.displayName = 'ExtensionsPage';
