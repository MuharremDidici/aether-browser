import React, { useState } from 'react';
import { Flame, KeyRound, Plus, X } from 'lucide-react';
import type { ShieldConfig } from '@shared/security-types';
import { useApi, usePermissionPrompt, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { clearNeverSaveOrigins, removeNeverSaveOrigin } from '../../vault/vaultUtils';
import { SettingCard } from '../SettingsPrimitives';
import { normalizeDomainInput } from './types';

interface DomainRulesCardsProps {
  forgetfulDomains: string[];
  customBlocklist: string[];
  neverSaveOrigins: string[];
  onUpdateShield: (patch: Partial<ShieldConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}

export const DomainRulesCards: React.FC<DomainRulesCardsProps> = ({
  forgetfulDomains,
  customBlocklist,
  neverSaveOrigins,
  onUpdateShield,
  onSettingSaved,
}) => {
  const api = useApi();
  const { showToast } = useToast();
  const { toggleForgetfulDomain } = usePermissionPrompt();
  const { t } = useI18n();

  const [forgetfulInput, setForgetfulInput] = useState('');
  const [forgetfulError, setForgetfulError] = useState('');
  const [customRule, setCustomRule] = useState('');
  const [blockRuleError, setBlockRuleError] = useState('');

  const handleAddForgetfulDomain = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeDomainInput(forgetfulInput);
    if (!normalized) {
      setForgetfulError(t('privacy.forgetfulPlaceholder'));
      return;
    }
    setForgetfulError('');
    if (forgetfulDomains.some((d) => d.trim().replace(/\.+$/, '').toLowerCase() === normalized)) {
      setForgetfulInput('');
      return;
    }
    try {
      const res = await toggleForgetfulDomain(normalized);
      setForgetfulInput('');
      if (res.enabled) {
        onSettingSaved?.();
        showToast(`${t('privacy.forgetfulTitle')}: ${res.domain || normalized}`, 'shield');
      }
    } catch {
      showToast(t('privacy.forgetfulTitle'), 'error');
    }
  };

  const handleAddBlockRule = async (e: React.FormEvent) => {
    e.preventDefault();
    const rule = customRule.trim();
    if (!rule) {
      setBlockRuleError(t('settings.customBlocklist'));
      return;
    }
    setBlockRuleError('');
    if (customBlocklist.includes(rule)) return;
    try {
      await api.security.updateShieldConfig({
        customBlocklist: [...customBlocklist, rule],
      });
      setCustomRule('');
      onSettingSaved?.();
      showToast(`${t('settings.addRule')}: ${rule}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  return (
    <>
      <SettingCard title={t('privacy.forgetfulTitle')} description={t('privacy.forgetfulDesc')}>
        <form onSubmit={handleAddForgetfulDomain} className="space-y-1.5">
          <div className="flex gap-2">
            <input
              aria-label={t('privacy.forgetfulTitle')}
              value={forgetfulInput}
              onChange={(e) => {
                setForgetfulInput(e.target.value);
                if (forgetfulError) setForgetfulError('');
              }}
              placeholder={t('privacy.forgetfulPlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
          </div>
          {forgetfulError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{forgetfulError}</p>
          )}
        </form>
        {forgetfulDomains.length === 0 ? (
          <p className="text-[11px] text-chrome-muted pt-1">{t('privacy.forgetfulEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {forgetfulDomains.map((domain) => (
              <span
                key={domain}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                <Flame className="w-3 h-3 text-[var(--aether-warning-fg)] shrink-0" />
                <span>{domain}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${domain}`}
                  onClick={() => {
                    void toggleForgetfulDomain(domain)
                      .then(() => onSettingSaved?.())
                      .catch(() => {
                        showToast(t('common.actionFailed'), 'error');
                      });
                  }}
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ml-0.5"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      <SettingCard title={t('settings.customBlocklist')}>
        <form onSubmit={handleAddBlockRule} className="space-y-1.5">
          <div className="flex gap-2">
            <input
              aria-label={t('settings.customBlocklist')}
              value={customRule}
              onChange={(e) => {
                setCustomRule(e.target.value);
                if (blockRuleError) setBlockRuleError('');
              }}
              placeholder="ads.example.com"
              className="flex-1 min-w-0 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold shrink-0"
            >
              {t('settings.addRule')}
            </button>
          </div>
          {blockRuleError && (
            <p className="text-[11px] text-[var(--aether-danger-fg)]">{blockRuleError}</p>
          )}
        </form>
        {customBlocklist.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {customBlocklist.map((r) => (
              <span
                key={r}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                {r}
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${r}`}
                  onClick={() =>
                    void onUpdateShield({
                      customBlocklist: customBlocklist.filter((x) => x !== r),
                    })
                  }
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      <SettingCard
        title={t('vault.neverSaveTitle')}
        description={t('vault.neverSaveDesc')}
        headerAction={
          neverSaveOrigins.length > 0 ? (
            <button
              type="button"
              onClick={() => {
                clearNeverSaveOrigins();
                onSettingSaved?.();
                showToast(t('common.clear'), 'info');
              }}
              className="text-[11px] font-medium text-[var(--aether-danger-fg)] hover:underline"
            >
              {t('common.clear')}
            </button>
          ) : undefined
        }
      >
        {neverSaveOrigins.length === 0 ? (
          <p className="text-[11px] text-chrome-muted">{t('vault.neverSaveEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {neverSaveOrigins.map((originItem) => (
              <span
                key={originItem}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-[11px] font-mono"
              >
                <KeyRound className="w-3 h-3 text-chrome-muted shrink-0" />
                <span className="truncate max-w-[240px]" title={originItem}>
                  {originItem}
                </span>
                <button
                  type="button"
                  aria-label={`${t('vault.neverSaveRemove')}: ${originItem}`}
                  title={t('vault.neverSaveRemove')}
                  onClick={() => {
                    removeNeverSaveOrigin(originItem);
                    onSettingSaved?.();
                  }}
                  className="p-0.5 rounded-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ml-0.5"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>
    </>
  );
};
