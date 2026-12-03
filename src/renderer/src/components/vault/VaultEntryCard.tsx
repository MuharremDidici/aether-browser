import React from 'react';
import { Clock, Copy, Edit2, Eye, EyeOff, FileText, Trash2 } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../i18n';
import { formatTotpDisplay } from './vaultUtils';

export interface VaultEntryCardProps {
  entry: VaultEntrySummary;
  totp?: TotpCode;
  revealedPassword?: string;
  confirmingDelete: boolean;
  onCopyUsername: () => void;
  onCopyPassword: () => void;
  onCopyTotp: (code: string) => void;
  onEdit: () => void;
  onToggleReveal: () => void;
  onRequestDelete: () => void;
  onConfirmDelete: () => void;
  onCancelDelete: () => void;
}

export const VaultEntryCard: React.FC<VaultEntryCardProps> = ({
  entry,
  totp,
  revealedPassword,
  confirmingDelete,
  onCopyUsername,
  onCopyPassword,
  onCopyTotp,
  onEdit,
  onToggleReveal,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
}) => {
  const { t } = useI18n();
  const totpPeriod = totp?.period || 30;
  const totpPct = totp
    ? Math.max(0, Math.min(100, (totp.remainingSecs / totpPeriod) * 100))
    : 0;

  return (
    <div className="p-3.5 rounded-xl bg-chrome-surface border border-chrome space-y-2.5">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="text-[13px] font-semibold truncate">{entry.title}</span>
            {entry.hasTotp && (
              <span className="px-1.5 py-0.5 rounded bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10px] font-semibold shrink-0">
                {t('vault.totpBadge')}
              </span>
            )}
          </div>
          <div className="text-[11px] text-chrome-muted truncate">
            {entry.username} • {entry.origin}
          </div>
          {entry.notes && (
            <div className="mt-1 flex items-center gap-1 text-[11px] text-chrome-muted truncate">
              <FileText className="w-3 h-3 shrink-0 opacity-70" />
              <span className="truncate">{entry.notes}</span>
            </div>
          )}
          {revealedPassword && (
            <div className="mt-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome font-mono text-[12px] text-[var(--aether-success-fg)] select-text inline-block">
              {revealedPassword}
            </div>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.userBtn')}`}
            onClick={onCopyUsername}
            className="px-2 py-1 rounded-lg bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[11px]"
          >
            {t('vault.userBtn')}
          </button>
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.passBtn')}`}
            onClick={onCopyPassword}
            className="flex items-center gap-1 px-2 py-1 rounded-lg bg-accent-soft text-accent hover:opacity-90 text-[11px] font-medium"
          >
            <Copy className="w-3 h-3" />
            {t('vault.passBtn')}
          </button>
          <button
            type="button"
            aria-label={`${t('common.edit')} ${entry.title}`}
            title={t('common.edit')}
            onClick={onEdit}
            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            <Edit2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={`${t('vault.password')}: ${entry.title}`}
            title={t('vault.password')}
            onClick={onToggleReveal}
            className="p-1.5 rounded-lg hover:bg-chrome-hover text-chrome-muted hover:text-chrome"
          >
            {revealedPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
          </button>
          {confirmingDelete ? (
            <div className="inline-flex items-center gap-1 ml-1">
              <button
                type="button"
                onClick={onConfirmDelete}
                className="px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-fg)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
              >
                {t('vault.confirmDelete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2 py-1 rounded-lg bg-chrome-elevated hover:bg-chrome-hover text-[11px]"
              >
                {t('common.cancel')}
              </button>
            </div>
          ) : (
            <button
              type="button"
              aria-label={t('common.delete')}
              title={t('common.delete')}
              onClick={onRequestDelete}
              className="p-1.5 rounded-lg hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Live 6-digit TOTP 2FA bar */}
      {entry.hasTotp && totp && (
        <div className="flex items-center justify-between gap-3 pt-2 border-t border-chrome">
          <div className="flex items-center gap-3 min-w-0 flex-1">
            <span className="text-[11px] text-chrome-muted shrink-0">{t('vault.totpCode')}</span>
            <span className="font-mono text-[15px] font-bold tracking-widest text-accent tabular-nums">
              {formatTotpDisplay(totp.code)}
            </span>
            <div className="flex-1 max-w-[140px] space-y-0.5">
              <div className="h-1.5 rounded-full bg-chrome-bg overflow-hidden">
                <div
                  className={`h-full transition-[width] duration-300 ${
                    totp.remainingSecs <= 5
                      ? 'bg-[var(--aether-danger-fg)]'
                      : 'bg-[var(--aether-success-fg)]'
                  }`}
                  style={{ width: `${totpPct}%` }}
                />
              </div>
            </div>
            <span className="inline-flex items-center gap-1 text-[10px] font-mono text-chrome-muted tabular-nums shrink-0">
              <Clock className="w-3 h-3" />
              {t('vault.totpExpires', { secs: totp.remainingSecs })}
            </span>
          </div>
          <button
            type="button"
            onClick={() => onCopyTotp(totp.code)}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] hover:opacity-90 text-[11px] font-medium shrink-0"
          >
            <Copy className="w-3 h-3" />
            {t('vault.totpCopy')}
          </button>
        </div>
      )}
    </div>
  );
};
