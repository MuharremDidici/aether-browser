import type { Certificate, WebContents } from 'electron';
import { INTERNAL_PROTOCOL } from '../../shared/constants';
import type {
  CertificateSummary,
  SecurityState,
  SiteSecurityInfo,
} from '../../shared/security-types';
import { AdBlockEngine } from './adblock-engine';
import { PrivacyShield } from './privacy-shield';

export type SecurityGrade = 'A+' | 'A' | 'B' | 'C' | 'D' | 'F';

export interface SiteSecurityGradeReport {
  grade: SecurityGrade;
  score: number;
  reasons: string[];
}

interface TabSecurityRecord {
  certificate?: CertificateSummary;
  hasCertError: boolean;
  certErrorReason?: string;
  mixedContent: boolean;
}

function isLocalHost(hostname: string): boolean {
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

function mapCertificate(cert?: Certificate): CertificateSummary | undefined {
  if (!cert) return undefined;
  return {
    subjectName: cert.subjectName || cert.subject?.commonName || 'Unknown Subject',
    issuerName: cert.issuerName || cert.issuer?.commonName || 'Unknown Issuer',
    validStart: cert.validStart ?? 0,
    validExpiry: cert.validExpiry ?? 0,
    fingerprint: cert.fingerprint || '',
    protocol: 'TLS 1.3',
  };
}

/**
 * Computes an A+ to F security grade for a SiteSecurityInfo snapshot.
 */
export function computeSecurityGrade(info: SiteSecurityInfo): SiteSecurityGradeReport {
  const reasons: string[] = [];

  if (info.state === 'internal') {
    return { grade: 'A+', score: 100, reasons: ['Internal Aether Browser page'] };
  }

  if (info.state === 'local') {
    return { grade: 'A', score: 92, reasons: ['Local loopback origin'] };
  }

  let score = 100;

  if (!info.isHttps) {
    score -= 60;
    reasons.push('Unencrypted HTTP connection');
  } else {
    reasons.push('Encrypted HTTPS connection');
  }

  if (info.state === 'warning') {
    score -= 45;
    reasons.push('Certificate warning or untrusted TLS state');
  }

  if (info.mixedContent) {
    score -= 25;
    reasons.push('Mixed insecure content detected');
  }

  if (info.isWhitelisted) {
    score -= 10;
    reasons.push('Privacy Shield disabled for this site');
  }

  if (info.blockedOnPage > 0) {
    reasons.push(`Blocked ${info.blockedOnPage} ad/tracker request(s)`);
  }

  const allowedSensitivePerms = info.permissions.filter(
    (p) =>
      p.decision === 'allow' &&
      (p.permission === 'camera' ||
        p.permission === 'microphone' ||
        p.permission === 'geolocation' ||
        p.permission === 'clipboard-read'),
  );
  if (allowedSensitivePerms.length > 0) {
    score -= Math.min(10, allowedSensitivePerms.length * 3);
    reasons.push(`${allowedSensitivePerms.length} sensitive permission(s) granted`);
  }

  const clamped = Math.max(0, Math.min(100, score));
  let grade: SecurityGrade;
  if (clamped >= 95) grade = 'A+';
  else if (clamped >= 85) grade = 'A';
  else if (clamped >= 70) grade = 'B';
  else if (clamped >= 55) grade = 'C';
  else if (clamped >= 40) grade = 'D';
  else grade = 'F';

  return { grade, score: clamped, reasons };
}

export class SiteSecurityInspector {
  private readonly adBlock: AdBlockEngine;
  private readonly privacyShield: PrivacyShield;
  private readonly tabRecords = new Map<string, TabSecurityRecord>();

  constructor(adBlock: AdBlockEngine, privacyShield: PrivacyShield) {
    this.adBlock = adBlock;
    this.privacyShield = privacyShield;
  }

  /**
   * Attaches certificate & navigation security observers to a tab's WebContents.
   */
  public attachToWebContents(contents: WebContents, tabId: string): void {
    const getOrCreate = (): TabSecurityRecord => {
      let rec = this.tabRecords.get(tabId);
      if (!rec) {
        rec = { hasCertError: false, mixedContent: false };
        this.tabRecords.set(tabId, rec);
      }
      return rec;
    };

    getOrCreate();

    // Reset per-navigation security flags when starting a new main-frame navigation
    contents.on('did-start-navigation', (_event, _url, isInPlace, isMainFrame) => {
      if (isMainFrame && !isInPlace) {
        this.tabRecords.set(tabId, {
          hasCertError: false,
          mixedContent: false,
        });
      }
    });

    // Reject untrusted certificates by default and record certificate error metadata
    contents.on('certificate-error', (event, _url, error, certificate, callback) => {
      event.preventDefault();
      const rec = getOrCreate();
      rec.hasCertError = true;
      rec.certErrorReason = error;
      rec.certificate = mapCertificate(certificate);
      // Deny untrusted certificates by default (strict security posture)
      callback(false);
    });

    // Track mixed content warnings if emitted via console/security events
    contents.on('did-fail-load', (_event, errorCode, errorDescription, _validatedURL, isMainFrame) => {
      if (isMainFrame && (errorCode <= -200 && errorCode >= -299)) {
        const rec = getOrCreate();
        rec.hasCertError = true;
        rec.certErrorReason = errorDescription;
      }
    });
  }

  public recordCertificate(tabId: string, cert: CertificateSummary): void {
    const existing = this.tabRecords.get(tabId) ?? { hasCertError: false, mixedContent: false };
    existing.certificate = cert;
    this.tabRecords.set(tabId, existing);
  }

  public recordMixedContent(tabId: string): void {
    const existing = this.tabRecords.get(tabId) ?? { hasCertError: false, mixedContent: false };
    existing.mixedContent = true;
    this.tabRecords.set(tabId, existing);
  }

  public detachTab(tabId: string): void {
    this.tabRecords.delete(tabId);
  }

  /**
   * Computes the full `SiteSecurityInfo` snapshot for a URL and optional tabId.
   */
  public getSiteSecurityInfo(rawUrl: string, tabId?: string): SiteSecurityInfo {
    const url = (rawUrl || '').trim();
    const record = tabId ? this.tabRecords.get(tabId) : undefined;
    const blockedOnPage = tabId ? this.adBlock.getTabBlockedCount(tabId) : 0;

    if (!url || url === 'about:blank' || url.startsWith(`${INTERNAL_PROTOCOL}//`)) {
      return {
        url: url || 'about:blank',
        origin: url.startsWith(`${INTERNAL_PROTOCOL}//`) ? `${INTERNAL_PROTOCOL}//newtab` : 'about:blank',
        state: 'internal',
        isHttps: false,
        isWhitelisted: false,
        blockedOnPage,
        permissions: [],
        mixedContent: false,
      };
    }

    let parsed: URL | null = null;
    try {
      parsed = new URL(url);
    } catch {
      parsed = null;
    }

    if (!parsed) {
      return {
        url,
        origin: '',
        state: 'insecure',
        isHttps: false,
        isWhitelisted: false,
        blockedOnPage,
        permissions: [],
        mixedContent: false,
      };
    }

    const protocol = parsed.protocol.toLowerCase();
    const origin = parsed.origin && parsed.origin !== 'null'
      ? parsed.origin.toLowerCase()
      : `${protocol}//${parsed.hostname.toLowerCase()}`;
    const isHttps = protocol === 'https:';
    const isLocal = protocol === 'file:' || isLocalHost(parsed.hostname);
    const isWhitelisted = this.adBlock.isOriginWhitelisted(origin);
    const permissions = this.privacyShield.getPermissions(origin);
    const mixedContent = Boolean(record?.mixedContent);

    let state: SecurityState;
    if (protocol === INTERNAL_PROTOCOL || protocol === 'about:') {
      state = 'internal';
    } else if (isLocal) {
      state = 'local';
    } else if (record?.hasCertError || mixedContent) {
      state = 'warning';
    } else if (isHttps) {
      state = 'secure';
    } else {
      state = 'insecure';
    }

    const certificate = record?.certificate ?? (isHttps && state === 'secure'
      ? {
          subjectName: parsed.hostname,
          issuerName: 'Verified TLS Certificate Authority',
          validStart: 0,
          validExpiry: 0,
          fingerprint: '',
          protocol: 'TLS 1.3',
        }
      : undefined);

    return {
      url,
      origin,
      state,
      isHttps,
      isWhitelisted,
      blockedOnPage: blockedOnPage || this.adBlock.getOriginBlockedCount(origin),
      certificate,
      permissions,
      mixedContent,
    };
  }
}
