import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultCard, VaultCardInput, VaultCardSummary } from '@shared/security-types';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { tl } from '../../../i18n';
import type { VaultAutofillContextValue } from '../../../store/types';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import type { ShowToastFn, TranslateFn } from './vaultTypes';

interface UseVaultCardsParams {
  api: AetherAPI;
  vaultAutofillRef: React.RefObject<VaultAutofillContextValue | null>;
  vaultCards: VaultCardSummary[];
  search: string;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  refreshCardsAndAddresses: () => Promise<void>;
  setActionError: (msg: string) => void;
  showToastRef: React.RefObject<ShowToastFn>;
  tRef: React.RefObject<TranslateFn>;
  onOpenCardsView: () => void;
}

export interface VaultCardsController {
  vaultCards: VaultCardSummary[];
  filteredCards: VaultCardSummary[];
  revealedCards: Record<string, VaultCard>;
  requireVerifyOnReveal?: boolean;
  verifyingCardId?: string | null;
  confirmDeleteCardId: string | null;
  setConfirmDeleteCardId: (id: string | null) => void;
  showCardForm: boolean;
  cardEditId: string | undefined;
  cardLabel: string;
  setCardLabel: (v: string) => void;
  cardholderName: string;
  setCardholderName: (v: string) => void;
  cardNumber: string;
  setCardNumber: (v: string) => void;
  cardExpMonth: string;
  setCardExpMonth: (v: string) => void;
  cardExpYear: string;
  setCardExpYear: (v: string) => void;
  cardCvc: string;
  setCardCvc: (v: string) => void;
  showCardNumberInput: boolean;
  toggleShowCardNumberInput: () => void;
  getFullVaultCard: (id: string) => Promise<VaultCard | null>;
  openNewCardForm: () => void;
  openEditCardForm: (id: string) => Promise<void>;
  closeCardForm: () => void;
  handleSaveCard: (e: React.FormEvent) => Promise<void>;
  handleDeletePaymentCard: (id: string) => Promise<void>;
  toggleRevealPaymentCard: (id: string) => Promise<void>;
  resetCardsState: () => void;
}

function isVerifyRequiredError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err ?? '');
  return /verif|hello|biometric|identity|auth/i.test(msg);
}

export function useVaultCards({
  api,
  vaultAutofillRef,
  vaultCards,
  search,
  mountedRef,
  vaultEpochRef,
  refreshCardsAndAddresses,
  setActionError,
  showToastRef,
  tRef,
  onOpenCardsView,
}: UseVaultCardsParams): VaultCardsController {
  const [revealedCards, setRevealedCards] = useState<Record<string, VaultCard>>({});
  const revealedCardsRef = useLatestRef(revealedCards);
  const cardRevealTimersRef = useRef<Record<string, number>>({});
  const cardRevealSeqRef = useRef<Map<string, number>>(new Map());
  const cardEditSeqRef = useRef(0);
  const savingCardRef = useRef(false);
  const [requireVerifyOnReveal, setRequireVerifyOnReveal] = useState(false);
  const requireVerifyOnRevealRef = useLatestRef(requireVerifyOnReveal);
  const [verifyingCardId, setVerifyingCardId] = useState<string | null>(null);

  const [confirmDeleteCardId, setConfirmDeleteCardId] = useState<string | null>(null);
  const [showCardForm, setShowCardForm] = useState(false);
  const [cardEditId, setCardEditId] = useState<string | undefined>(undefined);
  const [cardLabel, setCardLabel] = useState('');
  const [cardholderName, setCardholderName] = useState('');
  const [cardNumber, setCardNumber] = useState('');
  const [cardExpMonth, setCardExpMonth] = useState('01');
  const [cardExpYear, setCardExpYear] = useState(() => String(new Date().getFullYear() + 3));
  const [cardCvc, setCardCvc] = useState('');
  const [showCardNumberInput, setShowCardNumberInput] = useState(false);

  const clearCardRevealTimers = useCallback(() => {
    for (const timerId of Object.values(cardRevealTimersRef.current)) {
      window.clearTimeout(timerId);
    }
    cardRevealTimersRef.current = {};
  }, []);

  useEffect(() => {
    const seqMap = cardRevealSeqRef.current;
    return () => {
      clearCardRevealTimers();
      seqMap.clear();
    };
  }, [clearCardRevealTimers]);

  useEffect(() => {
    const unsub =
      typeof api.on?.vaultStatus === 'function'
        ? api.on.vaultStatus((st) => {
            if (mountedRef.current) {
              setRequireVerifyOnReveal(Boolean(st?.requireVerifyOnReveal));
            }
          })
        : undefined;
    return () => {
      unsub?.();
    };
  }, [api, mountedRef]);

  const closeCardForm = useCallback(() => {
    cardEditSeqRef.current += 1;
    setShowCardForm(false);
    setCardEditId(undefined);
    setCardLabel('');
    setCardholderName('');
    setCardNumber('');
    setCardExpMonth('01');
    setCardExpYear(String(new Date().getFullYear() + 3));
    setCardCvc('');
    setShowCardNumberInput(false);
  }, []);

  const resetCardsState = useCallback(() => {
    clearCardRevealTimers();
    cardRevealSeqRef.current.clear();
    cardEditSeqRef.current += 1;
    setRevealedCards({});
    setVerifyingCardId(null);
    setConfirmDeleteCardId(null);
    closeCardForm();
  }, [clearCardRevealTimers, closeCardForm]);

  const getVerifyHint = useCallback(
    () =>
      tl(
        tRef.current,
        'vault.verifyToRevealHint',
        'Verification required to reveal card details'
      ),
    [tRef]
  );

  const getFullVaultCard = useCallback(
    async (id: string): Promise<VaultCard | null> => {
      const epoch = vaultEpochRef.current;
      if (mountedRef.current) {
        setVerifyingCardId(id);
      }
      try {
        const ctx = vaultAutofillRef.current;
        const loaded = ctx
          ? await ctx.getVaultCard(id)
          : typeof api.vault.getCard === 'function'
            ? await api.vault.getCard(id)
            : null;
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return null;
        if (!loaded) {
          let verifyRequired = requireVerifyOnRevealRef.current;
          if (!verifyRequired && typeof api.vault.getStatus === 'function') {
            const st = await api.vault.getStatus().catch((err) => {
              logIgnoredError('useVaultCards.getStatus', err);
              return null;
            });
            if (!mountedRef.current || vaultEpochRef.current !== epoch) return null;
            if (st?.requireVerifyOnReveal) {
              verifyRequired = true;
              setRequireVerifyOnReveal(true);
            }
          }
          if (verifyRequired && mountedRef.current && vaultEpochRef.current === epoch) {
            const hint = getVerifyHint();
            setActionError(hint);
            showToastRef.current(hint, 'error');
          }
        }
        return loaded;
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          const verifyErr = requireVerifyOnRevealRef.current || isVerifyRequiredError(err);
          if (verifyErr) {
            setRequireVerifyOnReveal(true);
          }
          const hint = verifyErr
            ? getVerifyHint()
            : err instanceof Error && err.message.trim()
              ? err.message
              : tRef.current('vault.cardNumber');
          setActionError(hint);
          if (verifyErr) {
            showToastRef.current(hint, 'error');
          }
        }
        return null;
      } finally {
        if (mountedRef.current) {
          setVerifyingCardId((prev) => (prev === id ? null : prev));
        }
      }
    },
    [api, getVerifyHint, mountedRef, requireVerifyOnRevealRef, setActionError, showToastRef, tRef, vaultAutofillRef, vaultEpochRef]
  );

  const openNewCardForm = useCallback(() => {
    setActionError('');
    closeCardForm();
    setShowCardForm(true);
    onOpenCardsView();
  }, [closeCardForm, onOpenCardsView, setActionError]);

  const openEditCardForm = useCallback(
    async (id: string) => {
      const epoch = vaultEpochRef.current;
      const reqSeq = ++cardEditSeqRef.current;
      setActionError('');
      try {
        const full = await getFullVaultCard(id);
        if (
          !full ||
          !mountedRef.current ||
          vaultEpochRef.current !== epoch ||
          cardEditSeqRef.current !== reqSeq
        ) {
          return;
        }
        setCardEditId(full.id);
        setCardLabel(full.label);
        setCardholderName(full.cardholderName);
        setCardNumber(full.cardNumber);
        setCardExpMonth(String(full.expMonth).padStart(2, '0'));
        setCardExpYear(String(full.expYear));
        setCardCvc(full.cvc);
        setShowCardNumberInput(false);
        setShowCardForm(true);
        onOpenCardsView();
      } catch (err) {
        if (
          mountedRef.current &&
          vaultEpochRef.current === epoch &&
          cardEditSeqRef.current === reqSeq
        ) {
          setActionError(err instanceof Error ? err.message : tRef.current('vault.editCard'));
        }
      }
    },
    [getFullVaultCard, mountedRef, onOpenCardsView, setActionError, tRef, vaultEpochRef]
  );

  const handleSaveCard = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      if (savingCardRef.current) return;
      const epoch = vaultEpochRef.current;
      const t = tRef.current;
      const cleanNum = cardNumber.replace(/[\s-]+/g, '');
      if (!cleanNum || cleanNum.length < 4) {
        setActionError(t('vault.cardNumber'));
        return;
      }
      const expM = Math.floor(Number(cardExpMonth));
      const expY = Math.floor(Number(cardExpYear));
      if (!Number.isFinite(expM) || expM < 1 || expM > 12 || !Number.isFinite(expY) || expY < 2000) {
        setActionError(t('vault.cardExpiry'));
        return;
      }
      setActionError('');
      const payload: VaultCardInput = {
        ...(cardEditId ? { id: cardEditId } : {}),
        label: cardLabel.trim() || cardholderName.trim() || `Card •••• ${cleanNum.slice(-4)}`,
        cardholderName: cardholderName.trim(),
        cardNumber: cleanNum,
        expMonth: expM,
        expYear: expY,
        cvc: cardCvc.trim(),
      };
      savingCardRef.current = true;
      try {
        const ctx = vaultAutofillRef.current;
        let saved: VaultCardSummary | null = null;
        if (ctx) {
          saved = await ctx.saveVaultCard(payload);
        } else if (typeof api.vault.saveCard === 'function') {
          saved = await api.vault.saveCard(payload);
          if (mountedRef.current && vaultEpochRef.current === epoch) {
            await refreshCardsAndAddresses();
          }
        }
        if (!saved || !mountedRef.current || vaultEpochRef.current !== epoch) return;
        if (cardEditId) {
          cardRevealSeqRef.current.set(cardEditId, (cardRevealSeqRef.current.get(cardEditId) ?? 0) + 1);
          setRevealedCards((prev) => {
            const next = { ...prev };
            delete next[cardEditId];
            return next;
          });
        }
        closeCardForm();
        showToastRef.current(t('vault.cardSavedToast'), 'success');
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : t('vault.saveEncrypted'));
        }
      } finally {
        savingCardRef.current = false;
      }
    },
    [
      api,
      cardCvc,
      cardEditId,
      cardExpMonth,
      cardExpYear,
      cardLabel,
      cardNumber,
      cardholderName,
      closeCardForm,
      mountedRef,
      refreshCardsAndAddresses,
      setActionError,
      showToastRef,
      tRef,
      vaultAutofillRef,
      vaultEpochRef,
    ]
  );

  const handleDeletePaymentCard = useCallback(
    async (id: string) => {
      if (savingCardRef.current) return;
      const epoch = vaultEpochRef.current;
      setActionError('');
      savingCardRef.current = true;
      try {
        const ctx = vaultAutofillRef.current;
        const ok = ctx
          ? await ctx.deleteVaultCard(id)
          : typeof api.vault.deleteCard === 'function'
            ? await api.vault.deleteCard(id)
            : false;
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        if (!ctx && ok) {
          await refreshCardsAndAddresses();
          if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        }
        if (ok) {
          cardRevealSeqRef.current.set(id, (cardRevealSeqRef.current.get(id) ?? 0) + 1);
          if (cardRevealTimersRef.current[id] !== undefined) {
            window.clearTimeout(cardRevealTimersRef.current[id]);
            delete cardRevealTimersRef.current[id];
          }
          setRevealedCards((prev) => {
            const next = { ...prev };
            delete next[id];
            return next;
          });
          if (cardEditId === id) {
            closeCardForm();
          }
          showToastRef.current(tRef.current('vault.cardDeletedToast'), 'info');
        }
      } catch (err) {
        if (mountedRef.current && vaultEpochRef.current === epoch) {
          setActionError(err instanceof Error ? err.message : tRef.current('common.delete'));
        }
      } finally {
        savingCardRef.current = false;
      }
    },
    [
      api,
      cardEditId,
      closeCardForm,
      mountedRef,
      refreshCardsAndAddresses,
      setActionError,
      showToastRef,
      tRef,
      vaultAutofillRef,
      vaultEpochRef,
    ]
  );

  const toggleRevealPaymentCard = useCallback(
    async (id: string) => {
      if (revealedCardsRef.current[id]) {
        cardRevealSeqRef.current.set(id, (cardRevealSeqRef.current.get(id) ?? 0) + 1);
        if (cardRevealTimersRef.current[id] !== undefined) {
          window.clearTimeout(cardRevealTimersRef.current[id]);
          delete cardRevealTimersRef.current[id];
        }
        setRevealedCards((prev) => {
          const next = { ...prev };
          delete next[id];
          return next;
        });
        return;
      }
      const epoch = vaultEpochRef.current;
      const reqSeq = (cardRevealSeqRef.current.get(id) ?? 0) + 1;
      cardRevealSeqRef.current.set(id, reqSeq);
      setActionError('');
      const full = await getFullVaultCard(id);
      if (
        full &&
        mountedRef.current &&
        vaultEpochRef.current === epoch &&
        cardRevealSeqRef.current.get(id) === reqSeq
      ) {
        setRevealedCards((prev) => ({ ...prev, [id]: full }));
        if (cardRevealTimersRef.current[id] !== undefined) {
          window.clearTimeout(cardRevealTimersRef.current[id]);
        }
        cardRevealTimersRef.current[id] = window.setTimeout(() => {
          delete cardRevealTimersRef.current[id];
          if (
            !mountedRef.current ||
            vaultEpochRef.current !== epoch ||
            cardRevealSeqRef.current.get(id) !== reqSeq
          ) {
            return;
          }
          setRevealedCards((prev) => {
            if (!prev[id]) return prev;
            const next = { ...prev };
            delete next[id];
            return next;
          });
        }, 30_000);
      }
    },
    [getFullVaultCard, mountedRef, revealedCardsRef, setActionError, vaultEpochRef]
  );

  const filteredCards = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return vaultCards;
    return vaultCards.filter(
      (c) =>
        c.label.toLowerCase().includes(q) ||
        c.cardholderName.toLowerCase().includes(q) ||
        c.brand.toLowerCase().includes(q) ||
        c.last4.toLowerCase().includes(q)
    );
  }, [vaultCards, search]);

  const toggleShowCardNumberInput = useCallback(() => {
    setShowCardNumberInput((v) => !v);
  }, []);

  return {
    vaultCards,
    filteredCards,
    revealedCards,
    requireVerifyOnReveal,
    verifyingCardId,
    confirmDeleteCardId,
    setConfirmDeleteCardId,
    showCardForm,
    cardEditId,
    cardLabel,
    setCardLabel,
    cardholderName,
    setCardholderName,
    cardNumber,
    setCardNumber,
    cardExpMonth,
    setCardExpMonth,
    cardExpYear,
    setCardExpYear,
    cardCvc,
    setCardCvc,
    showCardNumberInput,
    toggleShowCardNumberInput,
    getFullVaultCard,
    openNewCardForm,
    openEditCardForm,
    closeCardForm,
    handleSaveCard,
    handleDeletePaymentCard,
    toggleRevealPaymentCard,
    resetCardsState,
  };
}
