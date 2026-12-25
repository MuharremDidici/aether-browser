import React from 'react';
import type { ColumnWidth, InlineNode, ReaderBlock, ReaderFont } from './readerTypes';

function renderInlineNodes(
  nodes: InlineNode[],
  onOpenLink: (href: string) => void
): React.ReactNode[] {
  return nodes.map((n, idx) => {
    switch (n.kind) {
      case 'strong':
        return (
          <strong key={idx} className="font-semibold">
            {renderInlineNodes(n.children, onOpenLink)}
          </strong>
        );
      case 'em':
        return (
          <em key={idx} className="italic">
            {renderInlineNodes(n.children, onOpenLink)}
          </em>
        );
      case 'code':
        return (
          <code
            key={idx}
            className="px-1.5 py-0.5 rounded-ae-xs bg-[var(--reader-pill)] border border-[var(--reader-border)] font-mono text-[0.86em]"
          >
            {n.text}
          </code>
        );
      case 'link':
        return (
          <a
            key={idx}
            href={n.href}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => {
              e.preventDefault();
              onOpenLink(n.href);
            }}
            className="text-accent underline underline-offset-2 hover:opacity-85 break-words"
          >
            {renderInlineNodes(n.children, onOpenLink)}
          </a>
        );
      case 'text':
      default:
        return <React.Fragment key={idx}>{n.text}</React.Fragment>;
    }
  });
}

const WIDTH_CLASS: Record<ColumnWidth, string> = {
  narrow: 'max-w-xl',
  medium: 'max-w-2xl',
  wide: 'max-w-4xl',
};

function getFontStyle(fontFamily: ReaderFont): React.CSSProperties {
  if (fontFamily === 'serif') {
    return { fontFamily: 'Georgia, Cambria, "Times New Roman", serif' };
  }
  if (fontFamily === 'mono') {
    return { fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace' };
  }
  if (fontFamily === 'dyslexic') {
    return {
      fontFamily: "'OpenDyslexic', 'Verdana', 'Tahoma', sans-serif",
      letterSpacing: '0.03em',
    };
  }
  return { fontFamily: 'Inter, "Segoe UI", system-ui, sans-serif' };
}

export const ReaderArticleBody: React.FC<{
  articleRef: React.RefObject<HTMLElement | null>;
  title: string;
  byline?: string;
  siteName?: string;
  blocks: ReaderBlock[];
  columnWidth: ColumnWidth;
  fontSize: number;
  lineHeight: number;
  fontFamily: ReaderFont;
  onScroll: (e: React.UIEvent<HTMLElement>) => void;
  onOpenLink: (href: string) => void;
}> = ({
  articleRef,
  title,
  byline,
  siteName,
  blocks,
  columnWidth,
  fontSize,
  lineHeight,
  fontFamily,
  onScroll,
  onOpenLink,
}) => {
  return (
    <article
      ref={articleRef}
      onScroll={onScroll}
      className="flex-1 overflow-y-auto px-6 py-10"
    >
      <div
        className={`${WIDTH_CLASS[columnWidth]} mx-auto select-text`}
        style={{
          fontSize: `${fontSize}px`,
          lineHeight,
          ...getFontStyle(fontFamily),
        }}
      >
        <h1 className="text-display font-bold tracking-tight mb-3 leading-tight">{title}</h1>
        {(byline || siteName) && (
          <div className="text-subhead opacity-70 mb-8 pb-4 border-b border-[var(--reader-border)]">
            {[byline, siteName].filter(Boolean).join(' • ')}
          </div>
        )}

        <div className="space-y-4">
          {blocks.map((block, idx) => {
            switch (block.tag) {
              case 'h1':
                return (
                  <h2 key={idx} className="text-heading font-bold tracking-tight pt-4">
                    {renderInlineNodes(block.nodes, onOpenLink)}
                  </h2>
                );
              case 'h2':
                return (
                  <h2 key={idx} className="text-title font-bold tracking-tight pt-3">
                    {renderInlineNodes(block.nodes, onOpenLink)}
                  </h2>
                );
              case 'h3':
                return (
                  <h3 key={idx} className="text-subhead font-semibold pt-2">
                    {renderInlineNodes(block.nodes, onOpenLink)}
                  </h3>
                );
              case 'blockquote':
                return (
                  <blockquote
                    key={idx}
                    className="ps-4 border-s-4 border-accent/60 italic opacity-85 my-4"
                  >
                    {renderInlineNodes(block.nodes, onOpenLink)}
                  </blockquote>
                );
              case 'pre':
                return (
                  <pre
                    key={idx}
                    className="p-4 rounded-ae-lg bg-[var(--reader-pill)] overflow-x-auto text-[0.85em] font-mono leading-snug"
                  >
                    <code>{block.plainText}</code>
                  </pre>
                );
              case 'ul':
                return (
                  <ul key={idx} className="list-disc ps-6 space-y-1.5 my-2">
                    {block.items.map((item, itemIdx) => (
                      <li key={itemIdx}>{renderInlineNodes(item.nodes, onOpenLink)}</li>
                    ))}
                  </ul>
                );
              case 'ol':
                return (
                  <ol key={idx} className="list-decimal ps-6 space-y-1.5 my-2">
                    {block.items.map((item, itemIdx) => (
                      <li key={itemIdx}>{renderInlineNodes(item.nodes, onOpenLink)}</li>
                    ))}
                  </ol>
                );
              case 'li':
                return (
                  <div key={idx} className="flex gap-2.5 ps-2">
                    <span className="opacity-60 select-none">•</span>
                    <span>{renderInlineNodes(block.nodes, onOpenLink)}</span>
                  </div>
                );
              case 'img':
                return (
                  <figure key={idx} className="my-5 space-y-1.5">
                    <img
                      src={block.src}
                      alt={block.alt}
                      loading="lazy"
                      className="max-w-full max-h-[520px] rounded-ae-lg mx-auto object-contain"
                    />
                    {block.alt && (
                      <figcaption className="text-center text-caption opacity-70">
                        {block.alt}
                      </figcaption>
                    )}
                  </figure>
                );
              default:
                return <p key={idx}>{renderInlineNodes(block.nodes, onOpenLink)}</p>;
            }
          })}
        </div>
      </div>
    </article>
  );
};
