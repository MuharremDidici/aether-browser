import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import { Check, ChevronDown, Globe, Search, X } from 'lucide-react';
import { useI18n } from '../i18n';
import type { TranslateLanguageOption } from '../i18n/types';
import {
  filterTranslateLanguages,
  getTranslateLanguageInfo,
} from '../utils/translate';

interface TranslateLanguagePickerProps {
  id?: string;
  label: string;
  value: string;
  onChange: (code: string) => void;
  allowAuto?: boolean;
  detectedCode?: string;
  recentLangs?: readonly string[];
  disabled?: boolean;
  compact?: boolean;
}

export const TranslateLanguagePicker: React.FC<TranslateLanguagePickerProps> = ({
  id,
  label,
  value,
  onChange,
  allowAuto = false,
  detectedCode,
  recentLangs = [],
  disabled = false,
  compact = false,
}) => {
  const { t } = useI18n();
  const autoId = useId();
  const listboxId = `${id ?? autoId}-listbox`;
  const searchInputRef = useRef<HTMLInputElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);

  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [activeIndex, setActiveIndex] = useState(0);

  const isAuto = allowAuto && value === 'auto';
  const selectedInfo = useMemo(
    () => (isAuto ? null : getTranslateLanguageInfo(value)),
    [isAuto, value]
  );
  const detectedInfo = useMemo(
    () => (detectedCode ? getTranslateLanguageInfo(detectedCode) : null),
    [detectedCode]
  );

  const filteredLanguages = useMemo(() => filterTranslateLanguages(query), [query]);

  const options = useMemo<Array<{ code: string; info: TranslateLanguageOption | null }>>(() => {
    const list: Array<{ code: string; info: TranslateLanguageOption | null }> = [];
    if (allowAuto) {
      const q = query.trim().toLowerCase();
      if (!q || 'auto'.includes(q) || t('translate.autoDetect').toLowerCase().includes(q)) {
        list.push({ code: 'auto', info: null });
      }
    }
    for (const item of filteredLanguages) {
      list.push({ code: item.code, info: item });
    }
    return list;
  }, [allowAuto, filteredLanguages, query, t]);

  const recentInfos = useMemo(() => {
    if (query.trim() || recentLangs.length === 0) return [];
    const seen = new Set<string>();
    const out: TranslateLanguageOption[] = [];
    for (const code of recentLangs) {
      const info = getTranslateLanguageInfo(code);
      if (info && !seen.has(info.code)) {
        seen.add(info.code);
        out.push(info);
      }
    }
    return out;
  }, [query, recentLangs]);

  useEffect(() => {
    if (!open) {
      setQuery('');
      return;
    }
    const idx = options.findIndex((o) => o.code.toLowerCase() === value.toLowerCase());
    setActiveIndex(idx >= 0 ? idx : 0);
    const raf = window.requestAnimationFrame(() => searchInputRef.current?.focus());
    return () => window.cancelAnimationFrame(raf);
  }, [open]);

  useEffect(() => {
    setActiveIndex((prev) =>
      options.length === 0 ? 0 : Math.min(prev, options.length - 1)
    );
  }, [options.length]);

  useEffect(() => {
    if (!open) return;
    const onOutside = (e: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener('mousedown', onOutside);
    return () => document.removeEventListener('mousedown', onOutside);
  }, [open]);

  const selectCode = (code: string) => {
    onChange(code);
    setOpen(false);
    setQuery('');
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActiveIndex((i) => Math.min(i + 1, Math.max(0, options.length - 1)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActiveIndex((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const picked = options[activeIndex];
      if (picked) selectCode(picked.code);
    }
  };

  const triggerLabel = isAuto
    ? detectedInfo
      ? detectedInfo.nativeName
      : t('translate.autoDetect')
    : selectedInfo?.nativeName ?? value;

  return (
    <div ref={containerRef} className="relative min-w-0 flex-1">
      <button
        id={id}
        type="button"
        disabled={disabled}
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        onClick={() => setOpen((v) => !v)}
        className={`aether-input w-full flex items-center justify-between gap-1.5 text-start disabled:opacity-45 ${
          compact ? 'px-2.5 py-1.5 text-micro' : 'px-2.5 py-2 text-caption'
        }`}
      >
        <span className="flex items-center gap-1.5 min-w-0 flex-1">
          {isAuto && <Globe className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />}
          <span
            dir={
              isAuto
                ? detectedInfo?.rtl
                  ? 'rtl'
                  : 'auto'
                : selectedInfo?.rtl
                  ? 'rtl'
                  : 'ltr'
            }
            className="truncate font-medium text-chrome"
          >
            {triggerLabel}
          </span>
        </span>
        <span className="flex items-center gap-1 shrink-0">
          {!isAuto && selectedInfo && (
            <span className="font-mono text-micro uppercase text-chrome-muted">
              {selectedInfo.code}
            </span>
          )}
          <ChevronDown
            className={`w-3.5 h-3.5 text-chrome-muted transition-transform duration-ae-micro ease-ae-out ${
              open ? 'rotate-180' : ''
            }`}
          />
        </span>
      </button>

      {open && (
        <div
          onKeyDown={handleKeyDown}
          className="mt-1.5 rounded-ae-lg bg-tonal-tile border border-[var(--aether-border-strong)] shadow-ae-raised overflow-hidden"
        >
          <div className="flex items-center gap-1.5 px-2.5 py-1.5 border-b border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)]">
            <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
            <input
              ref={searchInputRef}
              type="text"
              value={query}
              onChange={(e) => {
                setQuery(e.target.value);
                setActiveIndex(0);
              }}
              placeholder={t('translate.searchLanguage')}
              aria-label={t('translate.searchLanguage')}
              className="flex-1 min-w-0 bg-transparent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none"
              autoComplete="off"
              spellCheck={false}
            />
            {query && (
              <button
                type="button"
                aria-label={t('common.clear')}
                onClick={() => {
                  setQuery('');
                  searchInputRef.current?.focus();
                }}
                className="min-w-6 min-h-6 w-6 h-6 inline-flex items-center justify-center rounded-ae-md text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)] transition-colors"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>

          {recentInfos.length > 0 && (
            <div className="px-2 pt-2 pb-1.5 border-b border-[color-mix(in_srgb,var(--aether-border)_60%,transparent)] space-y-1">
              <div className="text-micro font-medium text-chrome-muted px-0.5">
                {t('translate.recentLanguages')}
              </div>
              <div className="flex flex-wrap gap-1">
                {recentInfos.map((info) => {
                  const isSelected = info.code.toLowerCase() === value.toLowerCase();
                  return (
                    <button
                      key={info.code}
                      type="button"
                      onClick={() => selectCode(info.code)}
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-micro font-medium transition-colors ${
                        isSelected
                          ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                          : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome hover:bg-[var(--aether-tonal-surface-high)]'
                      }`}
                    >
                      <span dir={info.rtl ? 'rtl' : 'ltr'}>{info.nativeName}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          <div
            id={listboxId}
            role="listbox"
            aria-label={label}
            className="max-h-44 overflow-y-auto p-1 space-y-0.5"
          >
            {options.length === 0 ? (
              <div className="px-3 py-4 text-center text-micro text-chrome-muted">
                {t('translate.noLanguageMatch')}
              </div>
            ) : (
              options.map((opt, idx) => {
                const isSelected = opt.code.toLowerCase() === value.toLowerCase();
                const isActive = idx === activeIndex;
                return (
                  <button
                    key={opt.code}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    onMouseEnter={() => setActiveIndex(idx)}
                    onClick={() => selectCode(opt.code)}
                    className={`w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-ae-md text-start text-caption transition-colors ${
                      isSelected
                        ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-semibold'
                        : isActive
                          ? 'bg-[var(--aether-tonal-surface-high)] text-chrome'
                          : 'text-chrome hover:bg-[var(--aether-tonal-surface)]'
                    }`}
                  >
                    {opt.info ? (
                      <div className="flex items-center gap-1.5 min-w-0 flex-1">
                        <span
                          dir={opt.info.rtl ? 'rtl' : 'ltr'}
                          className="truncate"
                        >
                          {opt.info.nativeName}
                        </span>
                        {opt.info.englishName.toLowerCase() !== opt.info.nativeName.toLowerCase() && (
                          <span className="truncate text-micro text-chrome-muted font-normal">
                            {opt.info.englishName}
                          </span>
                        )}
                      </div>
                    ) : (
                      <span className="flex items-center gap-1.5 truncate">
                        <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                        <span>{t('translate.autoDetect')}</span>
                      </span>
                    )}
                    <div className="flex items-center gap-1.5 shrink-0">
                      {opt.info && (
                        <span className="font-mono text-micro uppercase text-chrome-muted">
                          {opt.info.code}
                        </span>
                      )}
                      {isSelected && <Check className="w-3.5 h-3.5 shrink-0" />}
                    </div>
                  </button>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
};
