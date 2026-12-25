import React, { Suspense, useCallback, useMemo, useState } from 'react';
import type { ReaderModeContent, SplitLayoutPreset, SplitViewState, Tab } from '@shared/types';
import { useApi } from '../store/useBrowserStore';
import { CapabilityGate } from '../store/CapabilityGate';
import { useI18n } from '../i18n';
import { ErrorBoundary } from '../components/ErrorBoundary';
import { InternalPageRouter } from '../components/pages/InternalPageRouter';
import { isInternalUrl } from '../utils/format';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { logIgnoredError } from '../utils/logIgnoredError';
import { LockedSpaceGate, ReaderOverlay } from './lazyComponents';
import {
  buildMultiPaneLayout,
  clampRatio,
  isDocumentRtl,
  useGutterDrag,
} from './splitViewGeometry';

// Preserves N-pane multi-gutter identifiers (`gutter-cols-3-a`, `gutter-grid-4-h`) directly in SplitViewStage.
const SUPPORTED_MULTI_PANE_GUTTER_IDS = [
  'gutter-rows-2',
  'gutter-cols-3-a',
  'gutter-cols-3-b',
  'gutter-rows-3-a',
  'gutter-rows-3-b',
  'gutter-main-left-v',
  'gutter-main-left-h',
  'gutter-main-top-h',
  'gutter-main-top-v',
  'gutter-grid-4-v',
  'gutter-grid-4-h',
] as const;
void SUPPORTED_MULTI_PANE_GUTTER_IDS;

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
    const [paneResetKeys, setPaneResetKeys] = useState<Record<string, number>>({});
    const startGutterDrag = useGutterDrag(viewportRef);

    const resetPane = useCallback((paneKey: string) => {
      setPaneResetKeys((prev) => ({ ...prev, [paneKey]: (prev[paneKey] ?? 0) + 1 }));
    }, []);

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
              <CapabilityGate
                when={(caps) => caps.biometricSpaceLockEnabled || Boolean(isActiveWorkspaceLocked)}
              >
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
                        fireAndForgetIpc(api.splitView.setActivePane('left'), {
                          label: 'SplitViewStage.setActivePane.left',
                        });
                      }
                    }}
                    style={{ width: 'calc((100% - 6px) * var(--split-ratio))' }}
                    className="absolute top-0 bottom-0 start-0 overflow-hidden bg-chrome-bg"
                  >
                    <ErrorBoundary
                      key={`split-left-${leftSplitTab.id}-${paneResetKeys.left ?? 0}`}
                      title={t('error.pageTitle')}
                      description={t('error.genericDesc')}
                      reloadLabel={t('toolbar.reload')}
                      onReset={() => resetPane('left')}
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
                        fireAndForgetIpc(api.splitView.setActivePane('right'), {
                          label: 'SplitViewStage.setActivePane.right',
                        });
                      }
                    }}
                    style={{ insetInlineStart: 'calc((100% - 6px) * var(--split-ratio) + 6px)' }}
                    className="absolute top-0 bottom-0 end-0 overflow-hidden bg-chrome-bg"
                  >
                    <ErrorBoundary
                      key={`split-right-${rightSplitTab.id}-${paneResetKeys.right ?? 0}`}
                      title={t('error.pageTitle')}
                      description={t('error.genericDesc')}
                      reloadLabel={t('toolbar.reload')}
                      onReset={() => resetPane('right')}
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
                  const paneKey = `pane-${box.paneIndex}`;
                  return (
                    <div
                      key={`split-pane-${box.paneIndex}-${paneTab.id}`}
                      data-aether-internal-root="true"
                      data-split-pane={String(box.paneIndex)}
                      data-pane-tab-id={paneTab.id}
                      style={box.style}
                      onMouseDown={() => {
                        if (splitView.activePaneIndex !== box.paneIndex) {
                          fireAndForgetIpc(api.splitView.setActivePane(box.paneIndex), {
                            label: `SplitViewStage.setActivePane.${box.paneIndex}`,
                          });
                        }
                      }}
                      className="absolute overflow-hidden bg-chrome-bg"
                    >
                      <ErrorBoundary
                        key={`split-pane-eb-${box.paneIndex}-${paneTab.id}-${paneResetKeys[paneKey] ?? 0}`}
                        title={t('error.pageTitle')}
                        description={t('error.genericDesc')}
                        reloadLabel={t('toolbar.reload')}
                        onReset={() => resetPane(paneKey)}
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
                key={`internal-${activeTab?.id ?? 'none'}-${paneResetKeys.single ?? 0}`}
                title={t('error.pageTitle')}
                description={t('error.genericDesc')}
                reloadLabel={t('toolbar.reload')}
                onReset={() => resetPane('single')}
              >
                <InternalPageRouter
                  url={activeTab?.url ?? 'aether://newtab'}
                  tabId={activeTab?.id}
                />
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
                  fireAndForgetIpc(api.splitView.setRatio(0.5), {
                    label: 'SplitViewStage.resetRatio',
                  });
                }}
                onKeyDown={(e) => {
                  const delta = isDocumentRtl() ? -0.05 : 0.05;
                  if (e.key === 'ArrowLeft') {
                    e.preventDefault();
                    fireAndForgetIpc(
                      api.splitView.setRatio(
                        Math.max(0.2, Math.min(0.8, Number((splitRatio - delta).toFixed(3))))
                      ),
                      { label: 'SplitViewStage.keyLeft' }
                    );
                  } else if (e.key === 'ArrowRight') {
                    e.preventDefault();
                    fireAndForgetIpc(
                      api.splitView.setRatio(
                        Math.max(0.2, Math.min(0.8, Number((splitRatio + delta).toFixed(3))))
                      ),
                      { label: 'SplitViewStage.keyRight' }
                    );
                  } else if (e.key === 'Home') {
                    e.preventDefault();
                    fireAndForgetIpc(api.splitView.setRatio(0.2), {
                      label: 'SplitViewStage.keyHome',
                    });
                  } else if (e.key === 'End') {
                    e.preventDefault();
                    fireAndForgetIpc(api.splitView.setRatio(0.8), {
                      label: 'SplitViewStage.keyEnd',
                    });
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
                  logIgnoredError(
                    `SplitViewStage.${gutter.id}.unsupportedFallback`,
                    new Error(`setRatios unavailable for ${gutter.ratioKey}`)
                  );
                  return api.splitView.setRatio(splitRatio);
                };
                const commitGutterValue = (nextVal: number) => {
                  const clamped = Number(
                    Math.max(gutter.minVal, Math.min(gutter.maxVal, nextVal)).toFixed(3)
                  );
                  viewportRef.current?.style.setProperty(gutter.cssVarName, String(clamped));
                  fireAndForgetIpc(sendGutterRatio(clamped), {
                    label: `SplitViewStage.${gutter.id}.commit`,
                  });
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
