import React from 'react';
import { Copy, Fingerprint, Plus, Trash2, X } from 'lucide-react';
import type { PasskeyAlgorithm, VaultPasskeySummary } from '@shared/types';
import { formatRelativeDays } from '../../vault/vaultUtils';

interface VaultPasskeysSectionProps {
  compact: boolean;
  busy: boolean;
  passkeys: VaultPasskeySummary[];
  showPasskeyForm: boolean;
  pkRpId: string;
  pkUserName: string;
  pkAlgorithm: PasskeyAlgorithm;
  confirmDeletePkId: string | null;
  onToggleForm: () => void;
  onSubmit: (e: React.FormEvent) => void;
  onRpIdChange: (val: string) => void;
  onUserNameChange: (val: string) => void;
  onAlgorithmChange: (alg: PasskeyAlgorithm) => void;
  onCopyPublicKey: (publicKeyB64: string, rpId: string) => void;
  onRequestDelete: (id: string) => void;
  onCancelDelete: () => void;
  onConfirmDelete: (id: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const VaultPasskeysSection: React.FC<VaultPasskeysSectionProps> = ({
  compact,
  busy,
  passkeys,
  showPasskeyForm,
  pkRpId,
  pkUserName,
  pkAlgorithm,
  confirmDeletePkId,
  onToggleForm,
  onSubmit,
  onRpIdChange,
  onUserNameChange,
  onAlgorithmChange,
  onCopyPublicKey,
  onRequestDelete,
  onCancelDelete,
  onConfirmDelete,
  t,
}) => (
  <section className="space-y-3">
    <div className="flex items-center justify-between gap-2">
      <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
        <Fingerprint className="w-4 h-4 text-tonal-teal" />
        <span>{t('vault.passkeysTitle')}</span>
        <span className="font-mono text-micro text-chrome-muted tabular-nums">
          ({passkeys.length})
        </span>
      </h2>
      <button
        type="button"
        onClick={onToggleForm}
        className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-medium hover:opacity-90"
      >
        <Plus className="w-3.5 h-3.5" />
        <span>{t('vault.pkNewBtn')}</span>
      </button>
    </div>

    {showPasskeyForm && (
      <form
        onSubmit={onSubmit}
        className="rounded-ae-2xl bg-tonal-surface-low p-4 grid gap-3 md:grid-cols-4"
      >
        <input
          type="text"
          required
          aria-label={t('vault.pkRpIdAria')}
          placeholder={t('vault.pkRpIdPlaceholder')}
          value={pkRpId}
          onChange={(e) => onRpIdChange(e.target.value)}
          className="aether-input text-caption"
        />
        <input
          type="text"
          required
          aria-label={t('vault.pkUserAria')}
          placeholder={t('vault.pkUserPlaceholder')}
          value={pkUserName}
          onChange={(e) => onUserNameChange(e.target.value)}
          className="aether-input text-caption"
        />
        <select
          aria-label={t('vault.pkAlgAria')}
          value={pkAlgorithm}
          onChange={(e) => onAlgorithmChange(e.target.value as PasskeyAlgorithm)}
          className="aether-input text-caption"
        >
          <option value="ES256">ES256 (P-256)</option>
          <option value="EdDSA">EdDSA (Ed25519)</option>
        </select>
        <button type="submit" disabled={busy} className="aether-btn-primary px-3 py-2">
          {t('vault.pkCreateBtn')}
        </button>
      </form>
    )}

    {passkeys.length === 0 ? (
      <div className="rounded-ae-2xl bg-tonal-surface-low py-8 px-6 text-center space-y-2">
        <div className="w-10 h-10 mx-auto rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
          <Fingerprint className="w-5 h-5" />
        </div>
        <div className="text-body font-medium text-chrome-secondary">
          {t('vault.passkeysEmpty')}
        </div>
      </div>
    ) : (
      <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
        {passkeys.map((pk) => (
          <div key={pk.id} className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <div className="text-body font-semibold text-chrome truncate">{pk.rpId}</div>
                <div className="text-caption text-chrome-muted truncate">{pk.userName}</div>
              </div>
              <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-mono font-semibold shrink-0">
                {pk.algorithm}
              </span>
            </div>
            <div className="text-caption font-mono text-chrome-muted truncate">
              {t('vault.pkSignCount', { count: pk.signCount })} · {pk.credentialId.slice(0, 22)}...
            </div>
            <div className="flex items-center justify-between gap-2 pt-2 border-t border-chrome text-caption text-chrome-muted">
              <span className="tabular-nums text-micro">
                {t('vault.metaCreated')}: {formatRelativeDays(pk.createdAt, t)}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => onCopyPublicKey(pk.publicKeyB64, pk.rpId)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium"
                >
                  <Copy className="w-3 h-3" />
                  <span>{t('vault.pkPubKeyBtn')}</span>
                </button>
                {confirmDeletePkId === pk.id ? (
                  <div className="inline-flex items-center gap-1">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => onConfirmDelete(pk.id)}
                      className="aether-btn-danger px-2 py-1 rounded-ae-md text-caption"
                    >
                      {t('vault.confirmDelete')}
                    </button>
                    <button
                      type="button"
                      aria-label={t('common.cancel')}
                      onClick={onCancelDelete}
                      className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onRequestDelete(pk.id)}
                    aria-label={t('vault.pkDeleteAria', { rpId: pk.rpId })}
                    className="inline-flex items-center justify-center w-6 h-6 min-w-6 min-h-6 rounded-ae-md bg-tonal-surface hover:text-status-danger-fg text-chrome-muted"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>
            </div>
          </div>
        ))}
      </div>
    )}
  </section>
);
