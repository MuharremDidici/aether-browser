import React from 'react';
import { SlidersHorizontal, VenetianMask } from 'lucide-react';

interface NtpHeaderProps {
  isPrivateMode: boolean;
  hasWallpaper?: boolean;
  showClock: boolean;
  dateStr: string;
  timeStr: string;
  greeting: string;
  bentoEditing: boolean;
  onToggleBentoEditing: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpHeader: React.FC<NtpHeaderProps> = ({
  isPrivateMode,
  hasWallpaper = false,
  showClock,
  dateStr,
  timeStr,
  greeting,
  bentoEditing,
  onToggleBentoEditing,
  t,
}) => {
  if (isPrivateMode) {
    return (
      <div className="text-center space-y-2.5 select-none">
        <div className="w-12 h-12 mx-auto rounded-ae-pill bg-status-private-bg border border-status-private-border text-status-private-fg flex items-center justify-center">
          <VenetianMask className="w-6 h-6" />
        </div>
        <div className="space-y-1">
          <h1 className="text-heading font-semibold tracking-tight text-chrome">
            {t('private.ntpTitle')}
          </h1>
          <p className="text-body text-chrome-secondary max-w-lg mx-auto leading-relaxed">
            {t('private.ntpSubtitle')}
          </p>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-wrap items-end justify-between gap-4 select-none">
      {showClock ? (
        <div
          className={`space-y-1 ${
            hasWallpaper ? 'rounded-ae-xl bg-tonal-surface-low px-4 py-2.5' : ''
          }`}
        >
          <div className="text-caption font-medium text-chrome-secondary tabular-nums">
            {dateStr} · {timeStr}
          </div>
          <h1 className="font-display text-display font-bold tracking-[-0.03em] leading-tight text-chrome">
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
          className={`h-9 px-3.5 rounded-ae-md text-caption font-medium inline-flex items-center gap-1.5 transition-colors ${
            bentoEditing
              ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
              : 'bg-tonal-surface-low hover:bg-tonal-surface text-chrome-secondary'
          }`}
        >
          <SlidersHorizontal className="w-3.5 h-3.5" />
          <span>{bentoEditing ? t('bento.doneEditing') : t('bento.customize')}</span>
        </button>
      </div>
    </div>
  );
};
