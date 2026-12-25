import React from 'react';
import { ChevronDown, Search } from 'lucide-react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import { useActiveTab, useApi, usePopoverState, useSettingsCore, useWorkspaceSummary } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { SHARED_DIAL_COLORS, getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { getLocalizedWorkspaceName } from './TabItem';
import { HorizontalTabStrip } from './chrome/HorizontalTabStrip';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';
import { formatTooltipWithShortcut, renderWorkspaceIcon } from './chrome/ToolbarPrimitives';
import { WindowControls } from './chrome/WindowControls';

export const Titlebar: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { activeTab } = useActiveTab();
  const { activeWorkspace } = useWorkspaceSummary();
  const { activePopover, setActivePopover } = usePopoverState();
  const { t } = useI18n();

  const isHorizontal = settings.tabLayout === 'horizontal';
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);

  const workspaceColorHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : SHARED_DIAL_COLORS[0];

  const handleTitlebarMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
  });

  const chromeStyle = settings.chromeStyle ?? 'island';
  const effectiveShortcuts = resolveEffectiveShortcuts(settings.shortcutOverrides);
  const tabSearchTooltip = formatTooltipWithShortcut(
    t('tabs.searchTabs'),
    effectiveShortcuts['tab.search']
  );

  // Floating Deck ('classic') and defensive non-island horizontal layouts use the separate 40px Titlebar row
  if (!isHorizontal || chromeStyle === 'island') {
    return null;
  }

  return (
    <header
      onMouseDown={handleTitlebarMouseDown}
      className="aether-titlebar relative isolate app-drag flex items-center min-w-0 h-[40px] ps-2 pe-0 bg-[var(--aether-tonal-surface-low)] select-none shrink-0 gap-1.5 overflow-x-clip overflow-y-visible"
    >
      {/* Bottom 1px hairline behind the tab strip so active tab fuses seamlessly into Toolbar */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 bottom-0 h-px bg-[var(--aether-tonal-surface-high)] z-0"
      />

      {/* Workspace / Container Switcher Pill */}
      <button
        type="button"
        aria-label={t('workspace.title')}
        aria-expanded={activePopover === 'workspace'}
        onClick={() =>
          setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
        }
        className={`app-no-drag relative flex items-center gap-1.5 h-[28px] px-2.5 rounded-ae-lg text-caption font-medium shrink-0 transition-[background-color,color] ${
          activePopover === 'workspace'
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest'
            : 'bg-tonal-tile text-chrome shadow-ae-rest hover:bg-[var(--aether-tonal-surface-high)]'
        }`}
      >
        <span
          className="w-2 h-2 rounded-full shrink-0 shadow-ae-rest"
          style={{ backgroundColor: workspaceColorHex }}
        />
        <span className="text-chrome-secondary">
          {renderWorkspaceIcon(activeWorkspace?.icon ?? 'globe')}
        </span>
        <span className="max-w-[72px] sm:max-w-[92px] truncate font-medium">
          {getLocalizedWorkspaceName(activeWorkspace, t)}
        </span>
        <ChevronDown className="w-3 h-3 text-chrome-muted" />
      </button>

      {/* Private Mode Badge */}
      {isPrivateMode && <PrivateModeBadge className="relative" />}

      {/* Seamless Horizontal Tab Strip */}
      <HorizontalTabStrip />

      {/* Tab Search Trigger (Ctrl+Shift+A) */}
      <button
        type="button"
        data-tab-search-trigger="true"
        aria-label={t('tabs.searchTabs')}
        aria-expanded={activePopover === 'tab-search'}
        title={tabSearchTooltip}
        onClick={() =>
          setActivePopover(activePopover === 'tab-search' ? 'none' : 'tab-search')
        }
        className={`app-no-drag relative btn-ghost w-7 h-7 rounded-ae-lg shrink-0 hover:bg-[var(--aether-tonal-surface-high)] ${
          activePopover === 'tab-search'
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
            : 'text-chrome-secondary hover:text-chrome'
        }`}
      >
        <Search className="w-3.5 h-3.5" />
      </button>

      {/* Native Windows 11 Caption Controls */}
      <WindowControls />
    </header>
  );
});

Titlebar.displayName = 'Titlebar';
