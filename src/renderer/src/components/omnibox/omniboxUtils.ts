import { BANG_DEFINITIONS, SEARCH_ENGINES } from '@shared/constants';
import type {
  Bookmark,
  CustomSearchEngine,
  OmniboxSuggestion,
  SearchEngine,
  Tab,
  Workspace,
} from '@shared/types';
import { evaluateSafeMath, fuzzyMatch } from '../../utils/format';

export function looksLikeUrlInput(q: string): boolean {
  return /^(https?:\/\/|aether:\/\/|localhost(:\d+)?|\d{1,3}(\.\d{1,3}){3}|[\w-]+\.[a-z]{2,})/i.test(
    q.trim()
  );
}

/**
 * Expands a single-token hostname such as `github` into `https://www.github.com` for Ctrl+Enter.
 */
export function expandCtrlEnterHost(raw: string): string | null {
  const q = raw.trim();
  if (!q || /[\s./:?!=@]/.test(q) || q.includes('://')) return null;
  if (!/^[a-z0-9-]+$/i.test(q)) return null;
  return `https://www.${q.toLowerCase()}.com`;
}

export function buildSearchUrlForEngine(
  engine: Pick<SearchEngine | CustomSearchEngine, 'searchUrl'>,
  query: string
): string {
  const encoded = encodeURIComponent(query);
  if (engine.searchUrl.includes('{query}')) {
    return engine.searchUrl.replace('{query}', encoded);
  }
  if (engine.searchUrl.includes('%s')) {
    return engine.searchUrl.replace('%s', encoded);
  }
  if (!query) return engine.searchUrl;
  const sep = engine.searchUrl.includes('?') ? '&' : '?';
  return `${engine.searchUrl}${sep}q=${encoded}`;
}

export function shouldFetchRemoteOmniboxSuggestions(raw: string): boolean {
  const q = raw.trim();
  return Boolean(
    q &&
      !q.startsWith('!') &&
      !q.startsWith('@') &&
      !q.startsWith('?') &&
      !looksLikeUrlInput(q)
  );
}

export function parseOmniboxAiQuery(raw: string): string | null {
  const match = raw.trim().match(/^[@/]ai(?:\s+([\s\S]*))?$/i);
  if (!match) return null;
  return (match[1] ?? '').trim();
}

export function shouldExecuteOmniboxSuggestion(
  chosen: OmniboxSuggestion | undefined,
  hasManualSelection: boolean,
  hasInlineAutofill: boolean
): chosen is OmniboxSuggestion {
  if (!chosen) return false;
  if (hasManualSelection || hasInlineAutofill) return true;
  return (
    chosen.type === 'url' ||
    chosen.type === 'calculator' ||
    chosen.type === 'bang' ||
    chosen.type === 'search' ||
    (chosen.type as string) === 'ai'
  );
}

export interface SplitUrlDisplay {
  protocol: string;
  host: string;
  rest: string;
}

export function splitUrlForDisplay(url: string): SplitUrlDisplay | null {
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

const TWO_LEVEL_CCTLD_PREFIXES = new Set([
  'co',
  'com',
  'org',
  'net',
  'gov',
  'edu',
  'ac',
  'gen',
  'biz',
  'info',
  'web',
  'bel',
  'pol',
  'mil',
  'nom',
]);

/**
 * Elides leading subdomain labels on narrow widths while preserving the registrable eTLD+1
 * (and optional port) so attackers cannot spoof origins via long subdomains.
 */
export function elideHostPreservingRegistrableDomain(host: string, maxChars: number): string {
  if (!host || maxChars <= 0 || host.length <= maxChars) return host;
  if (host.startsWith('[')) return host; // IPv6 literal

  const colonIdx = host.lastIndexOf(':');
  const hasPort = colonIdx > 0 && /^\d+$/.test(host.slice(colonIdx + 1));
  const hostName = hasPort ? host.slice(0, colonIdx) : host;
  const portSuffix = hasPort ? host.slice(colonIdx) : '';

  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(hostName)) return host; // IPv4

  const labels = hostName.split('.').filter(Boolean);
  if (labels.length <= 2) return host;

  const last = labels[labels.length - 1]!.toLowerCase();
  const secondLast = labels[labels.length - 2]!.toLowerCase();
  const registrableCount =
    labels.length >= 3 && last.length === 2 && TWO_LEVEL_CCTLD_PREFIXES.has(secondLast) ? 3 : 2;

  if (labels.length <= registrableCount) return host;

  const registrable = `${labels.slice(-registrableCount).join('.')}${portSuffix}`;
  const subLabels = labels.slice(0, -registrableCount);
  const keptSubs: string[] = [];
  let usedLen = 2 + registrable.length; // "…." + registrable

  for (let i = subLabels.length - 1; i >= 0; i--) {
    const label = subLabels[i]!;
    const added = label.length + 1;
    if (usedLen + added <= maxChars) {
      keptSubs.unshift(label);
      usedLen += added;
    } else {
      break;
    }
  }

  if (keptSubs.length === subLabels.length) return host;
  return keptSubs.length > 0
    ? `…${keptSubs.join('.')}.${registrable}`
    : `….${registrable}`;
}

export function normalizeUrlKey(raw: string): string {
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

export function extractCleanHost(raw: string): string {
  try {
    const host = new URL(raw).hostname.toLowerCase();
    return host.replace(/^(www\.|m\.|mobile\.)/, '');
  } catch {
    return '';
  }
}

export function formatDisplaySubtitle(raw: string): string {
  if (!/^https?:\/\//i.test(raw)) return raw;
  try {
    const u = new URL(raw);
    const rest = `${u.pathname === '/' && !u.search && !u.hash ? '' : u.pathname}${u.search}${u.hash}`;
    return `${u.host}${rest}`;
  } catch {
    return raw.replace(/^https?:\/\//i, '');
  }
}

export function isTransientAuthUrl(raw: string): boolean {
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

export interface HighlightSegment {
  text: string;
  highlighted: boolean;
}

export function getHighlightSegments(text: string, rawQuery: string): HighlightSegment[] {
  const tokens = rawQuery
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter((t) => t.length >= 2 && !t.startsWith('!') && !t.startsWith('@'));
  if (tokens.length === 0 || !text) {
    return [{ text, highlighted: false }];
  }
  const escaped = tokens.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  const regex = new RegExp(`(${escaped.join('|')})`, 'gi');
  const parts = text.split(regex);
  if (parts.length <= 1) {
    return [{ text, highlighted: false }];
  }
  const tokenSet = new Set(tokens);
  return parts
    .filter((p) => p.length > 0)
    .map((part) => ({
      text: part,
      highlighted: tokenSet.has(part.toLowerCase()),
    }));
}

function getHostAndPath(rawUrl: string): string {
  try {
    const u = new URL(rawUrl);
    return `${u.hostname}${u.pathname}`;
  } catch {
    return rawUrl;
  }
}

export interface BuildSuggestionsParams {
  query: string;
  bookmarks: Bookmark[];
  tabs: Tab[];
  activeTabId: string | null;
  activeWorkspaceId: string;
  activeWorkspace?: Workspace | null;
  workspaceMap: Map<string, Workspace>;
  remoteSuggestions: OmniboxSuggestion[];
  defaultSearchEngineId: string;
  customSearchEngines: CustomSearchEngine[];
  aiEnabled?: boolean;
}

export function buildOmniboxSuggestions(params: BuildSuggestionsParams): OmniboxSuggestion[] {
  const {
    query,
    bookmarks,
    tabs,
    activeTabId,
    activeWorkspaceId,
    activeWorkspace,
    workspaceMap,
    remoteSuggestions,
    defaultSearchEngineId,
    customSearchEngines,
    aiEnabled = false,
  } = params;

  const q = query.trim();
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

  const defaultEngine =
    customSearchEngines.find((e) => e.id === defaultSearchEngineId) ??
    SEARCH_ENGINES.find((e) => e.id === defaultSearchEngineId) ??
    SEARCH_ENGINES[0]!;

  if (q.startsWith('?')) {
    const forcedQuery = q.slice(1).trim();
    if (!forcedQuery) {
      return list;
    }
    list.push({
      type: 'search',
      title: `${defaultEngine.name}: "${forcedQuery}"`,
      subtitle: defaultEngine.name,
      url: buildSearchUrlForEngine(defaultEngine, forcedQuery),
      score: 1500,
    });
    return list;
  }

  if (aiEnabled) {
    const aiQuery = parseOmniboxAiQuery(q);
    if (aiQuery !== null) {
      list.push({
        type: 'ai' as unknown as OmniboxSuggestion['type'],
        title: aiQuery ? `Ask Aether AI: "${aiQuery}"` : 'Ask Aether AI',
        subtitle: 'Aether AI',
        url: aiQuery,
        score: 1600,
      });
    }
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

  if (q.startsWith('@') || q.startsWith('!')) {
    const [rawPrefix = '', ...rest] = q.split(/\s+/);
    const prefix = rawPrefix.slice(1).toLowerCase();
    const queryText = rest.join(' ');
    const matchedCustom = customSearchEngines.filter((ce) =>
      ce.keyword.toLowerCase().startsWith(prefix)
    );
    for (const ce of matchedCustom.slice(0, 5)) {
      const targetUrl = buildSearchUrlForEngine(ce, queryText);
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
    const [prefix = '', ...rest] = q.split(/\s+/);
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

    const hostAndPath = getHostAndPath(tab.url);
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
    const hostAndPath = getHostAndPath(bm.url);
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

  const looksLikeUrl = looksLikeUrlInput(q);

  const seenKeys = new Set(list.map((s) => normalizeUrlKey(s.url)));
  let hasFallbackSearchOrDirectUrl = false;
  for (const r of remoteSuggestions) {
    if (r.type === 'search') {
      hasFallbackSearchOrDirectUrl = true;
      list.push({
        ...r,
        title: `${defaultEngine.name}: "${q}"`,
        subtitle: defaultEngine.name,
        url: buildSearchUrlForEngine(defaultEngine, q),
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

  const hasBangMatch = list.some((s) => s.type === 'bang');
  if (!hasFallbackSearchOrDirectUrl && !hasBangMatch) {
    list.push({
      type: looksLikeUrl ? 'url' : 'search',
      title: looksLikeUrl ? q : `${defaultEngine.name}: "${q}"`,
      subtitle: looksLikeUrl ? q : defaultEngine.name,
      url: looksLikeUrl ? q : buildSearchUrlForEngine(defaultEngine, q),
      score: looksLikeUrl ? 1360 : 280,
    });
  }

  return list.sort((a, b) => b.score - a.score).slice(0, 8);
}
