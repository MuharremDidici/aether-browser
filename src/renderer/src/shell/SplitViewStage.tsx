import React, { Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { ReaderModeContent, SplitLayoutPreset, SplitViewState, Tab } from '@shared/types';
import { useApi } from '../store/useBrowserStore';
import { CapabilityGate } from '../store/CapabilityGate';
import { useI18n } from '../i18n';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { InternalPageRouter } from '../components/pages/InternalPageRouter';
import { isInternalUrl } from '../utils/format';
import { logIgnoredError } from '../utils/logIgnoredError';
import { LockedSpaceGate, ReaderOverlay } from './lazyComponents';

function clampRatio(val: number | undefined, min: number, max: number, fallback: number): number {
  if (typeof val !== 'number' || Number.isNaN(val)) return fallback;
  return Math.max(min, Math.min(max, val));
}

function isDocumentRtl(): boolean {
  return typeof document !== 'undefined' && document.documentElement?.dir === 'rtl';
}

type SplitRatioKey = 'ratio' | 'secondaryRatio' | 'crossRatio';
type SplitCssVarName = '--split-ratio' | '--split-r1' | '--split-r2' | '--split-rc';

interface MultiPaneBox {
  paneIndex: number;
  style: React.CSSProperties;
}

interface MultiPaneGutter {
  id: string;
  orientation: 'vertical' | 'horizontal';
  ratioKey: SplitRatioKey;
  cssVarName: SplitCssVarName;
  valueNow: number;
  minVal: number;
  maxVal: number;
  style: React.CSSProperties;
}

function buildMultiPaneLayout(
  layout: SplitLayoutPreset,
  ratio: number,
  secondaryRatio: number | undefined,
  crossRatio: number | undefined
): { r1: number; r2: number; rc: number; boxes: MultiPaneBox[]; gutters: MultiPaneGutter[] } {
  const r1 = clampRatio(ratio, 0.2, 0.8, 0.5);
  const r2 = clampRatio(secondaryRatio, Math.min(0.85, r1 + 0.15), 0.85, Math.max(0.66, r1 + 0.2));
  const rc = clampRatio(crossRatio, 0.2, 0.8, 0.5);

  if (layout === 'rows-2') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 0, insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-rows-2',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
        },
      ],
    };
  }

  if (layout === 'cols-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, bottom: 0, insetInlineStart: 0, width: 'calc((100% - 12px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r1) + 6px)', width: 'calc((100% - 12px) * (var(--split-r2) - var(--split-r1)))' } },
        { paneIndex: 2, style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r2) + 12px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-cols-3-a',
          orientation: 'vertical',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.15,
          maxVal: Math.max(0.2, r2 - 0.15),
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r1))', width: '6px' },
        },
        {
          id: 'gutter-cols-3-b',
          orientation: 'vertical',
          ratioKey: 'secondaryRatio',
          cssVarName: '--split-r2',
          valueNow: r2,
          minVal: Math.min(0.8, r1 + 0.15),
          maxVal: 0.85,
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 12px) * var(--split-r2) + 6px)', width: '6px' },
        },
      ],
    };
  }

  if (layout === 'rows-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 12px) * var(--split-r1))' } },
        { paneIndex: 1, style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r1) + 6px)', height: 'calc((100% - 12px) * (var(--split-r2) - var(--split-r1)))' } },
        { paneIndex: 2, style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r2) + 12px)', bottom: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-rows-3-a',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.15,
          maxVal: Math.max(0.2, r2 - 0.15),
          style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r1))', height: '6px' },
        },
        {
          id: 'gutter-rows-3-b',
          orientation: 'horizontal',
          ratioKey: 'secondaryRatio',
          cssVarName: '--split-r2',
          valueNow: r2,
          minVal: Math.min(0.8, r1 + 0.15),
          maxVal: 0.85,
          style: { insetInlineStart: 0, insetInlineEnd: 0, top: 'calc((100% - 12px) * var(--split-r2) + 6px)', height: '6px' },
        },
      ],
    };
  }

  if (layout === 'main-left-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-rc))' } },
        { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-main-left-v',
          orientation: 'vertical',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1))', width: '6px' },
        },
        {
          id: 'gutter-main-left-h',
          orientation: 'horizontal',
          ratioKey: 'crossRatio',
          cssVarName: '--split-rc',
          valueNow: rc,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-rc))', insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: '6px' },
        },
      ],
    };
  }

  if (layout === 'main-top-3') {
    return {
      r1,
      r2,
      rc,
      boxes: [
        { paneIndex: 0, style: { top: 0, insetInlineStart: 0, insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-r1))' } },
        { paneIndex: 1, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-rc))' } },
        { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-rc) + 6px)', insetInlineEnd: 0 } },
      ],
      gutters: [
        {
          id: 'gutter-main-top-h',
          orientation: 'horizontal',
          ratioKey: 'ratio',
          cssVarName: '--split-r1',
          valueNow: r1,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
        },
        {
          id: 'gutter-main-top-v',
          orientation: 'vertical',
          ratioKey: 'crossRatio',
          cssVarName: '--split-rc',
          valueNow: rc,
          minVal: 0.2,
          maxVal: 0.8,
          style: { top: 'calc((100% - 6px) * var(--split-r1) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-rc))', width: '6px' },
        },
      ],
    };
  }

  return {
    r1,
    r2,
    rc,
    boxes: [
      { paneIndex: 0, style: { top: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))', height: 'calc((100% - 6px) * var(--split-rc))' } },
      { paneIndex: 1, style: { top: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0, height: 'calc((100% - 6px) * var(--split-rc))' } },
      { paneIndex: 2, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 0, width: 'calc((100% - 6px) * var(--split-r1))' } },
      { paneIndex: 3, style: { top: 'calc((100% - 6px) * var(--split-rc) + 6px)', bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1) + 6px)', insetInlineEnd: 0 } },
    ],
    gutters: [
      {
        id: 'gutter-grid-4-v',
        orientation: 'vertical',
        ratioKey: 'ratio',
        cssVarName: '--split-r1',
        valueNow: r1,
        minVal: 0.2,
        maxVal: 0.8,
        style: { top: 0, bottom: 0, insetInlineStart: 'calc((100% - 6px) * var(--split-r1))', width: '6px' },
      },
      {
        id: 'gutter-grid-4-h',
        orientation: 'horizontal',
        ratioKey: 'crossRatio',
        cssVarName: '--split-rc',
        valueNow: rc,
        minVal: 0.2,
        maxVal: 0.8,
        style: { top: 'calc((100% - 6px) * var(--split-rc))', insetInlineStart: 0, insetInlineEnd: 0, height: '6px' },
      },
    ],
  };
}

interface GutterDragConfig {
  orientation: 'vertical' | 'horizontal';
  cssVarName: SplitCssVarName;
  initialVal: number;
  minVal: number;
  maxVal: number;
  sendRatio: (nextVal: number) => Promise<unknown>;
  scope: string;
}

/**
 * Shared pointer-drag controller for both `cols-2` and multi-pane split gutters (FE-07).
 * Updates CSS custom properties directly during 60fps drag to avoid React re-renders.
 */
function useGutterDrag(viewportRef: React.RefObject<HTMLDivElement | null>) {
  const dragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      dragCleanupRef.current?.();
      dragCleanupRef.current = null;
    };
  }, []);

  return useCallback(
    (e: React.PointerEvent<HTMLDivElement>, cfg: GutterDragConfig) => {
      if (e.button !== 0) return;
      const vp = viewportRef.current;
      if (!vp) return;
      const rect = vp.getBoundingClientRect();
      const isVerticalGutter = cfg.orientation === 'vertical';
      if (isVerticalGutter ? rect.width <= 0 : rect.height <= 0) return;

      e.preventDefault();
      dragCleanupRef.current?.();
      const dividerEl = e.currentTarget;
      const pointerId = e.pointerId;
      try {
        dividerEl.setPointerCapture(pointerId);
      } catch (err) {
        logIgnoredError('SplitViewStage.setPointerCapture', err);
      }

      let raf = 0;
      let dragging = true;
      const { initialVal, minVal, maxVal, cssVarName, sendRatio, scope } = cfg;
      let pendingVal = initialVal;
      let lastSentVal = initialVal;
      let ipcInFlight = false;
      let moved = false;

      const sendLiveVal = (val: number) => {
        if (val === lastSentVal) return;
        lastSentVal = val;
        ipcInFlight = true;
        void sendRatio(val)
          .catch((err) => logIgnoredError(`${scope}.live`, err))
          .finally(() => {
            ipcInFlight = false;
            if (dragging && pendingVal !== lastSentVal) {
              sendLiveVal(pendingVal);
            }
          });
      };

      const applyRatioFrame = () => {
        raf = 0;
        vp.style.setProperty(cssVarName, String(pendingVal));
        dividerEl.setAttribute('aria-valuenow', String(Math.round(pendingVal * 100)));
        if (dragging && !ipcInFlight && pendingVal !== lastSentVal) {
          sendLiveVal(pendingVal);
        }
      };

      const onMove = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const raw = isVerticalGutter
          ? isDocumentRtl()
            ? (rect.right - ev.clientX) / rect.width
            : (ev.clientX - rect.left) / rect.width
          : (ev.clientY - rect.top) / rect.height;
        const nextVal = Number(Math.max(minVal, Math.min(maxVal, raw)).toFixed(3));
        if (nextVal !== pendingVal) {
          moved = true;
          pendingVal = nextVal;
        }
        if (!raf) {
          raf = window.requestAnimationFrame(applyRatioFrame);
        }
      };

      const cleanup = () => {
        dragging = false;
        if (raf) {
          window.cancelAnimationFrame(raf);
          raf = 0;
        }
        window.removeEventListener('pointermove', onMove, true);
        window.removeEventListener('pointerup', onUp, true);
        window.removeEventListener('pointercancel', onCancel, true);
        window.removeEventListener('blur', onCancel);
        try {
          if (dividerEl.hasPointerCapture?.(pointerId)) {
            dividerEl.releasePointerCapture(pointerId);
          }
        } catch (err) {
          logIgnoredError('SplitViewStage.releasePointerCapture', err);
        }
        if (dragCleanupRef.current === cleanup) {
          dragCleanupRef.current = null;
        }
      };

      const onUp = (ev: PointerEvent) => {
        if (ev.pointerId !== pointerId) return;
        const finalVal = pendingVal;
        const didMove = moved && (finalVal !== initialVal || lastSentVal !== finalVal);
        cleanup();
        if (didMove) {
          vp.style.setProperty(cssVarName, String(finalVal));
          dividerEl.setAttribute('aria-valuenow', String(Math.round(finalVal * 100)));
          if (lastSentVal !== finalVal) {
            lastSentVal = finalVal;
            void sendRatio(finalVal).catch((err) => logIgnoredError(`${scope}.commit`, err));
          }
        } else {
          vp.style.setProperty(cssVarName, String(initialVal));
          dividerEl.setAttribute('aria-valuenow', String(Math.round(initialVal * 100)));
        }
      };

      const onCancel = (ev?: Event) => {
        if (ev && 'pointerId' in ev && (ev as PointerEvent).pointerId !== pointerId) {
          return;
        }
        const needsRollback = lastSentVal !== initialVal;
        cleanup();
        vp.style.setProperty(cssVarName, String(initialVal));
        dividerEl.setAttribute('aria-valuenow', String(Math.round(initialVal * 100)));
        if (needsRollback) {
          lastSentVal = initialVal;
          void sendRatio(initialVal).catch((err) => logIgnoredError(`${scope}.rollback`, err));
        }
      };

      dragCleanupRef.current = cleanup;
      window.addEventListener('pointermove', onMove, true);
      window.addEventListener('pointerup', onUp, true);
      window.addEventListener('pointercancel', onCancel, true);
      window.addEventListener('blur', onCancel);
    },
    [viewportRef]
  );
}

export interface SplitViewStageProps {
  edgeToEdge: boolean;
  useFramedCanvas: boolean;
  isPrivateMode: boolean;
  isFullScreen: boolean;
  isSplitActive: boolean;
  isActiveWorkspaceLocked?: boolean;
  splitView: SplitViewState;
  splitPaneSlots?: Array<{ paneIndex: number; tab: Tab | null }>;
  activeTab: Tab | null;
  leftSplitTab: Tab | null;
  rightSplitTab: Tab | null;
  showInternalPage: boolean;
  readerContent: ReaderModeContent | null;
  viewportRef: React.RefObject<HTMLDivElement | null>;
  bindViewportRef: (node: HTMLDivElement | null) => void;
}

export const SplitViewStage: React.FC<SplitViewStageProps> = React.memo(
  ({
    edgeToEdge,
    useFramedCanvas,
    isPrivateMode,
    isFullScreen,
    isSplitActive,
    isActiveWorkspaceLocked = false,
    splitView,
    splitPaneSlots = [],
    activeTab,
    leftSplitTab,
    rightSplitTab,
    showInternalPage,
    readerContent,
    viewportRef,
    bindViewportRef,
  }) => {
    const api = useApi();
    const { t } = useI18n();
    const [internalResetKey, setInternalResetKey] = useState(0);
    const startGutterDrag = useGutterDrag(viewportRef);

    const splitRatio = clampRatio(splitView.ratio, 0.2, 0.8, 0.5);
    const splitLayout: SplitLayoutPreset = splitView.layout ?? 'cols-2';
    const isDefaultTwoColSplit = splitLayout === 'cols-2';

    const multiPaneGeometry = useMemo(
      () =>
        isSplitActive && !isDefaultTwoColSplit
          ? buildMultiPaneLayout(
              splitLayout,
              splitView.ratio,
              splitView.secondaryRatio,
              splitView.crossRatio
            )
          : null,
      [
        isSplitActive,
        isDefaultTwoColSplit,
        splitLayout,
        splitView.ratio,
        splitView.secondaryRatio,
        splitView.crossRatio,
      ]
    );

    const viewportVars = useMemo<React.CSSProperties>(
      () =>
        ({
          '--split-ratio': String(splitRatio),
          '--split-r1': String(multiPaneGeometry?.r1 ?? splitRatio),
          '--split-r2': String(multiPaneGeometry?.r2 ?? 0.66),
          '--split-rc': String(multiPaneGeometry?.rc ?? 0.5),
        }) as React.CSSProperties,
      [splitRatio, multiPaneGeometry?.r1, multiPaneGeometry?.r2, multiPaneGeometry?.rc]
    );

    return (
      <main
        data-aether-split-backdrop={isSplitActive ? 'true' : undefined}
        className={`relative flex-1 min-w-0 h-full flex flex-col overflow-hidden bg-[var(--aether-bg)] ${
          edgeToEdge
            ? ''
            : useFramedCanvas
              ? `aether-stage-frame ${
                  isPrivateMode ? 'border-[var(--aether-private-border)]' : ''
                }`
              : isPrivateMode
                ? 'border-t border-[var(--aether-private-border)]'
                : 'border-t border-chrome'
        }`}
      >
        <div
          ref={bindViewportRef}
          data-aether-split-backdrop={isSplitActive ? 'true' : undefined}
          style={viewportVars}
          className={`relative flex-1 min-w-0 w-full h-full overflow-hidden ${
            isSplitActive ? 'bg-[var(--aether-bg)]' : ''
          }`}
        >
          {isActiveWorkspaceLocked ? (
            <div data-aether-internal-root="true" className="relative w-full h-full overflow-hidden">
              <CapabilityGate when={(caps) => caps.biometricSpaceLockEnabled || Boolean(isActiveWorkspaceLocked)}>
                <Suspense fallback={null}>
                  <LockedSpaceGate />
                </Suspense>
              </CapabilityGate>
            </div>
          ) : isSplitActive ? (
            isDefaultTwoColSplit ? (
              <>
                {leftSplitTab && isInternalUrl(leftSplitTab.url) && (
                  <div
                    data-aether-internal-root="true"
                    data-split-pane="left"
                    data-pane-tab-id={leftSplitTab.id}
                    onMouseDown={() => {
                      if (splitView.activePane !== 'left') {
                        void api.splitView.setActivePane('left');
                      }
                    }}
                    style={{ width: 'calc((100% - 6px) * var(--split-ratio))' }}
                    className="absolute top-0 bottom-0 start-0 overflow-hidden bg-chrome-bg"
                  >
                    <ErrorBoundary
                      key={`split-left-${leftSplitTab.id}-${internalResetKey}`}
                      title={t('error.pageTitle')}
                      description={t('error.genericDesc')}
                      reloadLabel={t('toolbar.reload')}
                      onReset={() => setInternalResetKey((k) => k + 1)}
                    >
                      <InternalPageRouter url={leftSplitTab.url} tabId={leftSplitTab.id} />
                    </ErrorBoundary>
                  </div>
                )}

                {rightSplitTab && isInternalUrl(rightSplitTab.url) && (
                  <div
                    data-aether-internal-root="true"
                    data-split-pane="right"
                    data-pane-tab-id={rightSplitTab.id}
                    onMouseDown={() => {
                      if (splitView.activePane !== 'right') {
                        void api.splitView.setActivePane('right');
                      }
                    }}
                    style={{ insetInlineStart: 'calc((100% - 6px) * var(--split-ratio) + 6px)' }}
                    className="absolute top-0 bottom-0 end-0 overflow-hidden bg-chrome-bg"
                  >
                    <ErrorBoundary
                      key={`split-right-${rightSplitTab.id}-${internalResetKey}`}
                      title={t('error.pageTitle')}
                      description={t('error.genericDesc')}
                      reloadLabel={t('toolbar.reload')}
                      onReset={() => setInternalResetKey((k) => k + 1)}
                    >
                      <InternalPageRouter url={rightSplitTab.url} tabId={rightSplitTab.id} />
                    </ErrorBoundary>
                  </div>
                )}
              </>
            ) : (
              <>
                {multiPaneGeometry?.boxes.map((box) => {
                  const slot = splitPaneSlots[box.paneIndex];
                  const paneTab = slot?.tab;
                  if (!paneTab || !isInternalUrl(paneTab.url)) return null;
                  return (
                    <div
                      key={`split-pane-${box.paneIndex}-${paneTab.id}`}
                      data-aether-internal-root="true"
                      data-split-pane={String(box.paneIndex)}
                      data-pane-tab-id={paneTab.id}
                      style={box.style}
                      onMouseDown={() => {
                        if (splitView.activePaneIndex !== box.paneIndex) {
                          void api.splitView.setActivePane(box.paneIndex);
                        }
                      }}
                      className="absolute overflow-hidden bg-chrome-bg"
                    >
                      <ErrorBoundary
                        key={`split-pane-eb-${box.paneIndex}-${paneTab.id}-${internalResetKey}`}
                        title={t('error.pageTitle')}
                        description={t('error.genericDesc')}
                        reloadLabel={t('toolbar.reload')}
                        onReset={() => setInternalResetKey((k) => k + 1)}
                      >
                        <InternalPageRouter url={paneTab.url} tabId={paneTab.id} />
                      </ErrorBoundary>
                    </div>
                  );
                })}
              </>
            )
          ) : showInternalPage ? (
            <div
              data-aether-internal-root="true"
              data-pane-tab-id={activeTab?.id ?? undefined}
              className="w-full h-full overflow-hidden"
            >
              <ErrorBoundary
                key={`internal-${activeTab?.id ?? 'none'}-${internalResetKey}`}
                title={t('error.pageTitle')}
                description={t('error.genericDesc')}
                reloadLabel={t('toolbar.reload')}
                onReset={() => setInternalResetKey((k) => k + 1)}
              >
                <InternalPageRouter url={activeTab?.url ?? 'aether://newtab'} tabId={activeTab?.id} />
              </ErrorBoundary>
            </div>
          ) : (
            <div className="relative w-full h-full bg-chrome-bg overflow-hidden" />
          )}

          {!isActiveWorkspaceLocked && isSplitActive && !isFullScreen && (
            isDefaultTwoColSplit ? (
              <div
                role="separator"
                tabIndex={0}
                data-split-gutter="cols-2"
                aria-orientation="vertical"
                aria-label={t('split.dragToResize')}
                aria-valuenow={Math.round(splitRatio * 100)}
                aria-valuemin={20}
                aria-valuemax={80}
                title={t('split.dragToResize')}
                onDoubleClick={() => {
                  viewportRef.current?.style.setProperty('--split-ratio', '0.5');
                  void api.splitView
                    .setRatio(0.5)
                    .catch((err) => logIgnoredError('SplitViewStage.resetRatio', err));
                }}
                onKeyDown={(e) => {
                  const delta = isDocumentRtl() ? -0.05 : 0.05;
                  if (e.key === 'ArrowLeft') {
                    e.preventDefault();
                    void api.splitView.setRatio(
                      Math.max(0.2, Math.min(0.8, Number((splitRatio - delta).toFixed(3))))
                    );
                  } else if (e.key === 'ArrowRight') {
                    e.preventDefault();
                    void api.splitView.setRatio(
                      Math.max(0.2, Math.min(0.8, Number((splitRatio + delta).toFixed(3))))
                    );
                  } else if (e.key === 'Home') {
                    e.preventDefault();
                    void api.splitView.setRatio(0.2);
                  } else if (e.key === 'End') {
                    e.preventDefault();
                    void api.splitView.setRatio(0.8);
                  }
                }}
                onPointerDown={(e) =>
                  startGutterDrag(e, {
                    orientation: 'vertical',
                    cssVarName: '--split-ratio',
                    initialVal: splitRatio,
                    minVal: 0.2,
                    maxVal: 0.8,
                    sendRatio: (nextVal) => api.splitView.setRatio(nextVal),
                    scope: 'SplitViewStage.cols2Drag',
                  })
                }
                className="group absolute top-0 bottom-0 z-chromeOverlay w-[6px] cursor-col-resize flex items-center justify-center bg-[var(--aether-bg)] focus-visible:outline-none transition-colors"
                style={{
                  insetInlineStart: 'calc((100% - 6px) * var(--split-ratio))',
                }}
              >
                <span
                  aria-hidden="true"
                  className="pointer-events-none absolute inset-0 bg-transparent group-hover:bg-accent/25 group-focus-visible:bg-accent/35 transition-colors"
                />
                <span className="relative w-[2px] h-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors" />
              </div>
            ) : (
              multiPaneGeometry?.gutters.map((gutter) => {
                const isVerticalGutter = gutter.orientation === 'vertical';
                const sendGutterRatio = (nextVal: number): Promise<unknown> => {
                  const clamped = Number(
                    Math.max(gutter.minVal, Math.min(gutter.maxVal, nextVal)).toFixed(3)
                  );
                  if (api.splitView.setRatios) {
                    return api.splitView.setRatios({ [gutter.ratioKey]: clamped });
                  }
                  if (gutter.ratioKey === 'ratio') {
                    return api.splitView.setRatio(clamped);
                  }
                  return Promise.resolve();
                };
                const commitGutterValue = (nextVal: number) => {
                  const clamped = Number(
                    Math.max(gutter.minVal, Math.min(gutter.maxVal, nextVal)).toFixed(3)
                  );
                  viewportRef.current?.style.setProperty(gutter.cssVarName, String(clamped));
                  void sendGutterRatio(clamped).catch((err) =>
                    logIgnoredError(`SplitViewStage.${gutter.id}.commit`, err)
                  );
                };
                return (
                  <div
                    key={gutter.id}
                    role="separator"
                    tabIndex={0}
                    data-split-gutter={gutter.id}
                    aria-orientation={gutter.orientation}
                    aria-label={t('split.dragToResize')}
                    aria-valuenow={Math.round(gutter.valueNow * 100)}
                    aria-valuemin={Math.round(gutter.minVal * 100)}
                    aria-valuemax={Math.round(gutter.maxVal * 100)}
                    title={t('split.dragToResize')}
                    onDoubleClick={() =>
                      commitGutterValue(gutter.ratioKey === 'secondaryRatio' ? 0.66 : 0.5)
                    }
                    onKeyDown={(e) => {
                      const vDelta = isDocumentRtl() ? -0.05 : 0.05;
                      if (isVerticalGutter && e.key === 'ArrowLeft') {
                        e.preventDefault();
                        commitGutterValue(gutter.valueNow - vDelta);
                      } else if (isVerticalGutter && e.key === 'ArrowRight') {
                        e.preventDefault();
                        commitGutterValue(gutter.valueNow + vDelta);
                      } else if (!isVerticalGutter && e.key === 'ArrowUp') {
                        e.preventDefault();
                        commitGutterValue(gutter.valueNow - 0.05);
                      } else if (!isVerticalGutter && e.key === 'ArrowDown') {
                        e.preventDefault();
                        commitGutterValue(gutter.valueNow + 0.05);
                      } else if (e.key === 'Home') {
                        e.preventDefault();
                        commitGutterValue(gutter.minVal);
                      } else if (e.key === 'End') {
                        e.preventDefault();
                        commitGutterValue(gutter.maxVal);
                      }
                    }}
                    onPointerDown={(e) =>
                      startGutterDrag(e, {
                        orientation: gutter.orientation,
                        cssVarName: gutter.cssVarName,
                        initialVal: gutter.valueNow,
                        minVal: gutter.minVal,
                        maxVal: gutter.maxVal,
                        sendRatio: sendGutterRatio,
                        scope: `SplitViewStage.${gutter.id}`,
                      })
                    }
                    style={gutter.style}
                    className={`group absolute z-chromeOverlay flex items-center justify-center bg-[var(--aether-bg)] focus-visible:outline-none transition-colors ${
                      isVerticalGutter ? 'cursor-col-resize' : 'cursor-row-resize'
                    }`}
                  >
                    <span
                      aria-hidden="true"
                      className="pointer-events-none absolute inset-0 bg-transparent group-hover:bg-accent/25 group-focus-visible:bg-accent/35 transition-colors"
                    />
                    <span
                      className={
                        isVerticalGutter
                          ? 'relative w-[2px] h-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors'
                          : 'relative h-[2px] w-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors'
                      }
                    />
                  </div>
                );
              })
            )
          )}

          {/* Dynamic-offset Reader View mounted cleanly inside viewport */}
          <Suspense fallback={null}>{readerContent && <ReaderOverlay />}</Suspense>
        </div>
      </main>
    );
  }
);
SplitViewStage.displayName = 'SplitViewStage';
