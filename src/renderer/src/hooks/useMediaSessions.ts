import { use, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { MediaSessionInfo, Tab } from '@shared/types';
import { TabsCoreContext, TabsRefContext, useApi } from '../store/useBrowserStore';
import { buildLocalMediaSessions } from '../utils/media';
import { logIgnoredError } from '../utils/logIgnoredError';
import { useLatestRef } from './useLatestRef';

const EMPTY_TABS: Tab[] = [];

/**
 * Polls active media sessions while its host popover is open,
 * falling back cleanly to the renderer's live tab snapshot.
 */
export function useMediaSessions(isOpen: boolean, pollIntervalMs = 2000) {
  const api = useApi();
  const storeTabsRef = useContext(TabsRefContext);
  const tabs =
    isOpen && !storeTabsRef
      ? (use(TabsCoreContext)?.tabs ?? EMPTY_TABS)
      : (storeTabsRef?.current ?? EMPTY_TABS);

  const [sessions, setSessions] = useState<MediaSessionInfo[]>(() =>
    isOpen ? buildLocalMediaSessions(tabs) : []
  );
  const tabsRef = useRef<Tab[]>(tabs);
  useLayoutEffect(() => {
    tabsRef.current = tabs;
  }, [tabs]);
  const mountedRef = useRef(true);
  const isOpenRef = useLatestRef(isOpen);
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
    } catch (err) {
      logIgnoredError('useMediaSessions.loadSessions', err);
    }
    if (mountedRef.current && isOpenRef.current && reqSeqRef.current === seq) {
      setSessions(buildLocalMediaSessions(storeTabsRef?.current ?? tabsRef.current));
    }
  }, [api, storeTabsRef]);

  useEffect(() => {
    if (!isOpen) {
      reqSeqRef.current += 1;
      return;
    }

    let active = true;
    let timerId: number | null = null;

    const clearTimer = () => {
      if (timerId !== null) {
        window.clearTimeout(timerId);
        timerId = null;
      }
    };

    const scheduleNext = () => {
      clearTimer();
      if (!active || document.hidden) return;
      timerId = window.setTimeout(() => {
        timerId = null;
        if (!active || document.hidden) return;
        void loadSessions().finally(() => {
          scheduleNext();
        });
      }, pollIntervalMs);
    };

    const triggerPoll = () => {
      clearTimer();
      if (!active || document.hidden) return;
      void loadSessions().finally(() => {
        scheduleNext();
      });
    };

    const onVisibilityChange = () => {
      if (document.hidden) {
        clearTimer();
      } else {
        triggerPoll();
      }
    };

    document.addEventListener('visibilitychange', onVisibilityChange);
    triggerPoll();

    return () => {
      active = false;
      clearTimer();
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, [isOpen, loadSessions, pollIntervalMs]);

  return { sessions, loadSessions };
}
