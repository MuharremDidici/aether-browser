import React from 'react';
import {
  Activity,
  Bookmark,
  BookMarked,
  Clock,
  Download,
  KeyRound,
  Settings,
  StickyNote,
  X,
} from 'lucide-react';
import { useBrowser, type ExtendedSidebarPanel } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { BookmarksPage } from './pages/BookmarksPage';
import { HistoryPage } from './pages/HistoryPage';
import { DownloadsPage } from './pages/DownloadsPage';
import { PerformancePage } from './pages/PerformancePage';
import { VaultPage } from './pages/VaultPage';
import { SettingsPage } from './pages/SettingsPage';
import { ReadingListPanel } from './panels/ReadingListPanel';
import { QuickNotesPanel } from './panels/QuickNotesPanel';

export const Sidebar: React.FC = () => {
  const { sidebarPanel, setSidebarPanel } = useBrowser();
  const { t } = useI18n();

  if (sidebarPanel === 'none') return null;

  const panelTabs: {
    id: Exclude<ExtendedSidebarPanel, 'none' | 'shield'>;
    label: string;
    icon: React.ReactNode;
  }[] = [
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
    <aside className="w-[360px] flex flex-col bg-chrome-surface border-l border-chrome shrink-0 overflow-hidden">
      {/* Panel switcher header */}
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

      {/* Active panel body */}
      <div className="flex-1 overflow-hidden">
        {sidebarPanel === 'bookmarks' && <BookmarksPage compact />}
        {sidebarPanel === 'reading-list' && <ReadingListPanel />}
        {sidebarPanel === 'notes' && <QuickNotesPanel />}
        {sidebarPanel === 'history' && <HistoryPage compact />}
        {sidebarPanel === 'downloads' && <DownloadsPage compact />}
        {sidebarPanel === 'performance' && <PerformancePage compact />}
        {sidebarPanel === 'vault' && <VaultPage compact />}
        {sidebarPanel === 'settings' && <SettingsPage compact />}
      </div>
    </aside>
  );
};
