import React, { useMemo } from 'react';
import {
  AlertTriangle,
  Calendar,
  Check,
  Clock,
  Copy,
  CopyPlus,
  Edit2,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  Globe,
  RefreshCw,
  Star,
  Tag,
  Trash2,
} from 'lucide-react';
import type { VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { PasswordStrengthMeter } from '../../vault/PasswordStrengthMeter';
import { getEntryAvatarColor, getEntryMonogram } from '../../vault/VaultEntryCard';
import {
  formatRelativeDays,
  isSafeHttpUrl,
  scorePasswordStrength,
} from '../../vault/vaultUtils';
import type { DetailCopyField } from './vaultTypes';

export interface VaultEntryDetailProps {
  entry: VaultEntrySummary;
  revealedPassword: string | undefined;
  confirmingDelete: boolean;
  detailCopied: DetailCopyField | null;
  healthIssues?: Array<'weak' | 'short' | 'reused' | 'old'>;
  totpSlot?: React.ReactNode;
  onEdit: (id: string) => void;
  onDuplicate?: (id: string) => void;
  onToggleFavorite?: (entry: VaultEntrySummary) => void;
  onOpenSite?: (url: string) => void;
  onRotatePassword?: (id: string) => void;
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
  healthIssues = [],
  totpSlot,
  onEdit,
  onDuplicate,
  onToggleFavorite,
  onOpenSite,
  onRotatePassword,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  onCopyUsername,
  onToggleReveal,
  onCopyPassword,
  onFlashDetailCopy,
}) => {
  const { t } = useI18n();
  const safeSiteUrl = isSafeHttpUrl(entry.origin);
  const avatarColor = getEntryAvatarColor(entry.origin || entry.title);
  const monogram = getEntryMonogram(entry.title, entry.origin);

  const revealedStrength = useMemo(
    () => (revealedPassword ? scorePasswordStrength(revealedPassword) : null),
    [revealedPassword]
  );

  const hasWeakOrOld =
    healthIssues.includes('weak') ||
    healthIssues.includes('short') ||
    healthIssues.includes('reused') ||
    healthIssues.includes('old');

  return (
    <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-5 space-y-5">
      {/* Hero Header */}
      <div className="flex flex-wrap items-start justify-between gap-3 pb-4 border-b border-[var(--aether-border)]">
        <div className="flex items-start gap-3 min-w-0 flex-1">
          <div
            aria-hidden="true"
            className="w-11 h-11 rounded-r-xl flex items-center justify-center text-[14px] font-bold shrink-0"
            style={{
              backgroundColor: `${avatarColor}1c`,
              color: avatarColor,
            }}
          >
            {monogram}
          </div>
          <div className="min-w-0 space-y-1 flex-1">
            <div className="flex items-center gap-2 flex-wrap">
              <h2 className="text-[17px] font-bold text-chrome truncate">{entry.title}</h2>
              {entry.hasTotp && (
                <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-semibold">
                  {t('vault.totpBadge')}
                </span>
              )}
              {healthIssues.map((issue) => (
                <span
                  key={issue}
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-[6px] text-[11px] font-semibold ${
                    issue === 'weak'
                      ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                      : 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]'
                  }`}
                >
                  <AlertTriangle className="w-3 h-3" />
                  <span>
                    {issue === 'weak'
                      ? t('vault.healthWeak')
                      : issue === 'short'
                        ? t('vault.healthShort')
                        : issue === 'reused'
                          ? t('vault.healthReused')
                          : t('vault.healthOld')}
                  </span>
                </span>
              ))}
            </div>
            {entry.origin && (
              <div className="inline-flex items-center gap-1.5 text-[12px] font-mono text-[var(--aether-tonal-teal)] break-all">
                <Globe className="w-3.5 h-3.5 shrink-0" />
                <span>{entry.origin}</span>
              </div>
            )}
          </div>
        </div>

        {/* Hero Action Buttons */}
        <div className="flex items-center gap-1.5 shrink-0 flex-wrap">
          {onToggleFavorite && (
            <button
              type="button"
              aria-pressed={Boolean(entry.favorite)}
              aria-label={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              title={entry.favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              onClick={() => onToggleFavorite(entry)}
              className={`p-2 rounded-r-md shadow-[var(--aether-shadow-rest)] transition-colors ${
                entry.favorite
                  ? 'bg-[var(--aether-warning-bg)] text-amber-400'
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-amber-400'
              }`}
            >
              <Star className={`w-3.5 h-3.5 ${entry.favorite ? 'fill-current' : ''}`} />
            </button>
          )}
          {safeSiteUrl && onOpenSite && (
            <button
              type="button"
              onClick={() => onOpenSite(safeSiteUrl)}
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-[var(--aether-tonal-teal)] text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              <span>{t('vault.openSite')}</span>
            </button>
          )}
          <button
            type="button"
            onClick={() => onEdit(entry.id)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
          >
            <Edit2 className="w-3.5 h-3.5" />
            <span>{t('common.edit')}</span>
          </button>
          {onDuplicate && (
            <button
              type="button"
              aria-label={t('vault.duplicateEntry')}
              title={t('vault.duplicateEntry')}
              onClick={() => onDuplicate(entry.id)}
              className="p-2 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome shadow-[var(--aether-shadow-rest)]"
            >
              <CopyPlus className="w-3.5 h-3.5" />
            </button>
          )}
          {confirmingDelete ? (
            <div className="inline-flex items-center gap-1">
              <button
                type="button"
                onClick={async () => {
                  await onConfirmDelete(entry.id);
                }}
                className="px-2.5 py-1.5 rounded-r-md bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[12px] font-semibold"
              >
                {t('vault.confirmDelete')}
              </button>
              <button
                type="button"
                onClick={onCancelDelete}
                className="px-2.5 py-1.5 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[12px]"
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
              className="p-2 rounded-r-md bg-tonal-tile shadow-[var(--aether-shadow-rest)] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)]"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Credential Fields */}
      <div className="space-y-3">
        {/* Username */}
        <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 flex items-center justify-between gap-3">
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
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome text-[11.5px] font-medium shrink-0"
          >
            {detailCopied === 'user' ? (
              <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            ) : (
              <Copy className="w-3.5 h-3.5" />
            )}
            <span>{t('common.copy')}</span>
          </button>
        </div>

        {/* Password */}
        <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-2.5">
          <div className="flex items-center justify-between gap-3">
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
              {hasWeakOrOld && onRotatePassword && (
                <button
                  type="button"
                  onClick={() => onRotatePassword(entry.id)}
                  className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-md bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[11px] font-semibold hover:opacity-90"
                >
                  <RefreshCw className="w-3 h-3" />
                  <span>{t('vault.rotatePasswordHint')}</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => onToggleReveal(entry.id)}
                aria-pressed={Boolean(revealedPassword)}
                aria-label={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
                title={revealedPassword ? t('vault.hidePassword') : t('vault.showPassword')}
                className="p-2 rounded-r-md bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-chrome-muted hover:text-chrome"
              >
                {revealedPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
              </button>
              <button
                type="button"
                onClick={async () => {
                  const ok = await onCopyPassword(entry.id);
                  if (ok) onFlashDetailCopy('pass');
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-r-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] hover:opacity-95 text-[11.5px] font-semibold"
              >
                {detailCopied === 'pass' ? (
                  <Check className="w-3.5 h-3.5" />
                ) : (
                  <Copy className="w-3.5 h-3.5" />
                )}
                <span>{t('common.copy')}</span>
              </button>
            </div>
          </div>

          {revealedStrength && revealedPassword && (
            <PasswordStrengthMeter
              length={revealedPassword.length}
              level={revealedStrength.level}
              bits={revealedStrength.bits}
              showMinLength={false}
            />
          )}
        </div>

        {/* Live TOTP Authenticator Panel */}
        {totpSlot}

        {/* Tags */}
        {entry.tags && entry.tags.length > 0 && (
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-2">
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
              <Tag className="w-3 h-3" />
              <span>{t('vault.tagsLabel')}</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {entry.tags.map((tag) => (
                <span
                  key={tag}
                  className="px-2.5 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11.5px] font-medium"
                >
                  {tag}
                </span>
              ))}
            </div>
          </div>
        )}

        {/* Multiline Notes */}
        {entry.notes && (
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3.5 space-y-1">
            <div className="font-mono text-[11px] font-semibold uppercase tracking-wider text-chrome-muted flex items-center gap-1.5">
              <FileText className="w-3 h-3" />
              <span>{t('notes.title')}</span>
            </div>
            <p className="text-[12.5px] text-chrome-secondary whitespace-pre-wrap break-words leading-relaxed">
              {entry.notes}
            </p>
          </div>
        )}

        {/* Metadata Grid */}
        <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3 space-y-0.5">
            <div className="flex items-center gap-1 text-[11px] font-mono uppercase tracking-wider text-chrome-muted">
              <Calendar className="w-3 h-3" />
              <span>{t('vault.metaCreated')}</span>
            </div>
            <div className="text-[12px] font-semibold text-chrome tabular-nums">
              {formatRelativeDays(entry.createdAt, t)}
            </div>
          </div>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3 space-y-0.5">
            <div className="flex items-center gap-1 text-[11px] font-mono uppercase tracking-wider text-chrome-muted">
              <Clock className="w-3 h-3" />
              <span>{t('vault.metaUpdated')}</span>
            </div>
            <div className="text-[12px] font-semibold text-chrome tabular-nums">
              {formatRelativeDays(entry.updatedAt, t)}
            </div>
          </div>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3 space-y-0.5">
            <div className="flex items-center gap-1 text-[11px] font-mono uppercase tracking-wider text-chrome-muted">
              <Globe className="w-3 h-3" />
              <span>{t('vault.metaLastUsed')}</span>
            </div>
            <div className="text-[12px] font-semibold text-chrome tabular-nums">
              {formatRelativeDays(entry.lastUsedAt, t)}
            </div>
          </div>
          <div className="rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] p-3 space-y-0.5">
            <div className="flex items-center gap-1 text-[11px] font-mono uppercase tracking-wider text-chrome-muted">
              <RefreshCw className="w-3 h-3" />
              <span>{t('vault.metaPasswordAge')}</span>
            </div>
            <div className="text-[12px] font-semibold text-chrome tabular-nums">
              {formatRelativeDays(entry.passwordUpdatedAt ?? entry.updatedAt ?? entry.createdAt, t)}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
