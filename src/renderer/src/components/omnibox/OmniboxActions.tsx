import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  BookMarked,
  BookOpen,
  Check,
  FolderPlus,
  KeyRound,
  Languages,
  Link2,
  Loader2,
  Minus,
  Plus,
  QrCode,
  Settings2,
  Shield,
  ShieldOff,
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
  useShieldStats,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { getLocalizedWorkspaceName } from '../TabItem';
import {
  computeAccessibleAccentText,
  getEffectiveSurfaceHex,
  getGroupColorHex,
  normalizeHexColor,
  resolveScheduledTheme,
  resolveThemePolarity,
} from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  deriveTranslateStatus,
  formatTranslateError,
  getTranslateLanguageDisplayName,
} from '../../utils/translate';

const preventBlurMouseDown = (e: React.MouseEvent<HTMLElement>) => {
  if (e.button === 0) e.preventDefault();
};

const ShieldOmniboxButton: React.FC<{
  blockedOnPage: number;
  onBeforeActionOpen?: () => void;
}> = ({ blockedOnPage, onBeforeActionOpen }) => {
  const { settings } = useSettingsCore();
  const { shieldStats } = useShieldStats();
  const { activePopover, setActivePopover } = usePopoverState();
  const { t } = useI18n();

  return (
    <button
      type="button"
      data-popover-trigger="shield"
      aria-label={t('shield.title')}
      aria-expanded={activePopover === 'shield'}
      title={`${t('shield.title')}: ${shieldStats.totalBlocked}`}
      onMouseDown={preventBlurMouseDown}
      onClick={() => {
        if (activePopover !== 'shield') onBeforeActionOpen?.();
        setActivePopover(activePopover === 'shield' ? 'none' : 'shield');
      }}
      className={`relative flex items-center justify-center h-6 rounded-full transition-colors shrink-0 ${
        blockedOnPage > 0 ? 'px-2 gap-1' : 'w-6'
      } ${
        activePopover === 'shield'
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          : blockedOnPage > 0 && settings.shield.enabled
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90'
            : 'hover:bg-[var(--aether-tonal-surface-high)] text-chrome-secondary hover:text-chrome'
      }`}
    >
      {settings.shield.enabled ? (
        <Shield className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
      ) : (
        <ShieldOff className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" />
      )}
      {blockedOnPage > 0 && (
        <span className="font-mono text-micro font-semibold tabular-nums text-[var(--aether-tonal-on-teal-soft)]">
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
  compact?: boolean;
  isWebPage: boolean;
  isBookmarked: boolean;
  isTranslated: boolean;
  translateState?: TranslateStatePayload | null;
  hasActiveBoost: boolean;
  bookmarkPopoverOpen: boolean;
  bookmarkBtnRef?: React.RefObject<HTMLButtonElement | null>;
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
  const pageActionsBtnRef = useRef<HTMLButtonElement>(null);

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

  const activeWorkspaceHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#2563eb';

  const activeWorkspaceTextColor = useMemo(() => {
    const effectiveTheme =
      activeWorkspace?.themeOverride ||
      (settings.themeScheduleEnabled ? resolveScheduledTheme(settings) : settings.theme);
    const darkPolarity = isPrivateMode ? true : resolveThemePolarity(effectiveTheme) === 'dark';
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
  }, [activeWorkspaceHex, activeWorkspace?.themeOverride, isPrivateMode, settings]);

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
            borderColor: `${activeWorkspaceHex}66`,
            backgroundColor: `${activeWorkspaceHex}1c`,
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
            onClick={async () => {
              await api.tabs.setZoom(activeTab.id, 1);
              showToast(`${t('menu.zoom')} 100%`, 'info');
            }}
            title={`${t('menu.zoom')} 100%`}
            className="inline-flex items-center h-6 px-2 rounded-full bg-[var(--aether-tonal-surface)] shadow-ae-rest text-micro font-mono tabular-nums text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] shrink-0 transition-colors"
          >
            {Math.round(activeTab.zoomFactor * 100)}%
          </button>
        ) : (
          <div className="inline-flex items-center h-6 rounded-full bg-[var(--aether-tonal-surface)] shadow-ae-rest text-micro font-mono tabular-nums shrink-0 overflow-hidden">
            <button
              type="button"
              aria-label={`${t('menu.zoom')} -`}
              title={`${t('menu.zoom')} -`}
              onMouseDown={preventBlurMouseDown}
              onClick={async () => {
                const next = Math.max(
                  MIN_ZOOM_FACTOR,
                  Number((activeTab.zoomFactor - 0.1).toFixed(2))
                );
                await api.tabs.setZoom(activeTab.id, next);
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
            >
              <Minus className="w-2.5 h-2.5" />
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
              className="px-1.5 h-6 text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] border-x border-[var(--aether-tonal-surface-high)] transition-colors"
            >
              {Math.round(activeTab.zoomFactor * 100)}%
            </button>
            <button
              type="button"
              aria-label={`${t('menu.zoom')} +`}
              title={`${t('menu.zoom')} +`}
              onMouseDown={preventBlurMouseDown}
              onClick={async () => {
                const next = Math.min(
                  MAX_ZOOM_FACTOR,
                  Number((activeTab.zoomFactor + 0.1).toFixed(2))
                );
                await api.tabs.setZoom(activeTab.id, next);
              }}
              className="w-6 h-6 min-w-6 min-h-6 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
            >
              <Plus className="w-2.5 h-2.5" />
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
          className="flex items-center justify-center w-6 h-6 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] transition-colors shrink-0"
        >
          <Wand2 className="w-3.5 h-3.5" />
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
                : 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
          }`}
        >
          {translateStatus === 'translating' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Languages className="w-3.5 h-3.5" />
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
          className="flex items-center justify-center w-6 h-6 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] transition-colors shrink-0"
        >
          <BookOpen className="w-3.5 h-3.5" />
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
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : passwordPrompt
                ? 'text-[var(--aether-warning-fg)] hover:bg-[var(--aether-tonal-surface-high)]'
                : (autofillState?.entries.length ?? 0) > 0
                  ? 'text-[var(--aether-tonal-teal)] hover:bg-[var(--aether-tonal-surface-high)]'
                  : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          <KeyRound className="w-3.5 h-3.5" />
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
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          <Settings2 className="w-3.5 h-3.5" />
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
              ? 'text-[var(--aether-warning-fg)] hover:bg-[var(--aether-tonal-surface-high)]'
              : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
          }`}
        >
          <Star className={`w-3.5 h-3.5 ${isBookmarked ? 'fill-current' : ''}`} />
        </button>
      )}

      {isWebPage && !compact && (
        <span aria-hidden="true" className="w-px h-3.5 bg-[var(--aether-tonal-surface-high)] mx-0.5 shrink-0" />
      )}
      <ShieldOmniboxButton
        blockedOnPage={blockedOnPage}
        onBeforeActionOpen={onBeforeActionOpen}
      />

      {isWebPage && (
        <AnchoredPopover
          isOpen={pageActionsOpen}
          onClose={() => setPageActionsOpen(false)}
          anchorRef={pageActionsBtnRef}
          align="end"
          widthClassName="w-56 max-w-[calc(100vw-16px)]"
          ariaLabel={t('boost.title')}
        >
          <div className="p-1.5 space-y-0.5 text-caption text-chrome">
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
              icon={
                translateStatus === 'translating' ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Languages className="w-3.5 h-3.5" />
                )
              }
              label={t('toolbar.translate')}
              badge={
                translateStatus === 'translating'
                  ? t('translate.translatingShort')
                  : translateStatus === 'error'
                    ? t('translate.errorTitle')
                    : translateLangCode && effectiveTranslated
                      ? translateLangCode.split('-')[0]!.toUpperCase()
                      : undefined
              }
              active={effectiveTranslated}
              onClick={() => {
                setPageActionsOpen(false);
                setActivePopover('translate');
              }}
            />
            <PageActionItem
              icon={<Wand2 className="w-3.5 h-3.5" />}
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
            <div className="my-1 h-px mx-1.5 bg-[var(--aether-tonal-surface-high)]" />
            <PageActionItem
              icon={<BookMarked className="w-3.5 h-3.5" />}
              label={t('toolbar.saveReadingList')}
              onClick={async () => {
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
  badge?: string;
  active?: boolean;
  onClick: () => void;
}> = ({ icon, label, badge, active, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-ae-lg text-start transition-colors ${
      active
        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-medium'
        : 'hover:bg-[var(--aether-tonal-surface-high)] text-chrome'
    }`}
  >
    <span className="shrink-0">{icon}</span>
    <span className="truncate flex-1">{label}</span>
    {badge && (
      <span className="font-mono text-micro opacity-80 shrink-0 truncate max-w-[84px]">
        {badge}
      </span>
    )}
    {active && <Check className="w-3 h-3 shrink-0" />}
  </button>
);

interface BookmarkEditPopoverProps {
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
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => onCloseRef.current());
  }, [registerDismissHandler]);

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
      widthClassName="w-80 max-w-[calc(100vw-16px)]"
      ariaLabel={t('bookmarks.editBookmark')}
      title={t('bookmarks.editBookmark')}
      icon={<Star className="w-4 h-4 text-[var(--aether-warning-fg)] fill-current shrink-0" />}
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
            <span className="text-micro text-chrome-muted">{t('bookmarks.titlePlaceholder')}</span>
            <input
              ref={titleInputRef}
              value={title}
              onChange={(e) => onChangeTitle(e.target.value)}
              className="w-full px-3 py-1.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            />
          </label>

          <div className="space-y-1">
            <div className="flex items-center justify-between gap-2">
              <label htmlFor="aether-bm-folder-select" className="text-micro text-chrome-muted">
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
                className="inline-flex items-center gap-1 text-micro text-[var(--aether-tonal-teal)] hover:underline"
              >
                <FolderPlus className="w-3 h-3" />
                {t('bookmarks.folderPlaceholder')}
              </button>
            </div>

            <select
              id="aether-bm-folder-select"
              value={folder}
              onChange={(e) => onChangeFolder(e.target.value)}
              className="w-full px-3 py-1.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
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
                  className="flex-1 min-w-0 px-2.5 py-1 rounded-ae-xl bg-tonal-tile shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
                />
                <button
                  type="button"
                  aria-label={t('common.save')}
                  onClick={commitInlineFolder}
                  disabled={!newFolderName.trim()}
                  className="p-1.5 rounded-ae-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] disabled:opacity-40"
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
                  className="p-1.5 rounded-ae-xl bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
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
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-xl bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-caption font-medium"
          >
            <Trash2 className="w-3.5 h-3.5" />
            {t('bookmarks.deleteBookmark')}
          </button>
          <button
            type="submit"
            className="px-3.5 py-1.5 rounded-ae-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 transition-opacity"
          >
            {t('common.save')}
          </button>
        </div>
      </form>
    </AnchoredPopover>
  );
};
