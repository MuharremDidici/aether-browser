import React from 'react';

export interface ToggleSwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
  size?: 'sm' | 'md';
}

export const ToggleSwitch: React.FC<ToggleSwitchProps> = ({
  checked,
  onChange,
  disabled = false,
  ariaLabel,
  size = 'md',
}) => {
  const isSm = size === 'sm';
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex items-center rounded-full transition-colors shrink-0 active:scale-95 disabled:opacity-40 disabled:cursor-not-allowed ${
        isSm ? 'w-8 h-4.5' : 'w-10 h-6'
      } ${checked ? 'bg-accent' : 'bg-chrome-elevated border border-chrome'}`}
      style={isSm ? { width: '32px', height: '18px' } : undefined}
    >
      <span
        className={`block rounded-full shadow-sm transition-transform ${
          checked ? 'bg-[var(--aether-accent-fg)]' : 'bg-chrome-muted'
        } ${
          isSm
            ? `w-3 h-3 ${checked ? 'translate-x-[16px]' : 'translate-x-[2px]'}`
            : `w-4 h-4 ${checked ? 'translate-x-[20px]' : 'translate-x-[3px]'}`
        }`}
      />
    </button>
  );
};
