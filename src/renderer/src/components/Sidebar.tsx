import React, { Suspense, lazy, useState } from 'react';
import {
  Activity,
  Bookmark,
  BookMarked,
  Bot,
  ChevronLeft,
  ChevronRight,
  Clock,
  Download,
  Gamepad2,
  Globe,
  KeyRound,
  MessageCircle,
  Send,
  Settings,
  Sparkles,
  StickyNote,
  X,
} from 'lucide-react';
import type { SidebarApp } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useTabsCore,
  type ExtendedSidebarPanel,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';

const BookmarksPage = lazy(() =>
  import('./pages/BookmarksPage').then((m) => ({ default: m.BookmarksPage }))
);
const HistoryPage = lazy(() =>
  import('./pages/HistoryPage').then((m) => ({ default: m.HistoryPage }))
);
const DownloadsPage = lazy(() =>
  import('./pages/DownloadsPage').then((m) => ({ default: m.DownloadsPage }))
);
const PerformancePage = lazy(() =>
  import('./pages/PerformancePage').then((m) => ({ default: m.PerformancePage }))
);
const VaultPage = lazy(() => import('./pages/VaultPage').then((m) => ({ default: m.VaultPage })));
const SettingsPage = lazy(() =>
  import('./pages/SettingsPage').then((m) => ({ default: m.SettingsPage }))
);
const ReadingListPanel = lazy(() =>
  import('./panels/ReadingListPanel').then((m) => ({ default: m.ReadingListPanel }))
);
const QuickNotesPanel = lazy(() =>
  import('./panels/QuickNotesPanel').then((m) => ({ default: m.QuickNotesPanel }))
);
const AiAssistantPanel = lazy(() =>
  import('./panels/AiAssistantPanel').then((m) => ({ default: m.AiAssistantPanel }))
);

const SidebarFallback: React.FC = () => (
  <div className="flex items-center justify-center w-full h-full">
    <div className="w-4 h-4 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
  </div>
);

function renderAppIcon(icon: string): React.ReactNode {
  switch (icon) {
    case 'message-circle':
      return <MessageCircle className="w-4 h-4 text-[var(--aether-success-fg)]" />;
    case 'send':
      return <Send className="w-4 h-4 text-[var(--aether-info-fg)]" />;
    case 'gamepad':
    case 'gamepad-2':
      return <Gamepad2 className="w-4 h-4 text-accent" />;
    case 'sparkles':
      return <Sparkles className="w-4 h-4 text-[var(--aether-success-fg)]" />;
    case 'bot':
      return <Bot className="w-4 h-4 text-[var(--aether-warning-fg)]" />;
    default:
      return <Globe className="w-4 h-4 text-chrome-muted" />;
  }
}

export const Sidebar: React.FC = React.memo(() => {
  const { api, settings } = useSettings();
  const { sidebarPanel, setSidebarPanel, toggleSidebarPanel } = useOverlay();
  const { tabs, activeTab } = useTabsCore();
  const { t } = useI18n();
  const [railCollapsed, setRailCollapsed] = useState(false);

  const enabledApps = (settings.sidebarApps ?? []).filter((a) => a.enabled);

  const openSidebarApp = async (app: SidebarApp) => {
    const existing = tabs.find((tab) => {
      try {
        return new URL(tab.url).hostname === new URL(app.url).hostname;
      } catch {
        return tab.url.startsWith(app.url);
      }
    });
    if (existing) {
      await api.tabs.activate(existing.id);
    } else {
      await api.tabs.create({ url: app.url, activate: true });
    }
  };

  const panelTabs: {
    id: Exclude<ExtendedSidebarPanel, 'none' | 'shield'>;
    label: string;
    icon: React.ReactNode;
  }[] = [
    { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" /> },
    { id: 'bookmarks', label: t('menu.bookmarks'), icon: <Bookmark className="w-4 h-4" /> },
    { id: 'reading-list', label: t('menu.readingList'), icon: <BookMarked className="w-4 h-4" /> },
    { id: 'notes', label: t('menu.quickNotes'), icon: <StickyNote className="w-4 h-4" /> },
    { id: 'history', label: t('menu.history'), icon: <Clock className="w-4 h-4" /> },
    { id: 'downloads', label: t('menu.downloads'), icon: <Download className="w-4 h-4" /> },
    { id: 'performance', label: t('menu.performance'), icon: <Activity className="w-4 h-4" /> },
    { id: 'vault', label: t('menu.vault'), icon: <KeyRound className="w-4 h-4" /> },
    { id: 'settings', label: t('menu.settings'), icon: <Settings className="w-4 h-4" /> },
  ];

  return (
    <div className="flex h-full shrink-0">
      {/* Expanded Right Panel */}
      {sidebarPanel !== 'none' && (
        <aside
          aria-label={t('toolbar.sidebar')}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.stopPropagation();
              setSidebarPanel('none');
            }
          }}
          className="w-[min(360px,85vw)] flex flex-col bg-chrome-surface border-l border-chrome shrink-0 overflow-hidden"
        >
          <div className="flex items-center justify-between px-2 h-10 border-b border-chrome shrink-0">
            <div className="flex items-center gap-0.5 overflow-x-auto no-scrollbar">
              {panelTabs.map((pt) => (
                <button
                  key={pt.id}
                  type="button"
                  title={pt.label}
                  aria-label={pt.label}
                  onClick={() => setSidebarPanel(pt.id)}
                  className={`p-1.5 rounded-lg transition-colors shrink-0 ${
                    sidebarPanel === pt.id
                      ? 'bg-accent-soft text-accent'
                      : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                  }`}
                >
                  {pt.icon}
                </button>
              ))}
            </div>
            <button
              type="button"
              aria-label={t('common.close')}
              onClick={() => setSidebarPanel('none')}
              className="p-1.5 rounded-lg text-chrome-muted hover:text-chrome hover:bg-chrome-hover shrink-0"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
            <Suspense fallback={<SidebarFallback />}>
              {sidebarPanel === 'ai' && <AiAssistantPanel />}
              {sidebarPanel === 'bookmarks' && <BookmarksPage compact />}
              {sidebarPanel === 'reading-list' && <ReadingListPanel />}
              {sidebarPanel === 'notes' && <QuickNotesPanel />}
              {sidebarPanel === 'history' && <HistoryPage compact />}
              {sidebarPanel === 'downloads' && <DownloadsPage compact />}
              {sidebarPanel === 'performance' && <PerformancePage compact />}
              {sidebarPanel === 'vault' && <VaultPage compact />}
              {sidebarPanel === 'settings' && <SettingsPage compact />}
            </Suspense>
          </div>
        </aside>
      )}

      {/* Opera-style Collapsible Sidebar Apps Rail */}
      {!railCollapsed ? (
        <nav
          aria-label={t('sidebarApps.title')}
          className="w-10 flex flex-col items-center py-2 gap-1.5 bg-chrome-surface border-l border-chrome shrink-0 select-none"
        >
          {/* Aether AI Quick Launch */}
          <button
            type="button"
            title={t('ai.title')}
            aria-label={t('ai.title')}
            aria-pressed={sidebarPanel === 'ai'}
            onClick={() => toggleSidebarPanel('ai')}
            className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
              sidebarPanel === 'ai'
                ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] border border-emerald-500/40'
                : 'text-[var(--aether-success-fg)] hover:bg-chrome-hover'
            }`}
          >
            <Bot className="w-4 h-4" />
          </button>

          {enabledApps.length > 0 && <div className="w-5 h-px bg-chrome-elevated my-0.5" />}

          {/* Pinned Web Apps (WhatsApp, Telegram, Discord, ChatGPT, Claude, etc.) */}
          {enabledApps.map((app) => {
            const isActiveApp = Boolean(
              activeTab?.url &&
                (() => {
                  try {
                    return new URL(activeTab.url).hostname === new URL(app.url).hostname;
                  } catch {
                    return false;
                  }
                })()
            );
            return (
              <button
                key={app.id}
                type="button"
                title={app.name}
                aria-label={app.name}
                onClick={() => openSidebarApp(app)}
                className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
                  isActiveApp
                    ? 'bg-accent-soft border border-accent/40'
                    : 'hover:bg-chrome-hover'
                }`}
              >
                {renderAppIcon(app.icon)}
              </button>
            );
          })}

          <div className="w-5 h-px bg-chrome-elevated my-0.5" />

          {/* Built-in Utility Panels */}
          <button
            type="button"
            aria-label={t('menu.quickNotes')}
            aria-pressed={sidebarPanel === 'notes'}
            title={t('menu.quickNotes')}
            onClick={() => toggleSidebarPanel('notes')}
            className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
              sidebarPanel === 'notes'
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <StickyNote className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('menu.readingList')}
            aria-pressed={sidebarPanel === 'reading-list'}
            title={t('menu.readingList')}
            onClick={() => toggleSidebarPanel('reading-list')}
            className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
              sidebarPanel === 'reading-list'
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <BookMarked className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('menu.vault')}
            aria-pressed={sidebarPanel === 'vault'}
            title={t('menu.vault')}
            onClick={() => toggleSidebarPanel('vault')}
            className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
              sidebarPanel === 'vault'
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <KeyRound className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={t('menu.performance')}
            aria-pressed={sidebarPanel === 'performance'}
            title={t('menu.performance')}
            onClick={() => toggleSidebarPanel('performance')}
            className={`w-7 h-7 rounded-lg flex items-center justify-center transition-colors ${
              sidebarPanel === 'performance'
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            <Activity className="w-3.5 h-3.5" />
          </button>

          <div className="flex-1" />

          <button
            type="button"
            title={t('common.close')}
            aria-label={t('common.close')}
            aria-expanded={!railCollapsed}
            onClick={() => setRailCollapsed(true)}
            className="w-7 h-7 rounded-lg flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
          >
            <ChevronRight className="w-3.5 h-3.5" />
          </button>
        </nav>
      ) : (
        <div className="flex flex-col justify-end py-2 bg-chrome-surface border-l border-chrome shrink-0">
          <button
            type="button"
            title={t('sidebarApps.title')}
            aria-label={t('sidebarApps.title')}
            aria-expanded={false}
            onClick={() => setRailCollapsed(false)}
            className="w-5 h-8 flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
          >
            <ChevronLeft className="w-3.5 h-3.5" />
          </button>
        </div>
      )}
    </div>
  );
});

Sidebar.displayName = 'Sidebar';
