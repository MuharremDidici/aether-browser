import React from 'react';
import { Plus, SlidersHorizontal, VenetianMask } from 'lucide-react';

interface NtpHeaderProps {
  isPrivateMode: boolean;
  showClock: boolean;
  dateStr: string;
  timeStr: string;
  greeting: string;
  bentoEditing: boolean;
  onToggleBentoEditing: () => void;
  onOpenCustomize: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpHeader: React.FC<NtpHeaderProps> = ({
  isPrivateMode,
  showClock,
  dateStr,
  timeStr,
  greeting,
  bentoEditing,
  onToggleBentoEditing,
  onOpenCustomize,
  t,
}) => {
  if (isPrivateMode) {
    return (
      <div className="text-center space-y-2.5 select-none">
        <div className="w-12 h-12 mx-auto rounded-full bg-[var(--aether-private-bg)] border border-[var(--aether-private-border)] text-[var(--aether-private-fg)] flex items-center justify-center">
          <VenetianMask className="w-6 h-6" />
        </div>
        <div className="space-y-1">
          <h1 className="text-[22px] sm:text-[26px] font-semibold tracking-tight text-chrome">
            {t('private.ntpTitle')}
          </h1>
          <p className="text-[13px] text-chrome-secondary max-w-lg mx-auto leading-relaxed">
            {t('private.ntpSubtitle')}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-wrap items-end justify-between gap-4 select-none">
      {showClock ? (
        <div className="space-y-1">
          <div className="font-mono text-[11.5px] font-semibold tracking-wider text-[var(--aether-tonal-teal)] uppercase tabular-nums">
            {dateStr} · {timeStr}
          </div>
          <h1 className="font-display text-[28px] sm:text-[34px] font-bold tracking-[-0.03em] leading-tight text-chrome">
            {greeting}
          </h1>
        </div>
      ) : (
        <div />
      )}
      <div className="flex items-center gap-2 shrink-0">
        <button
          type="button"
          onClick={onToggleBentoEditing}
          className={`h-9 px-3.5 rounded-r-md text-[12.5px] font-medium inline-flex items-center gap-1.5 transition-colors ${
            bentoEditing
              ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
          }`}
        >
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span>{bentoEditing ? t('bento.doneEditing') : t('bento.customize')}</span>
        </button>
        <button
          type="button"
          onClick={onOpenCustomize}
          className="h-9 px-3.5 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[12.5px] font-semibold inline-flex items-center gap-1.5 transition-opacity"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>{t('bento.addWidget')}</span>
        </button>
      </div>
    </div>
  );
};
