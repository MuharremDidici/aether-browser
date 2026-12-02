import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Bookmark as BookmarkIcon,
  BookOpen,
  Calculator,
  Clock,
  Copy,
  Globe,
  KeyRound,
  Languages,
  Lock,
  Minus,
  Plus,
  QrCode,
  Search,
  Shield,
  ShieldOff,
  Sparkles,
  Star,
  Zap,
} from 'lucide-react';
import {
  BANG_DEFINITIONS,
  MAX_ZOOM_FACTOR,
  MIN_ZOOM_FACTOR,
  SEARCH_ENGINES,
  TAB_GROUP_COLORS,
} from '@shared/constants';
import type { OmniboxSuggestion } from '@shared/types';
import {
  useOverlay,
  useSettings,
  useShieldStats,
  useTabs,
  useToast,
} from '../store/useBrowserStore';
import { isBoostActive } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { evaluateSafeMath, fuzzyMatch } from '../utils/format';

function splitUrlForDisplay(url: string): { protocol: string; host: string; rest: string } | null {
  if (!url || url.startsWith('aether://')) return null;
  try {
    const parsed = new URL(url);
    const protocol = `${parsed.protocol}//`;
    const host = parsed.host;
    const rest = `${parsed.pathname === '/' && !parsed.search && !parsed.hash ? '' : parsed.pathname}${parsed.search}${parsed.hash}`;
    return { protocol, host, rest };
  } catch {
    return null;
  }
}

function normalizeUrlKey(raw: string): string {
  try {
    const u = new URL(raw);
    u.hash = '';
    let s = u.toString();
    if (u.pathname === '/' && !u.search && s.endsWith('/')) {
      s = s.slice(0, -1);
    }
    return s.toLowerCase();
  } catch {
    return raw.trim().replace(/\/+$/, '').toLowerCase();
  }
}

function extractCleanHost(raw: string): string {
  try {
    const host = new URL(raw).hostname.toLowerCase();
    return host.replace(/^(www\.|m\.|mobile\.)/, '');
  } catch {
    return '';
  }
}

function formatDisplaySubtitle(raw: string): string {
  if (!/^https?:\/\//i.test(raw)) return raw;
  try {
    const u = new URL(raw);
    const rest = `${u.pathname === '/' && !u.search && !u.hash ? '' : u.pathname}${u.search}${u.hash}`;
    return `${u.host}${rest}`;
  } catch {
    return raw.replace(/^https?:\/\//i, '');
  }
}

function isTransientAuthUrl(raw: string): boolean {
  try {
    const u = new URL(raw);
    const h = u.hostname.toLowerCase();
    const p = u.pathname.toLowerCase();
    if (
      h === 'gds.google.com' ||
      h === 'consent.google.com' ||
      h === 'consent.youtube.com' ||
      h === 'accounts.youtube.com'
    ) {
      return true;
    }
    if (h.startsWith('accounts.google.') && /(setsid|checkcookie|servicelogin|oauth|signin)/i.test(p)) {
      return true;
    }
    return /(accounts\/setsid|action_handle_signin|oauth2?\/(authorize|callback))/i.test(
      `${p}${u.search}`
    );
  } catch {
    return false;
  }
}

function renderHighlighted(text: string, rawQuery: string): React.ReactNode {
  const tokens = rawQuery
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter((t) => t.length >= 2 && !t.startsWith('!') && !t.startsWith('@'));
  if (tokens.length === 0 || !text) return text;
  const escaped = tokens.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const regex = new RegExp(`(${escaped.join('|')})`, 'gi');
  const parts = text.split(regex);
  if (parts.length <= 1) return text;
  const tokenSet = new Set(tokens);
  return parts.map((part, i) =>
    tokenSet.has(part.toLowerCase()) ? (
      <strong key={i} className="font-semibold text-chrome">
        {part}
      </strong>
    ) : (
      part
    )
  );
}

const ShieldOmniboxButton: React.FC<{ blockedOnPage: number }> = ({ blockedOnPage }) => {
  const { settings } = useSettings();
  const { shieldStats } = useShieldStats();
  const { activePopover, setActivePopover } = useOverlay();
  const { t } = useI18n();

  return (
    <button
      type="button"
      aria-label={t('shield.title')}
      title={`${t('shield.title')}: ${shieldStats.totalBlocked}`}
      onClick={() =>
        setActivePopover(activePopover === 'shield' ? 'none' : 'shield')
      }
      className={`relative flex items-center justify-center h-6 px-1.5 gap-1 rounded-full transition-colors ${
        activePopover === 'shield'
          ? 'bg-accent-soft text-accent'
          : 'hover:bg-chrome-hover text-chrome-muted hover:text-chrome'
      }`}
    >
      {settings.shield.enabled ? (
        <Shield className="w-3.5 h-3.5 text-emerald-400" />
      ) : (
        <ShieldOff className="w-3.5 h-3.5 text-rose-400" />
      )}
      {blockedOnPage > 0 && (
        <span className="text-[10px] font-semibold tabular-nums text-emerald-400">
          {blockedOnPage}
        </span>
      )}
    </button>
  );
};

export const Omnibox: React.FC = () => {
  const { api, settings, boosts } = useSettings();
  const {
    tabs,
    activeTab,
    activeTabId,
    workspaces,
    activeWorkspaceId,
    activeWorkspace,
    activeSiteSecurity,
    bookmarks,
    translateStates,
    toggleReaderMode,
    refreshBookmarks,
  } = useTabs();
  const {
    activePopover,
    setActivePopover,
    setQrModalOpen,
    readerContent,
    omniboxDropdownOpen,
    setOmniboxDropdownOpen,
    omniboxFocusTrigger,
    passwordPrompt,
    autofillState,
  } = useOverlay();
  const { showToast } = useToast();

  const { t } = useI18n();
  const inputRef = useRef<HTMLInputElement>(null);
  const [inputValue, setInputValue] = useState('');
  const [isEditing, setIsEditing] = useState(false);
  const [remoteSuggestions, setRemoteSuggestions] = useState<OmniboxSuggestion[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);

  const isBookmarked = useMemo(() => {
    if (!activeTab || activeTab.url.startsWith('aether://')) return false;
    return bookmarks.some((b) => b.url === activeTab.url);
  }, [bookmarks, activeTab]);

  const isTranslated = Boolean(activeTabId && translateStates[activeTabId]?.translated);
  const isWebPage = Boolean(activeTab && !activeTab.url.startsWith('aether://'));
  const hasActiveBoost = useMemo(() => {
    if (!activeTab || !isWebPage) return false;
    try {
      const origin = new URL(activeTab.url).origin;
      return isBoostActive(boosts[origin]);
    } catch {
      return false;
    }
  }, [activeTab, isWebPage, boosts]);

  const isDirtyRef = useRef(false);
  const lastSyncedUrlRef = useRef<string>('');
  const selectAllOnMouseUpRef = useRef(false);
  const suppressInlineRef = useRef(false);
  const hasManualSelectionRef = useRef(false);

  const focusInputReliably = useCallback((selectAll = true) => {
    const focusOnce = (allowSelect: boolean) => {
      const el = inputRef.current;
      if (!el) return;
      if (document.activeElement !== el) {
        el.focus();
      }
      if (allowSelect && selectAll && el.value && !isDirtyRef.current) {
        el.select();
      }
    };
    setIsEditing(true);
    focusOnce(true);
    window.requestAnimationFrame(() => focusOnce(false));
    window.setTimeout(() => focusOnce(false), 35);
  }, []);

  const prevTabIdRef = useRef<string | null>(null);
  useEffect(() => {
    const url = activeTab?.url ?? '';
    const isNewTab = !url || url === 'aether://newtab';
    const tabChanged = activeTab?.id !== prevTabIdRef.current;
    prevTabIdRef.current = activeTab?.id ?? null;

    if (tabChanged) {
      isDirtyRef.current = false;
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
      if (isNewTab) {
        focusInputReliably(false);
      }
      return;
    }

    const inputFocused = document.activeElement === inputRef.current;
    if (!inputFocused && !isDirtyRef.current && url !== lastSyncedUrlRef.current) {
      lastSyncedUrlRef.current = url;
      setInputValue(isNewTab ? '' : url);
    }
  }, [activeTab?.id, activeTab?.url, focusInputReliably]);

  useEffect(() => {
    if (omniboxFocusTrigger > 0) {
      focusInputReliably(true);
    }
  }, [omniboxFocusTrigger, focusInputReliably]);

  const workspaceMap = useMemo(() => {
    const map = new Map<string, (typeof workspaces)[number]>();
    for (const ws of workspaces) map.set(ws.id, ws);
    return map;
  }, [workspaces]);

  useEffect(() => {
    if (!omniboxDropdownOpen) return;
    const q = inputValue.trim();
    if (!q) {
      setRemoteSuggestions([]);
      return;
    }
    const timer = window.setTimeout(async () => {
      try {
        const res = await api.omnibox.suggest(q);
        setRemoteSuggestions(res);
      } catch {
        setRemoteSuggestions([]);
      }
    }, 100);
    return () => window.clearTimeout(timer);
  }, [api, inputValue, omniboxDropdownOpen, activeWorkspaceId, activeWorkspace?.strictIsolation]);

  // Active custom search engine pill detection (`@keyword query` or `!keyword query`)
  const activeCustomEngine = useMemo(() => {
    const q = inputValue.trim();
    if (!q.startsWith('@') && !q.startsWith('!')) return null;
    const token = q.slice(1).split(/\s+/)[0]?.toLowerCase() ?? '';
    if (!token) return null;
    return (
      settings.customSearchEngines.find((e) => e.keyword.toLowerCase() === token) ?? null
    );
  }, [inputValue, settings.customSearchEngines]);

  const suggestions = useMemo<OmniboxSuggestion[]>(() => {
    const q = inputValue.trim();
    const list: OmniboxSuggestion[] = [];

    if (!q) {
      for (const bm of bookmarks.slice(0, 4)) {
        list.push({
          type: 'bookmark',
          title: bm.title,
          subtitle: bm.url,
          url: bm.url,
          favicon: bm.favicon,
          score: 50,
        });
      }
      return list;
    }

    const looksLikeMath =
      q.startsWith('=') || /^[0-9().\s]+[+\-*/%^][0-9().+\-*/%^\s]+$/.test(q);
    if (looksLikeMath) {
      const calcResult = evaluateSafeMath(q);
      if (calcResult !== null) {
        list.push({
          type: 'calculator',
          title: `= ${calcResult}`,
          subtitle: `${q.replace(/^=\s*/, '')}`,
          url: calcResult,
          score: 1500,
        });
      }
    }

    // Custom Search Engines (`@keyword` or `!keyword`)
    if (q.startsWith('@') || q.startsWith('!')) {
      const [rawPrefix, ...rest] = q.split(/\s+/);
      const prefix = rawPrefix.slice(1).toLowerCase();
      const queryText = rest.join(' ');
      const matchedCustom = settings.customSearchEngines.filter((ce) =>
        ce.keyword.toLowerCase().startsWith(prefix)
      );
      for (const ce of matchedCustom.slice(0, 5)) {
        const targetUrl = ce.searchUrl.replace('{query}', encodeURIComponent(queryText));
        list.push({
          type: 'bang',
          title: queryText ? `${ce.name}: "${queryText}"` : `@${ce.keyword} — ${ce.name}`,
          subtitle: `@${ce.keyword}`,
          url: targetUrl,
          score: 1420,
        });
      }
    }

    if (q.startsWith('!')) {
      const [prefix, ...rest] = q.split(/\s+/);
      const queryText = rest.join(' ');
      const matchedBangs = BANG_DEFINITIONS.filter((b) =>
        b.bang.toLowerCase().startsWith(prefix.toLowerCase())
      );
      for (const b of matchedBangs.slice(0, 5)) {
        const targetUrl = queryText
          ? b.urlTemplate.replace('{query}', encodeURIComponent(queryText))
          : b.urlTemplate.replace('{query}', '');
        list.push({
          type: 'bang',
          title: queryText ? `${b.name}: "${queryText}"` : `${b.bang} — ${b.name}`,
          subtitle: b.bang,
          url: targetUrl,
          score: 1400,
        });
      }
    }

    const activeIsStrict = Boolean(activeWorkspace?.strictIsolation || activeWorkspace?.isPrivate);

    for (const tab of tabs) {
      if (tab.id === activeTabId || tab.isPrivate || isTransientAuthUrl(tab.url)) continue;
      if (activeIsStrict && tab.workspaceId !== activeWorkspaceId) continue;
      const tabWs = workspaceMap.get(tab.workspaceId);
      if (tabWs?.strictIsolation && tab.workspaceId !== activeWorkspaceId) continue;

      const hostAndPath = (() => {
        try {
          const u = new URL(tab.url);
          return `${u.hostname}${u.pathname}`;
        } catch {
          return tab.url;
        }
      })();
      const score = Math.max(fuzzyMatch(q, tab.title), fuzzyMatch(q, hostAndPath));
      if (score >= 25) {
        const wsBonus = tab.workspaceId === activeWorkspaceId ? 90 : 0;
        list.push({
          type: 'tab',
          title: tab.title || tab.url,
          subtitle: tab.url,
          url: tab.url,
          favicon: tab.favicon,
          tabId: tab.id,
          workspaceId: tab.workspaceId,
          score: 480 + score * 2 + wsBonus,
        });
      }
    }

    for (const bm of bookmarks) {
      const hostAndPath = (() => {
        try {
          const u = new URL(bm.url);
          return `${u.hostname}${u.pathname}`;
        } catch {
          return bm.url;
        }
      })();
      const score = Math.max(fuzzyMatch(q, bm.title), fuzzyMatch(q, hostAndPath));
      if (score >= 25) {
        list.push({
          type: 'bookmark',
          title: bm.title,
          subtitle: bm.url,
          url: bm.url,
          favicon: bm.favicon,
          score: 500 + score * 2,
        });
      }
    }

    const defaultEngine =
      settings.customSearchEngines.find((e) => e.id === settings.defaultSearchEngineId) ??
      SEARCH_ENGINES.find((e) => e.id === settings.defaultSearchEngineId) ??
      SEARCH_ENGINES[0];
    const looksLikeUrl =
      /^(https?:\/\/|aether:\/\/|localhost(:\d+)?|\d{1,3}(\.\d{1,3}){3}|[\w-]+\.[a-z]{2,})/i.test(q);

    const seenKeys = new Set(list.map((s) => normalizeUrlKey(s.url)));
    let hasFallbackSearchOrDirectUrl = false;
    for (const r of remoteSuggestions) {
      if (r.type === 'search') {
        hasFallbackSearchOrDirectUrl = true;
        list.push({
          ...r,
          title: `${defaultEngine.name}: "${q}"`,
          subtitle: defaultEngine.name,
        });
        continue;
      }
      if (r.type === 'url' && r.subtitle === 'Navigate to URL') {
        hasFallbackSearchOrDirectUrl = true;
      }
      const key = normalizeUrlKey(r.url);
      if (!seenKeys.has(key)) {
        seenKeys.add(key);
        list.push(r);
      }
    }

    if (!hasFallbackSearchOrDirectUrl && !q.startsWith('!') && !q.startsWith('@')) {
      list.push({
        type: looksLikeUrl ? 'url' : 'search',
        title: looksLikeUrl ? q : `${defaultEngine.name}: "${q}"`,
        subtitle: looksLikeUrl ? q : defaultEngine.name,
        url: q,
        score: looksLikeUrl ? 1360 : 280,
      });
    }

    return list.sort((a, b) => b.score - a.score).slice(0, 8);
  }, [
    inputValue,
    bookmarks,
    tabs,
    activeTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    remoteSuggestions,
    settings.defaultSearchEngineId,
    settings.customSearchEngines,
  ]);

  const inlineAutofill = useMemo(() => {
    const q = inputValue.trim();
    if (
      !isEditing ||
      suppressInlineRef.current ||
      q.length < 2 ||
      /\s/.test(q) ||
      q.startsWith('!') ||
      q.startsWith('@') ||
      q.includes('://')
    ) {
      return null;
    }
    const top = suggestions[0];
    if (!top || (top.type !== 'url' && top.type !== 'history' && top.type !== 'bookmark')) {
      return null;
    }
    const cleanHost = extractCleanHost(top.url);
    if (!cleanHost || !cleanHost.startsWith(q.toLowerCase()) || cleanHost.length <= q.length) {
      return null;
    }
    return {
      host: cleanHost,
      url: top.url,
    };
  }, [inputValue, isEditing, suggestions]);

  useEffect(() => {
    setSelectedIndex(0);
    hasManualSelectionRef.current = false;
  }, [suggestions.length, inputValue]);

  const executeSuggestion = useCallback(
    async (item: OmniboxSuggestion) => {
      if (item.type === 'calculator') {
        try {
          await navigator.clipboard.writeText(item.url);
          showToast(`${t('common.copy')}: ${item.url}`, 'success');
        } catch {
          showToast(`= ${item.url}`, 'info');
        }
        setOmniboxDropdownOpen(false);
        setIsEditing(false);
        inputRef.current?.blur();
        return;
      }

      if (item.type === 'tab' && item.tabId) {
        await api.tabs.activate(item.tabId);
      } else if (activeTabId) {
        await api.tabs.navigate(activeTabId, item.url);
      } else {
        await api.tabs.create({ url: item.url, activate: true });
      }

      isDirtyRef.current = false;
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      inputRef.current?.blur();
    },
    [api, activeTabId, setOmniboxDropdownOpen, showToast, t]
  );

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const chosen = suggestions[selectedIndex];
    if (hasManualSelectionRef.current && chosen) {
      await executeSuggestion(chosen);
      return;
    }
    if (inlineAutofill) {
      isDirtyRef.current = false;
      if (activeTabId) {
        await api.tabs.navigate(activeTabId, inlineAutofill.url);
      } else {
        await api.tabs.create({ url: inlineAutofill.url, activate: true });
      }
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      inputRef.current?.blur();
      return;
    }
    if (
      chosen &&
      (chosen.type === 'calculator' || chosen.type === 'bang' || chosen.type === 'tab')
    ) {
      await executeSuggestion(chosen);
      return;
    }
    const raw = inputValue.trim();
    if (!raw) return;
    isDirtyRef.current = false;
    if (activeTabId) {
      await api.tabs.navigate(activeTabId, raw);
    } else {
      await api.tabs.create({ url: raw, activate: true });
    }
    setOmniboxDropdownOpen(false);
    setIsEditing(false);
    inputRef.current?.blur();
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Backspace' || e.key === 'Delete') {
      suppressInlineRef.current = true;
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      suppressInlineRef.current = false;
    }

    if (e.key === 'ArrowDown') {
      e.preventDefault();
      hasManualSelectionRef.current = true;
      setSelectedIndex((i) => Math.min(i + 1, Math.max(0, suggestions.length - 1)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      hasManualSelectionRef.current = true;
      setSelectedIndex((i) => Math.max(i - 1, 0));
    } else if (
      e.key === 'ArrowRight' &&
      inlineAutofill &&
      inputRef.current &&
      inputRef.current.selectionStart === inputValue.length &&
      inputRef.current.selectionEnd === inputValue.length
    ) {
      e.preventDefault();
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
    } else if (e.key === 'Tab' && inlineAutofill) {
      e.preventDefault();
      isDirtyRef.current = true;
      setInputValue(inlineAutofill.host);
    } else if (e.key === 'Tab' && omniboxDropdownOpen && suggestions[selectedIndex]) {
      e.preventDefault();
      const s = suggestions[selectedIndex];
      isDirtyRef.current = true;
      setInputValue(s.type === 'calculator' ? s.url : s.url || s.title);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      isDirtyRef.current = false;
      suppressInlineRef.current = false;
      hasManualSelectionRef.current = false;
      const url = activeTab?.url ?? '';
      lastSyncedUrlRef.current = url;
      setInputValue(url === 'aether://newtab' ? '' : url);
      setOmniboxDropdownOpen(false);
      setIsEditing(false);
      inputRef.current?.blur();
    }
  };

  const handleToggleBookmark = async () => {
    if (!activeTab || !isWebPage) return;
    const existing = bookmarks.find((b) => b.url === activeTab.url);
    if (existing) {
      await api.bookmarks.remove(existing.id);
      showToast(t('toolbar.removeBookmark'), 'info');
    } else {
      await api.bookmarks.add({
        title: activeTab.title || activeTab.url,
        url: activeTab.url,
        favicon: activeTab.favicon,
        folder: 'Bookmarks Bar',
      });
      showToast(t('toolbar.bookmarkPage'), 'success');
    }
    await refreshBookmarks();
  };

  const secState =
    activeSiteSecurity?.state ??
    (activeTab?.url.startsWith('https://')
      ? 'secure'
      : activeTab?.url.startsWith('aether://')
        ? 'internal'
        : 'insecure');

  const renderSecurityIcon = () => {
    if (secState === 'internal') return <Sparkles className="w-3.5 h-3.5 text-accent" />;
    if (secState === 'secure') return <Lock className="w-3.5 h-3.5 text-emerald-400" />;
    if (secState === 'warning' || secState === 'insecure')
      return <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />;
    return <Globe className="w-3.5 h-3.5 text-chrome-muted" />;
  };

  const renderSuggestionIcon = (type: OmniboxSuggestion['type']) => {
    switch (type) {
      case 'calculator':
        return <Calculator className="w-4 h-4 text-emerald-400" />;
      case 'bang':
        return <Zap className="w-4 h-4 text-amber-400" />;
      case 'tab':
        return <Globe className="w-4 h-4 text-accent" />;
      case 'bookmark':
        return <BookmarkIcon className="w-4 h-4 text-amber-400" />;
      case 'history':
        return <Clock className="w-4 h-4 text-chrome-muted" />;
      default:
        return <Search className="w-4 h-4 text-chrome-muted" />;
    }
  };

  const displayParts = !isEditing ? splitUrlForDisplay(inputValue) : null;
  const blockedOnPage = activeTab?.blockedCount ?? 0;

  return (
    <div className="relative flex-1 min-w-0 max-w-3xl mx-auto">
      <form
        onSubmit={handleSubmit}
        className={`aether-omnibox flex items-center h-[34px] rounded-full bg-chrome-bg border px-2.5 gap-1.5 transition-colors ${
          omniboxDropdownOpen || isEditing
            ? 'border-accent ring-2 ring-[var(--aether-accent-soft)] bg-chrome-surface'
            : 'border-chrome hover:border-[var(--aether-border-strong)]'
        }`}
      >
        {/* Site Security Badge */}
        <button
          type="button"
          aria-label="Site Security Information"
          title={t('siteInfo.permissions')}
          onClick={() =>
            setActivePopover(activePopover === 'site-info' ? 'none' : 'site-info')
          }
          className="flex items-center justify-center w-6 h-6 rounded-lg hover:bg-chrome-hover shrink-0"
        >
          {renderSecurityIcon()}
        </button>

        {/* Custom Search Engine Pill */}
        {isEditing && activeCustomEngine && (
          <span className="px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-semibold shrink-0">
            {activeCustomEngine.name}
          </span>
        )}

        {/* Unified URL Input with Domain-Highlighted Overlay when Unfocused */}
        <div
          className="relative flex-1 min-w-0 h-full flex items-center cursor-text"
          onClick={() => {
            setIsEditing(true);
            inputRef.current?.focus();
          }}
        >
          {displayParts && (
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0 flex items-center text-[13px] truncate select-none"
            >
              <span className="text-chrome-muted/70">{displayParts.protocol}</span>
              <span className="text-chrome font-medium">{displayParts.host}</span>
              <span className="text-chrome-muted truncate">{displayParts.rest}</span>
            </div>
          )}
          <input
            ref={inputRef}
            type="text"
            value={inputValue}
            onChange={(e) => {
              isDirtyRef.current = true;
              setInputValue(e.target.value);
              if (!omniboxDropdownOpen) setOmniboxDropdownOpen(true);
            }}
            onPaste={() => {
              isDirtyRef.current = true;
              setIsEditing(true);
              setOmniboxDropdownOpen(true);
            }}
            onFocus={(e) => {
              setIsEditing(true);
              setOmniboxDropdownOpen(true);
              setActivePopover('none');
              if (!isDirtyRef.current && e.target.value) {
                selectAllOnMouseUpRef.current = true;
                e.target.select();
              }
            }}
            onMouseUp={(e) => {
              if (selectAllOnMouseUpRef.current) {
                e.preventDefault();
                selectAllOnMouseUpRef.current = false;
              }
            }}
            onBlur={() => {
              selectAllOnMouseUpRef.current = false;
              window.setTimeout(() => {
                if (document.activeElement === inputRef.current) return;
                setOmniboxDropdownOpen(false);
                if (!isDirtyRef.current) {
                  setIsEditing(false);
                }
              }, 140);
            }}
            onKeyDown={handleKeyDown}
            placeholder={t('omnibox.placeholder')}
            className={`w-full bg-transparent text-[13px] outline-none placeholder:text-chrome-muted ${
              displayParts ? 'opacity-0' : 'text-chrome opacity-100'
            }`}
            spellCheck={false}
            autoComplete="off"
          />
          {inlineAutofill && (
            <button
              type="button"
              tabIndex={-1}
              onMouseDown={(e) => {
                e.preventDefault();
                isDirtyRef.current = true;
                setInputValue(inlineAutofill.host);
                inputRef.current?.focus();
              }}
              className="hidden sm:inline-flex items-center gap-1 ml-1 px-2 py-0.5 rounded-full bg-accent-soft text-accent text-[11px] font-medium shrink-0 hover:opacity-90"
            >
              <span className="truncate max-w-[160px]">→ {inlineAutofill.host}</span>
              <span className="text-[9px] opacity-75 font-mono">↵</span>
            </button>
          )}
        </div>

        {/* Inline Right Action Cluster */}
        <div className="flex items-center gap-0.5 shrink-0">
          {/* Color-coded Container Workspace Badge */}
          {activeWorkspace && activeWorkspace.id !== 'ws-personal' && (
            <button
              type="button"
              title={t('containers.title')}
              onClick={() =>
                setActivePopover(activePopover === 'workspace' ? 'none' : 'workspace')
              }
              className="hidden sm:inline-flex items-center gap-1 h-5 px-2 mr-0.5 rounded-full text-[10px] font-semibold border shrink-0"
              style={{
                borderColor: `${TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1'}66`,
                backgroundColor: `${TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1'}1c`,
                color: TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1',
              }}
            >
              <span
                className="w-1.5 h-1.5 rounded-full shrink-0"
                style={{
                  backgroundColor: TAB_GROUP_COLORS[activeWorkspace.color]?.hex ?? '#6366f1',
                }}
              />
              <span className="max-w-[72px] truncate">{activeWorkspace.name}</span>
            </button>
          )}
          {activeTab && Math.abs(activeTab.zoomFactor - 1) > 0.01 && (
            <div className="inline-flex items-center rounded-md bg-chrome-elevated border border-chrome text-[10px] font-mono tabular-nums shrink-0 overflow-hidden">
              <button
                type="button"
                aria-label={`${t('menu.zoom')} -`}
                title={`${t('menu.zoom')} -`}
                onClick={async () => {
                  const next = Math.max(
                    MIN_ZOOM_FACTOR,
                    Number((activeTab.zoomFactor - 0.1).toFixed(2))
                  );
                  await api.tabs.setZoom(activeTab.id, next);
                }}
                className="px-1 py-0.5 text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
              >
                <Minus className="w-2.5 h-2.5" />
              </button>
              <button
                type="button"
                onClick={async () => {
                  await api.tabs.setZoom(activeTab.id, 1);
                  showToast(`${t('menu.zoom')} 100%`, 'info');
                }}
                title={`${t('menu.zoom')} 100%`}
                className="px-1.5 py-0.5 text-chrome-muted hover:text-chrome hover:bg-chrome-hover border-x border-chrome"
              >
                {Math.round(activeTab.zoomFactor * 100)}%
              </button>
              <button
                type="button"
                aria-label={`${t('menu.zoom')} +`}
                title={`${t('menu.zoom')} +`}
                onClick={async () => {
                  const next = Math.min(
                    MAX_ZOOM_FACTOR,
                    Number((activeTab.zoomFactor + 0.1).toFixed(2))
                  );
                  await api.tabs.setZoom(activeTab.id, next);
                }}
                className="px-1 py-0.5 text-chrome-muted hover:text-chrome hover:bg-chrome-hover"
              >
                <Plus className="w-2.5 h-2.5" />
              </button>
            </div>
          )}

          {isWebPage && (
            <button
              type="button"
              aria-label={t('boost.title')}
              title={t('boost.title')}
              onClick={() =>
                setActivePopover(activePopover === 'boost' ? 'none' : 'boost')
              }
              className={`hidden md:flex items-center justify-center w-6 h-6 rounded-full transition-colors ${
                activePopover === 'boost' || hasActiveBoost
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <Sparkles className="w-3.5 h-3.5" />
            </button>
          )}

          {isWebPage && (
            <button
              type="button"
              aria-label={t('qr.title')}
              title={t('qr.title')}
              onClick={() => setQrModalOpen(true)}
              className="hidden md:flex items-center justify-center w-6 h-6 rounded-full text-chrome-muted hover:text-chrome hover:bg-chrome-hover transition-colors"
            >
              <QrCode className="w-3.5 h-3.5" />
            </button>
          )}

          {isWebPage && (
            <button
              type="button"
              aria-label={t('toolbar.translate')}
              title={t('toolbar.translate')}
              onClick={() =>
                setActivePopover(activePopover === 'translate' ? 'none' : 'translate')
              }
              className={`hidden md:flex items-center justify-center w-6 h-6 rounded-lg transition-colors ${
                activePopover === 'translate' || isTranslated
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <Languages className="w-3.5 h-3.5" />
            </button>
          )}

          {isWebPage && (
            <button
              type="button"
              aria-label={t('toolbar.readerMode')}
              title={t('toolbar.readerMode')}
              onClick={toggleReaderMode}
              className={`flex items-center justify-center w-6 h-6 rounded-lg transition-colors ${
                readerContent !== null
                  ? 'bg-accent-soft text-accent'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <BookOpen className="w-3.5 h-3.5" />
            </button>
          )}

          {isWebPage &&
            (Boolean(passwordPrompt) ||
              (autofillState?.entries.length ?? 0) > 0 ||
              Boolean(
                autofillState?.hasForm &&
                  autofillState.locked &&
                  autofillState.initialized &&
                  autofillState.hasAnyEntries
              )) && (
              <button
                type="button"
                aria-label={t('vault.keyButtonTitle')}
                title={t('vault.keyButtonTitle')}
                onClick={() =>
                  setActivePopover(activePopover === 'password' ? 'none' : 'password')
                }
                className={`relative flex items-center justify-center w-6 h-6 rounded-full transition-colors ${
                  activePopover === 'password'
                    ? 'bg-accent-soft text-accent'
                    : passwordPrompt
                      ? 'text-amber-400 hover:bg-chrome-hover'
                      : (autofillState?.entries.length ?? 0) > 0
                        ? 'text-emerald-400 hover:bg-chrome-hover'
                        : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
                }`}
              >
                <KeyRound className="w-3.5 h-3.5" />
                {passwordPrompt && (
                  <span className="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full bg-amber-400" />
                )}
              </button>
            )}

          {isWebPage && (
            <button
              type="button"
              aria-label={isBookmarked ? t('toolbar.removeBookmark') : t('toolbar.bookmarkPage')}
              title={isBookmarked ? t('toolbar.removeBookmark') : t('toolbar.bookmarkPage')}
              onClick={handleToggleBookmark}
              className={`flex items-center justify-center w-6 h-6 rounded-full transition-colors ${
                isBookmarked
                  ? 'text-amber-400 hover:bg-chrome-hover'
                  : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
              }`}
            >
              <Star className={`w-3.5 h-3.5 ${isBookmarked ? 'fill-amber-400' : ''}`} />
            </button>
          )}

          <ShieldOmniboxButton blockedOnPage={blockedOnPage} />
        </div>
      </form>

      {/* Autocomplete Dropdown */}
      {omniboxDropdownOpen && suggestions.length > 0 && (
        <div
          role="listbox"
          data-aether-cutout="true"
          data-cutout-interactive="true"
          className="surface-popover absolute left-0 right-0 top-10 z-50 rounded-2xl bg-chrome-surface border border-chrome overflow-hidden py-1.5"
        >
          {suggestions.map((item, idx) => (
            <button
              key={`${item.type}-${item.url}-${idx}`}
              type="button"
              role="option"
              aria-selected={idx === selectedIndex}
              onMouseDown={(e) => {
                e.preventDefault();
                executeSuggestion(item);
              }}
              onMouseEnter={() => {
                hasManualSelectionRef.current = true;
                setSelectedIndex(idx);
              }}
              className={`w-full flex items-center gap-2.5 px-3.5 py-2 text-left transition-colors ${
                idx === selectedIndex
                  ? 'bg-accent-soft text-chrome'
                  : 'hover:bg-chrome-hover text-chrome'
              }`}
            >
              <span className="shrink-0 w-4 h-4 flex items-center justify-center">
                {item.favicon && (item.type === 'history' || item.type === 'bookmark' || item.type === 'url' || item.type === 'tab') ? (
                  <img
                    src={item.favicon}
                    alt=""
                    className="w-4 h-4 rounded-sm object-contain"
                    onError={(e) => {
                      e.currentTarget.style.display = 'none';
                    }}
                  />
                ) : (
                  renderSuggestionIcon(item.type)
                )}
              </span>
              <div className="flex-1 min-w-0">
                <div className="text-[13px] text-chrome/90 truncate">
                  {renderHighlighted(item.title, inputValue)}
                </div>
                {item.subtitle && (
                  <div className="text-[11px] text-chrome-muted truncate">
                    {renderHighlighted(formatDisplaySubtitle(item.subtitle), inputValue)}
                  </div>
                )}
              </div>
              {item.workspaceId &&
                item.workspaceId !== activeWorkspaceId &&
                item.type !== 'search' &&
                item.type !== 'calculator' &&
                item.type !== 'bang' &&
                (() => {
                  const ws = workspaceMap.get(item.workspaceId);
                  if (!ws) return null;
                  return (
                    <span className="flex items-center gap-1 text-[10px] px-2 py-0.5 rounded-full bg-chrome-bg border border-chrome text-chrome-muted shrink-0">
                      <span
                        className="w-1.5 h-1.5 rounded-full shrink-0"
                        style={{ backgroundColor: TAB_GROUP_COLORS[ws.color]?.hex ?? '#6366f1' }}
                      />
                      {ws.name}
                    </span>
                  );
                })()}
              {item.type === 'calculator' && (
                <span className="flex items-center gap-1 text-[10px] px-2 py-0.5 rounded-md bg-emerald-500/15 text-emerald-400 font-medium shrink-0">
                  <Copy className="w-3 h-3" /> {t('omnibox.copy')}
                </span>
              )}
              {item.type === 'tab' && (
                <span className="text-[10px] px-2 py-0.5 rounded-md bg-accent-soft text-accent font-medium shrink-0">
                  {t('omnibox.switchTab')}
                </span>
              )}
              {item.type === 'bang' && (
                <span className="text-[10px] font-mono px-1.5 py-0.5 rounded-md bg-amber-500/15 text-amber-400 shrink-0">
                  {item.subtitle}
                </span>
              )}
            </button>
          ))}
        </div>
      )}
    </div>
  );
};
