import React from 'react';
import { Maximize2, Moon, Sun } from 'lucide-react';
import type { ChromeStyleMode } from '@shared/types';
import { tl } from '../../../i18n';

interface ControlCenterFooterProps {
  activeChromeStyle: ChromeStyleMode;
  isDarkPolarity: boolean;
  isLightPolarity: boolean;
  isSystemTheme: boolean;
  zenMode: boolean;
  zenShortcut?: string;
  spatialShortcut?: string;
  onSwitchLayout: (style: ChromeStyleMode) => void;
  onSwitchTheme: (target: 'dark' | 'light' | 'system') => void;
  onToggleZen: () => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const ControlCenterFooter: React.FC<ControlCenterFooterProps> = ({
  activeChromeStyle,
  isDarkPolarity,
  isLightPolarity,
  isSystemTheme,
  zenMode,
  zenShortcut,
  spatialShortcut,
  onSwitchLayout,
  onSwitchTheme,
  onToggleZen,
  t,
}) => (
  <div className="space-y-2">
    <div className="flex items-center justify-between gap-2">
      <span className="text-caption font-semibold tracking-tight text-chrome-muted shrink-0">
        {t('controlCenter.layoutLabel')}
      </span>
      <div className="inline-flex items-center p-0.5 rounded-ae-md bg-tonal-surface-high">
        {(
          [
            { id: 'island', label: tl(t, 'controlCenter.layoutIsland', 'Island') },
            { id: 'spatial', label: tl(t, 'controlCenter.layoutSpatial', 'Spatial') },
            { id: 'classic', label: tl(t, 'controlCenter.layoutClassic', 'Classic') },
          ] as const
        ).map((item) => (
          <button
            key={item.id}
            type="button"
            aria-pressed={activeChromeStyle === item.id}
            title={item.id === 'spatial' && spatialShortcut ? `${item.label} (${spatialShortcut})` : item.label}
            onClick={() => onSwitchLayout(item.id)}
            className={`px-2.5 py-1 rounded-ae-md text-caption font-semibold transition-[background-color,color,transform] active:scale-[0.97] ${
              activeChromeStyle === item.id
                ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
                : 'text-chrome-secondary hover:text-chrome'
            }`}
          >
            {item.label}
          </button>
        ))}
      </div>
    </div>

    <div className="flex flex-wrap items-center justify-between gap-2">
      <span className="text-caption font-semibold tracking-tight text-chrome-muted shrink-0">
        {t('controlCenter.themeLabel')}
      </span>
      <div className="flex flex-wrap items-center justify-end gap-1.5">
        <div className="inline-flex items-center p-0.5 rounded-ae-md bg-tonal-surface-high shrink-0">
          <button
            type="button"
            aria-pressed={isDarkPolarity}
            onClick={() => onSwitchTheme('dark')}
            className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-caption font-semibold transition-[background-color,color,transform] active:scale-[0.97] shrink-0 ${
              isDarkPolarity
                ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
                : 'text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Moon className="w-3 h-3" />
            <span>{t('controlCenter.themeDark')}</span>
          </button>
          <button
            type="button"
            aria-pressed={isLightPolarity}
            onClick={() => onSwitchTheme('light')}
            className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-caption font-semibold transition-[background-color,color,transform] active:scale-[0.97] shrink-0 ${
              isLightPolarity
                ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
                : 'text-chrome-secondary hover:text-chrome'
            }`}
          >
            <Sun className="w-3 h-3" />
            <span>{t('controlCenter.themeLight')}</span>
          </button>
          <button
            type="button"
            aria-pressed={isSystemTheme}
            onClick={() => onSwitchTheme('system')}
            className={`px-2 py-1 rounded-ae-md text-caption font-semibold transition-[background-color,color,transform] active:scale-[0.97] shrink-0 ${
              isSystemTheme
                ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
                : 'text-chrome-secondary hover:text-chrome'
            }`}
          >
            {t('settings.themeSystem')}
          </button>
        </div>
        <button
          type="button"
          aria-pressed={zenMode}
          title={zenShortcut ? `${t('controlCenter.quickZen')} (${zenShortcut})` : t('controlCenter.quickZen')}
          onClick={onToggleZen}
          className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-md text-caption font-semibold transition-[background-color,color,transform] active:scale-[0.97] shrink-0 ${
            zenMode
              ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
              : 'bg-tonal-tile text-chrome-secondary hover:text-chrome shadow-ae-rest'
          }`}
        >
          <Maximize2 className="w-3 h-3" />
          <span>{t('controlCenter.quickZen')}</span>
          {zenShortcut && <kbd className="aether-kbd shrink-0">{zenShortcut}</kbd>}
        </button>
      </div>
    </div>
  </div>
);
