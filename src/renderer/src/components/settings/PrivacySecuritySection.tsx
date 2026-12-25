import React, { useEffect, useMemo, useState } from 'react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { FilterListInfo, FilterListsStatus, UserAgentPreset } from '@shared/types';
import type { SecurityAuditSummary, ShieldConfig } from '@shared/security-types';
import { useApi, useSettingsCore, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { formatNumber } from '../../utils/format';
import { logIgnoredError } from '../../utils/logIgnoredError';
import { NEVER_SAVE_CHANGED_EVENT, loadNeverSaveOrigins } from '../vault/vaultUtils';
import { SectionTitle } from './SettingsPrimitives';
import { BounceTrackerCard } from './privacy/BounceTrackerCard';
import { DohSettingsCard } from './privacy/DohSettingsCard';
import { DomainRulesCards } from './privacy/DomainRulesCards';
import { ExtensionsAndUaCards } from './privacy/ExtensionsAndUaCards';
import { FilterListsCard } from './privacy/FilterListsCard';
import { ProtectionTogglesCard } from './privacy/ProtectionTogglesCard';
import { SecurityAuditCard } from './privacy/SecurityAuditCard';
import { SiteDataCard } from './privacy/SiteDataCard';
import { TunnelPrivacyCard } from './privacy/TunnelPrivacyCard';
import { isValidHttpsUrl } from './privacy/types';

export const PrivacySecuritySection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { showToast } = useToast();
  const { t, lang } = useI18n();

  const userAgentPreset: UserAgentPreset = settings.userAgentPreset ?? 'default';
  const forgetfulDomains: string[] = settings.shield.forgetfulDomains ?? [];
  const disabledFilterLists: string[] = settings.shield.disabledFilterLists ?? [];
  const customFilterUrls: string[] = settings.shield.customFilterUrls ?? [];
  const extShield: ShieldConfig = settings.shield;

  const [filterStatus, setFilterStatus] = useState<FilterListsStatus | null>(null);
  const [updatingLists, setUpdatingLists] = useState(false);
  const [pendingListIds, setPendingListIds] = useState<Record<string, boolean>>({});
  const [customFilterBusy, setCustomFilterBusy] = useState(false);
  const [customFilterUrlInput, setCustomFilterUrlInput] = useState('');
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());
  const [securityAudit, setSecurityAudit] = useState<SecurityAuditSummary | null>(null);

  const clearDataShortcut = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides)['privacy.clear-data'],
    [settings.shortcutOverrides]
  );

  useEffect(() => {
    let active = true;
    const syncNeverSave = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
    window.addEventListener('storage', syncNeverSave);
    api.security
      .getFilterLists()
      .then((res) => {
        if (active) setFilterStatus(res);
      })
      .catch((err) => {
        if (active) {
          showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
        }
      });
    if (typeof api.security.getAudit === 'function') {
      api.security
        .getAudit()
        .then((audit) => {
          if (active) setSecurityAudit(audit);
        })
        .catch((err) => logIgnoredError('PrivacySecuritySection.getAudit', err));
    }
    return () => {
      active = false;
      window.removeEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
      window.removeEventListener('storage', syncNeverSave);
    };
  }, [api, showToast, t]);

  const updateShieldSafe = async (patch: Partial<ShieldConfig>) => {
    try {
      await api.security.updateShieldConfig(patch);
      onSettingSaved?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const applyFilterStatusResponse = async (res: {
    totalRules?: number;
    lists?: FilterListInfo[];
  }) => {
    if (Array.isArray(res.lists)) {
      setFilterStatus({ totalRules: res.totalRules ?? 0, lists: res.lists });
    } else {
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
    }
  };

  const handleUpdateFilterLists = async () => {
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: formatNumber(total, lang) }), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
    } finally {
      setUpdatingLists(false);
    }
  };

  const handleToggleFilterList = async (fl: FilterListInfo, enabled: boolean) => {
    setPendingListIds((prev) => ({ ...prev, [fl.id]: true }));
    try {
      const res = await api.security.setFilterListEnabled?.(fl.id, enabled);
      if (!res || res.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      await applyFilterStatusResponse(res);
      onSettingSaved?.();
      showToast(`${fl.name}: ${enabled ? t('common.active') : t('common.disabled')}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setPendingListIds((prev) => {
        const next = { ...prev };
        delete next[fl.id];
        return next;
      });
    }
  };

  const handleAddCustomFilterUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = customFilterUrlInput.trim();
    if (!isValidHttpsUrl(trimmed)) {
      showToast(t('filters.invalidFilterUrl'), 'error');
      return;
    }
    if (customFilterUrls.includes(trimmed)) {
      setCustomFilterUrlInput('');
      return;
    }
    setCustomFilterBusy(true);
    try {
      const res = await api.security.addCustomFilterUrl?.(trimmed);
      if (!res || res.ok === false) {
        showToast(t('filters.invalidFilterUrl'), 'error');
        return;
      }
      setCustomFilterUrlInput('');
      await applyFilterStatusResponse(res);
      onSettingSaved?.();
      showToast(`${t('filters.title')}: ${trimmed}`, 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCustomFilterBusy(false);
    }
  };

  const handleRemoveCustomFilterUrl = async (url: string) => {
    setCustomFilterBusy(true);
    try {
      const res = await api.security.removeCustomFilterUrl?.(url);
      if (!res || res.ok === false) {
        showToast(t('common.actionFailed'), 'error');
        return;
      }
      await applyFilterStatusResponse(res);
      onSettingSaved?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    } finally {
      setCustomFilterBusy(false);
    }
  };

  return (
    <>
      <SectionTitle title={t('settings.privacy')} desc={t('settings.privacyDesc')} />

      <TunnelPrivacyCard compact={compact} onSettingSaved={onSettingSaved} />

      <DohSettingsCard
        shield={extShield}
        onUpdateShield={updateShieldSafe}
        onSettingSaved={onSettingSaved}
      />

      <ProtectionTogglesCard shield={extShield} onUpdateShield={updateShieldSafe} />

      <SecurityAuditCard securityAudit={securityAudit} />

      <BounceTrackerCard onSettingSaved={onSettingSaved} />

      <ExtensionsAndUaCards
        compact={compact}
        extensionsEnabled={settings.extensionsEnabled ?? true}
        userAgentPreset={userAgentPreset}
        onSettingSaved={onSettingSaved}
      />

      <SiteDataCard clearDataShortcut={clearDataShortcut} />

      <FilterListsCard
        filterStatus={filterStatus}
        disabledFilterLists={disabledFilterLists}
        customFilterUrls={customFilterUrls}
        customFilterUrlInput={customFilterUrlInput}
        updatingLists={updatingLists}
        pendingListIds={pendingListIds}
        customFilterBusy={customFilterBusy}
        onCustomFilterUrlInputChange={setCustomFilterUrlInput}
        onUpdateLists={handleUpdateFilterLists}
        onToggleList={handleToggleFilterList}
        onAddCustomUrl={handleAddCustomFilterUrl}
        onRemoveCustomUrl={handleRemoveCustomFilterUrl}
      />

      <DomainRulesCards
        forgetfulDomains={forgetfulDomains}
        customWhitelist={settings.shield.customWhitelist ?? []}
        customBlocklist={settings.shield.customBlocklist}
        neverSaveOrigins={neverSaveOrigins}
        onUpdateShield={updateShieldSafe}
        onSettingSaved={onSettingSaved}
      />
    </>
  );
};
