import React from 'react';
import { Copy, Edit2, MapPin, Plus, ShieldCheck, Trash2, X } from 'lucide-react';
import { useI18n } from '../../../i18n';
import { EmptyState } from '../../ui/EmptyState';
import type { VaultAddressesController } from './useVaultAddresses';
import { formatAddressSummary } from './vaultTypes';

interface VaultAddressesTabProps {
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
        <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
          <MapPin className="w-4 h-4 text-tonal-teal" />
          {t('vault.addressesTitle')}
        </h2>
        <button
          type="button"
          onClick={addresses.openNewAddressForm}
          className="aether-btn-primary px-3.5 py-1.5"
        >
          <Plus className="w-3.5 h-3.5" />
          {t('vault.newAddress')}
        </button>
      </div>

      {addresses.showAddressForm && (
        <form
          onSubmit={(e) => void addresses.handleSaveAddress(e)}
          className="rounded-ae-2xl bg-tonal-surface-low p-5 space-y-3.5"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-body font-semibold text-chrome">
              {addresses.addressEditId ? t('vault.editAddress') : t('vault.newAddress')}
            </h3>
            <button
              type="button"
              aria-label={t('common.cancel')}
              onClick={addresses.closeAddressForm}
              className="btn-ghost p-1 rounded-ae-md"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressLabel')}
              </span>
              <input
                aria-label={t('vault.addressLabel')}
                value={addresses.addrLabel}
                onChange={(e) => addresses.setAddrLabel(e.target.value)}
                placeholder={t('vault.addressLabelPlaceholder')}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressFullName')}
              </span>
              <input
                aria-label={t('vault.addressFullName')}
                value={addresses.addrFullName}
                onChange={(e) => addresses.setAddrFullName(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressEmail')}
              </span>
              <input
                type="email"
                aria-label={t('vault.addressEmail')}
                value={addresses.addrEmail}
                onChange={(e) => addresses.setAddrEmail(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressPhone')}
              </span>
              <input
                aria-label={t('vault.addressPhone')}
                value={addresses.addrPhone}
                onChange={(e) => addresses.setAddrPhone(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressLine1')}
              </span>
              <input
                aria-label={t('vault.addressLine1')}
                value={addresses.addrLine1}
                onChange={(e) => addresses.setAddrLine1(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1 sm:col-span-2">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressLine2')}
              </span>
              <input
                aria-label={t('vault.addressLine2')}
                value={addresses.addrLine2}
                onChange={(e) => addresses.setAddrLine2(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressCity')}
              </span>
              <input
                aria-label={t('vault.addressCity')}
                value={addresses.addrCity}
                onChange={(e) => addresses.setAddrCity(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressState')}
              </span>
              <input
                aria-label={t('vault.addressState')}
                value={addresses.addrState}
                onChange={(e) => addresses.setAddrState(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressPostal')}
              </span>
              <input
                aria-label={t('vault.addressPostal')}
                value={addresses.addrPostal}
                onChange={(e) => addresses.setAddrPostal(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
            <label className="space-y-1">
              <span className="text-caption font-medium text-chrome-muted">
                {t('vault.addressCountry')}
              </span>
              <input
                aria-label={t('vault.addressCountry')}
                value={addresses.addrCountry}
                onChange={(e) => addresses.setAddrCountry(e.target.value)}
                className="aether-input text-caption"
              />
            </label>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2 border-t border-chrome">
            <button
              type="button"
              onClick={addresses.closeAddressForm}
              className="aether-btn-secondary px-3.5 py-2"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              className="aether-btn-primary px-4 py-2"
            >
              <ShieldCheck className="w-3.5 h-3.5" />
              {t('vault.saveEncrypted')}
            </button>
          </div>
        </form>
      )}

      {addresses.vaultAddresses.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low">
          <EmptyState
            icon={<MapPin className="w-5 h-5" />}
            title={t('vault.addressesEmpty')}
            action={
              <button
                type="button"
                onClick={addresses.openNewAddressForm}
                className="aether-btn-primary px-4 py-2"
              >
                <Plus className="w-4 h-4" />
                {t('vault.newAddress')}
              </button>
            }
          />
        </div>
      ) : addresses.filteredAddresses.length === 0 ? (
        <EmptyState
          compact
          icon={<MapPin className="w-5 h-5" />}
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
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
          {addresses.filteredAddresses.map((addr) => {
            const formattedSummary = formatAddressSummary(addr);
            return (
              <div
                key={addr.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-body font-semibold text-chrome truncate">
                      {addr.label || addr.fullName}
                    </div>
                    {addr.fullName && addr.label !== addr.fullName && (
                      <div className="text-caption text-chrome-secondary truncate">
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
                      className="p-1.5 rounded-ae-md hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
                    >
                      <Copy className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label={`${t('common.edit')} ${addr.label || addr.fullName}`}
                      title={t('common.edit')}
                      onClick={() => addresses.openEditAddressForm(addr)}
                      className="p-1.5 rounded-ae-md hover:bg-tonal-surface text-chrome-muted hover:text-chrome"
                    >
                      <Edit2 className="w-3.5 h-3.5" />
                    </button>
                    {addresses.confirmDeleteAddressId === addr.id ? (
                      <div className="inline-flex items-center gap-1 ms-1">
                        <button
                          type="button"
                          onClick={async () => {
                            addresses.setConfirmDeleteAddressId(null);
                            await addresses.handleDeleteAddress(addr.id);
                          }}
                          className="aether-btn-danger px-2 py-1 rounded-ae-md text-caption"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          onClick={() => addresses.setConfirmDeleteAddressId(null)}
                          className="aether-btn-secondary px-2 py-1 rounded-ae-md text-caption"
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
                        className="p-1.5 rounded-ae-md hover:bg-status-danger-bg text-chrome-muted hover:text-status-danger-fg"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                <div className="pt-2 border-t border-chrome text-caption text-chrome-secondary space-y-0.5 leading-snug">
                  {addr.line1 && <div>{addr.line1}</div>}
                  {addr.line2 && <div>{addr.line2}</div>}
                  {(addr.city || addr.state || addr.postalCode) && (
                    <div>{[addr.city, addr.state, addr.postalCode].filter(Boolean).join(', ')}</div>
                  )}
                  {addr.country && <div>{addr.country}</div>}
                  {(addr.email || addr.phone) && (
                    <div className="pt-1 text-caption text-chrome-muted flex flex-wrap gap-x-3 gap-y-0.5">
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
