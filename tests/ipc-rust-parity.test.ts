import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { IPC_EVENTS, IPC_INVOKE, type AetherAPI } from '../src/shared/ipc';
import {
  createNativeRustAPI,
  resetNativeTransportRefs,
} from '../src/renderer/src/services/nativeTransport';
import { createPreviewFallbackAPI } from '../src/renderer/src/services/previewFallback';
import { readSourceOrDir } from './sourceReadUtils';

const BROWSER_RUST_DIR = path.resolve(__dirname, '../crates/aether-app/src/browser');

function listRustFiles(dir: string): string[] {
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  const files: string[] = [];
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...listRustFiles(full));
    } else if (entry.isFile() && entry.name.endsWith('.rs')) {
      files.push(full);
    }
  }
  return files;
}

/**
 * Strips trailing `#[cfg(test)] mod ...` blocks, C-style block comments, and line comments
 * from Rust source, then extracts all IPC channel strings handled via `match channel` /
 * `match msg.channel.as_str()` arms or `channel == "..."` / `msg.channel == "..."`.
 */
function extractHandledRustChannels(source: string): Set<string> {
  const testModMatch = source.match(/#\[cfg\(test\)\]\s*mod\s+[a-zA-Z0-9_]+\s*\{/);
  const prodSource =
    testModMatch && testModMatch.index !== undefined
      ? source.slice(0, testModMatch.index)
      : source;

  const withoutComments = prodSource
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/.*$/gm, '');
  const handled = new Set<string>();

  // 1. Match arm patterns: `"chan:name" =>` or `"chan:a" | "chan:b" =>`
  const armPattern = /"([a-z][a-z0-9-]*:[a-z0-9-]+)"\s*(?=\||=>)/g;
  for (const match of withoutComments.matchAll(armPattern)) {
    if (match[1]) handled.add(match[1]);
  }

  // 2. Direct equality checks: `msg.channel == "chan:name"` or `channel == "chan:name"`
  const eqPattern = /\b(?:msg\.)?channel\s*==\s*"([a-z][a-z0-9-]*:[a-z0-9-]+)"/g;
  for (const match of withoutComments.matchAll(eqPattern)) {
    if (match[1]) handled.add(match[1]);
  }

  return handled;
}

function collectAllHandledRustChannels(): Map<string, string[]> {
  const channelFiles = new Map<string, string[]>();
  const rustFiles = [
    ...listRustFiles(BROWSER_RUST_DIR),
    path.join(APP_RUST_DIR, 'user_event_dispatch.rs'),
  ];

  for (const filePath of rustFiles) {
    const rel = path.relative(path.resolve(__dirname, '..'), filePath).replace(/\\/g, '/');
    const source = fs.readFileSync(filePath, 'utf8');
    const channels = extractHandledRustChannels(source);
    for (const ch of channels) {
      const existing = channelFiles.get(ch) ?? [];
      existing.push(rel);
      channelFiles.set(ch, existing);
    }
  }

  return channelFiles;
}

const APP_RUST_DIR = path.resolve(__dirname, '../crates/aether-app/src');
const NATIVE_TRANSPORT_PATH = path.resolve(
  __dirname,
  '../src/renderer/src/services/nativeTransport.ts'
);

const ALLOWED_RUST_INVOKE_ALIASES = new Set<string>();

const ALLOWED_NATIVE_TRANSPORT_INVOKE_ALIASES = new Set<keyof typeof IPC_INVOKE>();

const NATIVE_TRANSPORT_CORE_PATH = path.resolve(
  __dirname,
  '../src/renderer/src/services/nativeTransport/core.ts'
);
const USER_EVENT_OPS_PATH = path.resolve(APP_RUST_DIR, 'user_event_ops.rs');
const IPC_ROUTER_PATH = path.resolve(BROWSER_RUST_DIR, 'ipc_router.rs');

// Rust exempts these from its watchdog timeout while TS intentionally keeps a bounded client timeout.
const DOCUMENTED_RUST_ONLY_WATCHDOG_EXEMPTIONS = new Set<string>([
  'voice:start',
  'voice:model-download',
  'importer:*',
  'ai:*',
  'translate:*',
  'updater:*',
]);

function extractSplitRouterChannels(source: string): string[] {
  const testModMatch = source.match(/#\[cfg\(test\)\]\s*mod\s+[a-zA-Z0-9_]+\s*\{/);
  const prodSource =
    testModMatch && testModMatch.index !== undefined
      ? source.slice(0, testModMatch.index)
      : source;
  const withoutComments = prodSource
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/.*$/gm, '');
  const found = new Set<string>();

  const domainBlockRe = /"([a-z][a-z0-9-]*)"\s*=>\s*match\s+action\s*\{/g;
  for (const m of withoutComments.matchAll(domainBlockRe)) {
    const domain = m[1];
    if (!domain || m.index === undefined) continue;
    let braceIdx = m.index + m[0].length - 1;
    let depth = 0;
    let endIdx = withoutComments.length;
    for (let i = braceIdx; i < withoutComments.length; i += 1) {
      if (withoutComments[i] === '{') depth += 1;
      else if (withoutComments[i] === '}') {
        depth -= 1;
        if (depth === 0) {
          endIdx = i;
          break;
        }
      }
    }
    const blockBody = withoutComments.slice(braceIdx + 1, endIdx);
    const armRe = /"([a-z0-9-]+)"\s*(?=\||=>)/g;
    for (const arm of blockBody.matchAll(armRe)) {
      if (arm[1]) {
        found.add(`${domain}:${arm[1]}`);
      }
    }
  }
  return [...found].sort();
}

function extractTsZeroTimeoutExemptions(source: string): Set<string> {
  const fnMatch = source.match(
    /export\s+function\s+getChannelTimeoutMs\s*\([^)]*\)[^{]*\{([\s\S]*?)return\s+0;/
  );
  const block = fnMatch?.[1] ?? '';
  const exemptions = new Set<string>();
  const invokeMap = IPC_INVOKE as Record<string, string>;
  for (const m of block.matchAll(/IPC_INVOKE\.([A-Z0-9_]+)/g)) {
    const key = m[1];
    const ch = key ? invokeMap[key] : undefined;
    if (ch) {
      exemptions.add(ch);
    }
  }
  for (const m of block.matchAll(/channel\.startsWith\('([^']+)'\)/g)) {
    if (m[1]) exemptions.add(`${m[1]}*`);
  }
  return exemptions;
}

function extractRustTimeoutExemptions(source: string): Set<string> {
  const fnMatch = source.match(
    /fn\s+is_exempt_from_ipc_timeout\s*\([^)]*\)\s*->\s*bool\s*\{([\s\S]*?)\n\}/
  );
  const block = fnMatch?.[1] ?? '';
  const exemptions = new Set<string>();
  for (const m of block.matchAll(/"([a-z][a-z0-9-]*:[a-z0-9-]+)"/g)) {
    if (m[1]) exemptions.add(m[1]);
  }
  for (const m of block.matchAll(/channel\.starts_with\("([^"]+)"\)/g)) {
    if (m[1]) exemptions.add(`${m[1]}*`);
  }
  return exemptions;
}

function extractEmittedRustEvents(source: string): Set<string> {
  const testModMatch = source.match(/#\[cfg\(test\)\]\s*mod\s+[a-zA-Z0-9_]+\s*\{/);
  const prodSource =
    testModMatch && testModMatch.index !== undefined
      ? source.slice(0, testModMatch.index)
      : source;
  const withoutComments = prodSource
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/.*$/gm, '');
  const events = new Set<string>();
  const evPattern = /"(event:[a-z0-9-]+)"/g;
  for (const match of withoutComments.matchAll(evPattern)) {
    if (match[1]) events.add(match[1]);
  }
  return events;
}

describe('IPC_INVOKE <-> Rust Handler Parity', () => {
  it('ensures every IPC_INVOKE channel in src/shared/ipc.ts has a Rust handler in crates/aether-app/src/browser/**/*.rs', () => {
    const handled = collectAllHandledRustChannels();
    const invokeEntries = Object.entries(IPC_INVOKE);

    expect(invokeEntries.length).toBeGreaterThan(0);

    const missing: Array<{ key: string; channel: string }> = [];
    for (const [key, channel] of invokeEntries) {
      if (!handled.has(channel)) {
        missing.push({ key, channel });
      }
    }

    expect(missing).toEqual([]);
  });

  it('ensures every Rust IPC handler in browser/ipc_*.rs & layout_chrome.rs maps back to IPC_INVOKE or an allowed alias', () => {
    const invokeSet = new Set<string>(Object.values(IPC_INVOKE));
    const rustFiles = listRustFiles(BROWSER_RUST_DIR).filter((f) => {
      const base = path.basename(f);
      const rel = path.relative(BROWSER_RUST_DIR, f).replace(/\\/g, '/');
      if (base === 'tests.rs' || rel.includes('/tests/')) return false;
      return (
        base.startsWith('ipc_') ||
        rel.startsWith('ipc_') ||
        base === 'layout_chrome.rs' ||
        rel.startsWith('layout_chrome/')
      );
    });

    const unmapped: Array<{ file: string; channel: string }> = [];
    for (const filePath of rustFiles) {
      const source = fs.readFileSync(filePath, 'utf8');
      const channels = extractHandledRustChannels(source);
      for (const ch of channels) {
        if (ch.startsWith('persist:') || ch.startsWith('private:')) continue;
        if (!invokeSet.has(ch) && !ALLOWED_RUST_INVOKE_ALIASES.has(ch)) {
          unmapped.push({ file: path.basename(filePath), channel: ch });
        }
      }
    }

    expect(unmapped).toEqual([]);
  });

  it('has unique non-empty IPC_INVOKE channel strings across all domains', () => {
    const values = Object.values(IPC_INVOKE);
    for (const ch of values) {
      expect(ch).toMatch(/^[a-z][a-z0-9-]*:[a-z0-9-]+$/);
    }
    expect(new Set(values).size).toBe(values.length);
  });

  it('covers Wave 1 invoke channels and bidirectional IPC_EVENTS parity across Rust and nativeTransport', () => {
    const handled = collectAllHandledRustChannels();
    const wave1Channels = [
      'tabs:close-many',
      'bookmarks:reorder',
      'bookmarks:rename-folder',
      'bookmarks:delete-folder',
      'zoom:set',
      'zoom:get',
      'tab:view-source',
      'ai:cancel',
    ];
    for (const ch of wave1Channels) {
      expect(Object.values(IPC_INVOKE)).toContain(ch);
      expect(handled.has(ch), `Expected Rust handler for ${ch}`).toBe(true);
    }

    const eventKeys = Object.keys(IPC_EVENTS) as Array<keyof typeof IPC_EVENTS>;
    const eventValues = Object.values(IPC_EVENTS) as string[];
    expect(eventValues).toContain('event:vault-status');
    expect(eventValues).toContain('event:tab-metrics-updated');
    expect(eventValues).not.toContain('event:overlay-backdrop');
    expect(eventValues).not.toContain('event:page-context-menu');

    // Every IPC_EVENTS constant must be subscribed in nativeTransport.ts (or split nativeTransport/*)
    const nativeTransportSrc = readSourceOrDir(NATIVE_TRANSPORT_PATH);
    const missingTransportSubs = eventKeys.filter(
      (k) => !nativeTransportSrc.includes(`IPC_EVENTS.${k}`)
    );
    expect(missingTransportSubs).toEqual([]);

    // Bidirectional Rust <-> TS IPC_EVENTS parity
    const rustEvents = new Set<string>();
    for (const filePath of listRustFiles(APP_RUST_DIR)) {
      const source = fs.readFileSync(filePath, 'utf8');
      for (const ev of extractEmittedRustEvents(source)) {
        rustEvents.add(ev);
      }
    }

    const missingInRust = eventValues.filter((ev) => !rustEvents.has(ev));
    expect(missingInRust).toEqual([]);

    const eventSet = new Set(eventValues);
    const unexpectedInRust = [...rustEvents].filter((ev) => !eventSet.has(ev));
    expect(unexpectedInRust).toEqual([]);

    expect(rustEvents.has('event:update-state-changed')).toBe(false);
    expect(rustEvents.has('event:overlay-backdrop')).toBe(false);
    expect(rustEvents.has('event:page-context-menu')).toBe(false);
  });

  it('strips /* ... */ block comments in extractHandledRustChannels', () => {
    const sample = `
      fn route(channel: &str) {
        match channel {
          /* "fake:commented-arm" => {}, */
          "real:handled-arm" => {},
          /*
            if msg.channel == "fake:commented-eq" {}
          */
          _ if msg.channel == "real:handled-eq" => {}
          _ => {}
        }
      }
    `;
    const channels = extractHandledRustChannels(sample);
    expect(channels.has('real:handled-arm')).toBe(true);
    expect(channels.has('real:handled-eq')).toBe(true);
    expect(channels.has('fake:commented-arm')).toBe(false);
    expect(channels.has('fake:commented-eq')).toBe(false);
  });

  it('validates split-dispatch ("domain" => match action) arms in ipc_router.rs against IPC_INVOKE and handlers', () => {
    const sample = `
      fn dispatch_channel(domain: &str, action: &str) {
        match domain {
          "tab" => match action {
            "set-group" => self.handle_ipc_tab_groups(),
            "apply-boost" | "copy-clean-url" => self.handle_ipc_data(),
            "reopen-in-workspace" => self.handle_ipc_workspaces(),
            _ => self.handle_ipc_tabs(),
          },
          _ => {}
        }
      }
    `;
    expect(extractSplitRouterChannels(sample)).toEqual([
      'tab:apply-boost',
      'tab:copy-clean-url',
      'tab:reopen-in-workspace',
      'tab:set-group',
    ]);

    const routerSrc = fs.readFileSync(IPC_ROUTER_PATH, 'utf8');
    const splitChannels = extractSplitRouterChannels(routerSrc);
    expect(splitChannels.length).toBeGreaterThanOrEqual(5);
    expect(splitChannels).not.toContain('tab:reopen-in-workspace');

    const invokeSet = new Set<string>(Object.values(IPC_INVOKE));
    const handled = collectAllHandledRustChannels();
    for (const ch of splitChannels) {
      expect(invokeSet.has(ch), `Split-dispatch arm ${ch} missing from IPC_INVOKE`).toBe(true);
      expect(handled.has(ch), `Split-dispatch arm ${ch} missing Rust handler`).toBe(true);
    }
  });

  it('checks bidirectional TS <-> Rust IPC timeout exemption parity', () => {
    const tsSrc = fs.readFileSync(NATIVE_TRANSPORT_CORE_PATH, 'utf8');
    const rustSrc = fs.readFileSync(USER_EVENT_OPS_PATH, 'utf8');
    const tsExempt = extractTsZeroTimeoutExemptions(tsSrc);
    const rustExempt = extractRustTimeoutExemptions(rustSrc);

    expect(tsExempt.size).toBeGreaterThan(0);
    expect(rustExempt.size).toBeGreaterThan(0);

    const isCovered = (set: Set<string>, entry: string): boolean => {
      if (set.has(entry)) return true;
      const prefix = entry.split(':')[0];
      return Boolean(prefix && set.has(`${prefix}:*`));
    };

    const missingInRust = [...tsExempt].filter((entry) => !isCovered(rustExempt, entry));
    expect(missingInRust).toEqual([]);

    const undocumentedInTs = [...rustExempt].filter(
      (entry) =>
        !isCovered(tsExempt, entry) && !DOCUMENTED_RUST_ONLY_WATCHDOG_EXEMPTIONS.has(entry)
    );
    expect(undocumentedInTs).toEqual([]);

    // Ensure documented Rust-only watchdog exemptions have not silently gone stale
    const staleDocumented = [...DOCUMENTED_RUST_ONLY_WATCHDOG_EXEMPTIONS].filter(
      (entry) => !rustExempt.has(entry) || isCovered(tsExempt, entry)
    );
    expect(staleDocumented).toEqual([]);
  });

  it('ensures every IPC_INVOKE key is wired in nativeTransport and previewFallback exposes full AetherAPI method parity', () => {
    const nativeTransportSrc = readSourceOrDir(NATIVE_TRANSPORT_PATH);
    const invokeKeys = Object.keys(IPC_INVOKE) as Array<keyof typeof IPC_INVOKE>;
    const unwiredKeys = invokeKeys.filter(
      (key) =>
        !ALLOWED_NATIVE_TRANSPORT_INVOKE_ALIASES.has(key) &&
        !new RegExp(`IPC_INVOKE\\.${key}\\b`).test(nativeTransportSrc)
    );
    expect(unwiredKeys).toEqual([]);

    const nativeApi = createNativeRustAPI({ postMessage: () => {} }, {});
    const previewApi = createPreviewFallbackAPI();
    try {
      const nativeNamespaces = Object.keys(nativeApi).sort() as Array<keyof AetherAPI>;
      const previewNamespaces = Object.keys(previewApi).sort() as Array<keyof AetherAPI>;
      expect(previewNamespaces).toEqual(nativeNamespaces);

      for (const ns of nativeNamespaces) {
        const nativeObj = nativeApi[ns] as Record<string, unknown>;
        const previewObj = previewApi[ns] as Record<string, unknown>;
        const nativeMethods = Object.keys(nativeObj).sort();
        const previewMethods = Object.keys(previewObj).sort();
        expect(previewMethods, `Method parity mismatch in previewFallback.${String(ns)}`).toEqual(
          nativeMethods
        );
        for (const method of nativeMethods) {
          expect(typeof nativeObj[method], `nativeTransport.${String(ns)}.${method}`).toBe('function');
          expect(typeof previewObj[method], `previewFallback.${String(ns)}.${method}`).toBe('function');
        }
      }
    } finally {
      resetNativeTransportRefs();
    }
  });
});
