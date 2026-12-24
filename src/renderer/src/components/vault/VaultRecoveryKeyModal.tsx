import React, { useState } from 'react';
import { AlertTriangle, Check, Copy, Download, KeyRound } from 'lucide-react';
import { useI18n } from '../../i18n';
import { useToast } from '../../store/useBrowserStore';
import { clipboardAutoClear } from '../../utils/clipboard';
import { ModalShell } from '../ModalShell';
import { loadClipboardTimeoutSecs } from './vaultUtils';

export interface VaultRecoveryKeyModalProps {
  open: boolean;
  recoveryKey: string;
  onConfirm: () => void;
}

export const VaultRecoveryKeyModal: React.FC<VaultRecoveryKeyModalProps> = ({
  open,
  recoveryKey,
  onConfirm,
}) => {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [copied, setCopied] = useState(false);

  const handleCopy = async () => {
    const secs = loadClipboardTimeoutSecs();
    const ok = await clipboardAutoClear(recoveryKey, secs * 1000);
    if (ok) {
      setCopied(true);
      showToast(t('vault.clipboardCopiedAutoClear', { secs }), 'success');
      window.setTimeout(() => setCopied(false), 2000);
    }
  };

  const handleDownload = () => {
    const body = [
      'Aether Browser — Password Vault Recovery Key',
      '===========================================',
      '',
      recoveryKey,
      '',
      t('vault.recoveryKeyWarning'),
      '',
    ].join('\n');
    const blob = new Blob([body], { type: 'text/plain;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = 'aether-vault-recovery-key.txt';
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
  };

  return (
    <ModalShell
      isOpen={open && Boolean(recoveryKey)}
      onClose={onConfirm}
      closeDisabled
      ariaLabel={t('vault.recoveryKeyTitle')}
      title={t('vault.recoveryKeyTitle')}
      icon={<KeyRound className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
      maxWidthClassName="max-w-md"
      scrim
    >
      <div className="p-5 space-y-4">
        <p className="text-caption text-chrome-secondary leading-relaxed">
          {t('vault.recoveryKeyDesc')}
        </p>

        <div className="rounded-ae-xl bg-tonal-surface border border-chrome p-4">
          <div
            data-testid="recovery-key-value"
            className="font-mono text-subhead font-bold tracking-[0.06em] text-tonal-indigo break-all select-all text-center leading-relaxed"
          >
            {recoveryKey}
          </div>
        </div>

        <div className="flex items-start gap-2.5 px-3.5 py-2.5 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-status-warning-fg text-micro leading-relaxed">
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
          <span>{t('vault.recoveryKeyWarning')}</span>
        </div>

        <div className="grid grid-cols-2 gap-2.5">
          <button
            type="button"
            onClick={() => void handleCopy()}
            className="aether-btn-secondary px-3.5 py-2 font-semibold"
          >
            {copied ? (
              <Check className="w-3.5 h-3.5 text-tonal-teal" />
            ) : (
              <Copy className="w-3.5 h-3.5" />
            )}
            <span>{t('common.copy')}</span>
          </button>
          <button
            type="button"
            onClick={handleDownload}
            className="aether-btn-secondary px-3.5 py-2 font-semibold"
          >
            <Download className="w-3.5 h-3.5 text-tonal-teal" />
            <span>{t('vault.recoveryKeyDownload')}</span>
          </button>
        </div>

        <button
          type="button"
          onClick={onConfirm}
          className="aether-btn-primary w-full h-10 text-caption"
        >
          <Check className="w-4 h-4" />
          <span>{t('vault.recoveryKeyConfirmed')}</span>
        </button>
      </div>
    </ModalShell>
  );
};
