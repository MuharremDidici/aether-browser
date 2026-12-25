import React, { useCallback, useEffect, useState } from 'react';
import { Globe } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import { isSafeChromeImageSrc } from '../../../utils/format';

export type MediaControlAction = 'play' | 'pause' | 'toggle' | 'mute' | 'unmute' | 'pip';

export const MediaFavicon: React.FC<{ favicon?: string; fallbackClassName?: string }> = ({
  favicon,
  fallbackClassName = 'w-4 h-4 text-tonal-teal shrink-0',
}) => {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [favicon]);

  if (isSafeChromeImageSrc(favicon) && !failed) {
    return (
      <img
        src={favicon}
        alt=""
        onError={() => setFailed(true)}
        className="w-4 h-4 rounded-ae-sm shrink-0 object-contain"
      />
    );
  }
  return <Globe className={fallbackClassName} />;
};

export function useMediaControlAction(
  api: AetherAPI,
  loadSessions: () => Promise<void>,
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void,
  t: (key: string, vars?: Record<string, string | number>) => string
) {
  return useCallback(
    async (tabId: string, action: MediaControlAction, wasPip?: boolean) => {
      try {
        const res = (await api.media.control(tabId, action)) as
          | { ok?: boolean; error?: string }
          | undefined;
        if (res && res.ok === false) {
          showToast(res.error || t('common.actionFailed'), 'error');
          return;
        }
        if (action === 'pip') {
          showToast(wasPip ? t('media.pipExit') : t('media.pipEnter'), 'info');
        }
        await loadSessions();
      } catch (err) {
        showToast(
          err instanceof Error && err.message ? err.message : t('common.actionFailed'),
          'error'
        );
      }
    },
    [api, loadSessions, showToast, t]
  );
}
