import React, { forwardRef } from 'react';

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'tonal' | 'pill';
export type ButtonSize = 'xs' | 'sm' | 'md' | 'lg' | 'icon';

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  active?: boolean;
  fullWidth?: boolean;
}

const BASE_CLASSES =
  'inline-flex items-center justify-center select-none whitespace-nowrap transition-[background-color,border-color,color,opacity,box-shadow,transform] duration-ae-micro ease-ae-out active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-45 disabled:pointer-events-none disabled:cursor-not-allowed';

const VARIANT_CLASSES: Record<ButtonVariant, { idle: string; active: string }> = {
  primary: {
    idle: 'bg-tonal-indigo text-tonal-on-indigo border border-transparent font-semibold shadow-ae-rest hover:bg-tonal-indigo-hover',
    active:
      'bg-tonal-indigo-hover text-tonal-on-indigo border border-transparent font-semibold shadow-ae-rest ring-2 ring-accent',
  },
  secondary: {
    idle: 'bg-chrome-elevated text-chrome border border-chrome font-medium hover:bg-chrome-hover hover:border-chrome-strong',
    active: 'bg-accent-soft text-accent border border-accent font-semibold',
  },
  ghost: {
    idle: 'bg-transparent text-chrome-muted border border-transparent font-medium hover:bg-chrome-hover hover:text-chrome',
    active: 'bg-accent-soft text-accent border border-transparent font-medium hover:bg-accent-soft',
  },
  danger: {
    idle: 'bg-status-danger-bg text-status-danger-fg border border-status-danger-border font-semibold hover:opacity-90',
    active:
      'bg-status-danger-bg text-status-danger-fg border border-status-danger-border font-semibold ring-2 ring-status-danger-fg',
  },
  tonal: {
    idle: 'bg-tonal-surface text-chrome border border-transparent font-medium hover:bg-tonal-surface-high',
    active: 'bg-tonal-tile text-accent border border-chrome font-semibold shadow-ae-rest',
  },
  pill: {
    idle: 'rounded-ae-pill bg-tonal-surface text-chrome-secondary border border-chrome font-medium hover:bg-tonal-tile hover:text-chrome',
    active: 'rounded-ae-pill bg-accent-soft text-accent border border-accent font-semibold',
  },
};

const SIZE_CLASSES: Record<ButtonSize, { defaultRadius: string; dims: string }> = {
  xs: { defaultRadius: 'rounded-ae-sm', dims: 'h-6 px-2 text-micro gap-1' },
  sm: { defaultRadius: 'rounded-ae-md', dims: 'h-7 px-2.5 text-caption gap-1.5' },
  md: { defaultRadius: 'rounded-ae-lg', dims: 'h-8 px-3.5 text-caption gap-1.5' },
  lg: { defaultRadius: 'rounded-ae-lg', dims: 'h-9 px-4 text-body gap-2' },
  icon: { defaultRadius: 'rounded-ae-md', dims: 'h-7 w-7 p-0 shrink-0' },
};

/**
 * Canonical accessible button primitive for Aether Browser chrome, popovers, and dialogs.
 * Defaults to `type="button"`, tokenized focus rings, zero backdrop blur, and explicit compositor-safe transitions.
 */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  (
    {
      type = 'button',
      variant = 'secondary',
      size = 'md',
      active = false,
      fullWidth = false,
      className = '',
      children,
      ...rest
    },
    ref
  ) => {
    const variantStyle = active ? VARIANT_CLASSES[variant].active : VARIANT_CLASSES[variant].idle;
    const sizeSpec = SIZE_CLASSES[size];
    const radiusClass = variant === 'pill' ? '' : sizeSpec.defaultRadius;
    const widthClass = fullWidth ? 'w-full' : '';

    return (
      <button
        ref={ref}
        type={type}
        data-active={active ? 'true' : undefined}
        className={`${BASE_CLASSES} ${radiusClass} ${sizeSpec.dims} ${variantStyle} ${widthClass} ${className}`.trim()}
        {...rest}
      >
        {children}
      </button>
    );
  }
);

Button.displayName = 'Button';
