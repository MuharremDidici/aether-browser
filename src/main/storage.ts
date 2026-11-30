import fs from 'fs';
import path from 'path';
import crypto from 'crypto';
import type {
  Bookmark,
  BrowserSettings,
  HistoryEntry,
  SessionData,
  TabGroup,
  Workspace,
} from '../shared/types';
import {
  DEFAULT_SETTINGS,
  DEFAULT_SHIELD_CONFIG,
  DEFAULT_WORKSPACES,
  ECO_MODE_PRESETS,
  MAX_HISTORY_ENTRIES,
} from '../shared/constants';

/**
 * Crash-safe atomic JSON persistence layer for Aether Browser.
 * Writes to a temporary file and atomically renames into place.
 */
export class StorageManager {
  private readonly dataDir: string;
  private settings: BrowserSettings;
  private bookmarks: Bookmark[];
  private history: HistoryEntry[];
  private workspaces: Workspace[];
  private tabGroups: TabGroup[];
  private session: SessionData | null = null;
  private sessionSaveTimer: NodeJS.Timeout | null = null;

  constructor(dataDir: string) {
    this.dataDir = dataDir;
    this.ensureDir(this.dataDir);
    this.settings = this.loadSettings();
    this.bookmarks = this.readJson<Bookmark[]>('bookmarks.json', []);
    this.history = this.readJson<HistoryEntry[]>('history.json', []);
    this.workspaces = this.loadWorkspaces();
    this.tabGroups = this.readJson<TabGroup[]>('groups.json', []);
    this.session = this.readJson<SessionData | null>('session.json', null);
  }

  private ensureDir(dir: string): void {
    if (!fs.existsSync(dir)) {
      fs.mkdirSync(dir, { recursive: true });
    }
  }

  private filePath(name: string): string {
    return path.join(this.dataDir, name);
  }

  private readJson<T>(filename: string, fallback: T): T {
    const fullPath = this.filePath(filename);
    try {
      if (!fs.existsSync(fullPath)) return fallback;
      const raw = fs.readFileSync(fullPath, 'utf-8');
      return JSON.parse(raw) as T;
    } catch {
      return fallback;
    }
  }

  private writeJsonAtomic(filename: string, data: unknown): void {
    const fullPath = this.filePath(filename);
    const tmpPath = `${fullPath}.${process.pid}.${Date.now()}.tmp`;
    try {
      this.ensureDir(this.dataDir);
      const serialized = JSON.stringify(data, null, 2);
      fs.writeFileSync(tmpPath, serialized, 'utf-8');
      try {
        fs.renameSync(tmpPath, fullPath);
      } catch {
        // Windows fallback when target file is briefly locked
        fs.copyFileSync(tmpPath, fullPath);
        fs.unlinkSync(tmpPath);
      }
    } catch {
      try {
        if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath);
      } catch {
        // ignore cleanup error
      }
    }
  }

  private loadSettings(): BrowserSettings {
    const stored = this.readJson<Partial<BrowserSettings>>('settings.json', {});
    const ecoMode = stored.eco?.mode ?? DEFAULT_SETTINGS.eco.mode;
    return {
      ...DEFAULT_SETTINGS,
      ...stored,
      eco: {
        ...ECO_MODE_PRESETS[ecoMode],
        ...(stored.eco ?? {}),
      },
      shield: {
        ...DEFAULT_SHIELD_CONFIG,
        ...(stored.shield ?? {}),
      },
    };
  }

  private loadWorkspaces(): Workspace[] {
    const stored = this.readJson<Workspace[]>('workspaces.json', []);
    if (!Array.isArray(stored) || stored.length === 0) {
      return DEFAULT_WORKSPACES.map((ws) => ({ ...ws }));
    }
    return stored;
  }

  // --- Settings ---
  getSettings(): BrowserSettings {
    return structuredClone(this.settings);
  }

  updateSettings(patch: Partial<BrowserSettings>): BrowserSettings {
    this.settings = {
      ...this.settings,
      ...patch,
      eco: patch.eco
        ? { ...this.settings.eco, ...patch.eco }
        : this.settings.eco,
      shield: patch.shield
        ? { ...this.settings.shield, ...patch.shield }
        : this.settings.shield,
    };
    this.writeJsonAtomic('settings.json', this.settings);
    return this.getSettings();
  }

  // --- Bookmarks ---
  listBookmarks(): Bookmark[] {
    return [...this.bookmarks];
  }

  isBookmarked(url: string): boolean {
    return this.bookmarks.some((b) => b.url === url);
  }

  addBookmark(input: Omit<Bookmark, 'id' | 'createdAt'>): Bookmark {
    const existing = this.bookmarks.find((b) => b.url === input.url);
    if (existing) {
      existing.title = input.title || existing.title;
      existing.folder = input.folder || existing.folder;
      if (input.favicon) existing.favicon = input.favicon;
      this.writeJsonAtomic('bookmarks.json', this.bookmarks);
      return { ...existing };
    }
    const bookmark: Bookmark = {
      id: crypto.randomUUID(),
      title: input.title || input.url,
      url: input.url,
      favicon: input.favicon,
      folder: input.folder || 'Bookmarks Bar',
      createdAt: Date.now(),
    };
    this.bookmarks.unshift(bookmark);
    this.writeJsonAtomic('bookmarks.json', this.bookmarks);
    return { ...bookmark };
  }

  updateBookmark(
    id: string,
    patch: Partial<Pick<Bookmark, 'title' | 'url' | 'folder'>>,
  ): Bookmark | null {
    const target = this.bookmarks.find((b) => b.id === id);
    if (!target) return null;
    if (patch.title !== undefined) target.title = patch.title;
    if (patch.url !== undefined) target.url = patch.url;
    if (patch.folder !== undefined) target.folder = patch.folder;
    this.writeJsonAtomic('bookmarks.json', this.bookmarks);
    return { ...target };
  }

  removeBookmark(id: string): boolean {
    const before = this.bookmarks.length;
    this.bookmarks = this.bookmarks.filter((b) => b.id !== id);
    if (this.bookmarks.length !== before) {
      this.writeJsonAtomic('bookmarks.json', this.bookmarks);
      return true;
    }
    return false;
  }

  exportBookmarksHtml(): string {
    const escapeHtml = (str: string) =>
      str
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;');

    const byFolder = new Map<string, Bookmark[]>();
    for (const bm of this.bookmarks) {
      const folder = bm.folder || 'Bookmarks Bar';
      const list = byFolder.get(folder) ?? [];
      list.push(bm);
      byFolder.set(folder, list);
    }

    const lines: string[] = [
      '<!DOCTYPE NETSCAPE-Bookmark-file-1>',
      '<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">',
      '<TITLE>Aether Browser Bookmarks</TITLE>',
      '<H1>Bookmarks</H1>',
      '<DL><p>',
    ];

    for (const [folder, items] of byFolder.entries()) {
      lines.push(`  <DT><H3>${escapeHtml(folder)}</H3>`);
      lines.push('  <DL><p>');
      for (const item of items) {
        const addDate = Math.floor(item.createdAt / 1000);
        lines.push(
          `    <DT><A HREF="${escapeHtml(item.url)}" ADD_DATE="${addDate}">${escapeHtml(item.title)}</A>`,
        );
      }
      lines.push('  </DL><p>');
    }

    lines.push('</DL><p>');
    return lines.join('\n');
  }

  importBookmarksHtml(html: string): number {
    const anchorRegex = /<A\s+[^>]*HREF="([^"]+)"[^>]*>([^<]*)<\/A>/gi;
    let imported = 0;
    let match: RegExpExecArray | null;
    while ((match = anchorRegex.exec(html)) !== null) {
      const url = match[1]?.trim();
      const title = match[2]?.trim() || url;
      if (url && /^https?:\/\//i.test(url) && !this.isBookmarked(url)) {
        this.addBookmark({ url, title, folder: 'Imported' });
        imported++;
      }
    }
    return imported;
  }

  // --- History ---
  recordHistory(url: string, title: string, favicon?: string, workspaceId?: string): void {
    if (!url || url.startsWith('aether://') || url.startsWith('about:')) return;
    const now = Date.now();
    const existing = this.history.find((h) => h.url === url);
    if (existing) {
      existing.title = title || existing.title;
      if (favicon) existing.favicon = favicon;
      existing.visitCount += 1;
      existing.lastVisitedAt = now;
      this.history.sort((a, b) => b.lastVisitedAt - a.lastVisitedAt);
    } else {
      this.history.unshift({
        id: crypto.randomUUID(),
        url,
        title: title || url,
        favicon,
        visitCount: 1,
        lastVisitedAt: now,
        workspaceId,
      });
      if (this.history.length > MAX_HISTORY_ENTRIES) {
        this.history.length = MAX_HISTORY_ENTRIES;
      }
    }
    this.writeJsonAtomic('history.json', this.history);
  }

  queryHistory(search = '', limit = 100): HistoryEntry[] {
    const q = search.trim().toLowerCase();
    const filtered = q
      ? this.history.filter(
          (h) =>
            h.title.toLowerCase().includes(q) || h.url.toLowerCase().includes(q),
        )
      : this.history;
    return filtered.slice(0, Math.max(1, limit)).map((h) => ({ ...h }));
  }

  deleteHistoryEntry(id: string): boolean {
    const before = this.history.length;
    this.history = this.history.filter((h) => h.id !== id);
    if (this.history.length !== before) {
      this.writeJsonAtomic('history.json', this.history);
      return true;
    }
    return false;
  }

  clearHistory(range: 'hour' | 'day' | 'week' | 'all' = 'all'): void {
    if (range === 'all') {
      this.history = [];
    } else {
      const durations: Record<'hour' | 'day' | 'week', number> = {
        hour: 60 * 60 * 1000,
        day: 24 * 60 * 60 * 1000,
        week: 7 * 24 * 60 * 60 * 1000,
      };
      const cutoff = Date.now() - durations[range];
      this.history = this.history.filter((h) => h.lastVisitedAt < cutoff);
    }
    this.writeJsonAtomic('history.json', this.history);
  }

  // --- Workspaces & Tab Groups ---
  getWorkspaces(): Workspace[] {
    return this.workspaces.map((w) => ({ ...w }));
  }

  saveWorkspaces(workspaces: Workspace[]): void {
    this.workspaces = workspaces.map((w) => ({ ...w }));
    this.writeJsonAtomic('workspaces.json', this.workspaces);
  }

  getTabGroups(): TabGroup[] {
    return this.tabGroups.map((g) => ({ ...g }));
  }

  saveTabGroups(groups: TabGroup[]): void {
    this.tabGroups = groups.map((g) => ({ ...g }));
    this.writeJsonAtomic('groups.json', this.tabGroups);
  }

  // --- Session Persistence ---
  getSession(): SessionData | null {
    return this.session ? structuredClone(this.session) : null;
  }

  scheduleSessionSave(session: SessionData, delayMs = 1500): void {
    this.session = structuredClone(session);
    if (this.sessionSaveTimer) clearTimeout(this.sessionSaveTimer);
    this.sessionSaveTimer = setTimeout(() => {
      this.flushSession();
    }, delayMs);
  }

  flushSession(session?: SessionData): void {
    if (this.sessionSaveTimer) {
      clearTimeout(this.sessionSaveTimer);
      this.sessionSaveTimer = null;
    }
    if (session) {
      this.session = structuredClone(session);
    }
    if (this.session) {
      this.writeJsonAtomic('session.json', this.session);
    }
  }
}
