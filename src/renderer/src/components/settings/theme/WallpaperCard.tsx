import React, { useEffect, useRef } from 'react';
import { Image as ImageIcon, Trash2, Upload } from 'lucide-react';
import type { BrowserSettings, NtpWidgetConfig } from '@shared/types';
import {
  BACKDROPS,
  MAX_UPLOAD_WALLPAPER_BYTES,
  getBackdropLabel,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
} from '../../pages/newtab/ntpTypes';
import { ToggleSwitch } from '../../ToggleSwitch';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface WallpaperCardProps {
  compact: boolean;
  highContrast: boolean;
  newTabPage: BrowserSettings['newTabPage'];
  ntpWidgets: NtpWidgetConfig;
  ntpBackdrop: string;
  wallpaperInput: string;
  wallpaperInvalidAttempt: boolean;
  wallpaperUploadError: string;
  onWallpaperInputChange: (value: string) => void;
  onWallpaperInvalidAttemptChange: (invalid: boolean) => void;
  onWallpaperUploadErrorChange: (error: string) => void;
  onSelectBackdrop: (id: string) => void;
  onUpdateNtpWidgets: (patch: Partial<NtpWidgetConfig>) => Promise<void>;
  onUpdateSetting: (patch: Partial<BrowserSettings>) => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WallpaperCard: React.FC<WallpaperCardProps> = ({
  compact,
  highContrast,
  newTabPage,
  ntpWidgets,
  ntpBackdrop,
  wallpaperInput,
  wallpaperInvalidAttempt,
  wallpaperUploadError,
  onWallpaperInputChange,
  onWallpaperInvalidAttemptChange,
  onWallpaperUploadErrorChange,
  onSelectBackdrop,
  onUpdateNtpWidgets,
  onUpdateSetting,
  t,
}) => {
  const wallpaperFileRef = useRef<HTMLInputElement>(null);
  const activeFileReaderRef = useRef<FileReader | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (activeFileReaderRef.current) {
        activeFileReaderRef.current.abort();
        activeFileReaderRef.current = null;
      }
    };
  }, []);

  const trimmed = wallpaperInput.trim();
  const validPreview = validateCustomWallpaperUrl(trimmed);
  const savedWallpaper = validateCustomWallpaperUrl(ntpWidgets.customWallpaperUrl);
  const showInvalid =
    (wallpaperInvalidAttempt || trimmed.length > 0) && trimmed.length > 0 && !validPreview;

  const handleApplyWallpaper = (e: React.FormEvent) => {
    e.preventDefault();
    if (!trimmed) {
      onWallpaperInvalidAttemptChange(false);
      onUpdateSetting({
        newTabPage: newTabPage === 'custom' ? 'aether' : newTabPage,
        ntpWidgets: { ...ntpWidgets, customWallpaperUrl: '' },
      });
      return;
    }
    if (!validPreview) {
      onWallpaperInvalidAttemptChange(true);
      return;
    }
    onWallpaperInvalidAttemptChange(false);
    onUpdateSetting({
      newTabPage: 'custom',
      ntpWidgets: { ...ntpWidgets, customWallpaperUrl: validPreview },
    });
  };

  const handleUploadWallpaperFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    onWallpaperUploadErrorChange('');
    if (file.size > MAX_UPLOAD_WALLPAPER_BYTES) {
      onWallpaperUploadErrorChange(t('newtab.fileTooLarge'));
      return;
    }
    if (activeFileReaderRef.current) {
      activeFileReaderRef.current.abort();
    }
    const reader = new FileReader();
    activeFileReaderRef.current = reader;
    reader.onload = () => {
      if (!mountedRef.current || activeFileReaderRef.current !== reader) return;
      activeFileReaderRef.current = null;
      const result = typeof reader.result === 'string' ? reader.result : '';
      const valid = validateCustomWallpaperUrl(result);
      if (!valid) {
        onWallpaperUploadErrorChange(t('ntp.customWallpaperInvalid'));
        return;
      }
      onWallpaperInputChange(valid);
      onWallpaperInvalidAttemptChange(false);
      onUpdateSetting({
        newTabPage: 'custom',
        ntpWidgets: { ...ntpWidgets, customWallpaperUrl: valid },
      });
    };
    reader.onerror = () => {
      if (!mountedRef.current || activeFileReaderRef.current !== reader) return;
      activeFileReaderRef.current = null;
      onWallpaperUploadErrorChange(t('common.actionFailed'));
    };
    reader.onabort = () => {
      if (activeFileReaderRef.current === reader) {
        activeFileReaderRef.current = null;
      }
    };
    reader.readAsDataURL(file);
  };

  return (
    <SettingCard title={t('tabs.newTab')}>
      <div className="space-y-2.5 pb-3 border-b border-[var(--aether-border)]">
        <div className="text-[12px] font-medium text-chrome-muted">
          {t('settings.ntpBackdrop')}
        </div>
        <div className={`grid gap-2.5 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
          {BACKDROPS.map((opt) => {
            const label = getBackdropLabel(opt, t);
            const active = ntpBackdrop === opt.id && !savedWallpaper;
            return (
              <button
                key={opt.id}
                type="button"
                aria-pressed={active}
                onClick={() => onSelectBackdrop(opt.id)}
                className={`flex flex-col items-center gap-1.5 p-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] transition-colors ${
                  active
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-indigo)] font-semibold'
                    : 'hover:bg-[var(--aether-tonal-surface)] text-chrome-muted'
                }`}
              >
                <span
                  className="w-5 h-5 rounded-full border border-chrome"
                  style={{ backgroundColor: opt.swatch }}
                />
                <span className="truncate max-w-full">{label}</span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="divide-y divide-[var(--aether-border)]">
        <SettingRow label={t('newtab.quickDials')}>
          <ToggleSwitch
            ariaLabel={t('newtab.quickDials')}
            checked={ntpWidgets.showSpeedDial}
            onChange={(v) => void onUpdateNtpWidgets({ showSpeedDial: v })}
          />
        </SettingRow>
        <SettingRow label={t('newtab.showClock')}>
          <ToggleSwitch
            ariaLabel={t('newtab.showClock')}
            checked={ntpWidgets.showClock}
            onChange={(v) => void onUpdateNtpWidgets({ showClock: v })}
          />
        </SettingRow>
        <SettingRow label={t('newtab.activeEco')}>
          <ToggleSwitch
            ariaLabel={t('newtab.activeEco')}
            checked={ntpWidgets.showEcoStats}
            onChange={(v) => void onUpdateNtpWidgets({ showEcoStats: v })}
          />
        </SettingRow>
        <SettingRow label={t('newtab.adsBlocked')}>
          <ToggleSwitch
            ariaLabel={t('newtab.adsBlocked')}
            checked={ntpWidgets.showShieldStats}
            onChange={(v) => void onUpdateNtpWidgets({ showShieldStats: v })}
          />
        </SettingRow>
        <SettingRow label={t('notes.title')}>
          <ToggleSwitch
            ariaLabel={t('notes.title')}
            checked={ntpWidgets.showNotes}
            onChange={(v) => void onUpdateNtpWidgets({ showNotes: v })}
          />
        </SettingRow>
      </div>

      <form
        onSubmit={handleApplyWallpaper}
        className="pt-3 border-t border-[var(--aether-border)] space-y-2.5"
      >
        <div className="flex items-center justify-between gap-2 flex-wrap">
          <label
            htmlFor="settings-ntp-wallpaper-input"
            className="inline-flex items-center gap-1.5 text-[12px] font-medium text-chrome"
          >
            <ImageIcon className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
            {t('ntp.customWallpaper')}
          </label>
          <div className="flex items-center gap-1.5">
            <input
              ref={wallpaperFileRef}
              type="file"
              aria-label={t('newtab.uploadImage')}
              accept="image/png,image/jpeg,image/webp,image/gif"
              onChange={handleUploadWallpaperFile}
              className="hidden"
            />
            <button
              type="button"
              onClick={() => wallpaperFileRef.current?.click()}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11px] font-medium text-chrome"
            >
              <Upload className="w-3 h-3 text-[var(--aether-tonal-indigo)]" />
              {t('newtab.uploadImage')}
            </button>
            {(savedWallpaper || trimmed.length > 0) && (
              <button
                type="button"
                onClick={() => {
                  onWallpaperInputChange('');
                  onWallpaperInvalidAttemptChange(false);
                  onWallpaperUploadErrorChange('');
                  onUpdateSetting({
                    newTabPage: newTabPage === 'custom' ? 'aether' : newTabPage,
                    ntpWidgets: { ...ntpWidgets, customWallpaperUrl: '' },
                  });
                }}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-lg bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-medium hover:opacity-90"
              >
                <Trash2 className="w-3 h-3" />
                {t('ntp.customWallpaperClear')}
              </button>
            )}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <input
            id="settings-ntp-wallpaper-input"
            type="text"
            value={wallpaperInput}
            onChange={(e) => {
              onWallpaperInputChange(e.target.value);
              onWallpaperInvalidAttemptChange(false);
              onWallpaperUploadErrorChange('');
            }}
            placeholder={t('ntp.customWallpaperPlaceholder')}
            className="flex-1 min-w-0 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
          />
          <button
            type="submit"
            disabled={trimmed.length > 0 && !validPreview}
            className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-40 shrink-0"
          >
            {t('ntp.customWallpaperApply')}
          </button>
        </div>

        {(showInvalid || wallpaperUploadError) && (
          <p className="text-[11px] text-[var(--aether-danger-fg)]">
            {wallpaperUploadError || t('ntp.customWallpaperInvalid')}
          </p>
        )}

        {validPreview && (
          <div
            className="relative h-20 rounded-r-lg shadow-[var(--aether-shadow-rest)] overflow-hidden flex items-center justify-center"
            style={{
              backgroundImage: toCssBackgroundImageUrl(validPreview),
              backgroundSize: 'cover',
              backgroundPosition: 'center',
              backgroundRepeat: 'no-repeat',
            }}
          >
            <div
              aria-hidden="true"
              className="absolute inset-0 bg-chrome-bg"
              style={{ opacity: highContrast ? 0.85 : 0.65 }}
            />
            <span className="relative z-10 text-[11px] font-semibold text-chrome">
              {t('ntp.customWallpaper')}
            </span>
          </div>
        )}
      </form>
    </SettingCard>
  );
};
