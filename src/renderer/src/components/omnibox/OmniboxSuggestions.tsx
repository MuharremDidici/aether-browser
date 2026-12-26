import React, { useEffect, useState } from 'react';
import {
  Bookmark as BookmarkIcon,
  Bot,
  Calculator,
  Clock,
  Copy,
  Globe,
  Search,
  Zap,
} from 'lucide-react';
import type { OmniboxSuggestion, Workspace } from '@shared/types';
import { useI18n } from '../../i18n';
import { getGroupColorHex, normalizeHexColor } from '../../utils/theme';
import { isSafeChromeImageSrc } from '../../utils/format';
import { getLocalizedWorkspaceName } from '../TabItem';
import { formatDisplaySubtitle, getHighlightSegments } from './omniboxUtils';

interface OmniboxSuggestionsProps {
  suggestions: OmniboxSuggestion[];
  selectedIndex: number;
  inputValue: string;
  activeWorkspaceId: string;
  workspaceMap: Map<string, Workspace>;
  onSelect: (item: OmniboxSuggestion) => void;
  onHover: (index: number) => void;
  positionClassName?: string;
  topClassName?: string;
  panelClassName?: string;
  style?: React.CSSProperties;
}

function renderHighlightedText(text: string, rawQuery: string): React.ReactNode {
  const segments = getHighlightSegments(text, rawQuery);
  if (segments.length === 1 && !segments[0]?.highlighted) {
    return text;
  }
  return segments.map((seg, i) =>
    seg.highlighted ? (
      <strong key={i} className="font-semibold text-chrome">
        {seg.text}
      </strong>
    ) : (
      seg.text
    )
  );
}

function renderSuggestionIcon(type: OmniboxSuggestion['type']): React.ReactNode {
  switch (type) {
    case 'ai':
      return <Bot className="w-4 h-4 text-accent" strokeWidth={1.75} />;
    case 'calculator':
      return <Calculator className="w-4 h-4 text-[var(--aether-success-fg)]" strokeWidth={1.75} />;
    case 'bang':
      return <Zap className="w-4 h-4 text-[var(--aether-warning-fg)]" strokeWidth={1.75} />;
    case 'tab':
      return <Globe className="w-4 h-4 text-accent" strokeWidth={1.75} />;
    case 'url':
      return <Globe className="w-4 h-4 text-accent" strokeWidth={1.75} />;
    case 'bookmark':
      return <BookmarkIcon className="w-4 h-4 text-[var(--aether-warning-fg)]" strokeWidth={1.75} />;
    case 'history':
      return <Clock className="w-4 h-4 text-chrome-muted" strokeWidth={1.75} />;
    default:
      return <Search className="w-4 h-4 text-chrome-muted" strokeWidth={1.75} />;
  }
}

const SuggestionIcon: React.FC<{ item: OmniboxSuggestion }> = ({ item }) => {
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
  }, [item.favicon]);

  const supportsFavicon =
    item.type === 'history' ||
    item.type === 'bookmark' ||
    item.type === 'url' ||
    item.type === 'tab';

  if (isSafeChromeImageSrc(item.favicon) && supportsFavicon && !failed) {
    return (
      <img
        src={item.favicon}
        alt=""
        className="w-4 h-4 rounded-ae-sm object-contain"
        onError={() => setFailed(true)}
      />
    );
  }
  return <>{renderSuggestionIcon(item.type)}</>;
};

export const OmniboxSuggestions: React.FC<OmniboxSuggestionsProps> = ({
  suggestions,
  selectedIndex,
  inputValue,
  activeWorkspaceId,
  workspaceMap,
  onSelect,
  onHover,
  positionClassName = 'absolute',
  topClassName = 'top-[calc(100%+6px)]',
  panelClassName = 'inset-x-0',
  style,
}) => {
  const { t } = useI18n();

  return (
    <div
      id="aether-omnibox-listbox"
      role="listbox"
      aria-label={t('omnibox.suggestionsAria')}
      data-aether-cutout="true"
      data-cutout-interactive="true"
      style={style}
      onMouseDown={(e) => {
        // Keep focus on the Omnibox input when interacting with the suggestions scrollbar
        if (e.button === 0) e.preventDefault();
      }}
      className={`app-no-drag surface-popover aether-glass-popover aether-pop-in ${positionClassName} ${panelClassName} ${topClassName} z-omnibox min-w-[min(460px,calc(100vw-24px))] overflow-hidden rounded-ae-2xl bg-tonal-surface-low border border-tonal-surface-high`}
    >
      <div className="max-h-[50vh] overflow-y-auto p-1.5 space-y-0.5">
        {suggestions.map((item, idx) => {
          const ws =
            item.workspaceId &&
            item.workspaceId !== activeWorkspaceId &&
            item.type !== 'search' &&
            item.type !== 'calculator' &&
            item.type !== 'bang' &&
            item.type !== 'ai'
              ? workspaceMap.get(item.workspaceId)
              : undefined;
          const wsColor = ws
            ? normalizeHexColor(ws.accentOverride) ?? getGroupColorHex(ws.color)
            : undefined;

          return (
            <button
              id={`aether-omnibox-opt-${idx}`}
              key={`${item.type}-${item.url}-${idx}`}
              type="button"
              role="option"
              aria-selected={idx === selectedIndex}
              onMouseDown={(e) => {
                if (e.button !== 0) return;
                e.preventDefault();
                onSelect(item);
              }}
              onMouseEnter={() => onHover(idx)}
              className={`w-full flex items-center gap-2.5 px-2.5 py-2 rounded-ae-xl text-start transition-colors ${
                idx === selectedIndex
                  ? 'bg-tonal-tile shadow-ae-rest ring-1 ring-[color-mix(in_srgb,var(--aether-tonal-indigo)_20%,transparent)] text-chrome'
                  : 'hover:bg-tonal-surface-high text-chrome'
              }`}
            >
              <span className="shrink-0 w-4 h-4 flex items-center justify-center">
                <SuggestionIcon item={item} />
              </span>

              <div className="flex-1 min-w-0">
                <div className="text-body text-chrome truncate leading-snug">
                  {renderHighlightedText(item.title, inputValue)}
                </div>
                {item.subtitle && (
                  <div className="font-mono text-micro text-chrome-muted truncate">
                    {renderHighlightedText(formatDisplaySubtitle(item.subtitle), inputValue)}
                  </div>
                )}
              </div>

              {ws && wsColor && (
                <span className="flex items-center gap-1 text-micro px-2 py-0.5 rounded-full bg-tonal-surface text-chrome-muted shrink-0">
                  <span
                    className="w-1.5 h-1.5 rounded-full shrink-0"
                    style={{ backgroundColor: wsColor }}
                  />
                  {getLocalizedWorkspaceName(ws, t)}
                </span>
              )}

              {item.type === 'calculator' && (
                <span className="flex items-center gap-1 text-micro px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft font-medium shrink-0">
                  <Copy className="w-3 h-3" strokeWidth={1.75} /> {t('omnibox.copy')}
                </span>
              )}

              {item.type === 'tab' && (
                <span className="text-micro px-2 py-0.5 rounded-full bg-tonal-teal-soft text-tonal-on-teal-soft font-medium shrink-0">
                  {t('omnibox.switchTab')}
                </span>
              )}

              {item.type === 'bang' && (
                <span className="text-micro font-mono tabular-nums px-1.5 py-0.5 rounded-ae-md bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] shrink-0">
                  {item.subtitle}
                </span>
              )}
            </button>
          );
        })}
      </div>

      <div className="flex items-center justify-between gap-3 px-3 py-1.5 border-t border-tonal-surface-high bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] text-micro font-mono text-chrome-muted select-none">
        <div className="flex items-center gap-3 min-w-0 truncate">
          <span className="inline-flex items-center gap-1">
            <kbd className="aether-kbd">↑↓</kbd>
          </span>
          <span className="inline-flex items-center gap-1">
            <kbd className="aether-kbd">Enter</kbd>
            <span>{t('common.open')}</span>
          </span>
          <span className="hidden sm:inline-flex items-center gap-1">
            <kbd className="aether-kbd">Alt+Enter</kbd>
            <span>{t('tabs.newTab')}</span>
          </span>
        </div>
        <span className="inline-flex items-center gap-1 shrink-0">
          <kbd className="aether-kbd">Esc</kbd>
          <span>{t('common.close')}</span>
        </span>
      </div>
    </div>
  );
};
