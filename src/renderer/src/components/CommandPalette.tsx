import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  Bookmark as BookmarkIcon,
  BookMarked,
  BookOpen,
  Columns2,
  Command,
  Download,
  FileDown,
  Globe,
  History,
  KeyRound,
  Languages,
  Layers,
  Leaf,
  Maximize2,
  Moon,
  Palette,
  PanelLeft,
  PictureInPicture2,
  Plus,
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
import type { HistoryEntry, ThemeMode } from '@shared/types';
import { useBrowser } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { fuzzyMatch, isInternalUrl } from '../utils/format';

interface PaletteAction {
  id: string;
  label: string;
  subtitle?: string;
  category: 'Command' | 'Tab' | 'Bookmark' | 'History';
  shortcut?: string;
  icon: React.ReactNode;
  run: () => unknown;
}

export const CommandPalette: React.FC = () => {
  const {
    api,
    tabs,
    activeTab,
    activeTabId,
    bookmarks,
    settings,
    splitView,
    commandPaletteOpen,
    setCommandPaletteOpen,
    setActivePopover,
    setSidebarPanel,
    setClearDataModalOpen,
    zenMode,
    setZenMode,
    setVisualSwitcherOpen,
    setQrModalOpen,
    toggleReaderMode,
    openInternalPage,
    showToast,
  } = useBrowser();
  const { t, lang } = useI18n();

  const [query, setQuery] = useState('');
  const [selectedIdx, setSelectedIdx] = useState(0);
  const [historyItems, setHistoryItems] = useState<HistoryEntry[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!commandPaletteOpen) {
      setQuery('');
      setSelectedIdx(0);
      return;
    }
    inputRef.current?.focus();
    api.history
      .query('', 25)
      .then(setHistoryItems)
      .catch(() => setHistoryItems([]));
  }, [commandPaletteOpen, api]);

  const actions = useMemo<PaletteAction[]>(() => {
    const cmds: PaletteAction[] = [
      {
        id: 'cmd-new-tab',
        label: 'New Tab',
        category: 'Command',
        shortcut: 'Ctrl+T',
        icon: <Plus className="w-4 h-4" />,
        run: () => api.tabs.create({ activate: true }),
      },
      {
        id: 'cmd-private-tab',
        label: 'New Private Tab',
        category: 'Command',
        shortcut: 'Ctrl+Shift+N',
        icon: <Shield className="w-4 h-4 text-violet-400" />,
        run: () => api.tabs.create({ isPrivate: true, activate: true }),
      },
      {
        id: 'cmd-hibernate-all',
        label: 'Hibernate All Inactive Tabs',
        subtitle: 'Reclaim RAM from background tabs immediately',
        category: 'Command',
        shortcut: 'Ctrl+Shift+E',
        icon: <Moon className="w-4 h-4 text-amber-400" />,
        run: async () => {
          const count = await api.tabs.hibernateInactive();
          showToast(count > 0 ? `Hibernated ${count} tab(s)` : 'No inactive tabs to hibernate');
        },
      },
      {
        id: 'cmd-toggle-vertical',
        label: settings.tabLayout === 'vertical' ? 'Switch to Horizontal Tabs' : 'Switch to Vertical Tabs',
        category: 'Command',
        shortcut: 'Ctrl+Shift+V',
        icon: <PanelLeft className="w-4 h-4" />,
        run: () =>
          api.settings.update({
            tabLayout: settings.tabLayout === 'vertical' ? 'horizontal' : 'vertical',
          }),
      },
      {
        id: 'cmd-split-view',
        label: splitView.enabled ? 'Exit Split View' : 'Enable Split View',
        category: 'Command',
        shortcut: 'Ctrl+\\',
        icon: <Columns2 className="w-4 h-4" />,
        run: () => (splitView.enabled ? api.splitView.disable() : api.splitView.enable()),
      },
      {
        id: 'cmd-reader',
        label: 'Toggle Reader Mode',
        category: 'Command',
        shortcut: 'Ctrl+Alt+R',
        icon: <BookOpen className="w-4 h-4" />,
        run: () => toggleReaderMode(),
      },
      {
        id: 'cmd-bookmarks-bar',
        label: settings.showBookmarksBar ? 'Hide Bookmarks Bar' : 'Show Bookmarks Bar',
        category: 'Command',
        shortcut: 'Ctrl+Shift+B',
        icon: <BookmarkIcon className="w-4 h-4" />,
        run: () => api.settings.update({ showBookmarksBar: !settings.showBookmarksBar }),
      },
      {
        id: 'cmd-perf',
        label: 'Open Performance & Task Manager',
        subtitle: 'aether://performance',
        category: 'Command',
        icon: <Activity className="w-4 h-4 text-emerald-400" />,
        run: () => openInternalPage('performance'),
      },
      {
        id: 'cmd-vault',
        label: 'Open Encrypted Password Vault',
        subtitle: 'aether://vault',
        category: 'Command',
        icon: <KeyRound className="w-4 h-4 text-accent" />,
        run: () => openInternalPage('vault'),
      },
      {
        id: 'cmd-bookmarks',
        label: 'Open Bookmarks Manager',
        subtitle: 'aether://bookmarks',
        category: 'Command',
        icon: <BookmarkIcon className="w-4 h-4" />,
        run: () => openInternalPage('bookmarks'),
      },
      {
        id: 'cmd-history',
        label: 'Open Browsing History',
        subtitle: 'aether://history',
        category: 'Command',
        shortcut: 'Ctrl+H',
        icon: <History className="w-4 h-4" />,
        run: () => openInternalPage('history'),
      },
      {
        id: 'cmd-downloads',
        label: 'Open Downloads Manager',
        subtitle: 'aether://downloads',
        category: 'Command',
        shortcut: 'Ctrl+J',
        icon: <Download className="w-4 h-4" />,
        run: () => openInternalPage('downloads'),
      },
      {
        id: 'cmd-settings',
        label: 'Open Settings',
        subtitle: 'aether://settings',
        category: 'Command',
        shortcut: 'Ctrl+,',
        icon: <Settings className="w-4 h-4" />,
        run: () => openInternalPage('settings'),
      },
      {
        id: 'cmd-zen-mode',
        label: zenMode ? t('zen.exit') : t('zen.enter'),
        category: 'Command',
        shortcut: 'Alt+Z',
        icon: <Maximize2 className="w-4 h-4 text-cyan-400" />,
        run: () => setZenMode(!zenMode),
      },
      {
        id: 'cmd-visual-switcher',
        label: t('switcher.title'),
        category: 'Command',
        shortcut: 'Ctrl+Shift+E',
        icon: <Layers className="w-4 h-4 text-indigo-400" />,
        run: () => setVisualSwitcherOpen(true),
      },
      {
        id: 'cmd-boost',
        label: t('boost.title'),
        category: 'Command',
        icon: <Sparkles className="w-4 h-4 text-accent" />,
        run: () => setActivePopover('boost'),
      },
      {
        id: 'cmd-qr-share',
        label: t('qr.title'),
        category: 'Command',
        icon: <QrCode className="w-4 h-4" />,
        run: () => setQrModalOpen(true),
      },
      {
        id: 'cmd-focus-timer',
        label: t('timer.title'),
        category: 'Command',
        icon: <Timer className="w-4 h-4 text-amber-400" />,
        run: () => setActivePopover('focus-timer'),
      },
      {
        id: 'cmd-saved-sessions',
        label: `${t('sessions.title')} / ${t('workspace.title')}`,
        category: 'Command',
        icon: <Layers className="w-4 h-4 text-emerald-400" />,
        run: () => setActivePopover('workspace'),
      },
      {
        id: 'cmd-tab-search',
        label: t('tabs.searchTabs'),
        category: 'Command',
        shortcut: 'Ctrl+Shift+A',
        icon: <Search className="w-4 h-4 text-accent" />,
        run: () => setActivePopover('tab-search'),
      },
      {
        id: 'cmd-pip',
        label: t('menu.pip'),
        category: 'Command',
        icon: <PictureInPicture2 className="w-4 h-4" />,
        run: async () => {
          if (!activeTabId) return;
          await aetherExtras.pip(activeTabId);
          showToast(t('menu.pip'), 'info');
        },
      },
      {
        id: 'cmd-save-pdf',
        label: t('menu.savePdf'),
        category: 'Command',
        icon: <FileDown className="w-4 h-4" />,
        run: async () => {
          if (!activeTabId) return;
          const res = await aetherExtras.savePdf(activeTabId);
          showToast(res.path ? `PDF: ${res.path}` : t('menu.savePdf'), 'success');
        },
      },
      {
        id: 'cmd-translate',
        label: `${t('menu.translatePage')} (${lang.toUpperCase()})`,
        category: 'Command',
        icon: <Languages className="w-4 h-4" />,
        run: async () => {
          if (!activeTabId) return;
          await aetherExtras.translate(activeTabId, lang);
          showToast(`${t('menu.translatePage')} (${lang.toUpperCase()})`, 'info');
        },
      },
      {
        id: 'cmd-save-reading',
        label: t('toolbar.saveReadingList'),
        category: 'Command',
        icon: <BookMarked className="w-4 h-4 text-accent" />,
        run: async () => {
          if (!activeTab || isInternalUrl(activeTab.url)) return;
          await aetherExtras.readingList.add({
            url: activeTab.url,
            title: activeTab.title || activeTab.url,
            favicon: activeTab.favicon,
          });
          showToast(t('toolbar.saveReadingList'), 'success');
        },
      },
      {
        id: 'cmd-quick-notes',
        label: t('menu.quickNotes'),
        category: 'Command',
        icon: <StickyNote className="w-4 h-4 text-amber-400" />,
        run: () => setSidebarPanel('notes'),
      },
      {
        id: 'cmd-clear-data',
        label: t('menu.clearData'),
        category: 'Command',
        shortcut: 'Ctrl+Shift+Del',
        icon: <Trash2 className="w-4 h-4 text-rose-400" />,
        run: () => setClearDataModalOpen(true),
      },
      {
        id: 'cmd-devtools',
        label: 'Toggle Developer Tools',
        category: 'Command',
        shortcut: 'F12',
        icon: <Terminal className="w-4 h-4" />,
        run: () => activeTabId && api.tabs.toggleDevTools(activeTabId),
      },
      {
        id: 'cmd-eco-ultra',
        label: 'Eco Mode: Switch to Ultra-Eco',
        category: 'Command',
        icon: <Leaf className="w-4 h-4 text-amber-400" />,
        run: () => api.performance.setEcoMode('ultra-eco'),
      },
      {
        id: 'cmd-eco-perf',
        label: 'Eco Mode: Switch to Performance',
        category: 'Command',
        icon: <Leaf className="w-4 h-4 text-indigo-400" />,
        run: () => api.performance.setEcoMode('performance'),
      },
      ...(['dark', 'light', 'midnight'] as ThemeMode[]).map((t) => ({
        id: `cmd-theme-${t}`,
        label: `Switch Theme: ${t === 'midnight' ? 'Midnight OLED' : t.charAt(0).toUpperCase() + t.slice(1)}`,
        category: 'Command' as const,
        icon: <Palette className="w-4 h-4" />,
        run: () => api.settings.update({ theme: t }),
      })),
    ];

    const tabActions: PaletteAction[] = tabs.map((t) => ({
      id: `tab-${t.id}`,
      label: t.title || t.url,
      subtitle: t.isHibernated ? `Hibernated • ${t.url}` : t.url,
      category: 'Tab',
      icon: t.isHibernated ? (
        <Moon className="w-4 h-4 text-amber-400" />
      ) : (
        <Globe className="w-4 h-4 text-accent" />
      ),
      run: () => api.tabs.activate(t.id),
    }));

    const bmActions: PaletteAction[] = bookmarks.slice(0, 30).map((b) => ({
      id: `bm-${b.id}`,
      label: b.title,
      subtitle: b.url,
      category: 'Bookmark',
      icon: <BookmarkIcon className="w-4 h-4 text-amber-400" />,
      run: () =>
        activeTabId ? api.tabs.navigate(activeTabId, b.url) : api.tabs.create({ url: b.url, activate: true }),
    }));

    const histActions: PaletteAction[] = historyItems.slice(0, 20).map((h) => ({
      id: `hist-${h.id}`,
      label: h.title || h.url,
      subtitle: h.url,
      category: 'History',
      icon: <History className="w-4 h-4 text-chrome-muted" />,
      run: () =>
        activeTabId ? api.tabs.navigate(activeTabId, h.url) : api.tabs.create({ url: h.url, activate: true }),
    }));

    const all = [...cmds, ...tabActions, ...bmActions, ...histActions];
    if (!query.trim()) return all.slice(0, 14);

    return all
      .map((item) => ({
        item,
        score: Math.max(
          fuzzyMatch(query, item.label),
          item.subtitle ? fuzzyMatch(query, item.subtitle) * 0.8 : 0
        ),
      }))
      .filter((x) => x.score > 0)
      .sort((a, b) => b.score - a.score)
      .slice(0, 14)
      .map((x) => x.item);
  }, [
    api,
    tabs,
    activeTabId,
    bookmarks,
    historyItems,
    settings,
    splitView.enabled,
    query,
    toggleReaderMode,
    openInternalPage,
    showToast,
  ]);

  useEffect(() => {
    setSelectedIdx(0);
  }, [query, actions.length]);

  if (!commandPaletteOpen) return null;

  const execute = async (action: PaletteAction) => {
    setCommandPaletteOpen(false);
    await action.run();
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-20 bg-black/55"
      onClick={() => setCommandPaletteOpen(false)}
    >
      <div
        className="surface-popover w-full max-w-xl mx-4 rounded-2xl bg-chrome-surface border border-chrome overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 px-4 h-12 border-b border-chrome">
          <Search className="w-4 h-4 text-accent shrink-0" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                setSelectedIdx((i) => Math.min(i + 1, Math.max(0, actions.length - 1)));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setSelectedIdx((i) => Math.max(i - 1, 0));
              } else if (e.key === 'Enter' && actions[selectedIdx]) {
                e.preventDefault();
                execute(actions[selectedIdx]);
              } else if (e.key === 'Escape') {
                e.preventDefault();
                setCommandPaletteOpen(false);
              }
            }}
            placeholder={t('palette.placeholder')}
            className="flex-1 bg-transparent text-[14px] text-chrome outline-none placeholder:text-chrome-muted"
          />
          <span className="flex items-center gap-1 px-1.5 py-0.5 rounded bg-chrome-elevated text-[10px] font-mono text-chrome-muted">
            <Command className="w-3 h-3" />K
          </span>
        </div>

        <div className="max-h-96 overflow-y-auto py-1.5">
          {actions.length === 0 ? (
            <div className="py-8 text-center text-chrome-muted text-[13px]">
              No matching commands, tabs, or pages.
            </div>
          ) : (
            actions.map((action, idx) => (
              <button
                key={action.id}
                type="button"
                onClick={() => execute(action)}
                onMouseEnter={() => setSelectedIdx(idx)}
                className={`w-full flex items-center gap-3 px-4 py-2.5 text-left transition-colors ${
                  idx === selectedIdx ? 'bg-accent-soft text-chrome' : 'hover:bg-chrome-hover text-chrome'
                }`}
              >
                <span className="text-chrome-muted shrink-0">{action.icon}</span>
                <div className="flex-1 min-w-0">
                  <div className="text-[13px] font-medium truncate">{action.label}</div>
                  {action.subtitle && (
                    <div className="text-[11px] text-chrome-muted truncate">{action.subtitle}</div>
                  )}
                </div>
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-chrome-elevated text-chrome-muted shrink-0">
                  {action.category}
                </span>
                {action.shortcut && (
                  <kbd className="text-[10px] font-mono px-1.5 py-0.5 rounded border border-chrome text-chrome-muted shrink-0">
                    {action.shortcut}
                  </kbd>
                )}
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
