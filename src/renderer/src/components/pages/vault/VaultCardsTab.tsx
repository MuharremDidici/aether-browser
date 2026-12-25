import React from 'react';
import { Copy, CreditCard, Edit2, Eye, EyeOff, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { tl, useI18n } from '../../../i18n';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { EmptyState } from '../../ui/EmptyState';
import { detectCardBrand, type CardBrandKey } from '../../vault/vaultUtils';
import type { VaultCardsController } from './useVaultCards';
import { formatCardExpiry, formatCardNumberDisplay } from './vaultTypes';

const BRAND_ACCENT_BAR: Record<CardBrandKey, string> = {
  visa: 'bg-[var(--aether-tonal-indigo)]',
  mastercard: 'bg-[var(--aether-warning-fg)]',
  amex: 'bg-[var(--aether-tonal-teal)]',
  discover: 'bg-[var(--aether-accent)]',
  generic: 'bg-[var(--aether-border-strong)]',
};

const BRAND_BADGE_TONE: Record<CardBrandKey, string> = {
  visa: 'bg-[var(--aether-accent-soft)] text-[var(--aether-accent-text)]',
  mastercard: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]',
  amex: 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]',
  discover: 'bg-[var(--aether-accent-soft)] text-[var(--aether-accent-text)]',
  generic: 'bg-[var(--aether-tonal-surface)] text-chrome-secondary',
};

interface VaultCardsTabProps {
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

      {cards.requireVerifyOnReveal && (
        <div className="flex items-center gap-2 rounded-ae-xl bg-[var(--aether-tonal-surface)] border border-chrome px-3.5 py-2 text-micro text-chrome-secondary">
          <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          <span>
            {tl(
              t,
              'vault.verifyToRevealHint',
              'Verification required to reveal card details'
            )}
          </span>
        </div>
      )}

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
            const isVerifying = cards.verifyingCardId === card.id;
            const brandKey = detectCardBrand(card.brand);
            const brandAccentBar = BRAND_ACCENT_BAR[brandKey];
            const brandBadgeTone = BRAND_BADGE_TONE[brandKey];
            const displayLabel = card.label || card.last4;
            const cvcLabel = tl(t, 'vault.cvcLabel', 'CVC');

            const handleCopyFullField = (field: 'cardNumber' | 'cvc') => {
              void cards
                .getFullVaultCard(card.id)
                .then((loaded) => {
                  if (!loaded) return;
                  if (field === 'cardNumber') {
                    void onCopySecret(loaded.cardNumber, t('vault.cardNumber'));
                  } else if (loaded.cvc) {
                    void onCopySecret(loaded.cvc, t('vault.cardCvc'));
                  }
                })
                .catch((err) => logIgnoredError('VaultCardsTab.copyFullField', err));
            };

            return (
              <div
                key={card.id}
                className="rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] border border-chrome p-3.5 space-y-3"
              >
                {/* Token-driven Aether payment card surface */}
                <div className="relative rounded-ae-xl p-4 bg-[var(--aether-tonal-tile)] border border-chrome shadow-ae-rest overflow-hidden">
                  <span
                    aria-hidden="true"
                    className={`pointer-events-none absolute top-0 inset-x-0 h-[3px] ${brandAccentBar}`}
                  />
                  <div className="relative flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <span
                        aria-hidden="true"
                        className="w-8 h-8 rounded-ae-md bg-[var(--aether-tonal-surface)] border border-chrome flex items-center justify-center shrink-0 text-[var(--aether-tonal-teal)]"
                      >
                        <CreditCard className="w-4 h-4" />
                      </span>
                      <span className="text-body font-semibold truncate text-chrome">
                        {card.label || card.brand || t('vault.tabCards')}
                      </span>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      {card.brand && (
                        <span
                          className={`px-2 py-0.5 rounded-ae-sm text-micro font-semibold me-1 ${brandBadgeTone}`}
                        >
                          {card.brand}
                        </span>
                      )}
                      <button
                        type="button"
                        disabled={isVerifying}
                        aria-pressed={isRevealed}
                        aria-label={`${isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}: ${displayLabel}`}
                        title={isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}
                        onClick={() => void cards.toggleRevealPaymentCard(card.id)}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome disabled:opacity-50"
                      >
                        {isRevealed ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                      </button>
                      <button
                        type="button"
                        disabled={isVerifying}
                        aria-label={`${t('common.copy')} ${displayLabel}`}
                        title={t('common.copy')}
                        onClick={() => handleCopyFullField('cardNumber')}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome disabled:opacity-50"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={isVerifying}
                        aria-label={`${t('common.edit')} ${displayLabel}`}
                        title={t('common.edit')}
                        onClick={() => void cards.openEditCardForm(card.id)}
                        className="p-1.5 rounded-ae-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome disabled:opacity-50"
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
                            className="aether-btn-danger px-2 py-1 rounded-ae-md text-micro font-semibold"
                          >
                            {t('vault.confirmDelete')}
                          </button>
                          <button
                            type="button"
                            onClick={() => cards.setConfirmDeleteCardId(null)}
                            className="aether-btn-secondary px-2 py-1 rounded-ae-md text-micro"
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
                          className="p-1.5 rounded-ae-md hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Card number */}
                  <div className="mt-5 font-mono text-subhead font-semibold tracking-[0.14em] tabular-nums break-all select-text text-chrome">
                    {full ? formatCardNumberDisplay(full.cardNumber) : `•••• ${card.last4}`}
                  </div>

                  {/* Bottom metadata row */}
                  <div className="mt-4 flex items-end justify-between gap-3">
                    <div className="min-w-0 space-y-0.5">
                      <div className="text-micro font-medium text-chrome-muted">
                        {t('vault.cardholderName')}
                      </div>
                      <div className="text-caption font-medium truncate text-chrome">
                        {card.cardholderName || t('vault.cardEnding', { last4: card.last4 })}
                      </div>
                    </div>
                    <div className="flex items-end gap-4 shrink-0 text-end">
                      {full?.cvc && (
                        <div className="font-mono text-caption font-semibold text-chrome tabular-nums px-2 py-0.5 rounded-ae-sm bg-[var(--aether-tonal-surface)] border border-chrome">
                          {`${cvcLabel}: ${full.cvc}`}
                        </div>
                      )}
                      <div>
                        <div className="text-micro font-medium text-chrome-muted">
                          {t('vault.cardExpires')}
                        </div>
                        <div className="font-mono text-caption font-semibold text-chrome tabular-nums">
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
                    disabled={isVerifying}
                    onClick={() => handleCopyFullField('cardNumber')}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome text-micro font-medium shadow-ae-rest disabled:opacity-50"
                  >
                    <Copy className="w-3 h-3 text-tonal-teal" />
                    <span>{t('vault.copyCardNumber')}</span>
                  </button>
                  <button
                    type="button"
                    disabled={isVerifying}
                    onClick={() => handleCopyFullField('cvc')}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome text-micro font-medium shadow-ae-rest disabled:opacity-50"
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
