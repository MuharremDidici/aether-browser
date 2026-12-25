import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');

const SCAN_ROOTS = [
  path.join(REPO_ROOT, 'src/renderer/src'),
  path.join(REPO_ROOT, 'src/shared'),
];
const INCLUDED_EXTS = new Set(['.ts', '.tsx', '.js', '.jsx', '.css']);
const SKIP_FILES = new Set(['src/shared/generatedTokens.ts']);
const BASELINE_RULES = new Set([
  'tw-dropped-var-opacity',
  'try-use-i18n',
  'no-raw-tonal-var-bg',
  'no-raw-border-var',
]);
const BASELINE_CAPS = {
  'no-raw-tonal-var-bg': 624,
  'no-raw-border-var': 101,
};

function collectFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectFiles(full, out);
    } else if (entry.isFile() && INCLUDED_EXTS.has(path.extname(entry.name))) {
      const rel = path.relative(REPO_ROOT, full).replace(/\\/g, '/');
      if (!SKIP_FILES.has(rel)) {
        out.push({ full, rel });
      }
    }
  }
  return out;
}

function canStartRegex(prevNonSpace) {
  return (
    !prevNonSpace ||
    '(=,:;[!&|?{}\n+-*%^~<>'.includes(prevNonSpace)
  );
}

/**
 * Replace JS/TS/CSS comments with spaces (preserving newlines) so code-pattern
 * rules do not trigger on documentation comments mentioning banned APIs.
 */
function stripCommentsPreservingLines(source, isCss) {
  let out = '';
  let i = 0;
  const len = source.length;
  let quote = null;
  let inRegex = false;
  let inRegexClass = false;
  let prevNonSpace = '';

  while (i < len) {
    const ch = source[i];
    const next = source[i + 1];

    if (quote) {
      out += ch;
      if (ch === '\\' && i + 1 < len) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === quote) {
        quote = null;
        prevNonSpace = ch;
      }
      i += 1;
      continue;
    }

    if (inRegex) {
      out += ch;
      if (ch === '\\' && i + 1 < len) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === '[') inRegexClass = true;
      else if (ch === ']') inRegexClass = false;
      else if (ch === '/' && !inRegexClass) {
        inRegex = false;
        prevNonSpace = ')';
      } else if (ch === '\n') {
        inRegex = false;
        inRegexClass = false;
        prevNonSpace = '\n';
      }
      i += 1;
      continue;
    }

    if (ch === '/' && next === '*') {
      out += '  ';
      i += 2;
      while (i < len && !(source[i] === '*' && source[i + 1] === '/')) {
        out += source[i] === '\n' ? '\n' : ' ';
        i += 1;
      }
      if (i < len) {
        out += '  ';
        i += 2;
      }
      continue;
    }

    if (!isCss && ch === '/' && next === '/') {
      out += '  ';
      i += 2;
      while (i < len && source[i] !== '\n') {
        out += ' ';
        i += 1;
      }
      continue;
    }

    if (!isCss && ch === '/' && canStartRegex(prevNonSpace)) {
      inRegex = true;
      out += ch;
      i += 1;
      continue;
    }

    if (ch === '"' || ch === "'" || (!isCss && ch === '`')) {
      quote = ch;
    }
    if (!/\s/.test(ch)) {
      prevNonSpace = ch;
    } else if (ch === '\n') {
      prevNonSpace = '\n';
    }
    out += ch;
    i += 1;
  }

  return out;
}

function lineNumberAt(text, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (text.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

const RULES = [
  {
    id: 'as-any',
    description: 'Avoid `as any` type assertions',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bas\s+any\b/g,
  },
  {
    id: 'as-unknown-as',
    description: 'Avoid double `as unknown as` casts',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bas\s+unknown\s+as\b/g,
  },
  {
    id: 'ts-ignore-expect-error',
    description: 'Avoid `@ts-ignore` / `@ts-expect-error` suppressions',
    scanRaw: true,
    codeOnly: true,
    pattern: /@ts-(?:ignore|expect-error)\b/g,
  },
  {
    id: 'empty-catch',
    description: 'Avoid empty `catch {}` blocks',
    scanRaw: true,
    codeOnly: true,
    pattern: /\bcatch\s*(?:\([^)]*\))?\s*\{\s*\}/g,
  },
  {
    id: 'dangerous-dom-eval',
    description: 'Avoid `dangerouslySetInnerHTML`, `.innerHTML=`, and `eval()`',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bdangerouslySetInnerHTML\b|\.innerHTML\s*=|\beval\s*\(/g,
  },
  {
    id: 'transition-all',
    description: 'Avoid non-compositor `transition-all` utility',
    scanRaw: false,
    codeOnly: false,
    pattern: /\btransition-all\b/g,
  },
  {
    id: 'backdrop-blur',
    description: 'Avoid GPU `backdrop-blur*` utility (zero-blur architecture)',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bbackdrop-blur(?:-[a-z0-9[\]]+)?\b/g,
  },
  {
    id: 'try-use-i18n',
    description: 'Avoid `try { ... useI18n()` (use `useOptionalI18n()`)',
    scanRaw: false,
    codeOnly: true,
    pattern: /\btry\s*\{(?:[^{}]|\{[^{}]*\})*\buseI18n\s*\(/g,
  },
  {
    id: 'console-log',
    description: 'Avoid raw `console.log` calls in renderer/shared source',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bconsole\.log\s*\(/g,
  },
  {
    id: 'tw-dropped-var-opacity',
    description: 'Avoid Tailwind v3 dropped `[var(--...)]/NN` opacity classes (use `color-mix` or RGB `<alpha-value>`)',
    scanRaw: false,
    codeOnly: false,
    pattern: /\[var\(--[^)]+\)\]\/\d+/g,
  },
  {
    id: 'no-raw-tonal-var-bg',
    description: 'Prefer `bg-tonal-*` Tailwind utilities over verbose `bg-[var(--aether-tonal-*)]`',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bbg-\[var\(--aether-tonal-[^\]\s]+\)\]/g,
  },
  {
    id: 'no-raw-border-var',
    description: 'Prefer `border-chrome` Tailwind utility over verbose `border-[var(--aether-border)]`',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bborder-\[var\(--aether-border\)\]/g,
  },
];

function main() {
  const allowBaseline = process.argv.includes('--allow-baseline');
  const files = SCAN_ROOTS.flatMap((root) => collectFiles(root));

  const violations = [];
  const baselineViolations = [];
  const cappedBuckets = new Map();

  for (const { full, rel } of files) {
    const ext = path.extname(full);
    const isCss = ext === '.css';
    const raw = fs.readFileSync(full, 'utf8');
    const stripped = stripCommentsPreservingLines(raw, isCss);

    for (const rule of RULES) {
      if (rule.codeOnly && isCss) continue;
      const target = rule.scanRaw ? raw : stripped;
      rule.pattern.lastIndex = 0;
      let match;
      while ((match = rule.pattern.exec(target)) !== null) {
        const entry = {
          file: rel,
          line: lineNumberAt(target, match.index),
          rule: rule.id,
          description: rule.description,
          snippet: match[0].replace(/\s+/g, ' ').trim().slice(0, 80),
        };
        if (allowBaseline && BASELINE_RULES.has(rule.id)) {
          baselineViolations.push(entry);
        } else if (Object.prototype.hasOwnProperty.call(BASELINE_CAPS, rule.id)) {
          const bucket = cappedBuckets.get(rule.id) ?? [];
          bucket.push(entry);
          cappedBuckets.set(rule.id, bucket);
        } else {
          violations.push(entry);
        }
      }
    }
  }

  for (const [ruleId, entries] of cappedBuckets.entries()) {
    const cap = BASELINE_CAPS[ruleId];
    if (entries.length <= cap) {
      baselineViolations.push(...entries);
    } else {
      console.error(
        `lint-frontend: baseline regression for [${ruleId}] (${entries.length} > cap ${cap}). Use semantic Tailwind utilities instead.`
      );
      violations.push(...entries);
    }
  }

  if (baselineViolations.length > 0) {
    const counts = new Map();
    for (const v of baselineViolations) {
      counts.set(v.rule, (counts.get(v.rule) ?? 0) + 1);
    }
    const summary = [...counts.entries()]
      .map(([k, n]) => (Object.prototype.hasOwnProperty.call(BASELINE_CAPS, k) ? `${k}=${n}/${BASELINE_CAPS[k]}` : `${k}=${n}`))
      .join(', ');
    const mode = allowBaseline ? ' via --allow-baseline' : ' within baseline caps';
    console.warn(`lint-frontend: allowed ${baselineViolations.length} baseline hit(s) (${summary})${mode}.`);
  }

  if (violations.length > 0) {
    console.error(`lint-frontend: found ${violations.length} violation(s) across ${files.length} files:`);
    for (const v of violations) {
      console.error(`  ${v.file}:${v.line} [${v.rule}] ${v.snippet}`);
    }
    process.exit(1);
  }

  console.log(`lint-frontend: OK (${files.length} files checked, 0 violations).`);
}

main();
