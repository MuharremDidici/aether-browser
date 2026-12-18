import React from 'react';
import { Copy, CreditCard, Edit2, Eye, EyeOff, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import type { VaultCardsController } from './useVaultCards';
import { formatCardExpiry, formatCardNumberDisplay } from './vaultTypes';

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
          {t('vault.cardsTitle')}
        </h2>
        <button
          type="button"
          onClick={cards.openNewCardForm}
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('vault.newCard')}
        </button>
      </div>

      {cards.showCardForm && (
        <form
          onSubmit={(e) => void cards.handleSaveCard(e)}
          className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[13.5px] font-semibold text-chrome">
              {cards.cardEditId ? t('vault.editCard') : t('vault.newCard')}
            </h3>
            <button
              type="button"
              aria-label={t('common.cancel')}
              onClick={cards.closeCardForm}
              className="p-1 rounded-[10px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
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
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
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
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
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
                  className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] flex-1"
                />
                <button
                  type="button"
                  aria-label={
                    cards.showCardNumberInput ? t('vault.hidePassword') : t('vault.showPassword')
                  }
                  onClick={cards.toggleShowCardNumberInput}
                  className="p-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-chrome-muted hover:text-chrome"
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
                  aria-label="MM"
                  value={cards.cardExpMonth}
                  onChange={(e) => cards.setCardExpMonth(e.target.value)}
                  placeholder="MM"
                  maxLength={2}
                  className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                />
                <input
                  aria-label="YYYY"
                  value={cards.cardExpYear}
                  onChange={(e) => cards.setCardExpYear(e.target.value)}
                  placeholder="YYYY"
                  maxLength={4}
                  className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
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
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome font-mono outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2 border-t border-[var(--aether-border)]">
            <button
              type="button"
              onClick={cards.closeCardForm}
              className="px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              {t('vault.saveEncrypted')}
            </button>
          </div>
        </form>
      )}

      {cards.vaultCards.length === 0 ? (
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-14 px-6 text-center space-y-3">
          <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
            <CreditCard className="w-6 h-6" />
          </div>
          <div className="text-[14px] font-semibold text-chrome">{t('vault.cardsEmpty')}</div>
          <button
            type="button"
            onClick={cards.openNewCardForm}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
          >
            <Plus className="w-4 h-4" />
            {t('vault.newCard')}
          </button>
        </div>
      ) : cards.filteredCards.length === 0 ? (
        <div className="text-center py-10 text-chrome-muted text-[13px] space-y-2">
          <div>{t('vault.noSearchMatches')}</div>
          <button
            type="button"
            onClick={onClearSearch}
            className="px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-surface-low)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome"
          >
            {t('common.clear')}
          </button>
        </div>
      ) : (
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
          {cards.filteredCards.map((card) => {
            const full = cards.revealedCards[card.id];
            const isRevealed = Boolean(full);
            return (
              <div
                key={card.id}
                className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-3"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="text-[13.5px] font-semibold text-chrome truncate">
                        {card.label || card.brand || t('vault.tabCards')}
                      </span>
                      {card.brand && (
                        <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold uppercase">
                          {card.brand}
                        </span>
                      )}
                    </div>
                    {card.cardholderName && (
                      <div className="text-[11.5px] text-chrome-muted truncate">
                        {card.cardholderName}
                      </div>
                    )}
                  </div>

                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      aria-pressed={isRevealed}
                      aria-label={`${isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}: ${card.label || card.last4}`}
                      title={isRevealed ? t('vault.hidePassword') : t('vault.showPassword')}
                      onClick={() => void cards.toggleRevealPaymentCard(card.id)}
                      className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                    >
                      {isRevealed ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('common.copy')} ${card.label || card.last4}`}
                      title={t('common.copy')}
                      onClick={() => {
                        void cards.getFullVaultCard(card.id).then((loaded) => {
                          if (loaded) {
                            void onCopySecret(loaded.cardNumber, t('vault.cardNumber'));
                          }
                        });
                      }}
                      className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                    >
                      <Copy className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('common.edit')} ${card.label || card.last4}`}
                      title={t('common.edit')}
                      onClick={() => void cards.openEditCardForm(card.id)}
                      className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                    </button>
                    {cards.confirmDeleteCardId === card.id ? (
                      <div className="inline-flex items-center gap-1 ml-1">
                        <button
                          type="button"
                          onClick={async () => {
                            cards.setConfirmDeleteCardId(null);
                            await cards.handleDeletePaymentCard(card.id);
                          }}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          onClick={() => cards.setConfirmDeleteCardId(null)}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${card.label || card.last4}`}
                        title={t('common.delete')}
                        onClick={() => cards.setConfirmDeleteCardId(card.id)}
                        className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-2.5 flex items-center justify-between gap-3">
                  <div className="space-y-0.5 min-w-0">
                    <div className="font-mono text-[13px] font-semibold text-chrome tabular-nums break-all select-text">
                      {full ? (
                        <span className="text-[var(--aether-tonal-teal)]">
                          {formatCardNumberDisplay(full.cardNumber)}
                        </span>
                      ) : (
                        <span>•••• {card.last4}</span>
                      )}
                    </div>
                    <div className="text-[11px] text-chrome-muted">
                      {t('vault.cardEnding', { last4: card.last4 })}
                    </div>
                  </div>
                  <div className="text-right shrink-0 space-y-0.5">
                    <div className="font-mono text-[12px] text-chrome tabular-nums">
                      {formatCardExpiry(card.expMonth, card.expYear)}
                    </div>
                    {full?.cvc && (
                      <div className="text-[11px] font-mono text-[var(--aether-tonal-teal)] tabular-nums">
                        CVC: {full.cvc}
                      </div>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};
