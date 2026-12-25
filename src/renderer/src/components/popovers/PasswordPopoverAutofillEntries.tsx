import React from 'react';
import { Check, Copy, Dices, Loader2, Plus, Wand2 } from 'lucide-react';
import type { VaultEntrySummary } from '@shared/security-types';

interface PasswordPopoverAutofillEntriesProps {
  entries: VaultEntrySummary[];
  copiedTotpId: string | null;
  fillingGenerated: boolean;
  generating: boolean;
  onCopyTotp: (entryId: string) => void;
  onFillEntry: (entryId: string) => void;
  onGenerateAndFill: () => void;
  onQuickGenerate: () => void;
  onOpenNewEntry: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const PasswordPopoverAutofillEntries: React.FC<PasswordPopoverAutofillEntriesProps> = ({
  entries,
  copiedTotpId,
  fillingGenerated,
  generating,
  onCopyTotp,
  onFillEntry,
  onGenerateAndFill,
  onQuickGenerate,
  onOpenNewEntry,
  t,
}) => {
  if (entries.length > 0) {
    return (
      <div className="space-y-2">
        <div className="space-y-1.5 max-h-56 overflow-y-auto">
          {entries.map((entry) => {
            const initial = (entry.username || entry.title || entry.origin || '?')
              .trim()
              .charAt(0)
              .toUpperCase();
            return (
              <div
                key={entry.id}
                className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-ae-rest transition-colors"
              >
                <div className="flex-1 min-w-0 flex items-center gap-2.5">
                  <span className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-bold flex items-center justify-center shrink-0">
                    {initial}
                  </span>
                  <div className="min-w-0">
                    <div className="text-caption font-semibold truncate text-chrome">
                      {entry.username || entry.title || entry.origin}
                    </div>
                    <div className="text-micro text-chrome-muted truncate">
                      {entry.title && entry.title !== entry.username
                        ? entry.title
                        : entry.origin}
                    </div>
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  {entry.hasTotp && (
                    <button
                      type="button"
                      aria-label={`${t('vault.copy2fa')}: ${entry.username || entry.title || entry.origin}`}
                      title={t('vault.copy2fa')}
                      onClick={() => onCopyTotp(entry.id)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-mono font-semibold hover:opacity-90 transition-opacity"
                    >
                      {copiedTotpId === entry.id ? (
                        <Check className="w-3 h-3" />
                      ) : (
                        <Copy className="w-3 h-3" />
                      )}
                      {t('vault.totpBadge')}
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => onFillEntry(entry.id)}
                    className="inline-flex items-center justify-center px-2.5 py-1 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95"
                  >
                    {t('vault.fillBtn')}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
        <button
          type="button"
          disabled={fillingGenerated}
          onClick={onGenerateAndFill}
          className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-ae-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-micro font-medium text-accent shadow-ae-rest disabled:opacity-45 transition-colors"
        >
          {fillingGenerated ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
          ) : (
            <Wand2 className="w-3.5 h-3.5 shrink-0" />
          )}
          <span className="truncate">{t('vault.inlineGenerateAndFill')}</span>
        </button>
      </div>
    );
  }

  return (
    <div className="py-2 space-y-2.5 text-center">
      <div className="text-caption text-chrome-muted">{t('vault.noSiteLogins')}</div>
      <button
        type="button"
        disabled={fillingGenerated}
        onClick={onGenerateAndFill}
        className="w-full inline-flex items-center justify-center gap-1.5 py-1.5 px-2.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold hover:opacity-95 disabled:opacity-45"
      >
        {fillingGenerated ? (
          <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
        ) : (
          <Wand2 className="w-3.5 h-3.5 shrink-0" />
        )}
        <span className="truncate">{t('vault.inlineGenerateAndFill')}</span>
      </button>
      <div className="grid grid-cols-2 gap-1.5">
        <button
          type="button"
          onClick={onOpenNewEntry}
          className="aether-btn-secondary py-1.5 px-2.5 text-micro rounded-ae-md"
        >
          <Plus className="w-3.5 h-3.5 shrink-0" />
          <span className="truncate">{t('vault.newEntry')}</span>
        </button>
        <button
          type="button"
          disabled={generating}
          onClick={onQuickGenerate}
          className="aether-btn-secondary py-1.5 px-2.5 text-micro rounded-ae-md"
        >
          <Dices className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          <span className="truncate">{t('vault.generate')}</span>
        </button>
      </div>
    </div>
  );
};
