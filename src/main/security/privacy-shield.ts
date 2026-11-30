import * as fs from 'node:fs/promises';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Session, WebContents } from 'electron';
import { INTERNAL_PROTOCOL } from '../../shared/constants';
import type {
  BlockedRequestEvent,
  PermissionDecision,
  PermissionType,
  SitePermissionRecord,
} from '../../shared/security-types';
import { AdBlockEngine } from './adblock-engine';

const ALLOWED_NAV_PROTOCOLS = new Set<string>([
  'https:',
  'http:',
  INTERNAL_PROTOCOL,
  'about:',
]);

const BLOCKED_PROTOCOLS = new Set<string>([
  'javascript:',
  'vbscript:',
  'file:',
  'smb:',
  'ms-msdt:',
  'ms-officecmd:',
  'search-ms:',
  'shell:',
  'ftp:',
]);

const HIGH_ENTROPY_CLIENT_HINTS = new Set<string>([
  'sec-ch-ua-arch',
  'sec-ch-ua-bitness',
  'sec-ch-ua-full-version',
  'sec-ch-ua-full-version-list',
  'sec-ch-ua-model',
  'sec-ch-ua-platform-version',
  'sec-ch-ua-wow64',
  'sec-ch-ua-form-factors',
]);

const CHROME_UI_CSP =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none';";

const PERMISSION_MAP: Record<string, PermissionType> = {
  media: 'media',
  camera: 'camera',
  microphone: 'microphone',
  geolocation: 'geolocation',
  notifications: 'notifications',
  'clipboard-read': 'clipboard-read',
  'clipboard-sanitized-write': 'clipboard-sanitized-write',
  midi: 'midi',
  midiSysex: 'midi',
  usb: 'usb',
  serial: 'serial',
  hid: 'hid',
  pointerLock: 'pointerLock',
  fullscreen: 'fullscreen',
  openExternal: 'openExternal',
};

const SAFE_DEFAULT_ALLOW_PERMISSIONS = new Set<PermissionType>([
  'fullscreen',
  'clipboard-sanitized-write',
]);

function isLocalHostname(hostname: string): boolean {
  const lower = hostname.toLowerCase();
  return (
    lower === 'localhost' ||
    lower === '127.0.0.1' ||
    lower === '[::1]' ||
    lower === '::1' ||
    lower.endsWith('.localhost') ||
    lower.endsWith('.local')
  );
}

/**
 * Extracts a simple eTLD+1 / registrable site key for third-party cookie checks.
 */
function getSiteKey(urlStr: string): string | null {
  try {
    const parsed = new URL(urlStr);
    const host = parsed.hostname.toLowerCase();
    if (!host) return null;
    if (isLocalHostname(host) || /^\d+\.\d+\.\d+\.\d+$/.test(host) || host.startsWith('[')) {
      return host;
    }
    const parts = host.split('.');
    if (parts.length <= 2) return host;
    // Handle common two-part TLDs like .co.uk, .com.au, .co.jp
    const lastTwo = parts.slice(-2).join('.');
    if (/^(co|com|org|net|gov|edu|ac)\.[a-z]{2}$/.test(lastTwo) && parts.length >= 3) {
      return parts.slice(-3).join('.');
    }
    return lastTwo;
  } catch {
    return null;
  }
}

function getOriginFromUrl(urlStr: string): string {
  try {
    const parsed = new URL(urlStr);
    if (parsed.origin && parsed.origin !== 'null') {
      return parsed.origin.toLowerCase();
    }
    return `${parsed.protocol}//${parsed.hostname}`.toLowerCase();
  } catch {
    return '';
  }
}

function findHeaderKey(headers: Record<string, string | string[]>, targetLower: string): string | undefined {
  for (const key of Object.keys(headers)) {
    if (key.toLowerCase() === targetLower) {
      return key;
    }
  }
  return undefined;
}

export class PrivacyShield {
  private readonly adBlock: AdBlockEngine;
  private readonly userDataPath: string;
  private readonly permissionsFilePath: string;
  private readonly attachedSessions = new WeakSet<Session>();
  private readonly trackedSessions = new Map<string, Session>();

  private readonly webContentsToTabId = new Map<number, string>();
  private readonly tabIdToOrigin = new Map<string, string>();
  private readonly httpExemptHosts = new Set<string>();

  /** Map key: `${origin}::${permission}` */
  private readonly permissions = new Map<string, SitePermissionRecord>();
  private readonly blockedListeners = new Set<(event: BlockedRequestEvent) => void>();

  constructor(adBlock: AdBlockEngine, userDataPath: string) {
    this.adBlock = adBlock;
    this.userDataPath = userDataPath;
    this.permissionsFilePath = path.join(userDataPath, 'permissions.json');
  }

  public async initialize(): Promise<void> {
    await this.loadPermissions();
  }

  public addHttpExemption(hostOrUrl: string): void {
    try {
      const host = hostOrUrl.includes('://')
        ? new URL(hostOrUrl).hostname.toLowerCase()
        : hostOrUrl.trim().toLowerCase();
      if (host) this.httpExemptHosts.add(host);
    } catch {
      // ignore invalid host
    }
  }

  public onBlockedRequest(listener: (event: BlockedRequestEvent) => void): () => void {
    this.blockedListeners.add(listener);
    return () => {
      this.blockedListeners.delete(listener);
    };
  }

  public registerWebContents(contents: WebContents, tabId: string): void {
    this.webContentsToTabId.set(contents.id, tabId);

    const initialUrl = contents.getURL?.();
    if (initialUrl) {
      const origin = getOriginFromUrl(initialUrl);
      if (origin) this.tabIdToOrigin.set(tabId, origin);
    }

    this.applyWebRTCProtection(contents);

    const updateOrigin = (_event: unknown, url: string): void => {
      const origin = getOriginFromUrl(url);
      if (origin) {
        this.tabIdToOrigin.set(tabId, origin);
      }
    };

    contents.on('did-start-navigation', updateOrigin as never);
    contents.on('did-navigate', updateOrigin as never);
    contents.once('destroyed', () => {
      this.webContentsToTabId.delete(contents.id);
    });
  }

  public unregisterTab(tabId: string): void {
    this.tabIdToOrigin.delete(tabId);
    for (const [wcId, mappedTabId] of this.webContentsToTabId.entries()) {
      if (mappedTabId === tabId) {
        this.webContentsToTabId.delete(wcId);
      }
    }
  }

  /**
   * Restricts WebRTC ICE candidate gathering to prevent local/LAN IP leaks.
   */
  public applyWebRTCProtection(contents: WebContents): void {
    try {
      const config = this.adBlock.getConfig();
      if (typeof contents.setWebRTCIPHandlingPolicy === 'function') {
        contents.setWebRTCIPHandlingPolicy(
          config.enabled && config.antiFingerprint
            ? 'disable_non_proxied_udp'
            : 'default_public_interface_only',
        );
      }
    } catch {
      // Ignore if WebContents is destroyed or running in test mock
    }
  }

  /**
   * Attaches network-level request/header filtering and permission handlers to an Electron Session.
   */
  public attachToSession(ses: Session, partition = 'default'): void {
    this.trackedSessions.set(partition, ses);
    if (this.attachedSessions.has(ses)) {
      return;
    }
    this.attachedSessions.add(ses);

    // 1. onBeforeRequest: Protocol guard, Ad/Tracker/Miner/Malware blocker, HTTPS-Only, Tracking Param Stripper
    ses.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (details, callback) => {
      const url = details.url;

      // Allow internal Electron/Chromium dev/chrome resources
      if (
        url.startsWith('devtools://') ||
        url.startsWith('chrome-extension://') ||
        url.startsWith('chrome://') ||
        url.startsWith('aether://') ||
        url.startsWith('about:') ||
        url.startsWith('blob:') ||
        url.startsWith('data:')
      ) {
        callback({});
        return;
      }

      // Allow the bundled Chrome UI renderer files ONLY on the default Chrome UI session
      if (partition === 'default' && this.isBundledChromeUiFile(url)) {
        callback({});
        return;
      }

      // Block dangerous protocols
      if (!this.isRequestProtocolSafe(url)) {
        callback({ cancel: true });
        return;
      }

      const tabId = details.webContentsId !== undefined
        ? this.webContentsToTabId.get(details.webContentsId)
        : undefined;
      const pageOrigin =
        (tabId ? this.tabIdToOrigin.get(tabId) : undefined) ||
        (details.referrer ? getOriginFromUrl(details.referrer) : undefined);

      // Update tracked origin for mainFrame requests
      if (details.resourceType === 'mainFrame' && tabId) {
        const navOrigin = getOriginFromUrl(url);
        if (navOrigin) {
          this.tabIdToOrigin.set(tabId, navOrigin);
        }
      }

      // Ad, Tracker, Cryptominer, Malware blocking
      const decision = this.adBlock.shouldBlock(url, details.resourceType, pageOrigin);
      if (decision.blocked && decision.category) {
        this.adBlock.recordBlocked(decision.category, tabId, pageOrigin);
        this.emitBlocked({
          tabId,
          url,
          resourceType: details.resourceType,
          category: decision.category,
          ruleMatched: decision.rule ?? 'shield-rule',
          timestamp: Date.now(),
        });
        callback({ cancel: true });
        return;
      }

      const config = this.adBlock.getConfig();

      // HTTPS-Only Upgrade
      if (config.enabled && config.httpsOnly && url.startsWith('http://')) {
        try {
          const parsed = new URL(url);
          const host = parsed.hostname.toLowerCase();
          if (
            !isLocalHostname(host) &&
            !this.httpExemptHosts.has(host) &&
            !this.adBlock.isOriginWhitelisted(host)
          ) {
            parsed.protocol = 'https:';
            this.adBlock.recordHttpsUpgrade();
            callback({ redirectURL: parsed.toString() });
            return;
          }
        } catch {
          // Ignore malformed URLs
        }
      }

      // Strip tracking query parameters on top-level GET navigations
      if (
        config.enabled &&
        config.stripTrackingParams &&
        details.resourceType === 'mainFrame' &&
        details.method === 'GET' &&
        url.includes('?')
      ) {
        const stripped = this.adBlock.stripTrackingParameters(url);
        if (stripped.strippedCount > 0 && stripped.url !== url) {
          callback({ redirectURL: stripped.url });
          return;
        }
      }

      callback({});
    });

    // 2. onBeforeSendHeaders: GPC/DNT, Referer policy, 3P Cookie stripping, Client Hints & UA normalization
    ses.webRequest.onBeforeSendHeaders({ urls: ['<all_urls>'] }, (details, callback) => {
      const config = this.adBlock.getConfig();
      if (!config.enabled) {
        callback({ requestHeaders: details.requestHeaders });
        return;
      }

      const headers: Record<string, string> = { ...details.requestHeaders };

      // Global Privacy Control & DNT
      headers['Sec-GPC'] = '1';
      headers['DNT'] = '1';

      // Normalize User-Agent to remove Electron / Aether fingerprints
      const uaKey = findHeaderKey(headers, 'user-agent');
      if (uaKey && headers[uaKey]) {
        headers[uaKey] = headers[uaKey]
          .replace(/\s+Electron\/[^\s]+/gi, '')
          .replace(/\s+aether-browser\/[^\s]+/gi, '');
      }

      // Strip high-entropy Client Hints when anti-fingerprinting is enabled
      if (config.antiFingerprint) {
        for (const key of Object.keys(headers)) {
          if (HIGH_ENTROPY_CLIENT_HINTS.has(key.toLowerCase())) {
            delete headers[key];
          }
        }
      }

      // Referer hygiene: strict-origin-when-cross-origin
      const refererKey = findHeaderKey(headers, 'referer');
      if (refererKey && headers[refererKey]) {
        const sanitizedRef = this.sanitizeReferer(headers[refererKey], details.url);
        if (sanitizedRef === null) {
          delete headers[refererKey];
        } else {
          headers[refererKey] = sanitizedRef;
        }
      }

      // Strip third-party Cookies on subresources
      if (config.blockThirdPartyCookies && details.resourceType !== 'mainFrame') {
        const tabId = details.webContentsId !== undefined
          ? this.webContentsToTabId.get(details.webContentsId)
          : undefined;
        const pageOrigin =
          (tabId ? this.tabIdToOrigin.get(tabId) : undefined) ||
          (refererKey ? headers[refererKey] : undefined);

        if (
          pageOrigin &&
          !this.adBlock.isOriginWhitelisted(pageOrigin) &&
          this.isThirdParty(details.url, pageOrigin)
        ) {
          const cookieKey = findHeaderKey(headers, 'cookie');
          if (cookieKey) {
            delete headers[cookieKey];
          }
        }
      }

      callback({ requestHeaders: headers });
    });

    // 3. onHeadersReceived: 3P Set-Cookie stripping & strict CSP for internal Chrome UI
    ses.webRequest.onHeadersReceived({ urls: ['<all_urls>'] }, (details, callback) => {
      const config = this.adBlock.getConfig();
      const responseHeaders: Record<string, string[]> = { ...(details.responseHeaders ?? {}) };

      // Enforce strict CSP on internal aether:// pages
      if (details.url.startsWith(`${INTERNAL_PROTOCOL}//`)) {
        const existingCspKey = findHeaderKey(responseHeaders, 'content-security-policy');
        if (existingCspKey) {
          delete responseHeaders[existingCspKey];
        }
        responseHeaders['Content-Security-Policy'] = [CHROME_UI_CSP];
      }

      // Strip Set-Cookie on third-party responses
      if (config.enabled && config.blockThirdPartyCookies && details.resourceType !== 'mainFrame') {
        const tabId = details.webContentsId !== undefined
          ? this.webContentsToTabId.get(details.webContentsId)
          : undefined;
        const pageOrigin =
          (tabId ? this.tabIdToOrigin.get(tabId) : undefined) ||
          (details.referrer ? getOriginFromUrl(details.referrer) : undefined);

        if (
          pageOrigin &&
          !this.adBlock.isOriginWhitelisted(pageOrigin) &&
          this.isThirdParty(details.url, pageOrigin)
        ) {
          const setCookieKey = findHeaderKey(responseHeaders, 'set-cookie');
          if (setCookieKey) {
            delete responseHeaders[setCookieKey];
          }
        }
      }

      callback({ responseHeaders });
    });

    // 4. Permission Request Handler (deny-by-default for sensitive permissions)
    ses.setPermissionRequestHandler((webContents, permission, callback, details) => {
      const rawOrigin = details?.requestingUrl || webContents?.getURL?.() || '';
      const decision = this.evaluatePermission(rawOrigin, permission);
      callback(decision);
    });

    // 5. Synchronous Permission Check Handler
    ses.setPermissionCheckHandler((webContents, permission, requestingOrigin) => {
      const rawOrigin = requestingOrigin || webContents?.getURL?.() || '';
      return this.evaluatePermission(rawOrigin, permission);
    });
  }

  public evaluatePermission(originOrUrl: string, rawPermission: string): boolean {
    const mapped = PERMISSION_MAP[rawPermission];
    if (!mapped) {
      // Unknown permissions are denied by default
      return false;
    }

    const origin = getOriginFromUrl(originOrUrl) || originOrUrl.trim().toLowerCase();
    if (!origin) {
      return SAFE_DEFAULT_ALLOW_PERMISSIONS.has(mapped);
    }

    // Internal Aether pages have safe defaults
    if (origin.startsWith(`${INTERNAL_PROTOCOL}//`)) {
      return SAFE_DEFAULT_ALLOW_PERMISSIONS.has(mapped);
    }

    const record = this.permissions.get(`${origin}::${mapped}`);
    if (record) {
      if (record.decision === 'allow') return true;
      if (record.decision === 'deny') return false;
      // 'ask' falls through to safe default (deny for sensitive, allow for benign)
    }

    return SAFE_DEFAULT_ALLOW_PERMISSIONS.has(mapped);
  }

  public getPermissions(origin?: string): SitePermissionRecord[] {
    const targetOrigin = origin ? (getOriginFromUrl(origin) || origin.trim().toLowerCase()) : null;
    const result: SitePermissionRecord[] = [];
    for (const record of this.permissions.values()) {
      if (!targetOrigin || record.origin === targetOrigin) {
        result.push({ ...record });
      }
    }
    return result.sort((a, b) => b.updatedAt - a.updatedAt);
  }

  public setPermission(
    originOrUrl: string,
    permission: PermissionType,
    decision: PermissionDecision,
  ): void {
    const origin = getOriginFromUrl(originOrUrl) || originOrUrl.trim().toLowerCase();
    if (!origin) return;

    const key = `${origin}::${permission}`;
    if (decision === 'ask') {
      this.permissions.delete(key);
    } else {
      this.permissions.set(key, {
        origin,
        permission,
        decision,
        updatedAt: Date.now(),
      });
    }
    void this.savePermissions();
  }

  public clearPermissions(origin?: string): void {
    if (!origin) {
      this.permissions.clear();
    } else {
      const target = getOriginFromUrl(origin) || origin.trim().toLowerCase();
      for (const [key, rec] of this.permissions.entries()) {
        if (rec.origin === target) {
          this.permissions.delete(key);
        }
      }
    }
    void this.savePermissions();
  }

  public async clearBrowsingData(options: {
    cookies?: boolean;
    cache?: boolean;
    storage?: boolean;
    partition?: string;
  }): Promise<void> {
    const sessionsToClear: Session[] = [];

    if (options.partition) {
      const tracked = this.trackedSessions.get(options.partition);
      if (tracked) {
        sessionsToClear.push(tracked);
      } else {
        try {
          const { session } = await import('electron');
          if (session?.fromPartition) {
            sessionsToClear.push(session.fromPartition(options.partition));
          }
        } catch {
          // Running outside Electron (e.g. unit test)
        }
      }
    } else {
      for (const ses of this.trackedSessions.values()) {
        sessionsToClear.push(ses);
      }
      if (sessionsToClear.length === 0) {
        try {
          const { session } = await import('electron');
          if (session?.defaultSession) {
            sessionsToClear.push(session.defaultSession);
          }
        } catch {
          // Running outside Electron
        }
      }
    }

    const storages: Array<
      | 'cookies'
      | 'filesystem'
      | 'indexdb'
      | 'localstorage'
      | 'shadercache'
      | 'websql'
      | 'serviceworkers'
      | 'cachestorage'
    > = [];
    if (options.cookies) {
      storages.push('cookies');
    }
    if (options.storage) {
      storages.push(
        'filesystem',
        'indexdb',
        'localstorage',
        'shadercache',
        'websql',
        'serviceworkers',
        'cachestorage',
      );
    }

    for (const ses of sessionsToClear) {
      if (options.cache && typeof ses.clearCache === 'function') {
        await ses.clearCache();
      }
      if (storages.length > 0 && typeof ses.clearStorageData === 'function') {
        await ses.clearStorageData({ storages });
      }
    }
  }

  /**
   * Validates whether a URL is safe to navigate to from the Omnibox or web content.
   */
  public isUrlAllowed(url: string): boolean {
    const trimmed = url.trim();
    if (!trimmed) return false;
    if (trimmed.toLowerCase() === 'about:blank') return true;

    try {
      const parsed = new URL(trimmed);
      const proto = parsed.protocol.toLowerCase();
      if (BLOCKED_PROTOCOLS.has(proto)) return false;
      return ALLOWED_NAV_PROTOCOLS.has(proto);
    } catch {
      return false;
    }
  }

  /**
   * Sanitizes a raw URL string: trims control characters, blocks dangerous schemes,
   * strips tracking parameters if enabled, and normalizes to a valid URL or `about:blank`.
   */
  public sanitizeUrl(rawUrl: string): string {
    // Strip ASCII control characters and whitespace
    const cleaned = rawUrl.replace(/[\u0000-\u001F\u007F]/g, '').trim();
    if (!cleaned) return 'about:blank';

    if (cleaned.toLowerCase() === 'about:blank') {
      return 'about:blank';
    }

    // Reject dangerous schemes immediately
    const lower = cleaned.toLowerCase();
    for (const blocked of BLOCKED_PROTOCOLS) {
      if (lower.startsWith(blocked)) {
        return 'about:blank';
      }
    }

    let candidate = cleaned;
    if (!/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(candidate)) {
      candidate = `https://${candidate}`;
    }

    if (!this.isUrlAllowed(candidate)) {
      return 'about:blank';
    }

    const stripped = this.adBlock.stripTrackingParameters(candidate);
    return stripped.url;
  }

  private isBundledChromeUiFile(requestUrl: string): boolean {
    if (!requestUrl.startsWith('file://')) return false;
    try {
      const resolvedFile = path.resolve(fileURLToPath(requestUrl));
      const rendererRoot = path.resolve(__dirname, '../renderer');
      if (process.platform === 'win32') {
        const lowerFile = resolvedFile.toLowerCase();
        const lowerRoot = rendererRoot.toLowerCase();
        return lowerFile === lowerRoot || lowerFile.startsWith(`${lowerRoot}${path.sep}`);
      }
      return resolvedFile === rendererRoot || resolvedFile.startsWith(`${rendererRoot}${path.sep}`);
    } catch {
      return false;
    }
  }

  private isRequestProtocolSafe(url: string): boolean {
    try {
      const parsed = new URL(url);
      const proto = parsed.protocol.toLowerCase();
      if (BLOCKED_PROTOCOLS.has(proto)) return false;
      return proto === 'https:' || proto === 'http:' || proto === 'ws:' || proto === 'wss:';
    } catch {
      return false;
    }
  }

  private sanitizeReferer(referer: string, targetUrl: string): string | null {
    try {
      const refUrl = new URL(referer);
      const dstUrl = new URL(targetUrl);

      // Never send Referer on HTTPS -> HTTP downgrade
      if (refUrl.protocol === 'https:' && dstUrl.protocol === 'http:') {
        return null;
      }

      // Same-origin: keep full referer
      if (refUrl.origin === dstUrl.origin) {
        return referer;
      }

      // Cross-origin: strict-origin-when-cross-origin (origin + trailing slash)
      return `${refUrl.origin}/`;
    } catch {
      return null;
    }
  }

  private isThirdParty(requestUrl: string, pageOrigin: string): boolean {
    const reqSite = getSiteKey(requestUrl);
    const pageSite = getSiteKey(pageOrigin);
    if (!reqSite || !pageSite) return false;
    return reqSite !== pageSite;
  }

  private emitBlocked(event: BlockedRequestEvent): void {
    for (const listener of this.blockedListeners) {
      try {
        listener(event);
      } catch {
        // Isolate listener errors
      }
    }
  }

  private async loadPermissions(): Promise<void> {
    try {
      const raw = await fs.readFile(this.permissionsFilePath, 'utf-8');
      const parsed = JSON.parse(raw) as unknown;
      if (Array.isArray(parsed)) {
        for (const item of parsed) {
          if (
            item &&
            typeof item === 'object' &&
            typeof item.origin === 'string' &&
            typeof item.permission === 'string' &&
            (item.decision === 'allow' || item.decision === 'deny')
          ) {
            const rec: SitePermissionRecord = {
              origin: item.origin,
              permission: item.permission as PermissionType,
              decision: item.decision,
              updatedAt: typeof item.updatedAt === 'number' ? item.updatedAt : Date.now(),
            };
            this.permissions.set(`${rec.origin}::${rec.permission}`, rec);
          }
        }
      }
    } catch {
      // File may not exist on first run
    }
  }

  private async savePermissions(): Promise<void> {
    try {
      await fs.mkdir(this.userDataPath, { recursive: true });
      const data = JSON.stringify(Array.from(this.permissions.values()), null, 2);
      const tmpPath = `${this.permissionsFilePath}.tmp`;
      await fs.writeFile(tmpPath, data, 'utf-8');
      await fs.rename(tmpPath, this.permissionsFilePath);
    } catch {
      // Ignore write failures in read-only test environments
    }
  }
}
