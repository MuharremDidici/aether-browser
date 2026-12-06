import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Check, CheckSquare, Copy, Square } from 'lucide-react';

export function isSafeHttpUrl(rawUrl: string): boolean {
  const trimmed = rawUrl.trim();
  if (!/^https?:\/\//i.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

export function renderInlineMarkdown(
  text: string,
  onOpenLink?: (url: string) => void
): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRegex =
    /(`[^`\n]+`|\[[^\]\n]+\]\([^)\n]+\)|\*\*[^*\n]+\*\*|__[^_\n]+__|~~[^~\n]+~~|\*[^*\n]+\*|_[^_\n]+_)/g;
  let lastIndex = 0;
  let keyIdx = 0;

  for (const match of text.matchAll(tokenRegex)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      nodes.push(text.slice(lastIndex, idx));
    }
    const token = match[0] ?? '';

    if (token.startsWith('`') && token.endsWith('`') && token.length >= 2) {
      nodes.push(
        <code
          key={`ic-${keyIdx++}`}
          className="px-1.5 py-0.5 rounded-md bg-chrome-bg border border-chrome font-mono text-[11px] text-chrome"
        >
          {token.slice(1, -1)}
        </code>
      );
    } else if (token.startsWith('[')) {
      const sep = token.indexOf('](');
      const label = sep >= 0 ? token.slice(1, sep) : '';
      const url = sep >= 0 ? token.slice(sep + 2, -1).trim() : '';
      if (isSafeHttpUrl(url)) {
        nodes.push(
          <a
            key={`lnk-${keyIdx++}`}
            href={url}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => {
              if (onOpenLink) {
                e.preventDefault();
                onOpenLink(url);
              }
            }}
            className="text-accent underline underline-offset-2 hover:opacity-85 break-all"
          >
            {label}
          </a>
        );
      } else {
        nodes.push(token);
      }
    } else if (
      (token.startsWith('**') && token.endsWith('**')) ||
      (token.startsWith('__') && token.endsWith('__'))
    ) {
      nodes.push(
        <strong key={`b-${keyIdx++}`} className="font-semibold text-chrome">
          {token.slice(2, -2)}
        </strong>
      );
    } else if (token.startsWith('~~') && token.endsWith('~~')) {
      nodes.push(
        <del key={`del-${keyIdx++}`} className="line-through opacity-75">
          {token.slice(2, -2)}
        </del>
      );
    } else if (
      (token.startsWith('*') && token.endsWith('*')) ||
      (token.startsWith('_') && token.endsWith('_'))
    ) {
      nodes.push(
        <em key={`i-${keyIdx++}`} className="italic">
          {token.slice(1, -1)}
        </em>
      );
    } else {
      nodes.push(token);
    }

    lastIndex = idx + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }

  return nodes;
}

const FencedCodeBlock: React.FC<{ language: string; code: string; copyLabel: string }> = ({
  language,
  code,
  copyLabel,
}) => {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const handleCopy = async () => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(code);
        setCopied(true);
        if (timerRef.current !== null) window.clearTimeout(timerRef.current);
        timerRef.current = window.setTimeout(() => {
          timerRef.current = null;
          setCopied(false);
        }, 1600);
      }
    } catch {
      // ignore clipboard errors
    }
  };

  return (
    <div className="rounded-xl bg-chrome-bg border border-chrome overflow-hidden">
      <div className="flex items-center justify-between gap-2 px-2.5 py-1 border-b border-chrome bg-chrome-elevated/60 text-[10.5px] text-chrome-muted">
        <span className="font-mono font-medium truncate">{language || 'code'}</span>
        <button
          type="button"
          onClick={() => void handleCopy()}
          aria-label={copyLabel}
          title={copyLabel}
          className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md hover:bg-chrome-hover text-chrome-muted hover:text-chrome transition-colors shrink-0"
        >
          {copied ? (
            <>
              <Check className="w-3 h-3 text-[var(--aether-success-fg)]" />
              <span className="text-[10.5px] text-[var(--aether-success-fg)]">{copyLabel}</span>
            </>
          ) : (
            <>
              <Copy className="w-3 h-3" />
              <span className="text-[10.5px]">{copyLabel}</span>
            </>
          )}
        </button>
      </div>
      <pre className="p-2.5 overflow-x-auto text-[11.5px] leading-relaxed font-mono text-chrome">
        <code>{code}</code>
      </pre>
    </div>
  );
};

export interface SafeMarkdownPreviewProps {
  content: string;
  emptyPlaceholder?: string;
  onOpenLink?: (url: string) => void;
  copyLabel?: string;
  className?: string;
}

export const SafeMarkdownPreview: React.FC<SafeMarkdownPreviewProps> = ({
  content,
  emptyPlaceholder = '',
  onOpenLink,
  copyLabel = 'Copy',
  className = '',
}) => {
  const blocks = useMemo(() => {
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
            copyLabel={copyLabel}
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
            <h1 key={`h1-${key++}`} className="text-[15px] font-bold text-chrome pt-1 tracking-tight">
              {renderInlineMarkdown(text, onOpenLink)}
            </h1>
          );
        } else if (level === 2) {
          out.push(
            <h2 key={`h2-${key++}`} className="text-[13.5px] font-semibold text-chrome pt-0.5">
              {renderInlineMarkdown(text, onOpenLink)}
            </h2>
          );
        } else {
          out.push(
            <h3 key={`h3-${key++}`} className="text-[12.5px] font-semibold text-chrome">
              {renderInlineMarkdown(text, onOpenLink)}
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

      if (trimmed.startsWith('> ')) {
        const quoteLines: string[] = [];
        while (i < lines.length && (lines[i] ?? '').trim().startsWith('> ')) {
          quoteLines.push((lines[i] ?? '').trim().slice(2));
          i++;
        }
        out.push(
          <blockquote
            key={`bq-${key++}`}
            className="border-l-2 border-[var(--aether-accent)] pl-2.5 text-chrome-secondary italic space-y-1"
          >
            {quoteLines.map((ql, idx) => (
              <p key={idx}>{renderInlineMarkdown(ql, onOpenLink)}</p>
            ))}
          </blockquote>
        );
        continue;
      }

      // Safe Markdown Task List (- [ ] / - [x])
      if (/^[-*+]\s+\[([ xX])\]\s+/.test(trimmed)) {
        const tasks: Array<{ checked: boolean; text: string }> = [];
        while (i < lines.length) {
          const m = /^[-*+]\s+\[([ xX])\]\s+(.*)$/.exec((lines[i] ?? '').trim());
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
                  {renderInlineMarkdown(task.text, onOpenLink)}
                </span>
              </li>
            ))}
          </ul>
        );
        continue;
      }

      if (/^[-*+]\s+/.test(trimmed)) {
        const items: string[] = [];
        while (i < lines.length && /^[-*+]\s+/.test((lines[i] ?? '').trim())) {
          items.push((lines[i] ?? '').trim().replace(/^[-*+]\s+/, ''));
          i++;
        }
        out.push(
          <ul key={`ul-${key++}`} className="list-disc pl-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, onOpenLink)}</li>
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
          <ol key={`ol-${key++}`} className="list-decimal pl-5 space-y-1">
            {items.map((item, idx) => (
              <li key={idx}>{renderInlineMarkdown(item, onOpenLink)}</li>
            ))}
          </ol>
        );
        continue;
      }

      const paraLines: string[] = [trimmed];
      i++;
      while (
        i < lines.length &&
        (lines[i] ?? '').trim() !== '' &&
        !/^(#{1,6}\s+|```|>\s+|[-*+]\s+|\d+\.\s+|-{3,}$|\*{3,}$)/.test(
          (lines[i] ?? '').trim()
        )
      ) {
        paraLines.push((lines[i] ?? '').trim());
        i++;
      }
      out.push(
        <p key={`p-${key++}`} className="leading-relaxed">
          {renderInlineMarkdown(paraLines.join(' '), onOpenLink)}
        </p>
      );
    }

    return out;
  }, [content, onOpenLink, copyLabel]);

  if (!content.trim()) {
    return (
      <div className={`text-[12px] text-chrome-muted italic ${className}`}>
        {emptyPlaceholder}
      </div>
    );
  }

  return (
    <div className={`space-y-2 text-[12.5px] text-chrome select-text ${className}`}>
      {blocks}
    </div>
  );
};
