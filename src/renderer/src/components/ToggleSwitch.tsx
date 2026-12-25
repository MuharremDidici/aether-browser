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
      className={`relative inline-flex items-center rounded-full border transition-[background-color,border-color,transform] duration-150 shrink-0 active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)] disabled:opacity-40 disabled:cursor-not-allowed ${
        isSm ? 'w-8 h-[18px]' : 'w-10 h-[22px]'
      } ${
        checked
          ? 'bg-[var(--aether-tonal-indigo)] border-transparent [.high-contrast_&]:border-[var(--aether-border-strong)] shadow-ae-rest'
          : 'bg-[var(--aether-switch-track-off,var(--aether-tonal-surface-highest))] border-[var(--aether-border-strong)] shadow-[inset_0_1px_2px_rgba(0,0,0,0.12)]'
      }`}
    >
      <span
        className={`block rounded-full transition-transform duration-150 ${
          checked
            ? 'bg-[var(--aether-tonal-on-indigo)] shadow-[0_1px_3px_rgba(0,0,0,0.28)]'
            : 'bg-[var(--aether-switch-thumb-off,var(--aether-tonal-surface-lowest))] shadow-[0_1px_3px_rgba(0,0,0,0.24)]'
        } ${
          isSm
            ? `w-3 h-3 ${
                checked
                  ? 'translate-x-[16px] rtl:-translate-x-[16px]'
                  : 'translate-x-[2px] rtl:-translate-x-[2px]'
              }`
            : `w-4 h-4 ${
                checked
                  ? 'translate-x-[20px] rtl:-translate-x-[20px]'
                  : 'translate-x-[2px] rtl:-translate-x-[2px]'
              }`
        }`}
      />
    </button>
  );
};
