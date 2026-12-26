import React from 'react';
import { DIAL_COLORS } from './ntpTypes';

interface QuickDialFormProps {
  mode: 'add' | 'edit';
  title: string;
  url: string;
  color: string;
  error: string;
  onTitleChange: (val: string) => void;
  onUrlChange: (val: string) => void;
  onColorChange: (hex: string) => void;
  onSubmit: (e: React.FormEvent) => void;
  onCancel: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const QuickDialForm: React.FC<QuickDialFormProps> = ({
  mode,
  title,
  url,
  color,
  error,
  onTitleChange,
  onUrlChange,
  onColorChange,
  onSubmit,
  onCancel,
  t,
}) => (
  <form
    noValidate
    onSubmit={onSubmit}
    className="p-3.5 rounded-ae-lg bg-chrome-surface border border-chrome-strong space-y-3"
  >
    <div className="flex flex-wrap sm:flex-nowrap items-center gap-2">
      {mode === 'edit' && (
        <span className="text-caption font-semibold text-accent px-1 shrink-0 whitespace-nowrap">
          {t('newtab.editShortcut')}
        </span>
      )}
      <input
        autoFocus
        required
        aria-label={t('newtab.siteNamePlaceholder')}
        value={title}
        onChange={(e) => onTitleChange(e.target.value)}
        placeholder={t('newtab.siteNamePlaceholder')}
        className={`aether-input flex-1 ${mode === 'edit' ? 'min-w-[100px]' : 'min-w-[110px]'}`}
      />
      <input
        required
        aria-label={t('common.urlLabel')}
        value={url}
        onChange={(e) => onUrlChange(e.target.value)}
        placeholder="https://example.com"
        className={`aether-input flex-[1.4] ${mode === 'edit' ? 'min-w-[130px]' : 'min-w-[140px]'}`}
      />
      <div className="flex items-center gap-1.5 shrink-0 ms-auto">
        <button type="submit" className="aether-btn-primary whitespace-nowrap">
          {mode === 'edit' ? t('common.save') : t('newtab.pin')}
        </button>
        <button
          type="button"
          onClick={onCancel}
          className="aether-btn-secondary whitespace-nowrap"
        >
          {t('common.cancel')}
        </button>
      </div>
    </div>
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="flex items-center gap-1.5">
        <span className="text-caption text-chrome-muted">{t('newtab.colorLabel')}:</span>
        {DIAL_COLORS.map((hex) => (
          <button
            key={hex}
            type="button"
            aria-label={`${t('newtab.colorLabel')} ${hex}`}
            aria-pressed={color === hex}
            onClick={() => onColorChange(hex)}
            className={`w-4 h-4 rounded-ae-pill border transition-transform ${
              color === hex
                ? 'ring-2 ring-offset-1 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-110 border-transparent'
                : 'border-chrome opacity-80 hover:opacity-100'
            }`}
            style={{ backgroundColor: hex }}
          />
        ))}
      </div>
      {error && <span className="text-caption text-status-danger-fg">{error}</span>}
    </div>
  </form>
);
