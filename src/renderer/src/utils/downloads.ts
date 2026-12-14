import type { DownloadItem } from '@shared/types';

export interface AggregateDownloadProgress {
  activeCount: number;
  isIndeterminate: boolean;
  percent: number;
}

export interface ItemDownloadProgress {
  hasKnownTotal: boolean;
  percent: number;
}

export interface DownloadNotificationEvent {
  type: 'started' | 'completed' | 'interrupted';
  item: DownloadItem;
}

export interface DownloadNotificationBatch {
  events: DownloadNotificationEvent[];
  clearUnread: boolean;
  markUnread: boolean;
}

/**
 * Computes aggregate progress across active downloads, keeping indeterminate
 * (`totalBytes === 0`) downloads separate so they never skew known-size `%` to 100%.
 */
export function computeAggregateDownloadProgress(
  downloads: DownloadItem[]
): AggregateDownloadProgress {
  const active = downloads.filter((d) => d.state === 'progressing');
  if (active.length === 0) {
    return { activeCount: 0, isIndeterminate: false, percent: 0 };
  }

  const known = active.filter((d) => d.totalBytes > 0);
  if (known.length === 0) {
    return { activeCount: active.length, isIndeterminate: true, percent: 0 };
  }

  let received = 0;
  let total = 0;
  for (const d of known) {
    received += Math.max(0, d.receivedBytes);
    total += d.totalBytes;
  }

  const percent = total > 0 ? Math.min(100, Math.max(0, Math.round((received / total) * 100))) : 0;
  return {
    activeCount: active.length,
    isIndeterminate: false,
    percent,
  };
}

/**
 * Computes per-download progress without coercing unknown `totalBytes === 0` to `1`.
 */
export function computeItemDownloadProgress(dl: DownloadItem): ItemDownloadProgress {
  const hasKnownTotal = dl.totalBytes > 0;
  if (hasKnownTotal) {
    return {
      hasKnownTotal: true,
      percent: Math.min(100, Math.max(0, Math.round((dl.receivedBytes / dl.totalBytes) * 100))),
    };
  }
  return {
    hasKnownTotal: false,
    percent: dl.state === 'completed' ? 100 : 0,
  };
}

/**
 * Seeds notification tracking sets from the initial snapshot so existing downloads do not emit toasts.
 */
export function seedDownloadNotificationSets(
  downloads: DownloadItem[],
  startedIds: Set<string>,
  terminalIds: Set<string>
): void {
  for (const dl of downloads) {
    startedIds.add(dl.id);
    if (dl.state === 'completed' || dl.state === 'interrupted' || dl.state === 'cancelled') {
      terminalIds.add(dl.id);
    }
  }
}

/**
 * Collects deduplicated toast/unread transitions for a downloads update event.
 */
export function collectDownloadNotifications(
  downloads: DownloadItem[],
  startedIds: Set<string>,
  terminalIds: Set<string>
): DownloadNotificationBatch {
  const events: DownloadNotificationEvent[] = [];
  let clearUnread = false;
  let markUnread = false;

  for (const dl of downloads) {
    if (dl.state === 'progressing') {
      terminalIds.delete(dl.id);
      if (!startedIds.has(dl.id)) {
        startedIds.add(dl.id);
        clearUnread = true;
        events.push({ type: 'started', item: dl });
      }
    } else if (dl.state === 'completed') {
      startedIds.add(dl.id);
      if (!terminalIds.has(dl.id)) {
        terminalIds.add(dl.id);
        markUnread = true;
        events.push({ type: 'completed', item: dl });
      }
    } else if (dl.state === 'interrupted') {
      startedIds.add(dl.id);
      if (!terminalIds.has(dl.id)) {
        terminalIds.add(dl.id);
        events.push({ type: 'interrupted', item: dl });
      }
    } else if (dl.state === 'paused') {
      startedIds.add(dl.id);
    } else if (dl.state === 'cancelled') {
      startedIds.add(dl.id);
      terminalIds.add(dl.id);
    }
  }

  if (!markUnread && !downloads.some((d) => d.state === 'completed')) {
    clearUnread = true;
  }

  const currentIds = new Set(downloads.map((d) => d.id));
  for (const id of startedIds) {
    if (!currentIds.has(id)) startedIds.delete(id);
  }
  for (const id of terminalIds) {
    if (!currentIds.has(id)) terminalIds.delete(id);
  }

  return { events, clearUnread, markUnread };
}
