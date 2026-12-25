import React, { useContext, useEffect, useMemo, useState } from 'react';
import {
  Activity,
  AppWindow,
  BookMarked,
  BookOpen,
  Bookmark,
  Bot,
  Camera,
  ChevronRight,
  Command,
  Download,
  EyeOff,
  History,
  KeyRound,
  Languages,
  Layers,
  Loader2,
  LogOut,
  Maximize2,
  Minus,
  Plus,
  Printer,
  Search,
  Settings,
  StickyNote,
  Terminal,
  Trash2,
  VenetianMask,
  Wand2,
} from 'lucide-react';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import { ProfilesContext, TranslateStatesContext } from '../../store/contexts';
import { useInstalledPwas } from '../../store/providers/OverlayProviders';
import { deriveTranslateStatus } from '../../utils/translate';
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useTabsActions,
  useTabsList,
  useToast,
} from '../../store/useBrowserStore';
import { tl, useI18n } from '../../i18n';
import { isInternalUrl } from '../../utils/format';
import { ACCENT_PRESETS, getContrastTextColor } from '../../utils/theme';
import { AnchoredPopover } from '../AnchoredPopover';
import {
  BrowserMenuMoreTools,
  BrowserMenuPwaSection,
  MenuBtn,
  MenuSection,
} from './BrowserMenuSections';
import {
  ariaLabelButtonSelector,
  popoverTriggerSelector,
  usePopoverAnchorRect,
} from './usePopoverAnchor';

function getProfileMonogram(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0]!.charAt(0)}${parts[1]!.charAt(0)}`.toUpperCase();
  }
  const word = parts[0] ?? 'A';
  return word.slice(0, 2).toUpperCase();
}

export const BrowserMenuPopover: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const profilesCtx = useContext(ProfilesContext);
  const translateStatesCtx = useContext(TranslateStatesContext);
  const activeProfile = profilesCtx?.activeProfile ?? null;
  const { activeTab, activeTabId } = useActiveTab();
  const { activeWorkspaceId } = useTabsList();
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

  if (!isOpen) return null;

  const close = () => setActivePopover('none');
  const zoom = activeTab?.zoomFactor ?? 1;
  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
  const isHttpPage = Boolean(activeTab && /^https?:\/\//i.test(activeTab.url));

  const handleMenuKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.nativeEvent.isComposing || e.key === 'Process') return;
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    const target = e.target as HTMLElement | null;
    if (target && (target.tagName === 'INPUT' || target.tagName === 'SELECT' || target.tagName === 'TEXTAREA')) {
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

  const handleInstallPwa = async () => {
    if (!activeTab || !isHttpPage || !api.pwa?.installApp) return;
    close();
    try {
      const origin = new URL(activeTab.url).origin;
      const manifestUrl = `${origin}/manifest.webmanifest`;
      let inspected = null;
      if (typeof api.pwa.inspectManifest === 'function') {
        try {
          inspected = await api.pwa.inspectManifest(manifestUrl);
        } catch {
          inspected = null;
        }
      }
      const summary = inspected
        ? {
            ...inspected,
            manifestUrl: inspected.manifestUrl || manifestUrl,
            startUrl: inspected.startUrl || activeTab.url,
            scope: inspected.scope || `${origin}/`,
            name: inspected.name || activeTab.title || origin,
            workspaceId: activeWorkspaceId,
          }
        : {
            appId: '',
            manifestUrl,
            startUrl: activeTab.url,
            scope: `${origin}/`,
            name: activeTab.title || origin,
            display: 'standalone' as const,
            windowControlsOverlay: false,
            workspaceId: activeWorkspaceId,
          };
      const app = await api.pwa.installApp(summary, activeWorkspaceId);
      const installedName = app?.name || activeTab.title || origin;
      showToast(
        tl(t, 'pwa.installSuccess', `Installed "${installedName}" as an app`, {
          name: installedName,
        }),
        'success'
      );
    } catch (err) {
      showToast(
        err instanceof Error && err.message ? err.message : t('common.actionFailed'),
        'error'
      );
    }
  };

  const handleLaunchPwa = async (appId: string) => {
    if (!api.pwa?.launchApp) return;
    close();
    try {
      const res = await api.pwa.launchApp(appId);
      if (!res?.ok) {
        showToast(tl(t, 'pwa.launchFailed', 'Failed to launch app'), 'error');
      }
    } catch {
      showToast(tl(t, 'pwa.launchFailed', 'Failed to launch app'), 'error');
    }
  };

  const handleRemovePwa = async (appId: string, name: string) => {
    if (!api.pwa?.removeApp) return;
    try {
      const res = await api.pwa.removeApp(appId);
      setConfirmRemovePwaId(null);
      if (res?.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      showToast(tl(t, 'pwa.removedToast', `Removed "${name}"`, { name }), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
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
      : getProfileMonogram(profileName);

  const adjustZoom = async (delta: number) => {
    if (!activeTabId || !isWebPage) return;
    const next = Math.max(
      MIN_ZOOM_FACTOR,
      Math.min(MAX_ZOOM_FACTOR, Number((zoom + delta).toFixed(2)))
    );
    try {
      await api.tabs.setZoom(activeTabId, next);
      showToast(`${t('menu.zoom')} ${Math.round(next * 100)}%`, 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const resetZoom = async () => {
    if (!activeTabId || !isWebPage) return;
    try {
      await api.tabs.setZoom(activeTabId, 1);
      showToast(`${t('menu.zoom')} 100%`, 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleOpenPage = (page: string) => {
    close();
    void openInternalPage(page);
  };

  const handleExit = async () => {
    close();
    try {
      await api.window.close();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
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
            className="aether-btn-secondary flex-1 py-1.5 text-micro"
          >
            <Settings className="w-3.5 h-3.5 text-chrome-muted" />
            <span>{t('menu.settings')}</span>
          </button>
          <button
            type="button"
            onClick={() => void handleExit()}
            title={t('menu.exit')}
            className="aether-btn-danger py-1.5 px-3 text-micro"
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
        {/* Compact Profile Strip */}
        <button
          type="button"
          onClick={() => handleOpenPage('profiles')}
          className="w-full flex items-center justify-between gap-2.5 px-3 py-2.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-start transition-colors"
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <span
              className="w-7 h-7 rounded-full flex items-center justify-center text-micro font-semibold tracking-tight shrink-0"
              style={{
                backgroundColor: profileColor,
                color: getContrastTextColor(profileColor),
              }}
            >
              {profileGlyph}
            </span>
            <div className="min-w-0">
              <div className="text-caption font-semibold text-chrome truncate">{profileName}</div>
              <div className="text-micro text-chrome-muted truncate">{t('profiles.title')}</div>
            </div>
          </div>
          <ChevronRight className="w-3.5 h-3.5 text-chrome-muted shrink-0 rtl:rotate-180" />
        </button>

        {/* Inline Zoom (- 100% + | Fullscreen) Row */}
        <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile shadow-ae-rest flex items-center justify-between gap-2">
          <span className="text-caption font-medium text-chrome-secondary shrink-0">
            {t('menu.zoom')}
          </span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              disabled={!isWebPage || !activeTabId || zoom <= MIN_ZOOM_FACTOR}
              aria-label={`${t('menu.zoom')} -`}
              title={`${t('menu.zoom')} - (${shortcuts['view.zoomOut']})`}
              onClick={() => void adjustZoom(-0.1)}
              className="btn-ghost w-7 h-7 rounded-ae-md disabled:opacity-35"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              disabled={!isWebPage || !activeTabId}
              aria-label={`${t('menu.zoom')} ${Math.round(zoom * 100)}% - ${t('common.reset')}`}
              title={`${t('common.reset')} (${shortcuts['view.zoomReset']})`}
              onClick={() => void resetZoom()}
              className="min-w-[48px] px-2 py-0.5 rounded-ae-md bg-[var(--aether-tonal-surface)] font-mono text-micro font-semibold text-chrome hover:text-[var(--aether-tonal-indigo)] disabled:opacity-40 tabular-nums text-center transition-colors"
            >
              {Math.round(zoom * 100)}%
            </button>
            <button
              type="button"
              disabled={!isWebPage || !activeTabId || zoom >= MAX_ZOOM_FACTOR}
              aria-label={`${t('menu.zoom')} +`}
              title={`${t('menu.zoom')} + (${shortcuts['view.zoomIn']})`}
              onClick={() => void adjustZoom(0.1)}
              className="btn-ghost w-7 h-7 rounded-ae-md disabled:opacity-35"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
            <span className="h-4 w-px bg-[var(--aether-border)] mx-1" aria-hidden="true" />
            <button
              type="button"
              aria-label={t('settings.scFullscreen')}
              title={
                shortcuts['window.fullscreen']
                  ? `${t('settings.scFullscreen')} (${shortcuts['window.fullscreen']})`
                  : t('settings.scFullscreen')
              }
              onClick={() => {
                close();
                void api.window.toggleFullScreen().catch(() => {
                  showToast(t('common.actionFailed'), 'error');
                });
              }}
              className="btn-ghost w-7 h-7 rounded-ae-md"
            >
              <Maximize2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Window & Navigation */}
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
          </MenuSection>
        </div>

        {/* Library */}
        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <MenuSection label={t('menu.sectionLibrary')}>
            <MenuBtn
              icon={<Bookmark className="w-4 h-4" />}
              label={t('menu.bookmarks')}
              shortcut={shortcuts['tools.bookmarks']}
              onClick={() => handleOpenPage('bookmarks')}
            />
            <MenuBtn
              icon={<History className="w-4 h-4" />}
              label={t('menu.history')}
              shortcut={shortcuts['tools.history']}
              onClick={() => handleOpenPage('history')}
            />
            <MenuBtn
              icon={<Download className="w-4 h-4" />}
              label={t('menu.downloads')}
              shortcut={shortcuts['tools.downloads']}
              onClick={() => handleOpenPage('downloads')}
            />
            <MenuBtn
              icon={<KeyRound className="w-4 h-4 text-accent" />}
              label={t('menu.vault')}
              onClick={() => handleOpenPage('vault')}
            />
            <MenuBtn
              icon={<Activity className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={t('menu.performance')}
              onClick={() => handleOpenPage('performance')}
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
            <MenuBtn
              icon={<Bot className="w-4 h-4 text-[var(--aether-success-fg)]" />}
              label={t('controlCenter.quickAi')}
              onClick={() => {
                close();
                setSidebarPanel('ai');
              }}
            />
          </MenuSection>
        </div>

        {/* Page & Tools */}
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
              icon={
                translateStatus === 'translating' ? (
                  <Loader2 className="w-4 h-4 text-[var(--aether-tonal-teal)] animate-spin" />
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
                icon={<AppWindow className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
                label={t('pwa.installApp')}
                onClick={() => void handleInstallPwa()}
              />
            )}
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

        {/* Collapsible More Tools */}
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

        {/* Installed PWAs */}
        {installedPwas.length > 0 && Boolean(api.pwa?.launchApp) && (
          <BrowserMenuPwaSection
            installedPwas={installedPwas}
            canRemove={Boolean(api.pwa?.removeApp)}
            confirmRemovePwaId={confirmRemovePwaId}
            onLaunch={(appId) => void handleLaunchPwa(appId)}
            onRequestRemove={setConfirmRemovePwaId}
            onConfirmRemove={(appId, name) => void handleRemovePwa(appId, name)}
            t={t}
          />
        )}

        {/* Privacy & Chrome Toggles */}
        <div className="p-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-0.5">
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
