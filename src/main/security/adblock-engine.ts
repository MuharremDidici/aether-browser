import { DEFAULT_SHIELD_CONFIG } from '../../shared/constants';
import type { ShieldConfig, ShieldStats } from '../../shared/security-types';

export type BlockCategory = 'ad' | 'tracker' | 'cryptominer' | 'malware' | 'custom';

export interface BlockDecision {
  blocked: boolean;
  category?: BlockCategory;
  rule?: string;
}

interface UrlPatternRule {
  pattern: RegExp;
  category: Exclude<BlockCategory, 'custom'>;
  label: string;
}

/**
 * Built-in high-confidence Ad Network domains (O(1) hostname suffix lookup).
 */
const AD_DOMAINS: readonly string[] = [
  'doubleclick.net',
  'googlesyndication.com',
  'googleadservices.com',
  'adservice.google.com',
  'pagead2.googlesyndication.com',
  'tpc.googlesyndication.com',
  'adnxs.com',
  'criteo.com',
  'criteo.net',
  'taboola.com',
  'outbrain.com',
  'pubmatic.com',
  'rubiconproject.com',
  'openx.net',
  'casalemedia.com',
  'amazon-adsystem.com',
  'adsrvr.org',
  'adform.net',
  'moatads.com',
  'serving-sys.com',
  'mediavine.com',
  'adthrive.com',
  'revcontent.com',
  'mgid.com',
  'propellerads.com',
  'popads.net',
  'popcash.net',
  'exoclick.com',
  'adsterra.com',
  'bidswitch.net',
  'indexww.com',
  'yieldmo.com',
  'sharethrough.com',
  '33across.com',
  'smartadserver.com',
  'flashtalking.com',
  'zedo.com',
  'advertising.com',
  'ads.yahoo.com',
  'ads.twitter.com',
  'ads-twitter.com',
  'ads.linkedin.com',
  'ads.tiktok.com',
  'ads.pinterest.com',
  'ads.reddit.com',
  'carbonads.net',
  'buysellads.com',
  'lijit.com',
  'triplelift.com',
  'gumgum.com',
  'teads.tv',
  'spotxchange.com',
  'springserve.com',
  'sovrn.com',
  'adroll.com',
  'media.net',
  'adcolony.com',
  'applovin.com',
  'unityads.unity3d.com',
  'vungle.com',
  'inmobi.com',
  'mopub.com',
  'chartboost.com',
  'admob.com',
  'doubleverify.com',
  'iasds01.com',
  'adsafeprotected.com',
  '2mdn.net',
  'adtech.de',
  'adtechus.com',
  'undertone.com',
  'sonobi.com',
  'kargo.com',
  'connatix.com',
  'nativo.com',
  'zemanta.com',
  'dianomi.com',
  'contextual.media.net',
];

/**
 * Built-in high-confidence Tracker, Telemetry & Analytics domains.
 */
const TRACKER_DOMAINS: readonly string[] = [
  'google-analytics.com',
  'googletagmanager.com',
  'googletagservices.com',
  'analytics.google.com',
  'stats.g.doubleclick.net',
  'connect.facebook.net',
  'pixel.facebook.com',
  'analytics.tiktok.com',
  'bat.bing.com',
  'clarity.ms',
  'hotjar.com',
  'hotjar.io',
  'fullstory.com',
  'mouseflow.com',
  'luckyorange.com',
  'crazyegg.com',
  'mixpanel.com',
  'segment.io',
  'api.segment.io',
  'cdn.segment.com',
  'amplitude.com',
  'heapanalytics.com',
  'hs-analytics.net',
  'hs-scripts.com',
  'hs-banner.com',
  'hsadspixel.net',
  'marketo.net',
  'mktoresp.com',
  'pardot.com',
  'scorecardresearch.com',
  'quantserve.com',
  'nr-data.net',
  'js-agent.newrelic.com',
  'browser-intake-datadoghq.com',
  'omtrdc.net',
  'demdex.net',
  'everesttech.net',
  'krxd.net',
  'bluekai.com',
  'rlcdn.com',
  'tapad.com',
  'branch.io',
  'appsflyer.com',
  'adjust.com',
  'kochava.com',
  'chartbeat.com',
  'chartbeat.net',
  'parsely.com',
  'cdn.optimizely.com',
  'logx.optimizely.com',
  'dev.visualwebsiteoptimizer.com',
  'kissmetrics.com',
  'matomo.cloud',
  'piwik.pro',
  'cdn.rudderlabs.com',
  'logrocket.io',
  'cdn.logrocket.io',
  'smartlook.com',
  'inspectlet.com',
  'mc.yandex.ru',
  'px.ads.linkedin.com',
  'snap.licdn.com',
  'sc-static.net',
  'tr.snapchat.com',
  'ct.pinterest.com',
  'analytics.twitter.com',
  'static.ads-twitter.com',
  'events.reddit.com',
  'alb.reddit.com',
  'pixel.wp.com',
  'stats.wp.com',
  'sb.scorecardresearch.com',
  'pixel.quantserve.com',
  'dpm.demdex.net',
  'cm.g.doubleclick.net',
  'tags.tiqcdn.com',
  'nexus.ensighten.com',
  'cdn.mxpnl.com',
  'api.mixpanel.com',
  'api2.amplitude.com',
  'trc.taboola.com',
  'collector.github.com',
  'telemetry.mozilla.org',
];

/**
 * Built-in Cryptominer & Mining Pool domains.
 */
const CRYPTOMINER_DOMAINS: readonly string[] = [
  'coinhive.com',
  'coin-hive.com',
  'authedmine.com',
  'cryptoloot.pro',
  'crypto-loot.com',
  'minero.cc',
  'webminepool.com',
  'webmine.cz',
  'ppoi.org',
  'jsecoin.com',
  'load.jsecoin.com',
  'monerominer.rocks',
  '2giga.link',
  'cnhv.co',
  'miner.pr0gramm.com',
  'coinimp.com',
  'hostingcloud.racing',
  'webminerpool.com',
  'papoto.com',
  'deepminer.net',
  'ad-miner.com',
  'coinerra.com',
  'coinnebula.com',
  'minemytraffic.com',
  'crypto-webminer.com',
  'browsermine.com',
  'webassembly.stream',
  'kisshentai.net',
  'afminer.com',
  'minr.pw',
  'statdynamic.com',
  'xmrig.com',
  'supportxmr.com',
  'minexmr.com',
  'nanopool.org',
];

/**
 * Built-in Malware, Malvertising & Phishing domains (plus test domains).
 */
const MALWARE_DOMAINS: readonly string[] = [
  'malware-test.aether.invalid',
  'phishing-test.aether.invalid',
  'eicar-test.aether.invalid',
  'coinhive-proxy.org',
  'cryptojacking.org',
  'malvertising.net',
  'driveby-exploit.invalid',
  'clickfraud.io',
  'adware-cdn.invalid',
  'trojan-dropper.invalid',
  'fake-update-browser.invalid',
  'techsupport-scam.invalid',
  'credential-harvest.invalid',
];

/**
 * Lightweight compiled URL path / query pattern rules.
 */
const URL_PATTERN_RULES: readonly UrlPatternRule[] = [
  // Cryptominers
  { pattern: /\/(coinhive|authedmine|cryptonight|minero|deepminer|coinimp)(\.min)?\.(js|wasm)/i, category: 'cryptominer', label: 'pattern:cryptominer-script' },
  { pattern: /\/webminer(\.min)?\.(js|wasm)/i, category: 'cryptominer', label: 'pattern:webminer' },
  { pattern: /stratum\+tcp:\/\//i, category: 'cryptominer', label: 'pattern:stratum-pool' },

  // Trackers & Telemetry
  { pattern: /\/(fbevents|gtm|gtag|ga|analytics|pixel|beacon|telemetry)(\.min)?\.js(\?|$)/i, category: 'tracker', label: 'pattern:tracker-script' },
  { pattern: /\/g\/collect\?v=2/i, category: 'tracker', label: 'pattern:ga4-collect' },
  { pattern: /\/collect\?v=1&/i, category: 'tracker', label: 'pattern:ga-collect' },
  { pattern: /\/tr\/\?id=\d+&ev=/i, category: 'tracker', label: 'pattern:fb-pixel' },
  { pattern: /\/(pagead|ptracking|adview|adclick|adserver)\//i, category: 'ad', label: 'pattern:ad-endpoint' },
  { pattern: /[?&](ad_type|ad_slot|ad_client|ad_channel)=/i, category: 'ad', label: 'pattern:ad-query' },
  { pattern: /\/(ads|adverts|banners|popunder|prebid)(\.min)?\.js(\?|$)/i, category: 'ad', label: 'pattern:ad-script' },

  // Malware / suspicious payloads
  { pattern: /\/(eicar\.com|eicar_com\.zip)$/i, category: 'malware', label: 'pattern:eicar-test' },
];

/**
 * Tracking query parameters stripped from navigation URLs when enabled.
 */
const TRACKING_QUERY_PARAMS = new Set<string>([
  'utm_source',
  'utm_medium',
  'utm_campaign',
  'utm_term',
  'utm_content',
  'utm_id',
  'utm_cid',
  'utm_reader',
  'utm_name',
  'utm_pubreferrer',
  'utm_swu',
  'fbclid',
  'gclid',
  'dclid',
  'gbraid',
  'wbraid',
  'msclkid',
  'mc_eid',
  'mc_cid',
  'yclid',
  'igshid',
  '_hsenc',
  '_hsmi',
  'mkt_tok',
  'oly_enc_id',
  'oly_anon_id',
  'vero_id',
  'twclid',
  'ttclid',
  'li_fat_id',
  'scid',
  's_cid',
  'ref_src',
  'ref_url',
  'spm',
  'wickedid',
  'rb_clickid',
]);

/**
 * Average bytes & CPU time saved estimates per blocked resource category/type.
 */
const BYTES_SAVED_BY_CATEGORY: Record<BlockCategory, number> = {
  ad: 85_000,
  tracker: 22_000,
  cryptominer: 240_000,
  malware: 60_000,
  custom: 40_000,
};

const TIME_SAVED_MS_BY_CATEGORY: Record<BlockCategory, number> = {
  ad: 45,
  tracker: 18,
  cryptominer: 350,
  malware: 30,
  custom: 25,
};

export function normalizeHostname(input: string): string {
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return '';
  try {
    const parsed = trimmed.includes('://') ? new URL(trimmed) : new URL(`https://${trimmed}`);
    return parsed.hostname.replace(/\.$/, '').toLowerCase();
  } catch {
    return trimmed.replace(/^https?:\/\//, '').split(/[/?#:]/)[0]?.replace(/\.$/, '').toLowerCase() ?? '';
  }
}

export class AdBlockEngine {
  private config: ShieldConfig;
  private readonly adDomains = new Set<string>(AD_DOMAINS);
  private readonly trackerDomains = new Set<string>(TRACKER_DOMAINS);
  private readonly cryptominerDomains = new Set<string>(CRYPTOMINER_DOMAINS);
  private readonly malwareDomains = new Set<string>(MALWARE_DOMAINS);

  private customWhitelistSet = new Set<string>();
  private customBlockDomains = new Set<string>();
  private customBlockSubstrings: string[] = [];

  private stats: ShieldStats = {
    totalBlocked: 0,
    adBlockCount: 0,
    trackerBlockCount: 0,
    cryptominerBlockCount: 0,
    malwareBlockCount: 0,
    httpsUpgrades: 0,
    trackingParamsStripped: 0,
    estimatedBytesSaved: 0,
    estimatedTimeSavedMs: 0,
    perTabBlocked: {},
  };

  private readonly perOriginBlocked = new Map<string, number>();

  constructor(initialConfig?: Partial<ShieldConfig>) {
    this.config = {
      ...DEFAULT_SHIELD_CONFIG,
      ...initialConfig,
      customWhitelist: [...(initialConfig?.customWhitelist ?? DEFAULT_SHIELD_CONFIG.customWhitelist)],
      customBlocklist: [...(initialConfig?.customBlocklist ?? DEFAULT_SHIELD_CONFIG.customBlocklist)],
    };
    this.rebuildCustomSets();
  }

  public getConfig(): ShieldConfig {
    return {
      ...this.config,
      customWhitelist: [...this.config.customWhitelist],
      customBlocklist: [...this.config.customBlocklist],
    };
  }

  public updateConfig(partial: Partial<ShieldConfig>): ShieldConfig {
    this.config = {
      ...this.config,
      ...partial,
      customWhitelist: partial.customWhitelist
        ? Array.from(new Set(partial.customWhitelist.map(normalizeHostname).filter(Boolean)))
        : this.config.customWhitelist,
      customBlocklist: partial.customBlocklist
        ? Array.from(new Set(partial.customBlocklist.map((r) => r.trim().toLowerCase()).filter(Boolean)))
        : this.config.customBlocklist,
    };
    this.rebuildCustomSets();
    return this.getConfig();
  }

  public toggleSiteWhitelist(originOrHost: string): boolean {
    const host = normalizeHostname(originOrHost);
    if (!host) return false;

    const exists = this.customWhitelistSet.has(host);
    if (exists) {
      this.customWhitelistSet.delete(host);
      this.config.customWhitelist = this.config.customWhitelist.filter((h) => h !== host);
      return false;
    }

    this.customWhitelistSet.add(host);
    this.config.customWhitelist = [...this.config.customWhitelist, host];
    return true;
  }

  public isOriginWhitelisted(originOrHost?: string): boolean {
    if (!originOrHost) return false;
    const host = normalizeHostname(originOrHost);
    if (!host) return false;
    return this.matchesDomainSet(host, this.customWhitelistSet) !== null;
  }

  /**
   * High-speed request evaluation (< 0.5 ms P99).
   * Checks domain suffix hash sets first, then lightweight compiled URL regexes.
   */
  public shouldBlock(
    url: string,
    resourceType = 'other',
    pageOrigin?: string,
  ): BlockDecision {
    if (!this.config.enabled) {
      return { blocked: false };
    }

    if (!url || (!url.startsWith('http://') && !url.startsWith('https://') && !url.startsWith('ws://') && !url.startsWith('wss://'))) {
      return { blocked: false };
    }

    // Never block if the page origin is explicitly whitelisted
    if (pageOrigin && this.isOriginWhitelisted(pageOrigin)) {
      return { blocked: false };
    }

    let parsed: URL;
    try {
      parsed = new URL(url);
    } catch {
      return { blocked: false };
    }

    const hostname = parsed.hostname.replace(/\.$/, '').toLowerCase();
    if (!hostname || hostname === 'localhost' || hostname === '127.0.0.1' || hostname === '[::1]') {
      return { blocked: false };
    }

    // Allow if the request hostname itself is whitelisted
    if (this.matchesDomainSet(hostname, this.customWhitelistSet)) {
      return { blocked: false };
    }

    // 1. Custom user blocklist (domains & substrings)
    const customDomainMatch = this.matchesDomainSet(hostname, this.customBlockDomains);
    if (customDomainMatch) {
      return { blocked: true, category: 'custom', rule: `custom-domain:${customDomainMatch}` };
    }
    const lowerUrl = url.toLowerCase();
    for (const substr of this.customBlockSubstrings) {
      if (lowerUrl.includes(substr)) {
        return { blocked: true, category: 'custom', rule: `custom-rule:${substr}` };
      }
    }

    // 2. Malware (always checked even on mainFrame!)
    if (this.config.blockMalware) {
      const malwareMatch = this.matchesDomainSet(hostname, this.malwareDomains);
      if (malwareMatch) {
        return { blocked: true, category: 'malware', rule: `domain:${malwareMatch}` };
      }
    }

    // 3. Cryptominers (checked on all resource types)
    if (this.config.blockCryptominers) {
      const minerMatch = this.matchesDomainSet(hostname, this.cryptominerDomains);
      if (minerMatch) {
        return { blocked: true, category: 'cryptominer', rule: `domain:${minerMatch}` };
      }
    }

    // Avoid blocking top-level mainFrame navigations for normal ad/tracker domains
    // unless explicitly requested (prevents breaking intentional visits to analytics.google.com etc.)
    const isMainFrame = resourceType === 'mainFrame';

    // 4. Ads
    if (this.config.blockAds && !isMainFrame) {
      const adMatch = this.matchesDomainSet(hostname, this.adDomains);
      if (adMatch) {
        return { blocked: true, category: 'ad', rule: `domain:${adMatch}` };
      }
    }

    // 5. Trackers
    if (this.config.blockTrackers && !isMainFrame) {
      const trackerMatch = this.matchesDomainSet(hostname, this.trackerDomains);
      if (trackerMatch) {
        return { blocked: true, category: 'tracker', rule: `domain:${trackerMatch}` };
      }
    }

    // 6. Compiled URL path/query patterns
    const pathAndQuery = `${parsed.pathname}${parsed.search}`;
    for (const rule of URL_PATTERN_RULES) {
      if (rule.category === 'malware' && !this.config.blockMalware) continue;
      if (rule.category === 'cryptominer' && !this.config.blockCryptominers) continue;
      if (rule.category === 'ad' && (!this.config.blockAds || isMainFrame)) continue;
      if (rule.category === 'tracker' && (!this.config.blockTrackers || isMainFrame)) continue;

      if (rule.pattern.test(pathAndQuery) || rule.pattern.test(url)) {
        return { blocked: true, category: rule.category, rule: rule.label };
      }
    }

    return { blocked: false };
  }

  /**
   * Record a blocked request for global, per-tab, and per-origin telemetry.
   */
  public recordBlocked(category: BlockCategory, tabId?: string, pageOrigin?: string): void {
    this.stats.totalBlocked += 1;
    switch (category) {
      case 'ad':
        this.stats.adBlockCount += 1;
        break;
      case 'tracker':
        this.stats.trackerBlockCount += 1;
        break;
      case 'cryptominer':
        this.stats.cryptominerBlockCount += 1;
        break;
      case 'malware':
        this.stats.malwareBlockCount += 1;
        break;
      case 'custom':
        this.stats.adBlockCount += 1;
        break;
    }

    this.stats.estimatedBytesSaved += BYTES_SAVED_BY_CATEGORY[category];
    this.stats.estimatedTimeSavedMs += TIME_SAVED_MS_BY_CATEGORY[category];

    if (tabId) {
      this.stats.perTabBlocked[tabId] = (this.stats.perTabBlocked[tabId] ?? 0) + 1;
    }

    if (pageOrigin) {
      const normalized = normalizeHostname(pageOrigin);
      if (normalized) {
        this.perOriginBlocked.set(normalized, (this.perOriginBlocked.get(normalized) ?? 0) + 1);
      }
    }
  }

  public recordHttpsUpgrade(): void {
    this.stats.httpsUpgrades += 1;
  }

  /**
   * Strips known tracking query parameters from a URL.
   * Returns `{ url, strippedCount }`.
   */
  public stripTrackingParameters(rawUrl: string): { url: string; strippedCount: number } {
    if (!this.config.enabled || !this.config.stripTrackingParams) {
      return { url: rawUrl, strippedCount: 0 };
    }
    if (!rawUrl.includes('?')) {
      return { url: rawUrl, strippedCount: 0 };
    }

    try {
      const parsed = new URL(rawUrl);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        return { url: rawUrl, strippedCount: 0 };
      }

      const keysToDelete: string[] = [];
      for (const key of parsed.searchParams.keys()) {
        const lower = key.toLowerCase();
        if (TRACKING_QUERY_PARAMS.has(lower) || lower.startsWith('utm_')) {
          keysToDelete.push(key);
        }
      }

      if (keysToDelete.length === 0) {
        return { url: rawUrl, strippedCount: 0 };
      }

      for (const key of keysToDelete) {
        parsed.searchParams.delete(key);
      }

      this.stats.trackingParamsStripped += keysToDelete.length;
      return { url: parsed.toString(), strippedCount: keysToDelete.length };
    } catch {
      return { url: rawUrl, strippedCount: 0 };
    }
  }

  public getStats(): ShieldStats {
    return {
      ...this.stats,
      perTabBlocked: { ...this.stats.perTabBlocked },
    };
  }

  public getTabBlockedCount(tabId: string): number {
    return this.stats.perTabBlocked[tabId] ?? 0;
  }

  public getOriginBlockedCount(originOrHost: string): number {
    const host = normalizeHostname(originOrHost);
    return host ? (this.perOriginBlocked.get(host) ?? 0) : 0;
  }

  public resetTabStats(tabId: string): void {
    delete this.stats.perTabBlocked[tabId];
  }

  public resetStats(): void {
    this.stats = {
      totalBlocked: 0,
      adBlockCount: 0,
      trackerBlockCount: 0,
      cryptominerBlockCount: 0,
      malwareBlockCount: 0,
      httpsUpgrades: 0,
      trackingParamsStripped: 0,
      estimatedBytesSaved: 0,
      estimatedTimeSavedMs: 0,
      perTabBlocked: {},
    };
    this.perOriginBlocked.clear();
  }

  /**
   * O(k) hostname suffix matching where k is the number of DNS labels (typically 2-5).
   */
  private matchesDomainSet(hostname: string, domainSet: Set<string>): string | null {
    if (domainSet.size === 0) return null;
    if (domainSet.has(hostname)) return hostname;

    let dotIndex = hostname.indexOf('.');
    while (dotIndex !== -1) {
      const suffix = hostname.slice(dotIndex + 1);
      if (domainSet.has(suffix)) {
        return suffix;
      }
      dotIndex = hostname.indexOf('.', dotIndex + 1);
    }

    return null;
  }

  private rebuildCustomSets(): void {
    this.customWhitelistSet = new Set(
      this.config.customWhitelist.map(normalizeHostname).filter(Boolean),
    );
    this.customBlockDomains = new Set();
    this.customBlockSubstrings = [];

    for (const rawRule of this.config.customBlocklist) {
      const rule = rawRule.trim().toLowerCase();
      if (!rule) continue;
      // Domain rule (e.g. "||example.com^" or "ads.example.com")
      const stripped = rule.replace(/^\|\|/, '').replace(/\^$/, '');
      if (/^[a-z0-9.-]+\.[a-z]{2,}$/.test(stripped) && !stripped.includes('/')) {
        this.customBlockDomains.add(stripped);
      } else {
        this.customBlockSubstrings.push(rule);
      }
    }
  }
}
