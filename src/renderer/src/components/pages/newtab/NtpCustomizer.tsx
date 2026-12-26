import React, { useEffect, useRef, useState } from 'react';
import { Check, Image as ImageIcon, Palette, Trash2, Upload } from 'lucide-react';
import type { NtpWidgetConfig } from '@shared/types';
import { useI18n } from '../../../i18n';
import { ModalShell } from '../../ModalShell';
import { ToggleSwitch } from '../../ToggleSwitch';
import { Button, ChromeIcon } from '../../ui';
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
    <ModalShell
      isOpen={open}
      onClose={() => onOpenChange(false)}
      ariaLabel={t('newtab.customize')}
      title={t('newtab.customize')}
      subtitle={t('settings.ntpBackdrop')}
      closeLabel={t('common.close')}
      scrim={true}
      overlayClassName="inset-0 !justify-end !items-stretch !p-0"
      maxWidthClassName="max-w-[340px]"
      className="w-[340px] max-w-[92vw] h-full max-h-full rounded-none rounded-s-ae-2xl border-y-0 border-e-0"
      icon={
        <div className="w-8 h-8 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center shrink-0">
          <ChromeIcon icon={Palette} size={16} />
        </div>
      }
    >
      <div className="px-5 py-4 space-y-5">
        {/* Widget Toggles */}
        <section className="space-y-2.5">
          <div className="text-caption font-semibold text-chrome-secondary">
            {t('settings.layout')}
          </div>
          <div className="rounded-ae-lg bg-tonal-tile shadow-ae-rest divide-y divide-chrome overflow-hidden">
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
                  className={`group relative flex flex-col gap-1.5 p-2.5 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-start transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
                    isSelected
                      ? 'ring-2 ring-tonal-indigo'
                      : 'hover:bg-tonal-surface'
                  }`}
                >
                  <div
                    className={`w-full h-11 rounded-ae-sm border border-chrome overflow-hidden bg-tonal-surface ${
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
                    {isSelected && (
                      <ChromeIcon icon={Check} size={14} className="text-tonal-indigo shrink-0" />
                    )}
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
              <ChromeIcon icon={ImageIcon} size={14} className="text-tonal-teal shrink-0" />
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
            <Button
              variant="secondary"
              size="xs"
              onClick={() => fileInputRef.current?.click()}
            >
              <ChromeIcon icon={Upload} size={12} className="text-tonal-indigo shrink-0" />
              {t('newtab.uploadImage')}
            </Button>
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
            <p className="text-caption text-status-danger-fg">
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
              <span className="relative px-2.5 py-1 rounded-ae-md bg-tonal-tile shadow-ae-rest text-caption font-semibold text-chrome">
                {t('ntp.customWallpaper')}
              </span>
            </div>
          )}

          <div className="flex items-center gap-2 pt-0.5">
            <Button
              type="submit"
              variant="primary"
              size="md"
              disabled={trimmedInput.length > 0 && !previewValidUrl}
              className="flex-1"
            >
              {t('ntp.customWallpaperApply')}
            </Button>
            {(safeWallpaperUrl || trimmedInput.length > 0) && (
              <Button
                variant="danger"
                size="md"
                onClick={() => {
                  setWallpaperInput('');
                  setInvalidAttempt(false);
                  setUploadError('');
                  onClearWallpaper();
                }}
                aria-label={t('ntp.customWallpaperClear')}
                title={t('ntp.customWallpaperClear')}
              >
                <ChromeIcon icon={Trash2} size={14} />
                {t('ntp.customWallpaperClear')}
              </Button>
            )}
          </div>
        </form>
      </div>
    </ModalShell>
  );
};
