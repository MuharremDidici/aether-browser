import React, { useCallback, useEffect, useState } from 'react';

export const TotpCountdownRing: React.FC<{
  remainingSecs?: number;
  expiresAtMs?: number;
  period: number;
  size?: number;
}> = React.memo(({ remainingSecs, expiresAtMs, period, size = 26 }) => {
  const safePeriod = Math.max(1, period || 30);

  const computeRemaining = useCallback(() => {
    if (typeof expiresAtMs === 'number' && expiresAtMs > 0) {
      return Math.max(0, Math.min(safePeriod, Math.ceil((expiresAtMs - Date.now()) / 1000)));
    }
    return Math.max(0, remainingSecs ?? safePeriod);
  }, [expiresAtMs, remainingSecs, safePeriod]);

  const [liveRemaining, setLiveRemaining] = useState<number>(computeRemaining);

  useEffect(() => {
    setLiveRemaining(computeRemaining());
    if (typeof expiresAtMs !== 'number' || expiresAtMs <= 0) return;

    let timer: number | null = null;
    let cancelled = false;

    const tick = () => {
      if (cancelled) return;
      setLiveRemaining(computeRemaining());
      const nowMs = Date.now();
      const delay = 1000 - (nowMs % 1000) + 15;
      timer = window.setTimeout(tick, delay);
    };

    const nowMs = Date.now();
    timer = window.setTimeout(tick, 1000 - (nowMs % 1000) + 15);
    return () => {
      cancelled = true;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [expiresAtMs, computeRemaining]);

  const ratio = Math.max(0, Math.min(1, liveRemaining / safePeriod));
  const stroke = 2.5;
  const r = (size - stroke) / 2;
  const circumference = 2 * Math.PI * r;
  const dashOffset = circumference * (1 - ratio);
  const urgent = liveRemaining <= 5;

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
          stroke="var(--aether-tonal-surface-highest, var(--aether-border-strong))"
          strokeWidth={stroke}
        />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke={urgent ? 'var(--aether-danger-fg)' : 'var(--aether-tonal-teal)'}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={circumference}
          strokeDashoffset={dashOffset}
          className="transition-[stroke-dashoffset] duration-300"
        />
      </svg>
      <span
        className={`absolute text-[11px] leading-none font-mono font-bold tabular-nums ${
          urgent ? 'text-[var(--aether-danger-fg)]' : 'text-[var(--aether-tonal-teal)]'
        }`}
      >
        {liveRemaining}
      </span>
    </div>
  );
});
TotpCountdownRing.displayName = 'TotpCountdownRing';
