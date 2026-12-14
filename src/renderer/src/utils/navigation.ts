import type { AetherAPI } from '@shared/ipc';
import { isSafeNavigationUrl } from './format';

const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;

/**
 * Strictly validates that `raw` is an `http:` or `https:` URL with a non-empty hostname
 * and no ASCII control characters, returning the canonical `parsed.toString()` or `null`.
 */
export function isSafeHttpUrl(raw?: string | null): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed || CONTROL_CHAR_RE.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return null;
    }
    if (!parsed.hostname) {
      return null;
    }
    return parsed.toString();
  } catch {
    return null;
  }
}

export interface OpenUrlInBrowserOptions {
  activeTabId?: string | null;
  background?: boolean;
  newTab?: boolean;
  workspaceId?: string;
  httpOnly?: boolean;
  onError?: (err: unknown) => void;
}

/**
 * Shared safe URL opener for renderer pages and panels (Bookmarks, History, Reading List, NTP).
 * Validates the target URL before dispatching to `api.tabs.navigate` or `api.tabs.create`.
 */
export async function openUrlInBrowser(
  api: Pick<AetherAPI, 'tabs'>,
  rawUrl: string,
  opts: OpenUrlInBrowserOptions = {}
): Promise<boolean> {
  const trimmed = typeof rawUrl === 'string' ? rawUrl.trim() : '';
  const safeUrl = opts.httpOnly
    ? isSafeHttpUrl(trimmed)
    : isSafeNavigationUrl(trimmed)
      ? trimmed
      : null;

  if (!safeUrl) {
    opts.onError?.(new Error('Unsafe navigation URL'));
    return false;
  }

  try {
    if (opts.background) {
      await api.tabs.create({
        url: safeUrl,
        activate: false,
        ...(opts.workspaceId ? { workspaceId: opts.workspaceId } : {}),
      });
      return true;
    }
    if (!opts.newTab && opts.activeTabId) {
      await api.tabs.navigate(opts.activeTabId, safeUrl);
      return true;
    }
    await api.tabs.create({
      url: safeUrl,
      activate: true,
      ...(opts.workspaceId ? { workspaceId: opts.workspaceId } : {}),
    });
    return true;
  } catch (err) {
    opts.onError?.(err);
    return false;
  }
}
