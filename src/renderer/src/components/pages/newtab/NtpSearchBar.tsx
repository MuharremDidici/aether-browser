import React, { useCallback, useEffect, useRef } from 'react';
import { ArrowRight, ChevronDown, Search, X } from 'lucide-react';
import type { OmniboxSuggestion, SearchEngine, Workspace } from '@shared/types';
import { OmniboxSuggestions } from '../../omnibox/OmniboxSuggestions';

interface NtpSearchBarProps {
  isPrivateMode: boolean;
  query: string;
  searchFocused: boolean;
  activeEngine: SearchEngine;
  allSearchEngines: SearchEngine[];
  engineMenuOpen: boolean;
  ntpSuggestions: OmniboxSuggestion[];
  safeSelectedIndex: number;
  activeWorkspaceId: string;
  workspaceMap: Map<string, Workspace>;
  searchPlaceholder: string;
  commandPaletteShortcut: string;
  onQueryChange: (value: string) => void;
  onSearchFocusedChange: (focused: boolean) => void;
  onEngineMenuOpenChange: (open: boolean | ((prev: boolean) => boolean)) => void;
  onSelectEngine: (engineId: string) => void;
  onSelectedIndexChange: (index: number | ((prev: number) => number)) => void;
  onManualSelection: () => void;
  onSubmit: (e: React.FormEvent) => void;
  onExecuteSuggestion: (item: OmniboxSuggestion) => void;
  onOpenCommandPalette: () => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const NtpSearchBar: React.FC<NtpSearchBarProps> = ({
  isPrivateMode,
  query,
  searchFocused,
  activeEngine,
  allSearchEngines,
  engineMenuOpen,
  ntpSuggestions,
  safeSelectedIndex,
  activeWorkspaceId,
  workspaceMap,
  searchPlaceholder,
  commandPaletteShortcut,
  onQueryChange,
  onSearchFocusedChange,
  onEngineMenuOpenChange,
  onSelectEngine,
  onSelectedIndexChange,
  onManualSelection,
  onSubmit,
  onExecuteSuggestion,
  onOpenCommandPalette,
  t,
}) => {
  const searchBlurTimerRef = useRef<number | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const enginePickerRef = useRef<HTMLDivElement>(null);
  const engineTriggerRef = useRef<HTMLButtonElement>(null);
  const engineMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!engineMenuOpen) return;
    const menuEl = engineMenuRef.current;
    const selectedItem = menuEl?.querySelector<HTMLButtonElement>(
      '[role="menuitemradio"][aria-checked="true"]:not(:disabled)'
    );
    const firstItem =
      selectedItem ??
      menuEl?.querySelector<HTMLButtonElement>('[role="menuitemradio"]:not(:disabled)');
    firstItem?.focus();
    const onPointerDown = (e: MouseEvent) => {
      if (enginePickerRef.current && !enginePickerRef.current.contains(e.target as Node)) {
        onEngineMenuOpenChange(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onEngineMenuOpenChange(false);
        engineTriggerRef.current?.focus();
      }
    };
    document.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      document.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [engineMenuOpen, onEngineMenuOpenChange]);

  const handleEngineMenuKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        onEngineMenuOpenChange(false);
        engineTriggerRef.current?.focus();
        return;
      }
      const items = Array.from(
        e.currentTarget.querySelectorAll<HTMLButtonElement>(
          '[role="menuitemradio"]:not(:disabled)'
        )
      );
      if (items.length === 0) return;
      const currentIndex = items.indexOf(document.activeElement as HTMLButtonElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        items[currentIndex >= 0 ? (currentIndex + 1) % items.length : 0]?.focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        items[
          currentIndex >= 0 ? (currentIndex - 1 + items.length) % items.length : items.length - 1
        ]?.focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        items[0]?.focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        items[items.length - 1]?.focus();
      }
    },
    [onEngineMenuOpenChange]
  );

  useEffect(() => {
    return () => {
      if (searchBlurTimerRef.current !== null) {
        window.clearTimeout(searchBlurTimerRef.current);
      }
    };
  }, []);

  const showSuggestions = searchFocused && query.trim().length > 0 && ntpSuggestions.length > 0;
  const activeDescendantId =
    showSuggestions && ntpSuggestions[safeSelectedIndex]
      ? `aether-omnibox-opt-${safeSelectedIndex}`
      : undefined;

  return (
    <div className={isPrivateMode ? 'max-w-xl mx-auto' : 'w-full'}>
      <form onSubmit={onSubmit} className="relative">
        <div
          className={`aether-glass-capsule flex items-center gap-2.5 h-[46px] px-4 rounded-ae-pill border transition-[border-color,box-shadow,background-color] ${
            isPrivateMode
              ? 'border-status-private-border focus-within:border-status-private-fg focus-within:ring-2 focus-within:ring-[var(--aether-accent-ring)]'
              : 'border-transparent focus-within:border-accent focus-within:ring-2 focus-within:ring-[var(--aether-accent-soft)]'
          }`}
        >
          <div ref={enginePickerRef} className="relative shrink-0">
            <button
              ref={engineTriggerRef}
              type="button"
              aria-label={`${t('settings.defaultSearch')}: ${activeEngine.name}`}
              aria-haspopup="menu"
              aria-expanded={engineMenuOpen}
              title={`${t('settings.defaultSearch')}: ${activeEngine.name}`}
              onClick={() => onEngineMenuOpenChange((v) => !v)}
              className="inline-flex items-center gap-1 h-7 px-2 rounded-ae-md text-caption font-medium text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
            >
              <Search className="w-3.5 h-3.5 shrink-0" />
              <ChevronDown className="w-3 h-3 opacity-70 shrink-0" />
            </button>

            {engineMenuOpen && (
              <div
                ref={engineMenuRef}
                role="menu"
                aria-label={t('settings.defaultSearch')}
                onKeyDown={handleEngineMenuKeyDown}
                className="surface-popover aether-pop-in absolute start-0 top-9 z-popover w-44 rounded-ae-md bg-chrome-elevated border border-chrome-strong py-1 text-caption"
              >
                {allSearchEngines.map((eng) => {
                  const selected = eng.id === activeEngine.id;
                  return (
                    <button
                      key={eng.id}
                      type="button"
                      role="menuitemradio"
                      aria-checked={selected}
                      onClick={() => {
                        onSelectEngine(eng.id);
                        onEngineMenuOpenChange(false);
                        searchInputRef.current?.focus();
                      }}
                      className={`w-full flex items-center justify-between px-3 py-1.5 text-start transition-colors ${
                        selected
                          ? 'bg-accent-soft text-accent font-semibold'
                          : 'text-chrome hover:bg-chrome-hover'
                      }`}
                    >
                      <span className="truncate">{eng.name}</span>
                      <span className="text-micro font-mono text-chrome-muted">
                        !{eng.keyword}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <input
            ref={searchInputRef}
            type="text"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={showSuggestions}
            aria-controls="aether-omnibox-listbox"
            aria-activedescendant={activeDescendantId}
            value={query}
            aria-label={searchPlaceholder}
            onChange={(e) => {
              onQueryChange(e.target.value);
              onSearchFocusedChange(true);
            }}
            onFocus={() => {
              if (searchBlurTimerRef.current !== null) {
                window.clearTimeout(searchBlurTimerRef.current);
                searchBlurTimerRef.current = null;
              }
              onSearchFocusedChange(true);
            }}
            onBlur={() => {
              if (searchBlurTimerRef.current !== null) {
                window.clearTimeout(searchBlurTimerRef.current);
              }
              searchBlurTimerRef.current = window.setTimeout(() => {
                searchBlurTimerRef.current = null;
                onSearchFocusedChange(false);
              }, 140);
            }}
            onKeyDown={(e) => {
              const count = ntpSuggestions.length;
              if (e.key === 'ArrowDown' && count > 0) {
                e.preventDefault();
                onManualSelection();
                onSelectedIndexChange((i) => Math.min(i + 1, count - 1));
              } else if (e.key === 'ArrowUp' && count > 0) {
                e.preventDefault();
                onManualSelection();
                onSelectedIndexChange((i) => Math.max(i - 1, 0));
              } else if (e.key === 'Escape') {
                if (showSuggestions) {
                  e.preventDefault();
                  e.stopPropagation();
                }
                onSearchFocusedChange(false);
              }
            }}
            placeholder={searchPlaceholder}
            className="flex-1 min-w-0 bg-transparent text-body text-chrome focus-visible:outline-none placeholder:text-chrome-muted"
          />

          {query.length > 0 && (
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={() => onQueryChange('')}
              className="btn-ghost w-7 h-7 shrink-0"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}

          {query.trim().length > 0 ? (
            <button
              type="submit"
              aria-label={t('common.go')}
              title={t('common.go')}
              className="inline-flex items-center justify-center w-7 h-7 rounded-ae-md bg-accent text-accent-fg hover:opacity-90 active:scale-95 transition-[opacity,transform] shrink-0"
            >
              <ArrowRight className="w-3.5 h-3.5 rtl:rotate-180" />
            </button>
          ) : (
            <button
              type="button"
              onClick={onOpenCommandPalette}
              title={`${t('menu.commandPalette')} (${commandPaletteShortcut})`}
              className="hidden sm:inline-flex items-center aether-kbd hover:text-chrome hover:border-chrome-strong transition-colors shrink-0"
            >
              {commandPaletteShortcut}
            </button>
          )}
        </div>

        {showSuggestions && (
          <OmniboxSuggestions
            topClassName="top-[52px]"
            suggestions={ntpSuggestions}
            selectedIndex={safeSelectedIndex}
            inputValue={query}
            activeWorkspaceId={activeWorkspaceId}
            workspaceMap={workspaceMap}
            onSelect={onExecuteSuggestion}
            onHover={(idx) => {
              onManualSelection();
              onSelectedIndexChange(idx);
            }}
          />
        )}
      </form>
    </div>
  );
};
