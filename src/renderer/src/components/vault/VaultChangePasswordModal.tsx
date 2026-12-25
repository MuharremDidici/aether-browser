import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Eye, EyeOff, Fingerprint, KeyRound, Loader2, ShieldAlert } from 'lucide-react';
import { useI18n } from '../../i18n';
import { useApi, useToast } from '../../store/useBrowserStore';
import { ModalShell } from '../ModalShell';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { MIN_MASTER_PASSWORD_LENGTH, scorePasswordStrength } from './vaultUtils';

interface VaultChangePasswordModalProps {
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
            className="aether-input pe-9 text-body"
          />
          <button
            type="button"
            aria-label={showChangeMaster ? t('vault.hidePassword') : t('vault.showPassword')}
            aria-pressed={showChangeMaster}
            onClick={() => setShowChangeMaster((v) => !v)}
            className="absolute end-2.5 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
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
          className="aether-input text-body"
        />

        <PasswordStrengthMeter
          length={newMasterInput.length}
          level={newMasterStrength.level}
          bits={newMasterStrength.bits}
        />

        {isSameAsCurrent && (
          <div className="text-micro text-status-danger-fg px-1">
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
          className={`aether-input text-body ${
            hasMismatch ? 'border-status-danger-border' : ''
          }`}
        />

        {hasMismatch && (
          <div className="text-micro text-status-danger-fg px-1">
            {t('vault.mismatch')}
          </div>
        )}

        {helloEnabled && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-tonal-surface text-micro text-chrome-secondary">
            <Fingerprint className="w-4 h-4 shrink-0 text-tonal-teal" />
            <span>{t('vault.helloClearedOnPasswordChange')}</span>
          </div>
        )}

        {changeMasterError && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-caption text-status-danger-fg">
            <ShieldAlert className="w-4 h-4 shrink-0 text-status-danger-fg" />
            <span>{changeMasterError}</span>
          </div>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            disabled={changeMasterBusy}
            onClick={onClose}
            className="aether-btn-secondary px-3.5 py-2"
          >
            {t('common.cancel')}
          </button>
          <button
            type="submit"
            disabled={!canSubmit}
            className="aether-btn-primary px-4 py-2"
          >
            {changeMasterBusy && <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />}
            <span>{t('common.save')}</span>
          </button>
        </div>
      </form>
    </ModalShell>
  );
};
