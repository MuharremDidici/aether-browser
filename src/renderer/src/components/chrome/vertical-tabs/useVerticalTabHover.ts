import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { Tab } from '@shared/types';
import { useLatestRef } from '../../../hooks/useLatestRef';

export interface VerticalHoverInfo {
  tabId: string;
  rect: DOMRect;
}

interface UseVerticalTabHoverOptions {
  listRef: React.RefObject<HTMLDivElement | null>;
  suppressed: boolean;
  lastDragEndedAtRef: React.RefObject<number> | null;
  isDraggingRef: React.RefObject<boolean>;
}

export function useVerticalTabHover({
  listRef,
  suppressed,
  lastDragEndedAtRef,
  isDraggingRef,
}: UseVerticalTabHoverOptions) {
  const [hoverInfo, setHoverInfo] = useState<VerticalHoverInfo | null>(null);
  const hoverTimerRef = useRef<number | null>(null);
  const lastHoverClosedAtRef = useRef<number>(0);
  const suppressedRef = useLatestRef(suppressed);

  const clearHoverTimer = useCallback(() => {
    if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
  }, []);

  useEffect(() => () => clearHoverTimer(), [clearHoverTimer]);

  useEffect(() => {
    const onBlur = () => {
      clearHoverTimer();
      setHoverInfo(null);
    };
    window.addEventListener('blur', onBlur);
    return () => window.removeEventListener('blur', onBlur);
  }, [clearHoverTimer]);

  useEffect(() => {
    if (suppressed) {
      clearHoverTimer();
      setHoverInfo(null);
    }
  }, [suppressed, clearHoverTimer]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const onScroll = () => {
      clearHoverTimer();
      setHoverInfo(null);
    };
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => container.removeEventListener('scroll', onScroll);
  }, [listRef, clearHoverTimer]);

  const handleHoverStart = useCallback(
    (tab: Tab, rect: DOMRect) => {
      if (
        isDraggingRef.current ||
        suppressedRef.current ||
        Date.now() - (lastDragEndedAtRef?.current ?? 0) < 250
      ) {
        return;
      }
      clearHoverTimer();
      const recentSwitch = Date.now() - lastHoverClosedAtRef.current < 160;
      if (recentSwitch) {
        setHoverInfo({ tabId: tab.id, rect });
        return;
      }
      hoverTimerRef.current = window.setTimeout(() => {
        hoverTimerRef.current = null;
        setHoverInfo({ tabId: tab.id, rect });
      }, 300);
    },
    [isDraggingRef, lastDragEndedAtRef, clearHoverTimer]
  );

  const handleHoverEnd = useCallback(
    (tabId: string) => {
      clearHoverTimer();
      setHoverInfo((prev) => {
        if (prev && prev.tabId === tabId) {
          lastHoverClosedAtRef.current = Date.now();
          return null;
        }
        return prev;
      });
    },
    [clearHoverTimer]
  );

  return { hoverInfo, handleHoverStart, handleHoverEnd };
}
