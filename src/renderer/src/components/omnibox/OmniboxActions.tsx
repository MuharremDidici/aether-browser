import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  BookOpen,
  Check,
  FolderPlus,
  KeyRound,
  Languages,
  Loader2,
  Minus,
  Plus,
  Settings2,
  Star,
  Trash2,
  Wand2,
  X,
} from 'lucide-react';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { DESIGN_TOKENS } from '@shared/generatedTokens';
import type { Bookmark, Tab, TranslateStatePayload, Workspace } from '@shared/types';
import {
  useApi,
  useAutofillOverlay,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { getLocalizedWorkspaceName } from '../TabItem';
import {
  SHARED_DIAL_COLORS,
  computeAccessibleAccentText,
  getEffectiveSurfaceHex,
  getGroupColorHex,
  normalizeHexColor,
  resolveScheduledTheme,
  resolveThemePolarity,
} from '../../utils/theme';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  deriveTranslateStatus,
  formatTranslateError,
  getTranslateLanguageDisplayName,
} from '../../utils/translate';
import { OmniboxPageActionsPopover, ShieldOmniboxButton } from './OmniboxPageActions';

const preventBlurMouseDown = (e: React.MouseEvent<HTMLElement>) => {
  if (e.button === 0) e.preventDefault();
};

interface OmniboxActionsProps {
  activeTab: Tab | null;
  activeWorkspace?: Workspace | null;
  hideWorkspaceBadge?: boolean;
  compact?: boolean;
  isWebPage: boolean;
  isBookmarked: boolean;
  isTranslated: boolean;
  translateState?: TranslateStatePayload | null;
  hasActiveBoost: boolean;
  bookmarkPopoverOpen: boolean;
  bookmarkBtnRef?: React.RefObject<HTMLButtonElement | null>;
  pageActionsBtnRef?: React.RefObject<HTMLButtonElement | null>;
  pageActionsOpen?: boolean;
  onPageActionsOpenChange?: (open: boolean) => void;
  onBeforeActionOpen?: () => void;
  onOpenBookmarkPopover: () => void;
  onToggleReaderMode: () => void;
}

export const OmniboxActions: React.FC<OmniboxActionsProps> = ({
  activeTab,
  activeWorkspace,
  hideWorkspaceBadge = false,
  compact = false,
  isWebPage,
  isBookmarked,
  isTranslated,
  translateState,
  hasActiveBoost,
  bookmarkPopoverOpen,
  bookmarkBtnRef,
  pageActionsBtnRef: pageActionsBtnRefProp,
  pageActionsOpen: pageActionsOpenProp,
  onPageActionsOpenChange,
  onBeforeActionOpen,
  onOpenBookmarkPopover,
  onToggleReaderMode,
}) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activePopover, setActivePopover } = usePopoverState();
  const { setQrModalOpen, registerDismissHandler } = useOverlayActions();
  const { readerContent } = useModalOverlayState();
  const { passwordPrompt, autofillState } = useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const [localPageActionsOpen, setLocalPageActionsOpen] = useState(false);
  const pageActionsOpen = pageActionsOpenProp ?? localPageActionsOpen;
  const setPageActionsOpen = React.useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      if (onPageActionsOpenChange) {
        const resolved = typeof next === 'function' ? next(pageActionsOpen) : next;
        onPageActionsOpenChange(resolved);
      } else {
        setLocalPageActionsOpen(next);
      }
    },
    [onPageActionsOpenChange, pageActionsOpen]
  );
  const fallbackPageActionsBtnRef = useRef<HTMLButtonElement>(null);
  const pageActionsBtnRef = pageActionsBtnRefProp ?? fallbackPageActionsBtnRef;

  useEffect(() => {
    setLocalPageActionsOpen(false);
  }, [activeTab?.id, activeTab?.url]);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      if (onPageActionsOpenChange) {
        onPageActionsOpenChange(false);
      } else {
        setLocalPageActionsOpen(false);
      }
    });
  }, [registerDismissHandler, onPageActionsOpenChange]);

  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const effectiveTheme =
    activeWorkspace?.themeOverride ||
    (settings.themeScheduleEnabled ? resolveScheduledTheme(settings) : settings.theme);
  const darkPolarity = isPrivateMode ? true : resolveThemePolarity(effectiveTheme) === 'dark';

  const activeWorkspaceHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ??
      getGroupColorHex(activeWorkspace.color, darkPolarity)
    : SHARED_DIAL_COLORS[0];

  const activeWorkspaceTextColor = useMemo(() => {
    const surfaceHex = isPrivateMode
      ? settings.highContrast
        ? DESIGN_TOKENS.themes['private-high-contrast'].surface
        : DESIGN_TOKENS.themes.private.surface
      : getEffectiveSurfaceHex(effectiveTheme, Boolean(settings.highContrast));
    return computeAccessibleAccentText(
      activeWorkspaceHex,
      darkPolarity,
      surfaceHex,
      settings.highContrast ? 7.0 : 4.5
    );
  }, [activeWorkspaceHex, darkPolarity, effectiveTheme, isPrivateMode, settings.highContrast]);

  const blockedOnPage = activeTab?.blockedCount ?? 0;
  const showPasswordKey =
    isWebPage &&
    (Boolean(passwordPrompt) ||
      (autofillState?.entries.length ?? 0) > 0 ||
      Boolean(autofillState?.hasForm));

  const showReaderInline = isWebPage && readerContent !== null;
  const translateStatus = deriveTranslateStatus(translateState);
  const effectiveTranslated =
    isTranslated || translateStatus === 'translated' || translateStatus === 'partial';
  const showTranslateInline =
    isWebPage &&
    (effectiveTranslated ||
      translateStatus === 'translating' ||
      translateStatus === 'error' ||
      activePopover === 'translate');
  const translateLangCode = translateState?.targetLang?.trim() ?? '';
  const translateLangBadge =
    !compact &&
    (translateStatus === 'translated' || translateStatus === 'partial') &&
    translateLangCode
      ? translateLangCode.split('-')[0]!.toUpperCase()
      : '';
  const translateTooltip =
    translateStatus === 'translating'
      ? translateState?.totalCount
        ? t('translate.progress', {
            count: translateState.count ?? 0,
            total: translateState.totalCount,
          })
        : t('translate.translatingShort')
      : translateStatus === 'error'
        ? formatTranslateError(translateState?.errorCode, translateState?.error, t)
        : translateStatus === 'partial'
          ? t('translate.partialStatus', {
              count: translateState?.count ?? 0,
              total: translateState?.totalCount ?? translateState?.count ?? 0,
            })
          : effectiveTranslated && translateLangCode
            ? t('translate.statusBadgeTitle', {
                lang: getTranslateLanguageDisplayName(translateLangCode),
              })
            : t('toolbar.translate');
  const showBoostInline = isWebPage && (hasActiveBoost || activePopover === 'boost');

  return (
    <div className="flex items-center gap-0.5 shrink-0">
      {!hideWorkspaceBadge && activeWorkspace && activeWorkspace.id !== 'ws-default' && (
        <button
          type="button"
          title={t('containers.title')}
          aria-expanded={activePopover === 'workspace'}
          data-popover-trigger="workspace"
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            if (activePopover !== 'workspace') onBeforeActionOpen?.();
            setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace');
          }}
          className="hidden sm:inline-flex items-center gap-1 h-5 px-2 me-0.5 rounded-full text-micro font-semibold border shrink-0"
          style={{
            borderColor: `color-mix(in srgb, ${activeWorkspaceHex} 40%, transparent)`,
            backgroundColor: `color-mix(in srgb, ${activeWorkspaceHex} 11%, transparent)`,
            color: activeWorkspaceTextColor,
          }}
        >
          <span
            className="w-1.5 h-1.5 rounded-full shrink-0"
            style={{ backgroundColor: activeWorkspaceHex }}
          />
          <span className="max-w-[72px] truncate">{getLocalizedWorkspaceName(activeWorkspace, t)}</span>
        </button>
      )}

      {activeTab && Math.abs(activeTab.zoomFactor - 1) > 0.01 && (
        compact ? (
          <button
            type="button"
            aria-label={`${t('menu.zoom')} 100%`}
            onMouseDown={preventBlurMouseDown}
            onClick={() =>
              fireAndForgetIpc(api.tabs.setZoom(activeTab.id, 1), {
                label: 'OmniboxActions.resetZoom',
                onError: () => showToast(t('common.actionFailed'), 'error'),
              })
            }
            title={`${t('menu.zoom')} 100%`}
            className="inline-flex items-center h-6 px-2 rounded-full bg-tonal-surface shadow-ae-rest text-micro font-mono tabular-nums text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high shrink-0 transition-colors"
          >
            {Math.round(activeTab.zoomFactor * 100)}%
          </button>
        ) : (
          <div className="inline-flex items-center h-6 rounded-full bg-tonal-surface shadow-ae-rest text-micro font-mono tabular-nums shrink-0 overflow-hidden">
            <button
              type="button"
              aria-label={`${t('menu.zoom')} -`}
              title={`${t('menu.zoom')} -`}
              onMouseDown={preventBlurMouseDown}
              onClick={() => {
                const next = Math.max(
                  MIN_ZOOM_FACTOR,
                  Number((activeTab.zoomFactor - 0.1).toFixed(2))
                );
                fireAndForgetIpc(api.tabs.setZoom(activeTab.id, next), {
                  label: 'OmniboxActions.zoomOut',
                  onError: () => showToast(t('common.actionFailed'), 'error'),
                });
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors"
            >
              <Minus className="w-2.5 h-2.5" strokeWidth={1.75} />
            </button>
            <button
              type="button"
              aria-label={`${t('menu.zoom')} 100%`}
              onMouseDown={preventBlurMouseDown}
              onClick={async () => {
                await api.tabs.setZoom(activeTab.id, 1);
                showToast(`${t('menu.zoom')} 100%`, 'info');
              }}
              title={`${t('menu.zoom')} 100%`}
              className="px-1.5 h-6 text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high border-x border-tonal-surface-high transition-colors"
            >
              {Math.round(activeTab.zoomFactor * 100)}%
            </button>
            <button
              type="button"
              aria-label={`${t('menu.zoom')} +`}
              title={`${t('menu.zoom')} +`}
              onMouseDown={preventBlurMouseDown}
              onClick={() => {
                const next = Math.min(
                  MAX_ZOOM_FACTOR,
                  Number((activeTab.zoomFactor + 0.1).toFixed(2))
                );
                fireAndForgetIpc(api.tabs.setZoom(activeTab.id, next), {
                  label: 'OmniboxActions.zoomIn',
                  onError: () => showToast(t('common.actionFailed'), 'error'),
                });
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors"
            >
              <Plus className="w-2.5 h-2.5" strokeWidth={1.75} />
            </button>
          </div>
        )
      )}

      {!compact && showBoostInline && (
        <button
          type="button"
          aria-label={t('boost.title')}
          aria-expanded={activePopover === 'boost'}
          title={t('boost.title')}
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            if (activePopover !== 'boost') onBeforeActionOpen?.();
            setActivePopover(activePopover === 'boost' ? 'none' : 'boost');
          }}
          className="flex items-center justify-center w-6 h-6 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft transition-colors shrink-0"
        >
          <Wand2 className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      )}

      {!compact && showTranslateInline && (
        <button
          type="button"
          data-popover-trigger="translate"
          aria-label={t('toolbar.translate')}
          aria-expanded={activePopover === 'translate'}
          title={translateTooltip}
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            if (activePopover !== 'translate') onBeforeActionOpen?.();
            setActivePopover(activePopover === 'translate' ? 'none' : 'translate');
          }}
          className={`flex items-center justify-center h-6 rounded-full transition-colors shrink-0 ${
            translateLangBadge ? 'px-2 gap-1' : 'w-6'
          } ${
            translateStatus === 'error'
              ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
              : translateStatus === 'partial'
                ? 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                : 'bg-tonal-teal-soft text-tonal-on-teal-soft'
          }`}
        >
          {translateStatus === 'translating' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" strokeWidth={1.75} />
          ) : (
            <Languages className="w-3.5 h-3.5" strokeWidth={1.75} />
          )}
          {translateLangBadge && (
            <span className="font-mono text-micro font-semibold leading-none tabular-nums">
              {translateLangBadge}
            </span>
          )}
        </button>
      )}

      {!compact && showReaderInline && (
        <button
          type="button"
          aria-label={t('toolbar.readerMode')}
          title={t('toolbar.readerMode')}
          onMouseDown={preventBlurMouseDown}
          onClick={onToggleReaderMode}
          className="flex items-center justify-center w-6 h-6 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft transition-colors shrink-0"
        >
          <BookOpen className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      )}

      {showPasswordKey && (
        <button
          type="button"
          aria-label={t('vault.keyButtonTitle')}
          aria-expanded={activePopover === 'password'}
          title={t('vault.keyButtonTitle')}
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            if (activePopover !== 'password') onBeforeActionOpen?.();
            setActivePopover(activePopover === 'password' ? 'none' : 'password');
          }}
          className={`relative flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            activePopover === 'password'
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
              : passwordPrompt
                ? 'text-[var(--aether-warning-fg)] hover:bg-tonal-surface-high'
                : (autofillState?.entries.length ?? 0) > 0
                  ? 'text-tonal-teal hover:bg-tonal-surface-high'
                  : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
          }`}
        >
          <KeyRound className="w-3.5 h-3.5" strokeWidth={1.75} />
          {passwordPrompt && (
            <span className="absolute top-0.5 end-0.5 w-1.5 h-1.5 rounded-full bg-[var(--aether-warning-fg)]" />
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
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            const next = !pageActionsOpen;
            if (next) {
              onBeforeActionOpen?.();
              setActivePopover('none');
            }
            setPageActionsOpen(next);
          }}
          className={`flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            pageActionsOpen
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
              : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
          }`}
        >
          <Settings2 className="w-3.5 h-3.5" strokeWidth={1.75} />
        </button>
      )}

      {isWebPage && (
        <button
          ref={bookmarkBtnRef}
          type="button"
          aria-label={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
          aria-expanded={bookmarkPopoverOpen}
          title={isBookmarked ? t('bookmarks.editBookmark') : t('toolbar.bookmarkPage')}
          onMouseDown={preventBlurMouseDown}
          onClick={() => {
            onBeforeActionOpen?.();
            onOpenBookmarkPopover();
          }}
          className={`flex items-center justify-center w-6 h-6 rounded-full transition-colors shrink-0 ${
            isBookmarked
              ? 'text-[var(--aether-warning-fg)] hover:bg-tonal-surface-high'
              : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
          }`}
        >
          <Star className={`w-3.5 h-3.5 ${isBookmarked ? 'fill-current' : ''}`} strokeWidth={1.75} />
        </button>
      )}

      {isWebPage && !compact && (
        <span aria-hidden="true" className="w-px h-3.5 bg-tonal-surface-high mx-0.5 shrink-0" />
      )}
      <ShieldOmniboxButton
        blockedOnPage={blockedOnPage}
        onBeforeActionOpen={onBeforeActionOpen}
      />

      {isWebPage && (
        <OmniboxPageActionsPopover
          isOpen={pageActionsOpen}
          anchorRef={pageActionsBtnRef}
          readerActive={readerContent !== null}
          translateStatus={translateStatus}
          translateBadge={
            translateStatus === 'translating'
              ? t('translate.translatingShort')
              : translateStatus === 'error'
                ? t('translate.errorTitle')
                : translateLangCode && effectiveTranslated
                  ? translateLangCode.split('-')[0]!.toUpperCase()
                  : undefined
          }
          effectiveTranslated={effectiveTranslated}
          hasActiveBoost={hasActiveBoost}
          onClose={() => setPageActionsOpen(false)}
          onToggleReader={() => {
            setPageActionsOpen(false);
            onToggleReaderMode();
          }}
          onOpenTranslate={() => {
            setPageActionsOpen(false);
            setActivePopover('translate');
          }}
          onOpenBoost={() => {
            setPageActionsOpen(false);
            setActivePopover('boost');
          }}
          onOpenQr={() => {
            setPageActionsOpen(false);
            setQrModalOpen(true);
          }}
          onSaveReadingList={async () => {
            setPageActionsOpen(false);
            if (!activeTab) return;
            try {
              await api.readingList.add({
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
          onCopyCleanUrl={async () => {
            setPageActionsOpen(false);
            if (!activeTab) return;
            try {
              await api.tabs.copyCleanUrl(activeTab.id, activeTab.url);
              showToast(t('qr.copiedClean'), 'success');
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          t={t}
        />
      )}
    </div>
  );
};

export interface BookmarkEditPopoverProps {
  open: boolean;
  bookmark: Bookmark | null;
  anchorRef?: React.RefObject<HTMLElement | null>;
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
  anchorRef,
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
  const { registerDismissHandler } = useOverlayActions();
  const titleInputRef = useRef<HTMLInputElement>(null);
  const newFolderInputRef = useRef<HTMLInputElement>(null);
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [newFolderName, setNewFolderName] = useState('');
  const [localFolders, setLocalFolders] = useState<string[]>([]);
  const onCloseRef = useLatestRef(onClose);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => onCloseRef.current());
  }, [registerDismissHandler, onCloseRef]);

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

  return (
    <AnchoredPopover
      isOpen={open}
      onClose={onClose}
      anchorRef={anchorRef}
      align="end"
      size="sm"
      ariaLabel={t('bookmarks.editBookmark')}
      title={t('bookmarks.editBookmark')}
      icon={<Star className="w-4 h-4 text-[var(--aether-warning-fg)] fill-current shrink-0" strokeWidth={1.75} />}
      closeLabel={t('common.close')}
      initialFocusRef={titleInputRef}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          const committed = creatingFolder ? commitInlineFolder() : null;
          onSave(committed ?? undefined);
        }}
        className="p-4 space-y-3"
      >
        <div className="space-y-2 text-caption">
          <label className="block space-y-1">
            <span className="text-caption text-chrome-muted">{t('bookmarks.titlePlaceholder')}</span>
            <input
              ref={titleInputRef}
              value={title}
              onChange={(e) => onChangeTitle(e.target.value)}
              className="aether-input w-full px-3 py-1.5 text-caption"
            />
          </label>
          <div className="space-y-1">
            <div className="flex items-center justify-between gap-2">
              <label htmlFor="aether-bm-folder-select" className="text-caption text-chrome-muted">
                {t('bookmarks.folder')}
              </label>
              <button
                type="button"
                onClick={() => {
                  const next = !creatingFolder;
                  setCreatingFolder(next);
                  setNewFolderName('');
                  if (next) window.requestAnimationFrame(() => newFolderInputRef.current?.focus());
                }}
                className="inline-flex items-center gap-1 text-caption text-tonal-teal hover:underline"
              >
                <FolderPlus className="w-3 h-3" strokeWidth={1.75} />
                {t('bookmarks.folderPlaceholder')}
              </button>
            </div>
            <select
              id="aether-bm-folder-select"
              value={folder}
              onChange={(e) => onChangeFolder(e.target.value)}
              className="aether-input w-full px-3 py-1.5 text-caption"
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
                  aria-label={t('bookmarks.folderPlaceholder')}
                  className="aether-input flex-1 min-w-0 px-2.5 py-1 text-caption"
                />
                <button
                  type="button"
                  aria-label={t('common.save')}
                  onClick={commitInlineFolder}
                  disabled={!newFolderName.trim()}
                  className="aether-btn-primary p-1.5 rounded-ae-xl"
                >
                  <Check className="w-3.5 h-3.5" strokeWidth={1.75} />
                </button>
                <button
                  type="button"
                  aria-label={t('common.cancel')}
                  onClick={() => {
                    setCreatingFolder(false);
                    setNewFolderName('');
                  }}
                  className="aether-btn-secondary p-1.5 rounded-ae-xl"
                >
                  <X className="w-3.5 h-3.5" strokeWidth={1.75} />
                </button>
              </div>
            )}
          </div>
        </div>
        <div className="flex items-center justify-between gap-2 pt-1">
          <button
            type="button"
            onClick={onRemove}
            className="aether-btn-danger px-2.5 py-1.5 text-caption"
          >
            <Trash2 className="w-3.5 h-3.5" strokeWidth={1.75} />
            {t('bookmarks.deleteBookmark')}
          </button>
          <button type="submit" className="aether-btn-primary px-3.5 py-1.5 text-caption">
            {t('common.save')}
          </button>
        </div>
      </form>
    </AnchoredPopover>
  );
};
