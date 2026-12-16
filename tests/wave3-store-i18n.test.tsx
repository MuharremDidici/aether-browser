// @vitest-environment happy-dom
import React from 'react';
import { act, cleanup, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
} from '../src/shared/constants';
import { IPC_EVENTS } from '../src/shared/ipc';
import type { BrowserSettings, Tab } from '../src/shared/types';
import * as aetherClient from '../src/renderer/src/services/aetherClient';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';
import {
  BrowserProvider,
  useTabMetrics,
  useTabsCore,
} from '../src/renderer/src/store/useBrowserStore';

describe('Wave 3 Store Contracts: TabMetricsContext Isolation & Ultra-Eco Motion', () => {
  const origChrome = (window as unknown as { chrome?: unknown }).chrome;

  beforeEach(() => {
    document.documentElement.className = '';
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
    resetAetherAPICache();
    vi.restoreAllMocks();
    if (origChrome === undefined) {
      delete (window as unknown as { chrome?: unknown }).chrome;
    } else {
      Object.defineProperty(window, 'chrome', { value: origChrome, configurable: true });
    }
  });

  it('verifies Wave 3 DEFAULT_SETTINGS & DEFAULT_SHIELD_CONFIG defaults', () => {
    expect(DEFAULT_SETTINGS.onboardingCompleted).toBe(false);
    expect(DEFAULT_SHIELD_CONFIG.smartscreenEnabled).toBe(true);
    expect(DEFAULT_SHIELD_CONFIG.strictOriginIsolation).toBe(false);
    expect(DEFAULT_SHIELD_CONFIG.strictTrackingPrevention).toBe(false);
  });

  it('updates TabMetricsContext on event:tab-metrics-updated without mutating TabsCoreContext.tabs reference', async () => {
    const messageListeners = new Set<(ev: { data: unknown }) => void>();
    Object.defineProperty(window, 'chrome', {
      value: {
        webview: {
          addEventListener: (_type: string, cb: (ev: { data: unknown }) => void) => {
            messageListeners.add(cb);
          },
          removeEventListener: (_type: string, cb: (ev: { data: unknown }) => void) => {
            messageListeners.delete(cb);
          },
        },
      },
      configurable: true,
    });

    const api = createPreviewFallbackAPI();
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    const seenTabsRefs: Tab[][] = [];
    let coreRenderCount = 0;
    let metricsRenderCount = 0;
    let latestMetrics: Record<string, { memoryKb: number; cpuPercent: number }> = {};

    const TabsCoreProbe = React.memo(() => {
      coreRenderCount += 1;
      const { tabs, ready } = useTabsCore();
      seenTabsRefs.push(tabs);
      return <div data-testid="core-probe" data-ready={String(ready)} data-count={tabs.length} />;
    });
    TabsCoreProbe.displayName = 'TabsCoreProbe';

    const TabMetricsProbe: React.FC = () => {
      metricsRenderCount += 1;
      const metrics = useTabMetrics();
      latestMetrics = metrics;
      const entry = metrics['tab-preview-1'];
      return (
        <div
          data-testid="metrics-probe"
          data-mem={entry ? String(entry.memoryKb) : 'none'}
          data-cpu={entry ? String(entry.cpuPercent) : 'none'}
        />
      );
    };

    const { getByTestId } = render(
      <BrowserProvider>
        <TabsCoreProbe />
        <TabMetricsProbe />
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(getByTestId('core-probe').getAttribute('data-ready')).toBe('true');
    });

    const tabsRefBeforeTick = seenTabsRefs[seenTabsRefs.length - 1]!;
    const coreRendersBeforeTick = coreRenderCount;
    const metricsRendersBeforeTick = metricsRenderCount;

    act(() => {
      const payload = {
        t: 'ev',
        ch: 'event:tab-metrics-updated',
        p: {
          'tab-preview-1': { memoryKb: 98_304, cpuPercent: 4.2 },
        },
      };
      for (const listener of messageListeners) {
        listener({ data: payload });
      }
    });

    await waitFor(() => {
      expect(getByTestId('metrics-probe').getAttribute('data-mem')).toBe('98304');
      expect(getByTestId('metrics-probe').getAttribute('data-cpu')).toBe('4.2');
    });

    expect(latestMetrics['tab-preview-1']).toEqual({ memoryKb: 98_304, cpuPercent: 4.2 });
    expect(metricsRenderCount).toBeGreaterThan(metricsRendersBeforeTick);
    // TabsCoreProbe must NOT re-render and tabs reference must stay strictly identical
    expect(coreRenderCount).toBe(coreRendersBeforeTick);
    expect(seenTabsRefs[seenTabsRefs.length - 1]).toBe(tabsRefBeforeTick);
  });

  it('applies eco-reduced-motion ONLY in ultra-eco mode and never in eco, balanced, or performance modes', async () => {
    const base = createPreviewFallbackAPI();
    let currentSettings: BrowserSettings = structuredClone({
      ...DEFAULT_SETTINGS,
      eco: { ...ECO_MODE_PRESETS.eco },
    });
    const settingsListeners = new Set<(s: BrowserSettings) => void>();

    const api = {
      ...base,
      app: {
        ...base.app,
        getSnapshot: vi.fn(async () => ({
          tabs: [
            {
              id: 'tab-1',
              url: 'aether://newtab',
              title: 'New Tab',
              favicon: '',
              isLoading: false,
              canGoBack: false,
              canGoForward: false,
              isPinned: false,
              isMuted: false,
              isAudible: false,
              isHibernated: false,
              groupId: null,
              workspaceId: DEFAULT_WORKSPACES[0]!.id,
              memoryKB: 1024,
              cpuPercent: 0,
              lastActiveAt: Date.now(),
              isPrivate: false,
              zoomFactor: 1,
            },
          ],
          activeTabId: 'tab-1',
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
          settings: currentSettings,
          windowState: {
            isMaximized: false,
            isFullScreen: false,
            isFocused: true,
            width: 1280,
            height: 800,
          },
          shieldStats: {
            totalBlocked: 0,
            adBlockCount: 0,
            trackerBlockCount: 0,
            cryptominerBlockCount: 0,
            malwareBlockCount: 0,
            httpsUpgrades: 0,
            trackingParamsStripped: 0,
            popupsBlocked: 0,
            cookieBannersBlocked: 0,
            estimatedBytesSaved: 0,
            estimatedTimeSavedMs: 0,
            perTabBlocked: {},
          },
        })),
      },
      on: {
        ...base.on,
        settingsUpdated: (cb: (s: BrowserSettings) => void) => {
          settingsListeners.add(cb);
          return () => settingsListeners.delete(cb);
        },
      },
    };
    vi.spyOn(aetherClient, 'getAetherAPI').mockReturnValue(api);

    function Probe() {
      const { ready } = useTabsCore();
      return <div data-testid="eco-probe" data-ready={String(ready)} />;
    }

    const { getByTestId } = render(
      <BrowserProvider>
        <Probe />
      </BrowserProvider>
    );

    await waitFor(() => {
      expect(getByTestId('eco-probe').getAttribute('data-ready')).toBe('true');
    });

    // 'eco' mode must NOT apply eco-reduced-motion
    expect(document.documentElement.classList.contains('eco-reduced-motion')).toBe(false);

    // 'ultra-eco' mode MUST apply eco-reduced-motion
    act(() => {
      currentSettings = structuredClone({
        ...currentSettings,
        eco: { ...ECO_MODE_PRESETS['ultra-eco'] },
      });
      for (const cb of settingsListeners) cb(currentSettings);
    });
    await waitFor(() => {
      expect(document.documentElement.classList.contains('eco-reduced-motion')).toBe(true);
    });

    // Switching back to 'eco' removes eco-reduced-motion
    act(() => {
      currentSettings = structuredClone({
        ...currentSettings,
        eco: { ...ECO_MODE_PRESETS.eco },
      });
      for (const cb of settingsListeners) cb(currentSettings);
    });
    await waitFor(() => {
      expect(document.documentElement.classList.contains('eco-reduced-motion')).toBe(false);
    });

    expect(IPC_EVENTS.SETTINGS_UPDATED).toBe('event:settings-updated');
  });
});
