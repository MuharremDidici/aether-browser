import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { clipboardAutoClear } from '../../../utils/clipboard';
import { loadClipboardTimeoutSecs } from '../../vault/vaultUtils';
import type { DetailCopyField, ShowToastFn, TranslateFn } from './vaultTypes';

interface UseVaultSecretsParams {
  api: AetherAPI;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
  onApplyGeneratedPassword: (password: string) => void;
}

export interface VaultSecretsController {
  revealed: Record<string, string>;
  detailCopied: DetailCopyField | null;
  flashDetailCopy: (field: DetailCopyField) => void;
  copySecret: (text: string, label: string) => Promise<boolean>;
  handleCopyTotp: (code: string) => Promise<boolean>;
  copyEntryPassword: (id: string) => Promise<boolean>;
  toggleReveal: (id: string) => Promise<void>;
  clearRevealedEntry: (id: string) => void;
  generatorOpen: boolean;
  genMode: 'random' | 'passphrase';
  setGenMode: (v: 'random' | 'passphrase') => void;
  genLength: number;
  setGenLength: (v: number) => void;
  genUpper: boolean;
  setGenUpper: (v: boolean) => void;
  genLower: boolean;
  setGenLower: (v: boolean) => void;
  genNumbers: boolean;
  setGenNumbers: (v: boolean) => void;
  genSymbols: boolean;
  setGenSymbols: (v: boolean) => void;
  genExcludeAmbiguous: boolean;
  setGenExcludeAmbiguous: (v: boolean) => void;
  genWordCount: number;
  setGenWordCount: (v: number) => void;
  genSeparator: string;
  setGenSeparator: (v: string) => void;
  genCapitalize: boolean;
  setGenCapitalize: (v: boolean) => void;
  genIncludeNumber: boolean;
  setGenIncludeNumber: (v: boolean) => void;
  generatedPreview: string;
  handleGenerate: (applyToForm?: boolean) => Promise<void>;
  applyPreviewToForm: (password?: string) => void;
  toggleGenerator: () => void;
  closeGenerator: () => void;
  resetSecretsState: () => void;
}

export function useVaultSecrets({
  api,
  mountedRef,
  vaultEpochRef,
  setActionError,
  showToastRef,
  tRef,
  onApplyGeneratedPassword,
}: UseVaultSecretsParams): VaultSecretsController {
  const [revealed, setRevealed] = useState<Record<string, string>>({});
  const revealedRef = useLatestRef(revealed);
  const revealTimersRef = useRef<Record<string, number>>({});
  const revealSeqRef = useRef<Map<string, number>>(new Map());
  const genSeqRef = useRef(0);

  const [detailCopied, setDetailCopied] = useState<DetailCopyField | null>(null);
  const detailCopyTimerRef = useRef<number | null>(null);

  const [generatorOpen, setGeneratorOpen] = useState(false);
  const [genMode, setGenMode] = useState<'random' | 'passphrase'>('random');
  const [genLength, setGenLength] = useState(20);
  const [genUpper, setGenUpper] = useState(true);
  const [genLower, setGenLower] = useState(true);
  const [genNumbers, setGenNumbers] = useState(true);
  const [genSymbols, setGenSymbols] = useState(true);
  const [genExcludeAmbiguous, setGenExcludeAmbiguous] = useState(false);
  const [genWordCount, setGenWordCount] = useState(4);
  const [genSeparator, setGenSeparator] = useState('-');
  const [genCapitalize, setGenCapitalize] = useState(true);
  const [genIncludeNumber, setGenIncludeNumber] = useState(true);
  const [generatedPreview, setGeneratedPreview] = useState('');

  const clearAllRevealTimers = useCallback(() => {
    for (const timerId of Object.values(revealTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    revealTimersRef.current = {};
  }, []);

  useEffect(() => {
    const seqMap = revealSeqRef.current;
    return () => {
      if (detailCopyTimerRef.current !== null) {
        window.clearTimeout(detailCopyTimerRef.current);
      }
      clearAllRevealTimers();
      seqMap.clear();
    };
  }, [clearAllRevealTimers]);

  const flashDetailCopy = useCallback((field: DetailCopyField) => {
    setDetailCopied(field);
    if (detailCopyTimerRef.current !== null) {
      window.clearTimeout(detailCopyTimerRef.current);
    }
    detailCopyTimerRef.current = window.setTimeout(() => {
      detailCopyTimerRef.current = null;
      if (mountedRef.current) setDetailCopied(null);
    }, 1600);
  }, [mountedRef]);

  const copySecret = useCallback(
    async (text: string, label: string): Promise<boolean> => {
      const epoch = vaultEpochRef.current;
      const secs = loadClipboardTimeoutSecs();
      const ok = await clipboardAutoClear(text, secs * 1000);
      if (!mountedRef.current || vaultEpochRef.current !== epoch) return false;
      if (ok) {
        showToastRef.current(
          `${label} · ${tRef.current('vault.clipboardCopiedAutoClear', { secs })}`,
          'success'
        );
      } else {
        setActionError(`${tRef.current('common.copy')} — ${label}`);
      }
      return ok;
    },
    [mountedRef, setActionError, showToastRef, tRef, vaultEpochRef]
  );

  const handleCopyTotp = useCallback(
    async (code: string): Promise<boolean> => {
      const ok = await copySecret(code, tRef.current('vault.totpCode'));
      if (ok && mountedRef.current) flashDetailCopy('totp');
      return ok;
    },
    [copySecret, flashDetailCopy, mountedRef, tRef]
  );

  const copyEntryPassword = useCallback(
    async (id: string): Promise<boolean> => {
      const epoch = vaultEpochRef.current;
      try {
        const full = await api.vault.get(id);
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return false;
        if (full) {
          return await copySecret(full.password, tRef.current('vault.passBtn'));
        }
        return false;
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.password'));
        }
        return false;
      }
    },
    [api, copySecret, mountedRef, setActionError, tRef, vaultEpochRef]
  );

  const clearRevealedEntry = useCallback((id: string) => {
    revealSeqRef.current.set(id, (revealSeqRef.current.get(id) ?? 0) + 1);
    if (revealTimersRef.current[id] !== undefined) {
      window.clearTimeout(revealTimersRef.current[id]);
      delete revealTimersRef.current[id];
    }
    setRevealed((prev) => {
      if (!(id in prev)) return prev;
      const next = { ...prev };
      delete next[id];
      return next;
    });
  }, []);

  const toggleReveal = useCallback(
    async (id: string) => {
      if (revealedRef.current[id]) {
        clearRevealedEntry(id);
        return;
      }
      const epoch = vaultEpochRef.current;
      const reqSeq = (revealSeqRef.current.get(id) ?? 0) + 1;
      revealSeqRef.current.set(id, reqSeq);
      setActionError('');
      try {
        const full = await api.vault.get(id);
        if (
          !full ||
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          revealSeqRef.current.get(id) !== reqSeq
        ) {
          return;
        }
        setRevealed((prev) => ({ ...prev, [id]: full.password }));
        if (revealTimersRef.current[id] !== undefined) {
          window.clearTimeout(revealTimersRef.current[id]);
        }
        revealTimersRef.current[id] = window.setTimeout(() => {
          delete revealTimersRef.current[id];
          if (
            !mountedRef.current ||
            vaultEpochRef.current !== epoch ||
            revealSeqRef.current.get(id) !== reqSeq
          ) {
            return;
          }
          setRevealed((prev) => {
            if (!prev[id]) return prev;
            const next = { ...prev };
            delete next[id];
            return next;
          });
        }, 30_000);
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          revealSeqRef.current.get(id) === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.password'));
        }
      }
    },
    [api, clearRevealedEntry, mountedRef, revealedRef, setActionError, tRef, vaultEpochRef]
  );

  const handleGenerate = useCallback(
    async (applyToForm = true) => {
      const epoch = vaultEpochRef.current;
      const reqSeq = ++genSeqRef.current;
      setActionError('');
      try {
        const opts =
          genMode === 'passphrase'
            ? {
                mode: 'passphrase' as const,
                wordCount: genWordCount,
                separator: genSeparator,
                capitalize: genCapitalize,
                includeNumber: genIncludeNumber,
              }
            : {
                mode: 'random' as const,
                length: genLength,
                uppercase: genUpper,
                lowercase: genLower,
                numbers: genNumbers,
                symbols: genSymbols,
                excludeAmbiguous: genExcludeAmbiguous,
              };
        const pwd = await api.vault.generatePassword(genLength, opts);
        if (
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          genSeqRef.current !== reqSeq
        ) {
          return;
        }
        setGeneratedPreview(pwd);
        if (applyToForm) onApplyGeneratedPassword(pwd);
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          genSeqRef.current === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.generate'));
        }
      }
    },
    [
      api,
      genCapitalize,
      genExcludeAmbiguous,
      genIncludeNumber,
      genLength,
      genLower,
      genMode,
      genNumbers,
      genSeparator,
      genSymbols,
      genUpper,
      genWordCount,
      mountedRef,
      onApplyGeneratedPassword,
      setActionError,
      tRef,
      vaultEpochRef,
    ]
  );

  const applyPreviewToForm = useCallback(
    (password?: string) => {
      const target = password ?? generatedPreview;
      if (target) {
        onApplyGeneratedPassword(target);
      }
    },
    [generatedPreview, onApplyGeneratedPassword]
  );

  const toggleGenerator = useCallback(() => {
    const next = !generatorOpen;
    setGeneratorOpen(next);
    if (next && !generatedPreview) {
      void handleGenerate(false);
    } else if (!next) {
      genSeqRef.current += 1;
      setGeneratedPreview('');
    }
  }, [generatedPreview, generatorOpen, handleGenerate]);

  const closeGenerator = useCallback(() => {
    genSeqRef.current += 1;
    setGeneratorOpen(false);
    setGeneratedPreview('');
  }, []);

  const resetSecretsState = useCallback(() => {
    genSeqRef.current += 1;
    revealSeqRef.current.clear();
    clearAllRevealTimers();
    if (detailCopyTimerRef.current !== null) {
      window.clearTimeout(detailCopyTimerRef.current);
      detailCopyTimerRef.current = null;
    }
    setDetailCopied(null);
    setRevealed({});
    setGeneratorOpen(false);
    setGeneratedPreview('');
  }, [clearAllRevealTimers]);

  return {
    revealed,
    detailCopied,
    flashDetailCopy,
    copySecret,
    handleCopyTotp,
    copyEntryPassword,
    toggleReveal,
    clearRevealedEntry,
    generatorOpen,
    genMode,
    setGenMode,
    genLength,
    setGenLength,
    genUpper,
    setGenUpper,
    genLower,
    setGenLower,
    genNumbers,
    setGenNumbers,
    genSymbols,
    setGenSymbols,
    genExcludeAmbiguous,
    setGenExcludeAmbiguous,
    genWordCount,
    setGenWordCount,
    genSeparator,
    setGenSeparator,
    genCapitalize,
    setGenCapitalize,
    genIncludeNumber,
    setGenIncludeNumber,
    generatedPreview,
    handleGenerate,
    applyPreviewToForm,
    toggleGenerator,
    closeGenerator,
    resetSecretsState,
  };
}
