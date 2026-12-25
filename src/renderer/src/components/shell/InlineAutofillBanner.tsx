import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { CreditCard, ExternalLink, KeyRound, Lock, MapPin, X } from 'lucide-react';
import type {
  VaultAddress,
  VaultCardSummary,
  VaultEntrySummary,
  VaultHelloStatus,
  VaultProtectionMode,
} from '@shared/security-types';
import { useActiveTab, useApi, useTabsActions, useToast, useVaultAutofill } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { useLatestRef } from '../../hooks/useLatestRef';
import { clipboardAutoClear } from '../../utils/clipboard';
import { computeInlineAnchorStyle } from './inline-autofill/anchorPosition';
import { InlinePickerList, buildPickerItems } from './inline-autofill/InlinePickerList';
import { InlineUnlockView } from './inline-autofill/InlineUnlockView';

interface PostUnlockData {
  entries: VaultEntrySummary[];
  cards: VaultCardSummary[];
  addresses: VaultAddress[];
}

const CLIPBOARD_TIMEOUT_STORAGE_KEY = 'aether_vault_clipboard_secs';

function getClipboardTimeoutSecs(): number {
  try {
    const raw = window.localStorage.getItem(CLIPBOARD_TIMEOUT_STORAGE_KEY);
    const parsed = raw ? Number(raw) : NaN;
    if (Number.isFinite(parsed)) {
      return Math.min(120, Math.max(15, Math.round(parsed)));
    }
  } catch {
    // ignore storage errors
  }
  return 30;
}

export const InlineAutofillBanner: React.FC<{ isFullScreen: boolean }> = React.memo(
  ({ isFullScreen }) => {
    const api = useApi();
    const {
      inlineAutofillPrompt,
      vaultCards,
      vaultAddresses,
      triggerInlineAutofill,
      dismissInlineAutofillPrompt,
    } = useVaultAutofill();
    const { activeTabId } = useActiveTab();
    const { openInternalPage } = useTabsActions();
    const { showToast } = useToast();
    const { t } = useI18n();

    const cardRef = useRef<HTMLDivElement>(null);
    const masterInputRef = useRef<HTMLInputElement>(null);
    const mountedRef = useRef(true);
    const helloAttemptedKeyRef = useRef('');
    const switchedToPasswordRef = useRef(false);
    const totpTimerRef = useRef<number | null>(null);

    const [helloStatus, setHelloStatus] = useState<VaultHelloStatus | null>(null);
    const [fetchedProtectionMode, setFetchedProtectionMode] = useState<
      VaultProtectionMode | undefined
    >(undefined);
    const [verifyingHello, setVerifyingHello] = useState(false);
    const [busy, setBusy] = useState(false);
    const [unlockError, setUnlockError] = useState('');
    const [unlockedData, setUnlockedData] = useState<PostUnlockData | null>(null);
    const [activeIndex, setActiveIndex] = useState(0);
    const [copiedTotpId, setCopiedTotpId] = useState<string | null>(null);

    useEffect(() => {
      mountedRef.current = true;
      return () => {
        mountedRef.current = false;
        if (totpTimerRef.current !== null) {
          window.clearTimeout(totpTimerRef.current);
          totpTimerRef.current = null;
        }
      };
    }, []);

    const promptKey = inlineAutofillPrompt
      ? `${inlineAutofillPrompt.tabId}|${inlineAutofillPrompt.origin}|${inlineAutofillPrompt.kind}|${inlineAutofillPrompt.locked ? '1' : '0'}|${inlineAutofillPrompt.initialized ?? 'u'}|${inlineAutofillPrompt.protectionMode ?? 'u'}|${inlineAutofillPrompt.anchorRect ? `${inlineAutofillPrompt.anchorRect.x},${inlineAutofillPrompt.anchorRect.top},${inlineAutofillPrompt.anchorRect.y}` : 'none'}`
      : '';
    const activePromptKeyRef = useLatestRef(promptKey);

    const targetTabId = inlineAutofillPrompt?.tabId || activeTabId || undefined;
    const isEffectivelyLocked = Boolean(inlineAutofillPrompt?.locked && unlockedData === null);
    const isSetupMode = Boolean(
      isEffectivelyLocked && inlineAutofillPrompt?.initialized === false
    );
    const effectiveProtectionMode: VaultProtectionMode | undefined =
      inlineAutofillPrompt?.protectionMode ?? fetchedProtectionMode;

    const handleFill = useCallback(
      async (itemId?: string) => {
        if (!inlineAutofillPrompt) return;
        const res = await triggerInlineAutofill({
          tabId: targetTabId,
          kind: inlineAutofillPrompt.kind,
          itemId,
        });
        if (res.ok) {
          showToast(t('vault.autofilledToast'), 'shield');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [inlineAutofillPrompt, targetTabId, triggerInlineAutofill, showToast, t]
    );

    const runPostUnlockFlow = useCallback(
      async (forKey: string) => {
        if (!inlineAutofillPrompt || activePromptKeyRef.current !== forKey) return;
        const kind = inlineAutofillPrompt.kind;
        try {
          if (kind === 'card') {
            const cards = await api.vault.getCards();
            if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
            const list = Array.isArray(cards) ? cards : [];
            if (list.length === 1 && list[0]) {
              await handleFill(list[0].id);
              return;
            }
            setUnlockedData({ entries: [], cards: list, addresses: [] });
            setActiveIndex(0);
            return;
          }
          if (kind === 'address') {
            const addresses = await api.vault.getAddresses();
            if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
            const list = Array.isArray(addresses) ? addresses : [];
            if (list.length === 1 && list[0]) {
              await handleFill(list[0].id);
              return;
            }
            setUnlockedData({ entries: [], cards: [], addresses: list });
            setActiveIndex(0);
            return;
          }
          const state = await api.vault.getAutofillState(targetTabId);
          if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
          const entries = Array.isArray(state?.entries) ? state.entries : [];
          if (entries.length === 1 && entries[0]) {
            await handleFill(entries[0].id);
            return;
          }
          setUnlockedData({ entries, cards: [], addresses: [] });
          setActiveIndex(0);
        } catch {
          if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
          setUnlockedData({ entries: [], cards: [], addresses: [] });
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [api, inlineAutofillPrompt, targetTabId, handleFill, showToast, t]
    );

    const attemptHelloUnlock = useCallback(
      async (forKey: string) => {
        if (typeof api.vault?.unlockHello !== 'function') return;
        setVerifyingHello(true);
        setUnlockError('');
        try {
          const ok = await api.vault.unlockHello();
          if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
          if (ok) {
            setVerifyingHello(false);
            await runPostUnlockFlow(forKey);
            return;
          }
          setVerifyingHello(false);
          if (!switchedToPasswordRef.current) {
            setUnlockError(t('vault.helloFailedFallback'));
          }
          window.requestAnimationFrame(() => masterInputRef.current?.focus());
        } catch {
          if (!mountedRef.current || activePromptKeyRef.current !== forKey) return;
          setVerifyingHello(false);
          if (!switchedToPasswordRef.current) {
            setUnlockError(t('vault.helloFailedFallback'));
          }
          window.requestAnimationFrame(() => masterInputRef.current?.focus());
        }
      },
      [api, runPostUnlockFlow, t]
    );

    // Reset state cleanly on prompt change, resolve protection mode, and auto-trigger Windows Hello once when appropriate
    useEffect(() => {
      switchedToPasswordRef.current = false;
      setUnlockError('');
      setUnlockedData(null);
      setActiveIndex(0);
      setCopiedTotpId(null);
      setBusy(false);
      setVerifyingHello(false);
      setHelloStatus(null);
      setFetchedProtectionMode(undefined);

      if (isFullScreen || !inlineAutofillPrompt || !inlineAutofillPrompt.locked) {
        if (!inlineAutofillPrompt) {
          helloAttemptedKeyRef.current = '';
        }
        return;
      }
      if (inlineAutofillPrompt.initialized === false) {
        return;
      }
      if (inlineAutofillPrompt.protectionMode === 'device-seamless') {
        return;
      }
      if (helloAttemptedKeyRef.current === promptKey) return;
      helloAttemptedKeyRef.current = promptKey;

      const keySnapshot = promptKey;

      const proceedWithHelloCheck = () => {
        if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
        if (typeof api.vault?.helloStatus !== 'function') {
          window.requestAnimationFrame(() => masterInputRef.current?.focus());
          return;
        }
        void api.vault
          .helloStatus()
          .then((status) => {
            if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
            setHelloStatus(status ?? null);
            if (
              status?.available &&
              status?.enabled &&
              !switchedToPasswordRef.current &&
              typeof api.vault?.unlockHello === 'function'
            ) {
              void attemptHelloUnlock(keySnapshot);
            } else {
              window.requestAnimationFrame(() => masterInputRef.current?.focus());
            }
          })
          .catch(() => {
            if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
            window.requestAnimationFrame(() => masterInputRef.current?.focus());
          });
      };

      if (
        !inlineAutofillPrompt.protectionMode &&
        typeof api.vault?.getStatus === 'function'
      ) {
        void api.vault
          .getStatus()
          .then((st) => {
            if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
            const mode = st?.protectionMode;
            if (
              mode === 'device-seamless' ||
              mode === 'device-hello' ||
              mode === 'master-password'
            ) {
              setFetchedProtectionMode(mode);
              if (mode === 'device-seamless') {
                return;
              }
            }
            proceedWithHelloCheck();
          })
          .catch(() => {
            proceedWithHelloCheck();
          });
        return;
      }

      proceedWithHelloCheck();
    }, [api, inlineAutofillPrompt, isFullScreen, promptKey, attemptHelloUnlock]);

    // Click-outside dismiss
    useEffect(() => {
      if (isFullScreen || !inlineAutofillPrompt || typeof document === 'undefined') return;
      const onPointerDown = (e: MouseEvent) => {
        if (cardRef.current && !cardRef.current.contains(e.target as Node)) {
          dismissInlineAutofillPrompt();
        }
      };
      document.addEventListener('mousedown', onPointerDown);
      return () => {
        document.removeEventListener('mousedown', onPointerDown);
      };
    }, [isFullScreen, inlineAutofillPrompt, dismissInlineAutofillPrompt]);

    const pickerItems = useMemo(() => {
      if (!inlineAutofillPrompt || isEffectivelyLocked) return [];
      const entries = unlockedData ? unlockedData.entries : (inlineAutofillPrompt.entries ?? []);
      const cards = unlockedData
        ? unlockedData.cards
        : (inlineAutofillPrompt.cards ?? vaultCards);
      const addresses = unlockedData
        ? unlockedData.addresses
        : (inlineAutofillPrompt.addresses ?? vaultAddresses);
      return buildPickerItems(inlineAutofillPrompt.kind, entries, cards, addresses);
    }, [inlineAutofillPrompt, isEffectivelyLocked, unlockedData, vaultCards, vaultAddresses]);

    useEffect(() => {
      if (activeIndex >= pickerItems.length) {
        setActiveIndex(0);
      }
    }, [activeIndex, pickerItems.length]);

    const handleSubmitUnlock = useCallback(
      async (masterPassword: string) => {
        const keySnapshot = promptKey;
        setBusy(true);
        setUnlockError('');
        try {
          const ok = await api.vault.unlock(masterPassword);
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          if (!ok) {
            setUnlockError(t('vault.wrongMaster'));
            window.requestAnimationFrame(() => masterInputRef.current?.focus());
            return;
          }
          await runPostUnlockFlow(keySnapshot);
        } catch {
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          setUnlockError(t('vault.wrongMaster'));
        } finally {
          if (mountedRef.current && activePromptKeyRef.current === keySnapshot) {
            setBusy(false);
          }
        }
      },
      [api, promptKey, runPostUnlockFlow, t]
    );

    const handleSubmitSetup = useCallback(
      async (masterPassword: string) => {
        const keySnapshot = promptKey;
        setBusy(true);
        setUnlockError('');
        try {
          const ok = await api.vault.setup(masterPassword);
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          if (!ok) {
            setUnlockError(t('common.actionFailed'));
            return;
          }
          showToast(t('vault.createdToast'), 'success');
          await runPostUnlockFlow(keySnapshot);
        } catch {
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          setUnlockError(t('common.actionFailed'));
        } finally {
          if (mountedRef.current && activePromptKeyRef.current === keySnapshot) {
            setBusy(false);
          }
        }
      },
      [api, promptKey, runPostUnlockFlow, showToast, t]
    );

    const handleStartSeamlessSetup = useCallback(async () => {
      if (typeof api.vault?.setupMode !== 'function') return;
      const keySnapshot = promptKey;
      setBusy(true);
      setUnlockError('');
      try {
        const res = await api.vault.setupMode({ mode: 'device-seamless' });
        if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
        if (!res.ok) {
          setUnlockError(res.error || t('common.actionFailed'));
          return;
        }
        setFetchedProtectionMode('device-seamless');
        showToast(t('vault.createdToast'), 'success');
        await runPostUnlockFlow(keySnapshot);
      } catch {
        if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
        setUnlockError(t('common.actionFailed'));
      } finally {
        if (mountedRef.current && activePromptKeyRef.current === keySnapshot) {
          setBusy(false);
        }
      }
    }, [api, promptKey, runPostUnlockFlow, showToast, t]);

    const handleUnlockDevice = useCallback(
      async (recoveryKey?: string) => {
        if (typeof api.vault?.unlockDevice !== 'function') return;
        const keySnapshot = promptKey;
        const isRecovery = recoveryKey !== undefined;
        setBusy(true);
        setUnlockError('');
        try {
          const ok = isRecovery
            ? await api.vault.unlockDevice(recoveryKey)
            : await api.vault.unlockDevice();
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          if (!ok) {
            setUnlockError(isRecovery ? t('vault.recoveryKeyInvalid') : t('common.actionFailed'));
            return;
          }
          await runPostUnlockFlow(keySnapshot);
        } catch {
          if (!mountedRef.current || activePromptKeyRef.current !== keySnapshot) return;
          setUnlockError(isRecovery ? t('vault.recoveryKeyInvalid') : t('common.actionFailed'));
        } finally {
          if (mountedRef.current && activePromptKeyRef.current === keySnapshot) {
            setBusy(false);
          }
        }
      },
      [api, promptKey, runPostUnlockFlow, t]
    );

    const handleCopyTotp = useCallback(
      async (entryId: string) => {
        try {
          const totp = await api.vault.getTotp(entryId);
          if (!totp?.code) {
            showToast(t('common.actionFailed'), 'error');
            return;
          }
          const copied = await clipboardAutoClear(totp.code, getClipboardTimeoutSecs() * 1000);
          if (!mountedRef.current) return;
          if (copied) {
            setCopiedTotpId(entryId);
            if (totpTimerRef.current !== null) window.clearTimeout(totpTimerRef.current);
            totpTimerRef.current = window.setTimeout(() => {
              totpTimerRef.current = null;
              setCopiedTotpId(null);
            }, 2500);
            showToast(t('vault.copy2fa'), 'shield');
          } else {
            showToast(t('common.actionFailed'), 'error');
          }
        } catch {
          showToast(t('common.actionFailed'), 'error');
        }
      },
      [api, showToast, t]
    );

    const handleGeneratePassword = useCallback(async () => {
      const timeoutMs = getClipboardTimeoutSecs() * 1000;
      try {
        if (typeof api.vault?.fillGeneratedPassword === 'function') {
          const res = await api.vault.fillGeneratedPassword({ tabId: targetTabId });
          if (res.ok) {
            if (res.password) {
              await clipboardAutoClear(res.password, timeoutMs);
            }
            showToast(t('vault.inlineFilledGeneratedToast'), 'shield');
            dismissInlineAutofillPrompt();
            return;
          }
          showToast(t('common.actionFailed'), 'error');
          return;
        }
        const generated = await api.vault.generatePassword(20, {
          numbers: true,
          symbols: true,
        });
        const copied = await clipboardAutoClear(generated, timeoutMs);
        if (copied) {
          showToast(t('vault.inlineFilledGeneratedToast'), 'shield');
        } else {
          showToast(t('common.actionFailed'), 'error');
        }
      } catch {
        showToast(t('common.actionFailed'), 'error');
      }
    }, [api, targetTabId, dismissInlineAutofillPrompt, showToast, t]);

    const handleManageVault = useCallback(() => {
      dismissInlineAutofillPrompt();
      void openInternalPage('vault');
    }, [dismissInlineAutofillPrompt, openInternalPage]);

    if (isFullScreen || !inlineAutofillPrompt) return null;

    const kind = inlineAutofillPrompt.kind;
    const KindIcon = kind === 'card' ? CreditCard : kind === 'address' ? MapPin : KeyRound;
    const placement = computeInlineAnchorStyle(inlineAutofillPrompt.anchorRect, {
      locked: isEffectivelyLocked,
    });

    const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        dismissInlineAutofillPrompt();
        return;
      }
      if (isEffectivelyLocked || pickerItems.length === 0) return;
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        setActiveIndex((prev) => (prev + 1) % pickerItems.length);
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        setActiveIndex((prev) => (prev - 1 + pickerItems.length) % pickerItems.length);
      } else if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement)) {
        const selected = pickerItems[activeIndex];
        if (selected) {
          e.preventDefault();
          void handleFill(selected.id);
        }
      }
    };

    const subtitle = isEffectivelyLocked
      ? isSetupMode
        ? t('vault.createTitle')
        : t('vault.inlineLocked')
      : inlineAutofillPrompt.origin;

    return (
      <div
        ref={cardRef}
        role="region"
        aria-label={t('vault.inlineTitle')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        data-inline-anchored={placement.anchored ? 'true' : 'false'}
        data-inline-flipped={placement.flippedAbove ? 'true' : 'false'}
        onKeyDown={handleKeyDown}
        style={placement.style}
        className={`aether-pop-in surface-popover z-popover rounded-ae-2xl bg-[var(--aether-tonal-surface-low)] border border-[var(--aether-border)] p-3 space-y-2.5 text-caption text-chrome ${
          placement.anchored
            ? ''
            : 'fixed bottom-4 left-1/2 -translate-x-1/2 w-[min(340px,calc(100vw-24px))]'
        }`}
      >
        <div className="flex items-start gap-2.5">
          <span className="w-7 h-7 rounded-ae-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center shrink-0">
            {isEffectivelyLocked ? (
              <Lock className="w-3.5 h-3.5" aria-hidden="true" />
            ) : (
              <KindIcon className="w-3.5 h-3.5" aria-hidden="true" />
            )}
          </span>

          <div className="min-w-0 flex-1">
            <div className="font-display text-caption font-semibold text-chrome truncate">
              {t('vault.inlineTitle')}
            </div>
            <div className="text-micro text-chrome-muted truncate">{subtitle}</div>
          </div>

          <div className="flex items-center gap-0.5 shrink-0">
            <button
              type="button"
              aria-label={t('vault.inlineManageVault')}
              title={t('vault.inlineManageVault')}
              onClick={handleManageVault}
              className="btn-ghost w-6 h-6 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <ExternalLink className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
            <button
              type="button"
              aria-label={t('common.close')}
              title={t('common.close')}
              onClick={dismissInlineAutofillPrompt}
              className="btn-ghost w-6 h-6 rounded-ae-md hover:bg-[var(--aether-tonal-surface-high)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            >
              <X className="w-3.5 h-3.5" aria-hidden="true" />
            </button>
          </div>
        </div>

        {isEffectivelyLocked ? (
          <InlineUnlockView
            key={promptKey}
            isSetup={isSetupMode}
            protectionMode={effectiveProtectionMode}
            verifyingHello={verifyingHello}
            busy={busy}
            error={unlockError}
            helloStatus={helloStatus}
            masterInputRef={masterInputRef}
            onSwitchToPassword={() => {
              switchedToPasswordRef.current = true;
              setVerifyingHello(false);
              setUnlockError('');
              window.requestAnimationFrame(() => masterInputRef.current?.focus());
            }}
            onRetryHello={() => {
              switchedToPasswordRef.current = false;
              void attemptHelloUnlock(promptKey);
            }}
            onStartSeamlessSetup={
              typeof api.vault?.setupMode === 'function'
                ? () => void handleStartSeamlessSetup()
                : undefined
            }
            onUnlockDevice={
              typeof api.vault?.unlockDevice === 'function'
                ? (recoveryKey?: string) => void handleUnlockDevice(recoveryKey)
                : undefined
            }
            onSubmitUnlock={(pw) => void handleSubmitUnlock(pw)}
            onSubmitSetup={(pw) => void handleSubmitSetup(pw)}
            onClearError={() => setUnlockError('')}
            t={t}
          />
        ) : (
          <InlinePickerList
            kind={kind}
            items={pickerItems}
            activeIndex={activeIndex}
            copiedTotpId={copiedTotpId}
            onHoverIndex={setActiveIndex}
            onFillItem={(itemId) => void handleFill(itemId)}
            onCopyTotp={(entryId) => void handleCopyTotp(entryId)}
            onGeneratePassword={() => void handleGeneratePassword()}
            onManageVault={handleManageVault}
            t={t}
          />
        )}
      </div>
    );
  }
);
InlineAutofillBanner.displayName = 'InlineAutofillBanner';

export default InlineAutofillBanner;
