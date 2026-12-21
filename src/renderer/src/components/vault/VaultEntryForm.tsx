import React, { useEffect, useMemo, useState } from 'react';
import { Eye, EyeOff, FileText, KeyRound, RefreshCw, Star, X } from 'lucide-react';
import type { VaultEntryCategory } from '@shared/security-types';
import { useI18n } from '../../i18n';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { normalizeVaultOrigin, scorePasswordStrength } from './vaultUtils';

export { normalizeVaultOrigin };

export function isValidTotpInput(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (/^otpauth:\/\/totp\//i.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      const sec = (parsed.searchParams.get('secret') ?? '').replace(/\s+/g, '');
      return /^[A-Z2-7]{8,}=*$/i.test(sec);
    } catch {
      return false;
    }
  }
  const cleaned = trimmed.replace(/[\s-]+/g, '');
  return /^[A-Z2-7]{8,}=*$/i.test(cleaned);
}

export interface VaultEntryFormProps {
  compact?: boolean;
  editId?: string;
  title: string;
  origin: string;
  username: string;
  password: string;
  showFormPassword: boolean;
  notes: string;
  totpSecret: string;
  category?: VaultEntryCategory;
  favorite?: boolean;
  tags?: string[];
  onChangeTitle: (v: string) => void;
  onChangeOrigin: (v: string) => void;
  onChangeUsername: (v: string) => void;
  onChangePassword: (v: string) => void;
  onToggleShowFormPassword: () => void;
  onChangeNotes: (v: string) => void;
  onChangeTotpSecret: (v: string) => void;
  onChangeCategory?: (v: VaultEntryCategory) => void;
  onToggleFavorite?: () => void;
  onChangeTags?: (tags: string[]) => void;
  onGeneratePassword: () => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
}

export const VaultEntryForm: React.FC<VaultEntryFormProps> = ({
  compact = false,
  editId,
  title,
  origin,
  username,
  password,
  showFormPassword,
  notes,
  totpSecret,
  category = 'login',
  favorite = false,
  tags = [],
  onChangeTitle,
  onChangeOrigin,
  onChangeUsername,
  onChangePassword,
  onToggleShowFormPassword,
  onChangeNotes,
  onChangeTotpSecret,
  onChangeCategory,
  onToggleFavorite,
  onChangeTags,
  onGeneratePassword,
  onSubmit,
  onCancel,
}) => {
  const { t } = useI18n();
  const [showTotpSecret, setShowTotpSecret] = useState(false);
  const [tagDraft, setTagDraft] = useState('');
  const [formError, setFormError] = useState('');

  useEffect(() => {
    setShowTotpSecret(false);
    setTagDraft('');
    setFormError('');
  }, [editId]);

  const isNote = category === 'note';
  const passwordStrength = useMemo(() => scorePasswordStrength(password), [password]);
  const totpValid = isNote || isValidTotpInput(totpSecret);
  const normalizedOrigin = isNote ? '' : normalizeVaultOrigin(origin);
  const originValid = isNote || normalizedOrigin !== null;

  const commitTags = (raw: string) => {
    if (!onChangeTags) return;
    const parts = raw
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length === 0) return;
    const existing = new Set(tags.map((tg) => tg.toLowerCase()));
    const next = [...tags];
    for (const part of parts) {
      if (!existing.has(part.toLowerCase()) && next.length < 16) {
        existing.add(part.toLowerCase());
        next.push(part);
      }
    }
    onChangeTags(next);
    setTagDraft('');
  };

  const removeTag = (tagToRemove: string) => {
    if (!onChangeTags) return;
    onChangeTags(tags.filter((tg) => tg !== tagToRemove));
  };

  return (
    <form
      noValidate
      onSubmit={(e) => {
        if (!title.trim()) {
          e.preventDefault();
          setFormError(t('vault.siteTitle'));
          return;
        }
        if (!isNote) {
          if (!originValid) {
            e.preventDefault();
            setFormError(t('vault.origin'));
            return;
          }
          if (!username.trim()) {
            e.preventDefault();
            setFormError(t('vault.username'));
            return;
          }
          if (!password) {
            e.preventDefault();
            setFormError(t('vault.password'));
            return;
          }
          if (!totpValid) {
            e.preventDefault();
            setFormError(t('vault.invalidTotp'));
            return;
          }
          if (normalizedOrigin && normalizedOrigin !== origin) {
            onChangeOrigin(normalizedOrigin);
          }
        }
        if (tagDraft.trim()) {
          commitTags(tagDraft);
        }
        setFormError('');
        onSubmit(e);
      }}
      className="p-4 rounded-r-2xl bg-[var(--aether-tonal-surface-low)] space-y-3.5"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="text-[13.5px] font-semibold text-chrome">
          {isNote
            ? editId
              ? t('vault.editNote')
              : t('vault.newNote')
            : editId
              ? t('vault.editEntry')
              : t('vault.newEntry')}
        </div>
        <div className="flex items-center gap-1.5">
          {onToggleFavorite && (
            <button
              type="button"
              aria-pressed={favorite}
              aria-label={favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              title={favorite ? t('vault.favoriteRemove') : t('vault.favoriteAdd')}
              onClick={onToggleFavorite}
              className={`p-1.5 rounded-r-md transition-colors ${
                favorite
                  ? 'bg-[var(--aether-warning-bg)] text-amber-400'
                  : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome'
              }`}
            >
              <Star className={`w-4 h-4 ${favorite ? 'fill-current' : ''}`} />
            </button>
          )}
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onCancel}
            className="p-1 rounded-r-md hover:bg-[var(--aether-tonal-surface)] text-chrome-muted hover:text-chrome"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Category segmented switch */}
      {onChangeCategory && !editId && (
        <div className="inline-flex items-center gap-1 p-1 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)]">
          <button
            type="button"
            aria-pressed={!isNote}
            onClick={() => onChangeCategory('login')}
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-r-md text-[11.5px] font-semibold transition-colors ${
              !isNote
                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <KeyRound className="w-3.5 h-3.5" />
            <span>{t('vault.categoryLogin')}</span>
          </button>
          <button
            type="button"
            aria-pressed={isNote}
            onClick={() => onChangeCategory('note')}
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-r-md text-[11.5px] font-semibold transition-colors ${
              isNote
                ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)]'
                : 'text-chrome-muted hover:text-chrome'
            }`}
          >
            <FileText className="w-3.5 h-3.5" />
            <span>{t('vault.categoryNote')}</span>
          </button>
        </div>
      )}

      <div className={`grid gap-2.5 ${compact || isNote ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
        <label className="block space-y-1">
          <span className="text-[11px] font-medium text-chrome-muted">{t('vault.siteTitle')}</span>
          <input
            required
            value={title}
            onChange={(e) => {
              onChangeTitle(e.target.value);
              if (formError) setFormError('');
            }}
            placeholder={isNote ? t('vault.newNote') : t('vault.siteTitle')}
            className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
          />
        </label>

        {!isNote && (
          <>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">{t('vault.origin')}</span>
              <input
                value={origin}
                onChange={(e) => {
                  onChangeOrigin(e.target.value);
                  if (formError) setFormError('');
                }}
                placeholder="https://github.com"
                className={`w-full px-3 py-2 rounded-r-lg bg-tonal-tile border text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] ${
                  originValid ? 'border-transparent' : 'border-[var(--aether-danger-border)]'
                }`}
              />
              {!originValid && (
                <span className="block text-[11px] text-[var(--aether-danger-fg)]">
                  {t('vault.origin')}
                </span>
              )}
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-chrome-muted">{t('vault.username')}</span>
              <input
                required
                value={username}
                onChange={(e) => {
                  onChangeUsername(e.target.value);
                  if (formError) setFormError('');
                }}
                placeholder={t('vault.username')}
                className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
              />
            </label>
            <div className="space-y-1.5">
              <label className="block space-y-1">
                <span className="text-[11px] font-medium text-chrome-muted">{t('vault.password')}</span>
                <div className="flex gap-1.5">
                  <div className="relative flex-1 min-w-0">
                    <input
                      required
                      type={showFormPassword ? 'text' : 'password'}
                      value={password}
                      onChange={(e) => {
                        onChangePassword(e.target.value);
                        if (formError) setFormError('');
                      }}
                      placeholder={t('vault.password')}
                      className="w-full px-3 py-2 pe-8 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
                    />
                    <button
                      type="button"
                      aria-label={showFormPassword ? t('vault.hidePassword') : t('vault.showPassword')}
                      aria-pressed={showFormPassword}
                      onClick={onToggleShowFormPassword}
                      className="absolute end-2 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
                    >
                      {showFormPassword ? (
                        <EyeOff className="w-3.5 h-3.5" />
                      ) : (
                        <Eye className="w-3.5 h-3.5" />
                      )}
                    </button>
                  </div>
                  <button
                    type="button"
                    onClick={onGeneratePassword}
                    title={t('vault.generate')}
                    className="flex items-center gap-1 px-2.5 py-2 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] hover:opacity-90 text-[11px] font-semibold shrink-0"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    {t('vault.generate')}
                  </button>
                </div>
              </label>
              {password.length > 0 && (
                <PasswordStrengthMeter
                  length={password.length}
                  level={passwordStrength.level}
                  bits={passwordStrength.bits}
                  showMinLength={false}
                />
              )}
            </div>
          </>
        )}
      </div>

      {/* Optional TOTP (login only) */}
      {!isNote && (
        <label className="block space-y-1">
          <span className="text-[11px] font-medium text-chrome-muted">{t('vault.totpSecret')}</span>
          <div className="relative">
            <input
              type={showTotpSecret ? 'text' : 'password'}
              value={totpSecret}
              onChange={(e) => {
                onChangeTotpSecret(e.target.value);
                if (formError) setFormError('');
              }}
              placeholder="JBSWY3DPEHPK3PXP / otpauth://totp/..."
              className={`w-full px-3 py-2 pe-8 rounded-r-lg bg-tonal-tile border text-[12px] text-chrome font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] ${
                totpValid ? 'border-transparent' : 'border-[var(--aether-danger-border)]'
              }`}
            />
            <button
              type="button"
              aria-label={showTotpSecret ? t('vault.hidePassword') : t('vault.showPassword')}
              aria-pressed={showTotpSecret}
              onClick={() => setShowTotpSecret((v) => !v)}
              className="absolute end-2 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
            >
              {showTotpSecret ? (
                <EyeOff className="w-3.5 h-3.5" />
              ) : (
                <Eye className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
          {!totpValid && (
            <span className="block text-[11px] text-[var(--aether-danger-fg)]">
              {t('vault.invalidTotp')}
            </span>
          )}
        </label>
      )}

      {/* Tags chip input */}
      {onChangeTags && (
        <div className="space-y-1.5">
          <label htmlFor="vault-entry-tags-input" className="text-[11px] font-medium text-chrome-muted block">
            {t('vault.tagsLabel')}
          </label>
          <div className="flex flex-wrap items-center gap-1.5 px-2.5 py-1.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] border border-transparent focus-within:border-[var(--aether-tonal-indigo)]">
            {tags.map((tag) => (
              <span
                key={tag}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-medium"
              >
                <span>{tag}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${tag}`}
                  onClick={() => removeTag(tag)}
                  className="hover:opacity-75"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
            <input
              id="vault-entry-tags-input"
              type="text"
              value={tagDraft}
              onChange={(e) => {
                const val = e.target.value;
                if (val.includes(',')) {
                  commitTags(val);
                } else {
                  setTagDraft(val);
                }
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ',') {
                  e.preventDefault();
                  commitTags(tagDraft);
                } else if (e.key === 'Backspace' && !tagDraft && tags.length > 0) {
                  removeTag(tags[tags.length - 1]!);
                }
              }}
              onBlur={() => {
                if (tagDraft.trim()) commitTags(tagDraft);
              }}
              placeholder={t('vault.tagsPlaceholder')}
              className="flex-1 min-w-[120px] bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted py-0.5"
            />
          </div>
        </div>
      )}

      {/* Multiline notes textarea */}
      <label className="block space-y-1">
        <span className="text-[11px] font-medium text-chrome-muted">
          {isNote ? t('vault.noteContent') : t('notes.title')}
        </span>
        <textarea
          rows={isNote ? 6 : 3}
          value={notes}
          onChange={(e) => onChangeNotes(e.target.value)}
          placeholder={isNote ? t('vault.noteContentPlaceholder') : t('notes.title')}
          className="w-full px-3 py-2 rounded-r-lg bg-tonal-tile border border-transparent text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] resize-y leading-relaxed"
        />
      </label>

      {formError && (
        <p className="text-[11px] text-[var(--aether-danger-fg)]">{formError}</p>
      )}

      <div className="flex justify-end gap-2 pt-1">
        <button
          type="button"
          onClick={onCancel}
          className="px-3.5 py-2 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)]"
        >
          {t('common.cancel')}
        </button>
        <button
          type="submit"
          disabled={!totpValid}
          className="px-4 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
        >
          {t('vault.saveEncrypted')}
        </button>
      </div>
    </form>
  );
};
