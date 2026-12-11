import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy, Edit2, Eye, EyeOff, FileText, Trash2 } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../i18n';
import { formatTotpDisplay } from './vaultUtils';
import { TotpCountdownRing } from './TotpCountdownRing';

const AVATAR_PALETTE = [
  '#4f46e5',
  '#0891b2',
  '#059669',
  '#7c3aed',
  '#d97706',
  '#e11d48',
  '#2563eb',
  '#0d9488',
];

function getEntryAvatarColor(seed: string): string {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return AVATAR_PALETTE[Math.abs(hash) % AVATAR_PALETTE.length] ?? '#4f46e5';
}

function getEntryMonogram(title: string, origin: string): string {
  const clean = (title || origin || '?').trim();
  const parts = clean.split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0]!.charAt(0)}${parts[1]!.charAt(0)}`.toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}

export interface VaultEntryCardProps {
  compact?: boolean;
  selected?: boolean;
  entry: VaultEntrySummary;
  totp?: TotpCode;
  revealedPassword?: string;
  confirmingDelete: boolean;
  onSelect?: () => void;
  onCopyUsername: () => void;
  onCopyPassword: () => void;
  onCopyTotp: (code: string) => void;
  onEdit: () => void;
  onToggleReveal: () => void;
  onRequestDelete: () => void;
  onConfirmDelete: () => void;
  onCancelDelete: () => void;
}

export const VaultEntryCard: React.FC<VaultEntryCardProps> = React.memo(({
  compact = false,
  selected = false,
  entry,
  totp,
  revealedPassword,
  confirmingDelete,
  onSelect,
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
  const [copiedField, setCopiedField] = useState<'user' | 'pass' | 'totp' | null>(null);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const flashCopied = (field: 'user' | 'pass' | 'totp') => {
    setCopiedField(field);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      setCopiedField(null);
      copyTimerRef.current = null;
    }, 1600);
  };

  const avatarColor = getEntryAvatarColor(entry.origin || entry.title);
  const monogram = getEntryMonogram(entry.title, entry.origin);
  const totpPeriod = totp?.period || 30;

  return (
    <div
      tabIndex={onSelect ? 0 : undefined}
      onClick={onSelect}
      onKeyDown={(e) => {
        if (onSelect && (e.key === 'Enter' || e.key === ' ') && e.target === e.currentTarget) {
          e.preventDefault();
          onSelect();
        }
      }}
      className={`aether-card p-3.5 rounded-2xl space-y-2.5 transition-[background-color,border-color,box-shadow] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)] ${
        onSelect ? 'cursor-pointer' : ''
      } ${selected ? 'border-accent bg-accent-soft/40' : ''}`}
    >
      <div className={`flex ${compact ? 'flex-col gap-2.5' : 'items-start justify-between gap-3'}`}>
        <div className="min-w-0 flex-1 flex items-start gap-3">
          <div
            aria-hidden="true"
            className="w-9 h-9 rounded-xl flex items-center justify-center text-[12px] font-bold text-white shrink-0 shadow-sm mt-0.5"
            style={{ backgroundColor: avatarColor }}
          >
            {monogram}
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <span className="text-[13.5px] font-semibold text-chrome truncate">
                {entry.title}
              </span>
              {entry.hasTotp && (
                <span className="px-1.5 py-0.5 rounded-md bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10.5px] font-semibold shrink-0">
                  {t('vault.totpBadge')}
                </span>
              )}
            </div>
            <div className="text-[11.5px] text-chrome-muted truncate">
              {entry.username}
              {entry.origin ? ` • ${entry.origin}` : ''}
            </div>
            {entry.notes && (
              <div className="mt-1 flex items-center gap-1 text-[11px] text-chrome-muted truncate">
                <FileText className="w-3 h-3 shrink-0 opacity-70" />
                <span className="truncate">{entry.notes}</span>
              </div>
            )}
            {revealedPassword && (
              <div
                onClick={(e) => e.stopPropagation()}
                className="mt-2 px-2.5 py-1.5 rounded-xl bg-chrome-bg border border-chrome font-mono text-[12px] text-[var(--aether-success-fg)] select-text break-all max-w-full"
              >
                {revealedPassword}
              </div>
            )}
          </div>
        </div>

        <div
          className="flex flex-wrap items-center gap-1 shrink-0"
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.userBtn')}`}
            onClick={() => {
              onCopyUsername();
              flashCopied('user');
            }}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg border text-[11px] font-medium transition-colors ${
              copiedField === 'user'
                ? 'bg-[var(--aether-success-bg)] border-[var(--aether-success-border)] text-[var(--aether-success-fg)]'
                : 'bg-chrome-bg border-chrome hover:bg-chrome-hover text-chrome-secondary hover:text-chrome'
            }`}
          >
            {copiedField === 'user' && <Check className="w-3 h-3" />}
            {t('vault.userBtn')}
          </button>
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.passBtn')}`}
            onClick={() => {
              onCopyPassword();
              flashCopied('pass');
            }}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold transition-colors ${
              copiedField === 'pass'
                ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                : 'bg-accent-soft text-accent hover:opacity-90'
            }`}
          >
            {copiedField === 'pass' ? (
              <Check className="w-3 h-3" />
            ) : (
              <Copy className="w-3 h-3" />
            )}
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
            aria-label={`${revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}: ${entry.title}`}
            title={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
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
                className="px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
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

      {/* Live 6-digit TOTP 2FA bar with circular countdown ring */}
      {entry.hasTotp && totp && (
        <div
          onClick={(e) => e.stopPropagation()}
          className="flex flex-wrap items-center justify-between gap-2.5 pt-2.5 border-t border-chrome"
        >
          <div className="flex items-center gap-2.5 min-w-0 flex-1">
            <TotpCountdownRing remainingSecs={totp.remainingSecs} period={totpPeriod} size={26} />
            <div className="min-w-0">
              <div className="text-[10px] uppercase tracking-wider text-chrome-muted leading-none mb-0.5">
                {t('vault.totpCode')}
              </div>
              <div className="font-mono text-[15px] font-bold tracking-[0.16em] text-accent tabular-nums leading-tight">
                {formatTotpDisplay(totp.code)}
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => {
              onCopyTotp(totp.code);
              flashCopied('totp');
            }}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg bg-[var(--aether-success-bg)] border border-[var(--aether-success-border)] text-[var(--aether-success-fg)] hover:opacity-90 text-[11px] font-semibold shrink-0"
          >
            {copiedField === 'totp' ? (
              <Check className="w-3 h-3" />
            ) : (
              <Copy className="w-3 h-3" />
            )}
            {t('vault.totpCopy')}
          </button>
        </div>
      )}
    </div>
  );
});
VaultEntryCard.displayName = 'VaultEntryCard';
