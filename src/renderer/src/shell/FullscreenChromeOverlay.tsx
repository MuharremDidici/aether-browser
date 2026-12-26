import React, { Suspense, useCallback, useEffect, useRef, useState } from 'react';
import { Minimize2, X } from 'lucide-react';
import { useApi, useFindBarState, useOmniboxOverlay, useOverlayActions } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useLatestRef } from '../hooks/useLatestRef';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { UnifiedIslandBar } from '../components/UnifiedIslandBar';
import { HorizontalTabStrip } from '../components/chrome/HorizontalTabStrip';
import { AuraCaptionBar, FindBar, Titlebar, Toolbar } from './lazyComponents';

const FULLSCREEN_HINT_AUTO_HIDE_MS = 4500;

export interface FullscreenChromeOverlayProps {
  isFullScreen: boolean;
  chromeRevealed: boolean;
  setChromeRevealed: React.Dispatch<React.SetStateAction<boolean>>;
  useVerticalAura: boolean;
  useIslandHeader: boolean;
  pinned?: boolean;
}

/**
 * Fullscreen (F11) ergonomic overlay:
 * - Clean top-edge hover trigger strip to reveal navigation/tabs chrome on demand
 * - Subtle dismissible F11 exit hint pill shown briefly on entering fullscreen
 * - Floating revealed chrome header (also opened via Ctrl+L / Alt+D / F6 / Ctrl+E)
 * - Floating FindBar slot when Ctrl+F / F3 is invoked during fullscreen
 */
export const FullscreenChromeOverlay: React.FC<FullscreenChromeOverlayProps> = React.memo(
  ({
    isFullScreen,
    chromeRevealed,
    setChromeRevealed,
    useVerticalAura,
    useIslandHeader,
    pinned = false,
  }) => {
    const api = useApi();
    const { t } = useI18n();
    const { findBarOpen } = useFindBarState();
    const { focusOmnibox } = useOverlayActions();
    const { omniboxDropdownOpen } = useOmniboxOverlay();
    const [hintVisible, setHintVisible] = useState(false);
    const [revealedChromeHeight, setRevealedChromeHeight] = useState<number | null>(null);
    const chromeContainerRef = useRef<HTMLDivElement>(null);
    const pendingFocusSearchRef = useRef<boolean | null>(null);
    const omniboxOpenRef = useLatestRef(omniboxDropdownOpen);
    const pinnedRef = useLatestRef(pinned);

    useEffect(() => {
      if (!isFullScreen) {
        setHintVisible(false);
        setChromeRevealed(false);
        pendingFocusSearchRef.current = null;
        return;
      }
      setHintVisible(true);
      const timer = window.setTimeout(() => {
        setHintVisible(false);
      }, FULLSCREEN_HINT_AUTO_HIDE_MS);
      return () => {
        window.clearTimeout(timer);
      };
    }, [isFullScreen, setChromeRevealed]);

    useEffect(() => {
      if (!isFullScreen) return;
      const onReveal = (ev: Event) => {
        const detail = (ev as CustomEvent<{ focusSearch?: boolean }>).detail;
        pendingFocusSearchRef.current = Boolean(detail?.focusSearch);
        setHintVisible(false);
        setChromeRevealed(true);
      };
      window.addEventListener('aether:fullscreen-reveal-chrome', onReveal);
      return () => {
        window.removeEventListener('aether:fullscreen-reveal-chrome', onReveal);
      };
    }, [isFullScreen, setChromeRevealed]);

    useEffect(() => {
      if (!isFullScreen || !chromeRevealed || pendingFocusSearchRef.current === null) return;
      const wantSearch = pendingFocusSearchRef.current;
      pendingFocusSearchRef.current = null;
      const raf = window.requestAnimationFrame(() => {
        if (wantSearch) {
          window.dispatchEvent(new CustomEvent('aether:focus-omnibox-search'));
        } else {
          focusOmnibox();
        }
      });
      return () => window.cancelAnimationFrame(raf);
    }, [isFullScreen, chromeRevealed, focusOmnibox]);

    useEffect(() => {
      if (!isFullScreen || !chromeRevealed) {
        setRevealedChromeHeight(null);
        return;
      }
      const el = chromeContainerRef.current;
      if (!el) return;
      const measure = () => {
        const h = Math.round(el.getBoundingClientRect().height);
        if (h > 0) setRevealedChromeHeight(h);
      };
      measure();
      if (typeof ResizeObserver === 'undefined') return;
      const ro = new ResizeObserver(measure);
      ro.observe(el);
      return () => ro.disconnect();
    }, [isFullScreen, chromeRevealed, useVerticalAura, useIslandHeader]);

    useEffect(() => {
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      }
    }, [isFullScreen, chromeRevealed, hintVisible, findBarOpen, revealedChromeHeight]);

    const handleRevealOnHover = useCallback(() => {
      setHintVisible(false);
      setChromeRevealed(true);
    }, [setChromeRevealed]);

    const handleLeaveChrome = useCallback(() => {
      if (omniboxOpenRef.current || pinnedRef.current) return;
      const active = document.activeElement;
      if (active && chromeContainerRef.current?.contains(active)) {
        const tag = active.tagName;
        if (tag === 'INPUT' || tag === 'TEXTAREA') {
          return;
        }
      }
      setChromeRevealed(false);
    }, [setChromeRevealed]);

    const handleExitFullscreen = useCallback(() => {
      setHintVisible(false);
      setChromeRevealed(false);
      fireAndForgetIpc(api.window.toggleFullScreen(), {
        label: 'FullscreenChromeOverlay.toggleFullScreen',
      });
    }, [api, setChromeRevealed]);

    if (!isFullScreen) return null;

    return (
      <>
        {/* Top-edge hover trigger strip (carved in F11 fullscreen; ignored by Rust in HTML5 video fullscreen) */}
        {!chromeRevealed && (
          <div
            data-fullscreen-trigger="true"
            data-aether-cutout="true"
            data-aether-cutout-persistent="true"
            aria-hidden="true"
            onMouseEnter={handleRevealOnHover}
            className="fixed top-0 left-1/2 -translate-x-1/2 z-chromeOverlay h-[6px] w-[min(480px,50vw)] bg-transparent"
          />
        )}

        {/* Subtle dismissible F11 exit hint pill */}
        {hintVisible && !chromeRevealed && (
          <div
            role="status"
            data-fullscreen-exit-hint="true"
            data-aether-cutout="true"
            data-aether-cutout-persistent="true"
            className="aether-pop-in fixed top-3 left-1/2 -translate-x-1/2 z-chromeOverlay flex items-center gap-1.5 ps-3 pe-1.5 py-1.5 rounded-full bg-chrome-surface border border-chrome-strong shadow-ae-modal text-caption text-chrome select-none"
          >
            <button
              type="button"
              onClick={handleExitFullscreen}
              className="inline-flex items-center gap-1.5 text-caption font-medium text-chrome hover:text-accent transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent rounded-full px-1"
            >
              <Minimize2 className="w-3.5 h-3.5 text-accent shrink-0" strokeWidth={1.75} />
              <span>{t('fullscreen.exitHint')}</span>
            </button>
            <button
              type="button"
              aria-label={t('common.close')}
              title={t('common.close')}
              onClick={() => setHintVisible(false)}
              className="w-6 h-6 rounded-full flex items-center justify-center text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              <X className="w-3.5 h-3.5" strokeWidth={1.75} />
            </button>
          </div>
        )}

        {/* Floating revealed fullscreen chrome header */}
        {chromeRevealed && (
          <div
            ref={chromeContainerRef}
            data-fullscreen-chrome="true"
            data-aether-cutout="true"
            data-cutout-interactive="true"
            onMouseLeave={handleLeaveChrome}
            className="aether-pop-in fixed top-0 inset-x-0 z-chromeOverlay bg-chrome-bg border-b border-chrome-strong shadow-ae-modal"
          >
            <div className="flex flex-col w-full">
              {useVerticalAura ? (
                <>
                  <Suspense fallback={null}>
                    <AuraCaptionBar />
                  </Suspense>
                  <div
                    data-fullscreen-tabstrip="true"
                    className="flex items-center gap-2 h-9 px-2 bg-tonal-surface-low border-t border-chrome"
                  >
                    <HorizontalTabStrip capsule className="min-w-0 flex-1" />
                    <button
                      type="button"
                      onClick={handleExitFullscreen}
                      className="inline-flex items-center gap-1.5 h-7 px-2.5 rounded-full text-caption font-medium text-chrome-secondary hover:text-chrome hover:bg-chrome-hover shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                    >
                      <Minimize2 className="w-3.5 h-3.5 text-accent shrink-0" strokeWidth={1.75} />
                      <span>{t('fullscreen.exitHint')}</span>
                    </button>
                  </div>
                </>
              ) : (
                <>
                  {useIslandHeader ? (
                    <UnifiedIslandBar />
                  ) : (
                    <Suspense fallback={null}>
                      <Titlebar />
                      <Toolbar />
                    </Suspense>
                  )}
                  <div className="flex items-center justify-center py-1 bg-chrome-surface border-t border-chrome">
                    <button
                      type="button"
                      onClick={handleExitFullscreen}
                      className="inline-flex items-center gap-1.5 px-3 py-0.5 rounded-full text-caption font-medium text-chrome-secondary hover:text-chrome hover:bg-chrome-hover transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                    >
                      <Minimize2 className="w-3.5 h-3.5 text-accent shrink-0" strokeWidth={1.75} />
                      <span>{t('fullscreen.exitHint')}</span>
                    </button>
                  </div>
                </>
              )}
            </div>
          </div>
        )}

        {/* Floating FindBar in F11 Fullscreen */}
        {findBarOpen && (
          <div
            data-fullscreen-findbar="true"
            data-aether-cutout="true"
            data-cutout-interactive="true"
            style={
              chromeRevealed && revealedChromeHeight !== null
                ? { top: `${revealedChromeHeight + 8}px` }
                : undefined
            }
            className={`fixed end-3 z-omnibox rounded-ae-xl border border-chrome-strong shadow-ae-modal overflow-hidden ${
              chromeRevealed
                ? revealedChromeHeight !== null
                  ? ''
                  : useVerticalAura
                    ? 'top-[72px]'
                    : useIslandHeader
                      ? 'top-[80px]'
                      : 'top-[112px]'
                : 'top-3'
            }`}
          >
            <Suspense fallback={null}>
              <FindBar />
            </Suspense>
          </div>
        )}
      </>
    );
  }
);
FullscreenChromeOverlay.displayName = 'FullscreenChromeOverlay';
