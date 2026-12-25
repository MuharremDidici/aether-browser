import { clipboardAutoClear } from './clipboard';
import { isSafeNavigationUrl } from './format';
import { logIgnoredError } from './logIgnoredError';

/** Returns true only when `rawUrl` is a safe `http:`/`https:` download URL suitable for copying. */
export function isCopyableDownloadUrl(rawUrl?: string | null): rawUrl is string {
  if (!rawUrl || !isSafeNavigationUrl(rawUrl)) return false;
  try {
    const parsed = new URL(rawUrl.trim());
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch (err) {
    logIgnoredError('downloadHelpers.isCopyableDownloadUrl', err);
    return false;
  }
}

/** Copies a download URL via Web Clipboard API with fallback to the native clipboard bridge. */
export async function copyDownloadUrlToClipboard(url: string): Promise<boolean> {
  if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(url);
      return true;
    } catch (err) {
      logIgnoredError('downloadHelpers.clipboardWrite', err);
    }
  }
  return clipboardAutoClear(url, 0);
}

/** Formats remaining download time using localized short unit suffixes. */
export function formatEtaSeconds(
  remainingBytes: number,
  speedBytesPerSec: number,
  units: { sec: string; min: string; hour: string }
): string | null {
  if (remainingBytes <= 0 || speedBytesPerSec <= 0) return null;
  const secs = Math.ceil(remainingBytes / speedBytesPerSec);
  if (!Number.isFinite(secs) || secs <= 0) return null;
  if (secs < 60) return `${secs}${units.sec}`;
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  if (mins < 60) {
    return remSecs > 0 ? `${mins}${units.min} ${remSecs}${units.sec}` : `${mins}${units.min}`;
  }
  const hrs = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hrs}${units.hour} ${remMins}${units.min}` : `${hrs}${units.hour}`;
}
