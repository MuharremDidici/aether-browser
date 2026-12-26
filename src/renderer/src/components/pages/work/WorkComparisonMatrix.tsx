import React from 'react';
import { ExternalLink, Table2 } from 'lucide-react';
import type { WorkCanvas, WorkSourceCitation } from '@shared/types';
import { getHostname } from '../../../utils/format';
import { isSafeHttpUrl } from '../../../utils/navigation';
import { EmptyState } from '../../ui/EmptyState';
import { formatCompactUrl, urlsMatch } from './workCanvasUtils';

interface WorkComparisonMatrixProps {
  canvas: WorkCanvas | null;
  hasAnyRowUrl: boolean;
  onOpenUrl: (rawUrl: string, preferredTabId?: string) => void;
  onOpenCitation: (citation: WorkSourceCitation) => void;
  tl: (key: string, fallback: string) => string;
}

export const WorkComparisonMatrix: React.FC<WorkComparisonMatrixProps> = ({
  canvas,
  hasAnyRowUrl,
  onOpenUrl,
  onOpenCitation,
  tl,
}) => (
  <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3 min-w-0">
    <div className="flex items-center gap-2">
      <Table2 aria-hidden="true" className="w-4 h-4 text-tonal-indigo shrink-0" />
      <h2 className="text-subhead font-bold text-chrome truncate">
        {canvas?.title || tl('work.canvasTitle', 'Comparison Matrix')}
      </h2>
    </div>

    {!canvas || canvas.columns.length === 0 || canvas.rows.length === 0 ? (
      <EmptyState
        compact
        icon={<Table2 aria-hidden="true" className="w-5 h-5" />}
        title={tl('work.emptyCanvasTitle', 'No comparison canvas yet')}
        description={tl(
          'work.emptyCanvasDescription',
          'Select open tabs, describe your research goal, and start an expedition to synthesize a cited matrix.'
        )}
      />
    ) : (
      <div className="overflow-x-auto">
        <table
          data-testid="work-comparison-table"
          className="w-full text-start border-collapse text-caption"
        >
          <thead>
            <tr className="border-b border-chrome">
              <th className="py-2 pe-3 font-medium text-caption text-chrome-muted whitespace-nowrap">
                {tl('work.entityColumn', 'Entity')}
              </th>
              {canvas.columns.map((col) => (
                <th
                  key={col}
                  className="py-2 px-3 font-medium text-caption text-chrome-muted whitespace-nowrap"
                >
                  {col}
                </th>
              ))}
              {hasAnyRowUrl && (
                <th className="py-2 ps-3 font-medium text-caption text-chrome-muted whitespace-nowrap">
                  {tl('work.linkColumn', 'Link')}
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {canvas.rows.map((row, rowIdx) => {
              const safeRowUrl = row.url ? isSafeHttpUrl(row.url) : null;
              const rowQuote =
                row.cells
                  .flatMap((c) => c.citations)
                  .find((c) => safeRowUrl && urlsMatch(c.url, safeRowUrl) && c.quote?.trim())
                  ?.quote?.trim() || '';
              return (
                <tr
                  key={`${row.entity}-${rowIdx}`}
                  className="border-b border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)] last:border-b-0 align-top"
                >
                  <td className="py-2.5 pe-3 font-semibold text-chrome max-w-[280px]">
                    {safeRowUrl ? (
                      <button
                        type="button"
                        title={safeRowUrl}
                        onClick={() => onOpenUrl(safeRowUrl)}
                        className="group inline-flex items-start gap-1.5 text-start text-chrome hover:text-tonal-indigo hover:underline transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 rounded-ae-sm"
                      >
                        <span className="break-words">{row.entity}</span>
                        <ExternalLink
                          aria-hidden="true"
                          className="w-3 h-3 shrink-0 mt-0.5 opacity-60 group-hover:opacity-100"
                        />
                      </button>
                    ) : (
                      <span className="break-words">{row.entity}</span>
                    )}
                  </td>
                  {canvas.columns.map((col, colIdx) => {
                    const cell = row.cells[colIdx];
                    const visibleCitations =
                      cell?.citations?.filter(
                        (citation) =>
                          !(colIdx === 0 && safeRowUrl && urlsMatch(citation.url, safeRowUrl))
                      ) ?? [];
                    return (
                      <td key={col} className="py-2.5 px-3 text-chrome-secondary min-w-[160px]">
                        <div className="space-y-1.5">
                          <div className="break-words">{cell?.value || '—'}</div>
                          {visibleCitations.length > 0 && (
                            <div className="flex flex-wrap gap-1">
                              {visibleCitations.map((citation, cIdx) => {
                                const safe = isSafeHttpUrl(citation.url);
                                return (
                                  <button
                                    key={`${citation.tabId}-${citation.url}-${cIdx}`}
                                    type="button"
                                    disabled={!safe}
                                    title={citation.quote || citation.url}
                                    onClick={() => onOpenCitation(citation)}
                                    className="inline-flex items-center gap-1 max-w-[200px] px-1.5 py-0.5 rounded-full bg-tonal-tile hover:bg-tonal-teal-soft hover:text-tonal-on-teal-soft text-micro text-chrome-secondary transition-colors disabled:opacity-45"
                                  >
                                    <ExternalLink aria-hidden="true" className="w-2.5 h-2.5 shrink-0" />
                                    <span className="truncate">
                                      {citation.title?.trim() || getHostname(citation.url)}
                                    </span>
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      </td>
                    );
                  })}
                  {hasAnyRowUrl && (
                    <td className="py-2.5 ps-3 whitespace-nowrap">
                      {safeRowUrl ? (
                        <button
                          type="button"
                          data-testid={`work-row-link-${rowIdx}`}
                          title={rowQuote ? `${rowQuote}\n${safeRowUrl}` : safeRowUrl}
                          onClick={() => onOpenUrl(safeRowUrl)}
                          className="inline-flex items-center gap-1 max-w-[220px] px-2 py-1 rounded-full bg-tonal-tile hover:bg-tonal-teal-soft hover:text-tonal-on-teal-soft font-mono text-micro text-chrome-secondary transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
                        >
                          <ExternalLink aria-hidden="true" className="w-3 h-3 shrink-0" />
                          <span className="truncate">{formatCompactUrl(safeRowUrl)}</span>
                        </button>
                      ) : (
                        <span className="text-chrome-muted">—</span>
                      )}
                    </td>
                  )}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    )}
  </section>
);
