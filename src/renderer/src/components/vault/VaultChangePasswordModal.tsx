import React, { useEffect, useMemo, useRef, useState } from 'react';
import { Eye, EyeOff, KeyRound, ShieldAlert, X } from 'lucide-react';
import { useI18n } from '../../i18n';
import { useFocusTrap } from '../../hooks/useFocusTrap';
import { useSettings, useToast } from '../../store/useBrowserStore';
import { PasswordStrengthMeter } from './PasswordStrengthMeter';
import { MIN_MASTER_PASSWORD_LENGTH, scorePasswordStrength } from './vaultUtils';

export interface VaultChangePasswordModalProps {
  open: boolean;
  onClose: () => void;
}

export const VaultChangePasswordModal: React.FC<VaultChangePasswordModalProps> = ({
  open,
  onClose,
}) => {
  const { api } = useSettings();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [currentMasterInput, setCurrentMasterInput] = useState('');
  const [newMasterInput, setNewMasterInput] = useState('');
  const [confirmNewMasterInput, setConfirmNewMasterInput] = useState('');
  const [showChangeMaster, setShowChangeMaster] = useState(false);
  const [changeMasterError, setChangeMasterError] = useState('');
  const [changeMasterBusy, setChangeMasterBusy] = useState(false);

  const changeMasterDialogRef = useRef<HTMLDivElement>(null);
  const currentMasterInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setCurrentMasterInput('');
    setNewMasterInput('');
    setConfirmNewMasterInput('');
    setShowChangeMaster(false);
    setChangeMasterError('');
  }, [open]);

  useFocusTrap(open, changeMasterDialogRef, {
    initialFocusRef: currentMasterInputRef,
    onEscape: () => {
      if (!changeMasterBusy) onClose();
    },
  });

  const newMasterStrength = useMemo(
    () => scorePasswordStrength(newMasterInput),
    [newMasterInput]
  );

  if (!open) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setChangeMasterError('');
    if (newMasterInput.length < MIN_MASTER_PASSWORD_LENGTH) {
      setChangeMasterError(t('vault.minLengthError'));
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
        onClose();
        showToast(t('vault.masterChangedToast'), 'success');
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
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      onClick={() => {
        if (!changeMasterBusy) onClose();
      }}
    >
      <div
        ref={changeMasterDialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('vault.changeMaster')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        onClick={(e) => e.stopPropagation()}
        className="surface-popover w-full max-w-sm rounded-2xl bg-chrome-surface border border-chrome p-5 space-y-4"
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <KeyRound className="w-4 h-4 text-accent" />
            <h2 className="text-[14px] font-semibold">{t('vault.changeMaster')}</h2>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            disabled={changeMasterBusy}
            onClick={onClose}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-3">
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
              className="w-full px-3 py-2 pr-9 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
            />
            <button
              type="button"
              aria-label={t('vault.password')}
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
            className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
          />

          <PasswordStrengthMeter
            length={newMasterInput.length}
            level={newMasterStrength.level}
            bits={newMasterStrength.bits}
          />

          <input
            type={showChangeMaster ? 'text' : 'password'}
            required
            disabled={changeMasterBusy}
            value={confirmNewMasterInput}
            onChange={(e) => setConfirmNewMasterInput(e.target.value)}
            placeholder={t('vault.confirmNewPassword')}
            aria-label={t('vault.confirmNewPassword')}
            className="w-full px-3 py-2 rounded-xl bg-chrome-bg border border-chrome text-[13px] outline-none focus:border-accent"
          />

          {changeMasterError && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] border border-rose-500/30 text-[12px] text-[var(--aether-danger-fg)]">
              <ShieldAlert className="w-4 h-4 shrink-0 text-[var(--aether-danger-fg)]" />
              <span>{changeMasterError}</span>
            </div>
          )}

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              disabled={changeMasterBusy}
              onClick={onClose}
              className="px-3 py-1.5 rounded-xl bg-chrome-elevated hover:bg-chrome-hover text-[12px]"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              disabled={
                changeMasterBusy ||
                !currentMasterInput ||
                newMasterInput.length < MIN_MASTER_PASSWORD_LENGTH
              }
              className="px-4 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
            >
              {t('common.save')}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
