// @vitest-environment happy-dom
import React, { useRef } from 'react';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AetherAPI } from '../src/shared/ipc';
import { IPC_INVOKE } from '../src/shared/ipc';
import {
  createNativeRustAPI,
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  BrowserProvider,
  CutoutVersionContext,
  OmniboxOverlayContext,
} from '../src/renderer/src/store/useBrowserStore';
import { I18nProvider } from '../src/renderer/src/i18n';
import { useChromeInsetsSync } from '../src/renderer/src/shell/useChromeInsetsSync';
import { OverlayCutoutSync } from '../src/renderer/src/shell/OverlayCutoutSync';
import { useShellEffects } from '../src/renderer/src/shell/useShellEffects';
import { AnchoredPopover } from '../src/renderer/src/components/AnchoredPopover';
import { ControlCenterFooter } from '../src/renderer/src/components/popovers/controlCenter/ControlCenterFooter';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { TRANSLATIONS } from './helpers/translations';

interface MockMediaQueryEntry {
  query: string;
  listeners: Set<(ev: Event) => void>;
  removedCount: number;
  mql: MediaQueryList;
}

function createMatchMediaController() {
  const entries = new Map<string, MockMediaQueryEntry>();
  const requestedQueries: string[] = [];

  const matchMediaMock = vi.fn((query: string): MediaQueryList => {
    requestedQueries.push(query);
    let entry = entries.get(query);
    if (!entry) {
      const listeners = new Set<(ev: Event) => void>();
      const targetEntry: MockMediaQueryEntry = {
        query,
        listeners,
        removedCount: 0,
        mql: {
          media: query,
          matches: true,
          onchange: null,
          addEventListener: (_type: string, listener: EventListenerOrEventListenerObject | null) => {
            if (typeof listener === 'function') listeners.add(listener as (ev: Event) => void);
          },
          removeEventListener: (_type: string, listener: EventListenerOrEventListenerObject | null) => {
            if (typeof listener === 'function' && listeners.delete(listener as (ev: Event) => void)) {
              targetEntry.removedCount += 1;
            }
          },
          addListener: (listener: ((this: MediaQueryList, ev: MediaQueryListEvent) => void) | null) => {
            if (typeof listener === 'function') listeners.add(listener as unknown as (ev: Event) => void);
          },
          removeListener: (listener: ((this: MediaQueryList, ev: MediaQueryListEvent) => void) | null) => {
            if (typeof listener === 'function' && listeners.delete(listener as unknown as (ev: Event) => void)) {
              targetEntry.removedCount += 1;
            }
          },
          dispatchEvent: () => true,
        } as unknown as MediaQueryList,
      };
      entry = targetEntry;
      entries.set(query, entry);
    }
    return entry.mql;
  });

  return {
    matchMediaMock,
    requestedQueries,
    entries,
    triggerChange(query: string) {
      const entry = entries.get(query);
      if (!entry) return;
      for (const listener of [...entry.listeners]) {
        listener(new Event('change'));
      }
    },
  };
}

function createVisualViewportMock() {
  const listeners = new Set<EventListener>();
  const mock = {
    width: window.innerWidth,
    height: window.innerHeight,
    scale: 1,
    addEventListener: vi.fn((type: string, cb: EventListenerOrEventListenerObject | null) => {
      if (type === 'resize' && typeof cb === 'function') listeners.add(cb);
    }),
    removeEventListener: vi.fn((type: string, cb: EventListenerOrEventListenerObject | null) => {
      if (type === 'resize' && typeof cb === 'function') listeners.delete(cb);
    }),
  };
  return {
    mock,
    listeners,
    triggerResize() {
      for (const cb of [...listeners]) {
        cb(new Event('resize'));
      }
    },
  };
}

function setWindowViewport(dpr: number, width: number, height: number) {
  Object.defineProperty(window, 'devicePixelRatio', {
    configurable: true,
    writable: true,
    value: dpr,
  });
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    writable: true,
    value: width,
  });
  Object.defineProperty(window, 'innerHeight', {
    configurable: true,
    writable: true,
    value: height,
  });
}

function makeRect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    x: left,
    y: top,
    left,
    top,
    width,
    height,
    right: left + width,
    bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

describe('DPI scaling, subpixel cutouts, Chrome zoom guard, popover timing, Turkish footer & AuraCaptionBar', () => {
  const originalDpr = window.devicePixelRatio;
  const originalInnerWidth = window.innerWidth;
  const originalInnerHeight = window.innerHeight;
  const originalMatchMedia = window.matchMedia;
  const originalVisualViewportDescriptor = Object.getOwnPropertyDescriptor(window, 'visualViewport');

  beforeEach(() => {
    setWindowViewport(1, 1280, 800);
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) =>
      window.setTimeout(() => cb(performance.now()), 0) as unknown as number
    );
    vi.stubGlobal('cancelAnimationFrame', (id: number) => window.clearTimeout(id));
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    resetAetherAPICache();
    setWindowViewport(originalDpr, originalInnerWidth, originalInnerHeight);
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: originalMatchMedia,
    });
    if (originalVisualViewportDescriptor) {
      Object.defineProperty(window, 'visualViewport', originalVisualViewportDescriptor);
    } else {
      Object.defineProperty(window, 'visualViewport', {
        configurable: true,
        writable: true,
        value: undefined,
      });
    }
  });

  it('1. nativeTransport window.setOverlayCutouts stays 1/2/3-arg compatible and forwards viewportMeta over IPC', async () => {
    const sent: Array<{ id: string; channel: string; args: unknown[] }> = [];
    const win: {
      __aetherResolve?: (id: string, ok: boolean, payload: unknown) => void;
    } = {};
    const api = createNativeRustAPI(
      {
        postMessage(msg: string) {
          const parsed = JSON.parse(msg) as { id: string; channel: string; args: unknown[] };
          sent.push(parsed);
          queueMicrotask(() => win.__aetherResolve?.(parsed.id, true, null));
        },
      },
      win
    );

    const rect = { x: 1040.83, y: 44.17, width: 356.25, height: 482.5, radius: 16 };
    await api.window.setOverlayCutouts([rect]);
    await api.window.setOverlayCutouts([rect], true);
    await api.window.setOverlayCutouts([rect], false, true);
    await api.window.setOverlayCutouts([rect], true, true, {
      devicePixelRatio: 1.2,
      viewportWidth: 1600,
      viewportHeight: 900,
    });

    const cutoutCalls = sent.filter((m) => m.channel === IPC_INVOKE.WINDOW_SET_OVERLAY_CUTOUTS);
    expect(cutoutCalls).toHaveLength(4);
    expect(cutoutCalls[0]!.args[0]).toEqual({
      rects: [rect],
      interactive: false,
      preserveChromeFocus: undefined,
    });
    expect(cutoutCalls[1]!.args[0]).toEqual({
      rects: [rect],
      interactive: true,
      preserveChromeFocus: undefined,
    });
    expect(cutoutCalls[2]!.args[0]).toEqual({
      rects: [rect],
      interactive: false,
      preserveChromeFocus: true,
    });
    expect(cutoutCalls[3]!.args[0]).toEqual({
      rects: [rect],
      interactive: true,
      preserveChromeFocus: true,
      devicePixelRatio: 1.2,
      viewportWidth: 1600,
      viewportHeight: 900,
    });
  });

  it('2. useChromeInsetsSync emits DPR/viewport telemetry and re-emits on matchMedia & visualViewport DPR shifts even when top/left are unchanged', async () => {
    setWindowViewport(1.2, 1600, 900);
    const mediaCtrl = createMatchMediaController();
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: mediaCtrl.matchMediaMock,
    });
    const vvCtrl = createVisualViewportMock();
    Object.defineProperty(window, 'visualViewport', {
      configurable: true,
      writable: true,
      value: vvCtrl.mock,
    });

    const base = createPreviewFallbackAPI();
    const setInsets = vi.fn<AetherAPI['window']['setInsets']>(async () => {});
    const api: AetherAPI = {
      ...base,
      window: { ...base.window, setInsets },
    };

    let currentViewportRect = makeRect(244, 38, 1356, 862);
    const Harness: React.FC<{ isFullScreen?: boolean }> = ({ isFullScreen = false }) => {
      const [viewportEl, setViewportEl] = React.useState<HTMLDivElement | null>(null);
      const viewportRef = useRef<HTMLDivElement | null>(null);
      useChromeInsetsSync({
        api,
        viewportRef,
        viewportEl,
        isFullScreen,
        useFramedCanvas: false,
        glanceOpen: false,
        triggers: [isFullScreen],
      });
      return (
        <div
          ref={(node) => {
            viewportRef.current = node;
            if (node) {
              node.getBoundingClientRect = () => currentViewportRect;
            }
            setViewportEl(node);
          }}
        />
      );
    };

    const { rerender, unmount } = render(<Harness />);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });

    expect(setInsets).toHaveBeenCalledTimes(1);
    expect(setInsets).toHaveBeenLastCalledWith(
      expect.objectContaining({
        top: 38,
        left: 244,
        right: 0,
        bottom: 0,
        devicePixelRatio: 1.2,
        viewportWidth: 1600,
        viewportHeight: 900,
      })
    );
    expect(mediaCtrl.requestedQueries).toContain('(resolution: 1.2dppx)');

    // DPR changes (e.g. Windows Accessibility Text Size 120% -> 150%) while CSS top/left stay 38/244.
    setWindowViewport(1.5, 1600, 900);
    await act(async () => {
      mediaCtrl.triggerChange('(resolution: 1.2dppx)');
      await new Promise((r) => setTimeout(r, 20));
    });

    expect(setInsets).toHaveBeenCalledTimes(2);
    expect(setInsets).toHaveBeenLastCalledWith(
      expect.objectContaining({
        top: 38,
        left: 244,
        devicePixelRatio: 1.5,
        viewportWidth: 1600,
        viewportHeight: 900,
      })
    );
    // Recursive matchMedia re-arms on the new DPR
    expect(mediaCtrl.requestedQueries).toContain('(resolution: 1.5dppx)');

    // visualViewport resize with fractional stage coordinates preserves 2-decimal precision
    currentViewportRect = makeRect(244.25, 38.4, 1035.75, 681.6);
    setWindowViewport(1.25, 1280, 720);
    await act(async () => {
      vvCtrl.triggerResize();
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(setInsets).toHaveBeenCalledTimes(3);
    expect(setInsets).toHaveBeenLastCalledWith(
      expect.objectContaining({
        top: 38.4,
        left: 244.25,
        right: 0,
        bottom: 0,
        devicePixelRatio: 1.25,
        viewportWidth: 1280,
        viewportHeight: 720,
      })
    );

    // Fullscreen payload also includes DPR & viewport telemetry
    rerender(<Harness isFullScreen />);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(setInsets).toHaveBeenLastCalledWith(
      expect.objectContaining({
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        devicePixelRatio: 1.25,
        viewportWidth: 1280,
        viewportHeight: 720,
      })
    );

    unmount();
    expect(vvCtrl.listeners.size).toBe(0);
    expect(mediaCtrl.entries.get('(resolution: 1.25dppx)')?.listeners.size ?? 0).toBe(0);
  });

  it('3. OverlayCutoutSync emits subpixel cutout rects + viewport telemetry and clears radius cache on DPR change', async () => {
    setWindowViewport(1.2, 1600, 900);
    const mediaCtrl = createMatchMediaController();
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: mediaCtrl.matchMediaMock,
    });
    const vvCtrl = createVisualViewportMock();
    Object.defineProperty(window, 'visualViewport', {
      configurable: true,
      writable: true,
      value: vvCtrl.mock,
    });

    const base = createPreviewFallbackAPI();
    const setOverlayCutouts = vi.fn<AetherAPI['window']['setOverlayCutouts']>(async () => {});
    const api: AetherAPI = {
      ...base,
      window: { ...base.window, setOverlayCutouts },
    };

    let currentRadius = '16px';
    const computedStyleSpy = vi.spyOn(window, 'getComputedStyle').mockImplementation(() => {
      return { borderTopLeftRadius: currentRadius } as CSSStyleDeclaration;
    });

    const radiusCacheRef = { current: new WeakMap<HTMLElement, number>() };
    let cutoutElRef: HTMLDivElement | null = null;
    const noop = () => {};

    const Harness: React.FC = () => {
      const vpRef = useRef<HTMLDivElement | null>(null);
      const overlayRef = useRef<HTMLDivElement | null>(null);
      const emptyRef = useRef<HTMLDivElement | null>(null);
      return (
        <ApiContext.Provider value={api}>
          <OmniboxOverlayContext.Provider
            value={{
              omniboxDropdownOpen: false,
              setOmniboxDropdownOpen: noop,
              omniboxFocusTrigger: 0,
              focusOmnibox: noop,
            }}
          >
            <CutoutVersionContext.Provider value={{ cutoutCacheVersion: 0, invalidateCutouts: noop }}>
              <div
                ref={(node) => {
                  vpRef.current = node;
                  if (node) {
                    node.getBoundingClientRect = () => makeRect(244, 38, 1356, 862);
                  }
                }}
              />
              <div ref={overlayRef}>
                <div
                  data-aether-cutout="true"
                  data-cutout-interactive="true"
                  ref={(node) => {
                    cutoutElRef = node;
                    if (node) {
                      node.getBoundingClientRect = () => makeRect(1040.834, 44.166, 356.25, 482.5);
                    }
                  }}
                />
              </div>
              <div ref={emptyRef} />
              <OverlayCutoutSync
                hasVisibleWebTab
                hasBlockingOverlay={false}
                hasStaticFloatingUi
                fullscreenChromeRevealed={false}
                showBookmarksBar={false}
                sidebarPanel="none"
                verticalTabsCollapsed={false}
                tabLayout="vertical"
                chromeStyle="spatial"
                zenMode={false}
                splitViewEnabled={false}
                splitViewRatio={0.5}
                isFullScreen={false}
                viewportRef={vpRef}
                viewportEl={null}
                overlayRegionRef={overlayRef}
                bookmarksRegionRef={emptyRef}
                toolbarRegionRef={emptyRef}
                verticalRegionRef={emptyRef}
                radiusCacheRef={radiusCacheRef}
              />
            </CutoutVersionContext.Provider>
          </OmniboxOverlayContext.Provider>
        </ApiContext.Provider>
      );
    };

    const { unmount } = render(<Harness />);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 25));
    });

    expect(setOverlayCutouts).toHaveBeenCalledTimes(1);
    expect(setOverlayCutouts).toHaveBeenLastCalledWith(
      [
        {
          x: 1040.83,
          y: 44.17,
          width: 356.25,
          height: 482.5,
          radius: 16,
        },
      ],
      true,
      true,
      {
        devicePixelRatio: 1.2,
        viewportWidth: 1600,
        viewportHeight: 900,
      }
    );
    expect(cutoutElRef).not.toBeNull();
    expect(radiusCacheRef.current.get(cutoutElRef!)).toBe(16);

    // Change DPR via matchMedia while rect stays identical -> clears radiusCache & re-emits!
    const prevCache = radiusCacheRef.current;
    currentRadius = '20px';
    setWindowViewport(1.5, 1600, 900);
    computedStyleSpy.mockClear();

    await act(async () => {
      mediaCtrl.triggerChange('(resolution: 1.2dppx)');
      await new Promise((r) => setTimeout(r, 25));
    });

    expect(radiusCacheRef.current).not.toBe(prevCache);
    expect(computedStyleSpy).toHaveBeenCalled();
    expect(radiusCacheRef.current.get(cutoutElRef!)).toBe(20);
    expect(setOverlayCutouts).toHaveBeenCalledTimes(2);
    expect(setOverlayCutouts).toHaveBeenLastCalledWith(
      [
        {
          x: 1040.83,
          y: 44.17,
          width: 356.25,
          height: 482.5,
          radius: 20,
        },
      ],
      true,
      true,
      {
        devicePixelRatio: 1.5,
        viewportWidth: 1600,
        viewportHeight: 900,
      }
    );

    // visualViewport DPR change also invalidates and re-emits
    setWindowViewport(1.25, 1280, 720);
    await act(async () => {
      vvCtrl.triggerResize();
      await new Promise((r) => setTimeout(r, 25));
    });
    expect(setOverlayCutouts).toHaveBeenCalledTimes(3);
    expect(setOverlayCutouts).toHaveBeenLastCalledWith(
      [
        {
          x: 1040.83,
          y: 44.17,
          width: 356.25,
          height: 482.5,
          radius: 20,
        },
      ],
      true,
      true,
      {
        devicePixelRatio: 1.25,
        viewportWidth: 1280,
        viewportHeight: 720,
      }
    );

    unmount();
    expect(vvCtrl.listeners.size).toBe(0);
    expect(mediaCtrl.entries.get('(resolution: 1.25dppx)')?.listeners.size ?? 0).toBe(0);
  });

  it('4. AnchoredPopover dispatches aether:sync-cutouts-now AFTER top/left/maxHeight styles commit to DOM', () => {
    setWindowViewport(1.2, 1600, 900);
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      if (this.getAttribute('role') === 'dialog') {
        return makeRect(0, 0, 356, 520);
      }
      return makeRect(0, 0, 0, 0);
    });

    const observedStyles: Array<{ top: string; left: string; maxHeight: string; opacity: string }> = [];
    const onSyncCutoutsNow = () => {
      const dialog = document.querySelector<HTMLElement>('[role="dialog"]');
      if (dialog) {
        observedStyles.push({
          top: dialog.style.top,
          left: dialog.style.left,
          maxHeight: dialog.style.maxHeight,
          opacity: dialog.style.opacity,
        });
      }
    };
    window.addEventListener('aether:sync-cutouts-now', onSyncCutoutsNow);

    try {
      const { rerender } = render(
        <AnchoredPopover isOpen={true} onClose={vi.fn()} ariaLabel="Control Center" size="md" anchorRect={null}>
          <div>Content</div>
        </AnchoredPopover>
      );
      expect(observedStyles).toHaveLength(0);

      // Anchor from caption bar (right = 1580, bottom = 38) -> left = 1580 - 356 = 1224, top = 38 + 6 = 44
      rerender(
        <AnchoredPopover
          isOpen={true}
          onClose={vi.fn()}
          ariaLabel="Control Center"
          size="md"
          anchorRect={{ left: 1460, top: 6, right: 1580, bottom: 38, width: 120, height: 32 }}
        >
          <div>Content</div>
        </AnchoredPopover>
      );

      expect(observedStyles).toHaveLength(1);
      expect(observedStyles[0]).toEqual({
        top: '44px',
        left: '1224px',
        maxHeight: '848px',
        opacity: '',
      });

      // Reposition anchor -> event fires only AFTER new top/left are committed to DOM
      rerender(
        <AnchoredPopover
          isOpen={true}
          onClose={vi.fn()}
          ariaLabel="Control Center"
          size="md"
          anchorRect={{ left: 1000, top: 100, right: 1200, bottom: 132, width: 200, height: 32 }}
        >
          <div>Content</div>
        </AnchoredPopover>
      );

      expect(observedStyles).toHaveLength(2);
      expect(observedStyles[1]).toEqual({
        top: '138px',
        left: '844px',
        maxHeight: '754px',
        opacity: '',
      });
    } finally {
      window.removeEventListener('aether:sync-cutouts-now', onSyncCutoutsNow);
    }
  });

  it('5. ControlCenterFooter keeps Turkish Görünüm + Koyu/Açık/Sistem on a single non-wrapping row separate from Zen Modu', () => {
    const tr = TRANSLATIONS.tr;
    const t = (key: string) => tr[key] ?? key;
    const onSwitchLayout = vi.fn();
    const onSwitchTheme = vi.fn();
    const onToggleZen = vi.fn();

    const { container } = render(
      <ControlCenterFooter
        activeChromeStyle="spatial"
        isDarkPolarity={true}
        isLightPolarity={false}
        isSystemTheme={false}
        zenMode={false}
        zenShortcut="Ctrl+Alt+Z"
        onSwitchLayout={onSwitchLayout}
        onSwitchTheme={onSwitchTheme}
        onToggleZen={onToggleZen}
        t={t}
      />
    );

    const themeRow = container.querySelector('[data-control-center-theme-row="true"]');
    const zenRow = container.querySelector('[data-control-center-zen-row="true"]');
    expect(themeRow).not.toBeNull();
    expect(zenRow).not.toBeNull();

    // Theme row must be single-line flex-nowrap (never flex-wrap) and hold Görünüm + Koyu/Açık/Sistem
    expect(themeRow!.className).toContain('flex-nowrap');
    expect(themeRow!.className).not.toContain('flex-wrap');
    expect(themeRow!.textContent).toContain(tr['controlCenter.themeLabel']);
    expect(themeRow!.textContent).toContain(tr['controlCenter.themeDark']);
    expect(themeRow!.textContent).toContain(tr['controlCenter.themeLight']);
    expect(themeRow!.textContent).toContain(tr['settings.themeSystem']);
    expect(themeRow!.textContent).not.toContain(tr['controlCenter.quickZen']);

    const themeButtons = Array.from(themeRow!.querySelectorAll('button'));
    expect(themeButtons).toHaveLength(3);
    for (const btn of themeButtons) {
      expect(btn.className).toContain('whitespace-nowrap');
      expect(btn.className).toContain('shrink-0');
    }

    // Zen Modu sits on its own compact non-wrapping row with shortcut kbd
    expect(zenRow!.className).toContain('flex-nowrap');
    const zenBtn = zenRow!.querySelector('button');
    expect(zenBtn).not.toBeNull();
    expect(zenBtn!.className).toContain('whitespace-nowrap');
    expect(zenBtn!.textContent).toContain(tr['controlCenter.quickZen']);
    expect(zenBtn!.textContent).toContain('Ctrl+Alt+Z');

    fireEvent.click(screen.getByRole('button', { name: tr['controlCenter.themeLight']! }));
    expect(onSwitchTheme).toHaveBeenCalledWith('light');
    fireEvent.click(zenBtn!);
    expect(onToggleZen).toHaveBeenCalledTimes(1);
  });

  it('6. AuraCaptionBar guards expanded Column 1 with minmax(max-content,1fr) so nav buttons never clip', async () => {
    const api = createPreviewFallbackAPI();
    await act(async () => {
      render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      );
      await Promise.resolve();
    });

    const header = document.querySelector('header');
    expect(header).not.toBeNull();
    expect(header!.className).toContain(
      'grid-cols-[minmax(max-content,1fr)_minmax(140px,560px)_minmax(max-content,1fr)]'
    );
    expect(header!.className).not.toContain('grid-cols-[minmax(0,1fr)');
  });

  it('7. useShellEffects prevents Ctrl+Wheel, Meta+Wheel, and gesturestart zoom drift while preserving normal scroll and cleaning up on unmount', () => {
    const addListenerSpy = vi.spyOn(window, 'addEventListener');
    const noop = () => {};
    const makeWheel = (opts: { ctrlKey?: boolean; metaKey?: boolean; deltaY: number }) => {
      const ev = new WheelEvent('wheel', {
        deltaY: opts.deltaY,
        cancelable: true,
      });
      // happy-dom WheelEvent omits EventModifierInit properties; define them explicitly.
      Object.defineProperty(ev, 'ctrlKey', { configurable: true, value: Boolean(opts.ctrlKey) });
      Object.defineProperty(ev, 'metaKey', { configurable: true, value: Boolean(opts.metaKey) });
      return ev;
    };

    const Harness: React.FC = () => {
      useShellEffects({
        isFullScreen: false,
        isPrivateMode: false,
        micaBackdrop: false,
        ecoMode: 'ultra-eco',
        setActivePopover: noop,
        setCommandPaletteOpen: noop,
        setClearDataModalOpen: noop,
        setVisualSwitcherOpen: noop,
        setQrModalOpen: noop,
        setRegionCaptureOpen: noop,
        setTabContextMenu: noop,
        setFindBarOpen: noop,
        setOmniboxDropdownOpen: noop,
      });
      return null;
    };

    const { unmount } = render(<Harness />);

    expect(addListenerSpy).toHaveBeenCalledWith('wheel', expect.any(Function), { passive: false });
    expect(addListenerSpy).toHaveBeenCalledWith('gesturestart', expect.any(Function), { passive: false });

    const ctrlWheel = makeWheel({ ctrlKey: true, deltaY: -120 });
    window.dispatchEvent(ctrlWheel);
    expect(ctrlWheel.defaultPrevented).toBe(true);

    const metaWheel = makeWheel({ metaKey: true, deltaY: -120 });
    window.dispatchEvent(metaWheel);
    expect(metaWheel.defaultPrevented).toBe(true);

    const normalWheel = makeWheel({ ctrlKey: false, metaKey: false, deltaY: 120 });
    window.dispatchEvent(normalWheel);
    expect(normalWheel.defaultPrevented).toBe(false);

    const gesture = new Event('gesturestart', { cancelable: true });
    window.dispatchEvent(gesture);
    expect(gesture.defaultPrevented).toBe(true);

    unmount();

    const afterUnmountWheel = makeWheel({ ctrlKey: true, deltaY: -120 });
    window.dispatchEvent(afterUnmountWheel);
    expect(afterUnmountWheel.defaultPrevented).toBe(false);

    const afterUnmountGesture = new Event('gesturestart', { cancelable: true });
    window.dispatchEvent(afterUnmountGesture);
    expect(afterUnmountGesture.defaultPrevented).toBe(false);
  });
});
