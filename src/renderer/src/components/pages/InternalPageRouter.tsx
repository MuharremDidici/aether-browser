import React from 'react';
import { NewTabPage } from './NewTabPage';
import { PerformancePage } from './PerformancePage';
import { BookmarksPage } from './BookmarksPage';
import { HistoryPage } from './HistoryPage';
import { DownloadsPage } from './DownloadsPage';
import { VaultPage } from './VaultPage';
import { SettingsPage, type SettingsSection } from './SettingsPage';

const VALID_SETTINGS_SECTIONS = new Set<SettingsSection>([
  'appearance',
  'performance',
  'privacy',
  'search',
  'ai',
  'import',
  'startup',
  'shortcuts',
]);

function parseSettingsSection(url: string): SettingsSection | undefined {
  const queryIdx = url.indexOf('?');
  if (queryIdx === -1) return undefined;
  const params = new URLSearchParams(url.slice(queryIdx + 1).split('#')[0]);
  const raw = params.get('section') as SettingsSection | null;
  if (raw && VALID_SETTINGS_SECTIONS.has(raw)) return raw;
  return undefined;
}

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
      return <SettingsPage initialSection={parseSettingsSection(url)} />;
    default:
      return <NewTabPage />;
  }
};
