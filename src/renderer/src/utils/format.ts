export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatMB(mb: number): string {
  if (!Number.isFinite(mb) || mb <= 0) return '0 MB';
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  return `${Math.round(mb)} MB`;
}

export function formatKB(kb: number): string {
  if (!Number.isFinite(kb) || kb <= 0) return '0 MB';
  return formatMB(kb / 1024);
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return '0 B/s';
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatCountdown(seconds: number): string {
  const safe = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  const m = Math.floor(safe / 60);
  const s = safe % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export interface RelativeTimeLabels {
  justNow: string;
  minutesAgo: (count: number) => string;
  hoursAgo: (count: number) => string;
}

export function formatRelativeTime(timestamp: number, labels?: RelativeTimeLabels): string {
  const diff = Date.now() - timestamp;
  if (diff < 60_000) return labels?.justNow ?? 'Just now';
  if (diff < 3_600_000) {
    const mins = Math.floor(diff / 60_000);
    return labels ? labels.minutesAgo(mins) : `${mins}m ago`;
  }
  if (diff < 86_400_000) {
    const hours = Math.floor(diff / 3_600_000);
    return labels ? labels.hoursAgo(hours) : `${hours}h ago`;
  }
  return new Date(timestamp).toLocaleDateString();
}

export function getHostname(url: string): string {
  if (!url) return '';
  if (url.startsWith('aether://')) return url;
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}

export function isInternalUrl(url: string): boolean {
  return typeof url === 'string' && url.startsWith('aether://');
}

/**
 * Safe, sandboxed arithmetic evaluator for Omnibox inline calculator (e.g. `= (128 * 4) / 16`).
 * Accepts only digits, decimals, parentheses, whitespace, and + - * / % ^ operators.
 */
export function evaluateSafeMath(raw: string): string | null {
  const expr = raw.trim().replace(/^=\s*/, '');
  if (!expr || expr.length > 80) return null;
  if (!/^[0-9+\-*/().%\s^]+$/.test(expr)) return null;
  if (!/[0-9]/.test(expr)) return null;

  try {
    const tokens = tokenizeMath(expr);
    if (!tokens || tokens.length === 0) return null;
    const state = { pos: 0 };
    const result = parseAddSub(tokens, state);
    if (state.pos !== tokens.length || !Number.isFinite(result)) return null;
    const rounded = Math.round(result * 1e10) / 1e10;
    return String(rounded);
  } catch {
    return null;
  }
}

type MathToken = { type: 'num'; val: number } | { type: 'op'; val: string };

function tokenizeMath(expr: string): MathToken[] | null {
  const tokens: MathToken[] = [];
  let i = 0;
  while (i < expr.length) {
    const ch = expr[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (/[0-9.]/.test(ch)) {
      let numStr = '';
      while (i < expr.length && /[0-9.]/.test(expr[i])) {
        numStr += expr[i++];
      }
      const val = Number(numStr);
      if (Number.isNaN(val)) return null;
      tokens.push({ type: 'num', val });
      continue;
    }
    if ('+-*/%^()'.includes(ch)) {
      tokens.push({ type: 'op', val: ch });
      i++;
      continue;
    }
    return null;
  }
  return tokens;
}

function parseAddSub(tokens: MathToken[], s: { pos: number }): number {
  let left = parseMulDiv(tokens, s);
  while (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t.type === 'op' && (t.val === '+' || t.val === '-')) {
      s.pos++;
      const right = parseMulDiv(tokens, s);
      left = t.val === '+' ? left + right : left - right;
    } else {
      break;
    }
  }
  return left;
}

function parseMulDiv(tokens: MathToken[], s: { pos: number }): number {
  let left = parsePow(tokens, s);
  while (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t.type === 'op' && (t.val === '*' || t.val === '/' || t.val === '%')) {
      s.pos++;
      const right = parsePow(tokens, s);
      if (t.val === '*') left *= right;
      else if (t.val === '/') {
        if (right === 0) throw new Error('div0');
        left /= right;
      } else left %= right;
    } else {
      break;
    }
  }
  return left;
}

function parsePow(tokens: MathToken[], s: { pos: number }): number {
  let base = parseUnary(tokens, s);
  if (s.pos < tokens.length) {
    const t = tokens[s.pos];
    if (t.type === 'op' && t.val === '^') {
      s.pos++;
      const exp = parsePow(tokens, s);
      base = Math.pow(base, exp);
    }
  }
  return base;
}

function parseUnary(tokens: MathToken[], s: { pos: number }): number {
  const t = tokens[s.pos];
  if (t && t.type === 'op' && (t.val === '+' || t.val === '-')) {
    s.pos++;
    const val = parseUnary(tokens, s);
    return t.val === '-' ? -val : val;
  }
  return parsePrimary(tokens, s);
}

function parsePrimary(tokens: MathToken[], s: { pos: number }): number {
  const t = tokens[s.pos];
  if (!t) throw new Error('eof');
  if (t.type === 'num') {
    s.pos++;
    return t.val;
  }
  if (t.type === 'op' && t.val === '(') {
    s.pos++;
    const val = parseAddSub(tokens, s);
    const close = tokens[s.pos];
    if (!close || close.type !== 'op' || close.val !== ')') throw new Error('paren');
    s.pos++;
    return val;
  }
  throw new Error('unexpected');
}

export function fuzzyMatch(query: string, text: string): number {
  const q = query.trim().toLowerCase();
  const t = text.toLowerCase();
  if (!q) return 1;
  if (t === q) return 100;
  if (t.startsWith(q)) return 85;
  const idx = t.indexOf(q);
  if (idx !== -1) return 70 - Math.min(idx, 30);

  let qi = 0;
  let score = 0;
  for (let ti = 0; ti < t.length && qi < q.length; ti++) {
    if (t[ti] === q[qi]) {
      qi++;
      score += 5;
    }
  }
  return qi === q.length ? score : 0;
}
