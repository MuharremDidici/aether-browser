import React, { useEffect, useRef, useState } from 'react';
import { Palette, Trash2 } from 'lucide-react';
import type { NtpWidgetConfig } from '@shared/types';
import { useI18n } from '../../../i18n';
import {
  BACKDROPS,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
  type BackdropId,
} from './ntpTypes';

interface NtpCustomizerProps {
  widgets: NtpWidgetConfig;
  backdrop: BackdropId;
  safeWallpaperUrl: string;
  onUpdateWidgets: (patch: Partial<NtpWidgetConfig>) => void;
  onSelectBackdrop: (id: BackdropId) => void;
  onApplyWallpaper: (url: string) => void;
  onClearWallpaper: () => void;
}

export const NtpCustomizer: React.FC<NtpCustomizerProps> = ({
  widgets,
  backdrop,
  safeWallpaperUrl,
  onUpdateWidgets,
  onSelectBackdrop,
  onApplyWallpaper,
  onClearWallpaper,
}) => {
  const { t } = useI18n();
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [wallpaperInput, setWallpaperInput] = useState(widgets.customWallpaperUrl ?? '');
  const [invalidAttempt, setInvalidAttempt] = useState(false);
  const customizerRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setWallpaperInput(widgets.customWallpaperUrl ?? '');
    setInvalidAttempt(false);
  }, [widgets.customWallpaperUrl]);

  useEffect(() => {
    if (!customizeOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        setCustomizeOpen(false);
      }
    };
    const onPointerDown = (e: MouseEvent) => {
      if (customizerRef.current && !customizerRef.current.contains(e.target as Node)) {
        setCustomizeOpen(false);
      }
    };
    window.addEventListener('keydown', onKey);
    document.addEventListener('mousedown', onPointerDown);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.removeEventListener('mousedown', onPointerDown);
    };
  }, [customizeOpen]);

  const trimmedInput = wallpaperInput.trim();
  const previewValidUrl = validateCustomWallpaperUrl(trimmedInput);
  const showInvalid = (invalidAttempt || trimmedInput.length > 0) && trimmedInput.length > 0 && !previewValidUrl;

  const handleSaveWallpaper = (e: React.FormEvent) => {
    e.preventDefault();
    if (!trimmedInput) {
      setInvalidAttempt(false);
      onClearWallpaper();
      return;
    }
    const valid = validateCustomWallpaperUrl(trimmedInput);
    if (!valid) {
      setInvalidAttempt(true);
      return;
    }
    setInvalidAttempt(false);
    onApplyWallpaper(valid);
  };

  return (
    <div ref={customizerRef} className="relative z-20 shrink-0">
      {customizeOpen && (
        <div
          role="dialog"
          aria-label={t('settings.appearance')}
          className="surface-popover absolute bottom-10 right-0 p-3 rounded-2xl bg-chrome-surface border border-chrome space-y-3 w-72 max-w-[calc(100vw-32px)]"
        >
          {/* Widget Toggles */}
          <div className="space-y-1.5">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
              {t('settings.layout')}
            </div>
            {(
              [
                { key: 'showClock', label: t('newtab.showClock') },
                { key: 'showShieldStats', label: t('newtab.adsBlocked') },
                { key: 'showEcoStats', label: t('newtab.ramSaved') },
                { key: 'showSpeedDial', label: t('newtab.quickDials') },
                { key: 'showNotes', label: t('notes.title') },
              ] as Array<{ key: keyof Omit<NtpWidgetConfig, 'customWallpaperUrl'>; label: string }>
            ).map((item) => (
              <label
                key={item.key}
                className="flex items-center justify-between gap-2 px-1.5 py-1 rounded-lg hover:bg-chrome-hover text-[11px] cursor-pointer"
              >
                <span className="truncate">{item.label}</span>
                <input
                  type="checkbox"
                  checked={Boolean(widgets[item.key])}
                  onChange={(e) => onUpdateWidgets({ [item.key]: e.target.checked })}
                  className="accent-[var(--aether-accent)]"
                />
              </label>
            ))}
          </div>

          {/* Ambient Backdrops */}
          <div className="space-y-1 pt-2 border-t border-chrome">
            <div className="text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1">
              {t('settings.theme')}
            </div>
            <div className="flex items-center gap-1.5 px-1 pt-0.5 flex-wrap">
              {BACKDROPS.map((b) => {
                const label = b.labelKey ? t(b.labelKey) : b.label;
                return (
                  <button
                    key={b.id}
                    type="button"
                    title={label}
                    aria-label={label}
                    onClick={() => onSelectBackdrop(b.id)}
                    className={`w-6 h-6 rounded-full border transition-transform ${
                      backdrop === b.id && !safeWallpaperUrl
                        ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-105'
                        : 'border-chrome opacity-80 hover:opacity-100'
                    }`}
                    style={{ backgroundColor: b.swatch }}
                  />
                );
              })}
            </div>
          </div>

          {/* Custom Wallpaper URL */}
          <form onSubmit={handleSaveWallpaper} className="space-y-2 pt-2 border-t border-chrome">
            <label
              htmlFor="ntp-custom-wallpaper-input"
              className="block text-[10px] font-semibold uppercase tracking-wider text-chrome-muted px-1"
            >
              {t('ntp.customWallpaper')}
            </label>
            <input
              id="ntp-custom-wallpaper-input"
              type="text"
              value={wallpaperInput}
              onChange={(e) => {
                setWallpaperInput(e.target.value);
                setInvalidAttempt(false);
              }}
              placeholder={t('ntp.customWallpaperPlaceholder')}
              className="w-full px-2 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[11px] text-chrome outline-none focus:border-accent"
            />
            {showInvalid && (
              <p className="text-[10px] text-[var(--aether-danger-fg)] px-1">
                {t('ntp.customWallpaperInvalid')}
              </p>
            )}
            {previewValidUrl && (
              <div
                className="relative h-14 rounded-xl border border-chrome overflow-hidden flex items-center justify-center"
                style={{
                  backgroundImage: toCssBackgroundImageUrl(previewValidUrl),
                  backgroundSize: 'cover',
                  backgroundPosition: 'center',
                }}
              >
                <div
                  aria-hidden="true"
                  className="absolute inset-0 bg-chrome-bg opacity-65"
                />
                <span className="relative z-10 text-[10px] font-semibold text-chrome">
                  {t('ntp.customWallpaper')}
                </span>
              </div>
            )}
            <div className="flex items-center gap-1.5">
              <button
                type="submit"
                disabled={trimmedInput.length > 0 && !previewValidUrl}
                className="flex-1 px-2.5 py-1 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[11px] font-medium disabled:opacity-40"
              >
                {t('ntp.customWallpaperApply')}
              </button>
              {(safeWallpaperUrl || trimmedInput.length > 0) && (
                <button
                  type="button"
                  onClick={() => {
                    setWallpaperInput('');
                    setInvalidAttempt(false);
                    onClearWallpaper();
                  }}
                  aria-label={t('ntp.customWallpaperClear')}
                  title={t('ntp.customWallpaperClear')}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-medium"
                >
                  <Trash2 className="w-3 h-3" />
                  {t('ntp.customWallpaperClear')}
                </button>
              )}
            </div>
          </form>
        </div>
      )}

      <button
        type="button"
        aria-label={t('settings.appearance')}
        title={t('settings.appearance')}
        onClick={() => setCustomizeOpen((v) => !v)}
        className="surface-specular btn-ghost w-8 h-8 rounded-full bg-chrome-surface border border-chrome flex"
      >
        <Palette className="w-3.5 h-3.5" />
      </button>
    </div>
  );
};
