import React, { useRef } from 'react';
import {
  Activity,
  AppWindow,
  Bookmark,
  BookMarked,
  Camera,
  Command,
  Copy,
  Download,
  FileDown,
  Globe,
  Headphones,
  History,
  KeyRound,
  Languages,
  Layers,
  Maximize2,
  Minus,
  PictureInPicture2,
  Plus,
  Printer,
  QrCode,
  Search,
  Settings,
  Shield,
  Sparkles,
  StickyNote,
  Terminal,
  Timer,
  Trash2,
} from 'lucide-react';
import { MAX_ZOOM_FACTOR, MIN_ZOOM_FACTOR } from '@shared/constants';
import { useOverlay, useSettings, useTabsCore, useToast } from '../../store/useBrowserStore';
import { aetherExtras } from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { isInternalUrl } from '../../utils/format';

export const BrowserMenuPopover: React.FC = () => {
  const { api, settings } = useSettings();
  const { activeTab, activeTabId, openInternalPage } = useTabsCore();
  const {
    activePopover,
    setActivePopover,
    setCommandPaletteOpen,
    setFindBarOpen,
    setClearDataModalOpen,
    setSidebarPanel,
    zenMode,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    focusOmnibox,
  } = useOverlay();
  const { showToast } = useToast();
  const { t, lang, setLang, languages } = useI18n();
  const menuRef = useRef<HTMLDivElement>(null);

  useFocusTrap(activePopover === 'menu', menuRef, {
    onEscape: () => setActivePopover('none'),
  });

  if (activePopover !== 'menu') return null;

  const close = () => setActivePopover('none');
  const zoom = activeTab?.zoomFactor ?? 1;
  const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));

  const adjustZoom = async (delta: number) => {
    if (!activeTabId) return;
    const next = Math.max(
      MIN_ZOOM_FACTOR,
      Math.min(MAX_ZOOM_FACTOR, Number((zoom + delta).toFixed(2)))
    );
    await api.tabs.setZoom(activeTabId, next);
    showToast(`${t('menu.zoom')} ${Math.round(next * 100)}%`, 'info');
  };

  return (
    <div className="fixed inset-0 z-50" onClick={close}>
      <div
        ref={menuRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('toolbar.menu')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed top-[calc(var(--aether-chrome-top)+2px)] right-2 w-80 max-w-[calc(100vw-16px)] max-h-[calc(100vh-100px)] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome py-2 text-[12px]"
        onClick={(e) => e.stopPropagation()}
      >
        <MenuBtn
          icon={<Plus className="w-4 h-4" />}
          label={t('tabs.newTab')}
          shortcut="Ctrl+T"
          onClick={async () => {
            close();
            await api.tabs.create({ activate: true });
            focusOmnibox();
          }}
        />
        <MenuBtn
          icon={<AppWindow className="w-4 h-4" />}
          label={t('menu.newWindow')}
          shortcut="Ctrl+N"
          onClick={async () => {
            close();
            await api.window.newWindow();
          }}
        />
        <MenuBtn
          icon={<Shield className="w-4 h-4 text-[var(--aether-info-fg)]" />}
          label={t('menu.newPrivateTab')}
          shortcut="Ctrl+Shift+N"
          onClick={async () => {
            close();
            await api.tabs.create({ isPrivate: true, activate: true });
            focusOmnibox();
          }}
        />
        <MenuBtn
          icon={<Command className="w-4 h-4 text-accent" />}
          label={t('menu.commandPalette')}
          shortcut="Ctrl+K"
          onClick={() => {
            close();
            setCommandPaletteOpen(true);
          }}
        />
        <MenuBtn
          icon={<Sparkles className="w-4 h-4 text-accent" />}
          label={t('ai.title')}
          onClick={() => {
            close();
            setSidebarPanel('ai');
          }}
        />
        <MenuBtn
          icon={<Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />}
          label={t('media.title')}
          onClick={() => setActivePopover('media')}
        />
        <MenuBtn
          icon={<Maximize2 className="w-4 h-4 text-[var(--aether-info-fg)]" />}
          label={zenMode ? t('zen.exit') : t('zen.enter')}
          shortcut="Alt+Z"
          onClick={() => {
            close();
            setZenMode(!zenMode);
          }}
        />
        <MenuBtn
          icon={<Layers className="w-4 h-4 text-accent" />}
          label={t('switcher.title')}
          shortcut="Ctrl+Shift+Y"
          onClick={() => {
            close();
            setVisualSwitcherOpen(true);
          }}
        />
        <MenuBtn
          icon={<Timer className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
          label={t('timer.title')}
          onClick={() => setActivePopover('focus-timer')}
        />
        {isWebPage && activeTabId && (
          <>
            <MenuBtn
              icon={<Sparkles className="w-4 h-4 text-accent" />}
              label={t('boost.title')}
              onClick={() => setActivePopover('boost')}
            />
            <MenuBtn
              icon={<Copy className="w-4 h-4" />}
              label={t('qr.copyClean')}
              shortcut="Ctrl+Shift+C"
              onClick={async () => {
                close();
                if (activeTab) {
                  await api.tabs.copyCleanUrl(activeTabId, activeTab.url);
                  showToast(t('qr.copiedClean'), 'success');
                }
              }}
            />
            <MenuBtn
              icon={<QrCode className="w-4 h-4" />}
              label={t('qr.title')}
              onClick={() => {
                close();
                setQrModalOpen(true);
              }}
            />
          </>
        )}

        <div className="my-1.5 border-t border-chrome" />

        {/* Quick Language Switcher Pill */}
        <div className="px-3 py-1.5 space-y-1.5">
          <div className="flex items-center gap-1.5 text-[11px] text-chrome-muted">
            <Globe className="w-3.5 h-3.5" />
            <span>{t('common.language')}</span>
          </div>
          <div className="flex items-center gap-1">
            {languages.map((l) => (
              <button
                key={l.code}
                type="button"
                onClick={() => setLang(l.code)}
                className={`flex-1 py-1 rounded-md text-[11px] font-semibold transition-colors ${
                  lang === l.code
                    ? 'bg-accent text-[var(--aether-accent-fg)]'
                    : 'bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome'
                }`}
                title={l.nativeName}
              >
                {l.flag}
              </button>
            ))}
          </div>
        </div>

        {/* Zoom Row */}
        <div className="flex items-center justify-between px-3 py-1.5">
          <span className="text-chrome-muted">{t('menu.zoom')}</span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              aria-label={`${t('menu.zoom')} -`}
              title={`${t('menu.zoom')} -`}
              onClick={() => adjustZoom(-0.1)}
              className="p-1 rounded hover:bg-chrome-hover"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => {
                if (activeTabId) api.tabs.setZoom(activeTabId, 1);
                showToast(`${t('menu.zoom')} 100%`, 'info');
              }}
              className="px-2 py-0.5 rounded bg-chrome-bg font-mono text-[11px]"
            >
              {Math.round(zoom * 100)}%
            </button>
            <button
              type="button"
              aria-label={`${t('menu.zoom')} +`}
              title={`${t('menu.zoom')} +`}
              onClick={() => adjustZoom(0.1)}
              className="p-1 rounded hover:bg-chrome-hover"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        <div className="my-1.5 border-t border-chrome" />

        <MenuBtn
          icon={<Bookmark className="w-4 h-4" />}
          label={t('menu.bookmarks')}
          onClick={() => openInternalPage('bookmarks')}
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
          icon={<History className="w-4 h-4" />}
          label={t('menu.history')}
          shortcut="Ctrl+H"
          onClick={() => openInternalPage('history')}
        />
        <MenuBtn
          icon={<Download className="w-4 h-4" />}
          label={t('menu.downloads')}
          shortcut="Ctrl+J"
          onClick={() => openInternalPage('downloads')}
        />
        <MenuBtn
          icon={<KeyRound className="w-4 h-4 text-accent" />}
          label={t('menu.vault')}
          onClick={() => openInternalPage('vault')}
        />
        <MenuBtn
          icon={<Activity className="w-4 h-4 text-[var(--aether-success-fg)]" />}
          label={t('menu.performance')}
          onClick={() => openInternalPage('performance')}
        />

        <div className="my-1.5 border-t border-chrome" />

        <MenuBtn
          icon={<Search className="w-4 h-4" />}
          label={t('menu.findInPage')}
          shortcut="Ctrl+F"
          onClick={() => {
            close();
            setFindBarOpen(true);
          }}
        />
        {isWebPage && activeTabId && (
          <>
            <MenuBtn
              icon={<BookMarked className="w-4 h-4" />}
              label={t('toolbar.saveReadingList')}
              onClick={async () => {
                close();
                if (!activeTab) return;
                await aetherExtras.readingList.add({
                  url: activeTab.url,
                  title: activeTab.title || activeTab.url,
                  favicon: activeTab.favicon,
                });
                showToast(t('readingList.savedToast'), 'success');
              }}
            />
            <MenuBtn
              icon={<PictureInPicture2 className="w-4 h-4" />}
              label={t('menu.pip')}
              onClick={async () => {
                close();
                const res = await api.tabs.togglePip(activeTabId);
                showToast(t('menu.pip'), res.ok ? 'info' : 'error');
              }}
            />
            <MenuBtn
              icon={<FileDown className="w-4 h-4" />}
              label={t('menu.savePdf')}
              onClick={async () => {
                close();
                const res = await api.tabs.printToPdf(activeTabId);
                showToast(
                  res.path ? `PDF: ${res.path}` : t('menu.savePdf'),
                  res.ok ? 'success' : 'error'
                );
              }}
            />
            <MenuBtn
              icon={<Languages className="w-4 h-4" />}
              label={t('menu.translatePage')}
              onClick={async () => {
                close();
                const res = await api.tabs.translateInPlace(activeTabId, lang);
                showToast(
                  `${t('menu.translatePage')} (${lang.toUpperCase()})`,
                  res.ok ? 'success' : 'error'
                );
              }}
            />
          </>
        )}
        <MenuBtn
          icon={<Camera className="w-4 h-4" />}
          label={t('screenshot.title')}
          shortcut="Ctrl+Shift+S"
          onClick={() => setActivePopover('screenshot')}
        />
        <MenuBtn
          icon={<Printer className="w-4 h-4" />}
          label={t('menu.print')}
          shortcut="Ctrl+P"
          onClick={() => {
            close();
            if (activeTabId) api.tabs.print(activeTabId);
          }}
        />
        <MenuBtn
          icon={<Terminal className="w-4 h-4" />}
          label={t('menu.devTools')}
          shortcut="F12"
          onClick={() => {
            close();
            if (activeTabId) api.tabs.toggleDevTools(activeTabId);
          }}
        />

        <div className="my-1.5 border-t border-chrome" />

        <MenuBtn
          icon={<Trash2 className="w-4 h-4 text-[var(--aether-danger-fg)]" />}
          label={t('menu.clearData')}
          shortcut="Ctrl+Shift+Del"
          onClick={() => {
            close();
            setClearDataModalOpen(true);
          }}
        />
        <MenuBtn
          icon={<Bookmark className="w-4 h-4" />}
          label={settings.showBookmarksBar ? t('menu.hideBookmarksBar') : t('menu.showBookmarksBar')}
          shortcut="Ctrl+Shift+B"
          onClick={() => {
            api.settings.update({ showBookmarksBar: !settings.showBookmarksBar });
            close();
          }}
        />
        <MenuBtn
          icon={<Settings className="w-4 h-4" />}
          label={t('menu.settings')}
          shortcut="Ctrl+,"
          onClick={() => openInternalPage('settings')}
        />
      </div>
    </div>
  );
};

const MenuBtn: React.FC<{
  icon: React.ReactNode;
  label: string;
  shortcut?: string;
  onClick: () => void;
}> = ({ icon, label, shortcut, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className="w-full flex items-center gap-2.5 px-3 py-1.5 hover:bg-chrome-hover text-left transition-colors"
  >
    <span className="text-chrome-muted shrink-0">{icon}</span>
    <span className="flex-1 truncate">{label}</span>
    {shortcut && <span className="text-[10px] font-mono text-chrome-muted shrink-0">{shortcut}</span>}
  </button>
);
