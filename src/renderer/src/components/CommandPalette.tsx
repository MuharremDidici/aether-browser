import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  AppWindow,
  Bookmark as BookmarkIcon,
  BookMarked,
  BookOpen,
  Bot,
  Camera,
  Columns2,
  Contrast,
  Download,
  Eraser,
  Eye,
  EyeOff,
  FileDown,
  Flame,
  Globe,
  GlobeLock,
  Headphones,
  History,
  KeyRound,
  Languages,
  Layers,
  LayoutGrid,
  Leaf,
  Lock,
  Maximize2,
  Moon,
  Palette,
  PanelLeft,
  PictureInPicture2,
  Pin,
  Plus,
  QrCode,
  Search,
  Settings,
  Shield,
  SlidersHorizontal,
  StickyNote,
  Sun,
  Terminal,
  Timer,
  Trash2,
  VenetianMask,
  Wand2,
} from 'lucide-react';
import { BANG_DEFINITIONS, SEARCH_ENGINES } from '@shared/constants';
import { AetherMonogram } from './chrome/AetherMonogram';
import type { HistoryEntry, SplitLayoutPreset } from '@shared/types';
import {
  useApi,
  useBookmarks,
  useCapabilities,
  useOverlayCore,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { fuzzyMatch, isInternalUrl } from '../utils/format';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { resolveScheduledTheme, resolveThemePolarity, THEME_DEFINITIONS } from '../utils/theme';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { SiteFavicon } from './chrome/SiteFavicon';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';
import { setPrivatePendingAiPrompt } from '../utils/pendingAiPrompt';

type PaletteFilterKind = 'all' | 'ai' | 'tabs' | 'actions';
type PaletteScopePrefix = '>' | '@' | '#' | '!' | '/' | '?' | null;

function parsePaletteQuery(raw: string): { scope: PaletteScopePrefix; term: string } {
  const trimmed = raw.trimStart();
  const first = trimmed.charAt(0);
  if (first === '>' || first === '@' || first === '#' || first === '!' || first === '/' || first === '?') {
    return { scope: first, term: trimmed.slice(1).trim() };
  }
  return { scope: null, term: trimmed.trim() };
}

interface PaletteAction {
  id: string;
  label: string;
  subtitle?: string;
  category: string;
  kind?: Exclude<PaletteFilterKind, 'all'>;
  shortcut?: string;
  icon: React.ReactNode;
  run: () => unknown;
}

const PaletteFavicon: React.FC<{ src?: string; fallback: React.ReactNode }> = ({
  src,
  fallback,
}) => (
  <SiteFavicon
    src={src}
    className="w-4 h-4 rounded-sm object-contain"
    fallback={fallback}
  />
);

export const CommandPalette: React.FC = () => {
  const api = useApi();
  const capabilities = useCapabilities();
  const aiEnabled = capabilities.aiPosture !== 'pure';
  const { settings } = useSettingsCore();
  const {
    tabs,
    activeTab,
    activeTabId,
    workspaces,
    activeWorkspace,
    activeWorkspaceId,
    splitView,
    toggleReaderMode,
    openInternalPage,
  } = useTabsCore();
  const { bookmarks } = useBookmarks();
  const {
    commandPaletteOpen,
    setCommandPaletteOpen,
    setActivePopover,
    setSidebarPanel,
    setClearDataModalOpen,
    zenMode,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    focusOmnibox,
    openGlance,
  } = useOverlayCore();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const [query, setQuery] = useState('');
  const [activeFilter, setActiveFilter] = useState<PaletteFilterKind>('all');
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [historyItems, setHistoryItems] = useState<HistoryEntry[]>([]);
  const dialogRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);

  useFocusTrap(commandPaletteOpen, dialogRef, {
    initialFocusRef: inputRef,
    onEscape: () => setCommandPaletteOpen(false),
  });

  const isPrivateContext = Boolean(activeWorkspace?.isPrivate || activeTab?.isPrivate);
  const isStrictContext = Boolean(activeWorkspace?.strictIsolation || isPrivateContext);
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? activeTabId);

  useEffect(() => {
    if (!commandPaletteOpen) {
      setQuery('');
      setActiveFilter('all');
      setSelectedIdx(0);
      return;
    }
    inputRef.current?.focus();
    if (isPrivateContext) {
      setHistoryItems([]);
      return;
    }
    const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
    api.history
      .query('', 25, wsFilter)
      .then(setHistoryItems)
      .catch(() => setHistoryItems([]));
  }, [commandPaletteOpen, api, isPrivateContext, activeWorkspace?.strictIsolation, activeWorkspaceId]);

  const effectiveTheme = settings.themeScheduleEnabled
    ? resolveScheduledTheme(settings)
    : settings.theme;
  const isDarkPolarity = resolveThemePolarity(effectiveTheme) === 'dark';

  const effectiveFilter: PaletteFilterKind =
    !aiEnabled && activeFilter === 'ai' ? 'all' : activeFilter;

  const { scope: activeScope, term: scopeTerm } = useMemo(
    () => parsePaletteQuery(query),
    [query]
  );

  const allActions = useMemo<PaletteAction[]>(() => {
    const cmdCat = t('menu.commandPalette');
    const aiCat = t('palette.sectionAi');
    const workspaceMap = new Map(workspaces.map((w) => [w.id, w]));
    const visibleTabs = tabs.filter((tab) => {
      if (tab.isPrivate && !isStrictContext && tab.workspaceId !== activeWorkspaceId) return false;
      if (isStrictContext && tab.workspaceId !== activeWorkspaceId) return false;
      const tabWs = workspaceMap.get(tab.workspaceId);
      if ((tabWs?.strictIsolation || tabWs?.isPrivate) && tab.workspaceId !== activeWorkspaceId) {
        return false;
      }
      return true;
    });

    const splitLeftTab = splitViewShowing
      ? tabs.find((x) => x.id === splitView.leftTabId)
      : undefined;
    const splitRightTab = splitViewShowing
      ? tabs.find((x) => x.id === splitView.rightTabId)
      : undefined;

    const aiContextualActions: PaletteAction[] = !aiEnabled
      ? []
      : [
          ...(activeTab && !isInternalUrl(activeTab.url)
            ? [
                {
                  id: 'cmd-ai-summarize-3',
                  label: t('palette.aiSummarize3'),
                  subtitle: t('palette.aiSummarize3Subtitle'),
                  category: aiCat,
                  kind: 'ai' as const,
                  icon: <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
                  run: () => {
                    setPrivatePendingAiPrompt(t('palette.aiSummarize3'), activeTab.id);
                    setSidebarPanel('ai');
                  },
                },
              ]
            : []),
          ...(splitLeftTab && splitRightTab
            ? [
                {
                  id: 'cmd-ai-synthesize-split',
                  label: t('palette.aiSynthesizeSplit'),
                  subtitle: t('palette.aiSynthesizeSplitSubtitle'),
                  category: aiCat,
                  kind: 'ai' as const,
                  icon: <Columns2 className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
                  run: () => {
                    const prompt = t('split.synthesizePrompt', {
                      leftTitle: splitLeftTab.title || splitLeftTab.url,
                      leftUrl: splitLeftTab.url,
                      rightTitle: splitRightTab.title || splitRightTab.url,
                      rightUrl: splitRightTab.url,
                    });
                    setPrivatePendingAiPrompt(prompt, activeTab?.id ?? null);
                    setSidebarPanel('ai');
                  },
                },
              ]
            : []),
          ...(visibleTabs.length > 0
            ? [
                {
                  id: 'cmd-ai-synthesize-tabs',
                  label: t('palette.aiSynthesizeTabs'),
                  subtitle: t('palette.aiSynthesizeTabsSubtitle'),
                  category: aiCat,
                  kind: 'ai' as const,
                  icon: <Bot className="w-4 h-4 text-accent" />,
                  run: () => {
                    const tabList = visibleTabs
                      .slice(0, 6)
                      .map((item) => `- ${item.title || item.url}`)
                      .join('\n');
                    setPrivatePendingAiPrompt(
                      `${t('palette.aiSynthesizeTabs')}:\n${tabList}`,
                      activeTab?.id ?? null
                    );
                    setSidebarPanel('ai');
                  },
                },
              ]
            : []),
          {
            id: 'cmd-ai-assistant',
            label: t('ai.title'),
            subtitle: t('ai.summarizePage'),
            category: aiCat,
            kind: 'ai',
            icon: <Bot className="w-4 h-4 text-accent" />,
            run: () => setSidebarPanel('ai'),
          },
        ];

    const cmds: PaletteAction[] = [
      {
        id: 'cmd-control-center',
        label: t('controlCenter.title'),
        subtitle: t('controlCenter.subtitle'),
        category: cmdCat,
        kind: 'actions',
        icon: <SlidersHorizontal className="w-4 h-4 text-accent" />,
        run: () => {
          setControlCenterAnchorSource(null);
          setActivePopover('control-center');
        },
      },
      {
        id: 'cmd-toggle-theme',
        label: `${t('controlCenter.themeLabel')}: ${
          isDarkPolarity ? t('controlCenter.themeLight') : t('controlCenter.themeDark')
        }`,
        category: cmdCat,
        icon: isDarkPolarity ? (
          <Sun className="w-4 h-4 text-[var(--aether-warning-fg)]" />
        ) : (
          <Moon className="w-4 h-4 text-accent" />
        ),
        run: () =>
          api.settings.update({
            theme: isDarkPolarity ? 'light' : 'dark',
            themeScheduleEnabled: false,
          }),
      },
      {
        id: 'cmd-new-tab',
        label: t('tabs.newTab'),
        category: cmdCat,
        shortcut: 'Ctrl+T',
        icon: <Plus className="w-4 h-4" />,
        run: async () => {
          await api.tabs.create({ activate: true });
          focusOmnibox();
        },
      },
      {
        id: 'cmd-new-window',
        label: t('menu.newWindow'),
        category: cmdCat,
        shortcut: 'Ctrl+N',
        icon: <AppWindow className="w-4 h-4" />,
        run: () => api.window.newWindow(),
      },
      {
        id: 'cmd-private-window',
        label: t('private.newWindow'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+N',
        icon: <VenetianMask className="w-4 h-4 text-[var(--aether-private-fg)]" />,
        run: () => api.window.newWindow({ isPrivate: true }),
      },
      {
        id: 'cmd-private-tab',
        label: t('private.newPrivateTab'),
        category: cmdCat,
        icon: <EyeOff className="w-4 h-4 text-[var(--aether-private-fg)]" />,
        run: async () => {
          await api.tabs.create({ isPrivate: true, activate: true });
          focusOmnibox();
        },
      },
      {
        id: 'cmd-media-hub',
        label: t('media.title'),
        category: cmdCat,
        icon: <Headphones className="w-4 h-4 text-[var(--aether-success-fg)]" />,
        run: () => setActivePopover('media'),
      },
      {
        id: 'cmd-screenshot',
        label: t('screenshot.title'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+S',
        icon: <Camera className="w-4 h-4 text-[var(--aether-info-fg)]" />,
        run: () => setActivePopover('screenshot'),
      },
      {
        id: 'cmd-shield-popover',
        label: t('shield.title'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+U',
        icon: <Shield className="w-4 h-4 text-[var(--aether-success-fg)]" />,
        run: () => setActivePopover('shield'),
      },
      {
        id: 'cmd-tunnel-popover',
        label: t('tunnel.title'),
        subtitle: t('tunnel.subtitle'),
        category: cmdCat,
        icon: <GlobeLock className="w-4 h-4 text-accent" />,
        run: () => setActivePopover('tunnel'),
      },
      {
        id: 'cmd-trim-memory',
        label: t('limiter.trimMemory'),
        subtitle: t('limiter.subtitle'),
        category: cmdCat,
        icon: <Eraser className="w-4 h-4 text-[var(--aether-success-fg)]" />,
        run: async () => {
          const res = await api.performance.trimMemory();
          showToast(t('limiter.memoryTrimmed', { mb: Math.round(res?.freedMB ?? 0) }), 'success');
        },
      },
      {
        id: 'cmd-hibernate-all',
        label: t('eco.hibernateNow'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+E',
        icon: <Moon className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
        run: async () => {
          const count = await api.tabs.hibernateInactive();
          showToast(count > 0 ? `${count} ${t('tabs.hibernated')}` : t('eco.hibernateNow'), 'success');
        },
      },
      {
        id: 'cmd-shell-island',
        label: `${t('shell.title')}: ${t('shell.island')}`,
        category: cmdCat,
        icon: <LayoutGrid className="w-4 h-4 text-accent" />,
        run: () => api.settings.update({ chromeStyle: 'island', tabLayout: 'horizontal' }),
      },
      {
        id: 'cmd-shell-spatial',
        label: `${t('shell.title')}: ${t('shell.spatial')}`,
        category: cmdCat,
        icon: <LayoutGrid className="w-4 h-4 text-accent" />,
        run: () => api.settings.update({ chromeStyle: 'spatial', tabLayout: 'vertical' }),
      },
      {
        id: 'cmd-shell-classic',
        label: `${t('shell.title')}: ${t('shell.classic')}`,
        category: cmdCat,
        icon: <LayoutGrid className="w-4 h-4 text-accent" />,
        run: () => api.settings.update({ chromeStyle: 'classic', tabLayout: 'horizontal' }),
      },
      {
        id: 'cmd-framed-canvas',
        label: t('shell.framedCanvas'),
        subtitle: (settings.framedCanvas ?? true) ? t('common.active') : t('common.disabled'),
        category: cmdCat,
        icon: <LayoutGrid className="w-4 h-4 text-accent" />,
        run: () => api.settings.update({ framedCanvas: !(settings.framedCanvas ?? true) }),
      },
      {
        id: 'cmd-toggle-vertical',
        label:
          settings.tabLayout === 'vertical'
            ? t('toolbar.horizontalTabs')
            : t('toolbar.verticalTabs'),
        category: cmdCat,
        shortcut: 'Alt+Shift+V',
        icon: <PanelLeft className="w-4 h-4" />,
        run: () => {
          const nextVertical = settings.tabLayout !== 'vertical';
          return api.settings.update({
            tabLayout: nextVertical ? 'vertical' : 'horizontal',
            chromeStyle: nextVertical ? 'spatial' : 'island',
          });
        },
      },
      {
        id: 'cmd-split-view',
        label: splitViewShowing ? t('split.exit') : t('toolbar.splitView'),
        category: cmdCat,
        shortcut: 'Ctrl+\\',
        icon: <Columns2 className="w-4 h-4" />,
        run: () => (splitViewShowing ? api.splitView.disable() : api.splitView.enable(activeTab?.id)),
      },
      {
        id: 'cmd-split-cycle-layout',
        label: t('split.cycleLayout'),
        category: cmdCat,
        shortcut: 'Ctrl+Alt+\\',
        icon: <LayoutGrid className="w-4 h-4 text-accent" />,
        run: () => {
          const presets: SplitLayoutPreset[] =
            (capabilities.splitMaxPanes ?? 2) >= 4
              ? ['cols-2', 'rows-2', 'cols-3', 'rows-3', 'main-left-3', 'main-top-3', 'grid-4']
              : ['cols-2', 'rows-2'];
          const current = splitView.layout ?? 'cols-2';
          const next = presets[(presets.indexOf(current) + 1) % presets.length] ?? 'cols-2';
          return api.splitView.setLayout?.(next);
        },
      },
      ...(capabilities.glanceEnabled && activeTab && !isInternalUrl(activeTab.url)
        ? [
            {
              id: 'cmd-glance-active',
              label: t('glance.title'),
              subtitle: activeTab.url,
              category: cmdCat,
              shortcut: 'Alt+G',
              icon: <Eye className="w-4 h-4 text-[var(--aether-tonal-teal)]" />,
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
              shortcut: 'Alt+Shift+P',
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
        shortcut: 'Alt+S',
        icon: <PanelLeft className="w-4 h-4" />,
        run: () => api.settings.update({ sidebarAutoHide: !settings.sidebarAutoHide }),
      },
      ...(activeWorkspace
        ? [
            {
              id: 'cmd-workspace-lock',
              label: t('settings.scWorkspaceLock'),
              category: cmdCat,
              shortcut: 'Alt+L',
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
        shortcut: 'Ctrl+Alt+R',
        icon: <BookOpen className="w-4 h-4" />,
        run: () => toggleReaderMode(),
      },
      {
        id: 'cmd-bookmarks-bar',
        label: settings.showBookmarksBar ? t('menu.hideBookmarksBar') : t('menu.showBookmarksBar'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+B',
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
      {
        id: 'cmd-bookmarks',
        label: t('bookmarks.title'),
        subtitle: 'aether://bookmarks',
        category: cmdCat,
        icon: <BookmarkIcon className="w-4 h-4" />,
        run: () => openInternalPage('bookmarks'),
      },
      {
        id: 'cmd-history',
        label: t('history.title'),
        subtitle: 'aether://history',
        category: cmdCat,
        shortcut: 'Ctrl+H',
        icon: <History className="w-4 h-4" />,
        run: () => openInternalPage('history'),
      },
      {
        id: 'cmd-downloads',
        label: t('downloads.title'),
        subtitle: 'aether://downloads',
        category: cmdCat,
        shortcut: 'Ctrl+J',
        icon: <Download className="w-4 h-4" />,
        run: () => openInternalPage('downloads'),
      },
      {
        id: 'cmd-settings',
        label: t('settings.title'),
        subtitle: 'aether://settings',
        category: cmdCat,
        shortcut: 'Ctrl+,',
        icon: <Settings className="w-4 h-4" />,
        run: () => openInternalPage('settings'),
      },
      {
        id: 'cmd-zen-mode',
        label: zenMode ? t('zen.exit') : t('zen.enter'),
        category: cmdCat,
        shortcut: 'Alt+Z',
        icon: <Maximize2 className="w-4 h-4 text-[var(--aether-info-fg)]" />,
        run: () => setZenMode(!zenMode),
      },
      {
        id: 'cmd-visual-switcher',
        label: t('switcher.title'),
        category: cmdCat,
        shortcut: 'Ctrl+Shift+Y',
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
        shortcut: 'Ctrl+Shift+A',
        icon: <Search className="w-4 h-4 text-accent" />,
        run: () => setActivePopover('tab-search'),
      },
      ...(activeTab && !isInternalUrl(activeTab.url)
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
              id: 'cmd-translate',
              label: `${t('menu.translatePage')} (${lang.toUpperCase()})`,
              category: cmdCat,
              icon: <Languages className="w-4 h-4" />,
              run: async () => {
                if (!activeTabId) return;
                const res = await api.tabs.translateInPlace(activeTabId, lang);
                showToast(
                  res.ok
                    ? `${t('menu.translatePage')} (${lang.toUpperCase()})`
                    : t('common.actionFailed'),
                  res.ok ? 'success' : 'error'
                );
              },
            },
          ]
        : []),
      {
        id: 'cmd-save-reading',
        label: t('toolbar.saveReadingList'),
        category: cmdCat,
        icon: <BookMarked className="w-4 h-4 text-accent" />,
        run: async () => {
          if (!activeTab || isInternalUrl(activeTab.url)) return;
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
        shortcut: 'Ctrl+Shift+Del',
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
        shortcut: 'F12',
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

    const tabActions: PaletteAction[] = visibleTabs.map((tab) => ({
      id: `tab-${tab.id}`,
      label: tab.title || tab.url,
      subtitle: tab.isHibernated ? `${t('tabs.hibernated')} • ${tab.url}` : tab.url,
      category: t('tabs.openTabs'),
      kind: 'tabs',
      icon: tab.isHibernated ? (
        <Moon className="w-4 h-4 text-[var(--aether-warning-fg)]" />
      ) : (
        <PaletteFavicon
          src={tab.favicon}
          fallback={
            isInternalUrl(tab.url) ? (
              <AetherMonogram size={16} className="text-accent" />
            ) : (
              <Globe className="w-4 h-4 text-accent" />
            )
          }
        />
      ),
      run: async () => {
        try {
          if (tab.workspaceId && tab.workspaceId !== activeWorkspaceId) {
            await api.workspaces.switch(tab.workspaceId);
          }
          await api.tabs.activate(tab.id);
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
    }));

    const spaceActions: PaletteAction[] = workspaces.map((ws) => ({
      id: `ws-${ws.id}`,
      label: ws.name,
      subtitle: t('workspace.title'),
      category: t('workspace.title'),
      kind: 'tabs',
      icon: <Layers className="w-4 h-4 text-accent" />,
      run: () => api.workspaces.switch(ws.id),
    }));

    return [...aiContextualActions, ...cmds, ...tabActions, ...spaceActions];
  }, [
    api,
    aiEnabled,
    capabilities.glanceEnabled,
    capabilities.splitMaxPanes,
    tabs,
    workspaces,
    activeTab,
    activeTabId,
    activeWorkspace,
    activeWorkspaceId,
    isStrictContext,
    settings.tabLayout,
    settings.chromeStyle,
    settings.framedCanvas,
    settings.showBookmarksBar,
    settings.sidebarAutoHide,
    settings.theme,
    settings.highContrast,
    settings.themeScheduleEnabled,
    isDarkPolarity,
    splitViewShowing,
    splitView.layout,
    splitView.leftTabId,
    splitView.rightTabId,
    zenMode,
    lang,
    t,
    toggleReaderMode,
    openInternalPage,
    setActivePopover,
    setSidebarPanel,
    setClearDataModalOpen,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    focusOmnibox,
    openGlance,
    showToast,
  ]);

  const actions = useMemo<PaletteAction[]>(() => {
    const trimmed = scopeTerm;

    const toBookmarkAction = (b: (typeof bookmarks)[number]): PaletteAction => ({
      id: `bm-${b.id}`,
      label: b.title,
      subtitle: b.url,
      category: t('bookmarks.title'),
      icon: (
        <PaletteFavicon
          src={b.favicon}
          fallback={<BookmarkIcon className="w-4 h-4 text-[var(--aether-warning-fg)]" />}
        />
      ),
      run: () =>
        activeTabId
          ? api.tabs.navigate(activeTabId, b.url)
          : api.tabs.create({ url: b.url, activate: true }),
    });

    const toHistoryAction = (h: HistoryEntry): PaletteAction => ({
      id: `hist-${h.id}`,
      label: h.title || h.url,
      subtitle: h.url,
      category: t('history.title'),
      icon: (
        <PaletteFavicon
          src={h.favicon}
          fallback={<History className="w-4 h-4 text-chrome-muted" />}
        />
      ),
      run: () =>
        activeTabId
          ? api.tabs.navigate(activeTabId, h.url)
          : api.tabs.create({ url: h.url, activate: true }),
    });

    if (activeScope === '!') {
      const spaceIdx = trimmed.indexOf(' ');
      const bangToken =
        spaceIdx === -1 ? `!${trimmed}` : `!${trimmed.slice(0, spaceIdx)}`;
      const bangQuery = spaceIdx === -1 ? '' : trimmed.slice(spaceIdx + 1).trim();
      const matchedBangs = BANG_DEFINITIONS.filter(
        (b) =>
          !trimmed ||
          b.bang.toLowerCase().startsWith(bangToken.toLowerCase()) ||
          b.name.toLowerCase().includes(trimmed.toLowerCase())
      );
      const bangActions: PaletteAction[] = matchedBangs.map((b) => {
        const searchQuery = bangQuery || trimmed;
        const targetUrl = b.urlTemplate.replace('{query}', encodeURIComponent(searchQuery));
        return {
          id: `bang-${b.bang}`,
          label: searchQuery ? `${b.name}: ${searchQuery}` : `${b.bang} · ${b.name}`,
          subtitle: targetUrl,
          category: 'Bang Search',
          kind: 'actions',
          icon: <Search className="w-4 h-4 text-accent" />,
          run: () =>
            activeTabId
              ? api.tabs.navigate(activeTabId, targetUrl)
              : api.tabs.create({ url: targetUrl, activate: true }),
        };
      });
      if (bangActions.length === 0 && trimmed) {
        const defaultEngine =
          SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ?? SEARCH_ENGINES[0];
        if (defaultEngine) {
          const url = defaultEngine.searchUrl.replace('{query}', encodeURIComponent(trimmed));
          return [
            {
              id: 'bang-fallback-search',
              label: `${defaultEngine.name}: ${trimmed}`,
              subtitle: url,
              category: 'Search',
              kind: 'actions',
              icon: <Search className="w-4 h-4 text-accent" />,
              run: () =>
                activeTabId
                  ? api.tabs.navigate(activeTabId, url)
                  : api.tabs.create({ url, activate: true }),
            },
          ];
        }
      }
      return bangActions.slice(0, 14);
    }

    if (activeScope === '#') {
      const bmList = !trimmed
        ? bookmarks.slice(0, 14).map(toBookmarkAction)
        : bookmarks
            .map((b) => ({
              b,
              score: Math.max(fuzzyMatch(trimmed, b.title), fuzzyMatch(trimmed, b.url) * 0.8),
            }))
            .filter((x) => x.score > 0)
            .sort((a, b) => b.score - a.score)
            .slice(0, 14)
            .map((x) => toBookmarkAction(x.b));
      return bmList;
    }

    if (activeScope === '/') {
      const histList = !trimmed
        ? historyItems.slice(0, 14).map(toHistoryAction)
        : historyItems
            .map((h) => ({
              h,
              score: Math.max(
                fuzzyMatch(trimmed, h.title || h.url),
                fuzzyMatch(trimmed, h.url) * 0.8
              ),
            }))
            .filter((x) => x.score > 0)
            .sort((a, b) => b.score - a.score)
            .slice(0, 14)
            .map((x) => toHistoryAction(x.h));
      return histList;
    }

    if (activeScope === '@') {
      const tabAndSpaceBase = allActions.filter((item) => item.kind === 'tabs');
      if (!trimmed) return tabAndSpaceBase.slice(0, 14);
      return tabAndSpaceBase
        .map((item) => ({
          item,
          score: Math.max(
            fuzzyMatch(trimmed, item.label),
            item.subtitle ? fuzzyMatch(trimmed, item.subtitle) * 0.8 : 0
          ),
        }))
        .filter((x) => x.score > 0)
        .sort((a, b) => b.score - a.score)
        .slice(0, 14)
        .map((x) => x.item);
    }

    if (activeScope === '>') {
      const cmdBase = allActions.filter((item) => (item.kind ?? 'actions') === 'actions');
      if (!trimmed) return cmdBase.slice(0, 14);
      return cmdBase
        .map((item) => ({
          item,
          score: Math.max(
            fuzzyMatch(trimmed, item.label),
            item.subtitle ? fuzzyMatch(trimmed, item.subtitle) * 0.8 : 0
          ),
        }))
        .filter((x) => x.score > 0)
        .sort((a, b) => b.score - a.score)
        .slice(0, 14)
        .map((x) => x.item);
    }

    if (activeScope === '?') {
      if (!aiEnabled) {
        return [];
      }
      const aiBase = allActions.filter((item) => item.kind === 'ai');
      if (!trimmed) return aiBase.slice(0, 14);
      const askAction: PaletteAction = {
        id: 'cmd-ai-ask-custom',
        label: `${t('ai.title')}: ${trimmed}`,
        subtitle: t('palette.sectionAi'),
        category: t('palette.sectionAi'),
        kind: 'ai',
        icon: <Bot className="w-4 h-4 text-accent" />,
        run: () => {
          setPrivatePendingAiPrompt(trimmed, activeTab?.id ?? null);
          setSidebarPanel('ai');
        },
      };
      const matchedAi = aiBase
        .map((item) => ({
          item,
          score: Math.max(
            fuzzyMatch(trimmed, item.label),
            item.subtitle ? fuzzyMatch(trimmed, item.subtitle) * 0.8 : 0
          ),
        }))
        .filter((x) => x.score > 0)
        .sort((a, b) => b.score - a.score)
        .map((x) => x.item);
      return [askAction, ...matchedAi].slice(0, 14);
    }

    const filteredBase =
      effectiveFilter === 'all'
        ? allActions
        : allActions.filter((item) => (item.kind ?? 'actions') === effectiveFilter);
    const includeBookmarksHistory = effectiveFilter === 'all' || effectiveFilter === 'actions';

    if (!trimmed) {
      return [
        ...filteredBase,
        ...(includeBookmarksHistory ? bookmarks.slice(0, 30).map(toBookmarkAction) : []),
        ...(includeBookmarksHistory ? historyItems.slice(0, 20).map(toHistoryAction) : []),
      ].slice(0, 14);
    }

    const scoredBase = filteredBase
      .map((item) => ({
        item,
        score: Math.max(
          fuzzyMatch(trimmed, item.label),
          item.subtitle ? fuzzyMatch(trimmed, item.subtitle) * 0.8 : 0
        ),
      }))
      .filter((x) => x.score > 0);

    const scoredBookmarks = includeBookmarksHistory
      ? bookmarks
          .map((b) => ({
            b,
            score: Math.max(fuzzyMatch(trimmed, b.title), fuzzyMatch(trimmed, b.url) * 0.8),
          }))
          .filter((x) => x.score > 0)
          .sort((a, b) => b.score - a.score)
          .slice(0, 30)
          .map((x) => ({ item: toBookmarkAction(x.b), score: x.score }))
      : [];

    const scoredHistory = includeBookmarksHistory
      ? historyItems
          .map((h) => ({
            h,
            score: Math.max(
              fuzzyMatch(trimmed, h.title || h.url),
              fuzzyMatch(trimmed, h.url) * 0.8
            ),
          }))
          .filter((x) => x.score > 0)
          .sort((a, b) => b.score - a.score)
          .slice(0, 20)
          .map((x) => ({ item: toHistoryAction(x.h), score: x.score }))
      : [];

    return [...scoredBase, ...scoredBookmarks, ...scoredHistory]
      .sort((a, b) => b.score - a.score)
      .slice(0, 14)
      .map((x) => x.item);
  }, [
    allActions,
    bookmarks,
    historyItems,
    scopeTerm,
    activeScope,
    effectiveFilter,
    activeTabId,
    activeTab?.id,
    aiEnabled,
    settings.defaultSearchEngineId,
    setSidebarPanel,
    api,
    t,
  ]);

  useEffect(() => {
    setSelectedIdx(0);
  }, [query, activeFilter, actions.length]);

  useEffect(() => {
    if (!commandPaletteOpen) return;
    itemRefs.current[selectedIdx]?.scrollIntoView({ block: 'nearest' });
  }, [commandPaletteOpen, selectedIdx]);

  if (!commandPaletteOpen) return null;

  const execute = async (action: PaletteAction) => {
    setCommandPaletteOpen(false);
    try {
      await action.run();
    } catch (err) {
      console.warn('[CommandPalette] Action failed:', action.id, err);
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const modalNode = (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-[10vh] bg-black/45"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setCommandPaletteOpen(false);
      }}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('menu.commandPalette')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover aether-glass-popover aether-pop-in w-full max-w-xl mx-4 rounded-2xl bg-chrome-surface border border-chrome-strong overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 px-4 h-[52px] border-b border-chrome">
          <Search className="w-4 h-4 text-accent shrink-0" />
          <input
            ref={inputRef}
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={actions.length > 0}
            aria-controls="aether-palette-listbox"
            aria-activedescendant={
              actions[selectedIdx] ? `aether-palette-opt-${selectedIdx}` : undefined
            }
            aria-label={t('menu.commandPalette')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setSelectedIdx((i) => Math.min(i + 1, Math.max(0, actions.length - 1)));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setSelectedIdx((i) => Math.max(i - 1, 0));
              } else if (e.key === 'Tab') {
                e.preventDefault();
                const order: PaletteFilterKind[] = aiEnabled
                  ? ['all', 'ai', 'tabs', 'actions']
                  : ['all', 'tabs', 'actions'];
                const next = order[(order.indexOf(effectiveFilter) + 1) % order.length] ?? 'all';
                setActiveFilter(next);
              } else if (e.key === 'Enter') {
                const selectedAction = actions[selectedIdx];
                if (selectedAction) {
                  e.preventDefault();
                  execute(selectedAction);
                }
              }
            }}
            placeholder={t('palette.placeholder')}
            className="flex-1 min-w-0 bg-transparent text-[14px] text-chrome outline-none placeholder:text-chrome-muted"
          />
          {activeScope && (
            <span
              data-palette-scope={activeScope}
              className="px-2 py-0.5 rounded-md bg-accent-soft text-accent font-mono text-[11px] font-semibold shrink-0"
            >
              {activeScope}
            </span>
          )}
          <kbd className="aether-kbd shrink-0">
            {typeof navigator !== 'undefined' && /mac/i.test(navigator.platform) ? '⌘K' : 'Ctrl+K'}
          </kbd>
        </div>

        {/* Category Filter Chips */}
        <div
          role="tablist"
          aria-label={t('menu.commandPalette')}
          className="flex items-center gap-1.5 px-3.5 py-2 border-b border-chrome bg-[var(--aether-tonal-surface)]/55 overflow-x-auto"
        >
          {(
            [
              { id: 'all', label: t('palette.filterAll') },
              ...(aiEnabled ? [{ id: 'ai', label: t('palette.filterAi') }] : []),
              { id: 'tabs', label: t('palette.filterTabs') },
              { id: 'actions', label: t('palette.filterActions') },
            ] as Array<{ id: PaletteFilterKind; label: string }>
          ).map((chip) => {
            const isChipActive = effectiveFilter === chip.id;
            return (
              <button
                key={chip.id}
                type="button"
                role="tab"
                aria-selected={isChipActive}
                onClick={() => {
                  setActiveFilter(chip.id);
                  inputRef.current?.focus();
                }}
                className={`px-2.5 py-1 rounded-full text-[11px] font-semibold transition-colors shrink-0 ${
                  isChipActive
                    ? 'bg-accent text-[var(--aether-accent-fg)]'
                    : 'bg-[var(--aether-tonal-surface-lowest)] text-chrome-secondary hover:text-chrome border border-chrome'
                }`}
              >
                {chip.label}
              </button>
            );
          })}
        </div>

        <div
          id="aether-palette-listbox"
          role="listbox"
          className="max-h-96 overflow-y-auto p-1.5 space-y-0.5 scroll-pb-2.5"
        >
          {actions.length === 0 ? (
            <div className="py-10 text-center text-chrome-muted text-[13px]">
              {t('palette.empty')}
            </div>
          ) : (
            actions.map((action, idx) => {
              const prevCategory = idx > 0 ? actions[idx - 1]?.category : undefined;
              const showSectionHeader = action.category && action.category !== prevCategory;
              return (
                <React.Fragment key={action.id}>
                  {showSectionHeader && (
                    <div className="px-3 pt-2 pb-1 text-[11px] font-semibold tracking-wider text-chrome-muted uppercase">
                      {action.category}
                    </div>
                  )}
                  <button
                    id={`aether-palette-opt-${idx}`}
                    ref={(el) => {
                      itemRefs.current[idx] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={idx === selectedIdx}
                    onClick={() => execute(action)}
                    onMouseEnter={() => setSelectedIdx(idx)}
                    className={`w-full flex items-center gap-3 px-3 py-2 rounded-xl text-left transition-colors ${
                      idx === selectedIdx
                        ? 'bg-accent-soft text-chrome'
                        : 'hover:bg-chrome-hover text-chrome'
                    }`}
                  >
                    <span
                      className={`w-7 h-7 rounded-lg flex items-center justify-center border shrink-0 ${
                        idx === selectedIdx
                          ? 'bg-chrome-surface border-accent/40 text-accent'
                          : 'bg-chrome-bg border-chrome text-chrome-secondary'
                      }`}
                    >
                      {action.icon}
                    </span>
                    <div className="flex-1 min-w-0">
                      <div className="text-[13px] font-medium truncate">{action.label}</div>
                      {action.subtitle && (
                        <div className="text-[11px] text-chrome-muted truncate">{action.subtitle}</div>
                      )}
                    </div>
                    {action.category && action.category !== t('menu.commandPalette') && (
                      <span className="text-[11px] px-2 py-0.5 rounded-full bg-chrome-elevated border border-chrome text-chrome-muted shrink-0">
                        {action.category}
                      </span>
                    )}
                    {action.shortcut && (
                      <kbd className="aether-kbd shrink-0">
                        {action.shortcut}
                      </kbd>
                    )}
                  </button>
                </React.Fragment>
              );
            })
          )}
        </div>

        {/* Keyboard Hint Footer */}
        <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-t border-chrome bg-[var(--aether-tonal-surface)]/45 text-[11px] text-chrome-muted">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1">
              <kbd className="aether-kbd">↑↓</kbd>
            </span>
            <span className="inline-flex items-center gap-1">
              <kbd className="aether-kbd">Tab</kbd>
              <span>{t('palette.footerCycleFilter')}</span>
            </span>
          </div>
          <span className="inline-flex items-center gap-1">
            <kbd className="aether-kbd">Esc</kbd>
          </span>
        </div>
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
