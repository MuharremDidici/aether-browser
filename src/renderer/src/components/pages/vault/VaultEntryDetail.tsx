import React from 'react';
import { Check, Copy, Edit2, Eye, EyeOff, FileText, Globe, Trash2 } from 'lucide-react';
import type { VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import type { DetailCopyField } from './vaultTypes';

export interface VaultEntryDetailProps {
  entry: VaultEntrySummary;
  revealedPassword: string | undefined;
  confirmingDelete: boolean;
  detailCopied: DetailCopyField | null;
  totpSlot?: React.ReactNode;
  onEdit: (id: string) => void;
  onRequestDelete: (id: string) => void;
  onConfirmDelete: (id: string) => Promise<void>;
  onCancelDelete: () => void;
  onCopyUsername: (username: string) => Promise<boolean>;
  onToggleReveal: (id: string) => void;
  onCopyPassword: (id: string) => Promise<boolean>;
  onFlashDetailCopy: (field: DetailCopyField) => void;
}

export const VaultEntryDetail: React.FC<VaultEntryDetailProps> = ({
  entry,
  revealedPassword,
  confirmingDelete,
  detailCopied,
  totpSlot,
  onEdit,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  onCopyUsername,
  onToggleReveal,
  onCopyPassword,
  onFlashDetailCopy,
}) => {
  const { t } = useI18n();

  return (
    <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-5 space-y-5">
      <div className="flex items-start justify-between gap-3 pb-4 border-b border-[var(--aether-border)]">
        <div className="min-w-0 space-y-1">
          <div className="flex items-center gap-2 flex-wrap">
            <h2 className="text-[17px] font-bold text-chrome truncate">{entry.title}</h2>
            {entry.hasTotp && (
              <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold">
                {t('vault.totpBadge')}
              </span>
            )}
          </div>
          {entry.origin && (
            <div className="inline-flex items-center gap-1.5 text-[12px] font-mono text-[var(--aether-tonal-teal)] break-all">
              <Globe className="w-3.5 h-3.5 shrink-0" />
              <span>{entry.origin}</span>
            </div>
          )}
        </div>
        <div className="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => onEdit(entry.id)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
          >
            <Edit2 className="w-3.5 h-3.5" />
            {t('common.edit')}
          </button>
          {confirmingDelete ? (
            <div className="inline-flex items-center gap-1">
              <button
                type="button"
                onClick={async () => {
                  await onConfirmDelete(entry.id);
                }}
                className="px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold"
              >
                {t('vault.confirmDelete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[12px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              aria-label={t('common.delete')}
              title={t('common.delete')}
              onClick={() => onRequestDelete(entry.id)}
              className="p-2 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Credential Fields */}
      <div className="space-y-3">
        {/* Username */}
        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('vault.username')}
            </div>
            <div className="text-[13.5px] font-medium text-chrome truncate mt-0.5 select-text">
              {entry.username}
            </div>
          </div>
          <button
            type="button"
            onClick={async () => {
              const ok = await onCopyUsername(entry.username);
              if (ok) onFlashDetailCopy('user');
            }}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11.5px] font-medium shrink-0"
          >
            {detailCopied === 'user' ? (
              <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            ) : (
              <Copy className="w-3.5 h-3.5" />
            )}
            {t('common.copy')}
          </button>
        </div>

        {/* Password */}
        <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
              {t('vault.password')}
            </div>
            <div className="font-mono text-[13.5px] text-chrome break-all mt-0.5 select-text">
              {revealedPassword ? (
                <span className="text-[var(--aether-tonal-teal)]">{revealedPassword}</span>
              ) : (
                <span className="tracking-widest text-chrome-muted">••••••••••••••</span>
              )}
            </div>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => onToggleReveal(entry.id)}
              aria-pressed={Boolean(revealedPassword)}
              aria-label={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
              title={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
              className="p-2 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome"
            >
              {revealedPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
            </button>
            <button
              type="button"
              onClick={async () => {
                const ok = await onCopyPassword(entry.id);
                if (ok) onFlashDetailCopy('pass');
              }}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11.5px] font-semibold"
            >
              {detailCopied === 'pass' ? (
                <Check className="w-3.5 h-3.5" />
              ) : (
                <Copy className="w-3.5 h-3.5" />
              )}
              {t('common.copy')}
            </button>
          </div>
        </div>

        {/* Live TOTP Authenticator Panel */}
        {totpSlot}

        {/* Notes */}
        {entry.notes && (
          <div className="rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1">
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
              <FileText className="w-3 h-3" />
              {t('notes.title')}
            </div>
            <p className="text-[12.5px] text-chrome-secondary whitespace-pre-wrap break-words leading-relaxed">
              {entry.notes}
            </p>
          </div>
        )}
      </div>
    </div>
  );
};
