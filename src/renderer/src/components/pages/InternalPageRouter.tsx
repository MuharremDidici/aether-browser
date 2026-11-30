import React from 'react';
import { NewTabPage } from './NewTabPage';
import { PerformancePage } from './PerformancePage';
import { BookmarksPage } from './BookmarksPage';
import { HistoryPage } from './HistoryPage';
import { DownloadsPage } from './DownloadsPage';
import { VaultPage } from './VaultPage';
import { SettingsPage } from './SettingsPage';

export const InternalPageRouter: React.FC<{ url: string }> = ({ url }) => {
  const host = url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0].toLowerCase();

  switch (host) {
    case 'newtab':
    case '':
      return <NewTabPage />;
    case 'performance':
      return <PerformancePage />;
    case 'bookmarks':
      return <BookmarksPage />;
    case 'history':
      return <HistoryPage />;
    case 'downloads':
      return <DownloadsPage />;
    case 'vault':
      return <VaultPage />;
    case 'settings':
      return <SettingsPage />;
    default:
      return <NewTabPage />;
  }
};
