import { app } from 'electron';
import type { EcoMode, ProcessMetric, SystemMetrics, Tab } from '../shared/types';

export interface PerformanceDataSource {
  getTabs(): Tab[];
  getTabProcessMap(): Map<number, { tabId: string; title: string }>;
  updateTabMetrics(metricsByTabId: Map<string, { cpuPercent: number; memoryKB: number }>): void;
  getEcoMode(): EcoMode;
  getEstimatedSavings(hibernatedCount: number): { memorySavedMB: number; cpuSavedPercent: number };
}

/**
 * Low-overhead real-time telemetry collector using Electron's `app.getAppMetrics()`.
 * Pauses automatically when the window is minimized to keep idle CPU near 0%.
 */
export class PerformanceMonitor {
  private readonly source: PerformanceDataSource;
  private readonly onMetrics: (metrics: SystemMetrics) => void;
  private timer: NodeJS.Timeout | null = null;
  private paused = false;
  private latestMetrics: SystemMetrics;
  private intervalMs: number;

  constructor(
    source: PerformanceDataSource,
    onMetrics: (metrics: SystemMetrics) => void,
    intervalMs = 2500,
  ) {
    this.source = source;
    this.onMetrics = onMetrics;
    this.intervalMs = intervalMs;
    this.latestMetrics = this.createEmptyMetrics();
  }

  private createEmptyMetrics(): SystemMetrics {
    return {
      timestamp: Date.now(),
      totalCpuPercent: 0,
      totalMemoryMB: 0,
      gpuMemoryMB: 0,
      gpuCpuPercent: 0,
      activeTabCount: 0,
      hibernatedTabCount: 0,
      estimatedMemorySavedMB: 0,
      estimatedCpuSavedPercent: 0,
      ecoMode: this.source.getEcoMode(),
      processes: [],
    };
  }

  start(): void {
    if (this.timer) return;
    this.collect();
    this.timer = setInterval(() => {
      if (!this.paused) {
        this.collect();
      }
    }, this.intervalMs);
    this.timer.unref?.();
  }

  stop(): void {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  setPaused(paused: boolean): void {
    this.paused = paused;
  }

  getLatestMetrics(): SystemMetrics {
    return structuredClone(this.latestMetrics);
  }

  collect(): SystemMetrics {
    const rawMetrics = app.getAppMetrics();
    const pidToTab = this.source.getTabProcessMap();
    const tabs = this.source.getTabs();

    let totalCpu = 0;
    let totalMemoryKB = 0;
    let gpuMemoryKB = 0;
    let gpuCpu = 0;

    const perTabMetrics = new Map<string, { cpuPercent: number; memoryKB: number }>();
    const processes: ProcessMetric[] = [];

    for (const proc of rawMetrics) {
      const cpu = Number((proc.cpu?.percentCPUUsage ?? 0).toFixed(1));
      const memKB = Math.round(proc.memory?.workingSetSize ?? 0);

      totalCpu += cpu;
      totalMemoryKB += memKB;

      if (proc.type === 'GPU') {
        gpuMemoryKB += memKB;
        gpuCpu += cpu;
      }

      const tabMatch = pidToTab.get(proc.pid);
      if (tabMatch) {
        const existing = perTabMetrics.get(tabMatch.tabId) ?? {
          cpuPercent: 0,
          memoryKB: 0,
        };
        existing.cpuPercent = Number((existing.cpuPercent + cpu).toFixed(1));
        existing.memoryKB += memKB;
        perTabMetrics.set(tabMatch.tabId, existing);
      }

      processes.push({
        pid: proc.pid,
        type: proc.type,
        name: tabMatch ? `Tab: ${tabMatch.title}` : proc.name || proc.type,
        cpuPercent: cpu,
        memoryKB: memKB,
        tabId: tabMatch?.tabId,
        tabTitle: tabMatch?.title,
      });
    }

    this.source.updateTabMetrics(perTabMetrics);

    const hibernatedTabCount = tabs.filter((t) => t.isHibernated).length;
    const activeTabCount = tabs.length - hibernatedTabCount;
    const savings = this.source.getEstimatedSavings(hibernatedTabCount);

    const snapshot: SystemMetrics = {
      timestamp: Date.now(),
      totalCpuPercent: Number(totalCpu.toFixed(1)),
      totalMemoryMB: Math.round(totalMemoryKB / 1024),
      gpuMemoryMB: Math.round(gpuMemoryKB / 1024),
      gpuCpuPercent: Number(gpuCpu.toFixed(1)),
      activeTabCount,
      hibernatedTabCount,
      estimatedMemorySavedMB: savings.memorySavedMB,
      estimatedCpuSavedPercent: savings.cpuSavedPercent,
      ecoMode: this.source.getEcoMode(),
      processes: processes.sort((a, b) => b.memoryKB - a.memoryKB),
    };

    this.latestMetrics = snapshot;
    this.onMetrics(snapshot);
    return snapshot;
  }
}
