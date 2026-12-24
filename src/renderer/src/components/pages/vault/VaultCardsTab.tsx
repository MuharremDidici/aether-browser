import React from 'react';
import { Copy, CreditCard, Edit2, Eye, EyeOff, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { EmptyState } from '../../ui/EmptyState';
import { detectCardBrand, type CardBrandKey } from '../../vault/vaultUtils';
import type { VaultCardsController } from './useVaultCards';
import { formatCardExpiry, formatCardNumberDisplay } from './vaultTypes';

const CARD_INK_VARS = {
  '--card-ink': '#f8fafc',
  '--card-ink-soft': 'rgba(248, 250, 252, 0.86)',
  '--card-ink-muted': 'rgba(248, 250, 252, 0.72)',
  '--card-chip-bg': 'rgba(255, 255, 255, 0.16)',
  '--card-chip-hover': 'rgba(255, 255, 255, 0.24)',
  '--card-danger-bg': '#be123c',
  '--card-danger-hover': 'rgba(225, 29, 72, 0.42)',
} as React.CSSProperties;

const BRAND_CARD_STYLES: Record<CardBrandKey, string> = {
  visa: 'bg-gradient-to-br from-[#1e3a8a] via-[#1d4ed8] to-[#0f172a] text-[var(--card-ink)]',
  mastercard: 'bg-gradient-to-br from-[#18181b] via-[#7f1d1d] to-[#b45309] text-[var(--card-ink)]',
  amex: 'bg-gradient-to-br from-[#0f766e] via-[#0891b2] to-[#1e293b] text-[var(--card-ink)]',
  discover: 'bg-gradient-to-br from-[#1e293b] via-[#9a3412] to-[#ea580c] text-[var(--card-ink)]',
  generic: 'bg-gradient-to-br from-[#312e81] via-[#3730a3] to-[#0f172a] text-[var(--card-ink)]',
};

const EmvChipSvg: React.FC = () => (
  <svg
    aria-hidden="true"
    width="34"
    height="26"
    viewBox="0 0 34 26"
    fill="none"
    className="shrink-0 opacity-90"
  >
    <rect x="0.75" y="0.75" width="32.5" height="24.5" rx="4.25" fill="#eab308" fillOpacity="0.88" stroke="#fef08a" strokeWidth="1.2" />
    <path d="M11 1V25M23 1V25M1 9H11M23 9H33M1 17H11M23 17H33M11 13H23" stroke="#713f12" strokeWidth="1.1" strokeOpacity="0.65" />
  </svg>
);

export interface VaultCardsTabProps {
  compact: boolean;
  cards: VaultCardsController;
  onClearSearch: () => void;
  onCopySecret: (text: string, label: string) => Promise<boolean>;
}

export const VaultCardsTab: React.FC<VaultCardsTabProps> = ({
  compact,
  cards,
  onClearSearch,
  onCopySecret,
}) => {
  const { t } = useI18n();

  return (
    <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
          <CreditCard className="w-4 h-4 text-tonal-teal" />
          <span>{t('vault.cardsTitle')}</span>
        </h2>
        <button
          type="button"
          onClick={cards.openNewCardForm}
          className="aether-btn-primary px-3.5 py-1.5"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>{t('vault.newCard')}</span>
        </button>
      </div>

      {cards.showCardForm && (
        <form
          onSubmit={(e) => void cards.handleSaveCard(e)}
          className="rounded-ae-2xl bg-tonal-surface-low p-5 space-y-3.5"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-body font-semibold text-chrome">
              {cards.cardEditId ? t('vault.editCard') : t('vault.newCard')}
            </h3>
            <button
              type="button"
              aria-label={t('common.cancel')}
              onClick={cards.closeCardForm}
              className="btn-ghost p-1 rounded-ae-md"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="space-y-1">
              <span className="text-micro font-medium text-chrome-muted">
                {t('vault.cardLabel')}
              </span>
              <input
                aria-label={t('vault.cardLabel')}
                value={cards.cardLabel}
                onChange={(e) => cards.setCardLabel(e.target.value)}
                placeholder={t('vault.cardLabelPlaceholder')}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-micro font-medium text-chrome-muted">
                {t('vault.cardholderName')}
              </span>
              <input
                aria-label={t('vault.cardholderName')}
                value={cards.cardholderName}
                onChange={(e) => cards.setCardholderName(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <div className="space-y-1 sm:col-span-2">
              <label
                htmlFor="vault-card-number-input"
                className="text-micro font-medium text-chrome-muted block"
              >
                {t('vault.cardNumber')}
              </label>
              <div className="flex items-center gap-1.5">
                <input
                  id="vault-card-number-input"
                  type={cards.showCardNumberInput ? 'text' : 'password'}
                  aria-label={t('vault.cardNumber')}
                  value={cards.cardNumber}
                  onChange={(e) => cards.setCardNumber(e.target.value)}
                  autoComplete="off"
                  className="aether-input font-mono text-caption flex-1"
                />
                <button
                  type="button"
                  aria-label={
                    cards.showCardNumberInput ? t('vault.hidePassword') : t('vault.showPassword')
                  }
                  onClick={cards.toggleShowCardNumberInput}
                  className="aether-btn-secondary p-2"
                >
                  {cards.showCardNumberInput ? (
                    <EyeOff className="w-4 h-4" />
                  ) : (
                    <Eye className="w-4 h-4" />
                  )}
                </button>
              </div>
            </div>
            <div className="space-y-1">
              <span className="text-micro font-medium text-chrome-muted block">
                {t('vault.cardExpiry')}
              </span>
              <div className="grid grid-cols-2 gap-2">
                <input
                  aria-label={t('vault.expMonthLabel')}
                  value={cards.cardExpMonth}
                  onChange={(e) => cards.setCardExpMonth(e.target.value)}
                  placeholder={t('vault.expMonthLabel')}
                  maxLength={2}
                  className="aether-input font-mono text-caption"
                />
                <input
                  aria-label={t('vault.expYearLabel')}
                  value={cards.cardExpYear}
                  onChange={(e) => cards.setCardExpYear(e.target.value)}
                  placeholder={t('vault.expYearLabel')}
                  maxLength={4}
                  className="aether-input font-mono text-caption"
                />
              </div>
            </div>
            <label className="space-y-1">
              <span className="text-micro font-medium text-chrome-muted">
                {t('vault.cardCvc')}
              </span>
              <input
                type="password"
                aria-label={t('vault.cardCvc')}
                value={cards.cardCvc}
                onChange={(e) => cards.setCardCvc(e.target.value)}
                maxLength={4}
                autoComplete="off"
                className="aether-input font-mono text-caption"
              />
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2 border-t border-chrome">
            <button
              type="button"
              onClick={cards.closeCardForm}
              className="aether-btn-secondary px-3.5 py-2"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="aether-btn-primary px-4 py-2"
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              <span>{t('vault.saveEncrypted')}</span>
            </button>
          </div>
        </form>
      )}

      {cards.vaultCards.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low">
          <EmptyState
            icon={<CreditCard className="w-5 h-5" />}
            title={t('vault.cardsEmpty')}
            action={
              <button
                type="button"
                onClick={cards.openNewCardForm}
                className="aether-btn-primary px-4 py-2"
              >
                <Plus className="w-4 h-4" />
                <span>{t('vault.newCard')}</span>
              </button>
            }
          />
        </div>
      ) : cards.filteredCards.length === 0 ? (
        <EmptyState
          compact
          icon={<CreditCard className="w-5 h-5" />}
          title={t('vault.noSearchMatches')}
          action={
            <button
              type="button"
              onClick={onClearSearch}
              className="aether-btn-secondary px-3.5 py-1.5"
            >
              {t('common.clear')}
            </button>
          }
        />
      ) : (
        <div className={`grid gap-4 ${compact ? 'grid-cols-1' : 'grid-cols-1 xl:grid-cols-2'}`}>
          {cards.filteredCards.map((card) => {
            const full = cards.revealedCards[card.id];
            const isRevealed = Boolean(full);
            const brandKey = detectCardBrand(card.brand);
            const cardGradient = BRAND_CARD_STYLES[brandKey];
            const displayLabel = card.label || card.last4;

            return (
              <div
                key={card.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-3.5 space-y-3"
              >
                {/* Realistic gradient payment card tile */}
                <div
                  style={CARD_INK_VARS}
                  className={`relative rounded-ae-xl p-4 shadow-ae-modal overflow-hidden ${cardGradient}`}
                >
                  <div className="relative flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <EmvChipSvg />
                      <span className="text-body font-semibold truncate text-[var(--card-ink)]">
                        {card.label || card.brand || t('vault.tabCards')}
                      </span>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      {card.brand && (
                        <span className="px-2 py-0.5 rounded-ae-sm bg-[var(--card-chip-bg)] text-[var(--card-ink)] text-micro font-semibold me-1">
                          {card.brand}
                        </span>
                      )}
                      <button
                        type="button"
                        aria-pressed={isRevealed}
                        aria-label={`${isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}: ${displayLabel}`}
                        title={isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}
                        onClick={() => void cards.toggleRevealPaymentCard(card.id)}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--card-chip-bg)] text-[var(--card-ink-soft)] hover:text-[var(--card-ink)]"
                      >
                        {isRevealed ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                      </button>
                      <button
                        type="button"
                        aria-label={`${t('common.copy')} ${displayLabel}`}
                        title={t('common.copy')}
                        onClick={() => {
                          void cards.getFullVaultCard(card.id).then((loaded) => {
                            if (loaded) {
                              void onCopySecret(loaded.cardNumber, t('vault.cardNumber'));
                            }
                          });
                        }}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--card-chip-bg)] text-[var(--card-ink-soft)] hover:text-[var(--card-ink)]"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        aria-label={`${t('common.edit')} ${displayLabel}`}
                        title={t('common.edit')}
                        onClick={() => void cards.openEditCardForm(card.id)}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--card-chip-bg)] text-[var(--card-ink-soft)] hover:text-[var(--card-ink)]"
                      >
                        <Edit2 className="w-3.5 h-3.5" />
                      </button>
                      {cards.confirmDeleteCardId === card.id ? (
                        <div className="inline-flex items-center gap-1 ms-1">
                          <button
                            type="button"
                            onClick={async () => {
                              cards.setConfirmDeleteCardId(null);
                              await cards.handleDeletePaymentCard(card.id);
                            }}
                            className="px-2 py-1 rounded-ae-md bg-[var(--card-danger-bg)] text-[var(--card-ink)] text-micro font-semibold"
                          >
                            {t('vault.confirmDelete')}
                          </button>
                          <button
                            type="button"
                            onClick={() => cards.setConfirmDeleteCardId(null)}
                            className="px-2 py-1 rounded-ae-md bg-[var(--card-chip-hover)] text-[var(--card-ink)] text-micro"
                          >
                            {t('common.cancel')}
                          </button>
                        </div>
                      ) : (
                        <button
                          type="button"
                          aria-label={`${t('common.delete')} ${displayLabel}`}
                          title={t('common.delete')}
                          onClick={() => cards.setConfirmDeleteCardId(card.id)}
                          className="p-1.5 rounded-ae-md hover:bg-[var(--card-danger-hover)] text-[var(--card-ink-soft)] hover:text-[var(--card-ink)]"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Card number */}
                  <div className="mt-5 font-mono text-subhead font-semibold tracking-[0.14em] tabular-nums break-all select-text text-[var(--card-ink)]">
                    {full ? formatCardNumberDisplay(full.cardNumber) : `•••• ${card.last4}`}
                  </div>

                  {/* Bottom metadata row */}
                  <div className="mt-4 flex items-end justify-between gap-3">
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-micro font-medium text-[var(--card-ink-muted)]">
                        {t('vault.cardholderName')}
                      </div>
                      <div className="text-caption font-medium truncate text-[var(--card-ink)]">
                        {card.cardholderName || t('vault.cardEnding', { last4: card.last4 })}
                      </div>
                    </div>
                    <div className="flex items-end gap-4 shrink-0 text-end">
                      {full?.cvc && (
                        <div>
                          <div className="text-micro font-medium text-[var(--card-ink-muted)]">
                            CVC
                          </div>
                          <div className="font-mono text-caption font-semibold text-[var(--card-ink)] tabular-nums">
                            CVC: {full.cvc}
                          </div>
                        </div>
                      )}
                      <div>
                        <div className="text-micro font-medium text-[var(--card-ink-muted)]">
                          {t('vault.cardExpires')}
                        </div>
                        <div className="font-mono text-caption font-semibold text-[var(--card-ink)] tabular-nums">
                          {formatCardExpiry(card.expMonth, card.expYear)}
                        </div>
                      </div>
                    </div>
                  </div>
                </div>

                {/* 1-click copy action buttons */}
                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      void cards.getFullVaultCard(card.id).then((loaded) => {
                        if (loaded) {
                          void onCopySecret(loaded.cardNumber, t('vault.cardNumber'));
                        }
                      });
                    }}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome text-micro font-medium shadow-ae-rest"
                  >
                    <Copy className="w-3 h-3 text-tonal-teal" />
                    <span>{t('vault.copyCardNumber')}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void cards.getFullVaultCard(card.id).then((loaded) => {
                        if (loaded?.cvc) {
                          void onCopySecret(loaded.cvc, t('vault.cardCvc'));
                        }
                      });
                    }}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome text-micro font-medium shadow-ae-rest"
                  >
                    <Copy className="w-3 h-3 text-tonal-indigo" />
                    <span>{t('vault.copyCardCvc')}</span>
                  </button>
                  {card.cardholderName && (
                    <button
                      type="button"
                      onClick={() => void onCopySecret(card.cardholderName, t('vault.cardholderName'))}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome text-micro font-medium shadow-ae-rest"
                    >
                      <Copy className="w-3 h-3 text-chrome-muted" />
                      <span>{t('vault.copyCardholder')}</span>
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
