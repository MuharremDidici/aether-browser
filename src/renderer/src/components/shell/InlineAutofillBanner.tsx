import React from 'react';
import { CreditCard, KeyRound, Lock, MapPin, X } from 'lucide-react';
import { useTabsCore, useToast, useVaultAutofill } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export const InlineAutofillBanner: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const {
      inlineAutofillPrompt,
      vaultCards,
      vaultAddresses,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    } = useVaultAutofill();
    const { activeTabId, openInternalPage } = useTabsCore();
    const { showToast } = useToast();
    const { t } = useI18n();

    if (isFullScreen || !inlineAutofillPrompt) return null;

    const targetTabId = inlineAutofillPrompt.tabId || activeTabId || undefined;
    const kind = inlineAutofillPrompt.kind;
    const KindIcon = kind === 'card' ? CreditCard : kind === 'address' ? MapPin : KeyRound;

    const handleFill = async (itemId?: string) => {
      const res = await triggerInlineAutofill({
        tabId: targetTabId,
        kind,
        itemId,
      });
      if (res.ok) {
        showToast(t('vault.autofilledToast'), 'shield');
      } else {
        showToast(t('common.actionFailed'), 'error');
      }
    };

    const renderUnlockedActions = () => {
      if (kind === 'card') {
        const cards = (inlineAutofillPrompt.cards ?? vaultCards).slice(0, 3);
        if (cards.length > 0) {
          return cards.map((card) => (
            <button
              key={card.id}
              type="button"
              onClick={() => void handleFill(card.id)}
              className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
            >
              <CreditCard className="w-3 h-3" />
              <span>
                {card.label || card.brand} •••• <span className="font-mono tabular-nums">{card.last4}</span>
              </span>
            </button>
          ));
        }
        return (
          <button
            type="button"
            onClick={() => void handleFill()}
            className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
          >
            <CreditCard className="w-3 h-3" />
            <span>{t('vault.inlineFillCard')}</span>
          </button>
        );
      }

      if (kind === 'address') {
        const addresses = (inlineAutofillPrompt.addresses ?? vaultAddresses).slice(0, 3);
        if (addresses.length > 0) {
          return addresses.map((addr) => (
            <button
              key={addr.id}
              type="button"
              onClick={() => void handleFill(addr.id)}
              className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
            >
              <MapPin className="w-3 h-3" />
              <span>{addr.label || addr.fullName}</span>
            </button>
          ));
        }
        return (
          <button
            type="button"
            onClick={() => void handleFill()}
            className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
          >
            <MapPin className="w-3 h-3" />
            <span>{t('vault.inlineFillAddress')}</span>
          </button>
        );
      }

      const entries = (inlineAutofillPrompt.entries ?? []).slice(0, 3);
      if (entries.length > 0) {
        return entries.map((entry) => (
          <button
            key={entry.id}
            type="button"
            onClick={() => void handleFill(entry.id)}
            className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
          >
            <KeyRound className="w-3 h-3" />
            <span>{entry.username || entry.title}</span>
          </button>
        ));
      }
      return (
        <button
          type="button"
          onClick={() => void handleFill()}
          className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity shrink-0"
        >
          <KeyRound className="w-3 h-3" />
          <span>{t('vault.inlineFillLogin')}</span>
        </button>
      );
    };

    return (
      <div
        role="region"
        aria-label={t('vault.inlineTitle')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="aether-pop-in surface-popover fixed bottom-3 left-1/2 -translate-x-1/2 z-40 max-w-[92vw] flex items-center gap-2.5 px-3.5 py-2.5 rounded-2xl bg-[var(--aether-tonal-surface-low)] text-[12px] text-chrome"
      >
        <span className="w-7 h-7 rounded-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
          {inlineAutofillPrompt.locked ? (
            <Lock className="w-3.5 h-3.5" />
          ) : (
            <KindIcon className="w-3.5 h-3.5" />
          )}
        </span>

        <div className="min-w-0">
          <div className="font-display text-[11.5px] font-semibold text-chrome truncate">
            {t('vault.inlineTitle')}
          </div>
          <div className="font-mono text-[10.5px] text-chrome-muted truncate">
            {inlineAutofillPrompt.locked ? t('vault.inlineLocked') : inlineAutofillPrompt.origin}
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0 flex-wrap">
          {inlineAutofillPrompt.locked ? (
            <button
              type="button"
              onClick={() => {
                dismissInlineAutofillPrompt();
                void openInternalPage('vault');
              }}
              className="inline-flex items-center gap-1.5 rounded-xl bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold px-2.5 py-1 text-[11px] hover:opacity-95 transition-opacity"
            >
              <Lock className="w-3 h-3" />
              <span>{t('vault.unlockBtn')}</span>
            </button>
          ) : (
            renderUnlockedActions()
          )}
        </div>

        <button
          type="button"
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={dismissInlineAutofillPrompt}
          className="btn-ghost w-6 h-6 rounded-lg hover:bg-[var(--aether-tonal-surface-high)] shrink-0"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    );
  }
);
InlineAutofillBanner.displayName = 'InlineAutofillBanner';

export default InlineAutofillBanner;
