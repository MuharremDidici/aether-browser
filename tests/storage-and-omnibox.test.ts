import * as fs from 'node:fs/promises';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';

vi.mock('electron', () => ({
  app: { getPath: () => '', isPackaged: false },
  BrowserWindow: class {},
  dialog: {},
  session: {},
  WebContentsView: class {},
}));

import { StorageManager } from '../src/main/storage';
import { evaluateSafeMath, resolveOmniboxInput } from '../src/main/tab-manager';

describe('StorageManager (atomic JSON persistence)', () => {
  let tempDir: string;
  let storage: StorageManager;

  beforeEach(async () => {
    tempDir = await fs.mkdtemp(path.join(os.tmpdir(), 'aether-storage-test-'));
    storage = new StorageManager(tempDir);
  });

  afterEach(async () => {
    await fs.rm(tempDir, { recursive: true, force: true });
  });

  it('persists and reloads settings cleanly across instances', () => {
    const updated = storage.updateSettings({
      theme: 'midnight',
      tabLayout: 'vertical',
      eco: { ...storage.getSettings().eco, mode: 'ultra-eco', hibernateAfterMinutes: 2 },
    });
    expect(updated.theme).toBe('midnight');
    expect(updated.tabLayout).toBe('vertical');

    const reloaded = new StorageManager(tempDir);
    expect(reloaded.getSettings().theme).toBe('midnight');
    expect(reloaded.getSettings().tabLayout).toBe('vertical');
    expect(reloaded.getSettings().eco.mode).toBe('ultra-eco');
    expect(reloaded.getSettings().eco.hibernateAfterMinutes).toBe(2);
  });

  it('supports bookmarks CRUD and Netscape HTML export/import roundtrip', () => {
    const b1 = storage.addBookmark({
      title: 'Electron Docs',
      url: 'https://www.electronjs.org/docs/latest',
      folder: 'Dev',
    });
    const b2 = storage.addBookmark({
      title: 'MDN Web Docs',
      url: 'https://developer.mozilla.org/',
      folder: 'Bookmarks Bar',
    });

    expect(storage.isBookmarked('https://www.electronjs.org/docs/latest')).toBe(true);
    expect(storage.listBookmarks()).toHaveLength(2);

    const updated = storage.updateBookmark(b1.id, { title: 'Electron Documentation' });
    expect(updated?.title).toBe('Electron Documentation');

    const html = storage.exportBookmarksHtml();
    expect(html).toContain('<!DOCTYPE NETSCAPE-Bookmark-file-1>');
    expect(html).toContain('https://www.electronjs.org/docs/latest');
    expect(html).toContain('Electron Documentation');
    expect(html).toContain('https://developer.mozilla.org/');

    // Import into a fresh StorageManager instance
    const importDir = path.join(tempDir, 'imported');
    const targetStorage = new StorageManager(importDir);
    const count = targetStorage.importBookmarksHtml(html);
    expect(count).toBe(2);
    expect(targetStorage.isBookmarked('https://www.electronjs.org/docs/latest')).toBe(true);
    expect(targetStorage.isBookmarked('https://developer.mozilla.org/')).toBe(true);

    // Re-importing same HTML should skip duplicates
    expect(targetStorage.importBookmarksHtml(html)).toBe(0);

    // Remove bookmark
    expect(storage.removeBookmark(b2.id)).toBe(true);
    expect(storage.listBookmarks()).toHaveLength(1);
  });

  it('records, searches, deletes, and clears history by time range', async () => {
    storage.recordHistory('https://github.com/aether', 'Aether Repo', undefined, 'ws-default');
    storage.recordHistory('https://github.com/aether', 'Aether Repo Updated', undefined, 'ws-default');
    storage.recordHistory('https://news.ycombinator.com', 'Hacker News', undefined, 'ws-default');
    // Internal pages must not be recorded
    storage.recordHistory('aether://newtab', 'New Tab');
    storage.recordHistory('about:blank', 'Blank');

    const all = storage.queryHistory('', 50);
    expect(all).toHaveLength(2);
    const gh = all.find((h) => h.url === 'https://github.com/aether');
    expect(gh?.visitCount).toBe(2);
    expect(gh?.title).toBe('Aether Repo Updated');

    const search = storage.queryHistory('hacker', 10);
    expect(search).toHaveLength(1);
    expect(search[0].url).toBe('https://news.ycombinator.com');

    // Inject an older history entry (> 2 hours ago) on disk to test time-range clearing
    const histPath = path.join(tempDir, 'history.json');
    const diskEntries = JSON.parse(await fs.readFile(histPath, 'utf8'));
    diskEntries.push({
      id: 'old-entry',
      url: 'https://old.example.com',
      title: 'Old Entry',
      visitCount: 1,
      lastVisitedAt: Date.now() - 3 * 60 * 60 * 1000, // 3 hours ago
    });
    await fs.writeFile(histPath, JSON.stringify(diskEntries), 'utf8');

    const reloaded = new StorageManager(tempDir);
    expect(reloaded.queryHistory('', 50)).toHaveLength(3);

    // Clear last hour -> only the 3-hour-old entry remains
    reloaded.clearHistory('hour');
    const remaining = reloaded.queryHistory('', 50);
    expect(remaining).toHaveLength(1);
    expect(remaining[0].id).toBe('old-entry');

    // Clear all
    reloaded.clearHistory('all');
    expect(reloaded.queryHistory('', 50)).toHaveLength(0);
  });

  it('persists workspaces and tab groups across reloads', () => {
    const workspaces = [
      ...storage.getWorkspaces(),
      {
        id: 'ws-research',
        name: 'Research',
        icon: 'book',
        color: 'cyan' as const,
        partition: 'persist:ws-research',
        isPrivate: false,
      },
    ];
    storage.saveWorkspaces(workspaces);

    const groups = [
      {
        id: 'grp-1',
        name: 'Security Docs',
        color: 'emerald' as const,
        collapsed: false,
        workspaceId: 'ws-default',
      },
    ];
    storage.saveTabGroups(groups);

    const reloaded = new StorageManager(tempDir);
    expect(reloaded.getWorkspaces().some((w) => w.id === 'ws-research')).toBe(true);
    expect(reloaded.getTabGroups()).toEqual(groups);
  });
});

describe('Omnibox resolution & safe math evaluator', () => {
  it('resolves explicit URLs, bare domains, localhost, bangs, and search queries', () => {
    expect(resolveOmniboxInput('')).toBe('aether://newtab');
    expect(resolveOmniboxInput('aether://newtab')).toBe('aether://newtab');
    expect(resolveOmniboxInput('https://example.com/path')).toBe('https://example.com/path');
    expect(resolveOmniboxInput('github.com/electron/electron')).toBe('https://github.com/electron/electron');
    expect(resolveOmniboxInput('localhost:3000/api')).toBe('http://localhost:3000/api');
    expect(resolveOmniboxInput('127.0.0.1:8080')).toBe('http://127.0.0.1:8080');

    // Bang shortcuts
    expect(resolveOmniboxInput('!g electron security')).toBe(
      'https://www.google.com/search?q=electron%20security',
    );
    expect(resolveOmniboxInput('!gh vitest')).toBe('https://github.com/search?q=vitest');
    expect(resolveOmniboxInput('!yt lofi beats')).toBe(
      'https://www.youtube.com/results?search_query=lofi%20beats',
    );

    // Search fallback
    expect(resolveOmniboxInput('best low cpu browser', 'duckduckgo')).toBe(
      'https://duckduckgo.com/?q=best%20low%20cpu%20browser',
    );
    expect(resolveOmniboxInput('best low cpu browser', 'google')).toBe(
      'https://www.google.com/search?q=best%20low%20cpu%20browser',
    );
  });

  it('evaluates valid arithmetic safely and rejects code injection / invalid inputs', () => {
    expect(evaluateSafeMath('2 + 2')).toBe('4');
    expect(evaluateSafeMath('(10 + 5) * 3 - 4 / 2')).toBe('43');
    expect(evaluateSafeMath('2 ^ 10')).toBe('1024');
    expect(evaluateSafeMath('17 % 5')).toBe('2');
    expect(evaluateSafeMath('-5 + 12.5')).toBe('7.5');

    // Division by zero & malformed expressions return null
    expect(evaluateSafeMath('10 / 0')).toBeNull();
    expect(evaluateSafeMath('42')).toBeNull();
    expect(evaluateSafeMath('(2 + 3')).toBeNull();

    // Code injection attempts MUST be rejected safely
    expect(evaluateSafeMath('process.exit(1)')).toBeNull();
    expect(evaluateSafeMath('require("fs").readFileSync("/etc/passwd")')).toBeNull();
    expect(evaluateSafeMath('(() => 1 + 1)()')).toBeNull();
    expect(evaluateSafeMath('constructor.constructor("return process")()')).toBeNull();
    expect(evaluateSafeMath('1 + alert(1)')).toBeNull();
  });
});
