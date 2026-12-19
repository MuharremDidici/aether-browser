import React, { useState } from 'react';
import { Plus, Trash2 } from 'lucide-react';
import { SEARCH_ENGINES } from '@shared/constants';
import type { BrowserSettings, CustomSearchEngine } from '@shared/types';
import { useApi, useSettingsCore, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { SectionTitle, SettingCard } from '../../settings/SettingsPrimitives';

export const SearchSettingsSection: React.FC<{
  compact: boolean;
  onRunUpdate: (action: () => Promise<unknown>) => Promise<void>;
  onSettingSaved: () => void;
}> = ({ compact, onRunUpdate, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t } = useI18n();

  const customEngines: CustomSearchEngine[] = settings.customSearchEngines ?? [];
  const [engName, setEngName] = useState('');
  const [engKeyword, setEngKeyword] = useState('');
  const [engUrl, setEngUrl] = useState('');
  const [confirmDeleteEngineId, setConfirmDeleteEngineId] = useState<string | null>(null);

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
      onSettingSaved();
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
    await onRunUpdate(() => api.settings.update(patch));
  };

  return (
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
                className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] transition-colors ${
                  settings.defaultSearchEngineId === engine.id
                    ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                    : 'hover:bg-[var(--aether-tonal-surface)]'
                }`}
              >
                <button
                  type="button"
                  aria-pressed={settings.defaultSearchEngineId === engine.id}
                  onClick={() =>
                    void onRunUpdate(() =>
                      api.settings.update({ defaultSearchEngineId: engine.id })
                    )
                  }
                  className="flex-1 min-w-0 flex items-center justify-between gap-2 text-start cursor-pointer rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--aether-accent-ring)]"
                >
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-semibold truncate">{engine.name}</div>
                    <div className="text-[11px] text-chrome-muted truncate">{engine.searchUrl}</div>
                  </div>
                  <span className="text-[11px] font-mono px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)] text-[var(--aether-tonal-teal)] shrink-0">
                    !{engine.keyword}
                  </span>
                </button>
                {isCustom &&
                  (isConfirming ? (
                    <div className="inline-flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        onClick={() => void handleDeleteCustomEngine(engine.id)}
                        className="px-2 py-0.5 rounded-[8px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                      >
                        {t('common.confirm')}
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmDeleteEngineId(null)}
                        className="px-2 py-0.5 rounded-[8px] bg-[var(--aether-tonal-surface)] text-chrome-muted text-[11px]"
                      >
                        {t('common.cancel')}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      aria-label={`${t('common.delete')} ${engine.name}`}
                      onClick={() => setConfirmDeleteEngineId(engine.id)}
                      className="p-1 rounded-[8px] hover:bg-[var(--aether-danger-bg)] text-chrome-muted hover:text-[var(--aether-danger-fg)] shrink-0"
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
          <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('settings.engineName')}</span>
              <input
                required
                aria-label={t('settings.engineName')}
                value={engName}
                onChange={(e) => setEngName(e.target.value)}
                placeholder={t('settings.engineNamePlaceholder')}
                className="w-full px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('settings.engineKeyword')}</span>
              <input
                required
                aria-label={t('settings.engineKeyword')}
                value={engKeyword}
                onChange={(e) => setEngKeyword(e.target.value)}
                placeholder="px"
                className="w-full px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] text-chrome-muted">{t('settings.engineUrl')}</span>
              <input
                required
                aria-label={t('settings.engineUrl')}
                value={engUrl}
                onChange={(e) => setEngUrl(e.target.value)}
                placeholder="https://...?q={query}"
                className="w-full px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              />
            </label>
          </div>
          <button
            type="submit"
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
          >
            <Plus className="w-3.5 h-3.5" />
            {t('settings.addSearchEngine')}
          </button>
        </form>
      </SettingCard>
    </>
  );
};
