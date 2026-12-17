import React, { Suspense, lazy, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  Bot,
  Check,
  Cpu,
  HardDriveDownload,
  Info,
  Keyboard,
  Palette,
  Plus,
  Power,
  RefreshCw,
  Search,
  Settings,
  Shield,
  Trash2,
  X,
} from 'lucide-react';
import { DEFAULT_NTP_WIDGETS, SEARCH_ENGINES } from '@shared/constants';
import type {
  BrowserSettings,
  CustomSearchEngine,
  EcoMode,
  NtpWidgetConfig,
} from '@shared/types';
import {
  useApi,
  useAppUpdate,
  useSettingsCore,
  useTabsCore,
  useToast,
} from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { fuzzyMatch } from '../../utils/format';
import { ToggleSwitch } from '../ToggleSwitch';
import { ThemeAppearanceSection } from '../settings/ThemeAppearanceSection';
import { SectionTitle, SettingCard, SettingRow } from '../settings/SettingsPrimitives';

const PrivacySecuritySection = lazy(() =>
  import('../settings/PrivacySecuritySection').then((m) => ({
    default: m.PrivacySecuritySection,
  }))
);
const StartupSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.StartupSection,
  }))
);
const UpdaterAboutSection = lazy(() =>
  import('../settings/StartupUpdaterSection').then((m) => ({
    default: m.UpdaterAboutSection,
  }))
);
const AiAssistantSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.AiAssistantSection,
  }))
);
const BrowserImporterSection = lazy(() =>
  import('../settings/AiImportSection').then((m) => ({
    default: m.BrowserImporterSection,
  }))
);
const ShortcutsSection = lazy(() =>
  import('../settings/ShortcutsSection').then((m) => ({
    default: m.ShortcutsSection,
  }))
);
const SyncSection = lazy(() =>
  import('../settings/SyncSection').then((m) => ({
    default: m.SyncSection,
  }))
);

const SectionFallback: React.FC = () => (
  <div className="py-12 flex items-center justify-center">
    <div className="w-5 h-5 rounded-full border-2 border-[var(--aether-accent)] border-t-transparent animate-spin" />
  </div>
);

export type SettingsSection =
  | 'appearance'
  | 'performance'
  | 'privacy'
  | 'sync'
  | 'search'
  | 'ai'
  | 'import'
  | 'startup'
  | 'shortcuts'
  | 'about';

const VALID_SETTINGS_SECTIONS = new Set<SettingsSection>([
  'appearance',
  'performance',
  'privacy',
  'sync',
  'search',
  'ai',
  'import',
  'startup',
  'shortcuts',
  'about',
]);

export const SettingsPage: React.FC<{
  compact?: boolean;
  initialSection?: SettingsSection;
  url?: string;
}> = ({ compact = false, initialSection, url: propUrl }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { updateState } = useAppUpdate();
  const { activeTab, openInternalPage } = useTabsCore();
  const { t } = useI18n();

  const customEngines: CustomSearchEngine[] = settings.customSearchEngines ?? [];
  const ntpWidgets: NtpWidgetConfig = settings.ntpWidgets ?? DEFAULT_NTP_WIDGETS;

  const [section, setSection] = useState<SettingsSection>(initialSection ?? 'appearance');
  const [settingsSearch, setSettingsSearch] = useState('');
  const [engName, setEngName] = useState('');
  const [engKeyword, setEngKeyword] = useState('');
  const [engUrl, setEngUrl] = useState('');
  const [confirmDeleteEngineId, setConfirmDeleteEngineId] = useState<string | null>(null);
  const [justSaved, setJustSaved] = useState(false);
  const savedTimerRef = useRef<number | null>(null);
  const lastHandledUrlRef = useRef<string | null>(null);
  const contentScrollRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    return () => {
      if (savedTimerRef.current !== null) {
        window.clearTimeout(savedTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    contentScrollRef.current?.scrollTo({ top: 0 });
  }, [section]);

  const flashSaved = () => {
    setJustSaved(true);
    if (savedTimerRef.current !== null) {
      window.clearTimeout(savedTimerRef.current);
    }
    savedTimerRef.current = window.setTimeout(() => {
      setJustSaved(false);
      savedTimerRef.current = null;
    }, 1800);
  };

  useEffect(() => {
    if (initialSection) {
      setSection(initialSection);
    }
  }, [initialSection]);

  // Also react if the active tab or routed URL navigates to aether://settings?section=...
  useEffect(() => {
    const rawUrl = propUrl ?? (!compact ? activeTab?.url : undefined);
    if (!rawUrl) return;
    const navKey = `${rawUrl}::${activeTab?.id ?? ''}::${activeTab?.lastActiveAt ?? ''}`;
    if (lastHandledUrlRef.current === navKey) return;
    if (!rawUrl.toLowerCase().startsWith('aether://settings')) return;
    lastHandledUrlRef.current = navKey;
    const qIdx = rawUrl.indexOf('?');
    if (qIdx === -1) return;
    const params = new URLSearchParams(rawUrl.slice(qIdx + 1).split('#')[0]);
    const sec = params.get('section') as SettingsSection | null;
    if (sec && VALID_SETTINGS_SECTIONS.has(sec)) {
      setSection(sec);
    }
  }, [propUrl, activeTab?.url, activeTab?.id, activeTab?.lastActiveAt, compact]);

  const runSettingUpdate = async (action: () => Promise<unknown>) => {
    try {
      await action();
      flashSaved();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleUpdateNtpWidgets = async (patch: Partial<NtpWidgetConfig>) => {
    await runSettingUpdate(() =>
      api.settings.update({
        ntpWidgets: { ...ntpWidgets, ...patch },
      })
    );
  };

  const navItems: {
    id: SettingsSection;
    label: string;
    icon: React.ReactNode;
    keywords: string;
  }[] = useMemo(
    () => [
      {
        id: 'appearance',
        label: t('settings.appearance'),
        icon: <Palette className="w-4 h-4" />,
        keywords: [
          t('settings.appearanceDesc'),
          t('settings.theme'),
          t('settings.accentColor'),
          t('settings.languageTitle'),
          t('settings.compactMode'),
          t('settings.highContrast'),
          t('settings.themeSchedule'),
          t('settings.tabBarLayout'),
          t('settings.showBookmarksBar'),
          t('settings.defaultZoom'),
          t('settings.ntpBackdrop'),
          t('ntp.customWallpaper'),
          'theme accent dark light midnight nord paper font zoom',
        ].join(' '),
      },
      {
        id: 'performance',
        label: t('settings.performance'),
        icon: <Cpu className="w-4 h-4" />,
        keywords: [
          t('settings.perfDesc'),
          t('limiter.title'),
          t('settings.activeEcoProfile'),
          t('settings.hibernateAfter'),
          t('perf.throttleBg'),
          t('perf.blockHeavyMedia'),
          t('perf.aggressiveGc'),
          t('settings.hwAccel'),
          t('settings.suspendMedia'),
          'cpu ram memory hibernate eco gpu hardware acceleration',
        ].join(' '),
      },
      {
        id: 'privacy',
        label: t('settings.privacy'),
        icon: <Shield className="w-4 h-4" />,
        keywords: [
          t('settings.privacyDesc'),
          t('tunnel.settingsTitle'),
          t('doh.title'),
          t('settings.shieldProtections'),
          t('settings.userAgent'),
          t('settings.clearDataTitle'),
          t('panic.title'),
          t('filters.title'),
          t('privacy.forgetfulTitle'),
          t('settings.customBlocklist'),
          'tor dpi dns shield ads trackers cookies fingerprint easylist',
        ].join(' '),
      },
      {
        id: 'sync',
        label: t('settings.sync'),
        icon: <RefreshCw className="w-4 h-4" />,
        keywords: [
          t('sync.title'),
          t('sync.desc'),
          t('sync.bundleCardTitle'),
          t('sync.byosCardTitle'),
          'sync e2ee zero-knowledge passphrase recovery aethersync byos bookmarks workspaces',
        ].join(' '),
      },
      {
        id: 'search',
        label: t('settings.search'),
        icon: <Search className="w-4 h-4" />,
        keywords: [
          t('settings.searchDesc'),
          t('settings.defaultSearch'),
          t('settings.customSearch'),
          'duckduckgo google brave startpage kagi wikipedia bang keyword',
        ].join(' '),
      },
      {
        id: 'ai',
        label: t('ai.title'),
        icon: <Bot className="w-4 h-4" />,
        keywords: [
          t('settings.aiSubtitle'),
          t('ai.provider'),
          t('ai.endpoint'),
          t('ai.model'),
          t('ai.apiKey'),
          t('sidebarApps.title'),
          'ollama openai anthropic claude llm chat sidebar whatsapp telegram discord',
        ].join(' '),
      },
      {
        id: 'import',
        label: t('importer.title'),
        icon: <HardDriveDownload className="w-4 h-4" />,
        keywords: [
          t('importer.desc'),
          t('importer.bookmarks'),
          t('importer.history'),
          t('importer.passwordsCsv'),
          'chrome edge firefox bitwarden csv import migrate',
        ].join(' '),
      },
      {
        id: 'startup',
        label: t('settings.startup'),
        icon: <Power className="w-4 h-4" />,
        keywords: [
          t('settings.startupDesc'),
          t('settings.restoreSession'),
          t('settings.newTabPage'),
          t('settings.homepageUrl'),
          t('settings.askDownload'),
          t('settings.downloadDirectory'),
          t('islands.title'),
          t('gestures.title'),
          t('sessions.title'),
          'startup homepage session downloads directory islands gestures',
        ].join(' '),
      },
      {
        id: 'shortcuts',
        label: t('settings.shortcuts'),
        icon: <Keyboard className="w-4 h-4" />,
        keywords: [
          t('settings.shortcutsDesc'),
          t('settings.scCatTabs'),
          t('settings.scCatNav'),
          t('settings.scCatView'),
          t('settings.scCatTools'),
          'keyboard shortcut keybinding ctrl alt shift',
        ].join(' '),
      },
      {
        id: 'about',
        label: t('settings.about'),
        icon: <Info className="w-4 h-4" />,
        keywords: [
          t('updater.sectionDesc'),
          t('updater.cardTitle'),
          t('installer.title'),
          t('updater.releaseNotes') || 'release notes',
          'version update github sha256 windows default browser install',
        ].join(' '),
      },
    ],
    [t]
  );

  const filteredNavItems = useMemo(() => {
    const q = settingsSearch.trim();
    if (!q) return navItems;
    return navItems
      .map((item) => ({
        item,
        score: Math.max(fuzzyMatch(q, item.label) * 2, fuzzyMatch(q, item.keywords)),
      }))
      .filter((entry) => entry.score > 0)
      .sort((a, b) => b.score - a.score)
      .map((entry) => entry.item);
  }, [navItems, settingsSearch]);

  // When searching, auto-focus the top matching section if current section is filtered out
  useEffect(() => {
    if (!settingsSearch.trim()) return;
    if (filteredNavItems.length > 0 && !filteredNavItems.some((item) => item.id === section)) {
      const first = filteredNavItems[0];
      if (first) setSection(first.id);
    }
  }, [settingsSearch, filteredNavItems, section]);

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
    const keyword = engKeyword.trim().replace(/^[!@]+/, '');
    const searchUrl = engUrl.trim();
    if (!name || !keyword || !searchUrl) {
      showToast(t('settings.invalidSearchUrl'), 'error');
      return;
    }
    if (!/^[a-z0-9_-]+$/i.test(keyword)) {
      showToast(t('settings.invalidSearchUrl'), 'error');
      return;
    }
    if (!/^https?:\/\/.+$/i.test(searchUrl) || !searchUrl.includes('{query}')) {
      showToast(t('settings.invalidSearchUrl'), 'error');
      return;
    }
    try {
      const parsed = new URL(searchUrl.replace('{query}', 'test'));
      if (!parsed.hostname) {
        showToast(t('settings.invalidSearchUrl'), 'error');
        return;
      }
    } catch {
      showToast(t('settings.invalidSearchUrl'), 'error');
      return;
    }

    const allEngines = [...SEARCH_ENGINES, ...customEngines];
    const hasDuplicate = allEngines.some(
      (eng) =>
        eng.keyword.toLowerCase() === keyword.toLowerCase() ||
        eng.name.toLowerCase() === name.toLowerCase()
    );
    if (hasDuplicate) {
      showToast(t('settings.engineDuplicate'), 'error');
      return;
    }

    const next: CustomSearchEngine[] = [
      ...customEngines,
      { id: `custom-${Date.now()}`, name, keyword, searchUrl },
    ];
    try {
      await api.settings.update({
        customSearchEngines: next,
      } as Partial<BrowserSettings>);
      setEngName('');
      setEngKeyword('');
      setEngUrl('');
      flashSaved();
      showToast(`${t('settings.addSearchEngine')}: ${name}`, 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDeleteCustomEngine = async (id: string) => {
    const next = customEngines.filter((c) => c.id !== id);
    const patch: Partial<BrowserSettings> = { customSearchEngines: next };
    if (settings.defaultSearchEngineId === id) {
      patch.defaultSearchEngineId = SEARCH_ENGINES[0]?.id ?? 'duckduckgo';
    }
    setConfirmDeleteEngineId(null);
    await runSettingUpdate(() => api.settings.update(patch));
  };

  return (
    <div
      className={`h-full flex bg-chrome-bg text-chrome overflow-hidden ${
        compact ? 'flex-col' : 'flex-col md:flex-row'
      }`}
    >
      {/* Left Settings Nav (WinUI 3 fixed 240px rail) */}
      <nav
        aria-label={t('settings.title')}
        className={`${
          compact
            ? 'p-2.5 border-b border-chrome bg-[var(--aether-surface-2,var(--aether-surface))] space-y-2 shrink-0'
            : 'w-full md:w-[240px] p-3 border-b md:border-b-0 md:border-r border-chrome bg-[var(--aether-surface-2,var(--aether-surface))] space-y-2.5 shrink-0 overflow-y-auto'
        }`}
      >
        {!compact && (
          <div className="hidden md:flex items-center justify-between gap-2 px-2 pb-3 border-b border-chrome">
            <div className="flex items-center gap-2.5 min-w-0">
              <div className="w-7 h-7 rounded-xl bg-accent-soft text-accent flex items-center justify-center shrink-0">
                <Settings className="w-4 h-4" />
              </div>
              <span className="text-[15px] font-bold tracking-tight truncate">
                {t('settings.title')}
              </span>
            </div>
            {justSaved && (
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)] text-[10.5px] font-semibold shrink-0">
                <Check className="w-3 h-3" />
                {t('notes.saved')}
              </span>
            )}
          </div>
        )}

        {/* Settings Fuzzy Search Bar */}
        <div className="flex items-center gap-1.5 h-9 px-2.5 rounded-xl bg-chrome-input border border-chrome focus-within:border-accent">
          <Search className="w-3.5 h-3.5 text-chrome-muted shrink-0" />
          <input
            type="text"
            value={settingsSearch}
            onChange={(e) => setSettingsSearch(e.target.value)}
            placeholder={t('settings.searchPlaceholder')}
            aria-label={t('settings.searchPlaceholder')}
            className="flex-1 min-w-0 bg-transparent text-[12px] text-chrome outline-none placeholder:text-chrome-muted"
          />
          {settingsSearch && (
            <button
              type="button"
              aria-label={t('common.clear')}
              title={t('common.clear')}
              onClick={() => setSettingsSearch('')}
              className="p-0.5 rounded-full hover:bg-chrome-hover text-chrome-muted hover:text-chrome shrink-0"
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </div>

        <div
          className={
            compact
              ? 'flex items-center gap-1 overflow-x-auto no-scrollbar pb-0.5'
              : 'flex md:block items-center gap-1 overflow-x-auto md:overflow-visible no-scrollbar pb-0.5 md:space-y-1 md:pt-0.5'
          }
        >
          {filteredNavItems.length === 0 ? (
            <div className="px-2 py-2 text-[11px] text-chrome-muted">
              {t('settings.noResults')}
            </div>
          ) : (
            filteredNavItems.map((item) => {
              const active = section === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-current={active ? 'page' : undefined}
                  onClick={() => {
                    lastHandledUrlRef.current = null;
                    setSection(item.id);
                  }}
                  className={`relative flex items-center gap-2.5 px-3 py-2 rounded-[8px] text-[12.5px] font-medium shrink-0 transition-colors ${
                    compact
                      ? 'whitespace-nowrap'
                      : 'whitespace-nowrap md:whitespace-normal md:w-full md:text-left'
                  } ${
                    active
                      ? 'bg-chrome-hover text-chrome font-semibold'
                      : 'text-chrome-secondary hover:text-chrome hover:bg-chrome-hover/70'
                  }`}
                >
                  {active && !compact && (
                    <span
                      aria-hidden="true"
                      className="hidden md:block absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-full bg-accent"
                    />
                  )}
                  <span className="shrink-0">{item.icon}</span>
                  <span
                    className={
                      compact
                        ? ''
                        : 'md:flex-1 md:whitespace-normal leading-snug'
                    }
                  >
                    {item.label}
                  </span>
                  {item.id === 'about' && hasPendingUpdate && (
                    <span className="w-2 h-2 rounded-full bg-accent shrink-0" />
                  )}
                </button>
              );
            })
          )}
        </div>
      </nav>

      {/* Main Content (WinUI 3 max-w-[740px]) */}
      <div
        ref={contentScrollRef}
        className={`flex-1 overflow-y-auto ${compact ? 'p-3' : 'px-6 py-6 sm:px-8 sm:py-8'}`}
      >
        <div className="max-w-[740px] mx-auto space-y-5 pb-8">
          {section === 'appearance' && (
            <ThemeAppearanceSection
              compact={compact}
              ntpWidgets={ntpWidgets}
              onUpdateNtpWidgets={handleUpdateNtpWidgets}
              onSettingSaved={flashSaved}
            />
          )}

          {section === 'performance' && (
            <>
              <SectionTitle title={t('settings.performance')} desc={t('settings.perfDesc')} />

              <SettingCard title={t('limiter.title')}>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="text-[12px] text-chrome-muted">{t('limiter.subtitle')}</div>
                  <button
                    type="button"
                    onClick={() => void openInternalPage('performance')}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
                  >
                    <Activity className="w-3.5 h-3.5" />
                    {t('eco.openTaskManager')}
                  </button>
                </div>
              </SettingCard>

              <SettingCard title={t('settings.activeEcoProfile')}>
                <div className={`grid gap-2 ${compact ? 'grid-cols-2' : 'grid-cols-2 sm:grid-cols-4'}`}>
                  {(['performance', 'balanced', 'eco', 'ultra-eco'] as EcoMode[]).map((m) => (
                    <button
                      key={m}
                      type="button"
                      aria-pressed={settings.eco.mode === m}
                      onClick={() => void runSettingUpdate(() => api.performance.setEcoMode(m))}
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
                <div className="divide-y divide-[var(--aether-border)]">
                  <SettingRow label={t('settings.hibernateAfter')}>
                    <select
                      aria-label={t('settings.hibernateAfter')}
                      value={settings.eco.hibernateAfterMinutes}
                      onChange={(e) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({
                            hibernateAfterMinutes: Number(e.target.value),
                          })
                        )
                      }
                      className="px-2.5 py-1 rounded-[8px] bg-chrome-bg border border-chrome text-[12px]"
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
                      ariaLabel={t('perf.throttleBg')}
                      checked={settings.eco.throttleBackgroundTabs}
                      onChange={(v) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({ throttleBackgroundTabs: v })
                        )
                      }
                    />
                  </SettingRow>
                  <SettingRow label={t('perf.blockHeavyMedia')}>
                    <ToggleSwitch
                      ariaLabel={t('perf.blockHeavyMedia')}
                      checked={settings.eco.blockHeavyMedia}
                      onChange={(v) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({ blockHeavyMedia: v })
                        )
                      }
                    />
                  </SettingRow>
                  <SettingRow label={t('perf.aggressiveGc')}>
                    <ToggleSwitch
                      ariaLabel={t('perf.aggressiveGc')}
                      checked={settings.eco.aggressiveGc}
                      onChange={(v) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({ aggressiveGc: v })
                        )
                      }
                    />
                  </SettingRow>
                  <div className="flex items-center justify-between gap-4 py-2.5 text-[13px]">
                    <span className="flex items-center gap-2 flex-wrap">
                      <span className="font-medium">{t('settings.hwAccel')}</span>
                      <span className="px-1.5 py-0.5 rounded bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)] text-[10px] font-semibold">
                        {t('settings.restartRequired')}
                      </span>
                    </span>
                    <ToggleSwitch
                      ariaLabel={t('settings.hwAccel')}
                      checked={settings.eco.hardwareAcceleration}
                      onChange={(v) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({ hardwareAcceleration: v })
                        )
                      }
                    />
                  </div>
                  <SettingRow label={t('settings.suspendMedia')}>
                    <ToggleSwitch
                      ariaLabel={t('settings.suspendMedia')}
                      checked={settings.eco.suspendAudiolessBackgroundMedia}
                      onChange={(v) =>
                        void runSettingUpdate(() =>
                          api.performance.updateEcoPolicy({
                            suspendAudiolessBackgroundMedia: v,
                          })
                        )
                      }
                    />
                  </SettingRow>
                </div>
              </SettingCard>
            </>
          )}

          {section === 'privacy' && (
            <Suspense fallback={<SectionFallback />}>
              <PrivacySecuritySection compact={compact} onSettingSaved={flashSaved} />
            </Suspense>
          )}

          {section === 'search' && (
            <>
              <SectionTitle title={t('settings.search')} desc={t('settings.searchDesc')} />
              <SettingCard title={t('settings.defaultSearch')}>
                <div className="space-y-2">
                  {[...SEARCH_ENGINES, ...customEngines].map((engine) => {
                    const isCustom = customEngines.some((c) => c.id === engine.id);
                    const isConfirming = confirmDeleteEngineId === engine.id;
                    return (
                      <div
                        key={engine.id}
                        className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border ${
                          settings.defaultSearchEngineId === engine.id
                            ? 'border-accent bg-accent-soft'
                            : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                        }`}
                      >
                        <button
                          type="button"
                          aria-pressed={settings.defaultSearchEngineId === engine.id}
                          onClick={() =>
                            void runSettingUpdate(() =>
                              api.settings.update({ defaultSearchEngineId: engine.id })
                            )
                          }
                          className="flex-1 min-w-0 flex items-center justify-between gap-2 text-left cursor-pointer rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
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
                        </button>
                        {isCustom &&
                          (isConfirming ? (
                            <div className="inline-flex items-center gap-1 shrink-0">
                              <button
                                type="button"
                                onClick={() => void handleDeleteCustomEngine(engine.id)}
                                className="px-2 py-0.5 rounded bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                              >
                                {t('common.confirm')}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeleteEngineId(null)}
                                className="px-2 py-0.5 rounded bg-chrome-elevated text-chrome-muted text-[11px]"
                              >
                                {t('common.cancel')}
                              </button>
                            </div>
                          ) : (
                            <button
                              type="button"
                              aria-label={`${t('common.delete')} ${engine.name}`}
                              onClick={() => setConfirmDeleteEngineId(engine.id)}
                              className="p-1 rounded hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          ))}
                      </div>
                    );
                  })}
                </div>
              </SettingCard>

              <SettingCard title={t('settings.customSearch')}>
                <form onSubmit={handleAddCustomEngine} noValidate className="space-y-3">
                  <div
                    className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
                  >
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">
                        {t('settings.engineName')}
                      </span>
                      <input
                        required
                        aria-label={t('settings.engineName')}
                        value={engName}
                        onChange={(e) => setEngName(e.target.value)}
                        placeholder="Perplexity"
                        className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] outline-none focus:border-accent"
                      />
                    </label>
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">
                        {t('settings.engineKeyword')}
                      </span>
                      <input
                        required
                        aria-label={t('settings.engineKeyword')}
                        value={engKeyword}
                        onChange={(e) => setEngKeyword(e.target.value)}
                        placeholder="px"
                        className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                      />
                    </label>
                    <label className="block space-y-1">
                      <span className="text-[11px] text-chrome-muted">
                        {t('settings.engineUrl')}
                      </span>
                      <input
                        required
                        aria-label={t('settings.engineUrl')}
                        value={engUrl}
                        onChange={(e) => setEngUrl(e.target.value)}
                        placeholder="https://...?q={query}"
                        className="w-full px-2.5 py-1.5 rounded-lg bg-chrome-bg border border-chrome text-[12px] font-mono outline-none focus:border-accent"
                      />
                    </label>
                  </div>
                  <button
                    type="submit"
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-accent text-[var(--aether-accent-fg)] text-[12px] font-medium"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t('settings.addSearchEngine')}
                  </button>
                </form>
              </SettingCard>
            </>
          )}

          {section === 'ai' && (
            <Suspense fallback={<SectionFallback />}>
              <AiAssistantSection compact={compact} onSettingSaved={flashSaved} />
            </Suspense>
          )}

          {section === 'sync' && (
            <Suspense fallback={<SectionFallback />}>
              <SyncSection compact={compact} onSettingSaved={flashSaved} />
            </Suspense>
          )}

          {section === 'import' && (
            <Suspense fallback={<SectionFallback />}>
              <BrowserImporterSection />
            </Suspense>
          )}

          {section === 'startup' && (
            <Suspense fallback={<SectionFallback />}>
              <StartupSection compact={compact} onSettingSaved={flashSaved} />
            </Suspense>
          )}

          {section === 'shortcuts' && (
            <Suspense fallback={<SectionFallback />}>
              <ShortcutsSection onSettingSaved={flashSaved} />
            </Suspense>
          )}

          {section === 'about' && (
            <Suspense fallback={<SectionFallback />}>
              <UpdaterAboutSection onSettingSaved={flashSaved} />
            </Suspense>
          )}
        </div>
      </div>
    </div>
  );
};
