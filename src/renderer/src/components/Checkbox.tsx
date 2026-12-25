import React, { useId } from 'react';
import { Check, Minus } from 'lucide-react';

export interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: React.ReactNode;
  description?: React.ReactNode;
  disabled?: boolean;
  indeterminate?: boolean;
  id?: string;
  ariaLabel?: string;
  className?: string;
}

export const Checkbox: React.FC<CheckboxProps> = ({
  checked,
  onChange,
  label,
  description,
  disabled = false,
  indeterminate = false,
  id,
  ariaLabel,
  className = '',
}) => {
  const isActive = checked || indeterminate;
  const fallbackId = useId();
  const controlId = id ?? fallbackId;
  const labelId = useId();
  const descId = useId();

  const box = (
    <button
      id={controlId}
      type="button"
      role="checkbox"
      aria-checked={indeterminate ? 'mixed' : checked}
      aria-label={ariaLabel}
      aria-labelledby={!ariaLabel && label ? labelId : undefined}
      aria-describedby={description ? descId : undefined}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        if (!disabled) onChange(!checked);
      }}
      className={`inline-flex items-center justify-center w-4 h-4 rounded-ae-sm border transition-[background-color,border-color] duration-ae-state shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)] disabled:opacity-45 disabled:cursor-not-allowed ${
        isActive
          ? 'bg-[var(--aether-tonal-indigo)] border-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] shadow-ae-rest'
          : 'bg-tonal-tile border-chrome-strong text-transparent hover:border-[var(--aether-tonal-indigo)]'
      }`}
    >
      {indeterminate ? (
        <Minus className="w-3 h-3 stroke-[2.5]" />
      ) : checked ? (
        <Check className="w-3 h-3 stroke-[2.5]" />
      ) : null}
    </button>
  );

  if (!label && !description) {
    return <span className={`inline-flex items-center ${className}`}>{box}</span>;
  }

  return (
    <label
      htmlFor={controlId}
      className={`flex items-start gap-2.5 select-none ${
        disabled ? 'opacity-50 cursor-not-allowed' : 'cursor-pointer'
      } ${className}`}
    >
      <span className="mt-[1px]">{box}</span>
      <span className="min-w-0 flex-1 space-y-0.5">
        {label && (
          <span id={labelId} className="block text-caption text-chrome leading-snug">
            {label}
          </span>
        )}
        {description && (
          <span id={descId} className="block text-micro text-chrome-muted leading-snug">
            {description}
          </span>
        )}
      </span>
    </label>
  );
};
