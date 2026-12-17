import React from 'react';

export const SectionTitle: React.FC<{
  title: string;
  desc: string;
  action?: React.ReactNode;
}> = ({ title, desc, action }) => (
  <div className="flex flex-wrap items-start justify-between gap-3 pb-1">
    <div className="space-y-0.5 min-w-0">
      <h2 className="text-[20px] font-semibold tracking-[-0.02em] text-chrome">{title}</h2>
      <p className="text-[12.5px] text-chrome-secondary leading-relaxed">{desc}</p>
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
}> = ({ title, description, badge, headerAction, children }) => (
  <section className="rounded-[12px] bg-chrome-surface border border-chrome p-4 sm:p-5 space-y-3">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="space-y-0.5 min-w-0">
        <div className="flex items-center gap-2 flex-wrap">
          <h3 className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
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

export const SettingRow: React.FC<{
  label: string;
  description?: string;
  badge?: React.ReactNode;
  children: React.ReactNode;
}> = ({ label, description, badge, children }) => (
  <div className="flex items-center justify-between gap-4 py-2.5 text-[13px]">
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
