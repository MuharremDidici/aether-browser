import React from 'react';

export interface EmptyStateProps {
  icon: React.ReactNode;
  title: React.ReactNode;
  description?: React.ReactNode;
  action?: React.ReactNode;
  compact?: boolean;
  className?: string;
}

export const EmptyState: React.FC<EmptyStateProps> = ({
  icon,
  title,
  description,
  action,
  compact = false,
  className = '',
}) => (
  <div
    className={`flex flex-col items-center justify-center text-center ${
      compact ? 'py-8 px-4 gap-2.5' : 'py-14 px-6 gap-3'
    } ${className}`}
  >
    <div
      className={`${
        compact ? 'w-10 h-10' : 'w-11 h-11'
      } rounded-ae-lg bg-tonal-tile text-chrome-muted shadow-ae-rest flex items-center justify-center shrink-0`}
    >
      {icon}
    </div>
    <div className="space-y-1 max-w-sm">
      <div className="font-display text-subhead font-semibold text-chrome">{title}</div>
      {description !== undefined && (
        <p className="text-caption text-chrome-muted leading-relaxed">{description}</p>
      )}
    </div>
    {action && <div className="pt-1">{action}</div>}
  </div>
);
