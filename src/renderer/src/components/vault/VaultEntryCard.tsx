import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy, Edit2, Eye, EyeOff, FileText, Trash2 } from 'lucide-react';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../i18n';
import { formatTotpDisplay } from './vaultUtils';
import { TotpCountdownRing } from './TotpCountdownRing';

const AVATAR_PALETTE = [
  '#2563EB',
  '#0891b2',
  '#059669',
  '#6366f1',
  '#d97706',
  '#e11d48',
  '#0d9488',
  '#475569',
];

function getEntryAvatarColor(seed: string): string {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return AVATAR_PALETTE[Math.abs(hash) % AVATAR_PALETTE.length] ?? '#2563EB';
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
  totpRemainingSecs?: number;
  totpExpiresAtMs?: number;
  revealedPassword?: string;
  confirmingDelete: boolean;
  onSelect?: (id: string) => void;
  onCopyUsername: (username: string) => Promise<boolean> | void;
  onCopyPassword: (id: string) => Promise<boolean> | void;
  onCopyTotp: (code: string) => Promise<boolean> | void;
  onEdit: (id: string) => void;
  onToggleReveal: (id: string) => void;
  onRequestDelete: (id: string) => void;
  onConfirmDelete: (id: string) => void | Promise<void>;
  onCancelDelete: () => void;
}

export const VaultEntryCard: React.FC<VaultEntryCardProps> = React.memo(({
  compact = false,
  selected = false,
  entry,
  totp,
  totpRemainingSecs,
  totpExpiresAtMs,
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
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const flashCopied = (field: 'user' | 'pass' | 'totp') => {
    if (!mountedRef.current) return;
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
  const effectiveTotpRemaining = totpRemainingSecs ?? totp?.remainingSecs ?? totpPeriod;

  // Master-Detail left list row: calm 2-line scannable row (32x32 monogram + Title + Username + optional 2FA + hover Copy Password)
  if (onSelect && !compact) {
    return (
      <div
        className={`group relative flex items-center gap-2.5 px-3 py-2.5 rounded-[12px] transition-[background-color,box-shadow] shadow-[var(--aether-shadow-rest)] ${
          selected
            ? 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] ring-2 ring-[var(--aether-tonal-indigo)]'
            : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        <button
          type="button"
          tabIndex={0}
          onClick={() => onSelect(entry.id)}
          className="flex-1 min-w-0 flex items-center gap-2.5 text-left cursor-pointer rounded-[8px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
        >
          <div
            aria-hidden="true"
            className="w-8 h-8 rounded-[10px] flex items-center justify-center text-[11px] font-semibold tracking-tight shrink-0"
            style={{
              backgroundColor: `${avatarColor}18`,
              color: avatarColor,
            }}
          >
            {monogram}
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5 min-w-0">
              <span className="text-[13px] font-semibold text-chrome truncate">
                {entry.title}
              </span>
              {entry.hasTotp && (
                <span className="px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10px] font-semibold shrink-0">
                  {t('vault.totpBadge')}
                </span>
              )}
            </div>
            <div className="text-[11.5px] text-chrome-muted truncate">
              {entry.username || entry.origin}
            </div>
          </div>
        </button>

        <button
          type="button"
          aria-label={`${t('common.copy')} ${t('vault.passBtn')}: ${entry.title}`}
          title={`${t('common.copy')} ${t('vault.passBtn')}`}
          onClick={(e) => {
            e.stopPropagation();
            void Promise.resolve(onCopyPassword(entry.id)).then((ok) => {
              if (ok !== false) flashCopied('pass');
            });
          }}
          className={`shrink-0 inline-flex items-center gap-1 px-2 py-1 rounded-[8px] text-[11px] font-medium transition-opacity ${
            copiedField === 'pass'
              ? 'opacity-100 bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
              : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
          }`}
        >
          {copiedField === 'pass' ? (
            <Check className="w-3 h-3" />
          ) : (
            <Copy className="w-3 h-3" />
          )}
          <span className="hidden sm:inline">{t('vault.passBtn')}</span>
        </button>
      </div>
    );
  }

  const entrySummary = (
    <>
      <div
        aria-hidden="true"
        className="w-8 h-8 rounded-[10px] flex items-center justify-center text-[11px] font-semibold shrink-0 mt-0.5"
        style={{
          backgroundColor: `${avatarColor}18`,
          color: avatarColor,
        }}
      >
        {monogram}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="text-[13.5px] font-semibold text-chrome truncate">
            {entry.title}
          </span>
          {entry.hasTotp && (
            <span className="px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[10.5px] font-semibold shrink-0">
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
      </div>
    </>
  );

  return (
    <div
      className={`p-3.5 rounded-[16px] bg-[var(--aether-tonal-surface-low)] space-y-2.5 transition-[background-color,box-shadow] ${
        selected ? 'ring-2 ring-[var(--aether-tonal-indigo)]' : ''
      }`}
    >
      <div className={`flex ${compact ? 'flex-col gap-2.5' : 'items-start justify-between gap-3'}`}>
        <div className="min-w-0 flex-1">
          {onSelect ? (
            <button
              type="button"
              tabIndex={0}
              onClick={() => onSelect(entry.id)}
              className="w-full min-w-0 flex items-start gap-3 text-left cursor-pointer rounded-[12px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            >
              {entrySummary}
            </button>
          ) : (
            <div className="min-w-0 flex-1 flex items-start gap-3">{entrySummary}</div>
          )}
          {revealedPassword && (
            <div className="mt-2 ml-11 px-3 py-1.5 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] font-mono text-[12px] text-[var(--aether-tonal-teal)] select-text break-all max-w-full">
              {revealedPassword}
            </div>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1 shrink-0">
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.userBtn')}`}
            onClick={() => {
              void Promise.resolve(onCopyUsername(entry.username)).then((ok) => {
                if (ok !== false) flashCopied('user');
              });
            }}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] text-[11px] font-medium transition-colors shadow-[var(--aether-shadow-rest)] ${
              copiedField === 'user'
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
            }`}
          >
            {copiedField === 'user' && <Check className="w-3 h-3" />}
            {t('vault.userBtn')}
          </button>
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.passBtn')}`}
            onClick={() => {
              void Promise.resolve(onCopyPassword(entry.id)).then((ok) => {
                if (ok !== false) flashCopied('pass');
              });
            }}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] text-[11px] font-semibold transition-colors ${
              copiedField === 'pass'
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95'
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
            onClick={() => onEdit(entry.id)}
            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            <Edit2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={`${revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}: ${entry.title}`}
            aria-pressed={Boolean(revealedPassword)}
            title={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
            onClick={() => onToggleReveal(entry.id)}
            className="p-1.5 rounded-[10px] hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            {revealedPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
          </button>
          {confirmingDelete ? (
            <div className="inline-flex items-center gap-1 ml-1">
              <button
                type="button"
                onClick={() => void onConfirmDelete(entry.id)}
                className="px-2 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
              >
                {t('vault.confirmDelete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px]"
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
              className="p-1.5 rounded-[10px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Live 6-digit TOTP 2FA bar with circular countdown ring */}
      {entry.hasTotp && totp && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 p-2.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
          <div className="flex items-center gap-2.5 min-w-0 flex-1">
            <TotpCountdownRing
              remainingSecs={effectiveTotpRemaining}
              expiresAtMs={totpExpiresAtMs}
              period={totpPeriod}
              size={26}
            />
            <div className="min-w-0">
              <div className="font-mono text-[10px] uppercase tracking-wider text-[var(--aether-tonal-teal)] leading-none mb-0.5">
                {t('vault.totpCode')}
              </div>
              <div className="font-mono text-[15px] font-bold tracking-[0.16em] text-[var(--aether-tonal-indigo)] tabular-nums leading-tight">
                {formatTotpDisplay(totp.code)}
              </div>
            </div>
          </div>
          <button
            type="button"
            onClick={() => {
              void Promise.resolve(onCopyTotp(totp.code)).then((ok) => {
                if (ok !== false) flashCopied('totp');
              });
            }}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-[10px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold shrink-0"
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
