import type { SiteBoostConfig } from '@shared/types';

export const DEFAULT_BOOST_CONFIG: SiteBoostConfig = {
  enabled: true,
  forceDark: false,
  fontScale: 100,
  sepiaTint: false,
  grayscale: false,
  hideImages: false,
  readerTint: 'none',
  customCss: '',
};

const MIN_BOOST_FONT_SCALE = 50;
const MAX_BOOST_FONT_SCALE = 300;

function clampFontScale(raw: unknown): number {
  if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) {
    return DEFAULT_BOOST_CONFIG.fontScale;
  }
  const pct = raw <= 4 ? Math.round(raw * 100) : Math.round(raw);
  return Math.min(MAX_BOOST_FONT_SCALE, Math.max(MIN_BOOST_FONT_SCALE, pct));
}

const MAX_BOOST_CSS_SANITIZE_PASSES = 32;

function stripCssControlChars(raw: string): string {
  let out = '';
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    if (code === 0x0c) {
      out += '\n';
    } else if (code === 0xe000 || code === 0xe001 || code === 0x7f) {
      continue;
    } else if (code >= 0x20 || code === 0x0a || code === 0x0d || code === 0x09) {
      out += raw[i]!;
    }
  }
  return out;
}

function decodeCssEscapes(input: string): string {
  let out = '';
  let i = 0;
  while (i < input.length) {
    const ch = input[i]!;
    if (ch !== '\\') {
      out += ch;
      i += 1;
      continue;
    }
    if (i + 1 >= input.length) {
      break;
    }
    const nextCh = input[i + 1]!;
    if (nextCh === '\n' || nextCh === '\r' || nextCh === '\f') {
      i += nextCh === '\r' && input[i + 2] === '\n' ? 3 : 2;
      continue;
    }
    if (/[0-9a-fA-F]/.test(nextCh)) {
      let end = i + 1;
      let hex = '';
      while (end < input.length && hex.length < 6 && /[0-9a-fA-F]/.test(input[end]!)) {
        hex += input[end]!;
        end += 1;
      }
      const ws = input[end];
      if (ws === ' ' || ws === '\t' || ws === '\n' || ws === '\r' || ws === '\f') {
        end += ws === '\r' && input[end + 1] === '\n' ? 2 : 1;
      }
      const cp = Number.parseInt(hex, 16);
      out +=
        !Number.isFinite(cp) || cp <= 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)
          ? '\ufffd'
          : String.fromCodePoint(cp);
      i = end;
      continue;
    }
    out += nextCh;
    i += 2;
  }
  return out;
}

/**
 * Advances past a quoted CSS string starting at `start` (`"` or `'`), respecting `\` escapes
 * and terminating at unescaped newlines (`\n`, `\r`, `\f`, CSS `<bad-string-token>`).
 */
function findQuotedStringEnd(input: string, start: number): number {
  const quote = input[start];
  let i = start + 1;
  while (i < input.length) {
    const ch = input[i]!;
    if (ch === '\\') {
      if (i + 1 >= input.length) return input.length;
      if (input[i + 1] === '\r' && input[i + 2] === '\n') {
        i += 3;
        continue;
      }
      const cp = input.codePointAt(i + 1);
      i += cp !== undefined && cp > 0xffff ? 3 : 2;
      continue;
    }
    if (ch === quote || ch === '\n' || ch === '\r' || ch === '\f') {
      return i + 1;
    }
    i += 1;
  }
  return input.length;
}

function isProtectedContentPropertyPrefix(emitted: string): boolean {
  return /(?:^|[{};\s])content\s*:\s*$/i.test(emitted);
}

const ALLOWED_RASTER_DATA_IMAGE_RE = /^data:image\/(?:png|jpeg|webp|gif)[;,]/i;

function isSafeDataImageUri(compactLower: string): boolean {
  return ALLOWED_RASTER_DATA_IMAGE_RE.test(compactLower);
}

function isBlockedCssUrlTarget(rawInner: string): boolean {
  const trimmed = rawInner.trim();
  let unquoted = trimmed;
  if (trimmed.length > 0 && (trimmed[0] === '"' || trimmed[0] === "'")) {
    const q = trimmed[0];
    unquoted = trimmed.endsWith(q) && trimmed.length >= 2 ? trimmed.slice(1, -1) : trimmed.slice(1);
  }
  const decoded = decodeCssEscapes(unquoted);
  const compact = decoded
    .trim()
    .replace(/[\u0000-\u0020\u007f]+/g, '')
    .replace(/\\/g, '/')
    .toLowerCase();
  if (compact.startsWith('data:')) {
    return !isSafeDataImageUri(compact);
  }
  if (compact.startsWith('//')) {
    return true;
  }
  const beforeDelim = compact.split(/[/?#]/)[0] ?? compact;
  return beforeDelim.includes(':');
}

function findMatchingParenEnd(input: string, openParen: number): number {
  let depth = 1;
  let cursor = openParen + 1;
  while (cursor < input.length && depth > 0) {
    const ch = input[cursor]!;
    if (ch === '"' || ch === "'") {
      cursor = findQuotedStringEnd(input, cursor);
      continue;
    }
    if (ch === '(') {
      depth += 1;
    } else if (ch === ')') {
      depth -= 1;
      if (depth === 0) break;
    }
    cursor += 1;
  }
  return cursor;
}

function isCssIdentStart(input: string, pos: number): boolean {
  if (pos === 0) return true;
  const prev = input[pos - 1]!;
  return !/[a-zA-Z0-9_-]/.test(prev);
}

function imageSetContainsDangerousSource(inner: string): boolean {
  const lower = inner.toLowerCase();
  let i = 0;
  while (i < inner.length) {
    const ch = inner[i]!;
    if (ch === '"' || ch === "'") {
      const end = findQuotedStringEnd(inner, i);
      if (isBlockedCssUrlTarget(inner.slice(i, end))) {
        return true;
      }
      i = end;
      continue;
    }
    let kwLen = 0;
    let isNestedSet = false;
    if (isCssIdentStart(inner, i)) {
      if (lower.startsWith('url', i) || lower.startsWith('src', i)) {
        kwLen = 3;
      } else if (lower.startsWith('-webkit-image-set', i)) {
        kwLen = 17;
        isNestedSet = true;
      } else if (lower.startsWith('image-set', i)) {
        kwLen = 9;
        isNestedSet = true;
      } else if (lower.startsWith('image', i)) {
        kwLen = 5;
        isNestedSet = true;
      }
    }
    if (kwLen > 0) {
      let open = i + kwLen;
      while (open < inner.length && /\s/.test(inner[open]!)) open += 1;
      if (inner[open] === '(') {
        const cursor = findMatchingParenEnd(inner, open);
        const arg = inner.slice(open + 1, cursor);
        if (isNestedSet ? imageSetContainsDangerousSource(arg) : isBlockedCssUrlTarget(arg)) {
          return true;
        }
        i = inner[cursor] === ')' ? cursor + 1 : cursor;
        continue;
      }
    }
    if (!/\s/.test(ch) && ch !== ',' && ch !== '(' && ch !== ')') {
      const tokStart = i;
      while (
        i < inner.length &&
        !/\s/.test(inner[i]!) &&
        inner[i] !== ',' &&
        inner[i] !== '"' &&
        inner[i] !== "'" &&
        inner[i] !== '(' &&
        inner[i] !== ')'
      ) {
        i += 1;
      }
      if (i > tokStart && isBlockedCssUrlTarget(inner.slice(tokStart, i))) {
        return true;
      }
      continue;
    }
    i += 1;
  }
  return false;
}

function stripCommentsAndDecodeUnquoted(
  input: string,
  protectContent: boolean,
  protectedContents: string[]
): { out: string; changed: boolean } {
  let out = '';
  let changed = false;
  let i = 0;
  let unquotedStart = 0;

  const flushUnquoted = (slice: string) => {
    if (!slice) return;
    if (slice.includes('\\')) {
      const decoded = decodeCssEscapes(slice);
      if (decoded !== slice) changed = true;
      out += decoded;
    } else {
      out += slice;
    }
  };

  while (i < input.length) {
    const ch = input[i]!;
    if (ch === '"' || ch === "'") {
      flushUnquoted(input.slice(unquotedStart, i));
      const end = findQuotedStringEnd(input, i);
      const literal = input.slice(i, end);
      if (protectContent && isProtectedContentPropertyPrefix(out)) {
        const safeLiteral = literal.replace(/<\/?(?:style|script)\b[^>]*>/gi, '');
        const token = `\uE000C${protectedContents.length}\uE001`;
        protectedContents.push(safeLiteral);
        out += token;
      } else {
        out += literal;
      }
      i = end;
      unquotedStart = i;
      continue;
    }
    if (ch === '/' && input[i + 1] === '*') {
      flushUnquoted(input.slice(unquotedStart, i));
      changed = true;
      const close = input.indexOf('*/', i + 2);
      i = close === -1 ? input.length : close + 2;
      unquotedStart = i;
      continue;
    }
    i += 1;
  }
  flushUnquoted(input.slice(unquotedStart));
  return { out, changed };
}

function stripHtmlTagsOnce(input: string): { out: string; changed: boolean } {
  const next = input.replace(/<[^>]*>/g, '');
  return { out: next, changed: next !== input };
}

function stripMultilineAtImportOnce(input: string): { out: string; changed: boolean } {
  const lower = input.toLowerCase();
  let out = '';
  let pos = 0;
  let changed = false;
  while (pos < input.length) {
    const ch = input[pos]!;
    if (ch === '"' || ch === "'") {
      const end = findQuotedStringEnd(input, pos);
      out += input.slice(pos, end);
      pos = end;
      continue;
    }
    if (lower.startsWith('@import', pos)) {
      const nextCh = input[pos + 7];
      const boundary = nextCh === undefined || !/[a-zA-Z0-9_-]/.test(nextCh);
      if (!boundary) {
        pos += 7;
        changed = true;
        continue;
      }
      let cursor = pos + 7;
      let parenDepth = 0;
      while (cursor < input.length) {
        const cb = input[cursor]!;
        if (cb === '"' || cb === "'") {
          cursor = findQuotedStringEnd(input, cursor);
          continue;
        }
        if (cb === '(') {
          parenDepth += 1;
        } else if (cb === ')') {
          parenDepth = Math.max(0, parenDepth - 1);
        } else if (cb === ';' && parenDepth === 0) {
          cursor += 1;
          break;
        } else if (cb === '}' && parenDepth === 0) {
          break;
        }
        cursor += 1;
      }
      pos = cursor;
      changed = true;
      continue;
    }
    out += ch;
    pos += 1;
  }
  return { out, changed };
}

function stripImageSetExternalOnce(input: string): { out: string; changed: boolean } {
  const lower = input.toLowerCase();
  let out = '';
  let pos = 0;
  let changed = false;
  while (pos < input.length) {
    const ch = input[pos]!;
    if (ch === '"' || ch === "'") {
      const end = findQuotedStringEnd(input, pos);
      out += input.slice(pos, end);
      pos = end;
      continue;
    }
    let kwLen = 0;
    if (isCssIdentStart(input, pos)) {
      if (lower.startsWith('-webkit-image-set', pos)) kwLen = 17;
      else if (lower.startsWith('image-set', pos)) kwLen = 9;
      else if (lower.startsWith('image', pos)) kwLen = 5;
    }
    if (kwLen > 0) {
      let open = pos + kwLen;
      while (open < input.length && /\s/.test(input[open]!)) open += 1;
      if (input[open] === '(') {
        const cursor = findMatchingParenEnd(input, open);
        const inner = input.slice(open + 1, cursor);
        const end = input[cursor] === ')' ? cursor + 1 : cursor;
        if (imageSetContainsDangerousSource(inner)) {
          pos = end;
          changed = true;
          continue;
        }
        out += input.slice(pos, end);
        pos = end;
        continue;
      }
    }
    out += ch;
    pos += 1;
  }
  return { out, changed };
}

function stripExternalUrlsOnce(input: string): { out: string; changed: boolean } {
  const lower = input.toLowerCase();
  let out = '';
  let pos = 0;
  let changed = false;
  while (pos < input.length) {
    const ch = input[pos]!;
    if (ch === '"' || ch === "'") {
      const end = findQuotedStringEnd(input, pos);
      out += input.slice(pos, end);
      pos = end;
      continue;
    }
    const kwLen =
      isCssIdentStart(input, pos) && (lower.startsWith('url', pos) || lower.startsWith('src', pos))
        ? 3
        : 0;
    if (kwLen > 0) {
      let open = pos + kwLen;
      while (open < input.length && /\s/.test(input[open]!)) open += 1;
      if (input[open] === '(') {
        const cursor = findMatchingParenEnd(input, open);
        const inner = input.slice(open + 1, cursor);
        const end = input[cursor] === ')' ? cursor + 1 : cursor;
        if (isBlockedCssUrlTarget(inner) || imageSetContainsDangerousSource(inner)) {
          pos = end;
          changed = true;
          continue;
        }
        out += input.slice(pos, end);
        pos = end;
        continue;
      }
    }
    out += ch;
    pos += 1;
  }
  return { out, changed };
}

function stripCiWithWsDelimOnce(
  input: string,
  keywordLower: string,
  delim: string,
  delimOptional: boolean
): { out: string; changed: boolean } {
  const lower = input.toLowerCase();
  let out = '';
  let pos = 0;
  let changed = false;
  while (pos < input.length) {
    const ch = input[pos]!;
    if (ch === '"' || ch === "'") {
      const end = findQuotedStringEnd(input, pos);
      out += input.slice(pos, end);
      pos = end;
      continue;
    }
    if (lower.startsWith(keywordLower, pos)) {
      let end = pos + keywordLower.length;
      while (end < input.length && /\s/.test(input[end]!)) end += 1;
      if (input[end] === delim) {
        pos = end + 1;
        changed = true;
        continue;
      }
      if (delimOptional) {
        pos += keywordLower.length;
        changed = true;
        continue;
      }
    }
    out += ch;
    pos += 1;
  }
  return { out, changed };
}

function runSanitizeBoostCssPass(
  input: string,
  protectContent: boolean,
  protectedContents: string[]
): { out: string; changed: boolean } {
  let anyChanged = false;
  const r0 = stripCommentsAndDecodeUnquoted(input, protectContent, protectedContents);
  anyChanged = anyChanged || r0.changed;
  const r1 = stripHtmlTagsOnce(r0.out);
  anyChanged = anyChanged || r1.changed;
  const r2 = stripMultilineAtImportOnce(r1.out);
  anyChanged = anyChanged || r2.changed;
  const rImgSet = stripImageSetExternalOnce(r2.out);
  anyChanged = anyChanged || rImgSet.changed;
  const rUrl = stripExternalUrlsOnce(rImgSet.out);
  anyChanged = anyChanged || rUrl.changed;
  const r3 = stripCiWithWsDelimOnce(rUrl.out, 'expression', '(', false);
  anyChanged = anyChanged || r3.changed;
  const r4 = stripCiWithWsDelimOnce(r3.out, 'javascript', ':', false);
  anyChanged = anyChanged || r4.changed;
  const r5 = stripCiWithWsDelimOnce(r4.out, 'vbscript', ':', false);
  anyChanged = anyChanged || r5.changed;
  const r6 = stripCiWithWsDelimOnce(r5.out, 'behavior', ':', false);
  anyChanged = anyChanged || r6.changed;
  const r7 = stripCiWithWsDelimOnce(r6.out, '-moz-binding', ':', true);
  anyChanged = anyChanged || r7.changed;
  return { out: r7.out, changed: anyChanged };
}

/**
 * Sanitizes user-supplied Boost CSS using a converged multi-pass neutralization loop aligned with
 * Rust `boost_css.rs`. Fails closed (returns `""`) if the sanitizer does not reach a fixed point.
 */
export function sanitizeBoostCustomCss(raw: string): string {
  const cleaned = stripCssControlChars(raw).trim();
  if (!cleaned) return '';

  const protectedContents: string[] = [];
  let s = cleaned;
  let converged = false;
  for (let pass = 0; pass < MAX_BOOST_CSS_SANITIZE_PASSES; pass += 1) {
    const res = runSanitizeBoostCssPass(s, pass === 0, protectedContents);
    s = res.out;
    if (!res.changed) {
      converged = true;
      break;
    }
  }
  if (!converged) {
    return '';
  }

  const restored = s.replace(/\uE000C(\d+)\uE001/g, (_m, idxStr: string) => {
    const idx = Number(idxStr);
    return protectedContents[idx] ?? '""';
  });
  return restored.trim();
}

export function sanitizeBoostSelector(raw: string): string {
  const trimmed = raw.replace(/[\u0000-\u001f\u007f]/g, '').trim();
  if (!trimmed || trimmed.length > 256) return '';
  const decoded = decodeCssEscapes(trimmed);
  if (!trimmed.includes('\ufffd') && decoded.includes('\ufffd')) return '';
  if (/[\u0000-\u001f\u007f]/.test(decoded)) return '';
  for (const candidate of [trimmed, decoded]) {
    if (/[{};<>]|\/\*|\*\//.test(candidate)) return '';
    const compact = candidate.toLowerCase().replace(/\s+/g, '');
    if (
      compact.includes('@import') ||
      compact.includes('url(') ||
      compact.includes('src(') ||
      compact.includes('image(') ||
      compact.includes('image-set(') ||
      compact.includes('expression(') ||
      compact.includes('javascript:') ||
      compact.includes('vbscript:')
    ) {
      return '';
    }
  }
  return trimmed;
}

export function sanitizeBoostFontFamily(raw?: string | null): string {
  if (!raw) return '';
  const trimmed = raw.replace(/[\u0000-\u001f\u007f]/g, '').trim();
  if (!trimmed || trimmed.length > 128) return '';
  if (/[{};<>]|\/\*|\*\/|\burl\s*\(|javascript:|vbscript:/i.test(trimmed)) return '';
  if (!/^[a-zA-Z0-9\s,'"-]+$/.test(trimmed)) return '';
  return trimmed;
}

/** Compiles a `SiteBoostConfig` into an injected CSS stylesheet string. */
export function compileBoostCss(cfg: SiteBoostConfig): string {
  if (cfg.enabled === false) return '';
  const rules: string[] = [];
  const filters: string[] = [];
  if (cfg.forceDark) filters.push('invert(0.92) hue-rotate(180deg)');
  if (cfg.sepiaTint || cfg.readerTint === 'sepia') filters.push('sepia(0.28) contrast(0.96)');
  if (cfg.grayscale || cfg.readerTint === 'grayscale') filters.push('grayscale(1)');
  if (filters.length > 0) {
    rules.push(`html { filter: ${filters.join(' ')} !important; }`);
  }
  if (cfg.forceDark) {
    rules.push(
      `img, video, picture, canvas, svg, [style*="background-image"] { filter: invert(1) hue-rotate(180deg) !important; }`
    );
  }
  if (typeof cfg.fontScale === 'number' && Number.isFinite(cfg.fontScale) && cfg.fontScale > 0 && cfg.fontScale !== 100 && cfg.fontScale !== 1) {
    const pct = clampFontScale(cfg.fontScale);
    if (pct !== 100) {
      rules.push(`html { font-size: ${pct}% !important; }`);
    }
  }
  const safeFont = sanitizeBoostFontFamily(cfg.fontFamily);
  if (safeFont) {
    rules.push(`html, body { font-family: ${safeFont} !important; }`);
  }
  if (cfg.hideImages) {
    rules.push(`img, picture, svg, video { opacity: 0.04 !important; }`);
  }
  const safeSelectors = (cfg.hiddenSelectors ?? [])
    .map(sanitizeBoostSelector)
    .filter((s) => s.length > 0);
  if (safeSelectors.length > 0) {
    rules.push(`${safeSelectors.join(', ')} { display: none !important; }`);
  }
  if (cfg.customCss && cfg.customCss.trim()) {
    const cleanCss = sanitizeBoostCustomCss(cfg.customCss);
    if (cleanCss) {
      rules.push(cleanCss);
    }
  }
  return rules.join('\n');
}

/** Returns true if any visual/CSS override is active on the given boost config. */
export function isBoostActive(cfg?: SiteBoostConfig | null): boolean {
  if (!cfg || cfg.enabled === false) return false;
  return (
    cfg.forceDark ||
    cfg.fontScale !== 100 ||
    cfg.sepiaTint ||
    cfg.grayscale ||
    cfg.hideImages ||
    Boolean(cfg.fontFamily && cfg.fontFamily.trim().length > 0) ||
    Boolean(cfg.hiddenSelectors && cfg.hiddenSelectors.length > 0) ||
    Boolean(cfg.customCss && cfg.customCss.trim().length > 0)
  );
}

/** Normalizes legacy/partial site boost configs into canonical `SiteBoostConfig`. */
export function normalizeBoostConfig(
  origin: string,
  raw?: Partial<SiteBoostConfig> | null
): SiteBoostConfig {
  const { css: legacyCss, ...rest } = raw ?? {};
  const hasExplicitCustomCss = typeof rest.customCss === 'string';
  const hasCompiledToggleFlags =
    Boolean(rest.forceDark) ||
    Boolean(rest.sepiaTint) ||
    Boolean(rest.grayscale) ||
    Boolean(rest.hideImages) ||
    (typeof rest.readerTint === 'string' && rest.readerTint !== '' && rest.readerTint !== 'none');
  const customCss = hasExplicitCustomCss
    ? rest.customCss!
    : typeof legacyCss === 'string' && legacyCss.trim().length > 0 && !hasCompiledToggleFlags
      ? legacyCss
      : '';
  const sepiaTint = Boolean(rest.sepiaTint ?? rest.readerTint === 'sepia');
  const grayscale = Boolean(rest.grayscale ?? rest.readerTint === 'grayscale');
  const readerTint =
    rest.readerTint ?? (sepiaTint ? 'sepia' : grayscale ? 'grayscale' : 'none');
  const fontScale = clampFontScale(rest.fontScale);
  const hiddenSelectors = Array.isArray(rest.hiddenSelectors)
    ? rest.hiddenSelectors.map(sanitizeBoostSelector).filter((s) => s.length > 0)
    : undefined;
  const fontFamily =
    rest.fontFamily !== undefined ? sanitizeBoostFontFamily(rest.fontFamily) || undefined : undefined;

  return {
    ...DEFAULT_BOOST_CONFIG,
    ...rest,
    host: rest.host || origin,
    enabled: rest.enabled ?? true,
    fontScale,
    sepiaTint,
    grayscale,
    hideImages: Boolean(rest.hideImages),
    readerTint,
    customCss,
    ...(hiddenSelectors && hiddenSelectors.length > 0 ? { hiddenSelectors } : {}),
    ...(fontFamily ? { fontFamily } : {}),
  };
}
