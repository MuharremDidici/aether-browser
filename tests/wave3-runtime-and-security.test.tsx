// @vitest-environment happy-dom
import fs from 'node:fs';
import path from 'node:path';
import React from 'react';
import { act, cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TelemetryProvider } from '../src/renderer/src/store/providers/TelemetryProvider';
import { ApiContext, ToastActionsContext, ToastListContext } from '../src/renderer/src/store/contexts';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { TotpCountdownRing } from '../src/renderer/src/components/vault/TotpCountdownRing';
import { readProdSourceOrDir, readSourceOrDir } from './sourceReadUtils';
import {
  buildOmniboxSuggestions,
  shouldExecuteOmniboxSuggestion,
} from '../src/renderer/src/components/omnibox/omniboxUtils';
import {
  parseNotesPayload,
  serializeNotesPayload,
  updateActiveNoteContent,
} from '../src/renderer/src/utils/notesUtils';
import {
  compileBoostCss,
  normalizeBoostConfig,
} from '../src/renderer/src/services/boostUtils';
import { getGroupColorHex } from '../src/renderer/src/utils/theme';
import { SUPPORTED_LANGUAGES, TRANSLATIONS } from './helpers/translations';
import { DEFAULT_WORKSPACES } from '../src/shared/constants';
import type { Bookmark, Tab, Workspace } from '../src/shared/types';

const REPO_ROOT = path.resolve(__dirname, '..');

function listFiles(dir: string, exts: string[]): string[] {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...listFiles(full, exts));
    } else if (entry.isFile() && exts.some((e) => entry.name.endsWith(e))) {
      files.push(full);
    }
  }
  return files;
}

describe('Wave 3 Runtime Contracts: Toast, TOTP, Notes, Omnibox, Boost, Theme & i18n', () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('auto-dismisses toasts independently via TelemetryProvider timers outside state updaters', () => {
    vi.useFakeTimers();
    const api = createPreviewFallbackAPI();
    let actionsRef: { showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void; dismissToast: (id: number) => void } | null = null;
    const Probe: React.FC = () => {
      const actions = React.useContext(ToastActionsContext);
      const list = React.useContext(ToastListContext);
      actionsRef = actions;
      return React.createElement(
        'div',
        null,
        ...(list?.toasts ?? []).map((t) =>
          React.createElement('span', { key: t.id, 'data-testid': `toast-${t.id}` }, t.message)
        )
      );
    };

    render(
      React.createElement(
        ApiContext.Provider,
        { value: api },
        React.createElement(TelemetryProvider, {
          api,
          children: React.createElement(Probe),
        })
      )
    );

    act(() => {
      actionsRef?.showToast('First notice', 'info');
    });
    expect(screen.getByText('First notice')).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(1000);
      actionsRef?.showToast('Second notice', 'success');
    });
    expect(screen.getByText('First notice')).toBeTruthy();
    expect(screen.getByText('Second notice')).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(1300);
    });
    expect(screen.queryByText('First notice')).toBeNull();
    expect(screen.getByText('Second notice')).toBeTruthy();

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(screen.queryByText('Second notice')).toBeNull();
  });

  it('computes TOTP remaining seconds strictly from wall-clock Date.now() across slot rollovers', () => {
    vi.useFakeTimers();
    const period = 30;

    // 1. At exact rollover start (0 ms) -> full 30s remaining
    vi.setSystemTime(0);
    const { rerender, unmount } = render(
      React.createElement(TotpCountdownRing, { expiresAtMs: 30_000, period })
    );
    expect(screen.getByText('30')).toBeTruthy();

    // 2. Just before rollover (29,999 ms) -> 1s remaining (urgent)
    act(() => {
      vi.advanceTimersByTime(29_999);
    });
    expect(screen.getByText('1')).toBeTruthy();

    // 3. After advancing to next slot (30,000 ms -> expiresAtMs 60,000) -> resets to 30s
    act(() => {
      vi.advanceTimersByTime(1);
    });
    rerender(React.createElement(TotpCountdownRing, { expiresAtMs: 60_000, period }));
    expect(screen.getByText('30')).toBeTruthy();

    // 4. Mid-slot (45,015 ms tick after +15ms timer jitter -> 15s remaining)
    act(() => {
      vi.advanceTimersByTime(15_015);
    });
    expect(screen.getByText('15')).toBeTruthy();

    // 5. Past expiry (61,015 ms) clamps safely to 0 without negative values
    act(() => {
      vi.advanceTimersByTime(16_000);
    });
    expect(screen.getByText('0')).toBeTruthy();
    unmount();
  });

  it('preserves multi-note V2 JSON payloads across NewTabPage & QuickNotesPanel via notesUtils', () => {
    const v2 = serializeNotesPayload(
      [
        { id: 'n1', title: 'Work', content: 'Deploy checklist', updatedAt: 100 },
        { id: 'n2', title: 'Personal', content: 'Groceries', updatedAt: 200 },
      ],
      'n1'
    );
    const updated = updateActiveNoteContent(v2, { content: 'Deploy checklist + verified' });
    const parsed = parseNotesPayload(updated.serialized);
    expect(parsed.notes).toHaveLength(2);
    expect(parsed.notes[0]!.content).toBe('Deploy checklist + verified');
    expect(parsed.notes[1]!.content).toBe('Groceries');
  });

  it('runs default search on Enter when !hasManualSelection && !hasInlineAutofill (Backspace+Enter bug fix)', () => {
    const wsMap = new Map<string, Workspace>(DEFAULT_WORKSPACES.map((w) => [w.id, w]));
    const bookmarks: Bookmark[] = [
      { id: 'b1', title: 'Rust Book', url: 'https://doc.rust-lang.org/book/', folder: 'Bar', createdAt: 1 },
    ];
    const tabs: Tab[] = [
      {
        id: 't1',
        title: 'Active',
        url: 'aether://newtab',
        favicon: '',
        isLoading: false,
        isPinned: false,
        isMuted: false,
        isAudible: false,
        isPrivate: false,
        isHibernated: false,
        canGoBack: false,
        canGoForward: false,
        groupId: null,
        memoryKB: 0,
        cpuPercent: 0,
        lastActiveAt: 0,
        zoomFactor: 1,
        workspaceId: 'ws-default',
      },
    ];

    const suggestions = buildOmniboxSuggestions({
      query: 'rust',
      bookmarks,
      tabs,
      activeTabId: 't1',
      activeWorkspaceId: 'ws-default',
      activeWorkspace: wsMap.get('ws-default') ?? null,
      workspaceMap: wsMap,
      remoteSuggestions: [],
      defaultSearchEngineId: 'duckduckgo',
      customSearchEngines: [],
    });

    // Even if bookmark ranks #1 in suggestions, without manual arrow selection or inline autofill,
    // pressing Enter must NOT hijack to the bookmark — it falls through to default search.
    const top = suggestions[0];
    expect(top?.type).toBe('bookmark');
    expect(shouldExecuteOmniboxSuggestion(top, false, false)).toBe(false);
    // Manual selection or inline autofill explicitly allows executing the bookmark
    expect(shouldExecuteOmniboxSuggestion(top, true, false)).toBe(true);
    expect(shouldExecuteOmniboxSuggestion(top, false, true)).toBe(true);
    // Direct search/url/calculator/bang always executes
    const searchSuggestion = suggestions.find((s) => s.type === 'search');
    expect(shouldExecuteOmniboxSuggestion(searchSuggestion, false, false)).toBe(true);
  });

  it('normalizes boostUtils fontScale to 100-based percentage, falls back getGroupColorHex, and keeps 8-locale i18n parity', () => {
    expect(normalizeBoostConfig('https://aether.dev', {}).fontScale).toBe(100);
    expect(normalizeBoostConfig('https://aether.dev', { fontScale: 1.5 }).fontScale).toBe(150);
    expect(compileBoostCss(normalizeBoostConfig('https://aether.dev', { fontScale: 100 }))).toBe('');
    expect(getGroupColorHex('unknown-group-color')).toBe('#6366f1');

    const locales = SUPPORTED_LANGUAGES.map((l) => l.code);
    expect(locales).toEqual(['tr', 'en', 'de', 'fr', 'es', 'ar', 'he', 'fa']);
    const enCount = Object.keys(TRANSLATIONS.en).length;
    for (const loc of locales) {
      expect(Object.keys(TRANSLATIONS[loc]).length).toBe(enCount);
    }
  });
});

describe('Wave 3 Mandatory Security Verification Audit', () => {
  it('enforces zero dangerouslySetInnerHTML, innerHTML assignment, or blocking JS dialogs in src/renderer/src', () => {
    const files = listFiles(path.join(REPO_ROOT, 'src/renderer/src'), ['.ts', '.tsx']);
    const violations: Array<{ file: string; issue: string }> = [];

    for (const file of files) {
      const rel = path.relative(REPO_ROOT, file).replace(/\\/g, '/');
      const raw = fs.readFileSync(file, 'utf8');
      const noComments = raw.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '');
      if (noComments.includes('dangerouslySetInnerHTML')) {
        violations.push({ file: rel, issue: 'dangerouslySetInnerHTML' });
      }
      if (/\.innerHTML\s*=/.test(noComments)) {
        violations.push({ file: rel, issue: 'innerHTML assignment' });
      }
      if (/\b(alert|confirm|prompt)\(/.test(noComments)) {
        violations.push({ file: rel, issue: 'blocking dialog call' });
      }
    }

    expect(violations).toEqual([]);
  });

  it('enforces Vault zero-gesture autofill block, sorted PUBLIC_SUFFIXES, and origins_match_exact', () => {
    const ipcVaultSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/browser/ipc_vault.rs')
    );
    const detectedIdx = ipcVaultSrc.indexOf('pub fn on_password_form_detected');
    const submittedIdx = ipcVaultSrc.indexOf('pub fn on_password_form_submitted');
    expect(detectedIdx).toBeGreaterThan(-1);
    expect(submittedIdx).toBeGreaterThan(detectedIdx);
    const detectedBody = ipcVaultSrc.slice(detectedIdx, submittedIdx);
    expect(detectedBody).toContain('"autoFilled": false');
    expect(detectedBody).not.toContain('resolve_credentials');
    expect(detectedBody).not.toContain('fill_credentials_in_webview');

    const vaultLibSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-vault/src/lib.rs'),
      'utf8'
    );
    expect(vaultLibSrc).toContain('pub fn origins_match_exact');
    expect(vaultLibSrc).toContain('use aether_core::net::PUBLIC_SUFFIXES;');
    const coreNetSrc = fs.readFileSync(
      path.join(REPO_ROOT, 'crates/aether-core/src/net.rs'),
      'utf8'
    );
    const s3Idx = coreNetSrc.indexOf('"s3.amazonaws.com"');
    const awsIdx = coreNetSrc.indexOf('"amazonaws.com"');
    expect(s3Idx).toBeGreaterThan(-1);
    expect(awsIdx).toBeGreaterThan(s3Idx);
  });

  it('enforces strict Chrome CSP, Tor/Tunnel proxy isolation, SSRF guards, OAuth-only popups, and native updater security', () => {
    const assetsSrc = fs.readFileSync(path.join(REPO_ROOT, 'crates/aether-app/src/assets.rs'), 'utf8');
    const cspLine = assetsSrc.match(/const CHROME_CSP:\s*&str\s*=\s*"([^"]+)"/)?.[1] ?? '';
    expect(cspLine).toContain("img-src 'self' data: blob:;");
    expect(cspLine).not.toContain('https:');

    const themeEcoProd = readProdSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/webview2_hooks/theme_eco.rs')
    );
    expect(themeEcoProd).toContain(
      '--proxy-bypass-list=aether.localhost;aether-chrome.localhost;<-loopback>'
    );

    const proxySrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-tunnel/src/proxy.rs')
    );
    expect(proxySrc).toContain('Connection: close\\r\\n');

    const tunnelSecSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-tunnel/src/security.rs')
    );
    expect(tunnelSecSrc).toContain('pub fn validate_custom_doh_url');
    expect(tunnelSecSrc).toContain('is_blocked_ip');

    const translatorSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/translator.rs')
    );
    expect(translatorSrc).toContain('.redirects(0)');
    expect(translatorSrc).toContain('is_loopback_url_host');

    const threatSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-shield/src/threat.rs')
    );
    expect(threatSrc).toContain('pub fn is_valid_view_source_url');
    expect(threatSrc).toContain('pub fn is_safe_local_file_url');

    const navGateSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/webview2_hooks/navigation_gate.rs')
    );
    expect(navGateSrc).toContain('NewWindowPolicy::OpenInManagedWindow');
    expect(navGateSrc).toContain('NewWindowPolicy::OpenInManagedTab');

    const updaterSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/updater.rs')
    );
    expect(updaterSrc).toContain('--apply-update');
    expect(updaterSrc).toContain('.redirects(0)');
    expect(updaterSrc).not.toContain('cmd.exe');

    const permsSrc = readSourceOrDir(
      path.join(REPO_ROOT, 'crates/aether-app/src/webview2_hooks/permissions.rs')
    );
    expect(permsSrc).toContain('resolve_permission_decision');
    expect(permsSrc).toContain('let raw_decision = if is_private');
    expect(permsSrc).toContain('private_tabs_never_inherit_persistent_allow_permissions');

    // Never bind 0.0.0.0 in production Rust crates
    const rustProdFiles = listFiles(path.join(REPO_ROOT, 'crates'), ['.rs']);
    for (const file of rustProdFiles) {
      const norm = file.replace(/\\/g, '/');
      const base = path.basename(norm);
      if (
        base === 'tests.rs' ||
        /^tests_.+\.rs$/.test(base) ||
        base === 'lib_tests.rs' ||
        norm.includes('/tests/')
      ) {
        continue;
      }
      const raw = fs.readFileSync(file, 'utf8');
      const testIdx = raw.search(/#\[cfg\(test\)\]/);
      const prod = testIdx >= 0 ? raw.slice(0, testIdx) : raw;
      const prodNoComments = prod.replace(/\/\/.*$/gm, '');
      expect(prodNoComments, `${path.basename(file)} must never bind 0.0.0.0`).not.toContain('0.0.0.0');
    }
  }, 15_000);
});
