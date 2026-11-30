import * as fs from 'node:fs/promises';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { AdBlockEngine } from '../src/main/security/adblock-engine';
import { PrivacyShield } from '../src/main/security/privacy-shield';
import { SiteSecurityInspector, computeSecurityGrade } from '../src/main/security/site-security';

describe('SiteSecurityInspector & computeSecurityGrade', () => {
  let tempDir: string;
  let adBlock: AdBlockEngine;
  let privacyShield: PrivacyShield;
  let inspector: SiteSecurityInspector;

  beforeEach(async () => {
    tempDir = await fs.mkdtemp(path.join(os.tmpdir(), 'aether-site-sec-'));
    adBlock = new AdBlockEngine();
    privacyShield = new PrivacyShield(adBlock, tempDir);
    inspector = new SiteSecurityInspector(adBlock, privacyShield);
  });

  afterEach(async () => {
    await fs.rm(tempDir, { recursive: true, force: true });
  });

  it('grades internal aether:// pages as A+ (100)', () => {
    const info = inspector.getSiteSecurityInfo('aether://newtab', 'tab-internal');
    expect(info.state).toBe('internal');
    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('A+');
    expect(report.score).toBe(100);
  });

  it('grades localhost / loopback origins as local (A, 92)', () => {
    const info = inspector.getSiteSecurityInfo('http://localhost:5173/app', 'tab-local');
    expect(info.state).toBe('local');
    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('A');
    expect(report.score).toBe(92);
  });

  it('grades clean HTTPS sites as secure (A+, 100) and includes blocked counts', () => {
    adBlock.recordBlocked('ad', 'tab-https', 'https://example.com');
    adBlock.recordBlocked('tracker', 'tab-https', 'https://example.com');

    const info = inspector.getSiteSecurityInfo('https://example.com/docs', 'tab-https');
    expect(info.state).toBe('secure');
    expect(info.isHttps).toBe(true);
    expect(info.blockedOnPage).toBe(2);
    expect(info.certificate?.subjectName).toBe('example.com');

    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('A+');
    expect(report.score).toBe(100);
    expect(report.reasons.some((r) => r.includes('Blocked 2'))).toBe(true);
  });

  it('downgrades unencrypted HTTP sites to D (score 40)', () => {
    const info = inspector.getSiteSecurityInfo('http://insecure.example.com/', 'tab-http');
    expect(info.state).toBe('insecure');
    expect(info.isHttps).toBe(false);

    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('D');
    expect(report.score).toBe(40);
  });

  it('downgrades HTTPS sites with mixed content to warning state (F/C/D penalty)', () => {
    inspector.recordMixedContent('tab-mixed');
    const info = inspector.getSiteSecurityInfo('https://mixed.example.com/', 'tab-mixed');
    expect(info.state).toBe('warning');
    expect(info.mixedContent).toBe(true);

    // warning (-45) + mixedContent (-25) = 30 -> F
    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('F');
    expect(report.score).toBe(30);
    expect(report.reasons.some((r) => /mixed/i.test(r))).toBe(true);
  });

  it('downgrades certificate errors to F and denies untrusted certificates in attachToWebContents', () => {
    const listeners = new Map<string, (...args: unknown[]) => void>();
    const fakeWebContents = {
      on: (event: string, cb: (...args: unknown[]) => void) => {
        listeners.set(event, cb);
      },
    } as unknown as Electron.WebContents;

    inspector.attachToWebContents(fakeWebContents, 'tab-cert');

    let prevented = false;
    let allowed: boolean | null = null;
    const certHandler = listeners.get('certificate-error');
    expect(certHandler).toBeDefined();

    certHandler!(
      { preventDefault: () => { prevented = true; } },
      'https://badssl.example.com',
      'ERR_CERT_AUTHORITY_INVALID',
      {
        subjectName: 'badssl.example.com',
        issuerName: 'Untrusted Self-Signed',
        validStart: 1000,
        validExpiry: 2000,
        fingerprint: 'sha256/DEADBEEF',
      },
      (allow: boolean) => { allowed = allow; },
    );

    expect(prevented).toBe(true);
    expect(allowed).toBe(false);

    const info = inspector.getSiteSecurityInfo('https://badssl.example.com', 'tab-cert');
    expect(info.state).toBe('warning');
    expect(info.certificate?.issuerName).toBe('Untrusted Self-Signed');

    // warning (-45) -> score 55 -> grade C; if also whitelisted (-10) -> 45 -> D
    const report = computeSecurityGrade(info);
    expect(report.grade).toBe('C');
    expect(report.score).toBe(55);

    // HTTP + warning -> F (0)
    const httpWarningReport = computeSecurityGrade({ ...info, isHttps: false });
    expect(httpWarningReport.grade).toBe('F');
    expect(httpWarningReport.score).toBe(0);
  });

  it('penalizes whitelisted sites and granted sensitive permissions', () => {
    adBlock.toggleSiteWhitelist('https://camera-app.example.com');
    privacyShield.setPermission('https://camera-app.example.com', 'camera', 'allow');
    privacyShield.setPermission('https://camera-app.example.com', 'microphone', 'allow');

    const info = inspector.getSiteSecurityInfo('https://camera-app.example.com', 'tab-perms');
    expect(info.isWhitelisted).toBe(true);
    expect(info.permissions).toHaveLength(2);

    // 100 - 10 (whitelisted) - 6 (2 sensitive perms * 3) = 84 -> B
    const report = computeSecurityGrade(info);
    expect(report.score).toBe(84);
    expect(report.grade).toBe('B');
  });
});
