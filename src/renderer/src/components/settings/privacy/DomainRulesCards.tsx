import React, { useState } from 'react';
import { Flame, KeyRound, Plus, X } from 'lucide-react';
import type { ShieldConfig } from '@shared/security-types';
import { useApi, usePermissionPrompt, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { clearNeverSaveOrigins, removeNeverSaveOrigin } from '../../vault/vaultUtils';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { SettingCard } from '../SettingsPrimitives';
import { normalizeDomainInput } from './types';

interface DomainRulesCardsProps {
  forgetfulDomains: string[];
  customWhitelist: string[];
  customBlocklist: string[];
  neverSaveOrigins: string[];
  onUpdateShield: (patch: Partial<ShieldConfig>) => Promise<void>;
  onSettingSaved?: () => void;
}

export const DomainRulesCards: React.FC<DomainRulesCardsProps> = ({
  forgetfulDomains,
  customWhitelist,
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
  const [whitelistInput, setWhitelistInput] = useState('');
  const [whitelistError, setWhitelistError] = useState('');
  const [customRule, setCustomRule] = useState('');
  const [blockRuleError, setBlockRuleError] = useState('');

  const handleAddWhitelistSite = async (e: React.FormEvent) => {
    e.preventDefault();
    const normalized = normalizeDomainInput(whitelistInput);
    if (!normalized) {
      setWhitelistError(t('settings.whitelistPlaceholder'));
      return;
    }
    setWhitelistError('');
    if (customWhitelist.some((d) => d.trim().replace(/\.+$/, '').toLowerCase() === normalized)) {
      setWhitelistInput('');
      return;
    }
    try {
      await api.security.updateShieldConfig({
        customWhitelist: [...customWhitelist, normalized],
      });
      setWhitelistInput('');
      onSettingSaved?.();
      showToast(`${t('settings.whitelistTitle')}: ${normalized}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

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
              className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
          </div>
          {forgetfulError && (
            <p className="text-micro text-[var(--aether-danger-fg)]">{forgetfulError}</p>
          )}
        </form>
        {forgetfulDomains.length === 0 ? (
          <p className="text-micro text-chrome-muted pt-1">{t('privacy.forgetfulEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {forgetfulDomains.map((domain) => (
              <span
                key={domain}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
              >
                <Flame className="w-3 h-3 text-[var(--aether-warning-fg)] shrink-0" />
                <span>{domain}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${domain}`}
                  onClick={() => {
                    void toggleForgetfulDomain(domain)
                      .then(() => onSettingSaved?.())
                      .catch((err) => {
                        logIgnoredError('DomainRulesCards.toggleForgetfulDomain', err);
                        showToast(t('common.actionFailed'), 'error');
                      });
                  }}
                  className="p-0.5 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ms-0.5"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}
      </SettingCard>

      <SettingCard title={t('settings.whitelistTitle')} description={t('settings.whitelistDesc')}>
        <form onSubmit={handleAddWhitelistSite} className="space-y-1.5">
          <div className="flex gap-2">
            <input
              aria-label={t('settings.whitelistTitle')}
              value={whitelistInput}
              onChange={(e) => {
                setWhitelistInput(e.target.value);
                if (whitelistError) setWhitelistError('');
              }}
              placeholder={t('settings.whitelistPlaceholder')}
              className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-ae-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-caption font-semibold shrink-0"
            >
              <Plus className="w-3.5 h-3.5" />
              {t('common.add')}
            </button>
          </div>
          {whitelistError && (
            <p className="text-micro text-[var(--aether-danger-fg)]">{whitelistError}</p>
          )}
        </form>
        {customWhitelist.length === 0 ? (
          <p className="text-micro text-chrome-muted pt-1">{t('settings.whitelistEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {customWhitelist.map((site) => (
              <span
                key={site}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
              >
                <span dir="ltr" className="[unicode-bidi:isolate]">{site}</span>
                <button
                  type="button"
                  aria-label={`${t('common.delete')} ${site}`}
                  onClick={() =>
                    void onUpdateShield({
                      customWhitelist: customWhitelist.filter((x) => x !== site),
                    })
                  }
                  className="p-0.5 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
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
              className="flex-1 min-w-0 px-3 py-1.5 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent shadow-ae-rest text-caption focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              className="aether-btn-primary px-3.5 py-1.5 shrink-0"
            >
              {t('settings.addRule')}
            </button>
          </div>
          {blockRuleError && (
            <p className="text-micro text-[var(--aether-danger-fg)]">{blockRuleError}</p>
          )}
        </form>
        {customBlocklist.length > 0 && (
          <div className="flex flex-wrap gap-1.5 pt-2">
            {customBlocklist.map((r) => (
              <span
                key={r}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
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
                  className="p-0.5 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)]"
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
              className="text-micro font-medium text-[var(--aether-danger-fg)] hover:underline"
            >
              {t('common.clear')}
            </button>
          ) : undefined
        }
      >
        {neverSaveOrigins.length === 0 ? (
          <p className="text-micro text-chrome-muted">{t('vault.neverSaveEmpty')}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {neverSaveOrigins.map((originItem) => (
              <span
                key={originItem}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-ae-lg bg-tonal-tile shadow-ae-rest text-micro font-mono"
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
                  className="p-0.5 rounded-ae-md text-chrome-muted hover:text-[var(--aether-danger-fg)] hover:bg-[var(--aether-danger-bg)] ms-0.5"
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
