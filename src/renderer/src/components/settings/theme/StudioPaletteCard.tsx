import React from 'react';
import { Sliders } from 'lucide-react';
import type { StudioPaletteConfig, ThemeMode } from '@shared/types';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard } from '../SettingsPrimitives';

interface StudioPaletteTokensPreview {
  accentHex: string;
  wcagRatio: number;
}

interface StudioPaletteCardProps {
  compact: boolean;
  theme: ThemeMode;
  studioPalette: StudioPaletteConfig;
  studioTokens: StudioPaletteTokensPreview;
  grainIntensity: number;
  getPolarityLabel: (polarity: 'light' | 'dark' | 'system') => string;
  onUpdateStudioPalette: (patch: Partial<StudioPaletteConfig>, immediate?: boolean) => void;
  onChangeTheme: (theme: ThemeMode) => void;
  onGrainIntensityChange: (intensity: number) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const StudioPaletteCard: React.FC<StudioPaletteCardProps> = ({
  compact,
  theme,
  studioPalette,
  studioTokens,
  grainIntensity,
  getPolarityLabel,
  onUpdateStudioPalette,
  onChangeTheme,
  onGrainIntensityChange,
  t,
}) => (
  <SettingCard
    title={t('studio.title')}
    headerAction={
      <div className="flex items-center gap-2">
        <span
          className="w-4 h-4 rounded-full border border-[var(--aether-border)] shrink-0"
          style={{ backgroundColor: studioTokens.accentHex }}
          title={studioTokens.accentHex}
        />
        <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono tabular-nums">
          {t('studio.contrastPass', { ratio: studioTokens.wcagRatio.toFixed(1) })}
        </span>
      </div>
    }
  >
    <div className="space-y-3">
      <div className="flex items-center justify-between gap-4">
        <div className="flex items-center gap-2 min-w-0">
          <Sliders className="w-4 h-4 text-[var(--aether-tonal-indigo)] shrink-0" />
          <span className="text-body font-semibold text-chrome">
            {t('studio.customOklch')}
          </span>
        </div>
        <ToggleSwitch
          ariaLabel={t('studio.customOklch')}
          checked={Boolean(studioPalette.customOklch)}
          onChange={(v) => onUpdateStudioPalette({ customOklch: v }, true)}
        />
      </div>

      <div
        role="slider"
        tabIndex={0}
        aria-label={t('studio.title')}
        aria-valuemin={0}
        aria-valuemax={360}
        aria-valuenow={Math.round(studioPalette.hue)}
        aria-valuetext={`${t('studio.hue')} ${Math.round(studioPalette.hue)}°, ${t('studio.chroma')} ${studioPalette.chroma.toFixed(2)}`}
        onClick={(e) => {
          const rect = e.currentTarget.getBoundingClientRect();
          if (rect.width <= 0 || rect.height <= 0) return;
          const xRatio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
          const yRatio = Math.max(0, Math.min(1, 1 - (e.clientY - rect.top) / rect.height));
          onUpdateStudioPalette({
            customOklch: true,
            hue: Math.round(xRatio * 360),
            chroma: Number((yRatio * 0.32).toFixed(2)),
          });
        }}
        onKeyDown={(e) => {
          const hueStep = e.shiftKey ? 15 : 5;
          const chromaStep = e.shiftKey ? 0.04 : 0.01;
          // Spectrum gradient runs strictly left-to-right even in RTL locales.
          if (e.key === 'ArrowRight') {
            e.preventDefault();
            onUpdateStudioPalette({
              customOklch: true,
              hue: (Math.round(studioPalette.hue) + hueStep + 360) % 360,
            });
          } else if (e.key === 'ArrowLeft') {
            e.preventDefault();
            onUpdateStudioPalette({
              customOklch: true,
              hue: (Math.round(studioPalette.hue) - hueStep + 360) % 360,
            });
          } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            onUpdateStudioPalette({
              customOklch: true,
              chroma: Number(Math.min(0.32, studioPalette.chroma + chromaStep).toFixed(2)),
            });
          } else if (e.key === 'ArrowDown') {
            e.preventDefault();
            onUpdateStudioPalette({
              customOklch: true,
              chroma: Number(Math.max(0, studioPalette.chroma - chromaStep).toFixed(2)),
            });
          } else if (e.key === 'Home') {
            e.preventDefault();
            onUpdateStudioPalette({ customOklch: true, hue: 0 });
          } else if (e.key === 'End') {
            e.preventDefault();
            onUpdateStudioPalette({ customOklch: true, hue: 360 });
          }
        }}
        className="relative h-24 w-full rounded-ae-lg cursor-crosshair overflow-hidden border border-[var(--aether-border)] shadow-ae-rest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        style={{
          background:
            'linear-gradient(to top, rgba(128,128,128,0.85), transparent), linear-gradient(to right, #ef4444, #f59e0b, #10b981, #06b6d4, #6366f1, #ec4899, #ef4444)',
        }}
      >
        <span
          aria-hidden="true"
          className="absolute w-3.5 h-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow"
          style={{
            left: `${Math.max(0, Math.min(100, (studioPalette.hue / 360) * 100))}%`,
            top: `${Math.max(0, Math.min(100, (1 - studioPalette.chroma / 0.32) * 100))}%`,
            backgroundColor: studioTokens.accentHex,
          }}
        />
      </div>

      <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
        <label className="block space-y-1">
          <div className="flex items-center justify-between text-micro text-chrome-secondary">
            <span>{t('studio.hue')}</span>
            <span className="font-mono tabular-nums">{Math.round(studioPalette.hue)}°</span>
          </div>
          <input
            type="range"
            min={0}
            max={360}
            step={1}
            aria-label={t('studio.hue')}
            value={studioPalette.hue}
            onChange={(e) =>
              onUpdateStudioPalette({ customOklch: true, hue: Number(e.target.value) })
            }
            className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
          />
        </label>

        <label className="block space-y-1">
          <div className="flex items-center justify-between text-micro text-chrome-secondary">
            <span>{t('studio.chroma')}</span>
            <span className="font-mono tabular-nums">{studioPalette.chroma.toFixed(2)}</span>
          </div>
          <input
            type="range"
            min={0}
            max={0.32}
            step={0.01}
            aria-label={t('studio.chroma')}
            value={studioPalette.chroma}
            onChange={(e) =>
              onUpdateStudioPalette({ customOklch: true, chroma: Number(e.target.value) })
            }
            className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
          />
        </label>

        <label className="block space-y-1">
          <div className="flex items-center justify-between text-micro text-chrome-secondary">
            <span>{t('studio.luminance')}</span>
            <span className="font-mono tabular-nums">{studioPalette.luminance.toFixed(2)}</span>
          </div>
          <input
            type="range"
            min={0.25}
            max={0.85}
            step={0.01}
            aria-label={t('studio.luminance')}
            value={studioPalette.luminance}
            onChange={(e) =>
              onUpdateStudioPalette({ customOklch: true, luminance: Number(e.target.value) })
            }
            className="w-full accent-[var(--aether-accent)] h-1.5 cursor-pointer"
          />
        </label>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-[var(--aether-border)]">
        <div className="flex items-center gap-1.5">
          {(['dark', 'light', 'system'] as const).map((pol) => (
            <button
              key={pol}
              type="button"
              aria-pressed={theme === pol}
              onClick={() => onChangeTheme(pol)}
              className={`px-2.5 py-1 rounded-ae-md text-micro font-medium transition-colors ${
                theme === pol
                  ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                  : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary'
              }`}
            >
              {getPolarityLabel(pol)}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-1.5">
          <span className="text-micro text-chrome-muted">{t('studio.wcagLevel')}:</span>
          {(['AA', 'AAA'] as const).map((lvl) => (
            <button
              key={lvl}
              type="button"
              aria-pressed={studioPalette.wcagLevel === lvl}
              onClick={() => onUpdateStudioPalette({ wcagLevel: lvl }, true)}
              className={`px-2.5 py-1 rounded-ae-md text-micro font-mono font-semibold transition-colors ${
                studioPalette.wcagLevel === lvl
                  ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                  : 'bg-tonal-tile text-chrome-secondary'
              }`}
            >
              {lvl}
            </button>
          ))}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-[var(--aether-border)]">
        <div className="flex items-center gap-2">
          <ToggleSwitch
            size="sm"
            ariaLabel={t('studio.microGrain')}
            checked={Boolean(studioPalette.microGrain)}
            onChange={(v) => {
              const nextIntensity = v ? Math.max(20, grainIntensity || 35) : 0;
              onGrainIntensityChange(nextIntensity);
              onUpdateStudioPalette({ microGrain: v, grainIntensity: nextIntensity }, true);
            }}
          />
          <span className="text-caption font-medium text-chrome">{t('studio.microGrain')}</span>
        </div>
        <label className="flex items-center gap-2 text-micro text-chrome-muted">
          <span>{t('mods.grain')}</span>
          <input
            type="range"
            min={0}
            max={100}
            step={5}
            aria-label={t('mods.grainIntensity')}
            value={studioPalette.microGrain ? Math.max(5, grainIntensity || 35) : 0}
            onChange={(e) => {
              const val = Number(e.target.value);
              onGrainIntensityChange(val);
              if (typeof document !== 'undefined') {
                document.documentElement.style.setProperty(
                  '--aether-grain-opacity',
                  (val / 1000).toFixed(3)
                );
              }
              onUpdateStudioPalette({ microGrain: val > 0, grainIntensity: val });
            }}
            className="w-24 accent-[var(--aether-accent)] h-1.5 cursor-pointer"
          />
          <span className="font-mono tabular-nums w-8 text-end">
            {studioPalette.microGrain ? `${Math.max(5, grainIntensity || 35)}%` : '0%'}
          </span>
        </label>
      </div>
    </div>
  </SettingCard>
);
