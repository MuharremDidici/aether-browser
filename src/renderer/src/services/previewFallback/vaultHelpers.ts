import type { PasswordGenOptions, VaultEntryCategory } from '@shared/security-types';
import { normalizeForgetfulDomain } from './state';

const PASSPHRASE_WORDS = [
  'amber', 'anchor', 'apple', 'arch', 'atlas', 'autumn', 'bamboo', 'beacon',
  'birch', 'breeze', 'bridge', 'brook', 'canyon', 'cedar', 'cinder', 'cloud',
  'clover', 'cobalt', 'comet', 'coral', 'crane', 'creek', 'crest', 'crystal',
  'delta', 'drift', 'dune', 'echo', 'ember', 'falcon', 'fern', 'fjord',
  'flint', 'flora', 'forest', 'frost', 'galaxy', 'garden', 'glacier', 'grain',
  'grove', 'harbor', 'haven', 'hazel', 'horizon', 'island', 'ivory', 'jasper',
  'jungle', 'kernel', 'lagoon', 'lantern', 'larch', 'laurel', 'lemon', 'linden',
  'lotus', 'lunar', 'maple', 'marble', 'meadow', 'meteor', 'mint', 'nebula',
  'nectar', 'nova', 'oasis', 'ocean', 'olive', 'onyx', 'opal', 'orbit',
  'orchid', 'otter', 'pebble', 'pepper', 'pine', 'planet', 'plume', 'prism',
  'quartz', 'radar', 'raven', 'ridge', 'ripple', 'river', 'robin', 'saffron',
  'sage', 'saturn', 'shadow', 'sierra', 'silver', 'spruce', 'summit', 'timber',
  'topaz', 'tulip', 'valley', 'velvet', 'violet', 'willow', 'winter', 'zephyr',
] as const;

const RECOVERY_ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';

export function generatePreviewRecoveryKey(): string {
  const bytes = new Uint32Array(16);
  crypto.getRandomValues(bytes);
  let raw = '';
  for (let i = 0; i < 16; i++) {
    raw += RECOVERY_ALPHABET[(bytes[i] ?? 0) % RECOVERY_ALPHABET.length] ?? 'A';
  }
  return `AETH-${raw.slice(0, 4)}-${raw.slice(4, 8)}-${raw.slice(8, 12)}-${raw.slice(12, 16)}`;
}

export function normalizeRecoveryKey(raw: string): string {
  return raw.trim().toUpperCase().replace(/[^A-Z0-9]/g, '');
}

export function normalizeTags(tags: unknown): string[] | undefined {
  const rawList = Array.isArray(tags)
    ? tags
    : typeof tags === 'string'
      ? tags.split(/[,;]/)
      : [];
  const seen = new Set<string>();
  const normalized: string[] = [];
  for (const item of rawList) {
    if (typeof item !== 'string') continue;
    const trimmed = item.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    normalized.push(trimmed);
  }
  return normalized.length > 0 ? normalized : undefined;
}

export function normalizeCategory(value: unknown): VaultEntryCategory {
  return typeof value === 'string' && value.trim().toLowerCase() === 'note' ? 'note' : 'login';
}

export function createPasswordString(length = 20, options?: PasswordGenOptions): string {
  if (options?.mode === 'passphrase') {
    const wordCount = Math.max(3, Math.min(12, Math.round(options.wordCount ?? 4)));
    const separator = options.separator ?? '-';
    const capitalize = options.capitalize ?? true;
    const arr = new Uint32Array(wordCount + (options.includeNumber ? 1 : 0));
    crypto.getRandomValues(arr);
    const words: string[] = [];
    for (let i = 0; i < wordCount; i++) {
      const pick = PASSPHRASE_WORDS[(arr[i] ?? 0) % PASSPHRASE_WORDS.length] ?? 'amber';
      words.push(capitalize ? pick.charAt(0).toUpperCase() + pick.slice(1) : pick);
    }
    if (options.includeNumber && words.length > 0) {
      const digit = String((arr[wordCount] ?? 0) % 10);
      const lastIdx = words.length - 1;
      words[lastIdx] = `${words[lastIdx] ?? ''}${digit}`;
    }
    return words.join(separator);
  }

  const safeLen = Number.isFinite(length) ? Math.max(4, Math.min(128, Math.round(length))) : 20;
  const excludeAmbiguous = options?.excludeAmbiguous !== false;
  const lower =
    options?.lowercase === false
      ? ''
      : excludeAmbiguous
        ? 'abcdefghijkmnopqrstuvwxyz'
        : 'abcdefghijklmnopqrstuvwxyz';
  const upper =
    options?.uppercase === false
      ? ''
      : excludeAmbiguous
        ? 'ABCDEFGHJKLMNPQRSTUVWXYZ'
        : 'ABCDEFGHIJKLMNOPQRSTUVWXYZ';
  const nums = options?.numbers === false ? '' : excludeAmbiguous ? '23456789' : '0123456789';
  const syms = options?.symbols === false ? '' : '!@#$%^&*()-_=+[]{}';
  const pool = lower + upper + nums + syms || 'abcdefghijkmnopqrstuvwxyz';
  let out = '';
  const arr = new Uint32Array(safeLen);
  crypto.getRandomValues(arr);
  for (let i = 0; i < safeLen; i++) {
    out += pool[(arr[i] ?? 0) % pool.length] ?? 'a';
  }
  return out;
}

export function escapeCsvCell(value: string): string {
  if (/[",\r\n]/.test(value)) {
    return `"${value.replace(/"/g, '""')}"`;
  }
  return value;
}

function parseCsvRows(input: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let inQuotes = false;

  for (let i = 0; i < input.length; i++) {
    const ch = input[i] ?? '';
    if (inQuotes) {
      if (ch === '"') {
        if (input[i + 1] === '"') {
          field += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        field += ch;
      }
      continue;
    }

    if (ch === '"') {
      inQuotes = true;
    } else if (ch === ',') {
      row.push(field);
      field = '';
    } else if (ch === '\r') {
      if (input[i + 1] === '\n') i++;
      row.push(field);
      field = '';
      if (row.some((cell) => cell.length > 0)) rows.push(row);
      row = [];
    } else if (ch === '\n') {
      row.push(field);
      field = '';
      if (row.some((cell) => cell.length > 0)) rows.push(row);
      row = [];
    } else {
      field += ch;
    }
  }

  row.push(field);
  if (row.some((cell) => cell.length > 0)) rows.push(row);
  return rows;
}

export interface ParsedImportItem {
  title: string;
  origin: string;
  username: string;
  password: string;
  notes?: string;
  totpSecret?: string;
  favorite?: boolean;
  tags?: string[];
  category: VaultEntryCategory;
}

function parseTruthyFlag(value: unknown): boolean {
  if (typeof value === 'boolean') return value;
  if (typeof value === 'number') return value !== 0;
  if (typeof value === 'string') {
    const norm = value.trim().toLowerCase();
    return norm === 'true' || norm === '1' || norm === 'yes';
  }
  return false;
}

function parseImportRecord(raw: unknown): ParsedImportItem | null {
  if (!raw || typeof raw !== 'object') return null;
  const rec = raw as Record<string, unknown>;
  const login =
    rec.login && typeof rec.login === 'object' ? (rec.login as Record<string, unknown>) : undefined;
  const uris = Array.isArray(rec.uris)
    ? rec.uris
    : Array.isArray(login?.uris)
      ? (login.uris as unknown[])
      : undefined;
  const firstUri =
    uris && uris[0] && typeof uris[0] === 'object'
      ? (uris[0] as Record<string, unknown>).uri
      : undefined;

  const originVal = rec.origin ?? rec.url ?? rec.uri ?? firstUri ?? '';
  const origin = typeof originVal === 'string' ? originVal.trim() : '';
  const usernameVal = rec.username ?? rec.user ?? login?.username ?? '';
  const username = typeof usernameVal === 'string' ? usernameVal.trim() : '';
  const passwordVal = rec.password ?? login?.password ?? '';
  const password = typeof passwordVal === 'string' ? passwordVal : '';
  const notesVal = rec.notes ?? rec.note;
  const notes = typeof notesVal === 'string' && notesVal.trim() ? notesVal : undefined;
  const totpVal = rec.totpSecret ?? rec.totp ?? login?.totp;
  const totpSecret = typeof totpVal === 'string' && totpVal.trim() ? totpVal.trim() : undefined;
  const category = normalizeCategory(rec.category ?? rec.type);
  const titleVal = rec.title ?? rec.name;
  const rawTitle = typeof titleVal === 'string' ? titleVal.trim() : '';
  const title = rawTitle || (origin ? normalizeForgetfulDomain(origin) || origin : 'Untitled');
  const favorite = parseTruthyFlag(rec.favorite);
  const tags = normalizeTags(rec.tags);

  if (category === 'note') {
    if (!rawTitle && !notes) return null;
  } else if (!origin && !password) {
    return null;
  }

  return {
    title,
    origin,
    username,
    password,
    ...(notes !== undefined ? { notes } : {}),
    ...(totpSecret !== undefined ? { totpSecret } : {}),
    ...(favorite ? { favorite: true } : {}),
    ...(tags ? { tags } : {}),
    category,
  };
}

export function parseImportItems(rawContent: string): ParsedImportItem[] {
  const cleaned = rawContent.replace(/^\uFEFF/, '').trim();
  if (!cleaned) {
    throw new Error('Empty import content');
  }

  if (cleaned.startsWith('[') || cleaned.startsWith('{')) {
    const parsed: unknown = JSON.parse(cleaned);
    let list: unknown[] | null = null;
    if (Array.isArray(parsed)) {
      list = parsed;
    } else if (parsed && typeof parsed === 'object') {
      const obj = parsed as Record<string, unknown>;
      for (const key of ['entries', 'items', 'passwords', 'logins']) {
        if (Array.isArray(obj[key])) {
          list = obj[key] as unknown[];
          break;
        }
      }
    }
    if (!list) {
      throw new Error('Invalid JSON import structure');
    }
    const items: ParsedImportItem[] = [];
    for (const raw of list) {
      const item = parseImportRecord(raw);
      if (item) items.push(item);
    }
    return items;
  }

  const rows = parseCsvRows(cleaned);
  if (rows.length < 2) return [];
  const header = (rows[0] ?? []).map((h) => h.trim().toLowerCase().replace(/[\s_-]+/g, ''));

  const pickIndex = (aliases: string[]): number =>
    header.findIndex((col) => aliases.includes(col));

  const titleIdx = pickIndex(['title', 'name']);
  const originIdx = pickIndex(['url', 'origin', 'uri', 'loginuri', 'website']);
  const userIdx = pickIndex(['username', 'user', 'loginusername', 'email']);
  const passIdx = pickIndex(['password', 'loginpassword', 'pass']);
  const noteIdx = pickIndex(['notes', 'note']);
  const totpIdx = pickIndex(['totp', 'totpsecret', 'logintotp']);
  const favIdx = pickIndex(['favorite', 'fav']);
  const tagsIdx = pickIndex(['tags', 'tag']);
  const catIdx = pickIndex(['category', 'type']);

  if (originIdx === -1 && passIdx === -1 && noteIdx === -1 && titleIdx === -1) {
    throw new Error('Unrecognized CSV headers');
  }

  const items: ParsedImportItem[] = [];
  for (let i = 1; i < rows.length; i++) {
    const row = rows[i] ?? [];
    const get = (idx: number): string => (idx >= 0 ? (row[idx] ?? '') : '');
    const item = parseImportRecord({
      title: get(titleIdx),
      origin: get(originIdx),
      username: get(userIdx),
      password: get(passIdx),
      notes: get(noteIdx),
      totpSecret: get(totpIdx),
      favorite: get(favIdx),
      tags: get(tagsIdx),
      category: get(catIdx),
    });
    if (item) items.push(item);
  }
  return items;
}

export function entryDedupeKey(entry: {
  category?: VaultEntryCategory;
  origin: string;
  username: string;
  password: string;
  title: string;
  notes?: string;
}): string {
  if (entry.category === 'note') {
    return `note\0${entry.title.trim().toLowerCase()}\0${(entry.notes ?? '').trim()}`;
  }
  const host = normalizeForgetfulDomain(entry.origin) || entry.origin.trim().toLowerCase();
  return `login\0${host}\0${entry.username.trim().toLowerCase()}\0${entry.password}`;
}
