import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Eye, EyeOff, Fingerprint, KeyRound, Loader2, ShieldAlert } from 'lucide-react';
import { useI18n } from '../../i18n';
import { useApi, useToast } from '../../store/useBrowserStore';
import { ModalShell } from '../ModalShell';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { MIN_MASTER_PASSWORD_LENGTH, scorePasswordStrength } from './vaultUtils';

export interface VaultChangePasswordModalProps {
  open: boolean;
  onClose: () => void;
  helloEnabled?: boolean;
  onPasswordChanged?: () => void;
}

export const VaultChangePasswordModal: React.FC<VaultChangePasswordModalProps> = ({
  open,
  onClose,
  helloEnabled = false,
  onPasswordChanged,
}) => {
  const api = useApi();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [currentMasterInput, setCurrentMasterInput] = useState('');
  const [newMasterInput, setNewMasterInput] = useState('');
  const [confirmNewMasterInput, setConfirmNewMasterInput] = useState('');
  const [showChangeMaster, setShowChangeMaster] = useState(false);
  const [changeMasterError, setChangeMasterError] = useState('');
  const [changeMasterBusy, setChangeMasterBusy] = useState(false);

  const currentMasterInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setCurrentMasterInput('');
    setNewMasterInput('');
    setConfirmNewMasterInput('');
    setShowChangeMaster(false);
    setChangeMasterError('');
  }, [open]);

  const newMasterStrength = useMemo(
    () => scorePasswordStrength(newMasterInput),
    [newMasterInput]
  );

  const isSameAsCurrent =
    newMasterInput.length > 0 && newMasterInput === currentMasterInput;
  const hasMismatch =
    confirmNewMasterInput.length > 0 && newMasterInput !== confirmNewMasterInput;
  const canSubmit =
    !changeMasterBusy &&
    currentMasterInput.length > 0 &&
    newMasterInput.length >= MIN_MASTER_PASSWORD_LENGTH &&
    newMasterInput !== currentMasterInput &&
    newMasterInput === confirmNewMasterInput;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setChangeMasterError('');
    if (newMasterInput.length < MIN_MASTER_PASSWORD_LENGTH) {
      setChangeMasterError(t('vault.minLengthError'));
      return;
    }
    if (newMasterInput === currentMasterInput) {
      setChangeMasterError(t('vault.changeMasterError'));
      return;
    }
    if (newMasterInput !== confirmNewMasterInput) {
      setChangeMasterError(t('vault.mismatch'));
      return;
    }
    setChangeMasterBusy(true);
    try {
      const res = await api.vault.changeMasterPassword(currentMasterInput, newMasterInput);
      if (res.ok) {
        setCurrentMasterInput('');
        setNewMasterInput('');
        setConfirmNewMasterInput('');
        onPasswordChanged?.();
        onClose();
        showToast(
          helloEnabled ? t('vault.helloClearedOnPasswordChange') : t('vault.masterChangedToast'),
          'success'
        );
      } else {
        setChangeMasterError(res.error || t('vault.changeMasterError'));
      }
    } catch (err) {
      setChangeMasterError(err instanceof Error ? err.message : t('vault.changeMasterError'));
    } finally {
      setChangeMasterBusy(false);
    }
  };

  return (
    <ModalShell
      isOpen={open}
      onClose={() => {
        if (!changeMasterBusy) onClose();
      }}
      ariaLabel={t('vault.changeMaster')}
      title={t('vault.changeMaster')}
      icon={<KeyRound className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
      closeLabel={t('common.close')}
      maxWidthClassName="max-w-sm"
      initialFocusRef={currentMasterInputRef}
      scrim
    >
      <form onSubmit={handleSubmit} className="p-5 space-y-3">
        <div className="relative">
          <input
            ref={currentMasterInputRef}
            type={showChangeMaster ? 'text' : 'password'}
            required
            disabled={changeMasterBusy}
            value={currentMasterInput}
            onChange={(e) => setCurrentMasterInput(e.target.value)}
            placeholder={t('vault.currentPassword')}
            aria-label={t('vault.currentPassword')}
            className="w-full px-3 py-2 pr-9 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[13px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
          />
          <button
            type="button"
            aria-label={showChangeMaster ? t('vault.hidePassword') : t('vault.showPassword')}
            aria-pressed={showChangeMaster}
            onClick={() => setShowChangeMaster((v) => !v)}
            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
          >
            {showChangeMaster ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
          </button>
        </div>

        <input
          type={showChangeMaster ? 'text' : 'password'}
          required
          disabled={changeMasterBusy}
          value={newMasterInput}
          onChange={(e) => setNewMasterInput(e.target.value)}
          placeholder={t('vault.newPassword')}
          aria-label={t('vault.newPassword')}
          className="w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent text-[13px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)]"
        />

        <PasswordStrengthMeter
          length={newMasterInput.length}
          level={newMasterStrength.level}
          bits={newMasterStrength.bits}
        />

        {isSameAsCurrent && (
          <div className="text-[11px] text-[var(--aether-danger-fg)] px-1">
            {t('vault.changeMasterError')}
          </div>
        )}

        <input
          type={showChangeMaster ? 'text' : 'password'}
          required
          disabled={changeMasterBusy}
          value={confirmNewMasterInput}
          onChange={(e) => setConfirmNewMasterInput(e.target.value)}
          placeholder={t('vault.confirmNewPassword')}
          aria-label={t('vault.confirmNewPassword')}
          className={`w-full px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border text-[13px] text-chrome outline-none focus:border-[var(--aether-tonal-indigo)] shadow-[var(--aether-shadow-rest)] ${
            hasMismatch ? 'border-[var(--aether-danger-border)]' : 'border-transparent'
          }`}
        />

        {hasMismatch && (
          <div className="text-[11px] text-[var(--aether-danger-fg)] px-1">
            {t('vault.mismatch')}
          </div>
        )}

        {helloEnabled && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11.5px] text-chrome-secondary">
            <Fingerprint className="w-4 h-4 shrink-0 text-[var(--aether-tonal-teal)]" />
            <span>{t('vault.helloClearedOnPasswordChange')}</span>
          </div>
        )}

        {changeMasterError && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-[12px] bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[12px] text-[var(--aether-danger-fg)]">
            <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
            <span>{changeMasterError}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            disabled={changeMasterBusy}
            onClick={onClose}
            className="px-3.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] text-chrome text-[12px] font-medium shadow-[var(--aether-shadow-rest)] disabled:opacity-50"
          >
            {t('common.cancel')}
          </button>
          <button
            type="submit"
            disabled={!canSubmit}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
          >
            {changeMasterBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
            <span>{t('common.save')}</span>
          </button>
        </div>
      </form>
    </ModalShell>
  );
};
