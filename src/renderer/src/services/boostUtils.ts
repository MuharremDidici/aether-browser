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

function decodeCssEscapes(input: string): string {
  return input
    .replace(/\\([0-9a-fA-F]{1,6})[ \t\r\n\f]?/g, (_m, hex: string) => {
      const cp = Number.parseInt(hex, 16);
      if (!Number.isFinite(cp) || cp <= 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) {
        return '\ufffd';
      }
      return String.fromCodePoint(cp);
    })
    .replace(/\\([^\r\n\f0-9a-fA-F])/g, '$1');
}

function isProtectedContentPropertyPrefix(emitted: string): boolean {
  return /(?:^|[{};\s])content\s*:\s*$/i.test(emitted);
}

const ALLOWED_RASTER_DATA_IMAGE_RE =
  /^data:image\/(?:png|jpe?g|gif|webp|avif|bmp|ico);/i;

function isBlockedCssUrlTarget(rawInner: string): boolean {
  const decoded = decodeCssEscapes(rawInner)
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .trim()
    .replace(/^['"]|['"]$/g, '')
    .trim();
  const compact = decoded.replace(/[\u0000-\u0020\u007f]+/g, '').toLowerCase();
  if (!compact) return false;
  if (compact.startsWith('#')) return false;
  if (ALLOWED_RASTER_DATA_IMAGE_RE.test(compact)) return false;
  return true;
}

function sanitizeImageSetArguments(args: string): string {
  let out = '';
  let i = 0;
  while (i < args.length) {
    const ch = args[i]!;
    if (ch === '"' || ch === "'") {
      const quote = ch;
      const start = i;
      i += 1;
      while (i < args.length) {
        const c = args[i]!;
        if (c === '\\' && i + 1 < args.length) {
          i += 2;
          continue;
        }
        if (c === quote) {
          i += 1;
          break;
        }
        i += 1;
      }
      const literal = args.slice(start, i);
      const inner = literal.slice(1, -1);
      // Only neutralize bare string image candidates (url(...) arguments were already sanitized)
      const trimmedBefore = out.trimEnd();
      const insideUrlCall = /\burl\s*\(\s*$/i.test(trimmedBefore);
      out += !insideUrlCall && isBlockedCssUrlTarget(inner) ? '""' : literal;
      continue;
    }
    out += ch;
    i += 1;
  }
  return out;
}

function neutralizeImageSetCalls(css: string): string {
  const re = /(?:-webkit-)?image-set\s*\(/gi;
  let result = '';
  let lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = re.exec(css)) !== null) {
    const openParenIdx = match.index + match[0].length - 1;
    result += css.slice(lastIndex, openParenIdx + 1);

    let depth = 1;
    let i = openParenIdx + 1;
    while (i < css.length && depth > 0) {
      const ch = css[i]!;
      if (ch === '"' || ch === "'") {
        const quote = ch;
        i += 1;
        while (i < css.length) {
          const c = css[i]!;
          if (c === '\\' && i + 1 < css.length) {
            i += 2;
            continue;
          }
          if (c === quote) {
            i += 1;
            break;
          }
          i += 1;
        }
        continue;
      }
      if (ch === '(') depth += 1;
      else if (ch === ')') depth -= 1;
      i += 1;
    }

    const closeIdx = depth === 0 ? i - 1 : css.length;
    const inner = css.slice(openParenIdx + 1, closeIdx);
    result += sanitizeImageSetArguments(inner);
    if (depth === 0) {
      result += ')';
      lastIndex = closeIdx + 1;
      re.lastIndex = lastIndex;
    } else {
      lastIndex = css.length;
      break;
    }
  }

  result += css.slice(lastIndex);
  return result;
}

function neutralizeUnsafeCssUrls(css: string): string {
  const afterUrls = css.replace(
    /\burl\s*\(\s*((?:"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|[^)]*))\)/gi,
    (full, inner: string) => (isBlockedCssUrlTarget(inner) ? 'url("")' : full)
  );
  return neutralizeImageSetCalls(afterUrls);
}

/** Sanitizes user-supplied Boost CSS using a converged multi-pass neutralization loop. */
export function sanitizeBoostCustomCss(raw: string): string {
  const cleaned = raw
    .replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f\ue000\ue001]/g, '')
    .trim();
  if (!cleaned) return '';

  const protectedContents: string[] = [];
  let scanned = '';
  let i = 0;

  while (i < cleaned.length) {
    const ch = cleaned[i]!;
    if (ch === '"' || ch === "'") {
      const quote = ch;
      const start = i;
      i += 1;
      while (i < cleaned.length) {
        const c = cleaned[i]!;
        if (c === '\\' && i + 1 < cleaned.length) {
          i += 2;
          continue;
        }
        if (c === quote) {
          i += 1;
          break;
        }
        i += 1;
      }
      const literal = cleaned.slice(start, i);
      if (isProtectedContentPropertyPrefix(scanned)) {
        const safeLiteral = literal.replace(/<\/?(?:style|script)\b[^>]*>/gi, '');
        const token = `\uE000C${protectedContents.length}\uE001`;
        protectedContents.push(safeLiteral);
        scanned += token;
      } else {
        scanned += literal;
      }
      continue;
    }

    if (ch === '/' && cleaned[i + 1] === '*') {
      const end = cleaned.indexOf('*/', i + 2);
      i = end === -1 ? cleaned.length : end + 2;
      continue;
    }

    if (ch === '\\' && i + 1 < cleaned.length) {
      const hexMatch = /^\\([0-9a-fA-F]{1,6})[ \t\r\n\f]?/.exec(cleaned.slice(i));
      if (hexMatch) {
        const cp = Number.parseInt(hexMatch[1]!, 16);
        scanned +=
          Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff && !(cp >= 0xd800 && cp <= 0xdfff)
            ? String.fromCodePoint(cp)
            : '\ufffd';
        i += hexMatch[0].length;
        continue;
      }
      const nextChar = cleaned[i + 1]!;
      if (!/[\r\n\f]/.test(nextChar)) {
        scanned += nextChar;
        i += 2;
        continue;
      }
    }

    scanned += ch;
    i += 1;
  }

  let prev = scanned.trim();
  for (let pass = 0; pass < 10; pass++) {
    let next = prev
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/<[^>]*>/g, '')
      .replace(
        /@import\b\s*(?:url\s*\([\s\S]*?\)|"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|[^;{}\r\n])*(?:;|$)/gi,
        ''
      )
      .replace(/@import\b[^;{}\r\n]*;?/gi, '');
    next = neutralizeUnsafeCssUrls(next)
      .replace(/expression\s*\(/gi, 'blocked(')
      .replace(/javascript\s*:/gi, 'blocked:')
      .replace(/vbscript\s*:/gi, 'blocked:')
      .replace(/behavior\s*:/gi, 'blocked:')
      .replace(/-moz-binding\s*:/gi, 'blocked:');
    if (next === prev) {
      prev = next.trim();
      break;
    }
    prev = next;
  }

  const restored = prev.replace(/\uE000C(\d+)\uE001/g, (_m, idxStr: string) => {
    const idx = Number(idxStr);
    return protectedContents[idx] ?? '""';
  });
  return restored.trim();
}

export function sanitizeBoostSelector(raw: string): string {
  const trimmed = raw.replace(/[\u0000-\u001f\u007f]/g, '').trim();
  if (!trimmed || trimmed.length > 256) return '';
  if (/[{};<>]|\/\*|\*\/|@import|\burl\s*\(/i.test(trimmed)) return '';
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
