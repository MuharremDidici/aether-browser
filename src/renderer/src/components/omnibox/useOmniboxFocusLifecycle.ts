import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { Tab } from '@shared/types';

interface UseOmniboxFocusLifecycleParams {
  api: AetherAPI;
  activeTab: Tab | null;
  omniboxFocusTrigger: number;
  urlSlotRef: React.RefObject<HTMLDivElement | null>;
  inputRef: React.RefObject<HTMLInputElement | null>;
  omniboxContainerRef: React.RefObject<HTMLDivElement | null>;
  isDirtyRef: React.MutableRefObject<boolean>;
  lastSyncedUrlRef: React.MutableRefObject<string>;
  activeTabUrlRef: React.MutableRefObject<string>;
  selectAllOnMouseUpRef: React.MutableRefObject<boolean>;
  suppressNextDropdownRef: React.MutableRefObject<boolean>;
  suppressInlineRef: React.MutableRefObject<boolean>;
  isComposingRef: React.MutableRefObject<boolean>;
  hasManualSelectionRef: React.MutableRefObject<boolean>;
  setInputValue: React.Dispatch<React.SetStateAction<string>>;
  setIsEditing: React.Dispatch<React.SetStateAction<boolean>>;
  setIsComposing: React.Dispatch<React.SetStateAction<boolean>>;
  setHasManualSelection: React.Dispatch<React.SetStateAction<boolean>>;
  setUrlSlotWidth: React.Dispatch<React.SetStateAction<number>>;
  setOmniboxDropdownOpen: (open: boolean) => void;
  setBookmarkPopoverOpen: React.Dispatch<React.SetStateAction<boolean>>;
  setPageActionsOpen: React.Dispatch<React.SetStateAction<boolean>>;
}

export function useOmniboxFocusLifecycle({
  api,
  activeTab,
  omniboxFocusTrigger,
  urlSlotRef,
  inputRef,
  omniboxContainerRef,
  isDirtyRef,
  lastSyncedUrlRef,
  activeTabUrlRef,
  selectAllOnMouseUpRef,
  suppressNextDropdownRef,
  suppressInlineRef,
  isComposingRef,
  hasManualSelectionRef,
  setInputValue,
  setIsEditing,
  setIsComposing,
  setHasManualSelection,
  setUrlSlotWidth,
  setOmniboxDropdownOpen,
  setBookmarkPopoverOpen,
  setPageActionsOpen,
}: UseOmniboxFocusLifecycleParams) {
  const focusRafRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);
  const blurTimerRef = useRef<number | null>(null);
  const prevTabIdRef = useRef<string | null>(null);

  const cancelPendingBlur = useCallback(() => {
    if (blurTimerRef.current !== null) {
      window.clearTimeout(blurTimerRef.current);
      blurTimerRef.current = null;
    }
  }, []);

  const cancelPendingFocus = useCallback(() => {
    if (focusRafRef.current !== null) {
      window.cancelAnimationFrame(focusRafRef.current);
      focusRafRef.current = null;
    }
    if (focusTimerRef.current !== null) {
      window.clearTimeout(focusTimerRef.current);
      focusTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    return api.on.dismissOverlays(() => {
      setBookmarkPopoverOpen(false);
      setPageActionsOpen(false);
      setOmniboxDropdownOpen(false);
      if (!isDirtyRef.current) setIsEditing(false);
    });
  }, [api, isDirtyRef, setBookmarkPopoverOpen, setIsEditing, setOmniboxDropdownOpen, setPageActionsOpen]);

  useEffect(
    () => () => {
      cancelPendingFocus();
      cancelPendingBlur();
    },
    [cancelPendingFocus, cancelPendingBlur]
  );

  const focusInputReliably = useCallback(
    (selectAll = true) => {
      cancelPendingFocus();
      cancelPendingBlur();
      const focusOnce = (allowSelect: boolean) => {
        const el = inputRef.current;
        if (!el) return;
        if (document.activeElement !== el) el.focus();
        if (allowSelect && selectAll && el.value && !isDirtyRef.current) el.select();
      };
      setIsEditing(true);
      focusOnce(true);
      focusRafRef.current = window.requestAnimationFrame(() => {
        focusRafRef.current = null;
        focusOnce(false);
      });
      focusTimerRef.current = window.setTimeout(() => {
        focusTimerRef.current = null;
        focusOnce(false);
      }, 35);
    },
    [cancelPendingFocus, cancelPendingBlur, inputRef, isDirtyRef, setIsEditing]
  );

  useLayoutEffect(() => {
    const el = urlSlotRef.current;
    if (!el || typeof window === 'undefined') return;
    const sync = () => {
      const w = el.clientWidth;
      setUrlSlotWidth((prev) => (prev === w ? prev : w));
    };
    sync();
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(sync) : null;
    ro?.observe(el);
    window.addEventListener('resize', sync);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', sync);
    };
  }, [setUrlSlotWidth, urlSlotRef]);

  useEffect(() => {
    const url = activeTab?.url ?? '';
    const isNewTab = !url || url === 'aether://newtab';
    const tabChanged = (activeTab?.id ?? null) !== prevTabIdRef.current;
    prevTabIdRef.current = activeTab?.id ?? null;

    if (!activeTab) {
      cancelPendingBlur();
      isDirtyRef.current = false;
      lastSyncedUrlRef.current = '';
      setInputValue('');
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      setIsComposing(false);
      setHasManualSelection(false);
      return;
    }
    if (tabChanged) {
      cancelPendingBlur();
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      isComposingRef.current = false;
      hasManualSelectionRef.current = false;
      setIsComposing(false);
      setHasManualSelection(false);
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
      if (isNewTab) {
        suppressNextDropdownRef.current = true;
        setOmniboxDropdownOpen(false);
        focusInputReliably(false);
      } else {
        setOmniboxDropdownOpen(false);
        setIsEditing(false);
      }
      return;
    }
    const inputFocused = document.activeElement === inputRef.current;
    if (!inputFocused && !isDirtyRef.current && url !== lastSyncedUrlRef.current) {
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
    }
  }, [
    activeTab,
    activeTab?.id,
    activeTab?.url,
    cancelPendingBlur,
    focusInputReliably,
    hasManualSelectionRef,
    inputRef,
    isComposingRef,
    isDirtyRef,
    lastSyncedUrlRef,
    setHasManualSelection,
    setInputValue,
    setIsComposing,
    setIsEditing,
    setOmniboxDropdownOpen,
    suppressInlineRef,
    suppressNextDropdownRef,
  ]);

  useEffect(() => {
    if (omniboxFocusTrigger > 0) focusInputReliably(true);
  }, [omniboxFocusTrigger, focusInputReliably]);

  const isInsideOmniboxFocusZone = useCallback(
    (node: Node | null): boolean =>
      Boolean(
        node &&
          (omniboxContainerRef.current?.contains(node) ||
            document.getElementById('aether-omnibox-listbox')?.contains(node) ||
            (node instanceof Element && node.closest('[role="dialog"]')))
      ),
    [omniboxContainerRef]
  );

  const scheduleBlurCheck = useCallback(
    (e?: React.FocusEvent<HTMLElement>) => {
      selectAllOnMouseUpRef.current = false;
      isComposingRef.current = false;
      setIsComposing(false);
      cancelPendingBlur();
      const closeOnBlur = () => {
        setOmniboxDropdownOpen(false);
        const liveValue = inputRef.current?.value ?? '';
        if (!isDirtyRef.current || liveValue.trim() === '') {
          isDirtyRef.current = false;
          suppressInlineRef.current = false;
          const url = activeTabUrlRef.current;
          setInputValue(!url || url === 'aether://newtab' ? '' : url);
          setIsEditing(false);
        }
      };
      const related = e?.relatedTarget as Node | null;
      if (related) {
        if (!isInsideOmniboxFocusZone(related)) closeOnBlur();
        return;
      }
      blurTimerRef.current = window.setTimeout(() => {
        blurTimerRef.current = null;
        const activeEl = document.activeElement;
        if (activeEl !== inputRef.current && !isInsideOmniboxFocusZone(activeEl)) closeOnBlur();
      }, 0);
    },
    [
      activeTabUrlRef,
      cancelPendingBlur,
      inputRef,
      isComposingRef,
      isDirtyRef,
      isInsideOmniboxFocusZone,
      selectAllOnMouseUpRef,
      setInputValue,
      setIsComposing,
      setIsEditing,
      setOmniboxDropdownOpen,
      suppressInlineRef,
    ]
  );

  return { cancelPendingBlur, cancelPendingFocus, focusInputReliably, scheduleBlurCheck };
}
