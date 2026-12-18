import React, { createContext, useContext, useEffect, useRef } from 'react';
import { fuzzyMatch } from '../../utils/format';

export interface SettingsSearchContextValue {
  query: string;
  focusedLabel: string;
  focusSeq: number;
}

export const SettingsSearchContext = createContext<SettingsSearchContextValue>({
  query: '',
  focusedLabel: '',
  focusSeq: 0,
});

function matchesSearchText(query: string, text?: string): boolean {
  const q = query.trim();
  if (!q || !text) return false;
  return text.toLowerCase().includes(q.toLowerCase()) || fuzzyMatch(q, text) > 0;
}

function isFocusedMatch(focusedLabel: string, text: string): boolean {
  const target = focusedLabel.trim().toLowerCase();
  if (!target) return false;
  return text.trim().toLowerCase() === target;
}

export const SectionTitle: React.FC<{
  title: string;
  desc: string;
  action?: React.ReactNode;
}> = ({ title, desc, action }) => (
  <div className="flex flex-wrap items-start justify-between gap-3 pb-1">
    <div className="space-y-1 min-w-0">
      <h2 className="font-display text-[22px] font-bold tracking-[-0.025em] text-chrome">{title}</h2>
      <p className="text-[13px] text-chrome-secondary leading-relaxed">{desc}</p>
    </div>
    {action && <div className="shrink-0">{action}</div>}
  </div>
);

export const SettingCard: React.FC<{
  title: string;
  description?: string;
  badge?: React.ReactNode;
  headerAction?: React.ReactNode;
  children: React.ReactNode;
}> = ({ title, description, badge, headerAction, children }) => {
  const { query, focusedLabel, focusSeq } = useContext(SettingsSearchContext);
  const sectionRef = useRef<HTMLElement>(null);
  const focused = focusSeq > 0 && isFocusedMatch(focusedLabel, title);
  const matched =
    Boolean(query.trim()) &&
    (matchesSearchText(query, title) || matchesSearchText(query, description));

  useEffect(() => {
    if (focused && sectionRef.current && typeof sectionRef.current.scrollIntoView === 'function') {
      sectionRef.current.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  }, [focused, focusSeq]);

  return (
    <section
      ref={sectionRef}
      data-setting-card-title={title}
      className={`rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5 transition-shadow ${
        focused
          ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
          : matched
            ? 'ring-1 ring-[var(--aether-tonal-indigo)]/55'
            : ''
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5 min-w-0">
          <div className="flex items-center gap-2 flex-wrap">
            <h3 className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
              {title}
            </h3>
            {badge}
          </div>
          {description && (
            <p className="text-[12px] text-chrome-secondary leading-relaxed">{description}</p>
          )}
        </div>
        {headerAction && <div className="shrink-0">{headerAction}</div>}
      </div>
      {children}
    </section>
  );
};

export const SettingRow: React.FC<{
  label: string;
  description?: string;
  badge?: React.ReactNode;
  children: React.ReactNode;
}> = ({ label, description, badge, children }) => {
  const { query, focusedLabel, focusSeq } = useContext(SettingsSearchContext);
  const rowRef = useRef<HTMLDivElement>(null);
  const focused = focusSeq > 0 && isFocusedMatch(focusedLabel, label);
  const matched =
    Boolean(query.trim()) &&
    (matchesSearchText(query, label) || matchesSearchText(query, description));

  useEffect(() => {
    if (focused && rowRef.current && typeof rowRef.current.scrollIntoView === 'function') {
      rowRef.current.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  }, [focused, focusSeq]);

  return (
    <div
      ref={rowRef}
      data-setting-row-label={label}
      className={`flex items-center justify-between gap-4 py-2.5 text-[13px] transition-colors ${
        focused
          ? 'bg-accent-soft rounded-xl px-2.5 -mx-2.5 ring-2 ring-[var(--aether-tonal-indigo)]'
          : matched
            ? 'bg-accent-soft/60 rounded-xl px-2.5 -mx-2.5'
            : ''
      }`}
    >
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="flex items-center gap-2 flex-wrap">
          <span className="text-chrome font-medium">{label}</span>
          {badge}
        </div>
        {description && (
          <p className="text-[11.5px] text-chrome-muted leading-snug">{description}</p>
        )}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
};
