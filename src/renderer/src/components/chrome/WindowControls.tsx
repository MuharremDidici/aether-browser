import React from 'react';
import { Copy, Minus, Square, X } from 'lucide-react';
import { useApi, useWindowState } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';

export interface WindowControlsProps {
  buttonClassName?: string;
  className?: string;
  iconColorClassName?: string;
}

/**
 * Shared native-style Windows caption controls (Minimize, Maximize/Restore, Close).
 */
export const WindowControls: React.FC<WindowControlsProps> = React.memo(
  ({
    buttonClassName = 'w-11 h-full',
    className = 'ml-0.5 h-full',
    iconColorClassName = 'text-chrome-secondary',
  }) => {
    const api = useApi();
    const { windowState } = useWindowState();
    const { t } = useI18n();

    return (
      <div className={`app-no-drag relative z-10 flex items-center shrink-0 ${className}`}>
        <button
          type="button"
          aria-label={t('titlebar.minimize')}
          title={t('titlebar.minimize')}
          onClick={() => void api.window.minimize()}
          className={`flex items-center justify-center ${buttonClassName} ${iconColorClassName} hover:text-chrome hover:bg-chrome-hover active:bg-chrome-elevated transition-colors`}
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          data-aether-max-button="true"
          aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          onClick={() => void api.window.toggleMaximize()}
          className={`flex items-center justify-center ${buttonClassName} ${iconColorClassName} hover:text-chrome hover:bg-chrome-hover active:bg-chrome-elevated transition-colors`}
        >
          {windowState.isMaximized ? (
            <Copy className="w-3 h-3" />
          ) : (
            <Square className="w-3 h-3" />
          )}
        </button>
        <button
          type="button"
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={() => void api.window.close()}
          className={`flex items-center justify-center ${buttonClassName} ${iconColorClassName} hover:text-white hover:bg-rose-600 active:bg-rose-700 transition-colors`}
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    );
  }
);

WindowControls.displayName = 'WindowControls';
