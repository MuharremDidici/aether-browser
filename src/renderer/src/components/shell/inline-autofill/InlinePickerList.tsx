import React from 'react';
import {
  Check,
  CreditCard,
  ExternalLink,
  KeyRound,
  MapPin,
  Wand2,
} from 'lucide-react';
import type {
  InlineAutofillKind,
  VaultAddress,
  VaultCardSummary,
  VaultEntrySummary,
} from '@shared/security-types';

interface InlinePickerItem {
  id: string;
  title: string;
  subtitle?: string;
  hasTotp?: boolean;
}

export function buildPickerItems(
  kind: InlineAutofillKind,
  entries: VaultEntrySummary[],
  cards: VaultCardSummary[],
  addresses: VaultAddress[]
): InlinePickerItem[] {
  if (kind === 'card') {
    return cards.map((card) => ({
      id: card.id,
      title: `${card.label || card.brand} •••• ${card.last4}`,
      subtitle: card.cardholderName || undefined,
    }));
  }
  if (kind === 'address') {
    return addresses.map((addr) => ({
      id: addr.id,
      title: addr.label || addr.fullName,
      subtitle: addr.line1 || addr.city || addr.email || undefined,
    }));
  }
  return entries.map((entry) => ({
    id: entry.id,
    title: entry.username || entry.title,
    subtitle: entry.username && entry.title && entry.title !== entry.username ? entry.title : undefined,
    hasTotp: Boolean(entry.hasTotp),
  }));
}

interface InlinePickerListProps {
  kind: InlineAutofillKind;
  items: InlinePickerItem[];
  activeIndex: number;
  copiedTotpId: string | null;
  onHoverIndex: (idx: number) => void;
  onFillItem: (itemId?: string) => void;
  onCopyTotp: (entryId: string) => void;
  onGeneratePassword: () => void;
  onManageVault: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const InlinePickerList: React.FC<InlinePickerListProps> = ({
  kind,
  items,
  activeIndex,
  copiedTotpId,
  onHoverIndex,
  onFillItem,
  onCopyTotp,
  onGeneratePassword,
  onManageVault,
  t,
}) => {
  const ItemIcon = kind === 'card' ? CreditCard : kind === 'address' ? MapPin : KeyRound;
  const fallbackFillLabel =
    kind === 'card'
      ? t('vault.inlineFillCard')
      : kind === 'address'
        ? t('vault.inlineFillAddress')
        : t('vault.inlineFillLogin');

  if (items.length === 0) {
    return (
      <div className="space-y-2.5">
        <p className="text-micro text-chrome-secondary px-1 py-1">
          {kind === 'card'
            ? t('vault.cardsEmpty')
            : kind === 'address'
              ? t('vault.addressesEmpty')
              : t('vault.noSiteLogins')}
        </p>
        <div className="flex items-center gap-1.5 flex-wrap">
          {kind === 'password' ? (
            <button
              type="button"
              onClick={onGeneratePassword}
              className="flex-1 h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <Wand2 className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">{t('vault.inlineGenerateAndFill')}</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => onFillItem()}
              className="flex-1 h-8 px-3 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-micro font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-95 transition-opacity focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <ItemIcon className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">{fallbackFillLabel}</span>
            </button>
          )}
          <button
            type="button"
            onClick={onManageVault}
            className="h-8 px-2.5 rounded-ae-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome text-micro font-medium inline-flex items-center gap-1 shadow-ae-rest shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            <ExternalLink className="w-3 h-3" aria-hidden="true" />
            <span>{t('vault.inlineManageVault')}</span>
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-2">
      <div className="max-h-52 overflow-y-auto space-y-1">
        {items.map((item, idx) => {
          const isActive = idx === activeIndex;
          const isTotpCopied = copiedTotpId === item.id;
          return (
            <div
              key={item.id}
              onMouseEnter={() => onHoverIndex(idx)}
              className={`flex items-center gap-1.5 rounded-ae-lg px-2 py-1.5 transition-colors ${
                isActive
                  ? 'bg-tonal-tile ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_45%,transparent)] shadow-ae-rest'
                  : 'hover:bg-tonal-tile/80'
              }`}
            >
              <button
                type="button"
                onClick={() => onFillItem(item.id)}
                className="flex-1 min-w-0 flex items-center gap-2 text-start rounded-ae-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              >
                <span className="w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
                  <ItemIcon className="w-3.5 h-3.5" aria-hidden="true" />
                </span>
                <span className="min-w-0 flex-1">
                  <span className="block text-caption font-semibold text-chrome truncate">
                    {item.title}
                  </span>
                  {item.subtitle && (
                    <span className="block text-micro text-chrome-muted truncate">
                      {item.subtitle}
                    </span>
                  )}
                </span>
              </button>

              {kind === 'password' && item.hasTotp && (
                <button
                  type="button"
                  aria-label={`${t('vault.copy2fa')}: ${item.title}`}
                  title={t('vault.copy2fa')}
                  onClick={(e) => {
                    e.stopPropagation();
                    onCopyTotp(item.id);
                  }}
                  className={`h-7 px-2 rounded-ae-md text-micro font-mono font-semibold inline-flex items-center gap-1 shrink-0 transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 ${
                    isTotpCopied
                      ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                      : 'bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  {isTotpCopied ? (
                    <Check className="w-3 h-3" aria-hidden="true" />
                  ) : (
                    <span>{t('vault.totpBadge')}</span>
                  )}
                </button>
              )}
            </div>
          );
        })}
      </div>

      {kind === 'password' && (
        <div className="pt-1.5 border-t border-[var(--aether-border)] flex items-center justify-between gap-2">
          <button
            type="button"
            onClick={onGeneratePassword}
            className="inline-flex items-center gap-1.5 min-w-6 min-h-6 text-micro font-medium text-accent hover:underline rounded-ae-sm px-1.5 py-0.5 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          >
            <Wand2 className="w-3 h-3" aria-hidden="true" />
            <span>{t('vault.inlineGenerateAndFill')}</span>
          </button>
        </div>
      )}
    </div>
  );
};
