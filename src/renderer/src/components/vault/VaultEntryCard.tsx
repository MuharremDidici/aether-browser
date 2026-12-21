import React, { useEffect, useRef, useState } from 'react';
import { Check, Copy, Edit2, Eye, EyeOff, FileText, Star, Trash2, User } from 'lucide-react';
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

export function getEntryAvatarColor(seed: string): string {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return AVATAR_PALETTE[Math.abs(hash) % AVATAR_PALETTE.length] ?? '#2563EB';
}

export function getEntryMonogram(title: string, origin: string): string {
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
  healthSeverity?: 'none' | 'warning' | 'critical';
  onSelect?: (id: string) => void;
  onToggleFavorite?: (entry: VaultEntrySummary) => void;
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
  healthSeverity = 'none',
  onSelect,
  onToggleFavorite,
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

  // Master-Detail left list row: stylized monogram + favorite + 2FA + health dot + hover quick-copy user & pass
  if (onSelect && !compact) {
    return (
      <div
        className={`group relative flex items-center gap-2 px-3 py-2.5 rounded-r-lg transition-[background-color,box-shadow] shadow-[var(--aether-shadow-rest)] ${
          selected
            ? 'bg-tonal-tile ring-2 ring-[var(--aether-tonal-indigo)]'
            : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        <button
          type="button"
          tabIndex={0}
          onClick={() => onSelect(entry.id)}
          className="flex-1 min-w-0 flex items-center gap-2.5 text-start cursor-pointer rounded-[8px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
        >
          <div className="relative shrink-0">
            <div
              aria-hidden="true"
              className="w-8 h-8 rounded-r-md flex items-center justify-center text-[11px] font-semibold tracking-tight"
              style={{
                backgroundColor: `${avatarColor}18`,
                color: avatarColor,
              }}
            >
              {monogram}
            </div>
            {healthSeverity !== 'none' && (
              <span
                aria-label={t('vault.filterIssues')}
                className={`absolute -top-0.5 -end-0.5 w-2.5 h-2.5 rounded-full ring-2 ring-[var(--aether-tonal-surface-low)] ${
                  healthSeverity === 'critical' ? 'bg-rose-500' : 'bg-amber-400'
                }`}
              />
            )}
          </div>
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5 min-w-0">
              <span className="text-[13px] font-semibold text-chrome truncate">
                {entry.title}
              </span>
              {entry.favorite && (
                <Star className="w-3 h-3 text-amber-400 fill-current shrink-0" aria-hidden="true" />
              )}
              {entry.hasTotp && (
                <span className="px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold shrink-0">
                  {t('vault.totpBadge')}
                </span>
              )}
            </div>
            <div className="text-[11.5px] text-chrome-muted truncate">
              {entry.username || entry.origin}
            </div>
          </div>
        </button>

        <div className="shrink-0 flex items-center gap-1">
          {onToggleFavorite && (
            <button
              type="button"
              aria-pressed={Boolean(entry.favorite)}
              aria-label={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              title={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              onClick={(e) => {
                e.stopPropagation();
                onToggleFavorite(entry);
              }}
              className={`p-1 rounded-[6px] transition-opacity ${
                entry.favorite
                  ? 'opacity-100 text-amber-400 hover:bg-[var(--aether-warning-bg)]'
                  : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 text-chrome-muted hover:text-amber-400 hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Star className={`w-3.5 h-3.5 ${entry.favorite ? 'fill-current' : ''}`} />
            </button>
          )}
          {entry.username && (
            <button
              type="button"
              aria-label={`${t('common.copy')} ${t('vault.userBtn')}: ${entry.title}`}
              title={`${t('common.copy')} ${t('vault.userBtn')}`}
              onClick={(e) => {
                e.stopPropagation();
                void Promise.resolve(onCopyUsername(entry.username)).then((ok) => {
                  if (ok !== false) flashCopied('user');
                });
              }}
              className={`p-1 rounded-[6px] text-[11px] font-medium transition-opacity ${
                copiedField === 'user'
                  ? 'opacity-100 bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus:opacity-100 bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
              }`}
            >
              {copiedField === 'user' ? (
                <Check className="w-3 h-3" />
              ) : (
                <User className="w-3 h-3" />
              )}
            </button>
          )}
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
            className={`inline-flex items-center gap-1 px-2 py-1 rounded-[8px] text-[11px] font-medium transition-opacity ${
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
      </div>
    );
  }

  const entrySummary = (
    <>
      <div className="relative shrink-0 mt-0.5">
        <div
          aria-hidden="true"
          className="w-8 h-8 rounded-r-md flex items-center justify-center text-[11px] font-semibold"
          style={{
            backgroundColor: `${avatarColor}18`,
            color: avatarColor,
          }}
        >
          {monogram}
        </div>
        {healthSeverity !== 'none' && (
          <span
            aria-label={t('vault.filterIssues')}
            className={`absolute -top-0.5 -end-0.5 w-2.5 h-2.5 rounded-full ring-2 ring-[var(--aether-tonal-surface-low)] ${
              healthSeverity === 'critical' ? 'bg-rose-500' : 'bg-amber-400'
            }`}
          />
        )}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-1.5">
          <span className="text-[13.5px] font-semibold text-chrome truncate">
            {entry.title}
          </span>
          {entry.favorite && (
            <Star className="w-3 h-3 text-amber-400 fill-current shrink-0" aria-hidden="true" />
          )}
          {entry.hasTotp && (
            <span className="px-1.5 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold shrink-0">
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
      className={`p-3.5 rounded-r-xl bg-[var(--aether-tonal-surface-low)] space-y-2.5 transition-[background-color,box-shadow] ${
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
              className="w-full min-w-0 flex items-start gap-3 text-start cursor-pointer rounded-r-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-tonal-indigo)]"
            >
              {entrySummary}
            </button>
          ) : (
            <div className="min-w-0 flex-1 flex items-start gap-3">{entrySummary}</div>
          )}
          {revealedPassword && (
            <div className="mt-2 ms-11 px-3 py-1.5 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] font-mono text-[12px] text-[var(--aether-tonal-teal)] select-text break-all max-w-full">
              {revealedPassword}
            </div>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1 shrink-0">
          {onToggleFavorite && (
            <button
              type="button"
              aria-pressed={Boolean(entry.favorite)}
              aria-label={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              title={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              onClick={() => onToggleFavorite(entry)}
              className={`p-1.5 rounded-r-md ${
                entry.favorite
                  ? 'text-amber-400 bg-[var(--aether-warning-bg)]'
                  : 'text-chrome-muted hover:text-amber-400 hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <Star className={`w-3.5 h-3.5 ${entry.favorite ? 'fill-current' : ''}`} />
            </button>
          )}
          <button
            type="button"
            title={`${t('common.copy')} ${t('vault.userBtn')}`}
            onClick={() => {
              void Promise.resolve(onCopyUsername(entry.username)).then((ok) => {
                if (ok !== false) flashCopied('user');
              });
            }}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-r-md text-[11px] font-medium transition-colors shadow-[var(--aether-shadow-rest)] ${
              copiedField === 'user'
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome'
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
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-r-md text-[11px] font-semibold transition-colors ${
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
            className="p-1.5 rounded-r-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            <Edit2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            aria-label={`${revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}: ${entry.title}`}
            aria-pressed={Boolean(revealedPassword)}
            title={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
            onClick={() => onToggleReveal(entry.id)}
            className="p-1.5 rounded-r-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            {revealedPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
          </button>
          {confirmingDelete ? (
            <div className="inline-flex items-center gap-1 ms-1">
              <button
                type="button"
                onClick={() => void onConfirmDelete(entry.id)}
                className="px-2 py-1 rounded-r-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[11px] font-semibold"
              >
                {t('vault.confirmDelete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2 py-1 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px]"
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
              className="p-1.5 rounded-r-md hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Live 6-digit TOTP 2FA bar with circular countdown ring */}
      {entry.hasTotp && totp && (
        <div className="flex flex-wrap items-center justify-between gap-2.5 p-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)]">
          <div className="flex items-center gap-2.5 min-w-0 flex-1">
            <TotpCountdownRing
              remainingSecs={effectiveTotpRemaining}
              expiresAtMs={totpExpiresAtMs}
              period={totpPeriod}
              size={26}
            />
            <div className="min-w-0">
              <div className="font-mono text-[11px] uppercase tracking-wider text-[var(--aether-tonal-teal)] leading-none mb-0.5">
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
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold shrink-0"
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
