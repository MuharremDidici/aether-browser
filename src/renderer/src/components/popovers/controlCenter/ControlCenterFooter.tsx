import React from 'react';
import { Download, History, Maximize2, Moon, Puzzle, Settings, Sun } from 'lucide-react';
import type { ChromeStyleMode } from '@shared/types';
import { tl } from '../../../i18n';
import { Button, ChromeIcon } from '../../ui';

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
  <div className="space-y-1.5">
    <div className="flex flex-nowrap items-center justify-between gap-2">
      <span className="text-caption font-semibold tracking-tight text-chrome-muted whitespace-nowrap shrink-0">
        {t('controlCenter.layoutLabel')}
      </span>
      <div className="inline-flex flex-nowrap items-center p-0.5 rounded-ae-md bg-tonal-surface-high shrink-0">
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
            className={`px-2.5 py-1 rounded-ae-md text-caption font-semibold whitespace-nowrap shrink-0 transition-[background-color,color,transform] active:scale-[0.97] ${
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

    <div
      data-control-center-theme-row="true"
      className="flex flex-nowrap items-center justify-between gap-2"
    >
      <span className="text-caption font-semibold tracking-tight text-chrome-muted whitespace-nowrap shrink-0">
        {t('controlCenter.themeLabel')}
      </span>
      <div className="inline-flex flex-nowrap items-center p-0.5 rounded-ae-md bg-tonal-surface-high shrink-0">
        <button
          type="button"
          aria-pressed={isDarkPolarity}
          onClick={() => onSwitchTheme('dark')}
          className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-caption font-semibold whitespace-nowrap shrink-0 transition-[background-color,color,transform] active:scale-[0.97] ${
            isDarkPolarity
              ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
              : 'text-chrome-secondary hover:text-chrome'
          }`}
        >
          <ChromeIcon icon={Moon} className="w-3 h-3 shrink-0" />
          <span>{t('controlCenter.themeDark')}</span>
        </button>
        <button
          type="button"
          aria-pressed={isLightPolarity}
          onClick={() => onSwitchTheme('light')}
          className={`inline-flex items-center gap-1 px-2 py-1 rounded-ae-md text-caption font-semibold whitespace-nowrap shrink-0 transition-[background-color,color,transform] active:scale-[0.97] ${
            isLightPolarity
              ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
              : 'text-chrome-secondary hover:text-chrome'
          }`}
        >
          <ChromeIcon icon={Sun} className="w-3 h-3 shrink-0" />
          <span>{t('controlCenter.themeLight')}</span>
        </button>
        <button
          type="button"
          aria-pressed={isSystemTheme}
          onClick={() => onSwitchTheme('system')}
          className={`px-2 py-1 rounded-ae-md text-caption font-semibold whitespace-nowrap shrink-0 transition-[background-color,color,transform] active:scale-[0.97] ${
            isSystemTheme
              ? 'bg-tonal-indigo text-tonal-on-indigo shadow-ae-rest'
              : 'text-chrome-secondary hover:text-chrome'
          }`}
        >
          {t('settings.themeSystem')}
        </button>
      </div>
    </div>

    <div data-control-center-zen-row="true" className="flex flex-nowrap items-center">
      <Button
        variant="tonal"
        size="sm"
        active={zenMode}
        aria-pressed={zenMode}
        title={zenShortcut ? `${t('controlCenter.quickZen')} (${zenShortcut})` : t('controlCenter.quickZen')}
        onClick={onToggleZen}
        className={`w-full h-auto justify-between gap-2 px-2.5 py-1 font-semibold whitespace-nowrap shrink-0 shadow-ae-rest ${
          zenMode
            ? 'bg-tonal-indigo text-tonal-on-indigo border-transparent hover:bg-tonal-indigo'
            : 'bg-tonal-tile text-chrome-secondary hover:text-chrome'
        }`}
      >
        <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
          <ChromeIcon icon={Maximize2} className="w-3 h-3 shrink-0" />
          <span>{t('controlCenter.quickZen')}</span>
        </span>
        {zenShortcut && <kbd className="aether-kbd shrink-0 whitespace-nowrap">{zenShortcut}</kbd>}
      </Button>
    </div>

    {onOpenPage && (
      <div className="grid grid-cols-4 gap-1.5 pt-1.5 border-t border-chrome">
        {(
          [
            {
              page: 'history',
              label: t('menu.history'),
              shortcut: historyShortcut,
              icon: History,
            },
            {
              page: 'downloads',
              label: t('menu.downloads'),
              shortcut: downloadsShortcut,
              icon: Download,
            },
            {
              page: 'extensions',
              label: t('extensions.title'),
              shortcut: undefined,
              icon: Puzzle,
            },
            {
              page: 'settings',
              label: t('menu.settings'),
              shortcut: settingsShortcut,
              icon: Settings,
            },
          ] as const
        ).map((item) => (
          <Button
            key={item.page}
            variant="tonal"
            size="sm"
            title={item.shortcut ? `${item.label} (${item.shortcut})` : item.label}
            onClick={() => onOpenPage(item.page)}
            className="h-auto flex-col gap-0.5 px-1.5 py-1.5 bg-tonal-tile hover:bg-tonal-surface text-chrome-secondary hover:text-chrome shadow-ae-rest"
          >
            <ChromeIcon icon={item.icon} className="w-3.5 h-3.5 shrink-0" />
            <span className="w-full text-center text-micro font-medium truncate">
              {item.label}
            </span>
          </Button>
        ))}
      </div>
    )}
  </div>
);
