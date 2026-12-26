import React, { useEffect, useState } from 'react';
import { useApi, useWindowState } from '../../store/useBrowserStore';
import { fireAndForgetIpc } from '../../utils/ipcHelpers';
import { useI18n } from '../../i18n';

export interface WindowControlsProps {
  buttonClassName?: string;
  className?: string;
  iconColorClassName?: string;
}

/**
 * Shared native Windows 11 caption controls (Minimize, Maximize/Restore, Close)
 * with crisp 1.15px SVG glyphs and uniform 46px hit targets across all shell styles.
 */
export const WindowControls: React.FC<WindowControlsProps> = React.memo(
  ({
    buttonClassName = 'w-[46px] h-full rounded-none',
    className = 'h-full',
    iconColorClassName = 'text-chrome-secondary',
  }) => {
    const api = useApi();
    const { windowState } = useWindowState();
    const { t } = useI18n();
    const [maxButtonState, setMaxButtonState] = useState<{ hovered: boolean; pressed: boolean }>({
      hovered: false,
      pressed: false,
    });

    useEffect(() => {
      if (typeof api.on?.maxButtonHover !== 'function') return;
      return api.on.maxButtonHover((payload) => {
        const hovered = Boolean(payload?.hovered);
        const pressed = Boolean(payload?.pressed);
        setMaxButtonState((prev) =>
          prev.hovered === hovered && prev.pressed === pressed ? prev : { hovered, pressed }
        );
      });
    }, [api]);

    return (
      <div className={`app-no-drag relative flex items-center shrink-0 ${className}`}>
        <button
          type="button"
          aria-label={t('titlebar.minimize')}
          title={t('titlebar.minimize')}
          onClick={() =>
            fireAndForgetIpc(api.window.minimize(), { label: 'WindowControls.minimize' })
          }
          className={`flex items-center justify-center ${buttonClassName} ${iconColorClassName} hover:text-chrome hover:bg-chrome-hover active:bg-tonal-surface-highest transition-colors duration-ae-instant ease-ae-out`}
        >
          <svg
            aria-hidden="true"
            width="10"
            height="10"
            viewBox="0 0 10 10"
            fill="none"
            className="w-[10px] h-[10px]"
          >
            <path d="M0 5.5H10" stroke="currentColor" strokeWidth="1.25" />
          </svg>
        </button>
        <button
          type="button"
          data-aether-max-button="true"
          data-native-hovered={maxButtonState.hovered ? 'true' : undefined}
          data-native-pressed={maxButtonState.pressed ? 'true' : undefined}
          aria-label={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          title={windowState.isMaximized ? t('titlebar.restore') : t('titlebar.maximize')}
          onClick={() =>
            fireAndForgetIpc(api.window.toggleMaximize(), {
              label: 'WindowControls.toggleMaximize',
            })
          }
          className={`flex items-center justify-center ${buttonClassName} ${
            maxButtonState.pressed
              ? 'text-chrome bg-tonal-surface-highest'
              : maxButtonState.hovered
                ? 'text-chrome bg-chrome-hover'
                : iconColorClassName
          } hover:text-chrome hover:bg-chrome-hover active:bg-tonal-surface-highest transition-colors duration-ae-instant ease-ae-out`}
        >
          {windowState.isMaximized ? (
            <svg
              aria-hidden="true"
              width="10"
              height="10"
              viewBox="0 0 10 10"
              fill="none"
              className="w-[10px] h-[10px]"
            >
              <rect
                x="0.5"
                y="2.5"
                width="7"
                height="7"
                rx="1"
                stroke="currentColor"
                strokeWidth="1.25"
              />
              <path
                d="M2.5 2.5V1.5C2.5 0.947715 2.94772 0.5 3.5 0.5H8.5C9.05228 0.5 9.5 0.947715 9.5 1.5V6.5C9.5 7.05228 9.05228 7.5 8.5 7.5H7.5"
                stroke="currentColor"
                strokeWidth="1.25"
              />
            </svg>
          ) : (
            <svg
              aria-hidden="true"
              width="10"
              height="10"
              viewBox="0 0 10 10"
              fill="none"
              className="w-[10px] h-[10px]"
            >
              <rect
                x="0.5"
                y="0.5"
                width="9"
                height="9"
                rx="1"
                stroke="currentColor"
                strokeWidth="1.25"
              />
            </svg>
          )}
        </button>
        <button
          type="button"
          aria-label={t('common.close')}
          title={t('common.close')}
          onClick={() => fireAndForgetIpc(api.window.close(), { label: 'WindowControls.close' })}
          className={`flex items-center justify-center ${buttonClassName} ${iconColorClassName} hover:text-white hover:bg-[#C42B1C] active:bg-[#B22216] transition-colors duration-ae-instant ease-ae-out`}
        >
          <svg
            aria-hidden="true"
            width="10"
            height="10"
            viewBox="0 0 10 10"
            fill="none"
            className="w-[10px] h-[10px]"
          >
            <path
              d="M0.75 0.75L9.25 9.25M9.25 0.75L0.75 9.25"
              stroke="currentColor"
              strokeWidth="1.25"
              strokeLinecap="round"
            />
          </svg>
        </button>
      </div>
    );
  }
);

WindowControls.displayName = 'WindowControls';
