import React, { useEffect, useState } from 'react';
import {
  Check,
  Cpu,
  Globe,
  Keyboard,
  Palette,
  Plus,
  Power,
  RefreshCw,
  Search,
  Settings,
  Shield,
  Trash2,
} from 'lucide-react';
import { SEARCH_ENGINES } from '@shared/constants';
import type { BrowserSettings, EcoMode, ThemeMode } from '@shared/types';
import { useBrowser } from '../../store/useBrowserStore';
import {
  aetherExtras,
  type CustomSearchEngine,
  type ExtendedBrowserSettings,
  type FilterListsStatus,
  type UserAgentPreset,
} from '../../services/aetherClient';
import { useI18n } from '../../i18n';
import { ACCENT_PRESETS } from '../../utils/theme';
import { ToggleSwitch } from '../popovers/ShieldPopover';

type SettingsSection = 'appearance' | 'performance' | 'privacy' | 'search' | 'startup' | 'shortcuts';

export const SettingsPage: React.FC<{ compact?: boolean }> = ({ compact = false }) => {
  const { api, settings, accentId, setAccentId, setClearDataModalOpen, showToast } = useBrowser();
  const { t, lang, setLang, languages } = useI18n();
  const extSettings = settings as ExtendedBrowserSettings;
  const customEngines: CustomSearchEngine[] = extSettings.customSearchEngines ?? [];
  const userAgentPreset: UserAgentPreset = extSettings.userAgentPreset ?? 'default';

  const [section, setSection] = useState<SettingsSection>('appearance');
  const [customRule, setCustomRule] = useState('');
  const [engName, setEngName] = useState('');
  const [engKeyword, setEngKeyword] = useState('');
  const [engUrl, setEngUrl] = useState('');
  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);

  useEffect(() => {
    if (section === 'privacy') {
      aetherExtras.getFilterLists().then(setFilterStatus).catch(() => {});
    }
  }, [section]);

  const handleUpdateFilterLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await aetherExtras.updateFilterLists();
      const fresh = await aetherExtras.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: total.toLocaleString() }), 'shield');
    } finally {
      setUpdatingLists(false);
    }
  };

  const navItems: { id: SettingsSection; label: string; icon: React.ReactNode }[] = [
    { id: 'appearance', label: t('settings.appearance'), icon: <Palette className="w-4 h-4" /> },
    { id: 'performance', label: t('settings.performance'), icon: <Cpu className="w-4 h-4" /> },
    { id: 'privacy', label: t('settings.privacy'), icon: <Shield className="w-4 h-4" /> },
    { id: 'search', label: t('settings.search'), icon: <Search className="w-4 h-4" /> },
    { id: 'startup', label: t('settings.startup'), icon: <Power className="w-4 h-4" /> },
    { id: 'shortcuts', label: t('settings.shortcuts'), icon: <Keyboard className="w-4 h-4" /> },
  ];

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
    await api.settings.update({
      customSearchEngines: next,
    } as Partial<BrowserSettings>);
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

  return (
    <div className={`h-full flex bg-chrome-bg text-chrome overflow-hidden ${compact ? 'flex-col' : ''}`}>
      {/* Left Settings Nav */}
      <nav
        className={`${
          compact
            ? 'flex items-center gap-1 p-2 border-b border-chrome overflow-x-auto no-scrollbar shrink-0'
            : 'w-60 p-4 border-r border-chrome space-y-1 shrink-0'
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
            <span>{item.label}</span>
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
                        {/* Mini Browser Window Mockup */}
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
                          <span className={`text-[12px] font-medium ${active ? 'text-accent' : 'text-chrome'}`}>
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
                              ? 'ring-2 ring-offset-2 ring-offset-[var(--aether-surface)] ring-white scale-105'
                              : 'hover:scale-105 opacity-85 hover:opacity-100'
                          }`}
                          style={{ backgroundColor: p.hex }}
                        >
                          {active && <Check className="w-4 h-4 text-white stroke-[3]" />}
                        </span>
                        <span className={`text-[10px] ${active ? 'text-chrome font-semibold' : 'text-chrome-muted'}`}>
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
              </SettingCard>
            </>
          )}

          {section === 'performance' && (
            <>
              <SectionTitle title={t('settings.performance')} desc={t('settings.perfDesc')} />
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
                <SettingRow label={t('settings.hwAccel')}>
                  <ToggleSwitch
                    checked={settings.eco.hardwareAcceleration}
                    onChange={(v) => api.performance.updateEcoPolicy({ hardwareAcceleration: v })}
                  />
                </SettingRow>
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

              <SettingCard title={t('settings.userAgent')}>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {(
                    [
                      { id: 'default', label: 'Default' },
                      { id: 'chrome-win', label: 'Chrome Win' },
                      { id: 'chrome-mac', label: 'Chrome macOS' },
                      { id: 'mobile-ios', label: 'Mobile iOS' },
                    ] as { id: UserAgentPreset; label: string }[]
                  ).map((ua) => (
                    <button
                      key={ua.id}
                      type="button"
                      onClick={() => {
                        api.settings.update({
                          userAgentPreset: ua.id,
                        } as Partial<BrowserSettings>);
                        showToast(`User-Agent: ${ua.label}`, 'shield');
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
              </SettingCard>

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
                          {fl.ruleCount > 0 ? `${fl.ruleCount.toLocaleString()} rules` : 'Active'}
                          {fl.updatedAt
                            ? ` · ${new Date(fl.updatedAt).toLocaleDateString()}`
                            : ''}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </SettingCard>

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
                              customBlocklist: settings.shield.customBlocklist.filter((x) => x !== r),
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
                        onClick={() => api.settings.update({ defaultSearchEngineId: engine.id })}
                        className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-xl border text-left cursor-pointer ${
                          settings.defaultSearchEngineId === engine.id
                            ? 'border-accent bg-accent-soft'
                            : 'border-chrome bg-chrome-bg hover:bg-chrome-hover'
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-[13px] font-semibold truncate">{engine.name}</div>
                          <div className="text-[11px] text-chrome-muted truncate">{engine.searchUrl}</div>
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
                      { label: t('settings.scCommandPalette'), accelerator: 'Ctrl+K / Ctrl+Shift+P' },
                      { label: t('settings.scSplitView'), accelerator: 'Ctrl+\\' },
                      { label: t('settings.scSidebar'), accelerator: 'Ctrl+B' },
                      { label: t('settings.scBookmarksBar'), accelerator: 'Ctrl+Shift+B' },
                      { label: t('settings.scVerticalTabs'), accelerator: 'Ctrl+Shift+V' },
                      { label: t('settings.scReaderMode'), accelerator: 'Ctrl+Alt+R' },
                      { label: t('settings.scZoom'), accelerator: 'Ctrl+= / Ctrl+- / Ctrl+0' },
                      { label: t('settings.scFullscreen'), accelerator: 'F11' },
                    ],
                  },
                  {
                    category: t('settings.scCatTools'),
                    items: [
                      { label: t('settings.scFind'), accelerator: 'Ctrl+F' },
                      { label: t('settings.scBookmark'), accelerator: 'Ctrl+D' },
                      { label: t('settings.scHistory'), accelerator: 'Ctrl+H' },
                      { label: t('settings.scDownloads'), accelerator: 'Ctrl+J' },
                      { label: t('settings.scSettings'), accelerator: 'Ctrl+,' },
                      { label: t('settings.scPrint'), accelerator: 'Ctrl+P' },
                      { label: t('settings.scViewSource'), accelerator: 'Ctrl+U' },
                      { label: t('settings.scDevTools'), accelerator: 'F12 / Ctrl+Shift+I' },
                      { label: t('settings.scPrivateTab'), accelerator: 'Ctrl+Shift+N' },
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

const SettingCard: React.FC<{ title: string; children: React.ReactNode }> = ({ title, children }) => (
  <div className="surface-specular rounded-2xl bg-chrome-surface border border-chrome p-4 space-y-3">
    <div className="text-[11px] font-semibold uppercase tracking-wider text-chrome-muted">{title}</div>
    {children}
  </div>
);

const SettingRow: React.FC<{ label: string; children: React.ReactNode }> = ({ label, children }) => (
  <div className="flex items-center justify-between gap-4 py-1 text-[13px]">
    <span>{label}</span>
    {children}
  </div>
);
