import React, { useEffect, useMemo, useState } from 'react';
import { Eye, EyeOff, FileText, KeyRound, RefreshCw, Star, X } from 'lucide-react';
import type { VaultEntryCategory } from '@shared/security-types';
import { useI18n } from '../../i18n';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { normalizeVaultOrigin, scorePasswordStrength } from './vaultUtils';

export { normalizeVaultOrigin };

function isValidTotpInput(raw: string): boolean {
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

interface VaultEntryFormProps {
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
  onSubmit: (e: React.FormEvent, overrides?: { origin?: string; tags?: string[] }) => void;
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

  const commitTags = (raw: string): string[] => {
    if (!onChangeTags) return tags;
    const parts = raw
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    if (parts.length === 0) return tags;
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
    return next;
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
        const committedOrigin = !isNote && normalizedOrigin ? normalizedOrigin : origin;
        const committedTags = tagDraft.trim() ? commitTags(tagDraft) : tags;
        setFormError('');
        onSubmit(e, { origin: committedOrigin, tags: committedTags });
      }}
      className="p-4 rounded-ae-2xl bg-tonal-surface-low space-y-3.5"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="text-body font-semibold text-chrome">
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
              className={`p-1.5 rounded-ae-md transition-colors ${
                favorite
                  ? 'bg-status-warning-bg text-status-warning-fg'
                  : 'hover:bg-tonal-surface text-chrome-muted hover:text-chrome'
              }`}
            >
              <Star className={`w-4 h-4 ${favorite ? 'fill-current' : ''}`} />
            </button>
          )}
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={onCancel}
            className="btn-ghost p-1 rounded-ae-md"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Category segmented switch */}
      {onChangeCategory && !editId && (
        <div className="inline-flex items-center gap-1 p-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest">
          <button
            type="button"
            aria-pressed={!isNote}
            onClick={() => onChangeCategory('login')}
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-ae-md text-caption font-semibold transition-colors ${
              !isNote
                ? 'bg-tonal-indigo text-tonal-on-indigo'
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
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-ae-md text-caption font-semibold transition-colors ${
              isNote
                ? 'bg-tonal-indigo text-tonal-on-indigo'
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
          <span className="text-caption font-medium text-chrome-muted">{t('vault.siteTitle')}</span>
          <input
            required
            value={title}
            onChange={(e) => {
              onChangeTitle(e.target.value);
              if (formError) setFormError('');
            }}
            placeholder={isNote ? t('vault.newNote') : t('vault.siteTitle')}
            className="aether-input text-caption"
          />
        </label>

        {!isNote && (
          <>
            <label className="block space-y-1">
              <span className="text-caption font-medium text-chrome-muted">{t('vault.origin')}</span>
              <input
                value={origin}
                onChange={(e) => {
                  onChangeOrigin(e.target.value);
                  if (formError) setFormError('');
                }}
                placeholder="https://github.com"
                className={`aether-input font-mono text-caption ${
                  originValid ? '' : 'border-status-danger-border'
                }`}
              />
              {!originValid && (
                <span className="block text-caption text-status-danger-fg">
                  {t('vault.origin')}
                </span>
              )}
            </label>
            <label className="block space-y-1">
              <span className="text-caption font-medium text-chrome-muted">{t('vault.username')}</span>
              <input
                required
                value={username}
                onChange={(e) => {
                  onChangeUsername(e.target.value);
                  if (formError) setFormError('');
                }}
                placeholder={t('vault.username')}
                className="aether-input text-caption"
              />
            </label>
            <div className="space-y-1.5">
              <label className="block space-y-1">
                <span className="text-caption font-medium text-chrome-muted">{t('vault.password')}</span>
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
                      className="aether-input pe-8 font-mono text-caption"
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
                    className="flex items-center gap-1 px-2.5 py-2 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-caption font-semibold shrink-0"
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
          <span className="text-caption font-medium text-chrome-muted">{t('vault.totpSecret')}</span>
          <div className="relative">
            <input
              type={showTotpSecret ? 'text' : 'password'}
              value={totpSecret}
              onChange={(e) => {
                onChangeTotpSecret(e.target.value);
                if (formError) setFormError('');
              }}
              placeholder="JBSWY3DPEHPK3PXP / otpauth://totp/..."
              className={`aether-input pe-8 font-mono text-caption ${
                totpValid ? '' : 'border-status-danger-border'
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
            <span className="block text-caption text-status-danger-fg">
              {t('vault.invalidTotp')}
            </span>
          )}
        </label>
      )}

      {/* Tags chip input */}
      {onChangeTags && (
        <div className="space-y-1.5">
          <label htmlFor="vault-entry-tags-input" className="text-caption font-medium text-chrome-muted block">
            {t('vault.tagsLabel')}
          </label>
          <div className="flex flex-wrap items-center gap-1.5 px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest border border-transparent focus-within:border-accent">
            {tags.map((tag) => (
              <span
                key={tag}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-medium"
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
              className="flex-1 min-w-[120px] bg-transparent text-caption text-chrome focus-visible:outline-none placeholder:text-chrome-muted py-0.5"
            />
          </div>
        </div>
      )}

      {/* Multiline notes textarea */}
      <label className="block space-y-1">
        <span className="text-caption font-medium text-chrome-muted">
          {isNote ? t('vault.noteContent') : t('notes.title')}
        </span>
        <textarea
          rows={isNote ? 6 : 3}
          value={notes}
          onChange={(e) => onChangeNotes(e.target.value)}
          placeholder={isNote ? t('vault.noteContentPlaceholder') : t('notes.title')}
          className="aether-input text-caption resize-y leading-relaxed"
        />
      </label>

      {formError && (
        <p className="text-caption text-status-danger-fg">{formError}</p>
      )}

      <div className="flex justify-end gap-2 pt-1">
        <button
          type="button"
          onClick={onCancel}
          className="aether-btn-secondary px-3.5 py-2"
        >
          {t('common.cancel')}
        </button>
        <button
          type="submit"
          disabled={!totpValid}
          className="aether-btn-primary px-4 py-2"
        >
          {t('vault.saveEncrypted')}
        </button>
      </div>
    </form>
  );
};
