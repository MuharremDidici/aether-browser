import React from 'react';

export interface PageHeaderProps {
  icon: React.ReactNode;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  badge?: React.ReactNode;
  actions?: React.ReactNode;
  compact?: boolean;
  className?: string;
}

export const PageHeader: React.FC<PageHeaderProps> = ({
  icon,
  title,
  subtitle,
  badge,
  actions,
  compact = false,
  className = '',
}) => (
  <header
    className={`flex flex-wrap items-center justify-between gap-3 shrink-0 ${className}`}
  >
    <div className="flex items-center gap-3 min-w-0">
      <div className="w-9 h-9 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
        {icon}
      </div>
      <div className="min-w-0">
        <div className="flex items-center gap-2 flex-wrap">
          <h1
            className={`font-display ${
              compact ? 'text-title' : 'text-heading'
            } font-bold tracking-[-0.025em] text-chrome truncate`}
          >
            {title}
          </h1>
          {badge}
        </div>
        {subtitle !== undefined && (
          <p className="text-caption text-chrome-secondary leading-snug mt-0.5">
            {subtitle}
          </p>
        )}
      </div>
    </div>
    {actions && <div className="flex items-center gap-2 shrink-0 flex-wrap">{actions}</div>}
  </header>
);
