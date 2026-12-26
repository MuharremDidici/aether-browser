import {
  AppWindow,
  Bot,
  Camera,
  Columns2,
  Eraser,
  EyeOff,
  GlobeLock,
  Headphones,
  LayoutGrid,
  Moon,
  Plus,
  Shield,
  SlidersHorizontal,
  VenetianMask,
} from 'lucide-react';
import type { ShortcutActionId } from '@shared/shortcuts';
import type { AetherAPI } from '@shared/ipc';
import type {
  BrowserSettings,
  SidebarPanel,
  SplitViewState,
  Tab,
  Workspace,
} from '@shared/types';
import type { ActivePopover } from '../../store/types';
import { setControlCenterAnchorSource } from '../popovers/usePopoverAnchor';
import { handoffAiPrompt } from '../../utils/aiPromptHandoff';
import { buildNavigationPaletteActions } from './buildNavigationActions';
import type { PaletteAction } from './types';

interface BuildStaticActionsParams {
  api: AetherAPI;
  aiEnabled: boolean;
  isWebPage: boolean;
  glanceEnabled: boolean;
  splitMaxPanes: number;
  settings: BrowserSettings;
  activeTab: Tab | null;
  activeTabId: string | null;
  activeWorkspace: Workspace | null;
  visibleTabs: Tab[];
  splitViewShowing: boolean;
  splitView: SplitViewState;
  zenMode: boolean;
  lang: string;
  shortcuts: Record<ShortcutActionId, string>;
  t: (key: string, vars?: Record<string, string | number>) => string;
  toggleReaderMode: () => Promise<void>;
  openInternalPage: (page: string) => Promise<void>;
  setActivePopover: (p: ActivePopover) => void;
  setSidebarPanel: (p: SidebarPanel) => void;
  setClearDataModalOpen: (open: boolean) => void;
  setZenMode: (open: boolean) => void;
  setVisualSwitcherOpen: (open: boolean) => void;
  setQrModalOpen: (open: boolean) => void;
  focusOmnibox: () => void;
  openGlance?: (url: string, tabId?: string | null) => Promise<void> | void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  themeToggleAction: PaletteAction;
  toggleVerticalAction: PaletteAction;
}

export function buildStaticPaletteActions(p: BuildStaticActionsParams): PaletteAction[] {
  const {
    api,
    aiEnabled,
    isWebPage,
    glanceEnabled,
    splitMaxPanes,
    settings,
    activeTab,
    activeTabId,
    activeWorkspace,
    visibleTabs,
    splitViewShowing,
    splitView,
    zenMode,
    lang,
    shortcuts,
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
    themeToggleAction,
    toggleVerticalAction,
  } = p;

  const cmdCat = t('menu.commandPalette');
  const aiCat = t('palette.sectionAi');
  const isPrivateContext = Boolean(activeWorkspace?.isPrivate || activeTab?.isPrivate);
  const splitLeftTab = splitViewShowing
    ? visibleTabs.find((x) => x.id === splitView.leftTabId)
    : undefined;
  const splitRightTab = splitViewShowing
    ? visibleTabs.find((x) => x.id === splitView.rightTabId)
    : undefined;

  const aiContextualActions: PaletteAction[] = !aiEnabled
    ? []
    : [
        ...(activeTab && isWebPage
          ? [
              {
                id: 'cmd-ai-summarize-3',
                label: t('palette.aiSummarize3'),
                subtitle: t('palette.aiSummarize3Subtitle'),
                category: aiCat,
                kind: 'ai' as const,
                icon: <Bot className="w-4 h-4 text-tonal-teal" />,
                run: () => {
                  handoffAiPrompt({
                    prompt: t('palette.aiSummarize3'),
                    isPrivate: isPrivateContext,
                    submit: true,
                    tabId: activeTab.id,
                    includeContext: !isPrivateContext,
                    contextTabIds: isPrivateContext ? [] : [activeTab.id],
                    setSidebarPanel,
                  });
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
                icon: <Columns2 className="w-4 h-4 text-tonal-teal" />,
                run: () => {
                  const prompt = t('split.synthesizePrompt', {
                    leftTitle: splitLeftTab.title || splitLeftTab.url,
                    leftUrl: splitLeftTab.url,
                    rightTitle: splitRightTab.title || splitRightTab.url,
                    rightUrl: splitRightTab.url,
                  });
                  const splitIsPrivate =
                    isPrivateContext ||
                    Boolean(splitLeftTab.isPrivate || splitRightTab.isPrivate);
                  handoffAiPrompt({
                    prompt,
                    isPrivate: splitIsPrivate,
                    submit: true,
                    tabId: activeTab?.id ?? null,
                    includeContext: !splitIsPrivate,
                    contextTabIds: splitIsPrivate ? [] : [splitLeftTab.id, splitRightTab.id],
                    setSidebarPanel,
                  });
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
                  handoffAiPrompt({
                    prompt: `${t('palette.aiSynthesizeTabs')}:\n${tabList}`,
                    isPrivate: isPrivateContext,
                    submit: true,
                    tabId: activeTab?.id ?? null,
                    includeContext: false,
                    setSidebarPanel,
                  });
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

  const sc = (id: ShortcutActionId) => shortcuts[id] || undefined;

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
    themeToggleAction,
    {
      id: 'cmd-new-tab',
      label: t('tabs.newTab'),
      category: cmdCat,
      shortcut: sc('tab.new'),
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
      shortcut: sc('window.new'),
      icon: <AppWindow className="w-4 h-4" />,
      run: () => api.window.newWindow(),
    },
    {
      id: 'cmd-private-window',
      label: t('private.newWindow'),
      category: cmdCat,
      shortcut: sc('privacy.privateTab'),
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
      shortcut: sc('tools.screenshot'),
      icon: <Camera className="w-4 h-4 text-[var(--aether-info-fg)]" />,
      run: () => setActivePopover('screenshot'),
    },
    {
      id: 'cmd-shield-popover',
      label: t('shield.title'),
      category: cmdCat,
      shortcut: sc('privacy.shieldPanel'),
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
      shortcut: sc('tab.hibernateAll'),
      icon: <Moon className="w-4 h-4 text-[var(--aether-warning-fg)]" />,
      run: async () => {
        const count = await api.tabs.hibernateInactive();
        if (count > 0) {
          showToast(`${count} ${t('tabs.hibernated')}`, 'success');
        } else {
          showToast(t('tabs.noIdleTabsToSleep'), 'info');
        }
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
    toggleVerticalAction,
    ...buildNavigationPaletteActions({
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
    }),
  ];

  return [...aiContextualActions, ...cmds];
}
