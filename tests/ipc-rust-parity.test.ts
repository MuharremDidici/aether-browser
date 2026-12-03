import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { IPC_INVOKE } from '../src/shared/ipc';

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
 * Strips trailing `#[cfg(test)] mod ...` blocks and line comments from Rust source,
 * then extracts all IPC channel strings handled via `match channel` /
 * `match msg.channel.as_str()` arms or `channel == "..."` / `msg.channel == "..."`.
 */
function extractHandledRustChannels(source: string): Set<string> {
  const testModMatch = source.match(/#\[cfg\(test\)\]\s*mod\s+[a-zA-Z0-9_]+\s*\{/);
  const prodSource =
    testModMatch && testModMatch.index !== undefined
      ? source.slice(0, testModMatch.index)
      : source;

  const withoutLineComments = prodSource.replace(/\/\/.*$/gm, '');
  const handled = new Set<string>();

  // 1. Match arm patterns: `"chan:name" =>` or `"chan:a" | "chan:b" =>`
  const armPattern = /"([a-z][a-z0-9-]*:[a-z0-9-]+)"\s*(?=\||=>)/g;
  for (const match of withoutLineComments.matchAll(armPattern)) {
    handled.add(match[1]);
  }

  // 2. Direct equality checks: `msg.channel == "chan:name"` or `channel == "chan:name"`
  const eqPattern = /\b(?:msg\.)?channel\s*==\s*"([a-z][a-z0-9-]*:[a-z0-9-]+)"/g;
  for (const match of withoutLineComments.matchAll(eqPattern)) {
    handled.add(match[1]);
  }

  return handled;
}

function collectAllHandledRustChannels(): Map<string, string[]> {
  const channelFiles = new Map<string, string[]>();
  const rustFiles = listRustFiles(BROWSER_RUST_DIR);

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

  it('has unique non-empty IPC_INVOKE channel strings across all domains', () => {
    const values = Object.values(IPC_INVOKE);
    for (const ch of values) {
      expect(ch).toMatch(/^[a-z][a-z0-9-]*:[a-z0-9-]+$/);
    }
    expect(new Set(values).size).toBe(values.length);
  });
});
