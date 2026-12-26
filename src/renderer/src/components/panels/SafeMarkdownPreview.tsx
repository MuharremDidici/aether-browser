import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Check, CheckSquare, Copy, Square } from 'lucide-react';
import { useOptionalI18n } from '../../i18n';
import { translateCached } from '../../i18n/localeCache';
import { useLatestRef } from '../../hooks/useLatestRef';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { isSafeHttpUrl as normalizeSafeHttpUrl } from '../../utils/navigation';

/**
 * Boolean compatibility wrapper delegating directly to canonical `utils/navigation.ts`.
 * Retained for `QuickNotesPanel` and existing `shortcuts-and-features.test.tsx` callers.
 */
export function isSafeHttpUrl(rawUrl: string): boolean {
  return normalizeSafeHttpUrl(rawUrl) !== null;
}

const WORD_CHAR_RE = /[\p{L}\p{N}]/u;

function findClosingDelimiter(
  text: string,
  fromIdx: number,
  delim: string,
  noCloseMap?: Map<string, number>
): number {
  const lineEndIdx = text.indexOf('\n', fromIdx);
  const searchEnd = lineEndIdx === -1 ? text.length : lineEndIdx;
  const cachedFailEnd = noCloseMap?.get(delim);
  if (cachedFailEnd !== undefined && fromIdx <= cachedFailEnd && searchEnd === cachedFailEnd) {
    return -1;
  }

  const isUnderscore = delim[0] === '_';
  let idx = text.indexOf(delim, fromIdx);
  while (idx !== -1 && idx + delim.length <= searchEnd) {
    if (isUnderscore) {
      const nextChar = text[idx + delim.length] ?? '';
      if (nextChar && WORD_CHAR_RE.test(nextChar)) {
        idx = text.indexOf(delim, idx + 1);
        continue;
      }
    }
    return idx;
  }
  noCloseMap?.set(delim, searchEnd);
  return -1;
}

function parseMarkdownLinkAt(
  text: string,
  startIdx: number
): { label: string; url: string; end: number } | null {
  if (text[startIdx] !== '[') return null;
  let bracketDepth = 1;
  let closeBracket = -1;
  let k = startIdx + 1;
  while (k < text.length) {
    const ch = text[k];
    if (ch === '\n') return null;
    if (ch === '\\' && k + 1 < text.length) {
      k += 2;
      continue;
    }
    if (ch === '[') {
      bracketDepth += 1;
    } else if (ch === ']') {
      bracketDepth -= 1;
      if (bracketDepth === 0) {
        closeBracket = k;
        break;
      }
    }
    k += 1;
  }
  if (closeBracket === -1 || closeBracket === startIdx + 1) return null;
  const label = text.slice(startIdx + 1, closeBracket);
  if (text[closeBracket + 1] !== '(') return null;

  let depth = 1;
  let j = closeBracket + 2;
  while (j < text.length) {
    const ch = text[j];
    if (ch === '\n') return null;
    if (ch === '(') {
      depth += 1;
    } else if (ch === ')') {
      depth -= 1;
      if (depth === 0) {
        const url = text.slice(closeBracket + 2, j).trim();
        if (!url) return null;
        return { label, url, end: j + 1 };
      }
    }
    j += 1;
  }
  return null;
}

function renderInlineMarkdown(
  text: string,
  onOpenLink?: (url: string) => void,
  depth = 0,
  insideLink = false
): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const noCloseMap = new Map<string, number>();
  let plainStart = 0;
  let i = 0;
  let keyIdx = 0;

  const flushPlain = (endIdx: number) => {
    if (endIdx > plainStart) {
      nodes.push(text.slice(plainStart, endIdx));
    }
  };

  while (i < text.length) {
    const ch = text[i];

    if (ch === '`') {
      const endTick = findClosingDelimiter(text, i + 1, '`', noCloseMap);
      if (endTick > i + 1) {
        flushPlain(i);
        nodes.push(
          <code
            key={`ic-${keyIdx++}`}
            className="px-1.5 py-0.5 rounded-ae-md bg-chrome-bg border border-chrome font-mono text-micro text-chrome"
          >
            {text.slice(i + 1, endTick)}
          </code>
        );
        i = endTick + 1;
        plainStart = i;
        continue;
      }
    }

    if (ch === '[') {
      const link = parseMarkdownLinkAt(text, i);
      if (link) {
        flushPlain(i);
        const safeHref = !insideLink ? normalizeSafeHttpUrl(link.url) : null;
        if (safeHref) {
          nodes.push(
            <a
              key={`lnk-${keyIdx++}`}
              href={safeHref}
              target="_blank"
              rel="noopener noreferrer"
              onClick={(e) => {
                if (onOpenLink) {
                  e.preventDefault();
                  onOpenLink(safeHref);
                }
              }}
              className="text-accent underline underline-offset-2 hover:opacity-85 break-all"
            >
              {depth < 4
                ? renderInlineMarkdown(link.label, undefined, depth + 1, true)
                : link.label}
            </a>
          );
        } else if (insideLink) {
          nodes.push(
            depth < 4
              ? renderInlineMarkdown(link.label, undefined, depth + 1, true)
              : link.label
          );
        } else {
          nodes.push(text.slice(i, link.end));
        }
        i = link.end;
        plainStart = i;
        continue;
      }
    }

    if (
      (ch === '*' && text[i + 1] === '*') ||
      (ch === '_' && text[i + 1] === '_' && (i === 0 || !WORD_CHAR_RE.test(text[i - 1] ?? '')))
    ) {
      const delim = ch + ch;
      const closeIdx = findClosingDelimiter(text, i + 2, delim, noCloseMap);
      if (closeIdx > i + 2) {
        flushPlain(i);
        const inner = text.slice(i + 2, closeIdx);
        nodes.push(
          <strong key={`b-${keyIdx++}`} className="font-semibold text-chrome">
            {depth < 4 ? renderInlineMarkdown(inner, onOpenLink, depth + 1, insideLink) : inner}
          </strong>
        );
        i = closeIdx + 2;
        plainStart = i;
        continue;
      }
    }

    if (ch === '~' && text[i + 1] === '~') {
      const closeIdx = findClosingDelimiter(text, i + 2, '~~', noCloseMap);
      if (closeIdx > i + 2) {
        flushPlain(i);
        const inner = text.slice(i + 2, closeIdx);
        nodes.push(
          <del key={`del-${keyIdx++}`} className="line-through opacity-75">
            {depth < 4 ? renderInlineMarkdown(inner, onOpenLink, depth + 1, insideLink) : inner}
          </del>
        );
        i = closeIdx + 2;
        plainStart = i;
        continue;
      }
    }

    if (ch === '*' || (ch === '_' && (i === 0 || !WORD_CHAR_RE.test(text[i - 1] ?? '')))) {
      const closeIdx = findClosingDelimiter(text, i + 1, ch, noCloseMap);
      if (closeIdx > i + 1) {
        flushPlain(i);
        const inner = text.slice(i + 1, closeIdx);
        nodes.push(
          <em key={`i-${keyIdx++}`} className="italic">
            {depth < 4 ? renderInlineMarkdown(inner, onOpenLink, depth + 1, insideLink) : inner}
          </em>
        );
        i = closeIdx + 1;
        plainStart = i;
        continue;
      }
    }

    i += 1;
  }

  flushPlain(text.length);
  return nodes;
}

const FencedCodeBlock: React.FC<{
  language: string;
  code: string;
  copyLabel: string;
  copiedLabel: string;
}> = ({ language, code, copyLabel, copiedLabel }) => {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  const handleCopy = async () => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(code);
        if (!mountedRef.current) return;
        setCopied(true);
        if (timerRef.current !== null) window.clearTimeout(timerRef.current);
        timerRef.current = window.setTimeout(() => {
          timerRef.current = null;
          if (mountedRef.current) setCopied(false);
        }, 1600);
      }
    } catch (err) {
      logIgnoredError('SafeMarkdownPreview.copyCode', err);
    }
  };

  return (
    <div className="rounded-ae-xl bg-chrome-bg border border-chrome overflow-hidden">
      <div className="flex items-center justify-between gap-2 px-2.5 py-1 border-b border-chrome bg-chrome-elevated/60 text-micro text-chrome-muted">
        <span className="font-mono font-medium truncate">{language || 'code'}</span>
        <button
          type="button"
          onClick={() => void handleCopy()}
          aria-label={copied ? copiedLabel : copyLabel}
          title={copied ? copiedLabel : copyLabel}
          className="inline-flex items-center gap-1 min-h-6 px-1.5 py-0.5 rounded-ae-md hover:bg-chrome-hover text-chrome-muted hover:text-chrome transition-colors shrink-0"
        >
          {copied ? (
            <>
              <Check className="w-3 h-3 text-[var(--aether-success-fg)]" />
              <span className="text-micro text-[var(--aether-success-fg)]">{copiedLabel}</span>
            </>
          ) : (
            <>
              <Copy className="w-3 h-3" />
              <span className="text-micro">{copyLabel}</span>
            </>
          )}
        </button>
      </div>
      <pre className="p-2.5 overflow-x-auto text-micro leading-relaxed font-mono text-chrome">
        <code>{code}</code>
      </pre>
    </div>
  );
};

type TableAlign = 'left' | 'center' | 'right';

function splitTableRow(line: string): string[] {
  let s = line.trim();
  if (s.startsWith('|')) {
    s = s.slice(1);
  }
  if (s.endsWith('|') && (s.length < 2 || s[s.length - 2] !== '\\')) {
    s = s.slice(0, -1);
  }

  const cells: string[] = [];
  let current = '';
  let inCode = false;

  for (let i = 0; i < s.length; i++) {
    const ch = s[i]!;
    if (ch === '\\' && i + 1 < s.length && s[i + 1] === '|') {
      current += '|';
      i += 1;
      continue;
    }
    if (ch === '`') {
      inCode = !inCode;
      current += ch;
      continue;
    }
    if (ch === '|' && !inCode) {
      cells.push(current.trim());
      current = '';
      continue;
    }
    current += ch;
  }
  cells.push(current.trim());
  return cells;
}

function parseTableSeparator(line: string): TableAlign[] | null {
  const trimmed = line.trim();
  if (!trimmed.includes('|')) return null;
  const cells = splitTableRow(trimmed);
  if (cells.length === 0) return null;
  const alignments: TableAlign[] = [];
  for (const cell of cells) {
    if (!/^:?-+:?$/.test(cell)) return null;
    if (cell.startsWith(':') && cell.endsWith(':')) {
      alignments.push('center');
    } else if (cell.endsWith(':')) {
      alignments.push('right');
    } else {
      alignments.push('left');
    }
  }
  return alignments;
}

function parseTableHeader(lines: string[], idx: number): { headers: string[]; alignments: TableAlign[] } | null {
  if (idx + 1 >= lines.length) return null;
  const headerLine = (lines[idx] ?? '').trim();
  const sepLine = (lines[idx + 1] ?? '').trim();
  if (!headerLine.includes('|')) return null;
  const alignments = parseTableSeparator(sepLine);
  if (!alignments) return null;
  const headers = splitTableRow(headerLine);
  if (headers.length !== alignments.length) return null;
  return { headers, alignments };
}

function getAlignClass(align: TableAlign | undefined): string {
  if (align === 'center') return 'text-center';
  if (align === 'right') return 'text-end';
  return 'text-start';
}

interface SafeMarkdownPreviewProps {
  content: string;
  emptyPlaceholder?: string;
  onOpenLink?: (url: string) => void;
  copyLabel?: string;
  copiedLabel?: string;
  className?: string;
}

export const SafeMarkdownPreview: React.FC<SafeMarkdownPreviewProps> = React.memo(({
  content,
  emptyPlaceholder = '',
  onOpenLink,
  copyLabel,
  copiedLabel,
  className = '',
}) => {
  const i18n = useOptionalI18n();
  const resolvedCopyLabel =
    copyLabel ?? i18n?.t('markdown.copyCode') ?? translateCached('en', 'markdown.copyCode');
  const resolvedCopiedLabel =
    copiedLabel ?? i18n?.t('markdown.copied') ?? translateCached('en', 'markdown.copied');

  const onOpenLinkRef = useLatestRef(onOpenLink);

  const hasOpenLink = Boolean(onOpenLink);
  const stableOpenLink = useCallback((url: string) => {
    onOpenLinkRef.current?.(url);
  }, [onOpenLinkRef]);

  const blocks = useMemo(() => {
    const linkHandler = hasOpenLink ? stableOpenLink : undefined;
    const activeCopyLabel = resolvedCopyLabel;
    const activeCopiedLabel = resolvedCopiedLabel;
    const lines = content.replace(/\r\n/g, '\n').split('\n');
    const out: React.ReactNode[] = [];
    let i = 0;
    let key = 0;

    while (i < lines.length) {
      const line = lines[i] ?? '';
      const trimmed = line.trim();

      if (!trimmed) {
        i++;
        continue;
      }

      if (trimmed.startsWith('```')) {
        const language = trimmed.slice(3).trim();
        const codeLines: string[] = [];
        i++;
        while (i < lines.length && !(lines[i] ?? '').trim().startsWith('```')) {
          codeLines.push(lines[i] ?? '');
          i++;
        }
        if (i < lines.length) i++;
        out.push(
          <FencedCodeBlock
            key={`pre-${key++}`}
            language={language}
            code={codeLines.join('\n')}
            copyLabel={activeCopyLabel}
            copiedLabel={activeCopiedLabel}
          />
        );
        continue;
      }

      const headingMatch = /^(#{1,6})\s+(.+)$/.exec(trimmed);
      if (headingMatch) {
        const level = (headingMatch[1] ?? '#').length;
        const text = headingMatch[2] ?? '';
        if (level === 1) {
          out.push(
            <h1 key={`h1-${key++}`} className="text-subhead font-bold text-chrome pt-1 tracking-tight">
              {renderInlineMarkdown(text, linkHandler)}
            </h1>
          );
        } else if (level === 2) {
          out.push(
            <h2 key={`h2-${key++}`} className="text-body font-semibold text-chrome pt-0.5">
              {renderInlineMarkdown(text, linkHandler)}
            </h2>
          );
        } else {
          out.push(
            <h3 key={`h3-${key++}`} className="text-caption font-semibold text-chrome">
              {renderInlineMarkdown(text, linkHandler)}
            </h3>
          );
        }
        i++;
        continue;
      }

      if (/^(-{3,}|\*{3,})$/.test(trimmed)) {
        out.push(<hr key={`hr-${key++}`} className="border-chrome my-2" />);
        i++;
        continue;
      }

      if (trimmed === '>' || trimmed.startsWith('> ')) {
        const quoteLines: string[] = [];
        while (i < lines.length) {
          const qt = (lines[i] ?? '').trim();
          if (qt === '>') {
            quoteLines.push('');
            i++;
          } else if (qt.startsWith('> ')) {
            quoteLines.push(qt.slice(2));
            i++;
          } else {
            break;
          }
        }
        out.push(
          <blockquote
            key={`bq-${key++}`}
            className="border-s-2 border-[var(--aether-accent)] ps-2.5 text-chrome-secondary italic space-y-1"
          >
            {quoteLines.map((ql, idx) =>
              ql ? (
                <p key={idx}>{renderInlineMarkdown(ql, linkHandler)}</p>
              ) : (
                <div key={idx} className="h-1" aria-hidden="true" />
              )
            )}
          </blockquote>
        );
        continue;
      }

      // Safe Markdown Task List (- [ ] / - [x])
      if (/^[-*+]\s+\[([ xX])\](?:\s+|$)/.test(trimmed)) {
        const tasks: Array<{ checked: boolean; text: string }> = [];
        while (i < lines.length) {
          const m = /^[-*+]\s+\[([ xX])\](?:\s+(.*))?$/.exec((lines[i] ?? '').trim());
          if (!m) break;
          tasks.push({ checked: m[1]?.toLowerCase() === 'x', text: m[2] ?? '' });
          i++;
        }
        out.push(
          <ul key={`tl-${key++}`} className="space-y-1.5">
            {tasks.map((task, idx) => (
              <li key={idx} className="flex items-start gap-2">
                {task.checked ? (
                  <CheckSquare className="w-3.5 h-3.5 text-[var(--aether-success-fg)] mt-0.5 shrink-0" />
                ) : (
                  <Square className="w-3.5 h-3.5 text-chrome-muted mt-0.5 shrink-0" />
                )}
                <span className={task.checked ? 'line-through text-chrome-muted' : ''}>
                  {renderInlineMarkdown(task.text, linkHandler)}
                </span>
              </li>
            ))}
          </ul>
        );
        continue;
      }

      if (/^[-*+]\s+/.test(trimmed)) {
        const items: string[] = [];
        while (
          i < lines.length &&
          /^[-*+]\s+/.test((lines[i] ?? '').trim()) &&
          !/^[-*+]\s+\[([ xX])\](?:\s+|$)/.test((lines[i] ?? '').trim())
        ) {
          items.push((lines[i] ?? '').trim().replace(/^[-*+]\s+/, ''));
          i++;
        }
        out.push(
          <ul key={`ul-${key++}`} className="list-disc ps-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, linkHandler)}</li>
            ))}
          </ul>
        );
        continue;
      }

      if (/^\d+\.\s+/.test(trimmed)) {
        const items: string[] = [];
        while (i < lines.length && /^\d+\.\s+/.test((lines[i] ?? '').trim())) {
          items.push((lines[i] ?? '').trim().replace(/^\d+\.\s+/, ''));
          i++;
        }
        out.push(
          <ol key={`ol-${key++}`} className="list-decimal ps-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, linkHandler)}</li>
            ))}
          </ol>
        );
        continue;
      }

      const tableHeader = parseTableHeader(lines, i);
      if (tableHeader) {
        const { headers, alignments } = tableHeader;
        i += 2;
        const bodyRows: string[][] = [];
        while (i < lines.length) {
          const rowLine = (lines[i] ?? '').trim();
          if (
            !rowLine ||
            !rowLine.includes('|') ||
            /^(#{1,6}\s+|```|>(?:\s|$)|-{3,}$|\*{3,}$)/.test(rowLine)
          ) {
            break;
          }
          const rawCells = splitTableRow(rowLine);
          const normalized = Array.from({ length: headers.length }, (_, colIdx) => rawCells[colIdx] ?? '');
          bodyRows.push(normalized);
          i++;
        }
        out.push(
          <div
            key={`tbl-${key++}`}
            className="overflow-x-auto rounded-ae-xl border border-chrome bg-chrome-bg/60"
          >
            <table className="w-full border-collapse text-micro">
              <thead className="bg-chrome-elevated/70 border-b border-chrome">
                <tr>
                  {headers.map((cell, cIdx) => (
                    <th
                      key={cIdx}
                      className={`px-2.5 py-1.5 font-semibold text-chrome border-e last:border-e-0 border-chrome ${getAlignClass(alignments[cIdx])}`}
                    >
                      {renderInlineMarkdown(cell, linkHandler)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {bodyRows.map((row, rIdx) => (
                  <tr
                    key={rIdx}
                    className="border-b last:border-b-0 border-chrome/70 odd:bg-chrome-surface/40"
                  >
                    {row.map((cell, cIdx) => (
                      <td
                        key={cIdx}
                        className={`px-2.5 py-1.5 text-chrome-secondary border-e last:border-e-0 border-chrome/70 ${getAlignClass(alignments[cIdx])}`}
                      >
                        {renderInlineMarkdown(cell, linkHandler)}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
        continue;
      }

      const paraLines: string[] = [trimmed];
      i++;
      while (
        i < lines.length &&
        (lines[i] ?? '').trim() !== '' &&
        !/^(#{1,6}\s+|```|>(?:\s|$)|[-*+]\s+|\d+\.\s+|-{3,}$|\*{3,}$)/.test(
          (lines[i] ?? '').trim()
        ) &&
        !parseTableHeader(lines, i)
      ) {
        paraLines.push((lines[i] ?? '').trim());
        i++;
      }
      out.push(
        <p key={`p-${key++}`} className="leading-relaxed">
          {renderInlineMarkdown(paraLines.join(' '), linkHandler)}
        </p>
      );
    }

    return out;
  }, [content, hasOpenLink, stableOpenLink, resolvedCopyLabel, resolvedCopiedLabel]);

  if (!content.trim()) {
    return (
      <div className={`text-caption text-chrome-muted italic ${className}`}>
        {emptyPlaceholder}
      </div>
    );
  }

  return (
    <div className={`space-y-2 text-caption text-chrome select-text ${className}`}>
      {blocks}
    </div>
  );
});
SafeMarkdownPreview.displayName = 'SafeMarkdownPreview';
