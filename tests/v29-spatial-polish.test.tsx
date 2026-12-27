// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_SETTINGS, DEFAULT_WORKSPACES } from '@shared/constants';
import type { AetherAPI } from '@shared/ipc';
import type { BrowserSettings, Tab, WindowState } from '@shared/types';
import { App } from '../src/renderer/src/App';
import { AuraCaptionBar } from '../src/renderer/src/components/AuraCaptionBar';
import { Omnibox } from '../src/renderer/src/components/Omnibox';
import { TabItem } from '../src/renderer/src/components/TabItem';
import { NewTabPage } from '../src/renderer/src/components/pages/NewTabPage';
import { I18nProvider, loadLocale, resetLocaleCache } from '../src/renderer/src/i18n';
import en from '../src/renderer/src/i18n/locales/en';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import { createPreviewFallbackAPI, resetAetherAPICache } from '../src/renderer/src/services/aetherClient';
import {
  ApiContext,
  BrowserProvider,
  DEFAULT_SHIELD_STATS,
} from '../src/renderer/src/store/useBrowserStore';

const ROOT = path.resolve(__dirname, '..');

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-spatial-1',
    url: 'https://example.com',
    title: 'Spatial Example',
    favicon: '',
    isLoading: false,
    canGoBack: true,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: DEFAULT_WORKSPACES[0]!.id,
    memoryKB: 28_000,
    cpuPercent: 0.2,
    lastActiveAt: Date.now(),
    isPrivate: false,
    zoomFactor: 1,
    blockedCount: 0,
    ...overrides,
  };
}

describe('v2.9 Spatial Polish, Hit Targets, A11y & Zero-Cutout MPO Fast-Path', () => {
  beforeEach(async () => {
    resetLocaleCache();
    await loadLocale('en');
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    resetAetherAPICache();
    resetLocaleCache();
  });

  it('uses roving tabIndex on TabItem close buttons with 24x24 hit target and focus ring', async () => {
    const inactiveTab = makeTab({ id: 'tab-bg-1', title: 'Background Tab' });

    let utils!: ReturnType<typeof render>;
    await act(async () => {
      utils = render(
        <React.Fragment>
          <BrowserProvider>
            <I18nProvider>
              <TabItem
                tab={inactiveTab}
                isActive={false}
                isInSplit={false}
                variant="horizontal"
                onActivate={vi.fn()}
                onClose={vi.fn()}
                onToggleMute={vi.fn()}
                onContextMenu={vi.fn()}
              />
            </I18nProvider>
          </BrowserProvider>
        </React.Fragment>
      );
      await Promise.resolve();
    });

    const horizontalClose = screen.getByRole('button', {
      name: `${en['tabs.closeTab']}: Background Tab`,
    });
    expect(horizontalClose.getAttribute('tabindex')).toBe('-1');
    expect(horizontalClose.className).toContain('w-6 h-6');
    expect(horizontalClose.className).toContain('min-w-6 min-h-6');
    expect(horizontalClose.className).toContain('focus-visible:ring-2');
    expect(horizontalClose.className).toContain('focus-visible:ring-[var(--aether-accent)]');

    await act(async () => {
      utils.rerender(
        <BrowserProvider>
          <I18nProvider>
            <TabItem
              tab={inactiveTab}
              isActive={false}
              isInSplit={false}
              variant="vertical"
              onActivate={vi.fn()}
              onClose={vi.fn()}
              onToggleMute={vi.fn()}
              onContextMenu={vi.fn()}
            />
          </I18nProvider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    const verticalClose = screen.getByRole('button', {
      name: `${en['tabs.closeTab']}: Background Tab`,
    });
    expect(verticalClose.getAttribute('tabindex')).toBe('-1');
    expect(verticalClose.className).toContain('w-6 h-6');
    expect(verticalClose.className).toContain('min-w-6 min-h-6');
    expect(verticalClose.className).toContain('focus-visible:ring-2');
    expect(verticalClose.className).toContain('focus-visible:ring-[var(--aether-accent)]');

    await act(async () => {
      utils.rerender(
        <BrowserProvider>
          <I18nProvider>
            <TabItem
              tab={inactiveTab}
              isActive={true}
              isInSplit={false}
              variant="horizontal"
              onActivate={vi.fn()}
              onClose={vi.fn()}
              onToggleMute={vi.fn()}
              onContextMenu={vi.fn()}
            />
          </I18nProvider>
        </BrowserProvider>
      );
      await Promise.resolve();
    });

    const activeClose = screen.getByRole('button', {
      name: `${en['tabs.closeTab']}: Background Tab`,
    });
    expect(activeClose.getAttribute('tabindex')).toBe('0');
  });

  it('frames idle captionInline Omnibox pill visibly while keeping data-no-drag only on form', async () => {
    const base = createPreviewFallbackAPI();
    const webTab = makeTab({ id: 'tab-idle-web', url: 'https://example.com/docs', title: 'Docs' });
    const api: AetherAPI = {
      ...base,
      app: {
        ...base.app,
        getSnapshot: async () => {
          const snap = await base.app.getSnapshot();
          return { ...snap, tabs: [webTab], activeTabId: webTab.id };
        },
      },
    };
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <BrowserProvider>
          <I18nProvider>
            <Omnibox captionInline />
          </I18nProvider>
        </BrowserProvider>
      ));
      await Promise.resolve();
    });

    const form = container.querySelector('form.aether-omnibox[data-caption-inline="true"]');
    expect(form).not.toBeNull();
    expect(form?.getAttribute('data-no-drag')).toBe('true');
    expect(form?.className).toContain('border-chrome');
    expect(form?.className).toContain('bg-chrome-surface/65');
    expect(form?.className).toContain('hover:bg-chrome-elevated/85');
    expect(form?.className).toContain('hover:border-chrome-strong');
    expect(form?.className).not.toContain('border-transparent');
    expect(form?.className).not.toContain('bg-transparent');
    expect(container.firstElementChild?.getAttribute('data-no-drag')).toBeNull();
  });

  it('gives AuraCaptionBar WindowControls uniform Win11 46px full-height hit targets and Mica-compatible header class', async () => {
    const api = createPreviewFallbackAPI();
    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <AuraCaptionBar />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      ));
      await Promise.resolve();
    });

    const header = container.querySelector('header.app-drag');
    expect(header).not.toBeNull();
    expect(header?.className).toContain('aether-mica-header');

    const minBtn = screen.getByRole('button', { name: en['titlebar.minimize'] });
    const maxBtn = container.querySelector('[data-aether-max-button="true"]') as HTMLElement;
    const closeBtn = screen.getByRole('button', { name: en['common.close'] });
    for (const btn of [minBtn, maxBtn, closeBtn]) {
      expect(btn.className).toContain('w-[46px] h-full');
    }
  });

  it('tightens NewTabPage vertical spacing for 1440x900 / 1920x1080 density', async () => {
    const api = createPreviewFallbackAPI();
    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(
        <ApiContext.Provider value={api}>
          <BrowserProvider>
            <I18nProvider>
              <NewTabPage />
            </I18nProvider>
          </BrowserProvider>
        </ApiContext.Provider>
      ));
      await Promise.resolve();
    });

    const stage = container.querySelector('.aether-ntp-stage');
    expect(stage).not.toBeNull();
    expect(container.querySelector('.aether-glass-capsule')?.className).toContain('h-[46px]');
    expect(container.innerHTML).toContain('space-y-5');
  });

  it('enforces index.css Mica header tokens + zero backdrop-filter: blur() and zero transition-all', () => {
    const css = fs.readFileSync(path.join(ROOT, 'src/renderer/src/index.css'), 'utf8');
    const strippedComments = css.replace(/\/\*[\s\S]*?\*\//g, '');

    expect(strippedComments).not.toMatch(/backdrop-filter\s*:\s*blur\(/i);
    expect(css).not.toMatch(/\btransition-all\b|transition\s*:\s*all\b/);

    expect(css).toContain('--aether-mica-top-bg');
    expect(css).toContain('.aether-mica-header');
    expect(css).toMatch(/\.eco-reduced-motion\s+\.aether-mica-header[\s\S]*background-image:\s*none/);
    expect(css).toMatch(/html\.aether-eco\s+\.aether-mica-header[\s\S]*background-image:\s*none/);
    expect(css).toMatch(/\.high-contrast\s+\.aether-mica-header[\s\S]*background-image:\s*none/);
  });

  it('short-circuits OverlayCutoutSync on zero cutouts without layout reads and unobserves stale cutout elements', async () => {
    const unobserveSpy = vi.fn();
    const observeSpy = vi.fn();
    class TrackingResizeObserver {
      observe = observeSpy;
      unobserve = unobserveSpy;
      disconnect = vi.fn();
      constructor(_cb: ResizeObserverCallback) {}
    }
    vi.stubGlobal('ResizeObserver', TrackingResizeObserver);
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) =>
      window.setTimeout(() => cb(performance.now()), 0) as unknown as number
    );
    vi.stubGlobal('cancelAnimationFrame', (id: number) => window.clearTimeout(id));

    const base = createPreviewFallbackAPI();
    const setOverlayCutouts = vi.fn(async () => {});
    const windowState: WindowState = {
      isMaximized: false,
      isFullScreen: false,
      isFocused: true,
      width: 1440,
      height: 900,
    };
    const settings: BrowserSettings = structuredClone({
      ...DEFAULT_SETTINGS,
      language: 'en',
      onboardingCompleted: true,
      tabLayout: 'vertical',
      chromeStyle: 'spatial',
    });
    const tabs = [makeTab({ id: 'tab-web-1', url: 'https://example.com' })];

    const api: AetherAPI = {
      ...base,
      app: {
        ...base.app,
        getSnapshot: vi.fn(async () => ({
          tabs,
          activeTabId: 'tab-web-1',
          tabGroups: [],
          workspaces: DEFAULT_WORKSPACES,
          activeWorkspaceId: DEFAULT_WORKSPACES[0]!.id,
          splitView: {
            enabled: false,
            leftTabId: null,
            rightTabId: null,
            activePane: 'left' as const,
            ratio: 0.5,
          },
          settings,
          windowState,
          shieldStats: { ...DEFAULT_SHIELD_STATS },
          bookmarks: [],
          downloads: [],
          boosts: {},
          uncleanShutdown: false,
        })),
      },
      window: {
        ...base.window,
        setOverlayCutouts,
      },
      on: {
        ...base.on,
        tabsUpdated: () => () => {},
        groupsUpdated: () => () => {},
        workspacesUpdated: () => () => {},
        splitViewUpdated: () => () => {},
        windowStateUpdated: () => () => {},
        settingsUpdated: () => () => {},
        metricsUpdated: () => () => {},
        downloadsUpdated: () => () => {},
        shieldStatsUpdated: () => () => {},
        shieldBlockedRequest: () => () => {},
        findInPageResult: () => () => {},
        shortcutTriggered: () => () => {},
        statusBarText: () => () => {},
        dismissOverlays: () => () => {},
        translateState: () => () => {},
        vaultStatus: () => () => {},
        vaultPasswordPrompt: () => () => {},
        vaultAutofillState: () => () => {},
        permissionPrompt: () => () => {},
        appUpdateState: () => () => {},
        tunnelStatusChanged: () => () => {},
        tabDropPreview: () => () => {},
        tabUnresponsive: () => () => {},
      },
    };
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    let container!: HTMLElement;
    await act(async () => {
      ({ container } = render(<App />));
      await Promise.resolve();
    });
    await waitFor(
      () => {
        expect(container.querySelector('[data-control-center-anchor="caption"]')).not.toBeNull();
        expect(container.querySelector('[data-popover-trigger="workspace"]')).not.toBeNull();
        expect(setOverlayCutouts).toHaveBeenCalledWith(
          [],
          false,
          false,
          expect.objectContaining({
            devicePixelRatio: expect.any(Number),
            viewportWidth: expect.any(Number),
            viewportHeight: expect.any(Number),
          })
        );
      },
      { timeout: 5000 }
    );
    await act(async () => {
      await new Promise((r) => setTimeout(r, 25));
    });
    const initialCalls = setOverlayCutouts.mock.calls.length;

    const getComputedStyleSpy = vi.spyOn(window, 'getComputedStyle');
    const getRectSpy = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect');

    // Repeated sync events with 0 cutouts perform zero layout/style reads and zero redundant IPC calls.
    await act(async () => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      await new Promise((r) => setTimeout(r, 20));
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(setOverlayCutouts).toHaveBeenCalledTimes(initialCalls);
    expect(getComputedStyleSpy).not.toHaveBeenCalled();
    expect(getRectSpy).not.toHaveBeenCalled();

    // Open Control Center popover (creates a [data-aether-cutout="true"] node), then close it.
    getRectSpy.mockImplementation(function (this: HTMLElement) {
      if (this.dataset?.aetherCutout === 'true') {
        return {
          left: 900,
          top: 40,
          width: 320,
          height: 400,
          right: 1220,
          bottom: 440,
          x: 900,
          y: 40,
          toJSON: () => ({}),
        } as DOMRect;
      }
      return {
        left: 240,
        top: 40,
        width: 1200,
        height: 860,
        right: 1440,
        bottom: 900,
        x: 240,
        y: 40,
        toJSON: () => ({}),
      } as DOMRect;
    });

    const controlBtn = container.querySelector('[data-control-center-anchor="caption"]') as HTMLButtonElement;
    expect(controlBtn).not.toBeNull();
    await act(async () => {
      fireEvent.click(controlBtn);
    });

    await waitFor(
      () => {
        expect(container.querySelector('[data-aether-cutout="true"]')).not.toBeNull();
      },
      { timeout: 5000 }
    );
    const cutoutEl = container.querySelector('[data-aether-cutout="true"]') as HTMLElement;
    await waitFor(
      () => {
        expect(observeSpy).toHaveBeenCalledWith(cutoutEl);
      },
      { timeout: 5000 }
    );

    // Close popover -> transitions back to 0 cutouts, unobserves cutoutEl, and emits empty once.
    const callsBeforeClose = setOverlayCutouts.mock.calls.length;
    await act(async () => {
      fireEvent.click(controlBtn);
    });
    await waitFor(
      () => {
        expect(container.querySelector('[data-aether-cutout="true"]')).toBeNull();
      },
      { timeout: 5000 }
    );
    await waitFor(
      () => {
        expect(unobserveSpy).toHaveBeenCalledWith(cutoutEl);
        expect(setOverlayCutouts.mock.calls.length).toBeGreaterThanOrEqual(callsBeforeClose + 1);
      },
      { timeout: 5000 }
    );
    expect(setOverlayCutouts.mock.calls[setOverlayCutouts.mock.calls.length - 1]).toEqual([
      [],
      false,
      false,
      expect.objectContaining({
        devicePixelRatio: expect.any(Number),
        viewportWidth: expect.any(Number),
        viewportHeight: expect.any(Number),
      }),
    ]);

    const callsAfterClose = setOverlayCutouts.mock.calls.length;
    getRectSpy.mockClear();
    getComputedStyleSpy.mockClear();
    await act(async () => {
      window.dispatchEvent(new CustomEvent('aether:sync-cutouts'));
      await new Promise((r) => setTimeout(r, 20));
    });
    expect(setOverlayCutouts).toHaveBeenCalledTimes(callsAfterClose);
    expect(getRectSpy).not.toHaveBeenCalled();
    expect(getComputedStyleSpy).not.toHaveBeenCalled();
  });
});
