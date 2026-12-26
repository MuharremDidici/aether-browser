import React, { useContext, useEffect, useState } from 'react';
import {
  BookOpen,
  Globe,
  Layers,
  Plus,
  ShieldCheck,
  ShieldOff,
  X,
} from 'lucide-react';
import type { ReadingListItem } from '@shared/types';
import { useI18n } from '../i18n';
import {
  WindowStateContext,
  useActiveTab,
  useApi,
  useMetrics,
  useOverlayActions,
  useSettingsCore,
  useShieldStats,
  useTabsList,
} from '../store/useBrowserStore';
import { getLocalizedWorkspaceName } from './TabItem';
import { SiteFavicon } from './chrome/SiteFavicon';
import { renderWorkspaceIcon } from './chrome/ToolbarPrimitives';
import { getDisplayTabTitle, getHostname, isInternalUrl } from '../utils/format';
import {
  getContrastTextColor,
  getGroupColorHex,
  normalizeHexColor,
  resolveScheduledTheme,
  resolveThemePolarity,
  shouldReduceMotionForEco,
} from '../utils/theme';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { logIgnoredError } from '../utils/logIgnoredError';

const DrawerMemoryBadge: React.FC = () => {
  const { metrics } = useMetrics();
  return <span className="font-mono tabular-nums">{Math.round(metrics?.totalMemoryMB ?? 0)} MB</span>;
};

export const GlassDrawer: React.FC = React.memo(() => {
  const { t } = useI18n();
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, workspaceTabs, workspaces, activeWorkspace, activeWorkspaceId } = useTabsList();
  const { activeTabId } = useActiveTab();
  const isPrivateWorkspace = Boolean(activeWorkspace?.isPrivate);
  const { setGlassDrawerOpen, setSidebarPanel, focusOmnibox } = useOverlayActions();
  const { shieldStats } = useShieldStats();
  const windowStateCtx = useContext(WindowStateContext);
  const [readingItems, setReadingItems] = useState<ReadingListItem[]>([]);
  const framedCanvas = (settings.framedCanvas ?? true) && !windowStateCtx?.windowState?.isMaximized;
  const ecoReducedMotion = shouldReduceMotionForEco(settings.eco?.mode);
  const effectiveTheme =
    activeWorkspace?.themeOverride ||
    (settings.themeScheduleEnabled ? resolveScheduledTheme(settings) : settings.theme);
  const darkPolarity = isPrivateWorkspace || resolveThemePolarity(effectiveTheme) === 'dark';

  useEffect(() => {
    let cancelled = false;
    const loadReadingList = () => {
      void api.readingList
        .list()
        .then((items) => {
          if (!cancelled) setReadingItems(items);
        })
        .catch((err) => {
          logIgnoredError('GlassDrawer.loadReadingList', err);
        });
    };
    loadReadingList();
    const onUpdated = () => loadReadingList();
    window.addEventListener('aether:reading-list-updated', onUpdated);
    return () => {
      cancelled = true;
      window.removeEventListener('aether:reading-list-updated', onUpdated);
    };
  }, [api]);

  return (
    <aside
      aria-label={t('glassDrawer.title')}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.stopPropagation();
          setGlassDrawerOpen?.(false);
        }
      }}
      className={`${ecoReducedMotion ? 'bg-chrome-surface' : 'aether-glass bg-chrome-surface'} w-[264px] shrink-0 h-full flex flex-col select-none z-chromeOverlay overflow-hidden ${
        framedCanvas
          ? 'aether-rail-card rounded-ae-lg border border-tonal-surface-high'
          : 'border-e border-tonal-surface-high'
      }`}
    >
      <div className="flex items-center justify-between px-3 py-2.5 border-b border-tonal-surface-high">
        <div className="flex items-center gap-2 min-w-0">
          <Layers className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <span className="font-display text-caption font-semibold text-chrome truncate">
            {t('glassDrawer.title')}
          </span>
        </div>
        <button
          type="button"
          onClick={() => setGlassDrawerOpen?.(false)}
          aria-label={t('common.close')}
          title={t('common.close')}
          className="w-6 h-6 rounded-ae-lg flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto px-2.5 py-2.5 space-y-4">
        <section>
          <div className="px-1 mb-1.5 text-caption font-semibold text-chrome-secondary">
            {t('shell.workspaceDock')}
          </div>
          <div className="grid grid-cols-2 gap-1.5">
            {workspaces.map((ws) => {
              const isActive = ws.id === activeWorkspaceId;
              const wsColor =
                normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color, darkPolarity);
              const count = tabs.filter((tab) => tab.workspaceId === ws.id).length;
              return (
                <button
                  key={ws.id}
                  type="button"
                  aria-pressed={isActive}
                  onClick={() => {
                    fireAndForgetIpc(api.workspaces.switch(ws.id), {
                      label: 'GlassDrawer.switchWorkspace',
                    });
                  }}
                  className={`flex items-center gap-1.5 px-2 py-1.5 rounded-ae-xl text-start transition-[background-color,color,box-shadow] ${
                    isActive
                      ? 'bg-tonal-tile shadow-ae-rest ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_25%,transparent)] text-chrome'
                      : 'bg-[color-mix(in_srgb,var(--aether-tonal-surface)_70%,transparent)] text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high'
                  }`}
                >
                  <span
                    className="w-5 h-5 rounded-ae-md flex items-center justify-center shrink-0 text-micro"
                    style={{ backgroundColor: wsColor, color: getContrastTextColor(wsColor) }}
                  >
                    {renderWorkspaceIcon(ws.icon)}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="text-micro font-medium truncate">
                      {getLocalizedWorkspaceName(ws, t)}
                    </div>
                    <div className="font-mono tabular-nums text-micro text-chrome-muted">{count}</div>
                  </div>
                </button>
              );
            })}
          </div>
        </section>

        <section>
          <div className="flex items-center justify-between px-1 mb-1.5">
            <span className="text-caption font-semibold text-chrome-secondary">
              {t('glassDrawer.openTabs')} (<span className="tabular-nums">{workspaceTabs.length}</span>)
            </span>
            <button
              type="button"
              onClick={async () => {
                await api.tabs.create({
                  workspaceId: activeWorkspaceId,
                  isPrivate: isPrivateWorkspace,
                  activate: true,
                });
                focusOmnibox();
              }}
              aria-label={t('tabs.newTab')}
              title={t('tabs.newTab')}
              className="w-6 h-6 min-w-6 min-h-6 rounded-ae-lg flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>
          <div className="space-y-1">
            {workspaceTabs.map((tab) => {
              const isActive = tab.id === activeTabId;
              const displayTitle = getDisplayTabTitle(tab, t);
              const host = getHostname(tab.url);
              const subtitle = isInternalUrl(tab.url)
                ? tab.url === 'aether://newtab'
                  ? ''
                  : host
                : host;
              return (
                <div
                  key={tab.id}
                  className={`group flex items-center gap-2 px-2 py-1.5 rounded-ae-xl transition-colors ${
                    isActive
                      ? 'bg-tonal-tile shadow-ae-rest text-chrome'
                      : 'hover:bg-tonal-surface-high text-chrome-muted hover:text-chrome'
                  }`}
                >
                  <button
                    type="button"
                    aria-current={isActive ? 'page' : undefined}
                    onClick={() => {
                      fireAndForgetIpc(api.tabs.activate(tab.id), {
                        label: 'GlassDrawer.activateTab',
                      });
                    }}
                    className="flex items-center gap-2 min-w-0 flex-1 text-start"
                  >
                    <span className="w-4 h-4 rounded-ae-sm flex items-center justify-center shrink-0">
                      <SiteFavicon
                        src={tab.favicon}
                        url={tab.url}
                        title={displayTitle}
                        className="w-3.5 h-3.5 rounded-ae-sm object-contain"
                        fallback={<Globe className="w-3.5 h-3.5 text-chrome-muted" />}
                      />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block text-caption font-medium truncate text-chrome">
                        {displayTitle}
                      </span>
                      {subtitle && subtitle !== displayTitle && (
                        <span className="block font-mono text-micro text-chrome-muted truncate">
                          {subtitle}
                        </span>
                      )}
                    </span>
                  </button>
                  {!tab.isPinned && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        fireAndForgetIpc(api.tabs.close(tab.id), {
                          label: 'GlassDrawer.closeTab',
                        });
                      }}
                      aria-label={t('tabs.closeTab')}
                      className="opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 w-6 h-6 min-w-6 min-h-6 rounded-ae-md flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-tonal-surface transition-opacity shrink-0"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </section>

        <section>
          <div className="flex items-center justify-between gap-2 px-1 mb-1.5">
            <div className="flex items-center gap-1.5 text-caption font-semibold text-chrome-secondary">
              <BookOpen className="w-3 h-3" />
              <span>{t('glassDrawer.readingList')}</span>
            </div>
            {readingItems.length > 4 && (
              <button
                type="button"
                onClick={() => {
                  setGlassDrawerOpen?.(false);
                  setSidebarPanel('reading-list');
                }}
                className="text-micro font-medium text-accent hover:underline"
              >
                {t('glassDrawer.viewAllReadingList')}
              </button>
            )}
          </div>
          {readingItems.length === 0 ? (
            <div className="px-2.5 py-2 rounded-ae-xl bg-tonal-surface text-caption text-chrome-muted">
              {t('glassDrawer.emptyReadingList')}
            </div>
          ) : (
            <div className="space-y-1">
              {readingItems.slice(0, 4).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => {
                    fireAndForgetIpc(
                      api.tabs.create({
                        url: item.url,
                        workspaceId: activeWorkspaceId,
                        isPrivate: isPrivateWorkspace,
                        activate: true,
                      }),
                      { label: 'GlassDrawer.openReadingItem' }
                    );
                  }}
                  className="w-full flex items-start gap-2 px-2 py-1.5 rounded-ae-lg hover:bg-tonal-surface-high text-start transition-colors"
                >
                  <span className="mt-0.5 text-micro text-[var(--aether-tonal-teal)] shrink-0">
                    {item.isRead ? '✓' : '•'}
                  </span>
                  <span className="w-4 h-4 mt-0.5 rounded-ae-sm flex items-center justify-center shrink-0">
                    <SiteFavicon
                      src={item.favicon}
                      url={item.url}
                      title={item.title || getHostname(item.url)}
                      size="xs"
                      className="w-3.5 h-3.5 rounded-ae-sm object-contain"
                      fallback={<Globe className="w-3 h-3 text-chrome-muted" />}
                    />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block text-caption font-medium text-chrome truncate">
                      {item.title || getHostname(item.url)}
                    </span>
                    <span className="block font-mono text-micro text-chrome-muted truncate">
                      {getHostname(item.url)}
                    </span>
                  </span>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>

      <div className="px-3 py-2.5 border-t border-tonal-surface-high bg-[color-mix(in_srgb,var(--aether-tonal-surface)_65%,transparent)] flex items-center justify-between text-micro text-chrome-muted">
        <span className="inline-flex items-center gap-1.5 font-medium text-chrome">
          {settings.shield.enabled ? (
            <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          ) : (
            <ShieldOff className="w-3.5 h-3.5 text-[var(--aether-danger-fg)] shrink-0" />
          )}
          <span className="font-mono tabular-nums">
            {t('controlCenter.blockedShort', { count: shieldStats.totalBlocked })}
          </span>
        </span>
        <DrawerMemoryBadge />
      </div>
    </aside>
  );
});

GlassDrawer.displayName = 'GlassDrawer';
