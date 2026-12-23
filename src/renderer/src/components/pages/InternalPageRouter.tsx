import React, { Suspense, lazy } from 'react';
import { useI18n } from '../../i18n';
import type { SettingsSection } from './SettingsPage';

const NewTabPage = lazy(() => import('./NewTabPage').then((m) => ({ default: m.NewTabPage })));
const PerformancePage = lazy(() =>
  import('./PerformancePage').then((m) => ({ default: m.PerformancePage }))
);
const BookmarksPage = lazy(() =>
  import('./BookmarksPage').then((m) => ({ default: m.BookmarksPage }))
);
const HistoryPage = lazy(() => import('./HistoryPage').then((m) => ({ default: m.HistoryPage })));
const DownloadsPage = lazy(() =>
  import('./DownloadsPage').then((m) => ({ default: m.DownloadsPage }))
);
const VaultPage = lazy(() => import('./VaultPage').then((m) => ({ default: m.VaultPage })));
const SettingsPage = lazy(() =>
  import('./SettingsPage').then((m) => ({ default: m.SettingsPage }))
);
const ExtensionsPage = lazy(() =>
  import('./ExtensionsPage').then((m) => ({ default: m.ExtensionsPage }))
);
const ProfilesPageView = lazy(() =>
  import('../popovers/ProfileSwitcherPopover').then((m) => ({ default: m.ProfilesPageView }))
);
const WorkCanvasPage = lazy(() =>
  import('./WorkCanvasPage').then((m) => ({ default: m.WorkCanvasPage }))
);
const ErrorPage = lazy(() => import('./ErrorPage').then((m) => ({ default: m.ErrorPage })));

const VALID_SETTINGS_SECTIONS = new Set<SettingsSection>([
  'appearance',
  'performance',
  'privacy',
  'sync',
  'search',
  'ai',
  'import',
  'startup',
  'shortcuts',
  'about',
]);

function parseSettingsSection(url: string): SettingsSection | undefined {
  const queryIdx = url.indexOf('?');
  if (queryIdx === -1) return undefined;
  const params = new URLSearchParams(url.slice(queryIdx + 1).split('#')[0]);
  const raw = params.get('section') as SettingsSection | null;
  if (raw && VALID_SETTINGS_SECTIONS.has(raw)) return raw;
  return undefined;
}

const PageFallback: React.FC = () => {
  let label = 'Loading...';
  try {
    const { t } = useI18n();
    label = t('common.loading');
  } catch {
    // Fallback cleanly if rendered outside I18nProvider in isolated tests
  }
  return (
    <div
      role="status"
      aria-live="polite"
      className="flex items-center justify-center w-full h-full bg-chrome-bg"
    >
      <div
        aria-hidden="true"
        className="w-5 h-5 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin"
      />
      <span className="sr-only">{label}</span>
    </div>
  );
};

export const InternalPageRouter: React.FC<{ url: string; tabId?: string | null }> = React.memo(
  ({ url, tabId }) => {
    const host = (url.replace(/^aether:\/\//i, '').split(/[/?#]/)[0] ?? '').toLowerCase();

    let content: React.ReactNode;
    switch (host) {
      case 'newtab':
      case '':
        content = <NewTabPage tabId={tabId} />;
        break;
      case 'performance':
        content = <PerformancePage />;
        break;
      case 'bookmarks':
        content = <BookmarksPage />;
        break;
      case 'history':
        content = <HistoryPage />;
        break;
      case 'downloads':
        content = <DownloadsPage />;
        break;
      case 'vault':
        content = <VaultPage url={url} />;
        break;
      case 'settings':
        content = <SettingsPage url={url} initialSection={parseSettingsSection(url)} />;
        break;
      case 'extensions':
        content = <ExtensionsPage />;
        break;
      case 'profiles':
        content = <ProfilesPageView />;
        break;
      case 'work':
        content = <WorkCanvasPage />;
        break;
      case 'error':
        content = <ErrorPage url={url} tabId={tabId} />;
        break;
      default:
        content = <NewTabPage tabId={tabId} />;
        break;
    }

    return <Suspense fallback={<PageFallback />}>{content}</Suspense>;
  }
);
InternalPageRouter.displayName = 'InternalPageRouter';
