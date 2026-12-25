import React, { useCallback, useEffect, useRef } from 'react';
import {
  Bot,
  Cpu,
  ExternalLink,
  Gamepad2,
  Globe,
  Headphones,
  MessageCircle,
  Pin,
  PinOff,
  RotateCw,
  Send,
  Settings,
  ShieldOff,
  Wand2,
  X,
} from 'lucide-react';
import type { AiPosture } from '@shared/types';
import { logIgnoredError } from '../utils/logIgnoredError';
import { useLatestRef } from '../hooks/useLatestRef';

interface PointerResizeConfig {
  enabled: boolean;
  startWidth: number;
  clamp: (raw: number) => number;
  onDragWidth: (width: number) => void;
  onCommit: (width: number) => void | Promise<void>;
  onCancel?: () => void;
}

/**
 * Shared pointer-capture drag-resize hook with pointerId filtering, rAF throttling,
 * and clean teardown on unmount / pointercancel / blur.
 */
export function usePointerResize(isResizingRef: React.MutableRefObject<boolean>) {
  const cleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      cleanupRef.current?.();
    };
  }, []);

  return useCallback(
    (e: React.PointerEvent<HTMLDivElement>, config: PointerResizeConfig) => {
      if (e.button !== 0 || !config.enabled) return;
      e.preventDefault();
      cleanupRef.current?.();
      isResizingRef.current = true;
      const startX = e.clientX;
      const startW = config.startWidth;
      const targetEl = e.currentTarget;
      const pointerId = e.pointerId;
      try {
        targetEl.setPointerCapture(pointerId);
      } catch (err) {
        logIgnoredError('usePointerResize.setPointerCapture', err);
      }
      let latestW = startW;
      let rafId: number | null = null;
      const onMove = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const isRtl =
          typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
        const delta = isRtl ? ev.clientX - startX : startX - ev.clientX;
        latestW = config.clamp(startW + delta);
        if (rafId === null) {
          rafId = window.requestAnimationFrame(() => {
            rafId = null;
            config.onDragWidth(latestW);
          });
        }
      };
      const cleanup = () => {
        if (rafId !== null) {
          window.cancelAnimationFrame(rafId);
          rafId = null;
        }
        isResizingRef.current = false;
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        window.removeEventListener('pointercancel', onUp, true);
        window.removeEventListener('blur', onBlur);
        try {
          if (targetEl.hasPointerCapture?.(pointerId)) {
            targetEl.releasePointerCapture(pointerId);
          }
        } catch (err) {
          logIgnoredError('usePointerResize.releasePointerCapture', err);
        }
        if (cleanupRef.current === cleanup) {
          cleanupRef.current = null;
        }
      };
      const finish = () => {
        cleanup();
        void config.onCommit(latestW);
      };
      const onUp = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        finish();
      };
      const onBlur = () => finish();
      cleanupRef.current = cleanup;
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
      window.addEventListener('pointercancel', onUp, true);
      window.addEventListener('blur', onBlur);
    },
    [isResizingRef]
  );
}

/**
 * Coalesces high-frequency docked-app resize IPC calls so at most one call
 * is in flight at any time and the newest target width is flushed immediately after.
 */
export function useCoalescedResizeIpc(
  resizeSidebarApp: (width: number) => unknown
) {
  const inFlightRef = useRef(false);
  const queuedWidthRef = useRef<number | null>(null);
  const lastSentRef = useRef<number | null>(null);
  const waitersRef = useRef<Array<() => void>>([]);
  const resizeFnRef = useLatestRef(resizeSidebarApp);

  const flush = useCallback(() => {
    if (inFlightRef.current) return;
    const nextW = queuedWidthRef.current;
    if (nextW === null) {
      const pending = waitersRef.current;
      waitersRef.current = [];
      for (const resolve of pending) resolve();
      return;
    }
    queuedWidthRef.current = null;
    if (nextW === lastSentRef.current) {
      const pending = waitersRef.current;
      waitersRef.current = [];
      for (const resolve of pending) resolve();
      return;
    }
    inFlightRef.current = true;
    lastSentRef.current = nextW;
    Promise.resolve(resizeFnRef.current(nextW))
      .catch((err) => logIgnoredError('Sidebar.resizeSidebarApp', err))
      .finally(() => {
        inFlightRef.current = false;
        flush();
      });
  }, []);

  const scheduleResize = useCallback(
    (width: number) => {
      queuedWidthRef.current = width;
      flush();
    },
    [flush]
  );

  const commitResize = useCallback(
    (width: number): Promise<void> =>
      new Promise<void>((resolve) => {
        lastSentRef.current = null;
        queuedWidthRef.current = width;
        waitersRef.current.push(resolve);
        flush();
      }),
    [flush]
  );

  return { scheduleResize, commitResize };
}

export function renderSidebarAppIcon(icon: string): React.ReactNode {
  switch (icon) {
    case 'message-circle':
      return <MessageCircle className="w-4 h-4 text-[var(--aether-tonal-teal)]" />;
    case 'send':
      return <Send className="w-4 h-4 text-[var(--aether-info-fg)]" />;
    case 'headphones':
      return <Headphones className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />;
    case 'gamepad':
    case 'gamepad-2':
      return <Gamepad2 className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />;
    case 'sparkles':
      return <Wand2 className="w-4 h-4 text-[var(--aether-tonal-teal)]" />;
    case 'bot':
      return <Bot className="w-4 h-4 text-[var(--aether-warning-fg)]" />;
    default:
      return <Globe className="w-4 h-4 text-chrome-muted" />;
  }
}

export const SidebarFallback: React.FC<{ label?: string }> = ({ label = 'Loading...' }) => (
  <div
    role="status"
    aria-live="polite"
    className="flex items-center justify-center w-full h-full"
  >
    <div
      aria-hidden="true"
      className="w-4 h-4 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin motion-reduce:animate-none"
    />
    <span className="sr-only">{label}</span>
  </div>
);

export const SidebarPanelHeader: React.FC<{
  tablistRef: React.RefObject<HTMLDivElement | null>;
  panelTabs: Array<{ id: string; label: string; icon: React.ReactNode }>;
  activePanelId: string;
  hasActivePanelTab: boolean;
  showRail: boolean;
  onSelectPanel: (id: string) => void;
  onToggleRailPin: () => void;
  onClose: () => void;
  t: (key: string) => string;
}> = ({
  tablistRef,
  panelTabs,
  activePanelId,
  hasActivePanelTab,
  showRail,
  onSelectPanel,
  onToggleRailPin,
  onClose,
  t,
}) => (
  <div className="flex items-center justify-between px-2.5 h-11 border-b border-[var(--aether-border)] bg-[var(--aether-tonal-surface-low)] shrink-0">
    <div
      ref={tablistRef}
      role="tablist"
      aria-label={t('toolbar.sidebar')}
      onKeyDown={(e) => {
        if (
          e.key !== 'ArrowLeft' &&
          e.key !== 'ArrowRight' &&
          e.key !== 'Home' &&
          e.key !== 'End'
        ) {
          return;
        }
        const list = tablistRef.current;
        if (!list) return;
        const tabEls = Array.from(list.querySelectorAll<HTMLElement>('[role="tab"]'));
        if (tabEls.length === 0) return;
        const current = (e.target as HTMLElement | null)?.closest<HTMLElement>('[role="tab"]');
        const idx = current ? tabEls.indexOf(current) : -1;
        if (idx === -1) return;
        e.preventDefault();
        const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
        const dirStep = isRtl ? -1 : 1;
        let nextIdx = idx;
        if (e.key === 'ArrowRight') nextIdx = (idx + dirStep + tabEls.length) % tabEls.length;
        else if (e.key === 'ArrowLeft')
          nextIdx = (idx - dirStep + tabEls.length) % tabEls.length;
        else if (e.key === 'Home') nextIdx = 0;
        else if (e.key === 'End') nextIdx = tabEls.length - 1;
        tabEls[nextIdx]?.focus();
      }}
      className="flex items-center gap-1 overflow-x-auto no-scrollbar"
    >
      {panelTabs.map((pt, idx) => (
        <button
          key={pt.id}
          id={`aether-sidebar-tab-${pt.id}`}
          type="button"
          role="tab"
          tabIndex={activePanelId === pt.id || (!hasActivePanelTab && idx === 0) ? 0 : -1}
          aria-selected={activePanelId === pt.id}
          aria-controls="aether-sidebar-tabpanel"
          title={pt.label}
          aria-label={pt.label}
          onClick={() => onSelectPanel(pt.id)}
          className={`p-1.5 rounded-ae-md transition-colors shrink-0 ${
            activePanelId === pt.id
              ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
              : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
          }`}
        >
          {pt.icon}
        </button>
      ))}
    </div>
    <div className="flex items-center gap-1 shrink-0">
      <button
        type="button"
        aria-label={t('sidebarApps.title')}
        title={t('sidebarApps.title')}
        aria-pressed={showRail}
        onClick={onToggleRailPin}
        className={`p-1.5 rounded-ae-md transition-colors shrink-0 ${
          showRail
            ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
            : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        {showRail ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
      </button>
      <button
        type="button"
        aria-label={t('common.close')}
        onClick={onClose}
        className="p-1.5 rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)] shrink-0"
      >
        <X className="w-4 h-4" />
      </button>
    </div>
  </div>
);

export const DockedSidebarAppPanel: React.FC<{
  ariaLabel: string;
  framedCanvas: boolean;
  effectiveWidth: number;
  minWidth: number;
  maxWidth: number;
  defaultWidth: number;
  icon: string;
  url: string | null | undefined;
  urlInput: string;
  onChangeUrlInput: (val: string) => void;
  onSubmitUrl: (e: React.FormEvent) => void;
  onReload: () => void;
  onOpenExternal: () => void;
  onClose: () => void;
  onResizeWidth: (width: number) => void;
  onResizePointerDown: (e: React.PointerEvent<HTMLDivElement>) => void;
  clampWidth: (width: number) => number;
  t: (key: string) => string;
}> = ({
  ariaLabel,
  framedCanvas,
  effectiveWidth,
  minWidth,
  maxWidth,
  defaultWidth,
  icon,
  url,
  urlInput,
  onChangeUrlInput,
  onSubmitUrl,
  onReload,
  onOpenExternal,
  onClose,
  onResizeWidth,
  onResizePointerDown,
  clampWidth,
  t,
}) => (
  <aside
    data-aether-sidebar-app="true"
    aria-label={ariaLabel}
    onKeyDown={(e) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    }}
    style={{ width: `${effectiveWidth}px`, maxWidth: '85vw' }}
    className={`relative flex flex-col bg-[var(--aether-tonal-surface-lowest)] shrink-0 overflow-hidden ${
      framedCanvas ? 'aether-rail-card rounded-ae-xl' : 'border-t border-s border-[var(--aether-border)]'
    }`}
  >
    <div
      role="separator"
      tabIndex={0}
      aria-orientation="vertical"
      aria-label={t('sidebarPanel.resizeHint')}
      aria-valuenow={effectiveWidth}
      aria-valuemin={minWidth}
      aria-valuemax={maxWidth}
      title={t('sidebarPanel.resizeHint')}
      onKeyDown={(e) => {
        const isRtl = typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
        const delta = isRtl ? -16 : 16;
        let nextWidth: number | null = null;
        if (e.key === 'ArrowLeft') {
          nextWidth = clampWidth(effectiveWidth + delta);
        } else if (e.key === 'ArrowRight') {
          nextWidth = clampWidth(effectiveWidth - delta);
        } else if (e.key === 'Home') {
          nextWidth = minWidth;
        } else if (e.key === 'End') {
          nextWidth = maxWidth;
        }
        if (nextWidth === null) return;
        e.preventDefault();
        onResizeWidth(nextWidth);
      }}
      onDoubleClick={() => onResizeWidth(defaultWidth)}
      onPointerDown={onResizePointerDown}
      className="absolute top-0 bottom-0 start-0 w-[5px] cursor-col-resize z-[2] hover:bg-accent/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:bg-accent/55 transition-colors"
    />

    <div className="relative z-[1] flex items-center gap-1.5 px-2.5 h-11 border-b border-[var(--aether-border)] shrink-0 bg-[var(--aether-tonal-surface-low)]">
      <span className="w-6 h-6 rounded-ae-md bg-tonal-tile shadow-ae-rest flex items-center justify-center shrink-0">
        {renderSidebarAppIcon(icon)}
      </span>

      <form onSubmit={onSubmitUrl} className="flex-1 min-w-0">
        <input
          type="text"
          aria-label={t('sidebarPanel.urlPlaceholder')}
          value={urlInput}
          onChange={(e) => onChangeUrlInput(e.target.value)}
          placeholder={t('sidebarPanel.urlPlaceholder')}
          className="w-full h-7 px-2.5 py-0.5 rounded-ae-md bg-tonal-tile border border-transparent focus:border-[var(--aether-tonal-indigo)] text-micro font-mono text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest"
        />
      </form>

      <button
        type="button"
        aria-label={t('sidebarPanel.reload')}
        title={t('sidebarPanel.reload')}
        onClick={() => {
          if (url) onReload();
        }}
        className="btn-ghost w-7 h-7 shrink-0"
      >
        <RotateCw className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label={t('sidebarPanel.openExternal')}
        title={t('sidebarPanel.openExternal')}
        onClick={onOpenExternal}
        className="btn-ghost w-7 h-7 shrink-0"
      >
        <ExternalLink className="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        aria-label={t('sidebarPanel.closeApp')}
        title={t('sidebarPanel.closeApp')}
        onClick={onClose}
        className="btn-ghost w-7 h-7 shrink-0"
      >
        <X className="w-4 h-4" />
      </button>
    </div>

    <div className="flex-1 min-h-0 flex ps-[5px] bg-transparent">
      <div
        data-aether-sidebar-app-stage="true"
        className="flex-1 min-w-0 min-h-0 bg-transparent"
      />
    </div>
  </aside>
);

export const SidebarRailButton: React.FC<{
  title: string;
  active: boolean;
  accentTone?: 'accent' | 'emerald';
  onClick: () => void;
  children: React.ReactNode;
}> = ({ title, active, accentTone = 'accent', onClick, children }) => (
  <button
    type="button"
    title={title}
    aria-label={title}
    aria-pressed={active}
    onClick={onClick}
    className={`relative w-8 h-8 rounded-ae-md flex items-center justify-center transition-[background-color,color,opacity] duration-ae-micro ease-ae-out ${
      active
        ? accentTone === 'emerald'
          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shadow-ae-rest'
          : 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
        : accentTone === 'emerald'
          ? 'text-[var(--aether-tonal-teal)] hover:bg-[var(--aether-tonal-surface)]'
          : 'text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
    }`}
  >
    {active && (
      <span
        aria-hidden="true"
        className={`absolute -end-[6px] top-1/2 -translate-y-1/2 w-[3px] h-4 rounded-s-full ${
          accentTone === 'emerald' ? 'bg-[var(--aether-tonal-teal)]' : 'bg-[var(--aether-tonal-indigo)]'
        }`}
      />
    )}
    {children}
  </button>
);

export const PureAiDormantState: React.FC<{
  tl: (key: string, fallback: string) => string;
  busyPosture: Exclude<AiPosture, 'pure'> | null;
  onEnablePosture: (mode: Exclude<AiPosture, 'pure'>) => void;
  onOpenSettings: () => void;
}> = ({ tl, busyPosture, onEnablePosture, onOpenSettings }) => {
  const heading = tl('ai.pureDormantTitle', 'Pure Mode — AI is Dormant');
  const description = tl(
    'ai.pureDormantDesc',
    'AI is dormant in Pure mode (0 threads, 0 RAM, 0 network sockets). Switch to Assist or Pilot to continue.'
  );

  return (
    <div
      role="region"
      aria-label={heading}
      data-ai-dormant="true"
      className="flex-1 min-h-0 flex flex-col items-center justify-center p-5 text-center gap-4 overflow-y-auto"
    >
      <div className="w-11 h-11 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-[var(--aether-border)] shadow-ae-rest flex items-center justify-center text-chrome-muted shrink-0">
        <ShieldOff className="w-5 h-5" />
      </div>

      <div className="flex flex-col gap-1.5 max-w-[260px]">
        <h2 className="text-body font-semibold text-chrome">{heading}</h2>
        <p className="text-caption text-chrome-muted leading-relaxed">{description}</p>
      </div>

      <div className="w-full max-w-[260px] flex flex-col gap-2">
        <button
          type="button"
          data-ai-posture="assist"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('assist')}
          className="w-full flex items-center gap-2.5 p-3 rounded-ae-lg bg-tonal-tile border border-[var(--aether-border)] hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Bot className="w-4 h-4 text-[var(--aether-tonal-teal)] shrink-0" />
          <div className="min-w-0">
            <div className="text-caption font-semibold text-chrome">
              {tl('ai.switchToAssist', 'Switch to Assist')}
            </div>
            <div className="text-micro text-chrome-muted leading-snug">
              {tl('ai.switchToAssistDesc', 'On-demand chat & summaries')}
            </div>
          </div>
        </button>

        <button
          type="button"
          data-ai-posture="pilot"
          disabled={busyPosture !== null}
          onClick={() => onEnablePosture('pilot')}
          className="w-full flex items-center gap-2.5 p-3 rounded-ae-lg bg-tonal-tile border border-[color-mix(in_srgb,var(--aether-tonal-indigo)_40%,transparent)] hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest text-start transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
        >
          <Cpu className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
          <div className="min-w-0">
            <div className="text-caption font-semibold text-[var(--aether-tonal-indigo)]">
              {tl('ai.switchToPilot', 'Switch to Pilot')}
            </div>
            <div className="text-micro text-chrome-muted leading-snug">
              {tl('ai.switchToPilotDesc', 'Tab tidy, memory & local agents')}
            </div>
          </div>
        </button>
      </div>

      <button
        type="button"
        onClick={onOpenSettings}
        className="btn-ghost px-3 py-1.5 rounded-ae-md inline-flex items-center gap-1.5 text-caption text-chrome-muted hover:text-chrome"
      >
        <Settings className="w-3.5 h-3.5 shrink-0" />
        <span>{tl('ai.openAiSettings', 'Open AI Settings')}</span>
      </button>
    </div>
  );
};
