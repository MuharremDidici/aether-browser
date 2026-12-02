import React, { useCallback, useEffect, useState } from 'react';
import {
  Activity,
  ArrowDownToLine,
  Bot,
  Check,
  CheckCircle2,
  Cpu,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  Flame,
  FolderOpen,
  Globe,
  HardDriveDownload,
  Info,
  Keyboard,
  Layers,
  MousePointerClick,
  Palette,
  PanelLeft,
  Plus,
  Power,
  RefreshCw,
  Save,
  Search,
  Settings,
  Shield,
  Sparkles,
  Trash2,
} from 'lucide-react';
import {
  APP_VERSION,
  DEFAULT_NTP_WIDGETS,
  DEFAULT_SIDEBAR_APPS,
  SEARCH_ENGINES,
} from '@shared/constants';
import type {
  BrowserSettings,
  CustomSearchEngine,
  DetectedBrowser,
  EcoMode,
  FilterListsStatus,
  ImportResult,
  NtpWidgetConfig,
  SessionSnapshot,
  SidebarApp,
  ThemeMode,
  UserAgentPreset,
} from '@shared/types';
import {
  useAppUpdate,
  useOverlay,
  usePermissionPrompt,
  useSettings,
  useTabs,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ACCENT_PRESETS } from '../../utils/theme';
import { formatBytes } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';

export type SettingsSection =
  | 'appearance'
  | 'performance'
  | 'privacy'
  | 'search'
  | 'ai'
  | 'import'
  | 'startup'
  | 'shortcuts'
  | 'about';

const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

function normalizeDomainInput(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  try {
    const withScheme = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)
      ? trimmed
      : `https://${trimmed}`;
    return new URL(withScheme).hostname.replace(/\.+$/, '').toLowerCase();
  } catch {
    return trimmed
      .replace(/^https?:\/\//i, '')
      .split('/')[0]
      .split(':')[0]
      .replace(/\.+$/, '')
      .toLowerCase();
  }
}

export const SettingsPage: React.FC<{
  compact?: boolean;
  initialSection?: SettingsSection;
}> = ({ compact = false, initialSection }) => {
  const { api, settings, accentId, setAccentId } = useSettings();
  const { showToast } = useToast();
  const { setClearDataModalOpen } = useOverlay();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const { updateState, checkForUpdates, downloadUpdate, installAndRestart } = useAppUpdate();
  const { openInternalPage, refreshBookmarks, tabs } = useTabs();
  const { t, lang, setLang, languages } = useI18n();

  const customEngines: CustomSearchEngine[] = settings.customSearchEngines ?? [];
  const userAgentPreset: UserAgentPreset = settings.userAgentPreset ?? 'default';
  const sidebarApps: SidebarApp[] = settings.sidebarApps ?? DEFAULT_SIDEBAR_APPS;
  const ntpWidgets: NtpWidgetConfig = settings.ntpWidgets ?? DEFAULT_NTP_WIDGETS;
  const forgetfulDomains: string[] = settings.shield.forgetfulDomains ?? [];

  const [section, setSection] = useState<SettingsSection>(initialSection ?? 'appearance');
  const [customRule, setCustomRule] = useState('');
  const [forgetfulInput, setForgetfulInput] = useState('');
  const [engName, setEngName] = useState('');
  const [engKeyword, setEngKeyword] = useState('');
  const [engUrl, setEngUrl] = useState('');
  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);

  // Download directory local buffer
  const [downloadDirInput, setDownloadDirInput] = useState(settings.downloadDirectory ?? '');
  useEffect(() => {
    setDownloadDirInput(settings.downloadDirectory ?? '');
  }, [settings.downloadDirectory]);

  // DoH custom URL local buffer
  const [dohCustomUrl, setDohCustomUrl] = useState(settings.shield.dohCustomUrl ?? '');
  useEffect(() => {
    setDohCustomUrl(settings.shield.dohCustomUrl ?? '');
  }, [settings.shield.dohCustomUrl]);

  // Panic Burn confirmation state
  const [panicConfirm, setPanicConfirm] = useState(false);
  const [burning, setBurning] = useState(false);

  // AI Assistant config local state
  const [aiProvider, setAiProvider] = useState(settings.aiProvider || 'ollama');
  const [aiEndpoint, setAiEndpoint] = useState(settings.aiEndpoint || 'http://127.0.0.1:11434');
  const [aiModel, setAiModel] = useState(settings.aiModel || 'llama3.2');
  const [aiApiKey, setAiApiKey] = useState(settings.aiApiKey || '');
  const [showApiKey, setShowApiKey] = useState(false);

  useEffect(() => {
    setAiProvider(settings.aiProvider || 'ollama');
    setAiEndpoint(settings.aiEndpoint || '');
    setAiModel(settings.aiModel || '');
    setAiApiKey(settings.aiApiKey || '');
  }, [settings.aiProvider, settings.aiEndpoint, settings.aiModel, settings.aiApiKey]);

  // Custom Sidebar App form
  const [appName, setAppName] = useState('');
  const [appUrl, setAppUrl] = useState('');

  // Browser Data Importer state
  const [detectedBrowsers, setDetectedBrowsers] = useState<DetectedBrowser[]>([]);
  const [detectingBrowsers, setDetectingBrowsers] = useState(false);
  const [importingBrowserId, setImportingBrowserId] = useState<string | null>(null);
  const [importBookmarks, setImportBookmarks] = useState(true);
  const [lastImportResult, setLastImportResult] = useState<ImportResult | null>(null);

  // Saved Sessions state
  const [sessions, setSessions] = useState<SessionSnapshot[]>([]);
  const [sessionName, setSessionName] = useState('');

  useEffect(() => {
    if (initialSection) {
      setSection(initialSection);
    }
  }, [initialSection]);

  const detectBrowsers = useCallback(async () => {
    setDetectingBrowsers(true);
    try {
      const found = await api.importer.detect();
      setDetectedBrowsers(found);
    } catch {
      setDetectedBrowsers([]);
    } finally {
      setDetectingBrowsers(false);
    }
  }, [api]);

  const loadSessions = useCallback(async () => {
    try {
      const list = await api.sessions.list();
      setSessions(list);
    } catch {
      setSessions([]);
    }
  }, [api]);

  useEffect(() => {
    if (section === 'privacy') {
      api.security.getFilterLists().then(setFilterStatus).catch(() => {});
    } else if (section === 'import') {
      detectBrowsers();
    } else if (section === 'startup') {
      loadSessions();
    }
  }, [section, api, detectBrowsers, loadSessions]);

  const handleUpdateFilterLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: total.toLocaleString() }), 'shield');
    } catch {
      showToast(t('filters.title'), 'info');
    } finally {
      setUpdatingLists(false);
    }
  };

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      setPanicConfirm(false);
      showToast(t('panic.doneToast'), 'shield');
    } catch {
      showToast(t('panic.title'), 'info');
    } finally {
      setBurning(false);
    }
  };

  const handleRunImport = async (browser: DetectedBrowser) => {
    setImportingBrowserId(browser.id);
    try {
      const res = await api.importer.run({
        browserId: browser.id,
        bookmarks: importBookmarks,
        history: false,
        passwords: false,
      });
      setLastImportResult(res);
      await refreshBookmarks();
      showToast(
        t('importer.successToast', {
          count: res.bookmarksImported,
          skipped: res.skippedDuplicates,
        }),
        'success'
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('importer.title'), 'info');
    } finally {
      setImportingBrowserId(null);
    }
  };

  const handleProviderChange = (nextProvider: string) => {
    setAiProvider(nextProvider);
    const preset = AI_PROVIDER_DEFAULTS[nextProvider];
    if (preset) {
      const isKnownDefaultEndpoint =
        !aiEndpoint.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.endpoint && d.endpoint === aiEndpoint);
      if (isKnownDefaultEndpoint && preset.endpoint) {
        setAiEndpoint(preset.endpoint);
      }
      const isKnownDefaultModel =
        !aiModel.trim() ||
        Object.values(AI_PROVIDER_DEFAULTS).some((d) => d.model && d.model === aiModel);
      if (isKnownDefaultModel && preset.model) {
        setAiModel(preset.model);
      }
    }
  };

  const handleSaveAiConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.settings.update({
        aiProvider,
        aiEndpoint: aiEndpoint.trim(),
        aiModel: aiModel.trim(),
        aiApiKey: aiApiKey.trim(),
      });
      showToast(`${t('ai.title')} — ${t('common.save')}`, 'success');
    } catch {
      showToast(t('ai.title'), 'info');
    }
  };

  const handleToggleSidebarApp = async (id: string, enabled: boolean) => {
    const next = sidebarApps.map((a) => (a.id === id ? { ...a, enabled } : a));
    await api.settings.update({ sidebarApps: next });
  };

  const handleAddSidebarApp = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = appName.trim();
    let url = appUrl.trim();
    if (!name || !url) return;
    if (!/^https?:\/\//i.test(url)) url = `https://${url}`;
    const next: SidebarApp[] = [
      ...sidebarApps,
      { id: `app-${Date.now()}`, name, url, icon: 'globe', enabled: true },
    ];
    await api.settings.update({ sidebarApps: next });
    setAppName('');
    setAppUrl('');
    showToast(`${t('sidebarApps.title')}: ${name}`, 'success');
  };

  const handleDeleteSidebarApp = async (id: string) => {
    const next = sidebarApps.filter((a) => a.id !== id);
    await api.settings.update({ sidebarApps: next });
  };

  const handleUpdateNtpWidgets = async (patch: Partial<NtpWidgetConfig>) => {
    await api.settings.update({
      ntpWidgets: { ...ntpWidgets, ...patch },
    });
  };

  const handleSaveSession = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = sessionName.trim();
    if (!name) return;
    const openList = tabs
      .filter((tb) => !tb.isPrivate)
      .map((tb) => ({ url: tb.url, title: tb.title }));
    await api.sessions.save(name, openList);
    setSessionName('');
    await loadSessions();
    showToast(t('sessions.savedToast'), 'success');
  };

  const navItems: { id: SettingsSection; label: string; icon: React.ReactNode }[] = [
    { id: 'appearance', label: t('settings.appearance'), icon: <Palette className="w-4 h-4" /> },
    { id: 'performance', label: t('settings.performance'), icon: <Cpu className="w-4 h-4" /> },
    { id: 'privacy', label: t('settings.privacy'), icon: <Shield className="w-4 h-4" /> },
    { id: 'search', label: t('settings.search'), icon: <Search className="w-4 h-4" /> },
    { id: 'ai', label: t('ai.title'), icon: <Bot className="w-4 h-4" /> },
    { id: 'import', label: t('importer.title'), icon: <HardDriveDownload className="w-4 h-4" /> },
    { id: 'startup', label: t('settings.startup'), icon: <Power className="w-4 h-4" /> },
    { id: 'shortcuts', label: t('settings.shortcuts'), icon: <Keyboard className="w-4 h-4" /> },
    { id: 'about', label: t('settings.about'), icon: <Info className="w-4 h-4" /> },
  ];
  const hasPendingUpdate =
    updateState.status === 'available' || updateState.status === 'ready';

  const ecoModeLabels: Record<EcoMode, string> = {
    performance: t('eco.performance'),
    balanced: t('eco.balanced'),
    eco: t('eco.eco'),
    'ultra-eco': t('eco.ultraEco'),
  };

  const handleAddCustomEngine = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = engName.trim();
    const keyword = engKeyword.trim().replace(/^!/, '');
    const searchUrl = engUrl.trim();
    if (!name || !keyword || !searchUrl) return;
    const next: CustomSearchEngine[] = [
      ...customEngines,
      { id: `custom-${Date.now()}`, name, keyword, searchUrl },
    ];
    await api.settings.update({
      customSearchEngines: next,
    } as Partial<BrowserSettings>);
    setEngName('');
    setEngKeyword('');
    setEngUrl('');
    showToast(`${t('settings.addSearchEngine')}: ${name}`, 'success');
  };

  const handleDeleteCustomEngine = async (id: string) => {
    const next = customEngines.filter((c) => c.id !== id);
    const patch: Partial<BrowserSettings> = { customSearchEngines: next };
    if (settings.defaultSearchEngineId === id) {
      patch.defaultSearchEngineId = SEARCH_ENGINES[0].id;
    }
    await api.settings.update(patch);
  };

  const handleAddBlockRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const rule = customRule.trim();
    if (!rule) return;
    if (settings.shield.customBlocklist.includes(rule)) return;
    await api.security.updateShieldConfig({
      customBlocklist: [...settings.shield.customBlocklist, rule],
    });
    setCustomRule('');
    showToast(`${t('settings.addRule')}: ${rule}`, 'shield');
  };

  const handleAddForgetfulDomain = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeDomainInput(forgetfulInput);
    if (!normalized) return;
    if (forgetfulDomains.some((d) => d.trim().replace(/\.+$/, '').toLowerCase() === normalized)) {
      setForgetfulInput('');
      return;
    }
    try {
      const res = await toggleForgetfulDomain(normalized);
      setForgetfulInput('');
      if (res.enabled) {
        showToast(`${t('privacy.forgetfulTitle')}: ${res.domain || normalized}`, 'shield');
      }
    } catch {
      showToast(t('privacy.forgetfulTitle'), 'error');
    }
  };

  const handleBrowseDownloadDir = async () => {
    try {
      const result = await api.dialog.pickFolder(downloadDirInput.trim() || undefined);
      if (!result.canceled && result.path) {
        setDownloadDirInput(result.path);
        await api.settings.update({ downloadDirectory: result.path });
        showToast(t('settings.downloadDirectory'), 'success');
      }
    } catch {
      showToast(t('settings.downloadDirectory'), 'error');
    }
  };

  const defaultSidebarIds = new Set(DEFAULT_SIDEBAR_APPS.map((a) => a.id));

  return (
    <div
      className={`h-full flex bg-chrome-bg text-chrome overflow-hidden ${compact ? 'flex-col' : ''}`}
    >
      {/* Left Settings Nav */}
      <nav
        className={`${
          compact
            ? 'flex items-center gap-1 p-2 border-b border-chrome overflow-x-auto no-scrollbar shrink-0'
            : 'w-64 p-4 border-r border-chrome space-y-1 shrink-0 overflow-y-auto'
        }`}
      >
        {!compact && (
          <div className="flex items-center gap-2 px-2 pb-3 mb-2 border-b border-chrome">
            <Settings className="w-5 h-5 text-accent" />
            <span className="text-[15px] font-bold">{t('settings.title')}</span>
          </div>
        )}
        {navItems.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => setSection(item.id)}
            className={`flex items-center gap-2.5 px-3 py-2 rounded-xl text-[12px] font-medium shrink-0 transition-colors ${
              compact ? '' : 'w-full text-left'
            } ${
              section === item.id
                ? 'bg-accent-soft text-accent'
                : 'text-chrome-muted hover:text-chrome hover:bg-chrome-hover'
            }`}
          >
            {item.icon}
            <span className="truncate flex-1">{item.label}</span>
            {item.id === 'about' && hasPendingUpdate && (
              <span className="w-2 h-2 rounded-full bg-accent shrink-0" />
            )}
          </button>
        ))}
      </nav>

      {/* Main Content */}
      <div className="flex-1 overflow-y-auto p-6">
        <div className="max-w-2xl space-y-6">
          {section === 'appearance' && (
            <>
              <SectionTitle title={t('settings.appearance')} desc={t('settings.languageDesc')} />

              <SettingCard title={t('settings.languageTitle')}>
                <div className="grid grid-cols-2 sm:grid-cols-5 gap-2">
                  {languages.map((l) => (
                    <button
                      key={l.code}
                      type="button"
                      onClick={() => {
                        setLang(l.code);
                        showToast(`${t('common.language')}: ${l.nativeName}`, 'success');
                      }}
                      className={`flex items-center justify-center gap-1.5 py-2 px-3 rounded-xl border text-[12px] font-medium transition-colors ${
                        lang === l.code
                          ? 'border-accent bg-accent-soft text-accent font-semibold'
                          : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                      }`}
                    >
                      <Globe className="w-3.5 h-3.5" />
                      {l.nativeName}
                    </button>
                  ))}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.theme')}>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                  {(
                    [
                      {
                        id: 'dark',
                        label: t('settings.themeDark'),
                        bg: '#090a0f',
                        bar: '#0f1118',
                        card: '#161a25',
                      },
                      {
                        id: 'light',
                        label: t('settings.themeLight'),
                        bg: '#f4f5f8',
                        bar: '#ffffff',
                        card: '#e5e9f2',
                      },
                      {
                        id: 'midnight',
                        label: t('settings.themeMidnight'),
                        bg: '#000000',
                        bar: '#0a0b0f',
                        card: '#12141c',
                      },
                      {
                        id: 'system',
                        label: t('settings.themeSystem'),
                        bg: 'linear-gradient(135deg, #090a0f 50%, #f4f5f8 50%)',
                        bar: '#161a25',
                        card: '#6366f1',
                      },
                    ] as { id: ThemeMode; label: string; bg: string; bar: string; card: string }[]
                  ).map((th) => {
                    const active = settings.theme === th.id;
                    return (
                      <button
                        key={th.id}
                        type="button"
                        onClick={() => api.settings.update({ theme: th.id })}
                        className={`group flex flex-col gap-2 p-2 rounded-2xl border text-left transition-colors ${
                          active
                            ? 'border-accent bg-accent-soft'
                            : 'border-chrome bg-chrome-bg hover:border-[var(--aether-border-strong)]'
                        }`}
                      >
                        <div
                          className="w-full h-14 rounded-xl border border-black/15 overflow-hidden flex flex-col"
                          style={{ background: th.bg }}
                        >
                          <div
                            className="h-4 px-1.5 flex items-center gap-1"
                            style={{ backgroundColor: th.bar }}
                          >
                            <span className="w-1.5 h-1.5 rounded-full bg-rose-400/80" />
                            <span className="w-1.5 h-1.5 rounded-full bg-amber-400/80" />
                            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400/80" />
                            <span
                              className="ml-1 h-2 flex-1 rounded-sm opacity-70"
                              style={{ backgroundColor: th.card }}
                            />
                          </div>
                          <div className="flex-1 p-1.5 flex gap-1.5">
                            <div
                              className="w-1/3 rounded-md opacity-80"
                              style={{ backgroundColor: th.card }}
                            />
                            <div
                              className="flex-1 rounded-md opacity-60"
                              style={{ backgroundColor: th.card }}
                            />
                          </div>
                        </div>
                        <div className="flex items-center justify-between px-1">
                          <span
                            className={`text-[12px] font-medium ${active ? 'text-accent' : 'text-chrome'}`}
                          >
                            {th.label}
                          </span>
                          {active && <Check className="w-3.5 h-3.5 text-accent" />}
                        </div>
                      </button>
                    );
                  })}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.accentColor')}>
                <div className="flex items-center gap-3 flex-wrap">
                  {ACCENT_PRESETS.map((p) => {
                    const active = accentId === p.id;
                    return (
                      <button
                        key={p.id}
                        type="button"
                        onClick={() => setAccentId(p.id)}
                        title={p.label}
                        className="group flex flex-col items-center gap-1.5"
                      >
                        <span
                          className={`flex items-center justify-center w-8 h-8 rounded-full transition-transform ${
                            active
                              ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-[var(--aether-text)] scale-105'
                              : 'hover:scale-105 opacity-85 hover:opacity-100'
                          }`}
                          style={{ backgroundColor: p.hex }}
                        >
                          {active && <Check className="w-4 h-4 text-white stroke-[3]" />}
                        </span>
                        <span
                          className={`text-[10px] ${active ? 'text-chrome font-semibold' : 'text-chrome-muted'}`}
                        >
                          {p.label}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.layout')}>
                <SettingRow label={t('settings.tabBarLayout')}>
                  <select
                    value={settings.tabLayout}
                    onChange={(e) =>
                      api.settings.update({ tabLayout: e.target.value as 'horizontal' | 'vertical' })
                    }
                    className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
                  >
                    <option value="horizontal">{t('settings.tabHorizontal')}</option>
                    <option value="vertical">{t('settings.tabVertical')}</option>
                  </select>
                </SettingRow>
                <SettingRow label={t('settings.showBookmarksBar')}>
                  <ToggleSwitch
                    checked={settings.showBookmarksBar}
                    onChange={(v) => api.settings.update({ showBookmarksBar: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.compactMode')}>
                  <ToggleSwitch
                    checked={settings.compactMode}
                    onChange={(v) => api.settings.update({ compactMode: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.defaultZoom')}>
                  <select
                    aria-label={t('settings.defaultZoom')}
                    value={Number((settings.defaultZoomFactor ?? 1).toFixed(2))}
                    onChange={(e) =>
                      api.settings.update({ defaultZoomFactor: Number(e.target.value) })
                    }
                    className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px] tabular-nums"
                  >
                    {[0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5].map((zf) => (
                      <option key={zf} value={zf}>
                        {Math.round(zf * 100)}%
                      </option>
                    ))}
                  </select>
                </SettingRow>
              </SettingCard>

              <SettingCard title={t('tabs.newTab')}>
                <SettingRow label={t('newtab.quickDials')}>
                  <ToggleSwitch
                    checked={ntpWidgets.showSpeedDial}
                    onChange={(v) => handleUpdateNtpWidgets({ showSpeedDial: v })}
                  />
                </SettingRow>
                <SettingRow label={t('newtab.showClock')}>
                  <ToggleSwitch
                    checked={ntpWidgets.showClock}
                    onChange={(v) => handleUpdateNtpWidgets({ showClock: v })}
                  />
                </SettingRow>
                <SettingRow label={t('newtab.activeEco')}>
                  <ToggleSwitch
                    checked={ntpWidgets.showEcoStats}
                    onChange={(v) => handleUpdateNtpWidgets({ showEcoStats: v })}
                  />
                </SettingRow>
                <SettingRow label={t('newtab.adsBlocked')}>
                  <ToggleSwitch
                    checked={ntpWidgets.showShieldStats}
                    onChange={(v) => handleUpdateNtpWidgets({ showShieldStats: v })}
                  />
                </SettingRow>
                <SettingRow label={t('notes.title')}>
                  <ToggleSwitch
                    checked={ntpWidgets.showNotes}
                    onChange={(v) => handleUpdateNtpWidgets({ showNotes: v })}
                  />
                </SettingRow>
              </SettingCard>
            </>
          )}

          {section === 'performance' && (
            <>
              <SectionTitle title={t('settings.performance')} desc={t('settings.perfDesc')} />

              <SettingCard title={t('limiter.title')}>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="text-[12px] text-chrome-muted">{t('limiter.subtitle')}</div>
                  <button
                    type="button"
                    onClick={() => openInternalPage('performance')}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
                  >
                    <Activity className="w-3.5 h-3.5" />
                    {t('eco.openTaskManager')}
                  </button>
                </div>
              </SettingCard>

              <SettingCard title={t('settings.activeEcoProfile')}>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {(['performance', 'balanced', 'eco', 'ultra-eco'] as EcoMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      onClick={() => api.performance.setEcoMode(m)}
                      className={`py-2 px-3 rounded-xl border text-[12px] font-medium ${
                        settings.eco.mode === m
                          ? 'border-accent bg-accent-soft text-accent'
                          : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                      }`}
                    >
                      {ecoModeLabels[m]}
                    </button>
                  ))}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.fineGovernance')}>
                <SettingRow label={t('settings.hibernateAfter')}>
                  <select
                    value={settings.eco.hibernateAfterMinutes}
                    onChange={(e) =>
                      api.performance.updateEcoPolicy({
                        hibernateAfterMinutes: Number(e.target.value),
                      })
                    }
                    className="px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
                  >
                    <option value={0}>{t('common.never')}</option>
                    <option value={2}>2 {t('common.min')}</option>
                    <option value={5}>5 {t('common.min')}</option>
                    <option value={15}>15 {t('common.min')}</option>
                    <option value={30}>30 {t('common.min')}</option>
                    <option value={60}>60 {t('common.min')}</option>
                  </select>
                </SettingRow>
                <SettingRow label={t('perf.throttleBg')}>
                  <ToggleSwitch
                    checked={settings.eco.throttleBackgroundTabs}
                    onChange={(v) => api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })}
                  />
                </SettingRow>
                <SettingRow label={t('perf.blockHeavyMedia')}>
                  <ToggleSwitch
                    checked={settings.eco.blockHeavyMedia}
                    onChange={(v) => api.performance.updateEcoPolicy({ blockHeavyMedia: v })}
                  />
                </SettingRow>
                <SettingRow label={t('perf.aggressiveGc')}>
                  <ToggleSwitch
                    checked={settings.eco.aggressiveGc}
                    onChange={(v) => api.performance.updateEcoPolicy({ aggressiveGc: v })}
                  />
                </SettingRow>
                <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
                  <span className="flex items-center gap-2 flex-wrap">
                    <span>{t('settings.hwAccel')}</span>
                    <span className="px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-semibold">
                      {t('settings.restartRequired')}
                    </span>
                  </span>
                  <ToggleSwitch
                    checked={settings.eco.hardwareAcceleration}
                    onChange={(v) => api.performance.updateEcoPolicy({ hardwareAcceleration: v })}
                  />
                </div>
                <SettingRow label={t('settings.suspendMedia')}>
                  <ToggleSwitch
                    checked={settings.eco.suspendAudiolessBackgroundMedia}
                    onChange={(v) =>
                      api.performance.updateEcoPolicy({ suspendAudiolessBackgroundMedia: v })
                    }
                  />
                </SettingRow>
              </SettingCard>
            </>
          )}

          {section === 'privacy' && (
            <>
              <SectionTitle title={t('settings.privacy')} desc={t('settings.privacyDesc')} />

              {/* DNS-over-HTTPS (DoH) */}
              <SettingCard title={t('doh.title')}>
                <p className="text-[12px] text-chrome-muted -mt-1">{t('doh.desc')}</p>
                <SettingRow label={t('doh.title')}>
                  <ToggleSwitch
                    checked={Boolean(settings.shield.dohEnabled)}
                    onChange={(v) => api.security.updateShieldConfig({ dohEnabled: v })}
                  />
                </SettingRow>
                {settings.shield.dohEnabled && (
                  <div className="space-y-2.5 pt-1">
                    <SettingRow label={t('doh.provider')}>
                      <select
                        value={settings.shield.dohProvider || 'cloudflare'}
                        onChange={(e) =>
                          api.security.updateShieldConfig({ dohProvider: e.target.value })
                        }
                        className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px]"
                      >
                        <option value="cloudflare">{t('doh.cloudflare')}</option>
                        <option value="quad9">{t('doh.quad9')}</option>
                        <option value="mullvad">Mullvad DNS</option>
                        <option value="nextdns">{t('doh.nextdns')}</option>
                        <option value="adguard">{t('doh.adguard')}</option>
                        <option value="custom">{t('doh.custom')}</option>
                      </select>
                    </SettingRow>
                    {settings.shield.dohProvider === 'custom' && (
                      <div className="flex gap-2">
                        <input
                          value={dohCustomUrl}
                          onChange={(e) => setDohCustomUrl(e.target.value)}
                          placeholder={t('doh.customUrlPlaceholder')}
                          className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                        />
                        <button
                          type="button"
                          onClick={async () => {
                            await api.security.updateShieldConfig({
                              dohCustomUrl: dohCustomUrl.trim(),
                            });
                            showToast(t('doh.title'), 'shield');
                          }}
                          className="px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
                        >
                          {t('common.save')}
                        </button>
                      </div>
                    )}
                  </div>
                )}
              </SettingCard>

              {/* Shield Pro Protections */}
              <SettingCard title={t('settings.shieldProtections')}>
                <SettingRow label={t('settings.enableShield')}>
                  <ToggleSwitch
                    checked={settings.shield.enabled}
                    onChange={(v) => api.security.updateShieldConfig({ enabled: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.blockAds')}>
                  <ToggleSwitch
                    checked={settings.shield.blockAds}
                    onChange={(v) => api.security.updateShieldConfig({ blockAds: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.blockTrackers')}>
                  <ToggleSwitch
                    checked={settings.shield.blockTrackers}
                    onChange={(v) => api.security.updateShieldConfig({ blockTrackers: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.blockAnnoyances')}>
                  <ToggleSwitch
                    checked={Boolean(settings.shield.blockAnnoyances)}
                    onChange={(v) => api.security.updateShieldConfig({ blockAnnoyances: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.blockCookieBanners')}>
                  <ToggleSwitch
                    checked={Boolean(settings.shield.blockCookieBanners)}
                    onChange={(v) => api.security.updateShieldConfig({ blockCookieBanners: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.safeBrowsing')}>
                  <ToggleSwitch
                    checked={Boolean(settings.shield.safeBrowsing)}
                    onChange={(v) => api.security.updateShieldConfig({ safeBrowsing: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.blockPopups')}>
                  <ToggleSwitch
                    checked={Boolean(settings.shield.blockPopups)}
                    onChange={(v) => api.security.updateShieldConfig({ blockPopups: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.blockMiners')}>
                  <ToggleSwitch
                    checked={settings.shield.blockCryptominers}
                    onChange={(v) => api.security.updateShieldConfig({ blockCryptominers: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.httpsOnly')}>
                  <ToggleSwitch
                    checked={settings.shield.httpsOnly}
                    onChange={(v) => api.security.updateShieldConfig({ httpsOnly: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.antiFingerprint')}>
                  <ToggleSwitch
                    checked={settings.shield.antiFingerprint}
                    onChange={(v) => api.security.updateShieldConfig({ antiFingerprint: v })}
                  />
                </SettingRow>
                <SettingRow label={t('shield.block3pCookies')}>
                  <ToggleSwitch
                    checked={settings.shield.blockThirdPartyCookies}
                    onChange={(v) => api.security.updateShieldConfig({ blockThirdPartyCookies: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.stripTracking')}>
                  <ToggleSwitch
                    checked={settings.shield.stripTrackingParams}
                    onChange={(v) => api.security.updateShieldConfig({ stripTrackingParams: v })}
                  />
                </SettingRow>
              </SettingCard>

              {/* User-Agent Preset (with clean reset to "default") */}
              <SettingCard title={t('settings.userAgent')}>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {(
                    [
                      { id: 'default', label: t('settings.uaDefault') },
                      { id: 'chrome-win', label: 'Chrome Win' },
                      { id: 'chrome-mac', label: 'Chrome macOS' },
                      { id: 'mobile-ios', label: 'Mobile iOS' },
                    ] as { id: UserAgentPreset; label: string }[]
                  ).map((ua) => (
                    <button
                      key={ua.id}
                      type="button"
                      onClick={async () => {
                        await api.settings.update({
                          userAgentPreset: ua.id,
                        });
                        showToast(`${t('settings.userAgent')}: ${ua.label}`, 'shield');
                      }}
                      className={`py-2 px-3 rounded-xl border text-[12px] font-medium ${
                        userAgentPreset === ua.id
                          ? 'border-accent bg-accent-soft text-accent'
                          : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                      }`}
                    >
                      {ua.label}
                    </button>
                  ))}
                </div>
              </SettingCard>

              {/* Clear Data & Panic Burn */}
              <SettingCard title={t('settings.clearDataTitle')}>
                <div className="flex items-center justify-between gap-3">
                  <span className="text-[12px] text-chrome-muted">Ctrl+Shift+Delete</span>
                  <button
                    type="button"
                    onClick={() => setClearDataModalOpen(true)}
                    className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-rose-500/15 text-rose-400 hover:bg-rose-500/25 text-[12px] font-medium"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    {t('settings.clearDataBtn')}
                  </button>
                </div>

                <div className="pt-3 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="text-[12px] font-semibold text-rose-400 flex items-center gap-1.5">
                      <Flame className="w-3.5 h-3.5" />
                      {t('panic.title')}
                    </div>
                    <p className="text-[11px] text-chrome-muted mt-0.5">{t('panic.confirmDesc')}</p>
                  </div>
                  {panicConfirm ? (
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => setPanicConfirm(false)}
                        className="px-2.5 py-1.5 rounded-lg bg-chrome-elevated text-[12px]"
                      >
                        {t('common.cancel')}
                      </button>
                      <button
                        type="button"
                        disabled={burning}
                        onClick={handlePanicBurn}
                        className="px-3 py-1.5 rounded-lg bg-rose-600 text-white text-[12px] font-semibold disabled:opacity-50"
                      >
                        {burning ? t('panic.burning') : t('panic.button')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setPanicConfirm(true)}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--aether-danger-bg)] border border-rose-500/40 text-[var(--aether-danger-fg)] hover:bg-rose-600/30 text-[12px] font-semibold"
                    >
                      <Flame className="w-3.5 h-3.5" />
                      {t('panic.button')}
                    </button>
                  )}
                </div>
              </SettingCard>

              {/* Community Filter Lists */}
              <SettingCard title={t('filters.title')}>
                <div className="flex items-center justify-between gap-2 pb-1">
                  <span className="text-[12px] font-medium text-emerald-400 tabular-nums">
                    {filterStatus
                      ? t('filters.rulesActive', { count: filterStatus.totalRules.toLocaleString() })
                      : '—'}
                  </span>
                  <button
                    type="button"
                    disabled={updatingLists}
                    onClick={handleUpdateFilterLists}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${updatingLists ? 'animate-spin' : ''}`} />
                    {updatingLists ? t('filters.updating') : t('filters.updateBtn')}
                  </button>
                </div>
                {filterStatus && filterStatus.lists.length > 0 && (
                  <div className="divide-y divide-[var(--aether-border)] rounded-xl bg-chrome-bg border border-chrome overflow-hidden">
                    {filterStatus.lists.map((fl) => (
                      <div
                        key={fl.id}
                        className="flex items-center justify-between px-3 py-2 text-[12px]"
                      >
                        <span className="font-medium truncate">{fl.name}</span>
                        <span className="text-[11px] font-mono text-chrome-muted tabular-nums shrink-0">
                          {fl.ruleCount > 0 ? fl.ruleCount.toLocaleString() : t('common.active')}
                          {fl.updatedAt
                            ? ` · ${new Date(fl.updatedAt).toLocaleDateString()}`
                            : ''}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </SettingCard>

              {/* Forgetful Browsing (Auto-Burn Domains) */}
              <SettingCard title={t('privacy.forgetfulTitle')}>
                <p className="text-[12px] text-chrome-muted -mt-1">
                  {t('privacy.forgetfulDesc')}
                </p>
                <form onSubmit={handleAddForgetfulDomain} className="flex gap-2">
                  <input
                    value={forgetfulInput}
                    onChange={(e) => setForgetfulInput(e.target.value)}
                    placeholder={t('privacy.forgetfulPlaceholder')}
                    className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium shrink-0"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('common.add')}
                  </button>
                </form>
                {forgetfulDomains.length === 0 ? (
                  <p className="text-[11px] text-chrome-muted pt-1">
                    {t('privacy.forgetfulEmpty')}
                  </p>
                ) : (
                  <div className="flex flex-wrap gap-1.5 pt-2">
                    {forgetfulDomains.map((domain) => (
                      <span
                        key={domain}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] font-mono"
                      >
                        <Flame className="w-3 h-3 text-amber-400 shrink-0" />
                        <span>{domain}</span>
                        <button
                          type="button"
                          aria-label={`${t('common.delete')} ${domain}`}
                          onClick={() => void toggleForgetfulDomain(domain)}
                          className="text-chrome-muted hover:text-rose-400 ml-0.5"
                        >
                          ×
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </SettingCard>

              {/* Custom Blocklist */}
              <SettingCard title={t('settings.customBlocklist')}>
                <form onSubmit={handleAddBlockRule} className="flex gap-2">
                  <input
                    value={customRule}
                    onChange={(e) => setCustomRule(e.target.value)}
                    placeholder="ads.example.com"
                    className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    className="px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
                  >
                    {t('settings.addRule')}
                  </button>
                </form>
                {settings.shield.customBlocklist.length > 0 && (
                  <div className="flex flex-wrap gap-1.5 pt-2">
                    {settings.shield.customBlocklist.map((r) => (
                      <span
                        key={r}
                        className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-chrome-bg border border-chrome text-[11px] font-mono"
                      >
                        {r}
                        <button
                          type="button"
                          onClick={() =>
                            api.security.updateShieldConfig({
                              customBlocklist: settings.shield.customBlocklist.filter(
                                (x) => x !== r
                              ),
                            })
                          }
                          className="text-chrome-muted hover:text-rose-400"
                        >
                          ×
                        </button>
                      </span>
                    ))}
                  </div>
                )}
              </SettingCard>
            </>
          )}

          {section === 'search' && (
            <>
              <SectionTitle title={t('settings.search')} desc={t('settings.searchDesc')} />
              <SettingCard title={t('settings.defaultSearch')}>
                <div className="space-y-2">
                  {[...SEARCH_ENGINES, ...customEngines].map((engine) => {
                    const isCustom = customEngines.some((c) => c.id === engine.id);
                    return (
                      <div
                        key={engine.id}
                        role="button"
                        tabIndex={0}
                        onClick={() => api.settings.update({ defaultSearchEngineId: engine.id })}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            if (e.target !== e.currentTarget) return;
                            e.preventDefault();
                            api.settings.update({ defaultSearchEngineId: engine.id });
                          }
                        }}
                        className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border text-left cursor-pointer ${
                          settings.defaultSearchEngineId === engine.id
                            ? 'border-accent bg-accent-soft'
                            : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-[13px] font-semibold truncate">{engine.name}</div>
                          <div className="text-[11px] text-chrome-muted truncate">
                            {engine.searchUrl}
                          </div>
                        </div>
                        <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-chrome-surface border border-chrome shrink-0">
                          !{engine.keyword}
                        </span>
                        {isCustom && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              handleDeleteCustomEngine(engine.id);
                            }}
                            className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400 shrink-0"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.customSearch')}>
                <form onSubmit={handleAddCustomEngine} className="space-y-2">
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                    <input
                      required
                      value={engName}
                      onChange={(e) => setEngName(e.target.value)}
                      placeholder="Perplexity"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                    <input
                      required
                      value={engKeyword}
                      onChange={(e) => setEngKeyword(e.target.value)}
                      placeholder="px"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                    <input
                      required
                      value={engUrl}
                      onChange={(e) => setEngUrl(e.target.value)}
                      placeholder="https://...?q={query}"
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                  </div>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('settings.addSearchEngine')}
                  </button>
                </form>
              </SettingCard>
            </>
          )}

          {section === 'ai' && (
            <>
              <SectionTitle title={t('ai.title')} desc={t('settings.aiSubtitle')} />

              <SettingCard title={t('ai.provider')}>
                <form onSubmit={handleSaveAiConfig} className="space-y-3">
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    {[
                      { id: 'ollama', label: t('ai.providerOllama') },
                      { id: 'openai', label: t('ai.providerOpenAi') },
                      { id: 'anthropic', label: t('ai.providerAnthropic') },
                      { id: 'custom', label: t('doh.custom') },
                    ].map((prov) => (
                      <button
                        key={prov.id}
                        type="button"
                        onClick={() => handleProviderChange(prov.id)}
                        className={`px-3 py-2 rounded-xl border text-[12px] font-medium text-left transition-colors ${
                          aiProvider === prov.id
                            ? 'border-accent bg-accent-soft text-accent'
                            : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                        }`}
                      >
                        {prov.label}
                      </button>
                    ))}
                  </div>

                  <div className="space-y-2.5 pt-1">
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">{t('ai.endpoint')}</span>
                      <input
                        value={aiEndpoint}
                        onChange={(e) => setAiEndpoint(e.target.value)}
                        placeholder="http://127.0.0.1:11434"
                        className="w-full px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                      />
                    </label>
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">{t('ai.model')}</span>
                      <input
                        value={aiModel}
                        onChange={(e) => setAiModel(e.target.value)}
                        placeholder="llama3.2"
                        className="w-full px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                      />
                    </label>
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">{t('ai.apiKey')}</span>
                      <div className="flex gap-1.5">
                        <input
                          type={showApiKey ? 'text' : 'password'}
                          value={aiApiKey}
                          onChange={(e) => setAiApiKey(e.target.value)}
                          placeholder={aiProvider === 'ollama' ? '—' : 'sk-...'}
                          className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                        />
                        <button
                          type="button"
                          onClick={() => setShowApiKey((v) => !v)}
                          className="p-2 rounded-lg bg-chrome-bg border border-chrome text-chrome-muted hover:text-chrome"
                        >
                          {showApiKey ? (
                            <EyeOff className="w-3.5 h-3.5" />
                          ) : (
                            <Eye className="w-3.5 h-3.5" />
                          )}
                        </button>
                      </div>
                    </label>
                  </div>

                  <div className="flex justify-end pt-1">
                    <button
                      type="submit"
                      className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90"
                    >
                      <Save className="w-3.5 h-3.5" />
                      {t('common.save')}
                    </button>
                  </div>
                </form>
              </SettingCard>

              {/* Sidebar Apps Manager */}
              <SettingCard title={t('sidebarApps.title')}>
                <p className="text-[12px] text-chrome-muted -mt-1">{t('sidebarApps.desc')}</p>
                <div className="space-y-2">
                  {sidebarApps.map((app) => (
                    <div
                      key={app.id}
                      className="flex items-center justify-between gap-3 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[12px] font-semibold truncate flex items-center gap-1.5">
                          <PanelLeft className="w-3.5 h-3.5 text-accent shrink-0" />
                          {app.name}
                        </div>
                        <div className="text-[11px] text-chrome-muted truncate">{app.url}</div>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        {!defaultSidebarIds.has(app.id) && (
                          <button
                            type="button"
                            onClick={() => handleDeleteSidebarApp(app.id)}
                            className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )}
                        <ToggleSwitch
                          checked={app.enabled}
                          onChange={(v) => handleToggleSidebarApp(app.id, v)}
                        />
                      </div>
                    </div>
                  ))}
                </div>

                <form onSubmit={handleAddSidebarApp} className="pt-2 border-t border-chrome space-y-2">
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    <input
                      required
                      value={appName}
                      onChange={(e) => setAppName(e.target.value)}
                      placeholder={t('newtab.siteNamePlaceholder')}
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                    <input
                      required
                      value={appUrl}
                      onChange={(e) => setAppUrl(e.target.value)}
                      placeholder="https://..."
                      className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                    />
                  </div>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('sidebarApps.addCustom')}
                  </button>
                </form>
              </SettingCard>
            </>
          )}

          {section === 'import' && (
            <>
              <SectionTitle title={t('importer.title')} desc={t('importer.desc')} />

              <SettingCard title={t('importer.title')}>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="space-y-1">
                    <label className="flex items-center gap-1.5 text-[12px] cursor-pointer">
                      <input
                        type="checkbox"
                        checked={importBookmarks}
                        onChange={(e) => setImportBookmarks(e.target.checked)}
                        className="accent-[var(--aether-accent)]"
                      />
                      <span>{t('bookmarks.title')}</span>
                    </label>
                    <div className="text-[11px] text-chrome-muted">
                      {t('importer.bookmarksOnlyNote')}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={detectingBrowsers}
                    onClick={detectBrowsers}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50"
                  >
                    <RefreshCw
                      className={`w-3.5 h-3.5 ${detectingBrowsers ? 'animate-spin' : ''}`}
                    />
                    {t('importer.detectBtn')}
                  </button>
                </div>

                {lastImportResult && (
                  <div className="p-3 rounded-xl bg-[var(--aether-success-bg)] border border-emerald-500/35 text-[var(--aether-success-fg)] text-[12px]">
                    {t('importer.successToast', {
                      count: lastImportResult.bookmarksImported,
                      skipped: lastImportResult.skippedDuplicates,
                    })}
                  </div>
                )}

                {detectedBrowsers.length === 0 ? (
                  <div className="py-8 text-center text-[12px] text-chrome-muted">
                    {t('importer.noneFound')}
                  </div>
                ) : (
                  <div className="space-y-2">
                    {detectedBrowsers.map((b) => {
                      const busy = importingBrowserId === b.id;
                      return (
                        <div
                          key={`${b.id}-${b.profilePath}`}
                          className="flex flex-wrap items-center justify-between gap-3 p-3 rounded-xl bg-chrome-bg border border-chrome"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="text-[13px] font-semibold flex items-center gap-2">
                              <Globe className="w-4 h-4 text-accent shrink-0" />
                              <span className="truncate">{b.name}</span>
                            </div>
                            <div className="text-[11px] text-chrome-muted truncate">
                              {t('importer.bookmarksCount', { count: b.bookmarkCountEstimate })} ·{' '}
                              {b.profilePath}
                            </div>
                          </div>
                          <button
                            type="button"
                            disabled={busy || importingBrowserId !== null}
                            onClick={() => handleRunImport(b)}
                            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent text-white text-[12px] font-semibold hover:opacity-90 disabled:opacity-50 shrink-0"
                          >
                            <Download className={`w-3.5 h-3.5 ${busy ? 'animate-spin' : ''}`} />
                            {busy ? t('importer.importing') : t('importer.importBtn')}
                          </button>
                        </div>
                      );
                    })}
                  </div>
                )}
              </SettingCard>
            </>
          )}

          {section === 'startup' && (
            <>
              <SectionTitle title={t('settings.startup')} desc={t('settings.startupDesc')} />
              <SettingCard title={t('settings.sessionBehavior')}>
                <SettingRow label={t('settings.restoreSession')}>
                  <ToggleSwitch
                    checked={settings.restoreSessionOnStartup}
                    onChange={(v) => api.settings.update({ restoreSessionOnStartup: v })}
                  />
                </SettingRow>
                <SettingRow label={t('settings.askDownload')}>
                  <ToggleSwitch
                    checked={settings.askWhereToSave}
                    onChange={(v) => api.settings.update({ askWhereToSave: v })}
                  />
                </SettingRow>
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    api.settings.update({ downloadDirectory: downloadDirInput.trim() });
                    showToast(t('settings.downloadDirectory'), 'success');
                  }}
                  className="pt-1 space-y-1.5"
                >
                  <label className="block text-[12px] text-chrome-muted">
                    {t('settings.downloadDirectory')}
                  </label>
                  <div className="flex gap-2">
                    <input
                      value={downloadDirInput}
                      onChange={(e) => setDownloadDirInput(e.target.value)}
                      onBlur={() => {
                        if (downloadDirInput.trim() !== (settings.downloadDirectory ?? '')) {
                          api.settings.update({ downloadDirectory: downloadDirInput.trim() });
                        }
                      }}
                      placeholder={t('settings.downloadDirectoryPlaceholder')}
                      className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                    />
                    <button
                      type="button"
                      onClick={() => void handleBrowseDownloadDir()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium shrink-0"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                      {t('settings.browseFolder')}
                    </button>
                    <button
                      type="submit"
                      className="px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium shrink-0"
                    >
                      {t('common.save')}
                    </button>
                  </div>
                </form>
              </SettingCard>

              {/* Tab Islands & Mouse Gestures */}
              <SettingCard title={t('islands.title')}>
                <SettingRow label={t('islands.autoGroup')}>
                  <ToggleSwitch
                    checked={Boolean(settings.autoTabIslands)}
                    onChange={(v) => api.settings.update({ autoTabIslands: v })}
                  />
                </SettingRow>
                <p className="text-[11px] text-chrome-muted flex items-center gap-1.5">
                  <Layers className="w-3.5 h-3.5 text-accent shrink-0" />
                  {t('islands.autoGroupDesc')}
                </p>
              </SettingCard>

              <SettingCard title={t('gestures.title')}>
                <SettingRow label={t('gestures.enable')}>
                  <ToggleSwitch
                    checked={Boolean(settings.mouseGesturesEnabled)}
                    onChange={(v) => api.settings.update({ mouseGesturesEnabled: v })}
                  />
                </SettingRow>
                <p className="text-[11px] text-chrome-muted flex items-center gap-1.5">
                  <MousePointerClick className="w-3.5 h-3.5 text-accent shrink-0" />
                  {t('gestures.hint')}
                </p>
                {settings.mouseGesturesEnabled && (
                  <div className="grid grid-cols-2 gap-1.5 pt-1 text-[11px] text-chrome-muted">
                    <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
                      {t('gestures.back')}
                    </div>
                    <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
                      {t('gestures.forward')}
                    </div>
                    <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
                      {t('gestures.closeTab')}
                    </div>
                    <div className="px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome">
                      {t('gestures.newTab')}
                    </div>
                  </div>
                )}
              </SettingCard>

              {/* Saved Sessions */}
              <SettingCard title={t('sessions.title')}>
                <form onSubmit={handleSaveSession} className="flex gap-2">
                  <input
                    required
                    value={sessionName}
                    onChange={(e) => setSessionName(e.target.value)}
                    placeholder={t('sessions.namePlaceholder')}
                    className="flex-1 px-3 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                  />
                  <button
                    type="submit"
                    className="px-3 py-1.5 rounded-lg bg-accent text-white text-[12px] font-medium shrink-0"
                  >
                    {t('sessions.saveCurrent')}
                  </button>
                </form>
                {sessions.length === 0 ? (
                  <div className="text-[12px] text-chrome-muted py-2">{t('sessions.empty')}</div>
                ) : (
                  <div className="space-y-1.5 pt-1">
                    {sessions.map((s) => (
                      <div
                        key={s.id}
                        className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-chrome-bg border border-chrome"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-[12px] font-semibold truncate">{s.name}</div>
                          <div className="text-[10px] text-chrome-muted">
                            {t('workspace.tabsCount', { count: s.tabs.length })} ·{' '}
                            {new Date(s.createdAt).toLocaleDateString()}
                          </div>
                        </div>
                        <div className="flex items-center gap-1.5 shrink-0">
                          <button
                            type="button"
                            onClick={async () => {
                              await api.sessions.restore(s.id);
                              showToast(t('sessions.restoredToast'), 'success');
                            }}
                            className="px-2.5 py-1 rounded-lg bg-accent-soft text-accent text-[11px] font-medium"
                          >
                            {t('sessions.restore')}
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              await api.sessions.delete(s.id);
                              await loadSessions();
                            }}
                            className="p-1 rounded hover:bg-rose-500/20 text-chrome-muted hover:text-rose-400"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </SettingCard>
            </>
          )}

          {section === 'shortcuts' && (
            <>
              <SectionTitle title={t('settings.shortcuts')} desc={t('settings.shortcutsDesc')} />
              {(
                [
                  {
                    category: t('settings.scCatTabs'),
                    items: [
                      { label: t('settings.scNewTab'), accelerator: 'Ctrl+T' },
                      { label: t('settings.scCloseTab'), accelerator: 'Ctrl+W / Ctrl+F4' },
                      { label: t('settings.scReopenTab'), accelerator: 'Ctrl+Shift+T' },
                      { label: t('settings.scNextPrev'), accelerator: 'Ctrl+Tab / Ctrl+Shift+Tab' },
                      { label: t('settings.scJump18'), accelerator: 'Ctrl+1 .. Ctrl+8' },
                      { label: t('settings.scJump9'), accelerator: 'Ctrl+9' },
                      { label: t('settings.scTabSearch'), accelerator: 'Ctrl+Shift+A' },
                      { label: t('settings.scVisualSwitcher'), accelerator: 'Ctrl+Shift+Y' },
                      { label: t('settings.scHibernate'), accelerator: 'Ctrl+Shift+E' },
                    ],
                  },
                  {
                    category: t('settings.scCatNav'),
                    items: [
                      { label: t('settings.scFocusOmnibox'), accelerator: 'Ctrl+L / Alt+D / F6' },
                      { label: t('settings.scReload'), accelerator: 'Ctrl+R / F5' },
                      { label: t('settings.scHardReload'), accelerator: 'Ctrl+Shift+R / Ctrl+F5' },
                      { label: t('settings.scBackForward'), accelerator: 'Alt+Left / Alt+Right' },
                      { label: t('settings.scHome'), accelerator: 'Alt+Home' },
                      { label: t('settings.scEscape'), accelerator: 'Escape' },
                    ],
                  },
                  {
                    category: t('settings.scCatView'),
                    items: [
                      {
                        label: t('settings.scCommandPalette'),
                        accelerator: 'Ctrl+K / Ctrl+Shift+P',
                      },
                      { label: t('settings.scSplitView'), accelerator: 'Ctrl+\\' },
                      { label: t('settings.scSidebar'), accelerator: 'Ctrl+B' },
                      { label: t('settings.scBookmarksBar'), accelerator: 'Ctrl+Shift+B' },
                      { label: t('settings.scVerticalTabs'), accelerator: 'Ctrl+Shift+V' },
                      { label: t('settings.scReaderMode'), accelerator: 'Ctrl+Alt+R' },
                      { label: t('settings.scZenMode'), accelerator: 'Alt+Z' },
                      { label: t('settings.scZoom'), accelerator: 'Ctrl+= / Ctrl+- / Ctrl+0' },
                      { label: t('settings.scFullscreen'), accelerator: 'F11' },
                    ],
                  },
                  {
                    category: t('settings.scCatTools'),
                    items: [
                      { label: t('settings.scFind'), accelerator: 'Ctrl+F' },
                      { label: t('settings.scBookmark'), accelerator: 'Ctrl+D' },
                      { label: t('settings.scCleanUrl'), accelerator: 'Ctrl+Shift+C' },
                      { label: t('settings.scHistory'), accelerator: 'Ctrl+H' },
                      { label: t('settings.scDownloads'), accelerator: 'Ctrl+J' },
                      { label: t('settings.scSettings'), accelerator: 'Ctrl+,' },
                      { label: t('settings.scScreenshot'), accelerator: 'Ctrl+Shift+S' },
                      { label: t('settings.scPrint'), accelerator: 'Ctrl+P' },
                      { label: t('settings.scViewSource'), accelerator: 'Ctrl+U' },
                      { label: t('settings.scDevTools'), accelerator: 'F12 / Ctrl+Shift+I' },
                      { label: t('settings.scPrivateTab'), accelerator: 'Ctrl+Shift+N' },
                      { label: t('settings.scShield'), accelerator: 'Ctrl+Shift+U' },
                      { label: t('settings.scClearData'), accelerator: 'Ctrl+Shift+Delete' },
                    ],
                  },
                ] as const
              ).map((group) => (
                <div
                  key={group.category}
                  className="rounded-2xl bg-chrome-surface border border-chrome overflow-hidden"
                >
                  <div className="px-4 py-2 bg-chrome-elevated border-b border-chrome text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
                    {group.category}
                  </div>
                  <div className="divide-y divide-[var(--aether-border)]">
                    {group.items.map((sc) => (
                      <div
                        key={sc.label}
                        className="flex items-center justify-between gap-4 px-4 py-2.5 text-[12px]"
                      >
                        <span>{sc.label}</span>
                        <kbd className="px-2 py-0.5 rounded bg-chrome-bg border border-chrome font-mono text-[11px] text-accent shrink-0">
                          {sc.accelerator}
                        </kbd>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </>
          )}

          {section === 'about' && (
            <>
              <SectionTitle
                title={t('settings.about')}
                desc={t('updater.sectionDesc')}
              />

              <SettingCard title={t('updater.cardTitle')}>
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2">
                      <span className="text-[15px] font-bold">
                        Aether Browser v{updateState.currentVersion || APP_VERSION}
                      </span>
                      <span
                        className={`px-2 py-0.5 rounded-full text-[11px] font-semibold ${
                          updateState.status === 'available' || updateState.status === 'ready'
                            ? 'bg-accent-soft text-accent'
                            : updateState.status === 'error'
                              ? 'bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)]'
                              : updateState.status === 'up-to-date'
                                ? 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]'
                                : 'bg-chrome-elevated text-chrome-muted'
                        }`}
                      >
                        {updateState.status === 'checking'
                          ? t('updater.statusChecking')
                          : updateState.status === 'available'
                            ? t('updater.availableTitle', {
                                version: updateState.latestVersion ?? '',
                              })
                            : updateState.status === 'downloading'
                              ? t('updater.downloadingTitle', {
                                  version: updateState.latestVersion ?? '',
                                })
                              : updateState.status === 'ready'
                                ? t('updater.readyTitle', {
                                    version: updateState.latestVersion ?? '',
                                  })
                                : updateState.status === 'up-to-date'
                                  ? t('updater.statusUpToDate')
                                  : updateState.status === 'error'
                                    ? t('updater.statusError')
                                    : t('updater.statusIdle')}
                      </span>
                    </div>
                    {updateState.checkedAt ? (
                      <div className="text-[11px] text-chrome-muted">
                        {t('updater.lastChecked', {
                          time: new Date(updateState.checkedAt).toLocaleString(),
                        })}
                      </div>
                    ) : null}
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={
                        updateState.status === 'checking' ||
                        updateState.status === 'downloading'
                      }
                      onClick={() => void checkForUpdates()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-elevated border border-chrome hover:bg-chrome-hover text-[12px] font-medium disabled:opacity-50"
                    >
                      <RefreshCw
                        className={`w-3.5 h-3.5 ${
                          updateState.status === 'checking' ? 'animate-spin' : ''
                        }`}
                      />
                      {t('updater.checkNow')}
                    </button>

                    {(updateState.status === 'available' ||
                      (updateState.status === 'error' && Boolean(updateState.downloadUrl))) && (
                      <button
                        type="button"
                        onClick={() => void downloadUpdate()}
                        className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-white text-[12px] font-semibold"
                      >
                        <ArrowDownToLine className="w-3.5 h-3.5" />
                        {t('updater.downloadBtn')}
                      </button>
                    )}

                    {updateState.status === 'ready' && (
                      <button
                        type="button"
                        onClick={() => void installAndRestart()}
                        className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-accent hover:opacity-90 text-white text-[12px] font-semibold"
                      >
                        <Sparkles className="w-3.5 h-3.5" />
                        {t('updater.restartBtn')}
                      </button>
                    )}
                  </div>
                </div>

                {updateState.status === 'downloading' && (
                  <div className="space-y-1.5 pt-2">
                    <div className="flex items-center justify-between text-[11px] text-chrome-muted tabular-nums">
                      <span>
                        {formatBytes(updateState.downloadedBytes)} /{' '}
                        {updateState.totalBytes > 0 ? formatBytes(updateState.totalBytes) : '—'}
                      </span>
                      <span>{updateState.percent}%</span>
                    </div>
                    <div className="w-full h-2 rounded-full bg-chrome-bg border border-chrome overflow-hidden">
                      <div
                        className="h-full bg-accent transition-[width] duration-200"
                        style={{ width: `${Math.min(100, Math.max(4, updateState.percent))}%` }}
                      />
                    </div>
                  </div>
                )}

                {updateState.status === 'ready' && updateState.sha256Verified && (
                  <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[12px] font-medium">
                    <CheckCircle2 className="w-4 h-4 shrink-0" />
                    <span>{t('updater.shaVerified')}</span>
                  </div>
                )}

                {updateState.status === 'error' && updateState.error && (
                  <div className="px-3 py-2 rounded-xl bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[12px]">
                    {updateState.error}
                  </div>
                )}

                <SettingRow label={t('updater.autoCheckLabel')}>
                  <ToggleSwitch
                    checked={settings.autoCheckUpdates !== false}
                    onChange={(v) => api.settings.update({ autoCheckUpdates: v })}
                  />
                </SettingRow>
              </SettingCard>

              {updateState.releaseNotes && (
                <SettingCard
                  title={
                    updateState.releaseName ||
                    `v${updateState.latestVersion ?? APP_VERSION}`
                  }
                >
                  <pre className="whitespace-pre-wrap font-sans text-[12px] leading-relaxed text-chrome-muted max-h-60 overflow-y-auto">
                    {updateState.releaseNotes}
                  </pre>
                </SettingCard>
              )}

              <SettingCard title={t('updater.linksTitle')}>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <span className="text-[12px] text-chrome-muted">
                    github.com/MuharremDidici/aether-browser
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      api.tabs.create({
                        url:
                          updateState.releaseUrl ||
                          'https://github.com/MuharremDidici/aether-browser/releases',
                        activate: true,
                      })
                    }
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-chrome-bg border border-chrome hover:bg-chrome-hover text-[12px] font-medium"
                  >
                    <ExternalLink className="w-3.5 h-3.5" />
                    {t('updater.viewReleases')}
                  </button>
                </div>
              </SettingCard>
            </>
          )}
        </div>
      </div>
    </div>
  );
};

const SectionTitle: React.FC<{ title: string; desc: string }> = ({ title, desc }) => (
  <div>
    <h2 className="text-lg font-bold">{title}</h2>
    <p className="text-[12px] text-chrome-muted">{desc}</p>
  </div>
);

const SettingCard: React.FC<{ title: string; children: React.ReactNode }> = ({
  title,
  children,
}) => (
  <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3">
    <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">
      {title}
    </div>
    {children}
  </div>
);

const SettingRow: React.FC<{ label: string; children: React.ReactNode }> = ({ label, children }) => (
  <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
    <span>{label}</span>
    {children}
  </div>
);
