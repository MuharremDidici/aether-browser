import { describe, it, expect, vi } from 'vitest';

vi.mock('electron', () => ({
  app: { getPath: () => '', isPackaged: false },
  BrowserWindow: class {},
  dialog: {},
  session: {},
  WebContentsView: class {},
}));

import {
  HibernationEngine,
  isTabEligibleForHibernation,
  type HibernationHost,
} from '../src/main/hibernation-engine';
import { computeSplitBounds } from '../src/main/tab-manager';
import { ECO_MODE_PRESETS } from '../src/shared/constants';
import type { SplitViewState, Tab } from '../src/shared/types';

function makeTab(overrides: Partial<Tab> = {}): Tab {
  return {
    id: 'tab-1',
    url: 'https://example.com',
    title: 'Example',
    favicon: '',
    isLoading: false,
    canGoBack: false,
    canGoForward: false,
    isPinned: false,
    isMuted: false,
    isAudible: false,
    isHibernated: false,
    groupId: null,
    workspaceId: 'ws-default',
    memoryKB: 50_000,
    cpuPercent: 1.2,
    lastActiveAt: 1_000_000,
    isPrivate: false,
    zoomFactor: 1.0,
    ...overrides,
  };
}

const NO_SPLIT: SplitViewState = {
  enabled: false,
  leftTabId: null,
  rightTabId: null,
  activePane: 'left',
  ratio: 0.5,
};

describe('isTabEligibleForHibernation & HibernationEngine', () => {
  const baseNow = 1_000_000 + 10 * 60 * 1000; // 10 minutes idle

  it('never hibernates active, pinned, audible, already-hibernated, internal, or split-view tabs', () => {
    const idleTab = makeTab({ id: 'tab-idle', lastActiveAt: 1_000_000 });

    // Active tab
    expect(isTabEligibleForHibernation(idleTab, 'tab-idle', NO_SPLIT, baseNow, 5)).toBe(false);

    // Pinned tab
    expect(
      isTabEligibleForHibernation(makeTab({ id: 't-pin', isPinned: true }), 'other', NO_SPLIT, baseNow, 5),
    ).toBe(false);

    // Audible tab
    expect(
      isTabEligibleForHibernation(makeTab({ id: 't-aud', isAudible: true }), 'other', NO_SPLIT, baseNow, 5),
    ).toBe(false);

    // Already hibernated
    expect(
      isTabEligibleForHibernation(makeTab({ id: 't-hib', isHibernated: true }), 'other', NO_SPLIT, baseNow, 5),
    ).toBe(false);

    // Internal URL / about:blank
    expect(
      isTabEligibleForHibernation(makeTab({ id: 't-int', url: 'aether://newtab' }), 'other', NO_SPLIT, baseNow, 5),
    ).toBe(false);
    expect(
      isTabEligibleForHibernation(makeTab({ id: 't-blank', url: 'about:blank' }), 'other', NO_SPLIT, baseNow, 5),
    ).toBe(false);

    // Split view left & right tabs
    const split: SplitViewState = {
      enabled: true,
      leftTabId: 'tab-left',
      rightTabId: 'tab-right',
      activePane: 'left',
      ratio: 0.5,
    };
    expect(isTabEligibleForHibernation(makeTab({ id: 'tab-left' }), 'other', split, baseNow, 5)).toBe(false);
    expect(isTabEligibleForHibernation(makeTab({ id: 'tab-right' }), 'other', split, baseNow, 5)).toBe(false);
  });

  it('hibernates eligible idle tabs beyond threshold and respects Eco Mode profiles', () => {
    const tab3MinIdle = makeTab({ id: 't-3m', lastActiveAt: 1_000_000 });
    const now3Min = 1_000_000 + 3 * 60 * 1000;

    // Performance mode (threshold 0 -> disabled)
    expect(
      isTabEligibleForHibernation(
        tab3MinIdle,
        'active',
        NO_SPLIT,
        now3Min,
        ECO_MODE_PRESETS.performance.hibernateAfterMinutes,
      ),
    ).toBe(false);

    // Eco mode (threshold 5 min -> 3 min idle is NOT eligible yet)
    expect(
      isTabEligibleForHibernation(
        tab3MinIdle,
        'active',
        NO_SPLIT,
        now3Min,
        ECO_MODE_PRESETS.eco.hibernateAfterMinutes,
      ),
    ).toBe(false);

    // Ultra-Eco mode (threshold 2 min -> 3 min idle IS eligible)
    expect(
      isTabEligibleForHibernation(
        tab3MinIdle,
        'active',
        NO_SPLIT,
        now3Min,
        ECO_MODE_PRESETS['ultra-eco'].hibernateAfterMinutes,
      ),
    ).toBe(true);
  });

  it('HibernationEngine sweeps idle tabs and switches eco policies cleanly', () => {
    const now = Date.now();
    const tabs: Tab[] = [
      makeTab({ id: 'active', lastActiveAt: now - 20 * 60_000 }),
      makeTab({ id: 'idle-3m', lastActiveAt: now - 3 * 60_000 }),
      makeTab({ id: 'idle-10m', lastActiveAt: now - 10 * 60_000 }),
      makeTab({ id: 'pinned', isPinned: true, lastActiveAt: now - 30 * 60_000 }),
    ];

    const hibernatedIds: string[] = [];
    const appliedPolicies: string[] = [];

    const host: HibernationHost = {
      getTabs: () => tabs,
      getActiveTabId: () => 'active',
      getSplitView: () => NO_SPLIT,
      hibernateTab: (id) => {
        const t = tabs.find((x) => x.id === id);
        if (!t || t.isHibernated) return false;
        t.isHibernated = true;
        hibernatedIds.push(id);
        return true;
      },
      applyEcoPolicyToViews: (policy) => {
        appliedPolicies.push(policy.mode);
      },
    };

    const engine = new HibernationEngine(ECO_MODE_PRESETS.eco);
    engine.attachHost(host);
    expect(appliedPolicies).toEqual(['eco']);

    // Eco (5 min) should only hibernate idle-10m
    expect(engine.sweepIdleTabs(now)).toBe(1);
    expect(hibernatedIds).toEqual(['idle-10m']);

    // Switching to ultra-eco (2 min) applies policy and immediately sweeps idle-3m
    engine.setEcoMode('ultra-eco');
    expect(engine.getPolicy().mode).toBe('ultra-eco');
    expect(engine.getPolicy().backgroundFrameRate).toBe(1);
    expect(hibernatedIds).toEqual(['idle-10m', 'idle-3m']);

    // Savings estimation
    const savings = engine.estimateSavings(2, 100);
    expect(savings.memorySavedMB).toBeGreaterThan(150);
    expect(savings.cpuSavedPercent).toBeGreaterThan(3);
  });
});

describe('computeSplitBounds', () => {
  it('computes accurate left and right pane bounds with insets and divider gap', () => {
    const bounds = computeSplitBounds(
      { x: 0, y: 0, width: 1400, height: 900 },
      { top: 84, left: 220, right: 0, bottom: 24 },
      0.5,
      4,
    );

    // Available width = 1400 - 220 = 1180; minus 4px divider = 1176; 50% = 588 each
    expect(bounds.left).toEqual({ x: 220, y: 84, width: 588, height: 792 });
    expect(bounds.right).toEqual({ x: 220 + 588 + 4, y: 84, width: 588, height: 792 });
    expect(bounds.left.width + bounds.right.width + 4).toBe(1180);
  });

  it('clamps split ratio to [0.2, 0.8] and prevents negative dimensions', () => {
    const tooSmall = computeSplitBounds(
      { x: 0, y: 0, width: 1004, height: 600 },
      { top: 0, left: 0, right: 0, bottom: 0 },
      0.05,
      4,
    );
    expect(tooSmall.left.width).toBe(200);
    expect(tooSmall.right.width).toBe(800);

    const tooLarge = computeSplitBounds(
      { x: 0, y: 0, width: 1004, height: 600 },
      { top: 0, left: 0, right: 0, bottom: 0 },
      0.99,
      4,
    );
    expect(tooLarge.left.width).toBe(800);
    expect(tooLarge.right.width).toBe(200);

    // Degenerate tiny viewport should never yield negative sizes
    const tiny = computeSplitBounds(
      { x: 0, y: 0, width: 100, height: 50 },
      { top: 80, left: 200, right: 0, bottom: 0 },
      0.5,
      4,
    );
    expect(tiny.left.width).toBe(0);
    expect(tiny.left.height).toBe(0);
    expect(tiny.right.width).toBe(0);
    expect(tiny.right.height).toBe(0);
  });
});
