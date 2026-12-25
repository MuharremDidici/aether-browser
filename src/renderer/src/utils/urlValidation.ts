export interface NormalizeHttpUrlOptions {
  /** Allow internal `aether://` URLs (defaults to `true` for bookmarks & quick dials). */
  allowAether?: boolean;
}

/**
 * Validates and normalizes user-entered URLs strictly to `http:`, `https:`,
 * and optionally `aether:`. Rejects control characters, whitespace inside bare hosts,
 * and unsafe schemes (`javascript:`, `data:`, `file:`, `vbscript:`, etc.).
 */
export function normalizeHttpUrl(
  raw: string,
  options: NormalizeHttpUrlOptions = {}
): string | null {
  const { allowAether = true } = options;
  const trimmed = raw.trim();
  if (!trimmed || /[\u0000-\u001f\u007f]/.test(trimmed)) return null;

  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        return parsed.hostname ? parsed.toString() : null;
      }
      if (allowAether && parsed.protocol === 'aether:') {
        return parsed.toString();
      }
      return null;
    } catch {
      return null;
    }
  }

  if (/\s/.test(trimmed)) return null;
  try {
    const candidate = new URL(`https://${trimmed}`);
    if (
      !candidate.hostname ||
      (!candidate.hostname.includes('.') && candidate.hostname !== 'localhost')
    ) {
      return null;
    }
    return candidate.toString();
  } catch {
    return null;
  }
}

function isValidIpv4Host(host: string): boolean {
  const parts = host.split('.');
  if (parts.length !== 4) return false;
  return parts.every((part) => {
    if (!/^\d{1,3}$/.test(part)) return false;
    const n = Number(part);
    return Number.isInteger(n) && n >= 0 && n <= 255;
  });
}

/**
 * Detects whether an omnibox/NTP query should be treated as a direct URL or `!bang`
 * rather than sent to a remote search-suggestions API.
 */
export function isDirectUrlOrBang(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  if (/^![a-z0-9]+(?:\s|$)/i.test(trimmed)) return true;
  if (/^(https?|aether|about|view-source):/i.test(trimmed)) return true;
  if (/\s/.test(trimmed)) return false;
  if (/^localhost(?::\d{1,5})?(?:[/?#].*)?$/i.test(trimmed)) return true;
  const ipv4Match = trimmed.match(/^(\d{1,3}(?:\.\d{1,3}){3})(?::(\d{1,5}))?(?:[/?#].*)?$/);
  if (ipv4Match && ipv4Match[1] && isValidIpv4Host(ipv4Match[1])) {
    if (ipv4Match[2]) {
      const port = Number(ipv4Match[2]);
      if (port < 1 || port > 65535) return false;
    }
    return true;
  }
  return /^[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}(?::\d{1,5})?(?:[/?#].*)?$/i.test(trimmed);
}
