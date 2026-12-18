import React from 'react';
import { Copy, Edit2, MapPin, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import type { VaultAddressesController } from './useVaultAddresses';
import { formatAddressSummary } from './vaultTypes';

export interface VaultAddressesTabProps {
  compact: boolean;
  addresses: VaultAddressesController;
  onClearSearch: () => void;
  onCopySecret: (text: string, label: string) => Promise<boolean>;
}

export const VaultAddressesTab: React.FC<VaultAddressesTabProps> = ({
  compact,
  addresses,
  onClearSearch,
  onCopySecret,
}) => {
  const { t } = useI18n();

  return (
    <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
          <MapPin className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
          {t('vault.addressesTitle')}
        </h2>
        <button
          type="button"
          onClick={addresses.openNewAddressForm}
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('vault.newAddress')}
        </button>
      </div>

      {addresses.showAddressForm && (
        <form
          onSubmit={(e) => void addresses.handleSaveAddress(e)}
          className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-3.5"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[13.5px] font-semibold text-chrome">
              {addresses.addressEditId ? t('vault.editAddress') : t('vault.newAddress')}
            </h3>
            <button
              type="button"
              aria-label={t('common.cancel')}
              onClick={addresses.closeAddressForm}
              className="p-1 rounded-[10px] text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressLabel')}
              </span>
              <input
                aria-label={t('vault.addressLabel')}
                value={addresses.addrLabel}
                onChange={(e) => addresses.setAddrLabel(e.target.value)}
                placeholder={t('vault.addressLabelPlaceholder')}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressFullName')}
              </span>
              <input
                aria-label={t('vault.addressFullName')}
                value={addresses.addrFullName}
                onChange={(e) => addresses.setAddrFullName(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressEmail')}
              </span>
              <input
                type="email"
                aria-label={t('vault.addressEmail')}
                value={addresses.addrEmail}
                onChange={(e) => addresses.setAddrEmail(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressPhone')}
              </span>
              <input
                aria-label={t('vault.addressPhone')}
                value={addresses.addrPhone}
                onChange={(e) => addresses.setAddrPhone(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressLine1')}
              </span>
              <input
                aria-label={t('vault.addressLine1')}
                value={addresses.addrLine1}
                onChange={(e) => addresses.setAddrLine1(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressLine2')}
              </span>
              <input
                aria-label={t('vault.addressLine2')}
                value={addresses.addrLine2}
                onChange={(e) => addresses.setAddrLine2(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressCity')}
              </span>
              <input
                aria-label={t('vault.addressCity')}
                value={addresses.addrCity}
                onChange={(e) => addresses.setAddrCity(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressState')}
              </span>
              <input
                aria-label={t('vault.addressState')}
                value={addresses.addrState}
                onChange={(e) => addresses.setAddrState(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressPostal')}
              </span>
              <input
                aria-label={t('vault.addressPostal')}
                value={addresses.addrPostal}
                onChange={(e) => addresses.setAddrPostal(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">
                {t('vault.addressCountry')}
              </span>
              <input
                aria-label={t('vault.addressCountry')}
                value={addresses.addrCountry}
                onChange={(e) => addresses.setAddrCountry(e.target.value)}
                className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[12px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2 border-t border-[var(--aether-border)]">
            <button
              type="button"
              onClick={addresses.closeAddressForm}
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

      {addresses.vaultAddresses.length === 0 ? (
        <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] py-14 px-6 text-center space-y-3">
          <div className="w-12 h-12 mx-auto rounded-[16px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
            <MapPin className="w-6 h-6" />
          </div>
          <div className="text-[14px] font-semibold text-chrome">{t('vault.addressesEmpty')}</div>
          <button
            type="button"
            onClick={addresses.openNewAddressForm}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12.5px] font-semibold hover:opacity-95"
          >
            <Plus className="w-4 h-4" />
            {t('vault.newAddress')}
          </button>
        </div>
      ) : addresses.filteredAddresses.length === 0 ? (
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
          {addresses.filteredAddresses.map((addr) => {
            const formattedSummary = formatAddressSummary(addr);
            return (
              <div
                key={addr.id}
                className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-semibold text-chrome truncate">
                      {addr.label || addr.fullName}
                    </div>
                    {addr.fullName && addr.label !== addr.fullName && (
                      <div className="text-[11.5px] text-chrome-secondary truncate">
                        {addr.fullName}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      aria-label={`${t('common.copy')} ${addr.label || addr.fullName}`}
                      title={t('common.copy')}
                      onClick={() => void onCopySecret(formattedSummary, t('vault.tabAddresses'))}
                      className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                    >
                      <Copy className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('common.edit')} ${addr.label || addr.fullName}`}
                      title={t('common.edit')}
                      onClick={() => addresses.openEditAddressForm(addr)}
                      className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                    </button>
                    {addresses.confirmDeleteAddressId === addr.id ? (
                      <div className="inline-flex items-center gap-1 ml-1">
                        <button
                          type="button"
                          onClick={async () => {
                            addresses.setConfirmDeleteAddressId(null);
                            await addresses.handleDeleteAddress(addr.id);
                          }}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          onClick={() => addresses.setConfirmDeleteAddressId(null)}
                          className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]"
                        >
                          {t('common.cancel')}
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        aria-label={`${t('common.delete')} ${addr.label || addr.fullName}`}
                        title={t('common.delete')}
                        onClick={() => addresses.setConfirmDeleteAddressId(addr.id)}
                        className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                <div className="rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] px-3.5 py-2.5 text-[11.5px] text-chrome-secondary space-y-0.5 leading-snug">
                  {addr.line1 && <div>{addr.line1}</div>}
                  {addr.line2 && <div>{addr.line2}</div>}
                  {(addr.city || addr.state || addr.postalCode) && (
                    <div>{[addr.city, addr.state, addr.postalCode].filter(Boolean).join(', ')}</div>
                  )}
                  {addr.country && <div>{addr.country}</div>}
                  {(addr.email || addr.phone) && (
                    <div className="pt-1 text-[11px] text-chrome-muted flex flex-wrap gap-x-3 gap-y-0.5">
                      {addr.email && <span>{addr.email}</span>}
                      {addr.phone && <span>{addr.phone}</span>}
                    </div>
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
