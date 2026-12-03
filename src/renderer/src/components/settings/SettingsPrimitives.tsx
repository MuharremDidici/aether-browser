import React from 'react';

export const SectionTitle: React.FC<{ title: string; desc: string }> = ({ title, desc }) => (
  <div>
    <h2 className="text-lg font-bold">{title}</h2>
    <p className="text-[12px] text-chrome-muted">{desc}</p>
  </div>
);

export const SettingCard: React.FC<{ title: string; children: React.ReactNode }> = ({
  title,
  children,
}) => (
  <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3">
    <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
      {title}
    </div>
    {children}
  </div>
);

export const SettingRow: React.FC<{ label: string; children: React.ReactNode }> = ({
  label,
  children,
}) => (
  <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
    <span>{label}</span>
    {children}
  </div>
);
