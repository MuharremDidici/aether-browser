import React from 'react';
import { Download, History, Maximize2, Moon, Puzzle, Settings, Sun } from 'lucide-react';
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
  historyShortcut?: string;
  downloadsShortcut?: string;
  settingsShortcut?: string;
  onSwitchLayout: (style: ChromeStyleMode) => void;
  onSwitchTheme: (target: 'dark' | 'light' | 'system') => void;
  onToggleZen: () => void;
  onOpenPage?: (page: string) => void;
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
  historyShortcut,
  downloadsShortcut,
  settingsShortcut,
  onSwitchLayout,
  onSwitchTheme,
  onToggleZen,
  onOpenPage,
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

    {onOpenPage && (
      <div className="grid grid-cols-4 gap-1.5 pt-2 border-t border-chrome">
        {(
          [
            {
              page: 'history',
              label: t('menu.history'),
              shortcut: historyShortcut,
              icon: <History className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />,
            },
            {
              page: 'downloads',
              label: t('menu.downloads'),
              shortcut: downloadsShortcut,
              icon: <Download className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />,
            },
            {
              page: 'extensions',
              label: t('extensions.title'),
              shortcut: undefined,
              icon: <Puzzle className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />,
            },
            {
              page: 'settings',
              label: t('menu.settings'),
              shortcut: settingsShortcut,
              icon: <Settings className="w-3.5 h-3.5 shrink-0" strokeWidth={1.75} />,
            },
          ] as const
        ).map((item) => (
          <button
            key={item.page}
            type="button"
            title={item.shortcut ? `${item.label} (${item.shortcut})` : item.label}
            onClick={() => onOpenPage(item.page)}
            className="inline-flex flex-col items-center justify-center gap-0.5 px-1.5 py-1.5 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface text-chrome-secondary hover:text-chrome shadow-ae-rest transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          >
            {item.icon}
            <span className="w-full text-center text-micro font-medium truncate">
              {item.label}
            </span>
          </button>
        ))}
      </div>
    )}
  </div>
);
