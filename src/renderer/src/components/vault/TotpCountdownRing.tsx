import React from 'react';

export const TotpCountdownRing: React.FC<{
  remainingSecs: number;
  period: number;
  size?: number;
}> = ({ remainingSecs, period, size = 26 }) => {
  const safePeriod = Math.max(1, period || 30);
  const ratio = Math.max(0, Math.min(1, remainingSecs / safePeriod));
  const stroke = 2.5;
  const r = (size - stroke) / 2;
  const circumference = 2 * Math.PI * r;
  const dashOffset = circumference * (1 - ratio);
  const urgent = remainingSecs <= 5;

  return (
    <div
      className="relative inline-flex items-center justify-center shrink-0"
      style={{ width: size, height: size }}
    >
      <svg width={size} height={size} className="-rotate-90" aria-hidden="true">
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke="var(--aether-border-strong)"
          strokeWidth={stroke}
        />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke={urgent ? 'var(--aether-danger-fg)' : 'var(--aether-success-fg)'}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={circumference}
          strokeDashoffset={dashOffset}
          className="transition-[stroke-dashoffset] duration-300"
        />
      </svg>
      <span
        className={`absolute text-[9px] font-mono font-bold tabular-nums ${
          urgent ? 'text-[var(--aether-danger-fg)]' : 'text-chrome-muted'
        }`}
      >
        {remainingSecs}
      </span>
    </div>
  );
};
