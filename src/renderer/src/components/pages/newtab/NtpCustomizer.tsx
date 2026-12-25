import React, { useEffect, useRef, useState } from 'react';
import { Check, Image as ImageIcon, Palette, Trash2, Upload, X } from 'lucide-react';
import type { NtpWidgetConfig } from '@shared/types';
import { useI18n } from '../../../i18n';
import { useFocusTrap } from '../../../hooks/useFocusTrap';
import { useModalInert } from '../../../hooks/useModalInert';
import { ToggleSwitch } from '../../ToggleSwitch';
import {
  BACKDROPS,
  MAX_UPLOAD_WALLPAPER_BYTES,
  getBackdropLabel,
  toCssBackgroundImageUrl,
  validateCustomWallpaperUrl,
  type BackdropId,
} from './ntpTypes';

interface NtpCustomizerProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  widgets: NtpWidgetConfig;
  backdrop: BackdropId;
  safeWallpaperUrl: string;
  onUpdateWidgets: (patch: Partial<NtpWidgetConfig>) => void;
  onSelectBackdrop: (id: BackdropId) => void;
  onApplyWallpaper: (url: string) => void;
  onClearWallpaper: () => void;
}

export const NtpCustomizer: React.FC<NtpCustomizerProps> = ({
  open,
  onOpenChange,
  widgets,
  backdrop,
  safeWallpaperUrl,
  onUpdateWidgets,
  onSelectBackdrop,
  onApplyWallpaper,
  onClearWallpaper,
}) => {
  const { t } = useI18n();
  const [wallpaperInput, setWallpaperInput] = useState(widgets.customWallpaperUrl ?? '');
  const [invalidAttempt, setInvalidAttempt] = useState(false);
  const [uploadError, setUploadError] = useState('');
  const overlayRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const activeFileReaderRef = useRef<FileReader | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      activeFileReaderRef.current?.abort();
      activeFileReaderRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (!open && activeFileReaderRef.current) {
      activeFileReaderRef.current.abort();
      activeFileReaderRef.current = null;
    }
  }, [open]);

  useFocusTrap(open, dialogRef, {
    onEscape: () => onOpenChange(false),
    autoFocus: true,
  });
  useModalInert(open, overlayRef);

  useEffect(() => {
    if (!open) return;
    setWallpaperInput(widgets.customWallpaperUrl ?? '');
    setInvalidAttempt(false);
    setUploadError('');
  }, [widgets.customWallpaperUrl, open]);

  if (!open) return null;

  const trimmedInput = wallpaperInput.trim();
  const previewValidUrl = validateCustomWallpaperUrl(trimmedInput);
  const showInvalid =
    (invalidAttempt || trimmedInput.length > 0) && trimmedInput.length > 0 && !previewValidUrl;

  const handleSaveWallpaper = (e: React.FormEvent) => {
    e.preventDefault();
    setUploadError('');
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

  const handleUploadWallpaperFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    setUploadError('');
    if (file.size > MAX_UPLOAD_WALLPAPER_BYTES) {
      setUploadError(t('newtab.fileTooLarge'));
      return;
    }
    activeFileReaderRef.current?.abort();
    const reader = new FileReader();
    activeFileReaderRef.current = reader;
    reader.onload = () => {
      if (activeFileReaderRef.current === reader) {
        activeFileReaderRef.current = null;
      }
      if (!mountedRef.current) return;
      const result = typeof reader.result === 'string' ? reader.result : '';
      const valid = validateCustomWallpaperUrl(result);
      if (!valid) {
        setUploadError(t('ntp.customWallpaperInvalid'));
        return;
      }
      setWallpaperInput(valid);
      setInvalidAttempt(false);
      onApplyWallpaper(valid);
    };
    reader.onerror = () => {
      if (activeFileReaderRef.current === reader) {
        activeFileReaderRef.current = null;
      }
      if (!mountedRef.current) return;
      setUploadError(t('common.actionFailed'));
    };
    reader.onabort = () => {
      if (activeFileReaderRef.current === reader) {
        activeFileReaderRef.current = null;
      }
    };
    reader.readAsDataURL(file);
  };

  return (
    <div ref={overlayRef} className="absolute inset-0 z-popover flex justify-end">
      {/* Backdrop scrim */}
      <div
        aria-hidden="true"
        onClick={() => onOpenChange(false)}
        className="absolute inset-0 bg-chrome-bg/65 transition-opacity"
      />

      {/* Slide-over drawer */}
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-label={t('newtab.customize')}
        className="surface-popover aether-pop-in relative w-[340px] max-w-[92vw] h-full bg-tonal-surface-low flex flex-col overflow-hidden"
      >
        {/* Drawer Header */}
        <div className="flex items-center justify-between gap-2 px-5 py-4 border-b border-[var(--aether-border)] shrink-0">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="w-8 h-8 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
              <Palette className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h2 className="font-display text-subhead font-bold tracking-[-0.02em] text-chrome truncate">
                {t('newtab.customize')}
              </h2>
              <p className="text-micro text-chrome-muted truncate">
                {t('settings.ntpBackdrop')}
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            title={t('common.close')}
            onClick={() => onOpenChange(false)}
            className="btn-ghost w-8 h-8 rounded-ae-lg shrink-0"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Drawer Body */}
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-5">
          {/* Widget Toggles */}
          <section className="space-y-2.5">
            <div className="text-caption font-semibold text-chrome-secondary">
              {t('settings.layout')}
            </div>
            <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest divide-y divide-[var(--aether-border)] overflow-hidden">
              {(
                [
                  { key: 'showClock', label: t('newtab.showClock') },
                  { key: 'showSpeedDial', label: t('newtab.quickDials') },
                  { key: 'showShieldStats', label: t('newtab.adsBlocked') },
                  { key: 'showEcoStats', label: t('newtab.ramSaved') },
                  { key: 'showNotes', label: t('notes.title') },
                ] as Array<{ key: keyof Omit<NtpWidgetConfig, 'customWallpaperUrl'>; label: string }>
              ).map((item) => (
                <div
                  key={item.key}
                  className="flex items-center justify-between gap-3 px-3.5 py-2.5 text-caption"
                >
                  <span className="truncate text-chrome font-medium">{item.label}</span>
                  <ToggleSwitch
                    size="sm"
                    ariaLabel={item.label}
                    checked={Boolean(widgets[item.key])}
                    onChange={(checked) => onUpdateWidgets({ [item.key]: checked })}
                  />
                </div>
              ))}
            </div>
          </section>

          {/* Ambient & Mesh Backdrops */}
          <section className="space-y-2.5">
            <div className="text-caption font-semibold text-chrome-secondary">
              {t('settings.ntpBackdrop')}
            </div>
            <div className="grid grid-cols-2 gap-2.5">
              {BACKDROPS.map((b) => {
                const label = getBackdropLabel(b, t);
                const isSelected = backdrop === b.id && !safeWallpaperUrl;
                return (
                  <button
                    key={b.id}
                    type="button"
                    aria-pressed={isSelected}
                    onClick={() => onSelectBackdrop(b.id)}
                    className={`group relative flex flex-col gap-1.5 p-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors ${
                      isSelected
                        ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                        : 'hover:bg-tonal-surface'
                    }`}
                  >
                    <div
                      className={`w-full h-11 rounded-ae-sm border border-[var(--aether-border)] overflow-hidden bg-tonal-surface ${
                        b.backgroundImage ? '' : b.className
                      }`}
                      style={
                        b.backgroundImage
                          ? { backgroundImage: b.backgroundImage }
                          : b.id === 'minimal'
                            ? undefined
                            : {
                                backgroundImage: `radial-gradient(ellipse 90% 80% at 50% 0%, ${b.swatch}44, transparent 78%)`,
                              }
                      }
                    />
                    <div className="flex items-center justify-between gap-1 px-0.5">
                      <span
                        className={`text-micro truncate ${
                          isSelected ? 'text-tonal-indigo font-semibold' : 'text-chrome font-medium'
                        }`}
                      >
                        {label}
                      </span>
                      {isSelected && <Check className="w-3.5 h-3.5 text-tonal-indigo shrink-0" />}
                    </div>
                  </button>
                );
              })}
            </div>
          </section>

          {/* Custom Wallpaper URL & Local Upload */}
          <form onSubmit={handleSaveWallpaper} className="space-y-2.5 pt-1">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor="ntp-custom-wallpaper-input"
                className="inline-flex items-center gap-1.5 text-caption font-semibold text-chrome-secondary"
              >
                <ImageIcon className="w-3.5 h-3.5 text-tonal-teal" />
                {t('ntp.customWallpaper')}
              </label>
              <input
                ref={fileInputRef}
                type="file"
                aria-label={t('newtab.uploadImage')}
                accept="image/png,image/jpeg,image/webp,image/gif"
                onChange={handleUploadWallpaperFile}
                className="hidden"
              />
              <button
                type="button"
                onClick={() => fileInputRef.current?.click()}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-md bg-tonal-tile hover:bg-tonal-surface shadow-ae-rest text-micro text-chrome font-medium"
              >
                <Upload className="w-3 h-3 text-tonal-indigo" />
                {t('newtab.uploadImage')}
              </button>
            </div>

            <input
              id="ntp-custom-wallpaper-input"
              type="text"
              value={wallpaperInput}
              onChange={(e) => {
                setWallpaperInput(e.target.value);
                setInvalidAttempt(false);
                setUploadError('');
              }}
              placeholder={t('ntp.customWallpaperPlaceholder')}
              className="w-full px-3 py-2 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption text-chrome focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />

            {(showInvalid || uploadError) && (
              <p className="text-micro text-status-danger-fg">
                {uploadError || t('ntp.customWallpaperInvalid')}
              </p>
            )}

            {previewValidUrl && (
              <div
                className="relative h-24 rounded-ae-lg shadow-ae-rest overflow-hidden flex items-center justify-center"
                style={{
                  backgroundImage: toCssBackgroundImageUrl(previewValidUrl),
                  backgroundSize: 'cover',
                  backgroundPosition: 'center',
                }}
              >
                <div aria-hidden="true" className="absolute inset-0 bg-chrome-bg opacity-55" />
                <span className="relative px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest text-micro font-semibold text-chrome">
                  {t('ntp.customWallpaper')}
                </span>
              </div>
            )}

            <div className="flex items-center gap-2 pt-0.5">
              <button
                type="submit"
                disabled={trimmedInput.length > 0 && !previewValidUrl}
                className="flex-1 px-3 py-2 rounded-ae-lg bg-tonal-indigo text-tonal-on-indigo text-caption font-semibold hover:opacity-95 disabled:opacity-40"
              >
                {t('ntp.customWallpaperApply')}
              </button>
              {(safeWallpaperUrl || trimmedInput.length > 0) && (
                <button
                  type="button"
                  onClick={() => {
                    setWallpaperInput('');
                    setInvalidAttempt(false);
                    setUploadError('');
                    onClearWallpaper();
                  }}
                  aria-label={t('ntp.customWallpaperClear')}
                  title={t('ntp.customWallpaperClear')}
                  className="inline-flex items-center gap-1.5 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption font-medium hover:opacity-90"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  {t('ntp.customWallpaperClear')}
                </button>
              )}
            </div>
          </form>
        </div>
      </div>
    </div>
  );
};
