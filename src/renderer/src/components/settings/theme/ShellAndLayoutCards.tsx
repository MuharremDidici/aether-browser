import React from 'react';
import { Check, Globe } from 'lucide-react';
import type { BrowserSettings, ChromeStyleMode } from '@shared/types';
import { translateCached, type LanguageCode, type LanguageOption } from '../../../i18n';
import { applyMicaBackdrop } from '../../../utils/theme';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface LanguageCardProps {
  compact: boolean;
  lang: LanguageCode;
  languages: readonly LanguageOption[];
  onSelectLang: (code: LanguageCode, nativeName: string) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const LanguageCard: React.FC<LanguageCardProps> = ({
  compact,
  lang,
  languages,
  onSelectLang,
  t,
}) => (
  <SettingCard title={t('settings.languageTitle')}>
    <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
      {languages.map((l) => (
        <button
          key={l.code}
          type="button"
          aria-pressed={lang === l.code}
          onClick={() => onSelectLang(l.code, l.nativeName)}
          className={`flex items-center justify-center gap-1.5 py-2.5 px-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-caption font-medium transition-colors ${
            lang === l.code
              ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome font-semibold'
              : 'text-chrome-secondary hover:bg-tonal-surface hover:text-chrome'
          }`}
        >
          <Globe
            className={`w-3.5 h-3.5 shrink-0 ${lang === l.code ? 'text-[var(--aether-tonal-indigo)]' : ''}`}
          />
          <span className="truncate">{l.nativeName}</span>
        </button>
      ))}
    </div>
  </SettingCard>
);

interface ShellAndLayoutCardsProps {
  compact: boolean;
  settings: BrowserSettings;
  onUpdateSetting: (patch: Partial<BrowserSettings>, onRollback?: () => void) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const ShellAndLayoutCards: React.FC<ShellAndLayoutCardsProps> = ({
  compact,
  settings,
  onUpdateSetting,
  t,
}) => {
  const currentShell: ChromeStyleMode =
    settings.tabLayout === 'vertical'
      ? 'spatial'
      : settings.chromeStyle === 'classic'
        ? 'classic'
        : 'island';

  return (
    <>
      <SettingCard title={t('shell.title')} description={t('shell.desc')}>
        <p className="text-caption text-chrome-muted -mt-2">{t('settings.shellArchitectureHint')}</p>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
          {(
            [
              {
                id: 'island' as ChromeStyleMode,
                title: t('shell.island'),
                desc: t('shell.islandDesc'),
                tabLayout: 'horizontal' as const,
              },
              {
                id: 'spatial' as ChromeStyleMode,
                title: t('shell.spatial'),
                desc: t('shell.spatialDesc'),
                tabLayout: 'vertical' as const,
              },
              {
                id: 'classic' as ChromeStyleMode,
                title: t('shell.classic'),
                desc: t('shell.classicDesc'),
                tabLayout: 'horizontal' as const,
              },
            ] as const
          ).map((opt) => {
            const active = currentShell === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                aria-pressed={active}
                onClick={() => onUpdateSetting({ chromeStyle: opt.id, tabLayout: opt.tabLayout })}
                className={`flex flex-col gap-1.5 p-3.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-chrome'
                    : 'hover:bg-tonal-surface'
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span
                    className={`text-caption font-semibold ${
                      active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                    }`}
                  >
                    {opt.title}
                  </span>
                  {active && (
                    <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)] shrink-0" />
                  )}
                </div>
                <p className="text-caption text-chrome-muted leading-snug">{opt.desc}</p>
              </button>
            );
          })}
        </div>

        <div className="pt-2 border-t border-chrome flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-body font-semibold">{t('shell.framedCanvas')}</div>
            <p className="text-caption text-chrome-muted mt-0.5">{t('shell.framedCanvasDesc')}</p>
          </div>
          <ToggleSwitch
            ariaLabel={t('shell.framedCanvas')}
            checked={settings.framedCanvas ?? true}
            onChange={(v) => onUpdateSetting({ framedCanvas: v })}
          />
        </div>

        <div className="pt-2 border-t border-chrome flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="text-body font-semibold">{t('settings.micaBackdrop')}</div>
            <p className="text-caption text-chrome-muted mt-0.5">{t('settings.micaBackdropDesc')}</p>
          </div>
          <ToggleSwitch
            ariaLabel={t('settings.micaBackdrop')}
            checked={Boolean(settings.micaBackdrop)}
            onChange={(v) => {
              const prevMica = Boolean(settings.micaBackdrop);
              applyMicaBackdrop(v);
              onUpdateSetting({ micaBackdrop: v }, () => {
                applyMicaBackdrop(prevMica);
              });
            }}
          />
        </div>
      </SettingCard>

      <SettingCard title={t('settings.layout')}>
        <div className="divide-y divide-chrome">
          <SettingRow label={t('settings.showBookmarksBar')}>
            <ToggleSwitch
              ariaLabel={t('settings.showBookmarksBar')}
              checked={settings.showBookmarksBar}
              onChange={(v) => onUpdateSetting({ showBookmarksBar: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.compactMode')}>
            <ToggleSwitch
              ariaLabel={t('settings.compactMode')}
              checked={settings.compactMode}
              onChange={(v) => onUpdateSetting({ compactMode: v })}
            />
          </SettingRow>
          <SettingRow label={t('settings.defaultZoom')}>
            <select
              aria-label={t('settings.defaultZoom')}
              value={Number((settings.defaultZoomFactor ?? 1).toFixed(2))}
              onChange={(e) => onUpdateSetting({ defaultZoomFactor: Number(e.target.value) })}
              className="px-2.5 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono tabular-nums"
            >
              {[0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5].map((zf) => (
                <option key={zf} value={zf}>
                  {Math.round(zf * 100)}%
                </option>
              ))}
            </select>
          </SettingRow>
        </div>
      </SettingCard>
    </>
  );
};

export function formatLanguageSavedToast(code: LanguageCode, nativeName: string): string {
  return `${translateCached(code, 'common.language')}: ${nativeName}`;
}
