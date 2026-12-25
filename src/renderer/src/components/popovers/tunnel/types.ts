import type { TunnelConfig, TunnelStatus } from '@shared/security-types';

export type ExtendedTunnelStatus = TunnelStatus & {
  onionSupported?: boolean;
  firstPartyIsolation?: boolean;
  torBridges?: string[];
  torEphemeralPrivate?: boolean;
  quicDirect?: boolean;
};

export type ExtendedTunnelConfig = TunnelConfig & {
  torBridges?: string[];
  torEphemeralPrivate?: boolean;
};

export type TunnelTranslateFn = (key: string, vars?: Record<string, string | number>) => string;

export const DOH_PROVIDERS: ReadonlyArray<{ id: string; labelKey: string }> = [
  { id: 'cloudflare', labelKey: 'doh.cloudflare' },
  { id: 'quad9', labelKey: 'doh.quad9' },
  { id: 'google', labelKey: 'doh.google' },
  { id: 'mullvad', labelKey: 'doh.mullvad' },
  { id: 'nextdns', labelKey: 'doh.nextdns' },
  { id: 'adguard', labelKey: 'doh.adguard' },
  { id: 'custom', labelKey: 'doh.custom' },
];

export function isValidCustomDohUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'https:' && Boolean(parsed.hostname) && parsed.hostname.includes('.');
  } catch {
    return false;
  }
}
