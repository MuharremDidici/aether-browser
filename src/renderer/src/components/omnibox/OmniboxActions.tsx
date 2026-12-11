import React, { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  BookMarked,
  BookOpen,
  Check,
  FolderPlus,
  KeyRound,
  Languages,
  Link2,
  Minus,
  Plus,
  QrCode,
  Shield,
  ShieldOff,
  SlidersHorizontal,
  Sparkles,
  Star,
  Trash2,
  X,
} from 'lucide-react';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import type { Bookmark, Tab, Workspace } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useShieldStats,
  useToast,
} from '../../store/useBrowserStore';
import { aetherExtras } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import {
  computeAccessibleAccentText,
  getEffectiveSurfaceHex,
  getGroupColorHex,
  normalizeHexColor,
  resolveScheduledTheme,
  resolveThemePolarity,
} from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';

function portalToFloatingLayer(node: React.ReactNode): React.ReactNode {
  if (typeof document === 'undefined') return node;
  const host = document.getElementById('aether-floating-layer');
  return host ? createPortal(node, host) : node;
}

const ShieldOmniboxButton: React.FC<{ blockedOnPage: number }> = ({ blockedOnPage }) => {
  const { settings } = useSettings();
  const { shieldStats } = useShieldStats();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  return (
    <button
      type="button"
      aria-label={t('shield.title')}
      title={`${t('shield.title')}: ${shieldStats.totalBlocked}`}
      onClick={() => setActivePopover(activePopover === 'shield' ? 'none' : 'shield')}
      className={`relative flex items-center justify-center h-6 rounded-full transition-colors shrink-0 ${
        blockedOnPage > 0 ? 'px-2 gap-1' : 'w-6'
      } ${
        activePopover === 'shield'
          ? 'bg-accent-soft text-accent'
          : blockedOnPage > 0 && settings.shield.enabled
            ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] hover:opacity-90'
            : 'hover:bg-chrome-hover text-chrome-secondary hover:text-chrome'
      }`}
    >
      {settings.shield.enabled ? (
        <Shield className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" />
      ) : (
        <ShieldOff className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
      )}
      {blockedOnPage > 0 && (
        <span className="text-[10px] font-semibold tabular-nums text-[var(--aether-success-fg)]">
          {blockedOnPage}
        </span>
      )}
    </button>
  );
};

interface OmniboxActionsProps {
  activeTab: Tab | null;
  activeWorkspace?: Workspace | null;
  hideWorkspaceBadge?: boolean;
  isWebPage: boolean;
  isBookmarked: boolean;
  isTranslated: boolean;
  hasActiveBoost: boolean;
  bookmarkPopoverOpen: boolean;
  onOpenBookmarkPopover: () => void;
  onToggleReaderMode: () => void;
}

export const OmniboxActions: React.FC<OmniboxActionsProps> = ({
  activeTab,
  activeWorkspace,
  hideWorkspaceBadge = false,
  isWebPage,
  isBookmarked,
  isTranslated,
  hasActiveBoost,
  bookmarkPopoverOpen,
  onOpenBookmarkPopover,
  onToggleReaderMode,
}) => {
  const { api, settings } = useSettings();
  const {
    activePopover,
    setActivePopover,
    setQrModalOpen,
    readerContent,
    passwordPrompt,
    autofillState,
    registerDismissHandler,
  } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [pageActionsOpen, setPageActionsOpen] = useState(false);
  const pageActionsBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    setPageActionsOpen(false);
  }, [activeTab?.id, activeTab?.url]);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => setPageActionsOpen(false));
  }, [registerDismissHandler]);

  const activeWorkspaceHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#6366f1';

  const activeWorkspaceTextColor = useMemo(() => {
    const effectiveTheme =
      activeWorkspace?.themeOverride ||
      (settings.themeScheduleEnabled ? resolveScheduledTheme(settings) : settings.theme);
    const darkPolarity = resolveThemePolarity(effectiveTheme) === 'dark';
    const surfaceHex = getEffectiveSurfaceHex(effectiveTheme, Boolean(settings.highContrast));
    return computeAccessibleAccentText(
      activeWorkspaceHex,
      darkPolarity,
      surfaceHex,
      settings.highContrast ? 7.0 : 4.5
    );
  }, [activeWorkspaceHex, activeWorkspace?.themeOverride, settings]);

  const blockedOnPage = activeTab?.blockedCount ?? 0;
  const showPasswordKey =
    isWebPage &&
    (Boolean(passwordPrompt) ||
      (autofillState?.entries.length ?? 0) > 0 ||
      Boolean(autofillState?.hasForm));

  const showReaderInline = isWebPage && readerContent !== null;
  const showTranslateInline =
    isWebPage && (isTranslated || activePopover === 'translate');
  const showBoostInline = isWebPage && (hasActiveBoost || activePopover === 'boost');

  return (
    <div className="flex items-center gap-0.5 shrink-0">
      {!hideWorkspaceBadge && activeWorkspace && activeWorkspace.id !== 'ws-default' && (
        <button
          type="button"
          title={t('containers.title')}
          data-popover-trigger="workspace"
          onClick={() => setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')}
          className="hidden sm:inline-flex items-center gap-1 h-5 px-2 mr-0.5 rounded-full text-[10px] font-semibold border shrink-0"
          style={{
            borderColor: `${activeWorkspaceHex}66`,
            backgroundColor: `${activeWorkspaceHex}1c`,
            color: activeWorkspaceTextColor,
          }}
        >
          <span
            className="w-1.5 h-1.5 rounded-full shrink-0"
            style={{ backgroundColor: activeWorkspaceHex }}
          />
          <span className="max-w-[72px] truncate">{activeWorkspace.name}</span>
        </button>
      )}

      {activeTab && Math.abs(activeTab.zoomFactor - 1) > 0.01 && (
        <div className="inline-flex items-center h-6 rounded-full bg-chrome-elevated border border-chrome text-[10px] font-mono tabular-nums shrink-0 overflow-hidden">
          <button
            type="button"
            aria-label={`${t('menu.zoom')} -`}
            title={`${t('menu.zoom')} -`}
            onClick={async () => {
              const next = Math.max(
                MIN_ZOOM_FACTOR,
                Number((activeTab.zoomFactor - 0.1).toFixed(2))
              );
              await api.tabs.setZoom(activeTab.id, next);
            }}
            className="w-5 h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
          >
            <Minus className="w-2.5 h-2.5" />
          </button>
          <button
            type="button"
            onClick={async () => {
              await api.tabs.setZoom(activeTab.id, 1);
              showToast(`${t('menu.zoom')} 100%`, 'info');
            }}
            title={`${t('menu.zoom')} 100%`}
            className="px-1.5 h-6 text-chrome-muted hover:text-chrome hover:bg-chrome-hover border-x border-chrome"
          >
            {Math.round(activeTab.zoomFactor * 100)}%
          </button>
          <button
            type="button"
            aria-label={`${t('menu.zoom')} +`}
            title={`${t('menu.zoom')} +`}
            onClick={async () => {
              const next = Math.min(
                MAX_ZOOM_FACTOR,
                Number((activeTab.zoomFactor + 0.1).toFixed(2))
              );
              await api.tabs.setZoom(activeTab.id, next);
            }}
            className="w-5 h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
          >
            <Plus className="w-2.5 h-2.5" />
          </button>
        </div>
      )}

      {showBoostInline && (
        <button
          type="button"
          aria-label={t('boost.title')}
          title={t('boost.title')}
          onClick={() => setActivePopover(activePopover === 'boost' ? 'none' : 'boost')}
          className="flex items-center justify-center w-6 h-6 rounded-full bg-accent-soft text-accent transition-colors shrink-0"
        >
          <Sparkles className="w-3.5 h-3.5" />
        </button>
      )}

      {showTranslateInline && (
        <button
          type="button"
          aria-label={t('toolbar.translate')}
          title={t('toolbar.translate')}
          onClick={() => setActivePopover(activePopover === 'translate' ? 'none' : 'translate')}
          className="flex items-center justify-center w-6 h-6 rounded-full bg-accent-soft text-accent transition-colors shrink-0"
        >
          <Languages className="w-3.5 h-3.5" />
        </button>
      )}

      {showReaderInline && (
        <button
          type="button"
          aria-label={t('toolbar.readerMode')}
          title={t('toolbar.readerMode')}
          onClick={onToggleReaderMode}
          className="flex items-center justify-center w-6 h-6 rounded-full bg-accent-soft text-accent transition-colors shrink-0"
        >
          <BookOpen className="w-3.5 h-3.5" />
        </button>
      )}

      {showPasswordKey && (
        <button
          type="button"
          aria-label={t('vault.keyButtonTitle')}
          title={t('vault.keyButtonTitle')}
          onClick={() => setActivePopover(activePopover === 'password' ? 'none' : 'password')}
          className={`relative flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            activePopover === 'password'
              ? 'bg-accent-soft text-accent'
              : passwordPrompt
                ? 'text-[var(--aether-warning-fg)] hover:bg-chrome-hover'
                : (autofillState?.entries.length ?? 0) > 0
                  ? 'text-[var(--aether-success-fg)] hover:bg-chrome-hover'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
          }`}
        >
          <KeyRound className="w-3.5 h-3.5" />
          {passwordPrompt && (
            <span className="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full bg-[var(--aether-warning-fg)]" />
          )}
        </button>
      )}

      {isWebPage && (
        <button
          ref={pageActionsBtnRef}
          type="button"
          aria-label={`${t('toolbar.moreTools')}: ${t('boost.title')}`}
          aria-expanded={pageActionsOpen}
          title={`${t('reader.title')} · ${t('toolbar.translate')} · ${t('boost.title')} · ${t('qr.title')}`}
          onClick={() => setPageActionsOpen((o) => !o)}
          className={`flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            pageActionsOpen
              ? 'bg-accent-soft text-accent'
              : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
          }`}
        >
          <SlidersHorizontal className="w-3.5 h-3.5" />
        </button>
      )}

      {isWebPage && (
        <button
          type="button"
          aria-label={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
          aria-expanded={bookmarkPopoverOpen}
          title={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
          onClick={onOpenBookmarkPopover}
          className={`flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            isBookmarked
              ? 'text-[var(--aether-warning-fg)] hover:bg-chrome-hover'
              : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
          }`}
        >
          <Star className={`w-3.5 h-3.5 ${isBookmarked ? 'fill-current' : ''}`} />
        </button>
      )}

      {isWebPage && (
        <span aria-hidden="true" className="w-px h-3.5 bg-[var(--aether-border-strong)] mx-0.5 opacity-60 shrink-0" />
      )}
      <ShieldOmniboxButton blockedOnPage={blockedOnPage} />

      {isWebPage && (
        <AnchoredPopover
          isOpen={pageActionsOpen}
          onClose={() => setPageActionsOpen(false)}
          anchorRef={pageActionsBtnRef}
          align="end"
          widthClassName="w-56 max-w-[calc(100vw-16px)]"
          ariaLabel={t('boost.title')}
        >
          <div className="py-1.5 text-[12px] text-chrome">
            <PageActionItem
              icon={<BookOpen className="w-3.5 h-3.5" />}
              label={t('toolbar.readerMode')}
              active={readerContent !== null}
              onClick={() => {
                setPageActionsOpen(false);
                onToggleReaderMode();
              }}
            />
            <PageActionItem
              icon={<Languages className="w-3.5 h-3.5" />}
              label={t('toolbar.translate')}
              active={isTranslated}
              onClick={() => {
                setPageActionsOpen(false);
                setActivePopover('translate');
              }}
            />
            <PageActionItem
              icon={<Sparkles className="w-3.5 h-3.5" />}
              label={t('boost.title')}
              active={hasActiveBoost}
              onClick={() => {
                setPageActionsOpen(false);
                setActivePopover('boost');
              }}
            />
            <PageActionItem
              icon={<QrCode className="w-3.5 h-3.5" />}
              label={t('qr.title')}
              onClick={() => {
                setPageActionsOpen(false);
                setQrModalOpen(true);
              }}
            />
            <div className="my-1 border-t border-chrome" />
            <PageActionItem
              icon={<BookMarked className="w-3.5 h-3.5" />}
              label={t('toolbar.saveReadingList')}
              onClick={async () => {
                setPageActionsOpen(false);
                if (!activeTab) return;
                try {
                  await aetherExtras.readingList.add({
                    url: activeTab.url,
                    title: activeTab.title || activeTab.url,
                    favicon: activeTab.favicon,
                  });
                  window.dispatchEvent(new CustomEvent('aether:reading-list-updated'));
                  showToast(t('readingList.savedToast'), 'success');
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <PageActionItem
              icon={<Link2 className="w-3.5 h-3.5" />}
              label={t('qr.copyClean')}
              onClick={async () => {
                setPageActionsOpen(false);
                if (!activeTab) return;
                try {
                  await api.tabs.copyCleanUrl(activeTab.id, activeTab.url);
                  showToast(t('qr.copiedClean'), 'success');
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
          </div>
        </AnchoredPopover>
      )}
    </div>
  );
};

const PageActionItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  active?: boolean;
  onClick: () => void;
}> = ({ icon, label, active, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-3 py-1.5 text-left transition-colors ${
      active ? 'bg-accent-soft text-accent font-medium' : 'hover:bg-chrome-hover text-chrome'
    }`}
  >
    <span className="shrink-0">{icon}</span>
    <span className="truncate flex-1">{label}</span>
    {active && <Check className="w-3 h-3 shrink-0" />}
  </button>
);

interface BookmarkEditPopoverProps {
  open: boolean;
  bookmark: Bookmark | null;
  title: string;
  folder: string;
  folders: string[];
  onChangeTitle: (value: string) => void;
  onChangeFolder: (value: string) => void;
  onSave: (folderOverride?: string) => void;
  onRemove: () => void;
  onClose: () => void;
}

export const BookmarkEditPopover: React.FC<BookmarkEditPopoverProps> = ({
  open,
  bookmark,
  title,
  folder,
  folders,
  onChangeTitle,
  onChangeFolder,
  onSave,
  onRemove,
  onClose,
}) => {
  const { t } = useI18n();
  const dialogRef = useRef<HTMLFormElement>(null);
  const titleInputRef = useRef<HTMLInputElement>(null);
  const newFolderInputRef = useRef<HTMLInputElement>(null);
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [localFolders, setLocalFolders] = useState<string[]>([]);

  useFocusTrap(open, dialogRef, {
    initialFocusRef: titleInputRef,
    onEscape: onClose,
  });

  const mergedFolders = useMemo(() => {
    const set = new Set<string>([...folders, ...localFolders]);
    if (folder) set.add(folder);
    return Array.from(set);
  }, [folders, localFolders, folder]);

  if (!open || !bookmark) return null;

  const commitInlineFolder = () => {
    const trimmed = newFolderName.trim();
    if (!trimmed) {
      setCreatingFolder(false);
      return null;
    }
    setLocalFolders((prev) => (prev.includes(trimmed) ? prev : [...prev, trimmed]));
    onChangeFolder(trimmed);
    setNewFolderName('');
    setCreatingFolder(false);
    return trimmed;
  };

  return portalToFloatingLayer(
    <div
      className="fixed inset-0 z-50"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <form
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('bookmarks.editBookmark')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        onSubmit={(e) => {
          e.preventDefault();
          const committed = creatingFolder ? commitInlineFolder() : null;
          onSave(committed ?? undefined);
        }}
        onClick={(e) => e.stopPropagation()}
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 sm:right-28 w-80 max-w-[calc(100vw-16px)] rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3"
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Star className="w-4 h-4 text-[var(--aether-warning-fg)] fill-current shrink-0" />
            <span className="text-[13px] font-semibold">{t('bookmarks.editBookmark')}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onClose}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="space-y-2 text-[12px]">
          <label className="block space-y-1">
            <span className="text-[11px] text-chrome-muted">{t('bookmarks.titlePlaceholder')}</span>
            <input
              ref={titleInputRef}
              value={title}
              onChange={(e) => onChangeTitle(e.target.value)}
              className="w-full px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] text-chrome outline-none focus:border-accent"
            />
          </label>

          <div className="space-y-1">
            <div className="flex items-center justify-between gap-2">
              <label htmlFor="aether-bm-folder-select" className="text-[11px] text-chrome-muted">
                {t('bookmarks.folder')}
              </label>
              <button
                type="button"
                onClick={() => {
                  const next = !creatingFolder;
                  setCreatingFolder(next);
                  setNewFolderName('');
                  if (next) {
                    window.requestAnimationFrame(() => newFolderInputRef.current?.focus());
                  }
                }}
                className="inline-flex items-center gap-1 text-[11px] text-accent hover:underline"
              >
                <FolderPlus className="w-3 h-3" />
                {t('bookmarks.folderPlaceholder')}
              </button>
            </div>

            <select
              id="aether-bm-folder-select"
              value={folder}
              onChange={(e) => onChangeFolder(e.target.value)}
              className="w-full px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome text-[12px] text-chrome outline-none focus:border-accent"
            >
              {mergedFolders.map((f) => (
                <option key={f} value={f}>
                  {f}
                </option>
              ))}
            </select>

            {creatingFolder && (
              <div className="flex items-center gap-1.5 pt-1">
                <input
                  ref={newFolderInputRef}
                  type="text"
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      commitInlineFolder();
                    } else if (e.key === 'Escape') {
                      e.preventDefault();
                      e.stopPropagation();
                      setCreatingFolder(false);
                      setNewFolderName('');
                    }
                  }}
                  placeholder={t('bookmarks.folderPlaceholder')}
                  className="flex-1 min-w-0 px-2.5 py-1 rounded-xl bg-chrome-bg border border-accent text-[12px] text-chrome outline-none"
                />
                <button
                  type="button"
                  aria-label={t('common.save')}
                  onClick={commitInlineFolder}
                  disabled={!newFolderName.trim()}
                  className="p-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] disabled:opacity-40"
                >
                  <Check className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  onClick={() => {
                    setCreatingFolder(false);
                    setNewFolderName('');
                  }}
                  className="p-1.5 rounded-xl border border-chrome text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between gap-2 pt-1">
          <button
            type="button"
            onClick={onRemove}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-medium"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('bookmarks.deleteBookmark')}
          </button>
          <button
            type="submit"
            className="px-3.5 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
          >
            {t('common.save')}
          </button>
        </div>
      </form>
    </div>
  );
};
