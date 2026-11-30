import { describe, it, expect, beforeEach } from 'vitest';
import { AdBlockEngine, normalizeHostname } from '../src/main/security/adblock-engine';

describe('AdBlockEngine', () => {
  let engine: AdBlockEngine;

  beforeEach(() => {
    engine = new AdBlockEngine();
  });

  describe('normalizeHostname', () => {
    it('normalizes URLs, trailing dots, mixed case, and bare hostnames', () => {
      expect(normalizeHostname('https://Sub.Example.COM./path?a=1')).toBe('sub.example.com');
      expect(normalizeHostname('  GOOGLE.COM  ')).toBe('google.com');
      expect(normalizeHostname('')).toBe('');
    });
  });

  describe('built-in category blocking', () => {
    it('blocks ad domains and subdomains on subresources', () => {
      const exact = engine.shouldBlock('https://doubleclick.net/ads.js', 'script', 'https://news.example.com');
      expect(exact.blocked).toBe(true);
      expect(exact.category).toBe('ad');

      const sub = engine.shouldBlock('https://ad.doubleclick.net/banner.png', 'image', 'https://news.example.com');
      expect(sub.blocked).toBe(true);
      expect(sub.category).toBe('ad');

      const pubmatic = engine.shouldBlock('https://ads.pubmatic.com/bid', 'xhr', 'https://example.org');
      expect(pubmatic.blocked).toBe(true);
      expect(pubmatic.category).toBe('ad');
    });

    it('blocks tracker domains and analytics URL patterns', () => {
      const ga = engine.shouldBlock('https://www.google-analytics.com/analytics.js', 'script', 'https://example.com');
      expect(ga.blocked).toBe(true);
      expect(ga.category).toBe('tracker');

      const fbPixel = engine.shouldBlock('https://connect.facebook.net/en_US/fbevents.js', 'script', 'https://shop.example.com');
      expect(fbPixel.blocked).toBe(true);
      expect(fbPixel.category).toBe('tracker');

      const ga4Pattern = engine.shouldBlock('https://firstparty.example.com/g/collect?v=2&tid=G-123', 'xhr', 'https://example.com');
      expect(ga4Pattern.blocked).toBe(true);
      expect(ga4Pattern.category).toBe('tracker');
    });

    it('blocks cryptominer domains and script patterns even on mainFrame', () => {
      const coinhive = engine.shouldBlock('https://coinhive.com/lib/coinhive.min.js', 'script');
      expect(coinhive.blocked).toBe(true);
      expect(coinhive.category).toBe('cryptominer');

      const mainFrameMiner = engine.shouldBlock('https://authedmine.com/mine', 'mainFrame');
      expect(mainFrameMiner.blocked).toBe(true);
      expect(mainFrameMiner.category).toBe('cryptominer');

      const wasmMiner = engine.shouldBlock('https://cdn.example.com/assets/cryptonight.min.wasm', 'other');
      expect(wasmMiner.blocked).toBe(true);
      expect(wasmMiner.category).toBe('cryptominer');
    });

    it('blocks malware domains and eicar test payloads even on mainFrame', () => {
      const malware = engine.shouldBlock('https://malware-test.aether.invalid/payload', 'mainFrame');
      expect(malware.blocked).toBe(true);
      expect(malware.category).toBe('malware');

      const eicar = engine.shouldBlock('https://files.example.org/downloads/eicar.com', 'mainFrame');
      expect(eicar.blocked).toBe(true);
      expect(eicar.category).toBe('malware');
    });

    it('allows legitimate websites and localhost traffic', () => {
      expect(engine.shouldBlock('https://github.com/electron/electron', 'mainFrame').blocked).toBe(false);
      expect(engine.shouldBlock('https://developer.mozilla.org/en-US/docs/Web', 'script').blocked).toBe(false);
      expect(engine.shouldBlock('http://localhost:3000/ads.js', 'script').blocked).toBe(false);
      expect(engine.shouldBlock('http://127.0.0.1:8080/analytics.js', 'script').blocked).toBe(false);
      expect(engine.shouldBlock('aether://newtab', 'mainFrame').blocked).toBe(false);
    });

    it('does not block mainFrame visits to ad/tracker domains unintentionally', () => {
      expect(engine.shouldBlock('https://analytics.google.com/analytics/web/', 'mainFrame').blocked).toBe(false);
    });

    it('respects individual category toggles and global shield switch', () => {
      engine.updateConfig({ blockAds: false });
      expect(engine.shouldBlock('https://doubleclick.net/banner.js', 'script').blocked).toBe(false);
      expect(engine.shouldBlock('https://google-analytics.com/ga.js', 'script').blocked).toBe(true);

      engine.updateConfig({ enabled: false });
      expect(engine.shouldBlock('https://malware-test.aether.invalid/', 'mainFrame').blocked).toBe(false);
    });
  });

  describe('custom rules and per-origin whitelist', () => {
    it('supports custom domain rules (including ABP syntax) and substring rules', () => {
      engine.updateConfig({
        customBlocklist: ['||annoying-widget.example^', 'bad-sponsor.org', '/sponsor-popup/'],
      });

      const abpMatch = engine.shouldBlock('https://cdn.annoying-widget.example/v1.js', 'script');
      expect(abpMatch.blocked).toBe(true);
      expect(abpMatch.category).toBe('custom');

      const domainMatch = engine.shouldBlock('https://bad-sponsor.org/banner.png', 'image');
      expect(domainMatch.blocked).toBe(true);
      expect(domainMatch.category).toBe('custom');

      const substrMatch = engine.shouldBlock('https://example.com/assets/sponsor-popup/init.js', 'script');
      expect(substrMatch.blocked).toBe(true);
      expect(substrMatch.category).toBe('custom');
    });

    it('supports toggling per-origin whitelist to bypass blocking on trusted sites', () => {
      const origin = 'https://trusted-news.example';
      expect(engine.isOriginWhitelisted(origin)).toBe(false);
      expect(engine.shouldBlock('https://doubleclick.net/ad.js', 'script', origin).blocked).toBe(true);

      const added = engine.toggleSiteWhitelist(origin);
      expect(added).toBe(true);
      expect(engine.isOriginWhitelisted(origin)).toBe(true);
      expect(engine.shouldBlock('https://doubleclick.net/ad.js', 'script', origin).blocked).toBe(false);

      const removed = engine.toggleSiteWhitelist(origin);
      expect(removed).toBe(false);
      expect(engine.isOriginWhitelisted(origin)).toBe(false);
      expect(engine.shouldBlock('https://doubleclick.net/ad.js', 'script', origin).blocked).toBe(true);
    });
  });

  describe('tracking parameter stripping', () => {
    it('strips utm_*, fbclid, gclid, and preserves functional query params', () => {
      const dirty =
        'https://example.com/article?id=42&utm_source=twitter&utm_medium=social&utm_campaign=launch&fbclid=IwAR123&gclid=Cj0KCQ&lang=en#comments';
      const result = engine.stripTrackingParameters(dirty);

      expect(result.strippedCount).toBe(5);
      expect(result.url).toBe('https://example.com/article?id=42&lang=en#comments');
      expect(engine.getStats().trackingParamsStripped).toBe(5);
    });

    it('returns original URL untouched when no tracking params exist or stripping is disabled', () => {
      const clean = 'https://example.com/search?q=aether&page=2';
      expect(engine.stripTrackingParameters(clean)).toEqual({ url: clean, strippedCount: 0 });

      engine.updateConfig({ stripTrackingParams: false });
      const dirty = 'https://example.com/?utm_source=test&fbclid=abc';
      expect(engine.stripTrackingParameters(dirty)).toEqual({ url: dirty, strippedCount: 0 });
    });
  });

  describe('telemetry stats', () => {
    it('tracks global, per-tab, per-origin, and savings counters accurately', () => {
      engine.recordBlocked('ad', 'tab-1', 'https://news.example.com');
      engine.recordBlocked('tracker', 'tab-1', 'https://news.example.com');
      engine.recordBlocked('cryptominer', 'tab-2', 'https://sketchy.example.net');
      engine.recordBlocked('malware', 'tab-2', 'https://sketchy.example.net');
      engine.recordHttpsUpgrade();

      const stats = engine.getStats();
      expect(stats.totalBlocked).toBe(4);
      expect(stats.adBlockCount).toBe(1);
      expect(stats.trackerBlockCount).toBe(1);
      expect(stats.cryptominerBlockCount).toBe(1);
      expect(stats.malwareBlockCount).toBe(1);
      expect(stats.httpsUpgrades).toBe(1);
      expect(stats.estimatedBytesSaved).toBeGreaterThan(0);
      expect(stats.estimatedTimeSavedMs).toBeGreaterThan(0);

      expect(engine.getTabBlockedCount('tab-1')).toBe(2);
      expect(engine.getTabBlockedCount('tab-2')).toBe(2);
      expect(engine.getOriginBlockedCount('https://news.example.com')).toBe(2);

      engine.resetTabStats('tab-1');
      expect(engine.getTabBlockedCount('tab-1')).toBe(0);

      engine.resetStats();
      expect(engine.getStats().totalBlocked).toBe(0);
    });
  });

  describe('performance benchmark', () => {
    it('evaluates 10,000 URLs in under 100ms', () => {
      const sampleUrls = [
        'https://github.com/electron/electron/issues/12345',
        'https://ad.doubleclick.net/ddm/ad/N1234.5678/B91011',
        'https://www.google-analytics.com/g/collect?v=2&tid=G-XYZ',
        'https://cdn.jsdelivr.net/npm/react@19/index.js',
        'https://coinhive.com/lib/coinhive.min.js',
        'https://en.wikipedia.org/wiki/Web_browser',
        'https://connect.facebook.net/en_US/fbevents.js',
        'https://news.ycombinator.com/item?id=99999',
        'https://malware-test.aether.invalid/bin',
        'https://developer.mozilla.org/en-US/docs/Web/API',
      ];

      // Warm up JIT
      for (let i = 0; i < 500; i++) {
        engine.shouldBlock(sampleUrls[i % sampleUrls.length], 'script', 'https://example.com');
      }

      const start = performance.now();
      let blockedCount = 0;
      for (let i = 0; i < 10_000; i++) {
        if (engine.shouldBlock(sampleUrls[i % sampleUrls.length], 'script', 'https://example.com').blocked) {
          blockedCount++;
        }
      }
      const elapsedMs = performance.now() - start;

      expect(blockedCount).toBe(5_000);
      expect(elapsedMs).toBeLessThan(100);
    });
  });
});
