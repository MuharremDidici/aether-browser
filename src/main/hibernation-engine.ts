import type { EcoMode, EcoPolicy, SplitViewState, Tab } from '../shared/types';
import { ECO_MODE_PRESETS, INTERNAL_PROTOCOL } from '../shared/constants';

export interface HibernationHost {
  getTabs(): Tab[];
  getActiveTabId(): string | null;
  getSplitView(): SplitViewState;
  hibernateTab(tabId: string): boolean;
  applyEcoPolicyToViews(policy: EcoPolicy): void;
}

const ESTIMATED_MB_PER_HIBERNATED_TAB = 85;
const ESTIMATED_CPU_PER_HIBERNATED_TAB = 1.8;

/**
 * Pure predicate used both by HibernationEngine and unit tests.
 */
export function isTabEligibleForHibernation(
  tab: Tab,
  activeTabId: string | null,
  splitView: SplitViewState,
  now: number,
  thresholdMinutes: number,
): boolean {
  if (thresholdMinutes <= 0) return false;
  if (tab.isHibernated) return false;
  if (tab.isPinned) return false;
  if (tab.isAudible) return false;
  if (tab.id === activeTabId) return false;
  if (
    splitView.enabled &&
    (tab.id === splitView.leftTabId || tab.id === splitView.rightTabId)
  ) {
    return false;
  }
  if (!tab.url || tab.url.startsWith(INTERNAL_PROTOCOL) || tab.url === 'about:blank') {
    return false;
  }

  const idleMs = now - tab.lastActiveAt;
  return idleMs >= thresholdMinutes * 60 * 1000;
}

/**
 * Automatic & manual Tab Hibernation + Eco Mode policy controller.
 */
export class HibernationEngine {
  private policy: EcoPolicy;
  private host: HibernationHost | null = null;
  private timer: NodeJS.Timeout | null = null;
  private checkIntervalMs: number;

  constructor(initialPolicy?: EcoPolicy, checkIntervalMs = 30_000) {
    this.policy = initialPolicy
      ? { ...initialPolicy }
      : { ...ECO_MODE_PRESETS.eco };
    this.checkIntervalMs = checkIntervalMs;
  }

  attachHost(host: HibernationHost): void {
    this.host = host;
    this.host.applyEcoPolicyToViews(this.policy);
  }

  start(): void {
    if (this.timer) return;
    this.timer = setInterval(() => {
      this.sweepIdleTabs();
    }, this.checkIntervalMs);
    this.timer.unref?.();
  }

  stop(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  getPolicy(): EcoPolicy {
    return { ...this.policy };
  }

  setEcoMode(mode: EcoMode): EcoPolicy {
    this.policy = { ...ECO_MODE_PRESETS[mode] };
    this.host?.applyEcoPolicyToViews(this.policy);
    this.sweepIdleTabs();
    return this.getPolicy();
  }

  updatePolicy(patch: Partial<EcoPolicy>): EcoPolicy {
    if (patch.mode && patch.mode !== this.policy.mode) {
      this.policy = { ...ECO_MODE_PRESETS[patch.mode], ...patch };
    } else {
      this.policy = { ...this.policy, ...patch };
    }
    this.host?.applyEcoPolicyToViews(this.policy);
    return this.getPolicy();
  }

  sweepIdleTabs(now = Date.now()): number {
    if (!this.host || this.policy.hibernateAfterMinutes <= 0) return 0;
    const tabs = this.host.getTabs();
    const activeTabId = this.host.getActiveTabId();
    const splitView = this.host.getSplitView();

    let hibernated = 0;
    for (const tab of tabs) {
      if (
        isTabEligibleForHibernation(
          tab,
          activeTabId,
          splitView,
          now,
          this.policy.hibernateAfterMinutes,
        )
      ) {
        if (this.host.hibernateTab(tab.id)) {
          hibernated++;
        }
      }
    }
    return hibernated;
  }

  hibernateAllInactive(): number {
    if (!this.host) return 0;
    const tabs = this.host.getTabs();
    const activeTabId = this.host.getActiveTabId();
    const splitView = this.host.getSplitView();

    let count = 0;
    for (const tab of tabs) {
      if (
        isTabEligibleForHibernation(tab, activeTabId, splitView, Date.now(), 0.0001) ||
        (!tab.isHibernated &&
          !tab.isPinned &&
          !tab.isAudible &&
          tab.id !== activeTabId &&
          !(splitView.enabled && (tab.id === splitView.leftTabId || tab.id === splitView.rightTabId)) &&
          tab.url &&
          !tab.url.startsWith(INTERNAL_PROTOCOL))
      ) {
        if (this.host.hibernateTab(tab.id)) {
          count++;
        }
      }
    }
    return count;
  }

  estimateSavings(hibernatedTabCount: number, blockedRequestsCount = 0): {
    memorySavedMB: number;
    cpuSavedPercent: number;
  } {
    const adBlockMemMB = Math.min(250, Math.round(blockedRequestsCount * 0.12));
    const adBlockCpu = Math.min(12, Number((blockedRequestsCount * 0.015).toFixed(1)));
    const memorySavedMB = hibernatedTabCount * ESTIMATED_MB_PER_HIBERNATED_TAB + adBlockMemMB;
    const cpuSavedPercent = Number(
      (hibernatedTabCount * ESTIMATED_CPU_PER_HIBERNATED_TAB + adBlockCpu).toFixed(1),
    );
    return { memorySavedMB, cpuSavedPercent };
  }
}
