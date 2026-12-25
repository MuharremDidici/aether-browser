import React, { useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Bot,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Columns2,
  GripVertical,
  Languages,
  LayoutGrid,
  Loader2,
  Maximize2,
  Pause,
  Pin,
  PinOff,
  Play,
  RotateCw,
  Search,
  Shield,
  SlidersHorizontal,
  X,
} from 'lucide-react';
import {
  useActiveTab,
  useApi,
  useModalOverlayState,
  useOverlayActions,
  usePopoverState,
  useSettingsCore,
  useSidebarState,
  useTabsList,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useWindowDragHandle } from '../hooks/useWindowDragHandle';
import { setControlCenterAnchorSource } from './popovers/usePopoverAnchor';
import { getDisplayTabTitle, getHostname } from '../utils/format';
import { isSplitViewShowingForTab } from '../utils/splitView';
import { getGroupColorHex, normalizeHexColor } from '../utils/theme';
import { TranslateStatesContext } from '../store/contexts';
import { deriveTranslateStatus, isTranslatableWebUrl } from '../utils/translate';
import { PrivateModeBadge } from './chrome/PrivateModeBadge';

export const ZenCommandIsland: React.FC = React.memo(() => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { tabs, workspaceTabs, activeWorkspace, splitView } = useTabsList();
  const { activeTab, activeTabId } = useActiveTab();
  const { zenMode } = useModalOverlayState();
  const { setZenMode, setCommandPaletteOpen, registerDismissHandler } = useOverlayActions();
  const { sidebarPanel, setSidebarPanel } = useSidebarState();
  const { activePopover, setActivePopover } = usePopoverState();
  const { showToast } = useToast();
  const { t } = useI18n();
  const translateStatesCtx = useContext(TranslateStatesContext);

  const [expanded, setExpanded] = useState(false);
  const [pinned, setPinned] = useState(false);
  const collapseTimerRef = useRef<number | null>(null);

  const clearCollapseTimer = useCallback(() => {
    if (collapseTimerRef.current !== null) {
      window.clearTimeout(collapseTimerRef.current);
      collapseTimerRef.current = null;
    }
  }, []);

  useEffect(() => clearCollapseTimer, [clearCollapseTimer]);

  useEffect(() => {
    if (!registerDismissHandler) return;
    return registerDismissHandler(() => {
      clearCollapseTimer();
      setPinned(false);
      setExpanded(false);
    });
  }, [registerDismissHandler, clearCollapseTimer]);

  const handleIslandMouseDown = useWindowDragHandle({
    onToggleMaximize: () => api.window.toggleMaximize(),
    tabId: activeTabId ?? undefined,
  });

  const isExpanded = expanded || pinned;

  useEffect(() => {
    if (!zenMode) {
      setExpanded(false);
      setPinned(false);
      return;
    }
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
    }
  }, [zenMode, isExpanded]);

  useEffect(() => {
    if (!zenMode || !isExpanded) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && activePopover === 'none') {
        clearCollapseTimer();
        setPinned(false);
        setExpanded(false);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [zenMode, isExpanded, activePopover, clearCollapseTimer]);

  const activeIdx = useMemo(() => {
    if (!activeTabId) return -1;
    return workspaceTabs.findIndex((tab) => tab.id === activeTabId);
  }, [workspaceTabs, activeTabId]);

  const nowPlayingTab = useMemo(
    () =>
      tabs.find((tab) => tab.isAudible) ??
      tabs.find((tab) => tab.mediaPaused) ??
      null,
    [tabs]
  );
  const isVerticalLayout = settings.tabLayout === 'vertical';
  const splitViewShowing = isSplitViewShowingForTab(splitView, activeTab?.id ?? activeTabId);
  const isPrivateMode = Boolean(activeTab?.isPrivate || activeWorkspace?.isPrivate);
  const activeTranslateState = activeTabId
    ? translateStatesCtx?.translateStates[activeTabId] ?? null
    : null;
  const translateStatus = deriveTranslateStatus(activeTranslateState);
  const isTranslateWebPage = isTranslatableWebUrl(activeTab?.url);

  if (!zenMode) return null;

  const wsColorHex = activeWorkspace
    ? normalizeHexColor(activeWorkspace.accentOverride) ?? getGroupColorHex(activeWorkspace.color)
    : '#2563eb';
  const host = activeTab ? getHostname(activeTab.url) : '';
  const displayLabel = host || (activeTab ? getDisplayTabTitle(activeTab, t) : 'Aether');
  const blockedCount = activeTab?.blockedCount ?? 0;

  const handleMouseEnter = () => {
    clearCollapseTimer();
    setExpanded(true);
  };

  const handleMouseLeave = () => {
    if (pinned) return;
    clearCollapseTimer();
    collapseTimerRef.current = window.setTimeout(() => {
      collapseTimerRef.current = null;
      setExpanded(false);
    }, 350);
  };

  const switchRelativeTab = (delta: number) => {
    if (workspaceTabs.length < 2 || activeIdx === -1) return;
    const next = workspaceTabs[(activeIdx + delta + workspaceTabs.length) % workspaceTabs.length];
    if (next) {
      void api.tabs.activate(next.id).catch(() => showToast(t('common.actionFailed'), 'error'));
    }
  };

  return (
    <div
      data-aether-cutout="true"
      data-aether-cutout-persistent="true"
      data-cutout-interactive={isExpanded ? 'true' : undefined}
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
      onMouseDown={handleIslandMouseDown}
      role="region"
      aria-label={t('newtab.onboardingZen')}
      className={`surface-popover aether-glass-popover fixed top-2 left-1/2 -translate-x-1/2 z-popover rounded-full bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-tonal-surface-high)] select-none transition-[opacity,transform,background-color] duration-ae-micro ease-ae-out ${
        isExpanded
          ? 'flex items-center gap-1 h-9 px-2 max-w-[calc(100vw-24px)] overflow-x-auto no-scrollbar'
          : 'flex items-center gap-2 h-7 px-3 cursor-pointer opacity-90 hover:opacity-100'
      }`}
    >
      {!isExpanded ? (
        <div className="flex items-center gap-1.5">
          {isPrivateMode && (
            <PrivateModeBadge variant="mini" align="center" />
          )}
          <button
            type="button"
            aria-expanded={false}
            onClick={() => setExpanded(true)}
            title={t('zen.hoverHint')}
            className="flex items-center gap-2 text-micro font-medium text-chrome max-w-[260px]"
          >
            <span
              aria-hidden="true"
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColorHex }}
            />
            <span className="truncate">{displayLabel}</span>
            {blockedCount > 0 && (
              <span className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-micro font-semibold tabular-nums shrink-0">
                <Shield className="w-2.5 h-2.5" />
                {blockedCount}
              </span>
            )}
            <ChevronDown className="w-3 h-3 text-chrome-muted shrink-0" />
          </button>
        </div>
      ) : (
        <>
          <span
            aria-hidden="true"
            title={t('zen.hoverHint')}
            className="flex items-center justify-center w-5 h-6 text-chrome-muted cursor-grab shrink-0"
          >
            <GripVertical className="w-3.5 h-3.5" />
          </span>

          <div className="app-no-drag flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              aria-label={t('toolbar.back')}
              disabled={!activeTab?.canGoBack}
              onClick={() =>
                activeTabId &&
                void Promise.resolve(api.tabs.goBack(activeTabId)).catch(() =>
                  showToast(t('common.actionFailed'), 'error')
                )
              }
              className="btn-ghost w-7 h-7"
            >
              <ArrowLeft className="w-3.5 h-3.5 rtl:rotate-180" />
            </button>
            <button
              type="button"
              aria-label={t('toolbar.forward')}
              disabled={!activeTab?.canGoForward}
              onClick={() =>
                activeTabId &&
                void Promise.resolve(api.tabs.goForward(activeTabId)).catch(() =>
                  showToast(t('common.actionFailed'), 'error')
                )
              }
              className="btn-ghost w-7 h-7"
            >
              <ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" />
            </button>
            <button
              type="button"
              aria-label={activeTab?.isLoading ? t('toolbar.stop') : t('toolbar.reload')}
              onClick={() => {
                if (!activeTabId) return;
                const op = activeTab?.isLoading
                  ? api.tabs.stop(activeTabId)
                  : api.tabs.reload(activeTabId, false);
                void Promise.resolve(op).catch(() =>
                  showToast(t('common.actionFailed'), 'error')
                );
              }}
              className="btn-ghost w-7 h-7"
            >
              {activeTab?.isLoading ? (
                <X className="w-3.5 h-3.5" />
              ) : (
                <RotateCw className="w-3.5 h-3.5" />
              )}
            </button>
          </div>

          {isPrivateMode && <PrivateModeBadge align="center" />}

          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            className="app-no-drag flex items-center gap-1.5 h-7 px-2.5 rounded-full bg-tonal-tile shadow-ae-rest hover:bg-[var(--aether-tonal-surface-high)] text-micro text-chrome max-w-[220px] min-w-[72px] sm:min-w-[110px] transition-colors"
          >
            <span
              className="w-2 h-2 rounded-full shrink-0"
              style={{ backgroundColor: wsColorHex }}
            />
            <Search className="w-3 h-3 text-chrome-muted shrink-0" />
            <span className="truncate flex-1 text-start">{displayLabel || t('zen.quickSearch')}</span>
          </button>

          {workspaceTabs.length > 1 && (
            <div className="app-no-drag flex items-center gap-0.5 px-1 rounded-full bg-tonal-tile shadow-ae-rest h-7 shrink-0">
              <button
                type="button"
                aria-label={t('tabs.previousTab')}
                title={t('tabs.previousTab')}
                onClick={() => switchRelativeTab(-1)}
                className="btn-ghost min-w-6 min-h-6 w-6 h-6"
              >
                <ChevronLeft className="w-3 h-3 rtl:rotate-180" />
              </button>
              <span className="text-micro font-mono tabular-nums text-chrome-muted px-1">
                {activeIdx + 1}/{workspaceTabs.length}
              </span>
              <button
                type="button"
                aria-label={t('tabs.nextTab')}
                title={t('tabs.nextTab')}
                onClick={() => switchRelativeTab(1)}
                className="btn-ghost min-w-6 min-h-6 w-6 h-6"
              >
                <ChevronRight className="w-3 h-3 rtl:rotate-180" />
              </button>
            </div>
          )}

          <div className="app-no-drag flex items-center gap-0.5 shrink-0">
            {nowPlayingTab && (
              <button
                type="button"
                aria-label={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                title={nowPlayingTab.mediaPaused ? t('media.play') : t('media.pause')}
                onClick={() =>
                  void api.media
                    .control(nowPlayingTab.id, nowPlayingTab.mediaPaused ? 'play' : 'pause')
                    .catch(() => showToast(t('common.actionFailed'), 'error'))
                }
                className="btn-ghost w-7 h-7 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]"
              >
                {nowPlayingTab.mediaPaused ? (
                  <Play className="w-3.5 h-3.5" />
                ) : (
                  <Pause className="w-3.5 h-3.5" />
                )}
              </button>
            )}
            <button
              type="button"
              aria-label={splitViewShowing ? t('split.exit') : t('toolbar.splitView')}
              aria-pressed={splitViewShowing}
              title={splitViewShowing ? t('split.exit') : t('toolbar.splitView')}
              onClick={() => {
                const op = splitViewShowing
                  ? api.splitView.disable()
                  : api.splitView.enable(activeTab?.id ?? activeTabId ?? undefined);
                void op.catch(() => showToast(t('common.actionFailed'), 'error'));
              }}
              className={`btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] ${splitViewShowing ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''}`}
            >
              <Columns2 className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              data-popover-trigger="translate"
              aria-label={t('toolbar.translate')}
              aria-expanded={activePopover === 'translate'}
              title={t('toolbar.translate')}
              disabled={!isTranslateWebPage && activePopover !== 'translate'}
              onClick={() =>
                setActivePopover(activePopover === 'translate' ? 'none' : 'translate')
              }
              className={`btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] disabled:opacity-40 ${
                translateStatus === 'error'
                  ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                  : activePopover === 'translate' ||
                      translateStatus === 'translating' ||
                      translateStatus === 'translated' ||
                      translateStatus === 'partial'
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : ''
              }`}
            >
              {translateStatus === 'translating' ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <Languages className="w-3.5 h-3.5" />
              )}
            </button>
            <button
              type="button"
              aria-label={t('ai.title')}
              aria-pressed={sidebarPanel === 'ai'}
              title={t('ai.title')}
              onClick={() => setSidebarPanel(sidebarPanel === 'ai' ? 'none' : 'ai')}
              className={`btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] ${sidebarPanel === 'ai' ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''}`}
            >
              <Bot className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              data-control-center-anchor="zen"
              aria-label={t('controlCenter.title')}
              aria-expanded={activePopover === 'control-center'}
              title={t('controlCenter.title')}
              onClick={() => {
                if (activePopover !== 'control-center') setControlCenterAnchorSource('zen');
                setActivePopover(activePopover === 'control-center' ? 'none' : 'control-center');
              }}
              className={`btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] ${
                activePopover === 'control-center' ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''
              }`}
            >
              <SlidersHorizontal className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              aria-label={
                isVerticalLayout
                  ? t('controlCenter.switchToTopGlass')
                  : t('controlCenter.switchToVertical')
              }
              title={
                isVerticalLayout
                  ? t('controlCenter.switchToTopGlass')
                  : t('controlCenter.switchToVertical')
              }
              onClick={() =>
                void api.settings
                  .update({
                    tabLayout: isVerticalLayout ? 'horizontal' : 'vertical',
                    chromeStyle: isVerticalLayout ? 'island' : 'spatial',
                  })
                  .catch(() => showToast(t('common.actionFailed'), 'error'))
              }
              className="btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)]"
            >
              <LayoutGrid className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              aria-label={pinned ? t('zen.unpinIsland') : t('zen.pinIsland')}
              title={pinned ? t('zen.unpinIsland') : t('zen.pinIsland')}
              aria-pressed={pinned}
              onClick={() => setPinned((p) => !p)}
              className={`btn-ghost w-7 h-7 rounded-ae-lg hover:bg-[var(--aether-tonal-surface-high)] ${pinned ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]' : ''}`}
            >
              {pinned ? <PinOff className="w-3.5 h-3.5" /> : <Pin className="w-3.5 h-3.5" />}
            </button>
            <button
              type="button"
              onClick={() => setZenMode(false)}
              className="inline-flex items-center gap-1 h-7 px-2.5 rounded-full bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 shrink-0 transition-opacity"
            >
              <Maximize2 className="w-3 h-3" />
              <span>{t('zen.exit')}</span>
            </button>
          </div>
        </>
      )}
    </div>
  );
});

ZenCommandIsland.displayName = 'ZenCommandIsland';
