import React, { Suspense, useEffect, useRef, useState } from 'react';
import type { ReaderModeContent, SplitViewState, Tab } from '@shared/types';
import { useApi } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { InternalPageRouter } from '../components/pages/InternalPageRouter';
import { isInternalUrl } from '../utils/format';
import { ReaderOverlay } from './lazyComponents';

export interface SplitViewStageProps {
  edgeToEdge: boolean;
  useFramedCanvas: boolean;
  isPrivateMode: boolean;
  isFullScreen: boolean;
  isSplitActive: boolean;
  splitView: SplitViewState;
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
    splitView,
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
    const splitDragCleanupRef = useRef<(() => void) | null>(null);
    const [internalResetKey, setInternalResetKey] = useState(0);

    useEffect(() => {
      return () => {
        splitDragCleanupRef.current?.();
      };
    }, []);

    const splitRatio = splitView.ratio;

    return (
      <main
        className={`relative flex-1 min-w-0 h-full flex flex-col overflow-hidden bg-chrome-bg ${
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
          style={{ '--split-ratio': String(splitRatio) } as React.CSSProperties}
          className="relative flex-1 min-w-0 w-full h-full overflow-hidden"
        >
          {isSplitActive ? (
            <>
              {leftSplitTab && isInternalUrl(leftSplitTab.url) && (
                <div
                  data-aether-internal-root="true"
                  onMouseDown={() => {
                    if (splitView.activePane !== 'left') {
                      void api.splitView.setActivePane('left');
                    }
                  }}
                  style={{ width: 'calc((100% - 6px) * var(--split-ratio))' }}
                  className="absolute top-0 bottom-0 left-0 overflow-hidden bg-chrome-bg"
                >
                  <ErrorBoundary
                    key={`split-left-${leftSplitTab.id}-${internalResetKey}`}
                    title={t('error.pageTitle')}
                    description={t('error.genericDesc')}
                    reloadLabel={t('toolbar.reload')}
                    onReset={() => setInternalResetKey((k) => k + 1)}
                  >
                    <InternalPageRouter url={leftSplitTab.url} />
                  </ErrorBoundary>
                </div>
              )}

              {rightSplitTab && isInternalUrl(rightSplitTab.url) && (
                <div
                  data-aether-internal-root="true"
                  onMouseDown={() => {
                    if (splitView.activePane !== 'right') {
                      void api.splitView.setActivePane('right');
                    }
                  }}
                  style={{ left: 'calc((100% - 6px) * var(--split-ratio) + 6px)' }}
                  className="absolute top-0 bottom-0 right-0 overflow-hidden bg-chrome-bg"
                >
                  <ErrorBoundary
                    key={`split-right-${rightSplitTab.id}-${internalResetKey}`}
                    title={t('error.pageTitle')}
                    description={t('error.genericDesc')}
                    reloadLabel={t('toolbar.reload')}
                    onReset={() => setInternalResetKey((k) => k + 1)}
                  >
                    <InternalPageRouter url={rightSplitTab.url} />
                  </ErrorBoundary>
                </div>
              )}
            </>
          ) : showInternalPage ? (
            <div data-aether-internal-root="true" className="w-full h-full overflow-hidden">
              <ErrorBoundary
                key={`internal-${activeTab?.id ?? 'none'}-${internalResetKey}`}
                title={t('error.pageTitle')}
                description={t('error.genericDesc')}
                reloadLabel={t('toolbar.reload')}
                onReset={() => setInternalResetKey((k) => k + 1)}
              >
                <InternalPageRouter url={activeTab?.url ?? 'aether://newtab'} />
              </ErrorBoundary>
            </div>
          ) : (
            <div className="relative w-full h-full bg-chrome-bg overflow-hidden" />
          )}

          {isSplitActive && !isFullScreen && (
            <div
              role="separator"
              tabIndex={0}
              aria-orientation="vertical"
              aria-label={t('split.dragToResize')}
              aria-valuenow={Math.round(splitRatio * 100)}
              aria-valuemin={20}
              aria-valuemax={80}
              title={t('split.dragToResize')}
              onDoubleClick={() => {
                viewportRef.current?.style.setProperty('--split-ratio', '0.5');
                void api.splitView.setRatio(0.5);
              }}
              onKeyDown={(e) => {
                if (e.key === 'ArrowLeft') {
                  e.preventDefault();
                  void api.splitView.setRatio(
                    Math.max(0.2, Number((splitRatio - 0.05).toFixed(3)))
                  );
                } else if (e.key === 'ArrowRight') {
                  e.preventDefault();
                  void api.splitView.setRatio(
                    Math.min(0.8, Number((splitRatio + 0.05).toFixed(3)))
                  );
                } else if (e.key === 'Home') {
                  e.preventDefault();
                  void api.splitView.setRatio(0.2);
                } else if (e.key === 'End') {
                  e.preventDefault();
                  void api.splitView.setRatio(0.8);
                }
              }}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                const vp = viewportRef.current;
                if (!vp) return;
                const cachedRect = vp.getBoundingClientRect();
                if (cachedRect.width <= 0) return;
                e.preventDefault();
                splitDragCleanupRef.current?.();
                const dividerEl = e.currentTarget;
                const pointerId = e.pointerId;
                try {
                  dividerEl.setPointerCapture(pointerId);
                } catch {
                  // ignore synthetic events
                }

                let raf = 0;
                let dragging = true;
                const initialRatio = splitView.ratio;
                let pendingRatio = initialRatio;
                let lastSentRatio = initialRatio;
                let ipcInFlight = false;
                let moved = false;

                const sendLiveRatio = (ratio: number) => {
                  if (ratio === lastSentRatio) return;
                  lastSentRatio = ratio;
                  ipcInFlight = true;
                  void api.splitView
                    .setRatio(ratio)
                    .catch(() => {})
                    .finally(() => {
                      ipcInFlight = false;
                      if (dragging && pendingRatio !== lastSentRatio) {
                        sendLiveRatio(pendingRatio);
                      }
                    });
                };

                const applyRatioFrame = () => {
                  raf = 0;
                  vp.style.setProperty('--split-ratio', String(pendingRatio));
                  dividerEl.setAttribute('aria-valuenow', String(Math.round(pendingRatio * 100)));
                  if (dragging && !ipcInFlight && pendingRatio !== lastSentRatio) {
                    sendLiveRatio(pendingRatio);
                  }
                };

                const onMove = (ev: PointerEvent) => {
                  if (ev.pointerId !== pointerId) return;
                  const raw = (ev.clientX - cachedRect.left) / cachedRect.width;
                  const nextRatio = Math.max(0.2, Math.min(0.8, Number(raw.toFixed(3))));
                  if (nextRatio !== pendingRatio) {
                    moved = true;
                    pendingRatio = nextRatio;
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
                  } catch {
                    // ignore
                  }
                  if (splitDragCleanupRef.current === cleanup) {
                    splitDragCleanupRef.current = null;
                  }
                };

                const onUp = (ev: PointerEvent) => {
                  if (ev.pointerId !== pointerId) return;
                  const finalR = pendingRatio;
                  const didMove = moved && (finalR !== initialRatio || lastSentRatio !== finalR);
                  cleanup();
                  if (didMove) {
                    vp.style.setProperty('--split-ratio', String(finalR));
                    dividerEl.setAttribute('aria-valuenow', String(Math.round(finalR * 100)));
                    if (lastSentRatio !== finalR) {
                      lastSentRatio = finalR;
                      void api.splitView.setRatio(finalR).catch(() => {});
                    }
                  } else {
                    vp.style.setProperty('--split-ratio', String(initialRatio));
                    dividerEl.setAttribute('aria-valuenow', String(Math.round(initialRatio * 100)));
                  }
                };

                const onCancel = (ev?: Event) => {
                  if (ev && 'pointerId' in ev && (ev as PointerEvent).pointerId !== pointerId) {
                    return;
                  }
                  const needsRollback = lastSentRatio !== initialRatio;
                  cleanup();
                  vp.style.setProperty('--split-ratio', String(initialRatio));
                  dividerEl.setAttribute('aria-valuenow', String(Math.round(initialRatio * 100)));
                  if (needsRollback) {
                    lastSentRatio = initialRatio;
                    void api.splitView.setRatio(initialRatio).catch(() => {});
                  }
                };

                splitDragCleanupRef.current = cleanup;
                window.addEventListener('pointermove', onMove, true);
                window.addEventListener('pointerup', onUp, true);
                window.addEventListener('pointercancel', onCancel, true);
                window.addEventListener('blur', onCancel);
              }}
              className="group absolute top-0 bottom-0 z-20 w-[6px] cursor-col-resize flex items-center justify-center bg-chrome-bg/80 hover:bg-accent/25 focus-visible:outline-none focus-visible:bg-accent/35 transition-colors"
              style={{
                left: 'calc((100% - 6px) * var(--split-ratio))',
              }}
            >
              <span className="w-[2px] h-10 rounded-full bg-[var(--aether-border-strong)] group-hover:bg-accent transition-colors" />
            </div>
          )}

          {/* Dynamic-offset Reader View mounted cleanly inside viewport */}
          <Suspense fallback={null}>{readerContent && <ReaderOverlay />}</Suspense>
        </div>
      </main>
    );
  }
);
SplitViewStage.displayName = 'SplitViewStage';
