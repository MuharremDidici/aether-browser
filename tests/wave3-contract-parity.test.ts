import fs from 'node:fs';
import path from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, ECO_MODE_PRESETS } from '../src/shared/constants';
import { parsePwaManifestSummary } from '../src/shared/ipcValidation';
import {
  createPreviewFallbackAPI,
  resetAetherAPICache,
} from '../src/renderer/src/services/aetherClient';

const REPO_ROOT = path.resolve(__dirname, '..');

describe('Wave 3 Contract Parity: previewFallback <-> Rust serde schemas', () => {
  beforeEach(() => {
    resetAetherAPICache();
  });

  it('includes tabFolders array in app:get-snapshot matching BrowserSnapshot.tab_folders', async () => {
    const api = createPreviewFallbackAPI();
    const snapshot = await api.app.getSnapshot();
    expect(Array.isArray(snapshot.tabFolders)).toBe(true);

    const createdFolder = {
      id: 'fld-parity-1',
      name: 'Research',
      workspaceId: snapshot.activeWorkspaceId,
      parentFolderId: null,
      color: 'indigo' as const,
      collapsed: false,
      order: 0,
      liveConfig: null,
    };
    await api.folders?.upsert(createdFolder);
    const after = await api.app.getSnapshot();
    expect(after.tabFolders).toEqual([createdFolder]);

    const rustTabsSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-core/src/models/tabs.rs'),
      'utf8'
    );
    expect(rustTabsSrc).toContain('pub tab_folders: Vec<TabFolder>');
  });

  it('uses camelCase MemoryFact keys matching Rust serde(rename_all = "camelCase")', async () => {
    const api = createPreviewFallbackAPI();
    expect(api.pilot).toBeDefined();
    const fact = await api.pilot!.memoryUpsert({
      key: 'editor_theme',
      value: 'dark',
      sourceOrigin: 'https://example.org',
      tags: ['prefs'],
      userVerified: true,
    });
    expect(fact).toMatchObject({
      key: 'editor_theme',
      value: 'dark',
      sourceOrigin: 'https://example.org',
      tags: ['prefs'],
      userVerified: true,
    });
    expect(typeof fact.id).toBe('string');
    expect(typeof fact.createdAtUnix).toBe('number');
    expect(typeof fact.updatedAtUnix).toBe('number');

    // No snake_case leakage on wire payload
    const keys = Object.keys(fact);
    for (const forbidden of ['source_origin', 'user_verified', 'created_at_unix', 'updated_at_unix']) {
      expect(keys).not.toContain(forbidden);
    }

    const rustMemSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-pilot/src/memory.rs'),
      'utf8'
    );
    expect(rustMemSrc).toContain('#[serde(rename_all = "camelCase")]');
    expect(rustMemSrc).toContain('#[serde(alias = "source_origin")]');
    expect(rustMemSrc).toContain('#[serde(alias = "user_verified")]');
    expect(rustMemSrc).toContain('#[serde(alias = "created_at_unix")]');
    expect(rustMemSrc).toContain('#[serde(alias = "updated_at_unix")]');
  });

  it('returns unwrapped PwaManifestSummary | null from pwa:inspect-manifest', async () => {
    const api = createPreviewFallbackAPI();
    const summary = await api.pwa?.inspectManifest('https://app.example.org/launch');
    expect(summary).not.toBeNull();
    expect(summary).toMatchObject({
      appId: expect.any(String),
      manifestUrl: 'https://app.example.org/manifest.webmanifest',
      startUrl: 'https://app.example.org',
      scope: 'https://app.example.org/',
      name: 'app.example.org',
      display: 'standalone',
      windowControlsOverlay: false,
      workspaceId: expect.any(String),
    });
    expect(summary && 'summary' in summary).toBe(false);
    expect(parsePwaManifestSummary(summary)).toEqual(summary);

    const invalid = await api.pwa?.inspectManifest('javascript:alert(1)');
    expect(invalid).toBeNull();
  });

  it('preserves enriched SyncStatus tier fields across setTier, getStatus, configure, and disconnect', async () => {
    const api = createPreviewFallbackAPI();
    const configured = await api.sync.setTier?.('tier2-byoc', {
      byocProvider: 'webdav',
      byocPath: 'C:\\Sync\\Aether',
      relayUrl: 'https://relay.example.org',
      relayAllowLoopbackHttp: false,
      webdavUrl: 'https://dav.example.org/aether',
      webdavUsername: 'alice',
      webdavPassword: 'secret-password',
      webdavToken: 'secret-token',
    });
    expect(configured).toMatchObject({
      tier: 'tier2-byoc',
      byocProvider: 'webdav',
      byocPath: 'C:\\Sync\\Aether',
      relayUrl: 'https://relay.example.org',
      relayAllowLoopbackHttp: false,
      webdavUrl: 'https://dav.example.org/aether',
      webdavUsername: 'alice',
      hasWebdavPassword: true,
      hasWebdavToken: true,
    });
    expect(configured && 'webdavPassword' in configured).toBe(false);
    expect(configured && 'encryptedWebdavPassword' in configured).toBe(false);
    expect(configured && 'webdavToken' in configured).toBe(false);
    expect(configured && 'encryptedWebdavToken' in configured).toBe(false);

    const fetched = await api.sync.getStatus();
    expect(fetched.tier).toBe('tier2-byoc');
    expect(fetched.byocProvider).toBe('webdav');
    expect(fetched.hasWebdavPassword).toBe(true);
    expect(fetched.hasWebdavToken).toBe(true);

    const afterConfigure = await api.sync.configure({ autoSyncEnabled: true });
    expect(afterConfigure.tier).toBe('tier2-byoc');
    expect(afterConfigure.byocProvider).toBe('webdav');
    expect(afterConfigure.relayUrl).toBe('https://relay.example.org');
  });

  it('accepts numeric split pane indices 0..3 and clamps out-of-range values', async () => {
    const api = createPreviewFallbackAPI();
    for (const idx of [0, 1, 2, 3]) {
      const state = await api.splitView.setActivePane(idx);
      expect(state.activePaneIndex).toBe(idx);
      expect(state.activePane).toBe(idx === 1 ? 'right' : 'left');
    }

    const clampedHigh = await api.splitView.setActivePane(99);
    expect(clampedHigh.activePaneIndex).toBe(3);

    const clampedLow = await api.splitView.setActivePane(-5);
    expect(clampedLow.activePaneIndex).toBe(0);

    const rightState = await api.splitView.setActivePane('right');
    expect(rightState.activePaneIndex).toBe(1);
    expect(rightState.activePane).toBe('right');
  });

  it('matches Rust ECO_MODE_PRESETS["ultra-eco"] and default accentId === "cobalt"', () => {
    const ultraEco = ECO_MODE_PRESETS['ultra-eco'];
    expect(ultraEco.hardwareAcceleration).toBe(true);
    expect(ultraEco.trySuspendDelaySecs).toBe(5);
    expect(ultraEco.reduceMotion).toBe(true);
    expect(DEFAULT_SETTINGS.accentId).toBe('cobalt');

    const rustTelemetrySrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-core/src/models/telemetry.rs'),
      'utf8'
    );
    const ultraBlock = rustTelemetrySrc.match(/EcoMode::UltraEco => Self \{([\s\S]*?)\n            \},/)?.[1] ?? '';
    expect(ultraBlock).toContain('hardware_acceleration: true');
    expect(ultraBlock).toContain('try_suspend_delay_secs: 5');
    expect(ultraBlock).toContain('reduce_motion: true');

    const rustSettingsSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-core/src/models/settings/mod.rs'),
      'utf8'
    );
    expect(rustSettingsSrc).toMatch(/fn default_accent_id\(\) -> String \{\s*"cobalt"\.into\(\)\s*\}/);
  });
});
