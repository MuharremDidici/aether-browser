import React, { useEffect, useMemo, useRef, useState } from 'react';
import { resolveEffectiveShortcuts } from '@shared/shortcuts';
import type { FilterListInfo, FilterListsStatus, UserAgentPreset } from '@shared/types';
import type { SecurityAuditSummary, ShieldConfig } from '@shared/security-types';
import { useLatestRef } from '../../hooks/useLatestRef';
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
  const tRef = useLatestRef(t);
  const showToastRef = useLatestRef(showToast);
  const filterReqSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const clearDataShortcut = useMemo(
    () => resolveEffectiveShortcuts(settings.shortcutOverrides)['privacy.clear-data'],
    [settings.shortcutOverrides]
  );

  useEffect(() => {
    let active = true;
    const initSeq = filterReqSeqRef.current;
    const syncNeverSave = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
    window.addEventListener('storage', syncNeverSave);
    api.security
      .getFilterLists()
      .then((res) => {
        if (active && filterReqSeqRef.current === initSeq) setFilterStatus(res);
      })
      .catch((err) => {
        if (active) {
          showToastRef.current(
            err instanceof Error ? err.message : tRef.current('filters.title'),
            'error'
          );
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
  }, [api, showToastRef, tRef]);

  const updateShieldSafe = async (patch: Partial<ShieldConfig>) => {
    try {
      await api.security.updateShieldConfig(patch);
      onSettingSaved?.();
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
    }
  };

  const applyFilterStatusResponse = async (
    res: {
      totalRules?: number;
      lists?: FilterListInfo[];
    },
    seq: number
  ) => {
    if (Array.isArray(res.lists)) {
      if (mountedRef.current && filterReqSeqRef.current === seq) {
        setFilterStatus({ totalRules: res.totalRules ?? 0, lists: res.lists });
      }
    } else {
      const fresh = await api.security.getFilterLists();
      if (mountedRef.current && filterReqSeqRef.current === seq) {
        setFilterStatus(fresh);
      }
    }
  };

  const handleUpdateFilterLists = async () => {
    const seq = ++filterReqSeqRef.current;
    setUpdatingLists(true);
    try {
      const res = await api.security.updateFilterLists();
      const fresh = await api.security.getFilterLists();
      if (!mountedRef.current || filterReqSeqRef.current !== seq) return;
      setFilterStatus(fresh);
      const total = res.totalRules ?? fresh.totalRules;
      showToast(t('filters.updated', { count: formatNumber(total, lang) }), 'shield');
    } catch (err) {
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('filters.title'), 'error');
      }
    } finally {
      if (mountedRef.current) setUpdatingLists(false);
    }
  };

  const handleToggleFilterList = async (fl: FilterListInfo, enabled: boolean) => {
    const seq = ++filterReqSeqRef.current;
    setPendingListIds((prev) => ({ ...prev, [fl.id]: true }));
    try {
      const res = await api.security.setFilterListEnabled?.(fl.id, enabled);
      if (!res || res.ok === false) {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
        return;
      }
      await applyFilterStatusResponse(res, seq);
      if (mountedRef.current) {
        onSettingSaved?.();
        showToast(`${fl.name}: ${enabled ? t('common.active') : t('common.disabled')}`, 'shield');
      }
    } catch (err) {
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    } finally {
      if (mountedRef.current) {
        setPendingListIds((prev) => {
          const next = { ...prev };
          delete next[fl.id];
          return next;
        });
      }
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
    const seq = ++filterReqSeqRef.current;
    setCustomFilterBusy(true);
    try {
      const res = await api.security.addCustomFilterUrl?.(trimmed);
      if (!res || res.ok === false) {
        if (mountedRef.current) showToast(t('filters.invalidFilterUrl'), 'error');
        return;
      }
      setCustomFilterUrlInput('');
      await applyFilterStatusResponse(res, seq);
      if (mountedRef.current) {
        onSettingSaved?.();
        showToast(`${t('filters.title')}: ${trimmed}`, 'shield');
      }
    } catch (err) {
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    } finally {
      if (mountedRef.current) setCustomFilterBusy(false);
    }
  };

  const handleRemoveCustomFilterUrl = async (url: string) => {
    const seq = ++filterReqSeqRef.current;
    setCustomFilterBusy(true);
    try {
      const res = await api.security.removeCustomFilterUrl?.(url);
      if (!res || res.ok === false) {
        if (mountedRef.current) showToast(t('common.actionFailed'), 'error');
        return;
      }
      await applyFilterStatusResponse(res, seq);
      if (mountedRef.current) onSettingSaved?.();
    } catch (err) {
      if (mountedRef.current) {
        showToast(err instanceof Error ? err.message : t('common.actionFailed'), 'error');
      }
    } finally {
      if (mountedRef.current) setCustomFilterBusy(false);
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
