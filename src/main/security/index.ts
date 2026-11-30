import * as fs from 'node:fs/promises';
import * as path from 'node:path';
import type { Session, WebContents } from 'electron';
import type {
  BlockedRequestEvent,
  ISecurityManager,
  PermissionDecision,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  VaultEntry,
  VaultEntrySummary,
  VaultStatus,
} from '../../shared/security-types';
import { AdBlockEngine } from './adblock-engine';
import { PrivacyShield } from './privacy-shield';
import { SiteSecurityInspector } from './site-security';
import { PasswordVault } from './vault';

export { AdBlockEngine, normalizeHostname } from './adblock-engine';
export type { BlockCategory, BlockDecision } from './adblock-engine';
export { PrivacyShield } from './privacy-shield';
export { SiteSecurityInspector, computeSecurityGrade } from './site-security';
export type { SecurityGrade, SiteSecurityGradeReport } from './site-security';
export { PasswordVault } from './vault';
export type { PasswordGeneratorOptions, VaultEntryInput } from './vault';

export interface CreateSecurityManagerOptions {
  userDataPath: string;
  initialConfig?: Partial<ShieldConfig>;
}

export class SecurityManager implements ISecurityManager {
  private readonly userDataPath: string;
  private readonly shieldConfigPath: string;
  private readonly adBlock: AdBlockEngine;
  private readonly privacyShield: PrivacyShield;
  private readonly siteSecurity: SiteSecurityInspector;
  private readonly vault: PasswordVault;
  private readonly hasInitialConfig: boolean;

  constructor(options: CreateSecurityManagerOptions) {
    this.userDataPath = options.userDataPath;
    this.shieldConfigPath = path.join(options.userDataPath, 'shield-config.json');
    this.hasInitialConfig = Boolean(options.initialConfig);
    this.adBlock = new AdBlockEngine(options.initialConfig);
    this.privacyShield = new PrivacyShield(this.adBlock, options.userDataPath);
    this.siteSecurity = new SiteSecurityInspector(this.adBlock, this.privacyShield);
    this.vault = new PasswordVault(options.userDataPath);
  }

  public async initialize(): Promise<void> {
    await fs.mkdir(this.userDataPath, { recursive: true }).catch(() => undefined);
    await this.loadShieldConfig();
    await Promise.all([
      this.privacyShield.initialize(),
      this.vault.initialize(),
    ]);
  }

  public attachToSession(ses: Session, partition?: string): void {
    this.privacyShield.attachToSession(ses, partition);
  }

  public attachToWebContents(contents: WebContents, tabId: string): void {
    this.privacyShield.registerWebContents(contents, tabId);
    this.siteSecurity.attachToWebContents(contents, tabId);
  }

  public detachTab(tabId: string): void {
    this.privacyShield.unregisterTab(tabId);
    this.siteSecurity.detachTab(tabId);
    this.adBlock.resetTabStats(tabId);
  }

  // ---- Shield configuration & stats ----

  public getShieldConfig(): ShieldConfig {
    return this.adBlock.getConfig();
  }

  public updateShieldConfig(partial: Partial<ShieldConfig>): ShieldConfig {
    const updated = this.adBlock.updateConfig(partial);
    void this.saveShieldConfig(updated);
    return updated;
  }

  public toggleSiteWhitelist(origin: string): boolean {
    const whitelisted = this.adBlock.toggleSiteWhitelist(origin);
    void this.saveShieldConfig(this.adBlock.getConfig());
    return whitelisted;
  }

  public getShieldStats(): ShieldStats {
    return this.adBlock.getStats();
  }

  public resetShieldStats(): void {
    this.adBlock.resetStats();
  }

  // ---- Site security & permissions ----

  public getSiteSecurityInfo(url: string, tabId?: string): SiteSecurityInfo {
    return this.siteSecurity.getSiteSecurityInfo(url, tabId);
  }

  public getPermissions(origin?: string): SitePermissionRecord[] {
    return this.privacyShield.getPermissions(origin);
  }

  public setPermission(
    origin: string,
    permission: PermissionType,
    decision: PermissionDecision,
  ): void {
    this.privacyShield.setPermission(origin, permission, decision);
  }

  public clearPermissions(origin?: string): void {
    this.privacyShield.clearPermissions(origin);
  }

  // ---- Encrypted Password Vault ----

  public getVaultStatus(): VaultStatus {
    return this.vault.getStatus();
  }

  public setupVault(masterPassword: string): Promise<boolean> {
    return this.vault.setup(masterPassword);
  }

  public unlockVault(masterPassword: string): Promise<boolean> {
    return this.vault.unlock(masterPassword);
  }

  public lockVault(): void {
    this.vault.lock();
  }

  public listVaultEntries(origin?: string): VaultEntrySummary[] {
    return this.vault.listMetadata(origin);
  }

  public getVaultEntry(id: string): VaultEntry | null {
    return this.vault.getEntry(id);
  }

  public saveVaultEntry(
    entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string },
  ): Promise<VaultEntrySummary> {
    return this.vault.saveEntry(entry);
  }

  public deleteVaultEntry(id: string): Promise<boolean> {
    return this.vault.deleteEntry(id);
  }

  public generatePassword(
    length?: number,
    options?: { symbols?: boolean; numbers?: boolean; uppercase?: boolean },
  ): string {
    return this.vault.generatePassword(length, options);
  }

  // ---- Privacy & Cleanup ----

  public clearBrowsingData(options: {
    cookies?: boolean;
    cache?: boolean;
    storage?: boolean;
    partition?: string;
  }): Promise<void> {
    return this.privacyShield.clearBrowsingData(options);
  }

  // ---- URL sanitization & protocol validation ----

  public isUrlAllowed(url: string): boolean {
    return this.privacyShield.isUrlAllowed(url);
  }

  public sanitizeUrl(rawUrl: string): string {
    return this.privacyShield.sanitizeUrl(rawUrl);
  }

  // ---- Blocked request event listener ----

  public onBlockedRequest(listener: (event: BlockedRequestEvent) => void): () => void {
    return this.privacyShield.onBlockedRequest(listener);
  }

  // ---- Audit & shutdown ----

  public getAuditSummary(): SecurityAuditSummary {
    const config = this.adBlock.getConfig();
    return {
      cspEnforced: true,
      sandboxEnabled: true,
      contextIsolation: true,
      nodeIntegrationDisabled: true,
      httpsOnly: config.enabled && config.httpsOnly,
      antiFingerprint: config.enabled && config.antiFingerprint,
      shieldEnabled: config.enabled,
      vaultStatus: this.vault.getStatus(),
    };
  }

  public async dispose(): Promise<void> {
    this.vault.dispose();
  }

  private async loadShieldConfig(): Promise<void> {
    if (this.hasInitialConfig) return;
    try {
      const raw = await fs.readFile(this.shieldConfigPath, 'utf8');
      const parsed = JSON.parse(raw) as Partial<ShieldConfig>;
      if (parsed && typeof parsed === 'object') {
        this.adBlock.updateConfig(parsed);
      }
    } catch {
      // First run or unreadable config; keep defaults
    }
  }

  private async saveShieldConfig(config: ShieldConfig): Promise<void> {
    try {
      await fs.mkdir(this.userDataPath, { recursive: true });
      const tmpPath = `${this.shieldConfigPath}.tmp`;
      await fs.writeFile(tmpPath, JSON.stringify(config, null, 2), 'utf8');
      await fs.rename(tmpPath, this.shieldConfigPath);
    } catch {
      // Ignore write failures in read-only environments
    }
  }
}

export function createSecurityManager(options: CreateSecurityManagerOptions): ISecurityManager {
  return new SecurityManager(options);
}
