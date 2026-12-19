import type { SystemMetrics } from '@shared/types';

export type ExtendedSystemMetrics = SystemMetrics & {
  gpuProcessCpuPercent?: number;
  estimatedRamSavedMb?: number;
  ramSavedMb?: number;
};

export type SortColumn = 'name' | 'cpu' | 'memory';
export type SortDirection = 'asc' | 'desc';
export type TaskFilter = 'all' | 'active' | 'hibernated' | 'core';

export interface TelemetrySample {
  cpu: number;
  ramMb: number;
}

export const MAX_SPARKLINE_SAMPLES = 30;

export function buildSparklinePoints(
  values: number[],
  maxVal: number,
  width: number,
  height: number
): string {
  if (values.length === 0) return '';
  const safeMax = Math.max(1, maxVal);
  if (values.length === 1) {
    const y = height - (Math.min(safeMax, Math.max(0, values[0] ?? 0)) / safeMax) * (height - 4) - 2;
    return `0,${y.toFixed(1)} ${width},${y.toFixed(1)}`;
  }
  return values
    .map((val, idx) => {
      const x = (idx / (values.length - 1)) * width;
      const clamped = Math.min(safeMax, Math.max(0, val));
      const y = height - (clamped / safeMax) * (height - 4) - 2;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
}

export function buildSparklineArea(points: string, width: number, height: number): string {
  if (!points) return '';
  return `0,${height} ${points} ${width},${height}`;
}
