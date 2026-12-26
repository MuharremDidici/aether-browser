import React from 'react';
import type { LucideIcon, LucideProps } from 'lucide-react';

export const CHROME_ICON_STROKE_WIDTH = 1.75;

export interface ChromeIconProps extends Omit<LucideProps, 'ref'> {
  icon: LucideIcon;
  /** Accessible label for standalone semantic icons; defaults to decorative `aria-hidden="true"`. */
  label?: string;
}

/**
 * Canonical zero-overhead Lucide icon wrapper standardizing browser chrome icons
 * onto a uniform `1.75` stroke weight and decorative `aria-hidden="true"` default.
 */
export const ChromeIcon: React.FC<ChromeIconProps> = React.memo(
  ({
    icon: Icon,
    size = 16,
    strokeWidth = CHROME_ICON_STROKE_WIDTH,
    label,
    className = 'shrink-0',
    'aria-hidden': ariaHidden,
    ...rest
  }) => (
    <Icon
      size={size}
      strokeWidth={strokeWidth}
      aria-label={label}
      aria-hidden={label ? ariaHidden : (ariaHidden ?? true)}
      role={label ? 'img' : undefined}
      className={className}
      {...rest}
    />
  )
);

ChromeIcon.displayName = 'ChromeIcon';
