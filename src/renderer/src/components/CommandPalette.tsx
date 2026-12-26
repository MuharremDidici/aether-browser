import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  Bot,
  Globe,
  History,
  Layers,
  Moon,
  PanelLeft,
  Search,
  Sun,
} from 'lucide-react';
import { BANG_DEFINITIONS, SEARCH_ENGINES } from '@shared/constants';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { HistoryEntry } from '@shared/types';
import { AetherMonogram } from './chrome/AetherMonogram';
import {
  useActiveTab,
  useApi,
  useBookmarks,
  useCapabilities,
  useModalOverlayState,
  useOverlayActions,
  useSettingsCore,
  useTabsActions,
  useTabsList,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import {
  isInternalUrl,
  fuzzyMatch,
} from '../utils/format';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { resolveScheduledTheme, resolveThemePolarity } from '../utils/theme';
import { FloatingLayerPortal } from './FloatingLayerPortal';
import { SiteFavicon } from './chrome/SiteFavicon';
import { handoffAiPrompt } from '../utils/aiPromptHandoff';
import { buildStaticPaletteActions } from './command-palette/buildActions';
import { PaletteResults } from './command-palette/PaletteResults';
import {
  parsePaletteQuery,
  type PaletteAction,
  type PaletteFilterKind,
} from './command-palette/types';

const DEFAULT_PRIORITY_ACTION_IDS = ['cmd-extensions', 'cmd-glance-active', 'cmd-sync'] as const;

const PaletteFavicon: React.FC<{
  src?: string;
  url?: string;
  title?: string;
  fallback: React.ReactNode;
}> = ({ src, url, title, fallback }) => (
  <SiteFavicon
    src={src}
    url={url}
    title={title}
    className="w-4 h-4 rounded-ae-sm object-contain"
    fallback={fallback}
  />
);

export const CommandPalette: React.FC = () => {
  const api = useApi();
  const capabilities = useCapabilities();
  const aiEnabled = capabilities.aiPosture !== 'pure';
  const { settings } = useSettingsCore();
  const { tabs, workspaces, activeWorkspace, activeWorkspaceId, splitView } = useTabsList();
  const { activeTab, activeTabId } = useActiveTab();
  const { toggleReaderMode, openInternalPage } = useTabsActions();
  const { bookmarks } = useBookmarks();
  const { commandPaletteOpen, zenMode } = useModalOverlayState();
  const {
    setCommandPaletteOpen,
    setActivePopover,
    setSidebarPanel,
    setClearDataModalOpen,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    focusOmnibox,
    openGlance,
  } = useOverlayActions();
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
  useModalInert(commandPaletteOpen, dialogRef);

  const isPrivateContext = Boolean(activeWorkspace?.isPrivate || activeTab?.isPrivate);
  const isStrictContext = Boolean(activeWorkspace?.strictIsolation || isPrivateContext);
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? activeTabId);
  const shortcuts = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides),
    [settings.shortcutOverrides]
  );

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
    let active = true;
    const wsFilter = activeWorkspace?.strictIsolation ? activeWorkspaceId : null;
    api.history
      .query('', 25, wsFilter)
      .then((items) => {
        if (active) setHistoryItems(items);
      })
      .catch(() => {
        if (active) setHistoryItems([]);
      });
    return () => {
      active = false;
    };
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
    const isWebPage = Boolean(activeTab && !isInternalUrl(activeTab.url));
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

    const themeToggleAction: PaletteAction = {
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
    };

    const toggleVerticalAction: PaletteAction = {
      id: 'cmd-toggle-vertical',
      label:
        settings.tabLayout === 'vertical'
          ? t('toolbar.horizontalTabs')
          : t('toolbar.verticalTabs'),
      category: cmdCat,
      shortcut: shortcuts['view.verticalTabs'] || undefined,
      icon: <PanelLeft className="w-4 h-4 rtl:rotate-180" />,
      run: () => {
        const nextVertical = settings.tabLayout !== 'vertical';
        return api.settings.update({
          tabLayout: nextVertical ? 'vertical' : 'horizontal',
          chromeStyle: nextVertical ? 'spatial' : 'island',
        });
      },
    };

    const staticActions = buildStaticPaletteActions({
      api,
      aiEnabled,
      isWebPage,
      glanceEnabled: Boolean(capabilities.glanceEnabled),
      splitMaxPanes: capabilities.splitMaxPanes ?? 2,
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
    });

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
          url={tab.url}
          title={tab.title || tab.url}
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

    return [...staticActions, ...tabActions, ...spaceActions];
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
    settings,
    shortcuts,
    isDarkPolarity,
    splitViewShowing,
    splitView,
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
    const scoreItems = <T extends PaletteAction>(list: T[]) =>
      list
        .map((item) => ({
          item,
          score: Math.max(
            fuzzyMatch(trimmed, item.label),
            item.subtitle ? fuzzyMatch(trimmed, item.subtitle) * 0.8 : 0
          ),
        }))
        .filter((x) => x.score > 0);

    const toBookmarkAction = (b: (typeof bookmarks)[number]): PaletteAction => ({
      id: `bm-${b.id}`,
      label: b.title,
      subtitle: b.url,
      category: t('bookmarks.title'),
      icon: (
        <PaletteFavicon
          src={b.favicon}
          url={b.url}
          title={b.title}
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
          url={h.url}
          title={h.title || h.url}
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
      const bangToken = spaceIdx === -1 ? `!${trimmed}` : `!${trimmed.slice(0, spaceIdx)}`;
      const bangQuery = spaceIdx === -1 ? '' : trimmed.slice(spaceIdx + 1).trim();
      const bangActions: PaletteAction[] = BANG_DEFINITIONS.filter(
        (b) =>
          !trimmed ||
          b.bang.toLowerCase().startsWith(bangToken.toLowerCase()) ||
          b.name.toLowerCase().includes(trimmed.toLowerCase())
      ).map((b) => {
        const searchQuery = bangQuery || trimmed;
        const targetUrl = b.urlTemplate.replace('{query}', encodeURIComponent(searchQuery));
        return {
          id: `bang-${b.bang}`,
          label: searchQuery ? `${b.name}: ${searchQuery}` : `${b.bang} · ${b.name}`,
          subtitle: targetUrl,
          category: t('palette.catBangSearch'),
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
              category: t('palette.catSearch'),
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
      return (!trimmed
        ? bookmarks.slice(0, 14).map(toBookmarkAction)
        : bookmarks
            .map((b) => ({
              b,
              score: Math.max(fuzzyMatch(trimmed, b.title), fuzzyMatch(trimmed, b.url) * 0.8),
            }))
            .filter((x) => x.score > 0)
            .sort((a, b) => b.score - a.score)
            .slice(0, 14)
            .map((x) => toBookmarkAction(x.b)));
    }
    if (activeScope === '/') {
      return (!trimmed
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
            .map((x) => toHistoryAction(x.h)));
    }
    if (activeScope === '@') {
      const base = allActions.filter((i) => i.kind === 'tabs');
      return !trimmed ? base.slice(0, 14) : scoreItems(base).sort((a, b) => b.score - a.score).slice(0, 14).map((x) => x.item);
    }
    if (activeScope === '>') {
      const base = allActions.filter((i) => (i.kind ?? 'actions') === 'actions');
      return !trimmed ? base.slice(0, 14) : scoreItems(base).sort((a, b) => b.score - a.score).slice(0, 14).map((x) => x.item);
    }
    if (activeScope === '?') {
      if (!aiEnabled) return [];
      const aiBase = allActions.filter((i) => i.kind === 'ai');
      if (!trimmed) return aiBase.slice(0, 14);
      const askAction: PaletteAction = {
        id: 'cmd-ai-ask-custom',
        label: `${t('ai.title')}: ${trimmed}`,
        subtitle: t('palette.sectionAi'),
        category: t('palette.sectionAi'),
        kind: 'ai',
        icon: <Bot className="w-4 h-4 text-accent" />,
        run: () => {
          handoffAiPrompt({
            prompt: trimmed,
            isPrivate: isPrivateContext,
            submit: true,
            tabId: activeTab?.id ?? null,
            includeContext: Boolean(activeTab && !isPrivateContext && !isInternalUrl(activeTab.url)),
            setSidebarPanel,
            setCommandPaletteOpen,
          });
        },
      };
      return [askAction, ...scoreItems(aiBase).sort((a, b) => b.score - a.score).map((x) => x.item)].slice(0, 14);
    }

    const filteredBase =
      effectiveFilter === 'all'
        ? allActions
        : allActions.filter((item) => (item.kind ?? 'actions') === effectiveFilter);
    const includeBookmarksHistory = effectiveFilter === 'all' || effectiveFilter === 'actions';
    if (!trimmed) {
      const candidates = [
        ...filteredBase,
        ...(includeBookmarksHistory ? bookmarks.slice(0, 30).map(toBookmarkAction) : []),
        ...(includeBookmarksHistory ? historyItems.slice(0, 20).map(toHistoryAction) : []),
      ];
      const prioritySet = new Set<string>(DEFAULT_PRIORITY_ACTION_IDS);
      const priorityItems = DEFAULT_PRIORITY_ACTION_IDS.map((id) =>
        candidates.find((item) => item.id === id)
      ).filter((item): item is PaletteAction => Boolean(item));
      const remaining = candidates.filter((item) => !prioritySet.has(item.id));
      const limit = 14;
      const headCount = Math.max(0, limit - priorityItems.length);
      return [...remaining.slice(0, headCount), ...priorityItems];
    }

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
            score: Math.max(fuzzyMatch(trimmed, h.title || h.url), fuzzyMatch(trimmed, h.url) * 0.8),
          }))
          .filter((x) => x.score > 0)
          .sort((a, b) => b.score - a.score)
          .slice(0, 20)
          .map((x) => ({ item: toHistoryAction(x.h), score: x.score }))
      : [];
    return [...scoreItems(filteredBase), ...scoredBookmarks, ...scoredHistory]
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
    isPrivateContext,
    aiEnabled,
    settings.defaultSearchEngineId,
    setSidebarPanel,
    setCommandPaletteOpen,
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

  const cmdPaletteShortcut =
    shortcuts['view.commandPalette'] ||
    (typeof navigator !== 'undefined' && /mac/i.test(navigator.platform) ? '⌘K' : 'Ctrl+K');

  const modalNode = (
    <div
      className="fixed inset-0 z-modal flex items-start justify-center pt-[10vh] bg-black/45"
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
        className="surface-popover aether-glass-popover aether-pop-in w-full max-w-xl mx-4 rounded-ae-xl bg-chrome-surface border border-chrome-strong overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 px-4 h-[52px] border-b border-chrome focus-within:ring-2 focus-within:ring-inset focus-within:ring-accent/50">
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
              } else if (e.key === 'Enter') {
                const selectedAction = actions[selectedIdx];
                if (selectedAction) {
                  e.preventDefault();
                  void execute(selectedAction);
                }
              }
            }}
            placeholder={t('palette.placeholder')}
            className="flex-1 min-w-0 bg-transparent text-subhead text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
          />
          {activeScope && (
            <span
              data-palette-scope={activeScope}
              className="px-2 py-0.5 rounded-ae-sm bg-accent-soft text-accent font-mono text-micro font-semibold shrink-0"
            >
              {activeScope}
            </span>
          )}
          <kbd className="aether-kbd shrink-0">{cmdPaletteShortcut}</kbd>
        </div>

        <PaletteResults
          actions={actions}
          selectedIdx={selectedIdx}
          effectiveFilter={effectiveFilter}
          aiEnabled={aiEnabled}
          commandPaletteLabel={t('menu.commandPalette')}
          itemRefs={itemRefs}
          onSelectFilter={(filter) => {
            setActiveFilter(filter);
            inputRef.current?.focus();
          }}
          onExecute={(action) => void execute(action)}
          onHover={setSelectedIdx}
          t={t}
        />
      </div>
    </div>
  );

  return <FloatingLayerPortal>{modalNode}</FloatingLayerPortal>;
};
