import type { WorkExpeditionStatus } from '@shared/types';
import { isSafeHttpUrl } from '../../../utils/navigation';

export function getStatusBadgeMeta(
  status: WorkExpeditionStatus,
  tl: (key: string, fallback: string) => string
): { label: string; className: string } {
  switch (status) {
    case 'pending':
      return {
        label: tl('work.statusPending', 'Pending'),
        className: 'bg-tonal-surface text-chrome-muted',
      };
    case 'running':
      return {
        label: tl('work.statusRunning', 'Running'),
        className: 'bg-tonal-indigo text-tonal-on-indigo',
      };
    case 'paused-checkpoint':
      return {
        label: tl('work.statusPausedForCheckpoint', 'Checkpoint'),
        className: 'bg-status-warning-bg text-status-warning-fg',
      };
    case 'completed':
      return {
        label: tl('work.statusCompleted', 'Completed'),
        className: 'bg-tonal-teal-soft text-tonal-on-teal-soft',
      };
    case 'budget-exhausted':
      return {
        label: tl('work.statusBudgetExhausted', 'Budget Reached'),
        className: 'bg-status-warning-bg text-status-warning-fg',
      };
    case 'cancelled':
      return {
        label: tl('work.statusCancelled', 'Cancelled'),
        className: 'bg-tonal-surface text-chrome-muted',
      };
  }
}

export function isExpeditionActive(status: WorkExpeditionStatus): boolean {
  return status === 'pending' || status === 'running' || status === 'paused-checkpoint';
}

function normalizeComparableUrl(raw: string): string | null {
  const safe = isSafeHttpUrl(raw);
  if (!safe) return null;
  try {
    const u = new URL(safe);
    const path = u.pathname === '/' ? '' : u.pathname;
    const hash =
      u.hash && (u.hash.startsWith('#/') || u.hash.startsWith('#!')) ? u.hash : '';
    return `${u.origin}${path}${u.search}${hash}`;
  } catch {
    return null;
  }
}

export function urlsMatch(a: string, b: string): boolean {
  const na = normalizeComparableUrl(a);
  const nb = normalizeComparableUrl(b);
  return Boolean(na && nb && na === nb);
}

export function formatCompactUrl(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    const host = u.hostname.replace(/^www\./i, '');
    const path = u.pathname === '/' ? '' : u.pathname;
    return `${host}${path}` || rawUrl;
  } catch {
    return rawUrl;
  }
}
