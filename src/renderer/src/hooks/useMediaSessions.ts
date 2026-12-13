import { useCallback, useEffect, useRef, useState } from 'react';
import type { MediaSessionInfo, Tab } from '@shared/types';
import { useApi, useTabsCore } from '../store/useBrowserStore';
import { buildLocalMediaSessions } from '../components/popovers/mediaUtils';

/**
 * Polls active media sessions while its host popover is open,
 * falling back cleanly to the renderer's live tab snapshot.
 */
export function useMediaSessions(isOpen: boolean, pollIntervalMs = 2000) {
  const api = useApi();
  const { tabs } = useTabsCore();

  const [sessions, setSessions] = useState<MediaSessionInfo[]>(() =>
    buildLocalMediaSessions(tabs)
  );
  const tabsRef = useRef<Tab[]>(tabs);
  tabsRef.current = tabs;
  const mountedRef = useRef(true);
  const isOpenRef = useRef(isOpen);
  isOpenRef.current = isOpen;
  const reqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadSessions = useCallback(async () => {
    const seq = ++reqSeqRef.current;
    try {
      const remote = await api.media.list();
      if (!mountedRef.current || !isOpenRef.current || reqSeqRef.current !== seq) return;
      if (Array.isArray(remote)) {
        setSessions(remote);
        return;
      }
    } catch {
      // fall back to live tab snapshot
    }
    if (mountedRef.current && isOpenRef.current && reqSeqRef.current === seq) {
      setSessions(buildLocalMediaSessions(tabsRef.current));
    }
  }, [api]);

  useEffect(() => {
    if (!isOpen) {
      reqSeqRef.current += 1;
      return;
    }
    void loadSessions();
    const timer = window.setInterval(() => {
      void loadSessions();
    }, pollIntervalMs);
    return () => window.clearInterval(timer);
  }, [isOpen, loadSessions, pollIntervalMs]);

  return { sessions, loadSessions };
}
