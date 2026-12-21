import React from 'react';
import { Copy, CreditCard, Edit2, Eye, EyeOff, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { detectCardBrand, type CardBrandKey } from '../../vault/vaultUtils';
import type { VaultCardsController } from './useVaultCards';
import { formatCardExpiry, formatCardNumberDisplay } from './vaultTypes';

const BRAND_CARD_STYLES: Record<CardBrandKey, string> = {
  visa: 'bg-gradient-to-br from-[#1e3a8a] via-[#1d4ed8] to-[#0f172a] text-white',
  mastercard: 'bg-gradient-to-br from-[#18181b] via-[#7f1d1d] to-[#b45309] text-white',
  amex: 'bg-gradient-to-br from-[#0f766e] via-[#0891b2] to-[#1e293b] text-white',
  discover: 'bg-gradient-to-br from-[#1e293b] via-[#9a3412] to-[#ea580c] text-white',
  generic: 'bg-gradient-to-br from-[#312e81] via-[#3730a3] to-[#0f172a] text-white',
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
        <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
          <CreditCard className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
          <span>{t('vault.cardsTitle')}</span>
        </h2>
        <button
          type="button"
          onClick={cards.openNewCardForm}
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>{t('vault.newCard')}</span>
        </button>
      </div>

      {cards.showCardForm && (
        <form
          onSubmit={(e) => void cards.handleSaveCard(e)}
          className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[13.5px] font-semibold text-chrome">
              {cards.cardEditId ? t('vault.editCard') : t('vault.newCard')}
            </h3>
            <button
              type="button"
              aria-label={t('common.cancel')}
              onClick={cards.closeCardForm}
              className="p-1 rounded-r-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.cardLabel')}
              </span>
              <input
                aria-label={t('vault.cardLabel')}
                value={cards.cardLabel}
                onChange={(e) => cards.setCardLabel(e.target.value)}
                placeholder={t('vault.cardLabelPlaceholder')}
                className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.cardholderName')}
              </span>
              <input
                aria-label={t('vault.cardholderName')}
                value={cards.cardholderName}
                onChange={(e) => cards.setCardholderName(e.target.value)}
                className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <div className="space-y-1 sm:col-span-2">
              <label
                htmlFor="vault-card-number-input"
                className="text-[11px] font-medium text-chrome-muted block"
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
                  className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] flex-1"
                />
                <button
                  type="button"
                  aria-label={
                    cards.showCardNumberInput ? t('vault.hidePassword') : t('vault.showPassword')
                  }
                  onClick={cards.toggleShowCardNumberInput}
                  className="p-2 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome"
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
              <span className="text-[11px] font-medium text-chrome-muted block">
                {t('vault.cardExpiry')}
              </span>
              <div className="grid grid-cols-2 gap-2">
                <input
                  aria-label={t('vault.expMonthLabel')}
                  value={cards.cardExpMonth}
                  onChange={(e) => cards.setCardExpMonth(e.target.value)}
                  placeholder={t('vault.expMonthLabel')}
                  maxLength={2}
                  className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                />
                <input
                  aria-label={t('vault.expYearLabel')}
                  value={cards.cardExpYear}
                  onChange={(e) => cards.setCardExpYear(e.target.value)}
                  placeholder={t('vault.expYearLabel')}
                  maxLength={4}
                  className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                />
              </div>
            </div>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.cardCvc')}
              </span>
              <input
                type="password"
                aria-label={t('vault.cardCvc')}
                value={cards.cardCvc}
                onChange={(e) => cards.setCardCvc(e.target.value)}
                maxLength={4}
                autoComplete="off"
                className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2 border-t border-[var(--aether-border)]">
            <button
              type="button"
              onClick={cards.closeCardForm}
              className="px-3.5 py-2 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              <span>{t('vault.saveEncrypted')}</span>
            </button>
          </div>
        </form>
      )}

      {cards.vaultCards.length === 0 ? (
        <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-14 px-6 text-center space-y-3">
          <div className="w-12 h-12 mx-auto rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
            <CreditCard className="w-6 h-6" />
          </div>
          <div className="text-[14px] font-semibold text-chrome">{t('vault.cardsEmpty')}</div>
          <button
            type="button"
            onClick={cards.openNewCardForm}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
          >
            <Plus className="w-4 h-4" />
            <span>{t('vault.newCard')}</span>
          </button>
        </div>
      ) : cards.filteredCards.length === 0 ? (
        <div className="text-center py-10 text-chrome-muted text-[13px] space-y-2">
          <div>{t('vault.noSearchMatches')}</div>
          <button
            type="button"
            onClick={onClearSearch}
            className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
          >
            {t('common.clear')}
          </button>
        </div>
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
                className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-3.5 space-y-3"
              >
                {/* Realistic gradient payment card tile */}
                <div className={`relative rounded-r-xl p-4 shadow-[var(--aether-shadow-modal)] overflow-hidden ${cardGradient}`}>
                  <div className="relative flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <EmvChipSvg />
                      <span className="text-[13px] font-semibold truncate text-white/95">
                        {card.label || card.brand || t('vault.tabCards')}
                      </span>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      {card.brand && (
                        <span className="px-2 py-0.5 rounded-[6px] bg-white/15 text-white text-[11px] font-bold uppercase tracking-wider me-1">
                          {card.brand}
                        </span>
                      )}
                      <button
                        type="button"
                        aria-pressed={isRevealed}
                        aria-label={`${isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}: ${displayLabel}`}
                        title={isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}
                        onClick={() => void cards.toggleRevealPaymentCard(card.id)}
                        className="p-1.5 rounded-r-md hover:bg-white/15 text-white/80 hover:text-white"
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
                        className="p-1.5 rounded-r-md hover:bg-white/15 text-white/80 hover:text-white"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        aria-label={`${t('common.edit')} ${displayLabel}`}
                        title={t('common.edit')}
                        onClick={() => void cards.openEditCardForm(card.id)}
                        className="p-1.5 rounded-r-md hover:bg-white/15 text-white/80 hover:text-white"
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
                            className="px-2 py-1 rounded-r-md bg-rose-600 text-white text-[11px] font-semibold"
                          >
                            {t('vault.confirmDelete')}
                          </button>
                          <button
                            type="button"
                            onClick={() => cards.setConfirmDeleteCardId(null)}
                            className="px-2 py-1 rounded-r-md bg-white/20 text-white text-[11px]"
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
                          className="p-1.5 rounded-r-md hover:bg-rose-500/35 text-white/80 hover:text-white"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Card number */}
                  <div className="mt-5 font-mono text-[16px] font-semibold tracking-[0.14em] tabular-nums break-all select-text text-white">
                    {full ? formatCardNumberDisplay(full.cardNumber) : `•••• ${card.last4}`}
                  </div>

                  {/* Bottom metadata row */}
                  <div className="mt-4 flex items-end justify-between gap-3">
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-[11px] uppercase tracking-widest text-white/60">
                        {t('vault.cardholderName')}
                      </div>
                      <div className="text-[12.5px] font-medium truncate text-white/95">
                        {card.cardholderName || t('vault.cardEnding', { last4: card.last4 })}
                      </div>
                    </div>
                    <div className="flex items-end gap-4 shrink-0 text-end">
                      {full?.cvc && (
                        <div>
                          <div className="text-[11px] uppercase tracking-widest text-white/60">
                            CVC
                          </div>
                          <div className="font-mono text-[12px] font-semibold text-white tabular-nums">
                            CVC: {full.cvc}
                          </div>
                        </div>
                      )}
                      <div>
                        <div className="text-[11px] uppercase tracking-widest text-white/60">
                          {t('vault.cardExpires')}
                        </div>
                        <div className="font-mono text-[12.5px] font-semibold text-white tabular-nums">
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
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium shadow-[var(--aether-shadow-rest)]"
                  >
                    <Copy className="w-3 h-3 text-[var(--aether-tonal-teal)]" />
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
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium shadow-[var(--aether-shadow-rest)]"
                  >
                    <Copy className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
                    <span>{t('vault.copyCardCvc')}</span>
                  </button>
                  {card.cardholderName && (
                    <button
                      type="button"
                      onClick={() => void onCopySecret(card.cardholderName, t('vault.cardholderName'))}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium shadow-[var(--aether-shadow-rest)]"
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
