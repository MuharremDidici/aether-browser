import React from 'react';
import { Eye, EyeOff, RefreshCw, X } from 'lucide-react';
import { useI18n } from '../../i18n';

export interface VaultEntryFormProps {
  editId?: string;
  title: string;
  origin: string;
  username: string;
  password: string;
  showFormPassword: boolean;
  notes: string;
  totpSecret: string;
  onChangeTitle: (v: string) => void;
  onChangeOrigin: (v: string) => void;
  onChangeUsername: (v: string) => void;
  onChangePassword: (v: string) => void;
  onToggleShowFormPassword: () => void;
  onChangeNotes: (v: string) => void;
  onChangeTotpSecret: (v: string) => void;
  onGeneratePassword: () => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
}

export const VaultEntryForm: React.FC<VaultEntryFormProps> = ({
  editId,
  title,
  origin,
  username,
  password,
  showFormPassword,
  notes,
  totpSecret,
  onChangeTitle,
  onChangeOrigin,
  onChangeUsername,
  onChangePassword,
  onToggleShowFormPassword,
  onChangeNotes,
  onChangeTotpSecret,
  onGeneratePassword,
  onSubmit,
  onCancel,
}) => {
  const { t } = useI18n();

  return (
    <form
      onSubmit={onSubmit}
      className="surface-specular p-4 rounded-2xl bg-chrome-surface border border-accent space-y-3"
    >
      <div className="flex items-center justify-between">
        <div className="text-[13px] font-semibold">
          {editId ? t('vault.editEntry') : t('vault.newEntry')}
        </div>
        <button
          type="button"
          aria-label={t('common.close')}
          onClick={onCancel}
          className="p-1 rounded hover:bg-chrome-hover text-chrome-muted"
        >
          <X className="w-4 h-4" />
        </button>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
        <input
          required
          value={title}
          onChange={(e) => onChangeTitle(e.target.value)}
          placeholder={t('vault.siteTitle')}
          className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
        />
        <input
          value={origin}
          onChange={(e) => onChangeOrigin(e.target.value)}
          placeholder={t('vault.origin')}
          className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
        />
        <input
          required
          value={username}
          onChange={(e) => onChangeUsername(e.target.value)}
          placeholder={t('vault.username')}
          className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
        />
        <div className="flex gap-1.5">
          <div className="relative flex-1">
            <input
              required
              type={showFormPassword ? 'text' : 'password'}
              value={password}
              onChange={(e) => onChangePassword(e.target.value)}
              placeholder={t('vault.password')}
              className="w-full px-3 py-1.5 pr-8 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
            />
            <button
              type="button"
              aria-label={t('vault.password')}
              onClick={onToggleShowFormPassword}
              className="absolute right-2 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
            >
              {showFormPassword ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
            </button>
          </div>
          <button
            type="button"
            onClick={onGeneratePassword}
            title={t('vault.generate')}
            className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] hover:opacity-90 text-[11px] font-medium shrink-0"
          >
            <RefreshCw className="w-3.5 h-3.5" />
            {t('vault.generate')}
          </button>
        </div>
      </div>

      {/* Optional TOTP 2FA Secret & Notes */}
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
        <input
          value={totpSecret}
          onChange={(e) => onChangeTotpSecret(e.target.value)}
          placeholder={t('vault.totpSecret')}
          className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
        />
        <input
          value={notes}
          onChange={(e) => onChangeNotes(e.target.value)}
          placeholder={t('notes.title')}
          className="px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
        />
      </div>

      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={onCancel}
          className="px-3 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
        >
          {t('common.cancel')}
        </button>
        <button
          type="submit"
          className="px-3.5 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold"
        >
          {t('vault.saveEncrypted')}
        </button>
      </div>
    </form>
  );
};
