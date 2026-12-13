import React, { useEffect, useRef } from 'react';
import { Copy, Minus, SlidersHorizontal, Square, X } from 'lucide-react';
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
import { Omnibox } from './Omnibox';
import {
  DownloadsBadgeButton,
  FocusTimerPill,
  TunnelStatusButton,
} from './chrome/ToolbarPrimitives';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';

export const AuraCaptionBar: React.FC = React.memo(() => {
  const { t } = useI18n();
  const { api, settings } = useSettings();
  const { windowState } = useWindowState();
  const { tunnelStatus } = useTunnel();
  const { activeTabId, activeWorkspace } = useTabsCore();
  const { activePopover, setActivePopover } = useOverlay();
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
    };
  }, []);

  const handleBarMouseDown = (e: React.MouseEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (
      target?.closest(
        'button, a, input, select, textarea, [role="button"], [data-no-drag="true"]'
      )
    ) {
      return;
    }

    if (e.detail === 2) {
      e.preventDefault();
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
      void api.window.toggleMaximize();
      return;
    }

    const startX = e.clientX;
    const startY = e.clientY;
    dragCleanupRef.current?.();

    const cleanup = () => {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', cleanup);
      window.removeEventListener('blur', cleanup);
      if (dragCleanupRef.current === cleanup) {
        dragCleanupRef.current = null;
      }
    };

    const onMouseMove = (ev: MouseEvent) => {
      if ((ev.buttons & 1) !== 1) {
        cleanup();
        return;
      }
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) >= 4) {
        cleanup();
        startWindowDrag(activeTabId ?? undefined);
      }
    };

    dragCleanupRef.current = cleanup;
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', cleanup);
    window.addEventListener('blur', cleanup);
  };

  const wsColor = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#6366f1';
  const isControlOpen = activePopover === 'control-center';
  const isWorkspaceOpen = activePopover === 'workspace';
  const ecoReducedMotion =
    settings.eco?.mode === 'eco' || settings.eco?.mode === 'ultra-eco';
  const controlDotClass =
    tunnelStatus.state === 'error'
      ? 'bg-[var(--aether-danger-fg)]'
      : !settings.shield.enabled
        ? 'bg-[var(--aether-warning-fg)]'
        : tunnelStatus.mode !== 'off'
          ? tunnelStatus.state === 'connecting'
            ? `bg-[var(--aether-warning-fg)] ${ecoReducedMotion ? '' : 'animate-pulse'}`
            : 'bg-[var(--aether-info-fg)]'
          : settings.eco.mode === 'ultra-eco'
            ? 'bg-[var(--aether-warning-fg)]'
            : 'bg-[var(--aether-success-fg)]';

  return (
    <header
      onMouseDown={handleBarMouseDown}
      className="relative z-30 h-[32px] shrink-0 px-2.5 flex items-center justify-between gap-2 select-none"
    >
      <div className="flex items-center gap-1.5 min-w-0 flex-1">
        {activeWorkspace && (
          <button
            type="button"
            aria-label={t('workspace.title')}
            title={t('workspace.title')}
            aria-expanded={isWorkspaceOpen}
            data-popover-trigger="workspace"
            onClick={() => setActivePopover(isWorkspaceOpen ? 'none' : 'workspace')}
            className={`surface-specular inline-flex items-center gap-1.5 h-6 px-2.5 rounded-full border text-[11px] font-medium shrink-0 leading-none transition-[background-color,border-color,color,transform] active:scale-[0.97] ${
              isWorkspaceOpen
                ? 'bg-accent-soft border-accent text-accent'
                : 'bg-chrome-surface/75 border-chrome text-chrome hover:bg-chrome-elevated hover:border-chrome-strong'
            }`}
          >
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColor }}
            />
            <span className="truncate max-w-[116px]">
              {getLocalizedWorkspaceName(activeWorkspace, t)}
            </span>
          </button>
        )}
        <div data-no-drag="true" className="min-w-0 flex items-center">
          <Omnibox captionInline />
        </div>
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
              : `${ecoReducedMotion ? 'bg-chrome-surface' : 'aether-glass'} border-chrome text-chrome-muted hover:text-chrome hover:border-chrome-strong`
          }`}
        >
          <span aria-hidden="true" className={`w-1.5 h-1.5 rounded-full shrink-0 ${controlDotClass}`} />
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
            data-aether-max-button="true"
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
});

AuraCaptionBar.displayName = 'AuraCaptionBar';
