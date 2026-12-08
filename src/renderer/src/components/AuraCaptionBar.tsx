import React from 'react';
import { Copy, Globe, Minus, SlidersHorizontal, Square, X } from 'lucide-react';
import { useI18n } from '../i18n';
import { startWindowDrag } from '../services/aetherClient';
import {
  useOverlay,
  useSettings,
  useTabsCore,
  useTunnel,
  useWindowState,
} from '../store/useBrowserStore';
import { getLocalizedWorkspaceName } from './TabItem';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { getHostname, isInternalUrl } from '../utils/format';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';

export const AuraCaptionBar: React.FC = () => {
  const { t } = useI18n();
  const { api } = useSettings();
  const { windowState } = useWindowState();
  const { tunnelStatus } = useTunnel();
  const { activeTab, activeTabId, activeWorkspace } = useTabsCore();
  const { activePopover, setActivePopover, focusOmnibox } = useOverlay();

  const handleBarMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (e.button !== 0 || e.detail >= 2) return;
    const target = e.target as HTMLElement | null;
    if (
      target?.closest(
        'button, a, input, select, textarea, [role="button"], [data-no-drag="true"]'
      )
    ) {
      return;
    }
    startWindowDrag(activeTabId ?? undefined);
  };

  const wsColor = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#6366f1';
  const showHost = activeTab && !isInternalUrl(activeTab.url);
  const hostLabel = showHost ? getHostname(activeTab.url) : '';
  const isControlOpen = activePopover === 'control-center';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      onDoubleClick={(e) => {
        const target = e.target as HTMLElement | null;
        if (target?.closest('button, [data-no-drag="true"]')) return;
        void api.window.toggleMaximize();
      }}
      className="h-[32px] shrink-0 px-2.5 flex items-center justify-between gap-2 select-none"
    >
      <div className="flex items-center gap-1.5 min-w-0">
        {activeWorkspace && (
          <span className="surface-specular inline-flex items-center gap-1.5 h-6 px-2.5 rounded-full bg-chrome-surface/75 border border-chrome text-[11px] font-medium text-chrome shrink-0 leading-none">
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColor }}
            />
            <span className="truncate max-w-[116px]">
              {getLocalizedWorkspaceName(activeWorkspace, t)}
            </span>
          </span>
        )}
        {hostLabel && (
          <button
            type="button"
            title={hostLabel}
            onClick={() => focusOmnibox()}
            className="inline-flex items-center gap-1 h-6 px-2 rounded-full text-[11px] text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-[background-color,color] truncate max-w-[170px] sm:max-w-[240px] leading-none"
          >
            <Globe className="w-3 h-3 shrink-0" />
            <span className="truncate">{hostLabel}</span>
          </button>
        )}
      </div>

      <div className="flex items-center gap-1.5 shrink-0">
        <FocusTimerPill />
        {tunnelStatus.mode !== 'off' && (
          <TunnelStatusButton compactLabelBreakpoint="never" className="!h-6" />
        )}
        <DownloadsBadgeButton className="!h-6" />

        <button
          type="button"
          onClick={() => setActivePopover(isControlOpen ? 'none' : 'control-center')}
          aria-label={t('controlCenter.title')}
          title={t('controlCenter.title')}
          aria-expanded={isControlOpen}
          className={`h-6 px-2.5 rounded-full border text-[11px] font-medium inline-flex items-center gap-1.5 leading-none transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
            isControlOpen
              ? 'bg-accent-soft border-accent/50 text-accent'
              : 'aether-glass border-chrome text-chrome-muted hover:text-chrome hover:border-chrome-strong'
          }`}
        >
          <span className="w-1.5 h-1.5 rounded-full bg-emerald-500 shrink-0" />
          <SlidersHorizontal className="w-3 h-3 shrink-0" />
          <span className="hidden sm:inline">{t('controlCenter.title')}</span>
        </button>

        <div className="flex items-center gap-0.5 pl-1 ml-0.5 border-l border-chrome">
          <button
            type="button"
            onClick={() => void api.window.minimize()}
            aria-label={t('titlebar.minimize')}
            title={t('titlebar.minimize')}
            className="w-7 h-6 rounded-md flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover active:scale-95 transition-[background-color,color,transform]"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void api.window.toggleMaximize()}
            aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
            title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
            className="w-7 h-6 rounded-md flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover active:scale-95 transition-[background-color,color,transform]"
          >
            {windowState.isMaximized ? (
              <Copy className="w-3 h-3" />
            ) : (
              <Square className="w-3 h-3" />
            )}
          </button>
          <button
            type="button"
            onClick={() => void api.window.close()}
            aria-label={t('common.close')}
            title={t('common.close')}
            className="w-7 h-6 rounded-md flex items-center justify-center text-chrome-muted hover:text-white hover:bg-rose-600 active:scale-95 transition-[background-color,color,transform]"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
};
