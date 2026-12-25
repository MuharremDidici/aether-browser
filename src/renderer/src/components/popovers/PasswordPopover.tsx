import React from 'react';
import {
  Ban,
  Check,
  ExternalLink,
  KeyRound,
  Loader2,
  Lock,
  ShieldCheck,
  User,
} from 'lucide-react';
import {
  useActiveTab,
  useApi,
  useAutofillOverlay,
  usePopoverState,
  useTabsActions,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';
import { removeNeverSaveOrigin } from '../vault/vaultUtils';
import {
  GeneratedPasswordPreview,
  HelloUnlockBlock,
  MasterPasswordFields,
  NeverSaveOriginsSection,
  RecoveryUnlockBlock,
  SeamlessSaveCard,
  SeamlessUnlockCard,
} from './PasswordPopoverAuthViews';
import { PasswordPopoverAutofillEntries } from './PasswordPopoverAutofillEntries';
import { PasswordPopoverLockedSection } from './PasswordPopoverLockedCard';
import { usePasswordPopoverActions } from './usePasswordPopoverActions';
import { ariaLabelButtonSelector, usePopoverAnchorRect } from './usePopoverAnchor';

export const PasswordPopover: React.FC = () => {
  const api = useApi();
  const { activeTabId } = useActiveTab();
  const { openInternalPage } = useTabsActions();
  const { activePopover, setActivePopover } = usePopoverState();
  const { passwordPrompt, setPasswordPrompt, autofillState, setAutofillState } =
    useAutofillOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();

  const isOpen = activePopover === 'password';
  const anchorRect = usePopoverAnchorRect(isOpen, [
    ariaLabelButtonSelector(t('vault.keyButtonTitle')),
    '.aether-omnibox',
  ]);

  const s = usePasswordPopoverActions({
    api,
    isOpen,
    activeTabId,
    passwordPrompt,
    setPasswordPrompt,
    autofillState,
    setAutofillState,
    setActivePopover,
    showToast,
    t,
  });

  if (!isOpen) return null;

  const maskLength = Math.min(Math.max(passwordPrompt?.passwordLength ?? 10, 6), 16);
  const maskedDots = '•'.repeat(maskLength);
  const needsMasterFocus =
    (passwordPrompt &&
      !passwordPrompt.vaultUnlocked &&
      !s.isSeamlessSaveDefault &&
      !s.isSeamlessLocked &&
      !s.isHelloOnlyLocked) ||
    (!passwordPrompt &&
      Boolean(autofillState?.locked) &&
      !s.isSeamlessLocked &&
      !s.isHelloOnlyLocked);

  const canUseHello = Boolean(s.helloStatus?.available && s.helloStatus?.enabled);
  const helloBadgeText =
    typeof s.helloStatus?.hardwareBacked === 'boolean'
      ? s.helloStatus.hardwareBacked
        ? t('vault.helloHardwareBadge')
        : t('vault.helloDpapiBadge')
      : null;

  const renderHelloUnlock = () => (
    <HelloUnlockBlock
      canUseHello={canUseHello}
      helloBadgeText={helloBadgeText}
      busy={s.busy}
      helloBusy={s.helloBusy}
      onUnlockHello={() => void s.handleUnlockWithHello()}
      t={t}
    />
  );

  const renderRecoveryUnlock = () => (
    <RecoveryUnlockBlock
      available={typeof api.vault.unlockDevice === 'function'}
      showRecoveryInput={s.showRecoveryInput}
      recoveryKeyInput={s.recoveryKeyInput}
      recoveryInputRef={s.recoveryInputRef}
      busy={s.busy}
      helloBusy={s.helloBusy}
      onToggleRecovery={() => {
        s.setShowRecoveryInput((v) => !v);
        s.setErrorMsg('');
      }}
      onRecoveryKeyChange={(value) => {
        s.setRecoveryKeyInput(value);
        if (s.errorMsg) s.setErrorMsg('');
      }}
      onSubmitRecovery={(key) => void s.handleUnlockDevice(key)}
      t={t}
    />
  );

  const renderSeamlessUnlock = (isSavePrompt: boolean) => (
    <SeamlessUnlockCard
      isSavePrompt={isSavePrompt}
      busy={s.busy}
      helloBusy={s.helloBusy}
      onUnlockDevice={() => void s.handleUnlockDevice()}
      t={t}
    />
  );

  const titleText = passwordPrompt
    ? passwordPrompt.mode === 'update'
      ? t('vault.updatePromptTitle')
      : t('vault.savePromptTitle')
    : t('vault.siteLogins');
  const subtitleText = passwordPrompt?.origin ?? autofillState?.origin ?? undefined;

  return (
    <AnchoredPopover
      isOpen={isOpen}
      onClose={() => setActivePopover('none')}
      ariaLabel={t('vault.keyButtonTitle')}
      anchorRect={anchorRect}
      align="end"
      size="md"
      closeLabel={t('common.close')}
      initialFocusRef={needsMasterFocus ? s.masterInputRef : undefined}
      icon={
        <span className="flex items-center justify-center w-7 h-7 rounded-ae-md bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
          <KeyRound className="w-3.5 h-3.5" />
        </span>
      }
      title={titleText}
      subtitle={subtitleText ? <span className="font-mono">{subtitleText}</span> : undefined}
      footer={
        !passwordPrompt ? (
          <button
            type="button"
            onClick={() => void openInternalPage('aether://vault')}
            className="aether-btn-secondary w-full py-1.5 text-micro"
          >
            <ExternalLink className="w-3.5 h-3.5 text-chrome-muted" />
            {t('vault.managePasswords')}
          </button>
        ) : undefined
      }
    >
      <div className="p-3.5 space-y-3">
        {passwordPrompt ? (
          <form onSubmit={(e) => void s.handleCommitPrompt(e)} className="space-y-3">
            <div className="space-y-2.5">
              <div>
                <label htmlFor="pwd-prompt-username" className="aether-section-label block mb-1">
                  {t('vault.username')}
                </label>
                <div className="flex items-center gap-2 h-9 px-2.5 rounded-ae-xl bg-chrome-input border border-chrome focus-within:border-accent">
                  <User className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
                  <input
                    id="pwd-prompt-username"
                    aria-label={t('vault.username')}
                    value={s.username}
                    onChange={(e) => s.setUsername(e.target.value)}
                    placeholder={t('vault.username')}
                    className="flex-1 bg-transparent text-caption py-1.5 focus-visible:outline-none text-chrome placeholder:text-chrome-muted"
                  />
                </div>
              </div>

              <div>
                <label className="aether-section-label block mb-1">{t('vault.password')}</label>
                <div className="flex items-center justify-between h-8 px-2.5 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption font-mono text-chrome-muted">
                  <span className="tracking-widest">{maskedDots}</span>
                  <ShieldCheck className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                </div>
              </div>

              {!passwordPrompt.vaultUnlocked &&
                (s.isPromptUninitialized && s.canUseSetupMode ? (
                  <SeamlessSaveCard
                    showMasterSetup={s.showMasterSetup}
                    masterInputRef={s.masterInputRef}
                    showMaster={s.showMaster}
                    masterPass={s.masterPass}
                    confirmPass={s.confirmPass}
                    masterStrength={s.masterStrength}
                    onToggleMasterSetup={() => {
                      s.setShowMasterSetup((v) => !v);
                      s.setErrorMsg('');
                    }}
                    onMasterPassChange={s.setMasterPass}
                    onConfirmPassChange={s.setConfirmPass}
                    onToggleShowMaster={() => s.setShowMaster((v) => !v)}
                    t={t}
                  />
                ) : s.isSeamlessLocked ? (
                  renderSeamlessUnlock(true)
                ) : s.isHelloOnlyLocked ? (
                  <div className="p-2.5 rounded-ae-xl bg-tonal-tile shadow-ae-rest space-y-2">
                    <div className="flex items-center justify-between gap-2">
                      <span className="inline-flex items-center gap-1.5 text-micro font-medium text-chrome-secondary">
                        <Lock className="w-3.5 h-3.5 shrink-0" />
                        <span>{t('vault.unlockToSave')}</span>
                      </span>
                      <span className="px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-micro font-medium shrink-0">
                        {t('vault.modeHelloBadge')}
                      </span>
                    </div>
                    {renderHelloUnlock()}
                    {renderRecoveryUnlock()}
                  </div>
                ) : (
                  <div className="p-2.5 rounded-ae-xl bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] space-y-2">
                    <div className="flex items-center gap-1.5 text-micro font-semibold text-[var(--aether-warning-fg)]">
                      <Lock className="w-3.5 h-3.5 shrink-0" />
                      <span>
                        {passwordPrompt.vaultInitialized
                          ? t('vault.unlockToSave')
                          : t('vault.setupToSave')}
                      </span>
                    </div>
                    {passwordPrompt.vaultInitialized && renderHelloUnlock()}
                    <MasterPasswordFields
                      inputRef={s.masterInputRef}
                      showMaster={s.showMaster}
                      masterPass={s.masterPass}
                      confirmPass={s.confirmPass}
                      masterStrength={s.masterStrength}
                      showConfirm={!passwordPrompt.vaultInitialized}
                      onMasterPassChange={s.setMasterPass}
                      onConfirmPassChange={s.setConfirmPass}
                      onToggleShowMaster={() => s.setShowMaster((v) => !v)}
                      t={t}
                    />
                  </div>
                ))}

              {s.errorMsg && (
                <div
                  role="alert"
                  className="rounded-ae-lg bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] px-2.5 py-1.5 text-micro text-[var(--aether-danger-fg)]"
                >
                  {s.errorMsg}
                </div>
              )}
            </div>

            <div className="space-y-1.5 pt-1">
              <div className="flex items-center gap-2">
                <button
                  type="submit"
                  disabled={s.busy || s.helloBusy || s.isSeamlessLocked || s.isHelloOnlyLocked}
                  className="inline-flex items-center justify-center gap-1.5 flex-1 py-1.5 rounded-ae-md bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold hover:opacity-95 disabled:opacity-45"
                >
                  {s.busy && s.isSeamlessSaveDefault ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
                  ) : (
                    <Check className="w-3.5 h-3.5" />
                  )}
                  {s.isSeamlessSaveDefault
                    ? t('vault.saveInstantBtn')
                    : passwordPrompt.mode === 'update'
                      ? t('vault.updateBtn')
                      : t('vault.saveBtn')}
                </button>
                <button
                  type="button"
                  onClick={() => void s.handleDismissPrompt(false)}
                  className="aether-btn-secondary px-3 py-1.5 text-caption rounded-ae-md"
                >
                  {t('vault.notNow')}
                </button>
              </div>
              <button
                type="button"
                onClick={() => void s.handleDismissPrompt(true)}
                className="w-full flex items-center justify-center gap-1.5 py-1 rounded-ae-lg text-micro text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-chrome-hover transition-colors"
              >
                <Ban className="w-3 h-3 shrink-0" />
                <span className="truncate">
                  {passwordPrompt.origin
                    ? t('vault.neverForSite', { site: passwordPrompt.origin })
                    : t('common.never')}
                </span>
              </button>
            </div>
          </form>
        ) : (
          <div className="space-y-3">
            {autofillState?.locked ? (
              <PasswordPopoverLockedSection
                isSeamlessLocked={s.isSeamlessLocked}
                isHelloOnlyLocked={s.isHelloOnlyLocked}
                initialized={autofillState.initialized}
                masterInputRef={s.masterInputRef}
                showMaster={s.showMaster}
                masterPass={s.masterPass}
                confirmPass={s.confirmPass}
                masterStrength={s.masterStrength}
                errorMsg={s.errorMsg}
                busy={s.busy}
                helloBusy={s.helloBusy}
                renderSeamlessUnlock={renderSeamlessUnlock}
                renderHelloUnlock={renderHelloUnlock}
                renderRecoveryUnlock={renderRecoveryUnlock}
                onUnlockAndFill={(e) => void s.handleUnlockAndFill(e)}
                onMasterPassChange={s.setMasterPass}
                onConfirmPassChange={s.setConfirmPass}
                onToggleShowMaster={() => s.setShowMaster((v) => !v)}
                t={t}
              />
            ) : (
              <PasswordPopoverAutofillEntries
                entries={autofillState?.entries ?? []}
                copiedTotpId={s.copiedTotpId}
                fillingGenerated={s.fillingGenerated}
                generating={s.generating}
                onCopyTotp={(id) => void s.handleCopyTotp(id)}
                onFillEntry={(id) => void s.handleFillEntry(id)}
                onGenerateAndFill={() => void s.handleGenerateAndFill()}
                onQuickGenerate={() => void s.handleQuickGenerate()}
                onOpenNewEntry={() => void openInternalPage('aether://vault?action=new')}
                t={t}
              />
            )}

            {s.generatedPreview && (
              <GeneratedPasswordPreview
                value={s.generatedPreview}
                generating={s.generating}
                onRegenerate={() => void s.handleQuickGenerate()}
                t={t}
              />
            )}

            <NeverSaveOriginsSection
              origins={s.neverSaveOrigins}
              expanded={s.showNeverSaveList}
              onToggle={() => s.setShowNeverSaveList((v) => !v)}
              onRemove={removeNeverSaveOrigin}
              t={t}
            />
          </div>
        )}
      </div>
    </AnchoredPopover>
  );
};
