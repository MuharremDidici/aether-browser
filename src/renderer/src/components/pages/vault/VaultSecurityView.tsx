import React, { useMemo, useState } from 'react';
import {
  ArrowDownToLine,
  Check,
  Eye,
  EyeOff,
  Fingerprint,
  KeyRound,
  Loader2,
  ShieldAlert,
  ShieldCheck,
  X,
} from 'lucide-react';
import type {
  VaultHelloStatus,
  VaultProtectionMode,
  VaultStatus,
  VaultSwitchModePayload,
} from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { useApi, useToast } from '../../../store/useBrowserStore';
import { Checkbox } from '../../Checkbox';
import { PasswordStrengthMeter } from '../../vault/PasswordStrengthMeter';
import {
  CLIPBOARD_TIMEOUT_OPTIONS,
  MIN_MASTER_PASSWORD_LENGTH,
  clearNeverSaveOrigins,
  loadClipboardTimeoutSecs,
  removeNeverSaveOrigin,
  saveClipboardTimeoutSecs,
  scorePasswordStrength,
} from '../../vault/vaultUtils';
import { AUTO_LOCK_OPTIONS } from './vaultTypes';

type TargetMode = Exclude<VaultProtectionMode, 'none'>;

export interface VaultSecurityViewProps {
  status: VaultStatus;
  helloStatus: VaultHelloStatus | null;
  helloBusy: boolean;
  autoLockMinutes: number;
  neverSaveOrigins: string[];
  onChangeAutoLock: (minutes: number) => void;
  onToggleHello: () => void;
  onOpenChangeMaster: () => void;
  onOpenImportExport: () => void;
  onModeSwitched: (nextStatus: VaultStatus | undefined, recoveryKey?: string) => Promise<void> | void;
  onClearedNeverSave: () => void;
}

export const VaultSecurityView: React.FC<VaultSecurityViewProps> = ({
  status,
  helloStatus,
  helloBusy,
  autoLockMinutes,
  neverSaveOrigins,
  onChangeAutoLock,
  onToggleHello,
  onOpenChangeMaster,
  onOpenImportExport,
  onModeSwitched,
  onClearedNeverSave,
}) => {
  const api = useApi();
  const { t } = useI18n();
  const { showToast } = useToast();

  const currentMode: TargetMode =
    status.protectionMode === 'device-seamless' ||
    status.protectionMode === 'device-hello' ||
    status.protectionMode === 'master-password'
      ? status.protectionMode
      : 'master-password';

  const hasMasterPassword = status.hasMasterPassword ?? currentMode === 'master-password';
  const helloAvailable = Boolean(helloStatus?.available);

  const [pendingMode, setPendingMode] = useState<TargetMode | null>(null);
  const [currentPassword, setCurrentPassword] = useState('');
  const [newPassword, setNewPassword] = useState('');
  const [confirmNewPassword, setConfirmNewPassword] = useState('');
  const [showPasswords, setShowPasswords] = useState(false);
  const [enableHelloSwitch, setEnableHelloSwitch] = useState(false);
  const [switchBusy, setSwitchBusy] = useState(false);
  const [switchError, setSwitchError] = useState('');

  const [verifyRevealBusy, setVerifyRevealBusy] = useState(false);
  const [clipboardSecs, setClipboardSecs] = useState<number>(() => loadClipboardTimeoutSecs());

  const newStrength = useMemo(() => scorePasswordStrength(newPassword), [newPassword]);

  const resetSwitchDraft = () => {
    setPendingMode(null);
    setCurrentPassword('');
    setNewPassword('');
    setConfirmNewPassword('');
    setEnableHelloSwitch(false);
    setShowPasswords(false);
    setSwitchError('');
  };

  const handleConfirmSwitch = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!pendingMode) return;
    setSwitchError('');

    if (currentMode === 'master-password' && !currentPassword) {
      setSwitchError(t('vault.switchModeCurrentPassHint'));
      return;
    }
    if (pendingMode === 'master-password') {
      if (newPassword.length < MIN_MASTER_PASSWORD_LENGTH) {
        setSwitchError(t('vault.minLengthError'));
        return;
      }
      if (newPassword !== confirmNewPassword) {
        setSwitchError(t('vault.mismatch'));
        return;
      }
    }

    const payload: VaultSwitchModePayload = {
      targetMode: pendingMode,
      ...(currentMode === 'master-password' ? { currentPassword } : {}),
      ...(pendingMode === 'master-password'
        ? { newPassword, enableHello: helloAvailable ? enableHelloSwitch : false }
        : {}),
    };

    setSwitchBusy(true);
    try {
      const res = await api.vault.switchMode(payload);
      if (res.ok) {
        showToast(t('vault.switchModeSuccess'), 'success');
        resetSwitchDraft();
        await onModeSwitched(res.status, res.recoveryKey);
      } else {
        setSwitchError(res.error || t('common.actionFailed'));
      }
    } catch (err) {
      setSwitchError(err instanceof Error ? err.message : t('common.actionFailed'));
    } finally {
      setSwitchBusy(false);
    }
  };

  const handleToggleVerifyOnReveal = async () => {
    if (verifyRevealBusy || currentMode !== 'device-seamless') return;
    const nextValue = !Boolean(status.requireVerifyOnReveal);
    setVerifyRevealBusy(true);
    try {
      const res = await api.vault.switchMode({
        targetMode: 'device-seamless',
        requireVerifyOnReveal: nextValue,
      });
      if (res.ok) {
        await onModeSwitched(res.status);
        showToast(t('vault.switchModeSuccess'), 'info');
      } else {
        showToast(res.error || t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setVerifyRevealBusy(false);
    }
  };

  const handleClipboardSecsChange = (secs: number) => {
    const saved = saveClipboardTimeoutSecs(secs);
    setClipboardSecs(saved);
    showToast(`${t('vault.clipboardTimeout')}: ${t('vault.clipboardSeconds', { secs: saved })}`, 'info');
  };

  const modeCards: Array<{
    id: TargetMode;
    title: string;
    desc: string;
    badge: string;
    icon: React.FC<{ className?: string }>;
    disabled?: boolean;
  }> = [
    {
      id: 'device-seamless',
      title: t('vault.modeSeamlessTitle'),
      desc: t('vault.modeSeamlessDesc'),
      badge: t('vault.modeSeamlessBadge'),
      icon: ShieldCheck,
    },
    {
      id: 'device-hello',
      title: t('vault.modeHelloTitle'),
      desc: t('vault.modeHelloDesc'),
      badge: t('vault.modeHelloBadge'),
      icon: Fingerprint,
      disabled: !helloAvailable,
    },
    {
      id: 'master-password',
      title: t('vault.modeMasterTitle'),
      desc: t('vault.modeMasterDesc'),
      badge: t('vault.modeMasterBadge'),
      icon: KeyRound,
    },
  ];

  return (
    <div className="flex-1 overflow-y-auto space-y-4 min-h-0">
      <div className="space-y-0.5">
        <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
          <ShieldCheck className="w-4 h-4 text-tonal-teal" />
          <span>{t('vault.securityTitle')}</span>
        </h2>
        <p className="text-caption text-chrome-muted">{t('vault.securityDesc')}</p>
      </div>

      {/* Protection Mode Switcher */}
      <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3.5">
        <div className="text-caption font-medium text-chrome-muted">
          {t('vault.activeProtection')}
        </div>

        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          {modeCards.map((card) => {
            const Icon = card.icon;
            const isActive = currentMode === card.id;
            const isSelected = pendingMode === card.id;
            return (
              <button
                key={card.id}
                type="button"
                aria-pressed={isActive}
                disabled={Boolean(card.disabled) && !isActive}
                onClick={() => {
                  if (isActive) {
                    resetSwitchDraft();
                  } else {
                    setSwitchError('');
                    setPendingMode(card.id);
                  }
                }}
                className={`text-start p-4 rounded-ae-xl transition-[background-color,box-shadow] space-y-2 disabled:opacity-45 disabled:cursor-not-allowed ${
                  isActive
                    ? 'bg-tonal-tile ring-1 ring-[var(--aether-tonal-teal)] shadow-ae-rest'
                    : isSelected
                      ? 'bg-tonal-tile ring-1 ring-[var(--aether-tonal-indigo)] shadow-ae-rest'
                      : 'bg-tonal-surface hover:bg-tonal-surface-high'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <Icon
                    className={`w-4 h-4 shrink-0 ${
                      isActive ? 'text-tonal-teal' : 'text-chrome-secondary'
                    }`}
                  />
                  {isActive && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-semibold">
                      <Check className="w-3 h-3" />
                      <span>{card.badge}</span>
                    </span>
                  )}
                </div>
                <div className="text-body font-semibold text-chrome">{card.title}</div>
                <p className="text-micro text-chrome-muted leading-snug">{card.desc}</p>
              </button>
            );
          })}
        </div>

        {/* Non-destructive mode switch inline confirmation form */}
        {pendingMode && (
          <form
            onSubmit={(e) => void handleConfirmSwitch(e)}
            className="pt-4 border-t border-chrome space-y-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="text-body font-semibold text-chrome">
                {t('vault.switchModeTitle')}
              </div>
              <button
                type="button"
                aria-label={t('common.cancel')}
                onClick={resetSwitchDraft}
                className="btn-ghost p-1 rounded-ae-md"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {currentMode === 'master-password' && (
              <div className="space-y-1">
                <span className="text-micro text-chrome-muted block">
                  {t('vault.switchModeCurrentPassHint')}
                </span>
                <div className="relative">
                  <input
                    type={showPasswords ? 'text' : 'password'}
                    required
                    disabled={switchBusy}
                    value={currentPassword}
                    onChange={(e) => setCurrentPassword(e.target.value)}
                    placeholder={t('vault.currentPassword')}
                    aria-label={t('vault.currentPassword')}
                    className="aether-input h-9 pe-9 text-caption"
                  />
                  <button
                    type="button"
                    aria-label={showPasswords ? t('vault.hidePassword') : t('vault.showPassword')}
                    onClick={() => setShowPasswords((v) => !v)}
                    className="absolute end-2 top-1/2 -translate-y-1/2 text-chrome-muted hover:text-chrome"
                  >
                    {showPasswords ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                  </button>
                </div>
              </div>
            )}

            {pendingMode === 'master-password' && (
              <div className="space-y-2.5">
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <input
                    type={showPasswords ? 'text' : 'password'}
                    required
                    disabled={switchBusy}
                    value={newPassword}
                    onChange={(e) => setNewPassword(e.target.value)}
                    placeholder={t('vault.newPassword')}
                    aria-label={t('vault.newPassword')}
                    className="aether-input h-9 text-caption"
                  />
                  <input
                    type={showPasswords ? 'text' : 'password'}
                    required
                    disabled={switchBusy}
                    value={confirmNewPassword}
                    onChange={(e) => setConfirmNewPassword(e.target.value)}
                    placeholder={t('vault.confirmNewPassword')}
                    aria-label={t('vault.confirmNewPassword')}
                    className="aether-input h-9 text-caption"
                  />
                </div>
                <PasswordStrengthMeter
                  length={newPassword.length}
                  level={newStrength.level}
                  bits={newStrength.bits}
                />
                {helloAvailable && (
                  <Checkbox
                    checked={enableHelloSwitch}
                    disabled={switchBusy}
                    onChange={setEnableHelloSwitch}
                    label={t('vault.enableHelloDuringSetup')}
                  />
                )}
              </div>
            )}

            {switchError && (
              <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg text-status-danger-fg text-caption">
                <ShieldAlert className="w-4 h-4 shrink-0" />
                <span>{switchError}</span>
              </div>
            )}

            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                disabled={switchBusy}
                onClick={resetSwitchDraft}
                className="aether-btn-secondary px-3.5 py-1.5"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                disabled={switchBusy}
                className="aether-btn-primary px-4 py-1.5"
              >
                {switchBusy && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                <span>{t('vault.switchModeConfirm')}</span>
              </button>
            </div>
          </form>
        )}
      </section>

      {/* Biometrics, Reveal Verification, Timeouts & Master Password */}
      <section className="rounded-ae-2xl bg-tonal-surface-low divide-y divide-[var(--aether-border)] overflow-hidden">
        {/* Windows Hello row */}
        {helloStatus && (
          <div className="p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="space-y-0.5 min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <Fingerprint className="w-4 h-4 text-tonal-teal shrink-0" />
                <span className="text-body font-semibold text-chrome">
                  {t('vault.helloEnable')}
                </span>
                <span className="px-2 py-0.5 rounded-full bg-tonal-tile text-micro font-mono text-chrome-secondary shadow-ae-rest">
                  {helloStatus.hardwareBacked
                    ? t('vault.helloHardwareBadge')
                    : t('vault.helloDpapiBadge')}
                </span>
              </div>
              {!helloStatus.available && (
                <p className="text-micro text-chrome-muted">
                  {t('vault.helloUnavailableTooltip')}
                </p>
              )}
            </div>
            <button
              type="button"
              disabled={!helloStatus.available || helloBusy || currentMode === 'device-hello'}
              onClick={onToggleHello}
              className="aether-btn-secondary px-3.5 py-1.5 font-semibold"
            >
              {helloStatus.enabled ? t('vault.helloDisable') : t('vault.helloEnable')}
            </button>
          </div>
        )}

        {/* Require Verify on Reveal (device-seamless) */}
        {currentMode === 'device-seamless' && (
          <div className="p-4 flex flex-wrap items-center justify-between gap-3">
            <div className="space-y-0.5 min-w-0 flex-1">
              <div className="text-body font-semibold text-chrome">
                {t('vault.requireVerifyOnReveal')}
              </div>
              <p className="text-micro text-chrome-muted">
                {t('vault.requireVerifyOnRevealDesc')}
              </p>
            </div>
            <Checkbox
              checked={Boolean(status.requireVerifyOnReveal)}
              disabled={verifyRevealBusy}
              ariaLabel={t('vault.requireVerifyOnReveal')}
              onChange={() => void handleToggleVerifyOnReveal()}
            />
          </div>
        )}

        {/* Auto-lock selector */}
        <div className="p-4 flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-0.5 min-w-0 flex-1">
            <label
              htmlFor="security-auto-lock-select"
              className="text-body font-semibold text-chrome block"
            >
              {t('vault.autoLock')}
            </label>
            <p className="text-micro text-chrome-muted">{t('vault.autoLockBackendNote')}</p>
          </div>
          <select
            id="security-auto-lock-select"
            aria-label={t('vault.autoLock')}
            value={autoLockMinutes}
            onChange={(e) => onChangeAutoLock(Number(e.target.value))}
            className="px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-chrome text-caption text-chrome shadow-ae-rest"
          >
            {AUTO_LOCK_OPTIONS.map((m) => (
              <option key={m} value={m}>
                {m === 0 ? t('common.never') : `${m} ${t('common.min')}`}
              </option>
            ))}
          </select>
        </div>

        {/* Clipboard auto-clear timeout selector */}
        <div className="p-4 flex flex-wrap items-center justify-between gap-3">
          <label
            htmlFor="security-clipboard-timeout-select"
            className="text-body font-semibold text-chrome"
          >
            {t('vault.clipboardTimeout')}
          </label>
          <select
            id="security-clipboard-timeout-select"
            aria-label={t('vault.clipboardTimeout')}
            value={clipboardSecs}
            onChange={(e) => handleClipboardSecsChange(Number(e.target.value))}
            className="px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-chrome text-caption text-chrome shadow-ae-rest"
          >
            {CLIPBOARD_TIMEOUT_OPTIONS.map((secs) => (
              <option key={secs} value={secs}>
                {t('vault.clipboardSeconds', { secs })}
              </option>
            ))}
          </select>
        </div>

        {/* Change Master Password & Import/Export */}
        <div className="p-4 flex flex-wrap items-center gap-2.5">
          {hasMasterPassword && (
            <button
              type="button"
              onClick={onOpenChangeMaster}
              className="aether-btn-secondary px-3.5 py-2 font-semibold"
            >
              <KeyRound className="w-3.5 h-3.5 text-chrome-secondary" />
              <span>{t('vault.changeMaster')}</span>
            </button>
          )}
          <button
            type="button"
            onClick={onOpenImportExport}
            className="aether-btn-secondary px-3.5 py-2 font-semibold"
          >
            <ArrowDownToLine className="w-3.5 h-3.5 text-tonal-indigo" />
            <span>{t('vault.importExportBtn')}</span>
          </button>
        </div>
      </section>

      {/* Never-Save Sites Manager */}
      <section className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          <div className="space-y-0.5">
            <div className="text-body font-semibold text-chrome">
              {t('vault.neverSaveTitle')} ({neverSaveOrigins.length})
            </div>
            <p className="text-micro text-chrome-muted">{t('vault.neverSaveDesc')}</p>
          </div>
          {neverSaveOrigins.length > 0 && (
            <button
              type="button"
              onClick={() => {
                clearNeverSaveOrigins();
                onClearedNeverSave();
              }}
              className="text-micro font-medium text-status-danger-fg hover:underline shrink-0"
            >
              {t('common.clear')}
            </button>
          )}
        </div>
        {neverSaveOrigins.length === 0 ? (
          <p className="text-caption text-chrome-muted">{t('vault.neverSaveEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {neverSaveOrigins.map((item) => (
              <span
                key={item}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro font-mono"
              >
                <span className="truncate max-w-[240px]" title={item}>
                  {item}
                </span>
                <button
                  type="button"
                  aria-label={`${t('vault.neverSaveRemove')}: ${item}`}
                  title={t('vault.neverSaveRemove')}
                  onClick={() => removeNeverSaveOrigin(item)}
                  className="p-0.5 rounded-ae-xs text-chrome-muted hover:text-status-danger-fg hover:bg-status-danger-bg"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </section>
    </div>
  );
};
