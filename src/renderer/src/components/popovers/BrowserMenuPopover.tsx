import React, { useCallback, useContext, useEffect, useMemo, useState } from 'react';
import {
  Activity,
  AppWindow,
  BookMarked,
  BookOpen,
  Bookmark,
  Bot,
  Camera,
  Command,
  Compass,
  Download,
  Eye,
  EyeOff,
  History,
  KeyRound,
  Languages,
  Layers,
  Loader2,
  LogOut,
  Maximize2,
  Plus,
  Printer,
  Puzzle,
  RefreshCw,
  Search,
  Settings,
  StickyNote,
  Terminal,
  Trash2,
  VenetianMask,
  Wand2,
} from 'lucide-react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import { ProfilesContext, TranslateStatesContext } from '../../store/contexts';
import { useInstalledPwas } from '../../store/providers/OverlayProviders';
import { deriveTranslateStatus } from '../../utils/translate';
import {
  useActiveTab,
  useApi,
  useCapabilities,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useTabsActions,
  useToast,
  useWorkspaceSummary,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { ACCENT_PRESETS } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
import { BrowserMenuHeader } from './browserMenu/BrowserMenuHeader';
import { useBrowserMenuActions } from './browserMenu/useBrowserMenuActions';
import {
  BrowserMenuMoreTools,
  BrowserMenuPwaSection,
  MenuBtn,
  MenuSection,
} from './BrowserMenuSections';
import { getProfileMonogram } from './profileHelpers';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

export const BrowserMenuPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const capabilities = useCapabilities();
  const profilesCtx = useContext(ProfilesContext);
  const translateStatesCtx = useContext(TranslateStatesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const { activeTab, activeTabId } = useActiveTab();
  const { activeWorkspaceId } = useWorkspaceSummary();
  const { openInternalPage, toggleReaderMode } = useTabsActions();
  const installedPwas = useInstalledPwas();
  const { activePopover, setActivePopover } = usePopoverState();
  const {
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    setSidebarPanel,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    focusOmnibox,
    openGlance,
  } = useOverlayActions();
  const { zenMode } = useModalOverlayState();
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();
  const [moreToolsOpen, setMoreToolsOpen] = useState(false);
  const [confirmRemovePwaId, setConfirmRemovePwaId] = useState<string | null>(null);

  const isOpen = activePopover === 'menu';
  const menuLabel = t('toolbar.menu');
  const anchorRect = usePopoverAnchorRect(isOpen, [
    popoverTriggerSelector('menu'),
    ariaLabelButtonSelector(menuLabel),
  ]);

  useEffect(() => {
    if (!isOpen) {
      setMoreToolsOpen(false);
      setConfirmRemovePwaId(null);
    }
  }, [isOpen]);

  const shortcuts = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides),
    [settings.shortcutOverrides]
  );

  const close = useCallback(() => setActivePopover('none'), [setActivePopover]);
  const zoom = activeTab?.zoomFactor ?? 1;
  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const isHttpPage = Boolean(activeTab && /^https?:\/\//i.test(activeTab.url));

  const actions = useBrowserMenuActions({
    api,
    activeTab,
    activeTabId,
    activeWorkspaceId,
    isWebPage,
    isHttpPage,
    zoom,
    close,
    setConfirmRemovePwaId,
    showToast,
    t,
  });

  if (!isOpen) return null;

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing || e.key === 'Process') return;
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === 'INPUT' || target.tagName === 'SELECT' || target.tagName === 'TEXTAREA')
    ) {
      return;
    }
    const items = Array.from(
      e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])')
    );
    if (items.length === 0) return;
    e.preventDefault();
    const activeEl = document.activeElement as HTMLElement | null;
    const currentIdx = activeEl ? items.indexOf(activeEl as HTMLButtonElement) : -1;
    let nextIdx = 0;
    if (e.key === 'ArrowDown') {
      nextIdx = currentIdx >= 0 ? (currentIdx + 1) % items.length : 0;
    } else if (e.key === 'ArrowUp') {
      nextIdx = currentIdx >= 0 ? (currentIdx - 1 + items.length) % items.length : items.length - 1;
    } else if (e.key === 'Home') {
      nextIdx = 0;
    } else if (e.key === 'End') {
      nextIdx = items.length - 1;
    }
    items[nextIdx]?.focus();
  };

  const activeTranslateState = activeTabId
    ? translateStatesCtx?.translateStates[activeTabId] ?? null
    : null;
  const translateStatus = deriveTranslateStatus(activeTranslateState);
  const translateBadge =
    translateStatus === 'translating'
      ? t('translate.translatingShort')
      : translateStatus === 'error'
        ? t('translate.errorTitle')
        : (translateStatus === 'translated' || translateStatus === 'partial') &&
            activeTranslateState?.targetLang
          ? activeTranslateState.targetLang.split('-')[0]!.toUpperCase()
          : undefined;
  const profileName = activeProfile?.name || t('profiles.defaultBadge');
  const profileColor = activeProfile?.avatarColor || ACCENT_PRESETS[0]!.hex;
  const profileGlyph =
    activeProfile?.avatarEmoji && activeProfile.avatarEmoji !== '🌐'
      ? activeProfile.avatarEmoji
      : getProfileMonogram(profileName, 'A');

  const handleOpenPage = (page: string) => {
    close();
    void openInternalPage(page);
  };

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={close}
      ariaLabel={menuLabel}
      anchorRect={anchorRect}
      align="end"
      size="sm"
      closeLabel={t('common.close')}
      title={t('toolbar.menu')}
      footer={
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => handleOpenPage('settings')}
            className="aether-btn-secondary flex-1 py-1.5 text-caption"
          >
            <Settings className="w-3.5 h-3.5 text-chrome-muted" />
            <span>{t('menu.settings')}</span>
          </button>
          <button
            type="button"
            onClick={() => void actions.handleExit()}
            title={t('menu.exit')}
            className="aether-btn-danger py-1.5 px-3 text-caption"
          >
            <LogOut className="w-3.5 h-3.5 rtl:scale-x-[-1]" />
            <span>{t('common.exit')}</span>
          </button>
        </div>
      }
    >
      <div
        role="menu"
        aria-label={menuLabel}
        onKeyDown={handleMenuKeyDown}
        className="p-3 space-y-2 text-caption"
      >
        <BrowserMenuHeader
          profileName={profileName}
          profileColor={profileColor}
          profileGlyph={profileGlyph}
          profilesTitle={t('profiles.title')}
          zoom={zoom}
          zoomLabel={t('menu.zoom')}
          resetLabel={t('common.reset')}
          isWebPage={isWebPage}
          hasActiveTab={Boolean(activeTabId)}
          fullscreenLabel={t('settings.scFullscreen')}
          zoomOutShortcut={shortcuts['view.zoomOut']}
          zoomResetShortcut={shortcuts['view.zoomReset']}
          zoomInShortcut={shortcuts['view.zoomIn']}
          fullscreenShortcut={shortcuts['window.fullscreen']}
          onOpenProfiles={() => handleOpenPage('profiles')}
          onAdjustZoom={(delta) => void actions.adjustZoom(delta)}
          onResetZoom={() => void actions.resetZoom()}
          onToggleFullscreen={() => {
            close();
            fireAndForgetIpc(api.window.toggleFullScreen(), {
              label: 'BrowserMenuPopover.toggleFullScreen',
              notify: showToast,
              errorMessage: t('common.actionFailed'),
            });
          }}
        />

        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <MenuSection label={t('menu.sectionWindow')}>
            <MenuBtn
              icon={<Plus className="w-4 h-4" />}
              label={t('tabs.newTab')}
              shortcut={shortcuts['tab.new']}
              onClick={async () => {
                close();
                try {
                  await api.tabs.create({ activate: true });
                  focusOmnibox();
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <MenuBtn
              icon={<AppWindow className="w-4 h-4" />}
              label={t('menu.newWindow')}
              shortcut={shortcuts['window.new']}
              onClick={async () => {
                close();
                try {
                  await api.window.newWindow();
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <MenuBtn
              icon={
                <VenetianMask className="w-4 h-4 text-[var(--aether-private-fg,var(--aether-accent-text))]" />
              }
              label={t('private.newWindow')}
              shortcut={shortcuts['privacy.privateTab']}
              onClick={async () => {
                close();
                try {
                  await api.window.newWindow({ isPrivate: true });
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <MenuBtn
              icon={
                <EyeOff className="w-4 h-4 text-[var(--aether-private-fg,var(--aether-accent-text))]" />
              }
              label={t('private.newPrivateTab')}
              onClick={async () => {
                close();
                try {
                  await api.tabs.create({ isPrivate: true, activate: true });
                  focusOmnibox();
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <div className="my-1 h-px mx-2 bg-tonal-surface-high" />
            <MenuBtn
              icon={<Command className="w-4 h-4 text-accent" />}
              label={t('menu.commandPalette')}
              shortcut={shortcuts['view.commandPalette']}
              onClick={() => {
                close();
                setCommandPaletteOpen(true);
              }}
            />
            <MenuBtn
              icon={<Layers className="w-4 h-4 text-accent" />}
              label={t('switcher.title')}
              shortcut={shortcuts['tab.visual-switcher']}
              onClick={() => {
                close();
                setVisualSwitcherOpen(true);
              }}
            />
            <MenuBtn
              icon={<Search className="w-4 h-4" />}
              label={t('menu.findInPage')}
              shortcut={shortcuts['tools.findInPage']}
              onClick={() => {
                close();
                setFindBarOpen(true);
              }}
            />
            <MenuBtn
              icon={<Maximize2 className="w-4 h-4 text-[var(--aether-info-fg)]" />}
              label={zenMode ? t('zen.exit') : t('zen.enter')}
              shortcut={shortcuts['ui.toggle-zen-mode']}
              onClick={() => {
                close();
                setZenMode(!zenMode);
              }}
            />
            <MenuBtn
              icon={<Bookmark className="w-4 h-4" />}
              label={
                settings.showBookmarksBar ? t('menu.hideBookmarksBar') : t('menu.showBookmarksBar')
              }
              shortcut={shortcuts['view.bookmarksBar']}
              onClick={async () => {
                close();
                try {
                  await api.settings.update({ showBookmarksBar: !settings.showBookmarksBar });
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
          </MenuSection>
        </div>

        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <MenuSection label={t('menu.sectionLibrary')}>
            <div className="grid grid-cols-4 gap-1 px-1 pb-1.5 pt-0.5">
              {(
                [
                  {
                    page: 'bookmarks',
                    label: t('menu.bookmarks'),
                    shortcut: shortcuts['tools.bookmarks'],
                    icon: <Bookmark className="w-4 h-4 text-chrome-secondary" strokeWidth={1.75} />,
                  },
                  {
                    page: 'history',
                    label: t('menu.history'),
                    shortcut: shortcuts['tools.history'],
                    icon: <History className="w-4 h-4 text-chrome-secondary" strokeWidth={1.75} />,
                  },
                  {
                    page: 'downloads',
                    label: t('menu.downloads'),
                    shortcut: shortcuts['tools.downloads'],
                    icon: <Download className="w-4 h-4 text-chrome-secondary" strokeWidth={1.75} />,
                  },
                  {
                    page: 'vault',
                    label: t('menu.vault'),
                    shortcut: undefined,
                    icon: <KeyRound className="w-4 h-4 text-accent" strokeWidth={1.75} />,
                  },
                ] as const
              ).map((item) => (
                <button
                  key={item.page}
                  type="button"
                  role="menuitem"
                  title={item.shortcut ? `${item.label} (${item.shortcut})` : item.label}
                  onClick={() => handleOpenPage(item.page)}
                  className="flex flex-col items-center justify-center gap-1 px-1 py-2 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                >
                  {item.icon}
                  <span className="w-full text-center text-micro font-medium truncate">
                    {item.label}
                  </span>
                </button>
              ))}
            </div>
            <div className="my-1 h-px mx-2 bg-tonal-surface-high" />
            <MenuBtn
              icon={<Puzzle className="w-4 h-4 text-accent" />}
              label={t('extensions.title')}
              onClick={() => handleOpenPage('extensions')}
            />
            <MenuBtn
              icon={<RefreshCw className="w-4 h-4 text-tonal-teal" />}
              label={t('settings.sync')}
              onClick={() => handleOpenPage('settings?section=sync')}
            />
            <MenuBtn
              icon={<Activity className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={t('menu.performance')}
              onClick={() => handleOpenPage('performance')}
            />
            <MenuBtn
              icon={<Compass className="w-4 h-4 text-tonal-teal" />}
              label={t('work.title')}
              badge={capabilities.aiPosture === 'pure' ? tl(t, 'ai.pureModeBadge', 'Pure') : undefined}
              onClick={() =>
                handleOpenPage(capabilities.aiPosture === 'pure' ? 'settings?section=ai' : 'work')
              }
            />
            <div className="my-1 h-px mx-2 bg-tonal-surface-high" />
            <MenuBtn
              icon={<Bot className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={t('controlCenter.quickAi')}
              onClick={() => {
                close();
                setSidebarPanel('ai');
              }}
            />
            <MenuBtn
              icon={<BookMarked className="w-4 h-4 text-accent" />}
              label={t('menu.readingList')}
              onClick={() => {
                setSidebarPanel('reading-list');
                close();
              }}
            />
            <MenuBtn
              icon={<StickyNote className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
              label={t('menu.quickNotes')}
              onClick={() => {
                setSidebarPanel('notes');
                close();
              }}
            />
          </MenuSection>
        </div>

        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <MenuSection label={t('menu.sectionPage')}>
            <MenuBtn
              icon={<BookOpen className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={t('reader.title')}
              shortcut={shortcuts['view.readerMode']}
              disabled={!isWebPage || !activeTabId}
              onClick={async () => {
                close();
                await toggleReaderMode();
              }}
            />
            <MenuBtn
              icon={<Eye className="w-4 h-4 text-tonal-teal" />}
              label={t('glance.title')}
              shortcut={shortcuts['view.glance']}
              disabled={!capabilities.glanceEnabled || !isWebPage || !activeTab}
              onClick={() => {
                if (!activeTab) return;
                close();
                void openGlance?.(activeTab.url, activeTab.id);
              }}
            />
            <MenuBtn
              icon={
                translateStatus === 'translating' ? (
                  <Loader2 className="w-4 h-4 text-tonal-teal animate-spin motion-reduce:animate-none" />
                ) : (
                  <Languages className="w-4 h-4 text-accent" />
                )
              }
              label={t('menu.translatePage')}
              badge={translateBadge}
              disabled={!activeTabId}
              onClick={() => setActivePopover('translate')}
            />
            <MenuBtn
              icon={<Wand2 className="w-4 h-4 text-accent" />}
              label={t('boost.title')}
              disabled={!isWebPage || !activeTabId}
              onClick={() => setActivePopover('boost')}
            />
            {isHttpPage && Boolean(api.pwa?.installApp) && (
              <MenuBtn
                icon={<AppWindow className="w-4 h-4 text-tonal-teal" />}
                label={t('pwa.installApp')}
                onClick={() => void actions.handleInstallPwa()}
              />
            )}
            <div className="my-1 h-px mx-2 bg-tonal-surface-high" />
            <MenuBtn
              icon={<Camera className="w-4 h-4" />}
              label={t('screenshot.title')}
              shortcut={shortcuts['tools.screenshot']}
              onClick={() => setActivePopover('screenshot')}
            />
            <MenuBtn
              icon={<Printer className="w-4 h-4" />}
              label={t('menu.print')}
              shortcut={shortcuts['tools.print']}
              disabled={!isWebPage || !activeTabId}
              onClick={async () => {
                close();
                if (!activeTabId) return;
                try {
                  await api.tabs.print(activeTabId);
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
            <MenuBtn
              icon={<Terminal className="w-4 h-4" />}
              label={t('menu.devTools')}
              shortcut={shortcuts['tools.devTools']}
              disabled={!isWebPage || !activeTabId}
              onClick={async () => {
                close();
                if (!activeTabId) return;
                try {
                  await api.tabs.toggleDevTools(activeTabId);
                } catch {
                  showToast(t('common.actionFailed'), 'error');
                }
              }}
            />
          </MenuSection>
        </div>

        <BrowserMenuMoreTools
          open={moreToolsOpen}
          onToggle={() => setMoreToolsOpen((v) => !v)}
          isWebPage={isWebPage}
          hasActiveTab={Boolean(activeTabId && activeTab)}
          copyCleanShortcut={shortcuts['nav.copy-clean-url']}
          lang={lang}
          languages={languages}
          onSetLang={(code) => setLang(code as typeof lang)}
          onOpenMedia={() => setActivePopover('media')}
          onOpenTimer={() => setActivePopover('focus-timer')}
          onCopyCleanUrl={async () => {
            close();
            if (!activeTab || !activeTabId) return;
            try {
              await api.tabs.copyCleanUrl(activeTabId, activeTab.url);
              showToast(t('qr.copiedClean'), 'success');
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          onOpenQr={() => {
            close();
            setQrModalOpen(true);
          }}
          onSaveReadingList={async () => {
            close();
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
          onTogglePip={async () => {
            close();
            if (!activeTabId) return;
            try {
              const res = await api.tabs.togglePip(activeTabId);
              if (res.ok) {
                showToast(t('media.pipActive'), 'info');
              } else {
                showToast(res.error || t('common.actionFailed'), 'error');
              }
            } catch (err) {
              showToast(
                err instanceof Error && err.message ? err.message : t('common.actionFailed'),
                'error'
              );
            }
          }}
          onPrintToPdf={async () => {
            close();
            if (!activeTabId) return;
            try {
              const res = await api.tabs.printToPdf(activeTabId);
              if (res.ok) {
                showToast(res.path ? `PDF: ${res.path}` : t('menu.savePdf'), 'success');
              } else {
                showToast(t('common.actionFailed'), 'error');
              }
            } catch {
              showToast(t('common.actionFailed'), 'error');
            }
          }}
          t={t}
        />

        {installedPwas.length > 0 && Boolean(api.pwa?.launchApp) && (
          <BrowserMenuPwaSection
            installedPwas={installedPwas}
            canRemove={Boolean(api.pwa?.removeApp)}
            confirmRemovePwaId={confirmRemovePwaId}
            onLaunch={(appId) => void actions.handleLaunchPwa(appId)}
            onRequestRemove={setConfirmRemovePwaId}
            onConfirmRemove={(appId, name) => void actions.handleRemovePwa(appId, name)}
            t={t}
          />
        )}

        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <MenuBtn
            icon={<Trash2 className="w-4 h-4 text-[var(--aether-danger-fg)]" />}
            label={t('menu.clearData')}
            shortcut={shortcuts['privacy.clear-data']}
            onClick={() => {
              close();
              setClearDataModalOpen(true);
            }}
          />
        </div>
      </div>
    </AnchoredPopover>
  );
};
