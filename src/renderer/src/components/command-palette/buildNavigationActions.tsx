import {
  Activity,
  Bookmark as BookmarkIcon,
  BookMarked,
  BookOpen,
  Columns2,
  Compass,
  Contrast,
  Download,
  Eye,
  FileDown,
  Flame,
  History,
  KeyRound,
  Languages,
  Layers,
  LayoutGrid,
  Leaf,
  Lock,
  Maximize2,
  Palette,
  PanelLeft,
  PictureInPicture2,
  Pin,
  Puzzle,
  QrCode,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  StickyNote,
  Sun,
  Terminal,
  Timer,
  Trash2,
  Wand2,
} from 'lucide-react';
import type { ShortcutActionId } from '@shared/shortcuts';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  SidebarPanel,
  SplitLayoutPreset,
  SplitViewState,
  Tab,
  Workspace,
} from '@shared/types';
import type { ActivePopover } from '../../store/types';
import { THEME_DEFINITIONS } from '../../utils/theme';
import {
  formatTranslateError,
  getTranslateLanguageDisplayName,
  isTranslatableWebUrl,
  loadPreferredTranslateLang,
} from '../../utils/translate';
import type { PaletteAction } from './types';

interface BuildNavigationActionsParams {
  api: AetherAPI;
  isWebPage: boolean;
  glanceEnabled: boolean;
  splitMaxPanes: number;
  settings: BrowserSettings;
  activeTab: Tab | null;
  activeTabId: string | null;
  activeWorkspace: Workspace | null;
  splitViewShowing: boolean;
  splitView: SplitViewState;
  zenMode: boolean;
  lang: string;
  cmdCat: string;
  sc: (id: ShortcutActionId) => string | undefined;
  t: (key: string, vars?: Record<string, string | number>) => string;
  toggleReaderMode: () => Promise<void>;
  openInternalPage: (page: string) => Promise<void>;
  setActivePopover: (p: ActivePopover) => void;
  setSidebarPanel: (p: SidebarPanel) => void;
  setClearDataModalOpen: (open: boolean) => void;
  setZenMode: (open: boolean) => void;
  setVisualSwitcherOpen: (open: boolean) => void;
  setQrModalOpen: (open: boolean) => void;
  openGlance?: (url: string, tabId?: string | null) => Promise<void> | void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
}

export function buildNavigationPaletteActions(p: BuildNavigationActionsParams): PaletteAction[] {
  const {
    api,
    isWebPage,
    glanceEnabled,
    splitMaxPanes,
    settings,
    activeTab,
    activeTabId,
    activeWorkspace,
    splitViewShowing,
    splitView,
    zenMode,
    lang,
    cmdCat,
    sc,
    t,
    toggleReaderMode,
    openInternalPage,
    setActivePopover,
    setSidebarPanel,
    setClearDataModalOpen,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    openGlance,
    showToast,
  } = p;

  return [
    {
      id: 'cmd-split-toggle',
      label: splitViewShowing ? t('split.exit') : t('toolbar.splitView'),
      category: cmdCat,
      shortcut: sc('view.splitView'),
      icon: <Columns2 className="w-4 h-4" />,
      run: () => (splitViewShowing ? api.splitView.disable() : api.splitView.enable(activeTab?.id)),
    },
    {
      id: 'cmd-split-cycle-layout',
      label: t('split.cycleLayout'),
      category: cmdCat,
      shortcut: sc('view.splitCycleLayout'),
      icon: <LayoutGrid className="w-4 h-4 text-accent" />,
      run: () => {
        const presets: SplitLayoutPreset[] =
          splitMaxPanes >= 4
            ? ['cols-2', 'rows-2', 'cols-3', 'rows-3', 'main-left-3', 'main-top-3', 'grid-4']
            : ['cols-2', 'rows-2'];
        const current = splitView.layout ?? 'cols-2';
        const next = presets[(presets.indexOf(current) + 1) % presets.length] ?? 'cols-2';
        return api.splitView.setLayout?.(next);
      },
    },
    ...(glanceEnabled && activeTab && isWebPage
      ? [
          {
            id: 'cmd-glance-active',
            label: t('glance.title'),
            subtitle: activeTab.url,
            category: cmdCat,
            shortcut: sc('view.glance'),
            icon: <Eye className="w-4 h-4 text-tonal-teal" />,
            run: () => openGlance?.(activeTab.url, activeTab.id),
          },
        ]
      : []),
    ...(activeTab
      ? [
          {
            id: 'cmd-pin-essential',
            label: t('settings.scPinEssential'),
            category: cmdCat,
            shortcut: sc('tab.pinEssential'),
            icon: <Pin className="w-4 h-4 text-accent" />,
            run: () =>
              api.tabs.setPinTier?.(
                activeTab.id,
                activeTab.pinTier === 'essential' ? 'none' : 'essential',
                activeTab.workspaceId
              ),
          },
        ]
      : []),
    {
      id: 'cmd-compact-sidebar',
      label: t('settings.scCompactSidebar'),
      subtitle: settings.sidebarAutoHide ? t('common.active') : t('common.disabled'),
      category: cmdCat,
      shortcut: sc('view.compactSidebar'),
      icon: <PanelLeft className="w-4 h-4 rtl:rotate-180" />,
      run: () => api.settings.update({ sidebarAutoHide: !settings.sidebarAutoHide }),
    },
    ...(activeWorkspace
      ? [
          {
            id: 'cmd-workspace-lock',
            label: t('settings.scWorkspaceLock'),
            category: cmdCat,
            shortcut: sc('workspace.lock'),
            icon: <Lock className="w-4 h-4 text-accent" />,
            run: () =>
              activeWorkspace.lockedByBiometric
                ? api.workspaces.unlock?.(activeWorkspace.id)
                : api.workspaces.lock?.(activeWorkspace.id),
          },
        ]
      : []),
    {
      id: 'cmd-reader',
      label: t('reader.title'),
      category: cmdCat,
      shortcut: sc('view.readerMode'),
      icon: <BookOpen className="w-4 h-4" />,
      run: () => toggleReaderMode(),
    },
    {
      id: 'cmd-bookmarks-bar',
      label: settings.showBookmarksBar ? t('menu.hideBookmarksBar') : t('menu.showBookmarksBar'),
      category: cmdCat,
      shortcut: sc('view.bookmarksBar'),
      icon: <BookmarkIcon className="w-4 h-4" />,
      run: () => api.settings.update({ showBookmarksBar: !settings.showBookmarksBar }),
    },
    {
      id: 'cmd-perf',
      label: t('perf.title'),
      subtitle: 'aether://performance',
      category: cmdCat,
      icon: <Activity className="w-4 h-4 text-[var(--aether-success-fg)]" />,
      run: () => openInternalPage('performance'),
    },
    {
      id: 'cmd-vault',
      label: t('vault.title'),
      subtitle: 'aether://vault',
      category: cmdCat,
      icon: <KeyRound className="w-4 h-4 text-accent" />,
      run: () => openInternalPage('vault'),
    },
    ...(settings.aiPosture !== 'pure'
      ? [
          {
            id: 'cmd-work',
            label: t('work.title'),
            subtitle: 'aether://work',
            category: cmdCat,
            icon: <Compass className="w-4 h-4 text-tonal-teal" />,
            run: () => openInternalPage('work'),
          },
        ]
      : []),
    {
      id: 'cmd-bookmarks',
      label: t('bookmarks.title'),
      subtitle: 'aether://bookmarks',
      category: cmdCat,
      shortcut: sc('tools.bookmarks'),
      icon: <BookmarkIcon className="w-4 h-4" />,
      run: () => openInternalPage('bookmarks'),
    },
    {
      id: 'cmd-history',
      label: t('history.title'),
      subtitle: 'aether://history',
      category: cmdCat,
      shortcut: sc('tools.history'),
      icon: <History className="w-4 h-4" />,
      run: () => openInternalPage('history'),
    },
    {
      id: 'cmd-downloads',
      label: t('downloads.title'),
      subtitle: 'aether://downloads',
      category: cmdCat,
      shortcut: sc('tools.downloads'),
      icon: <Download className="w-4 h-4" />,
      run: () => openInternalPage('downloads'),
    },
    {
      id: 'cmd-settings',
      label: t('settings.title'),
      subtitle: 'aether://settings',
      category: cmdCat,
      shortcut: sc('app.settings'),
      icon: <Settings className="w-4 h-4" />,
      run: () => openInternalPage('settings'),
    },
    {
      id: 'cmd-extensions',
      label: t('extensions.title'),
      subtitle: 'aether://extensions',
      category: cmdCat,
      icon: <Puzzle className="w-4 h-4 text-accent" />,
      run: () => openInternalPage('extensions'),
    },
    {
      id: 'cmd-sync',
      label: t('settings.sync'),
      subtitle: 'aether://settings?section=sync',
      category: cmdCat,
      icon: <RefreshCw className="w-4 h-4 text-tonal-teal" />,
      run: () => openInternalPage('settings?section=sync'),
    },
    {
      id: 'cmd-zen-mode',
      label: zenMode ? t('zen.exit') : t('zen.enter'),
      category: cmdCat,
      shortcut: sc('ui.toggle-zen-mode'),
      icon: <Maximize2 className="w-4 h-4 text-[var(--aether-info-fg)]" />,
      run: () => setZenMode(!zenMode),
    },
    {
      id: 'cmd-visual-switcher',
      label: t('switcher.title'),
      category: cmdCat,
      shortcut: sc('tab.visual-switcher'),
      icon: <Layers className="w-4 h-4 text-accent" />,
      run: () => setVisualSwitcherOpen(true),
    },
    {
      id: 'cmd-boost',
      label: t('boost.title'),
      category: cmdCat,
      icon: <Wand2 className="w-4 h-4 text-accent" />,
      run: () => setActivePopover('boost'),
    },
    {
      id: 'cmd-qr-share',
      label: t('qr.title'),
      category: cmdCat,
      icon: <QrCode className="w-4 h-4" />,
      run: () => setQrModalOpen(true),
    },
    {
      id: 'cmd-focus-timer',
      label: t('timer.title'),
      category: cmdCat,
      icon: <Timer className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
      run: () => setActivePopover('focus-timer'),
    },
    {
      id: 'cmd-saved-sessions',
      label: `${t('sessions.title')} / ${t('workspace.title')}`,
      category: cmdCat,
      icon: <Layers className="w-4 h-4 text-[var(--aether-success-fg)]" />,
      run: () => setActivePopover('workspace'),
    },
    {
      id: 'cmd-tab-search',
      label: t('tabs.searchTabs'),
      category: cmdCat,
      shortcut: sc('tab.search'),
      icon: <Search className="w-4 h-4 text-accent" />,
      run: () => setActivePopover('tab-search'),
    },
    ...(activeTab && isWebPage
      ? [
          {
            id: 'cmd-pip',
            label: t('menu.pip'),
            category: cmdCat,
            icon: <PictureInPicture2 className="w-4 h-4" />,
            run: async () => {
              if (!activeTabId) return;
              const res = await api.tabs.togglePip(activeTabId);
              showToast(
                res.ok ? t('menu.pip') : res.error || t('common.actionFailed'),
                res.ok ? 'info' : 'error'
              );
            },
          },
          {
            id: 'cmd-save-pdf',
            label: t('menu.savePdf'),
            category: cmdCat,
            icon: <FileDown className="w-4 h-4" />,
            run: async () => {
              if (!activeTabId) return;
              const res = await api.tabs.printToPdf(activeTabId);
              showToast(
                res.ok
                  ? res.path
                    ? `PDF: ${res.path}`
                    : t('menu.savePdf')
                  : t('common.actionFailed'),
                res.ok ? 'success' : 'error'
              );
            },
          },
          {
            id: 'cmd-translate-open',
            label: t('translate.openTranslator'),
            category: cmdCat,
            icon: <Languages className="w-4 h-4 text-tonal-teal" />,
            run: () => setActivePopover('translate'),
          },
          ...(isTranslatableWebUrl(activeTab.url)
            ? [
                {
                  id: 'cmd-translate',
                  label: `${t('menu.translatePage')} (${loadPreferredTranslateLang(lang).toUpperCase()})`,
                  category: cmdCat,
                  icon: <Languages className="w-4 h-4" />,
                  run: async () => {
                    if (!activeTabId) return;
                    const target = loadPreferredTranslateLang(lang);
                    try {
                      const res = await api.tabs.translateInPlace(activeTabId, target);
                      if (!res || res.ok === false || res.status === 'error') {
                        showToast(formatTranslateError(res?.errorCode, res?.error, t), 'error');
                        return;
                      }
                      showToast(
                        t('ctx.translatePageTo', {
                          lang: getTranslateLanguageDisplayName(target),
                        }),
                        'success'
                      );
                    } catch (err) {
                      showToast(
                        formatTranslateError(
                          'unknown',
                          err instanceof Error ? err.message : undefined,
                          t
                        ),
                        'error'
                      );
                    }
                  },
                },
                {
                  id: 'cmd-translate-bilingual',
                  label: `${t('menu.translatePage')}: ${t('translate.modeBilingual')}`,
                  category: cmdCat,
                  icon: <Languages className="w-4 h-4 text-accent" />,
                  run: async () => {
                    if (!activeTabId) return;
                    const target = loadPreferredTranslateLang(lang);
                    try {
                      const res = api.tabs.translateSetMode
                        ? await api.tabs.translateSetMode(activeTabId, 'bilingual')
                        : await api.tabs.translateInPlace(activeTabId, target, {
                            mode: 'bilingual',
                          });
                      if (!res || res.ok === false || res.status === 'error') {
                        const fallback = await api.tabs.translateInPlace(activeTabId, target, {
                          mode: 'bilingual',
                        });
                        if (!fallback || fallback.ok === false || fallback.status === 'error') {
                          showToast(
                            formatTranslateError(fallback?.errorCode, fallback?.error, t),
                            'error'
                          );
                          return;
                        }
                      }
                      showToast(t('translate.modeBilingual'), 'success');
                    } catch (err) {
                      showToast(
                        formatTranslateError(
                          'unknown',
                          err instanceof Error ? err.message : undefined,
                          t
                        ),
                        'error'
                      );
                    }
                  },
                },
                {
                  id: 'cmd-translate-restore',
                  label: t('translate.showOriginal'),
                  category: cmdCat,
                  icon: <RotateCcw className="w-4 h-4" />,
                  run: async () => {
                    if (!activeTabId) return;
                    try {
                      const res = await api.tabs.translateRestore(activeTabId);
                      if (res && res.ok === false) {
                        showToast(formatTranslateError(res.errorCode, res.error, t), 'error');
                        return;
                      }
                      showToast(t('translate.showOriginal'), 'info');
                    } catch (err) {
                      showToast(
                        formatTranslateError(
                          'unknown',
                          err instanceof Error ? err.message : undefined,
                          t
                        ),
                        'error'
                      );
                    }
                  },
                },
              ]
            : []),
        ]
      : []),
    {
      id: 'cmd-save-reading',
      label: t('toolbar.saveReadingList'),
      category: cmdCat,
      icon: <BookMarked className="w-4 h-4 text-accent" />,
      run: async () => {
        if (!activeTab || !isWebPage) return;
        await api.readingList.add({
          url: activeTab.url,
          title: activeTab.title || activeTab.url,
          favicon: activeTab.favicon,
        });
        window.dispatchEvent(new CustomEvent('aether:reading-list-updated'));
        showToast(t('toolbar.saveReadingList'), 'success');
      },
    },
    {
      id: 'cmd-quick-notes',
      label: t('menu.quickNotes'),
      category: cmdCat,
      icon: <StickyNote className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
      run: () => setSidebarPanel('notes'),
    },
    {
      id: 'cmd-clear-data',
      label: t('menu.clearData'),
      category: cmdCat,
      shortcut: sc('privacy.clear-data'),
      icon: <Trash2 className="w-4 h-4 text-[var(--aether-danger-fg)]" />,
      run: () => setClearDataModalOpen(true),
    },
    {
      id: 'cmd-panic-burn',
      label: t('panic.title'),
      subtitle: t('panic.confirmDesc'),
      category: cmdCat,
      icon: <Flame className="w-4 h-4 text-[var(--aether-danger-fg)]" />,
      run: () => setActivePopover('shield'),
    },
    {
      id: 'cmd-devtools',
      label: t('menu.devTools'),
      category: cmdCat,
      shortcut: sc('tools.devTools'),
      icon: <Terminal className="w-4 h-4" />,
      run: () => activeTabId && api.tabs.toggleDevTools(activeTabId),
    },
    {
      id: 'cmd-eco-ultra',
      label: `${t('eco.title')}: ${t('eco.ultraEco')}`,
      category: cmdCat,
      icon: <Leaf className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
      run: () => api.performance.setEcoMode('ultra-eco'),
    },
    {
      id: 'cmd-eco-perf',
      label: `${t('eco.title')}: ${t('eco.performance')}`,
      category: cmdCat,
      icon: <Leaf className="w-4 h-4 text-accent" />,
      run: () => api.performance.setEcoMode('performance'),
    },
    {
      id: 'cmd-high-contrast',
      label: t('settings.highContrast'),
      subtitle: settings.highContrast ? t('common.active') : t('common.disabled'),
      category: cmdCat,
      icon: <Contrast className="w-4 h-4 text-accent" />,
      run: () => api.settings.update({ highContrast: !settings.highContrast }),
    },
    {
      id: 'cmd-theme-schedule',
      label: t('settings.themeSchedule'),
      subtitle: settings.themeScheduleEnabled ? t('common.active') : t('common.disabled'),
      category: cmdCat,
      icon: <Sun className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
      run: () => api.settings.update({ themeScheduleEnabled: !settings.themeScheduleEnabled }),
    },
    ...THEME_DEFINITIONS.map((def) => ({
      id: `cmd-theme-${def.id}`,
      label: `${t('settings.theme')}: ${t(def.labelKey)}`,
      category: cmdCat,
      icon: <Palette className="w-4 h-4 text-accent" />,
      run: () => api.settings.update({ theme: def.id }),
    })),
  ];
}
