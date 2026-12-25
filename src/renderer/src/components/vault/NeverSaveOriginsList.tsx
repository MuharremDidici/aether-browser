import React from 'react';
import { KeyRound, X } from 'lucide-react';
import { useI18n } from '../../i18n';
import { clearNeverSaveOrigins, removeNeverSaveOrigin } from './vaultUtils';

interface NeverSaveOriginsListProps {
  origins: string[];
  showHeader?: boolean;
  showIcon?: boolean;
  showEmpty?: boolean;
  showCount?: boolean;
  onCleared?: () => void;
  onRemoved?: (origin: string) => void;
  className?: string;
}

export const NeverSaveOriginsList: React.FC<NeverSaveOriginsListProps> = ({
  origins,
  showHeader = true,
  showIcon = false,
  showEmpty = true,
  showCount = true,
  onCleared,
  onRemoved,
  className = '',
}) => {
  const { t } = useI18n();

  if (origins.length === 0 && !showEmpty) {
    return null;
  }

  return (
    <div className={className}>
      {showHeader && (
        <div className="flex items-center justify-between gap-2 mb-2.5">
          <div className="space-y-0.5 min-w-0">
            <div className="text-body font-semibold text-chrome">
              {t('vault.neverSaveTitle')}
              {showCount ? ` (${origins.length})` : ''}
            </div>
            <p className="text-caption text-chrome-muted">{t('vault.neverSaveDesc')}</p>
          </div>
          {origins.length > 0 && (
            <button
              type="button"
              onClick={() => {
                clearNeverSaveOrigins();
                onCleared?.();
              }}
              className="text-caption font-medium text-status-danger-fg hover:underline shrink-0"
            >
              {t('common.clear')}
            </button>
          )}
        </div>
      )}

      {origins.length === 0 ? (
        <p className="text-caption text-chrome-muted">{t('vault.neverSaveEmpty')}</p>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          {origins.map((originItem) => (
            <span
              key={originItem}
              className="inline-flex items-center gap-1.5 ps-2.5 pe-1 py-0.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption font-mono"
            >
              {showIcon && <KeyRound className="w-3 h-3 text-chrome-muted shrink-0" />}
              <span dir="ltr" className="truncate max-w-[240px] [unicode-bidi:isolate]" title={originItem}>
                {originItem}
              </span>
              <button
                type="button"
                aria-label={`${t('vault.neverSaveRemove')}: ${originItem}`}
                title={t('vault.neverSaveRemove')}
                onClick={() => {
                  removeNeverSaveOrigin(originItem);
                  onRemoved?.(originItem);
                }}
                className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-status-danger-fg hover:bg-status-danger-bg shrink-0"
              >
                <X className="w-3 h-3" />
              </button>
            </span>
          ))}
        </div>
      )}
    </div>
  );
};
