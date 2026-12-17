import React, { useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  Eye,
  EyeOff,
  KeyRound,
  Lock,
  RefreshCw,
  Server,
  ShieldCheck,
  Unplug,
  Upload,
} from 'lucide-react';
import type { SyncCollectionsConfig, SyncStatus } from '@shared/security-types';

type ExtendedSyncCollectionsConfig = SyncCollectionsConfig & {
  history?: boolean;
  openTabs?: boolean;
  vault?: boolean;
};
import { useApi, useToast } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';
import { PasswordStrengthMeter } from '../vault/PasswordStrengthMeter';
import { scorePasswordStrength } from '../vault/vaultUtils';
import { clipboardAutoClear } from '../../utils/clipboard';
import { SectionTitle, SettingCard, SettingRow } from './SettingsPrimitives';

const DEFAULT_SYNC_STATUS: SyncStatus = {
  configured: false,
  deviceId: '',
  namespaceId: null,
  revision: 0,
  collections: {
    bookmarks: true,
    settings: true,
    workspaces: true,
    readingList: true,
  },
  endpointUrl: null,
  hasBearerToken: false,
  unauthenticatedEndpoint: false,
  autoSyncEnabled: false,
  lastSyncAt: null,
  lastError: null,
  syncing: false,
};

const MIN_SYNC_PASSPHRASE_LENGTH = 12;

function isValidHttpsEndpointClient(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (/[\s\x00-\x1f]/.test(trimmed)) return false;
  try {
    const u = new URL(trimmed);
    if (u.protocol !== 'https:') return false;
    if (u.username || u.password) return false;
    const host = u.hostname.toLowerCase();
    if (!host) return false;
    if (
      host === 'localhost' ||
      host.endsWith('.localhost') ||
      host.endsWith('.local') ||
      host.endsWith('.internal')
    ) {
      return false;
    }
    return true;
  } catch {
    return false;
  }
}

export const SyncSection: React.FC<{
  compact?: boolean;
  onSettingSaved?: () => void;
}> = ({ compact = false, onSettingSaved }) => {
  const api = useApi();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [status, setStatus] = useState<SyncStatus>(DEFAULT_SYNC_STATUS);
  const [passphrase, setPassphrase] = useState('');
  const [recoveryInput, setRecoveryInput] = useState('');
  const [generatedSecret, setGeneratedSecret] = useState<string | null>(null);
  const [revealSecret, setRevealSecret] = useState(false);
  const [copiedSecret, setCopiedSecret] = useState(false);

  const [bundlePassphrase, setBundlePassphrase] = useState('');
  const [endpointUrl, setEndpointUrl] = useState('');
  const [bearerToken, setBearerToken] = useState('');
  const [endpointError, setEndpointError] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [confirmDisconnect, setConfirmDisconnect] = useState(false);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const didInitAdvancedRef = useRef(false);

  useEffect(() => {
    let active = true;
    void api.sync
      .getStatus()
      .then((next) => {
        if (!active) return;
        setStatus(next);
        setEndpointUrl(next.endpointUrl ?? '');
        if (!didInitAdvancedRef.current) {
          didInitAdvancedRef.current = true;
          if (next.configured) {
            setAdvancedOpen(true);
          }
        }
      })
      .catch(() => {});

    const unsub = api.on.syncStatusUpdated((next) => {
      if (!active) return;
      setStatus(next);
      setEndpointUrl((prev) => (prev === '' && next.endpointUrl ? next.endpointUrl : prev));
    });
    return () => {
      active = false;
      unsub();
    };
  }, [api]);

  const strength = scorePasswordStrength(passphrase);
  const passphraseLongEnough = Array.from(passphrase).length >= MIN_SYNC_PASSPHRASE_LENGTH;

  const handleSetupPassphrase = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!passphraseLongEnough || busyAction) return;
    setBusyAction('setup');
    try {
      const res = await api.sync.setupKey(passphrase, false);
      setStatus(res.status);
      if (res.ok) {
        setPassphrase('');
        setGeneratedSecret(res.recoverySecret ?? null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleGenerateRecoverySecret = async () => {
    if (busyAction) return;
    setBusyAction('generate');
    try {
      const res = await api.sync.setupKey('', true);
      setStatus(res.status);
      if (res.ok) {
        setGeneratedSecret(res.recoverySecret ?? null);
        setRevealSecret(true);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleUseRecoverySecret = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = recoveryInput.trim();
    if (!trimmed || busyAction) return;
    setBusyAction('recovery');
    try {
      const res = await api.sync.setupKey(trimmed, true);
      setStatus(res.status);
      if (res.ok) {
        setRecoveryInput('');
        setGeneratedSecret(null);
        onSettingSaved?.();
        showToast(t('sync.setupSuccessToast'), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleCopySecret = async () => {
    if (!generatedSecret) return;
    const ok = await clipboardAutoClear(generatedSecret);
    if (ok) {
      setCopiedSecret(true);
      showToast(t('sync.copiedSecret'), 'success');
      window.setTimeout(() => setCopiedSecret(false), 1800);
    }
  };

  const handleToggleCollection = async (
    key: keyof ExtendedSyncCollectionsConfig,
    enabled: boolean
  ) => {
    try {
      const next = await api.sync.configure({
        collections: { [key]: enabled } as Partial<SyncCollectionsConfig>,
      });
      setStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleToggleAutoSync = async (enabled: boolean) => {
    try {
      const next = await api.sync.configure({ autoSyncEnabled: enabled });
      setStatus(next);
      onSettingSaved?.();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleExportBundle = async () => {
    if (busyAction) return;
    setBusyAction('export');
    try {
      const res = await api.sync.exportBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      setStatus(res.status);
      if (res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleExportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleImportBundle = async () => {
    if (busyAction) return;
    setBusyAction('import');
    try {
      const res = await api.sync.importBundle(
        '',
        bundlePassphrase.trim() ? bundlePassphrase : undefined
      );
      setStatus(res.status);
      if (res.canceled) return;
      if (res.ok) {
        setBundlePassphrase('');
        showToast(t('sync.bundleImportedToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleSaveEndpoint = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmedUrl = endpointUrl.trim();
    if (!isValidHttpsEndpointClient(trimmedUrl)) {
      setEndpointError(t('sync.endpointHttpsError'));
      return;
    }
    setEndpointError(null);
    setBusyAction('endpoint');
    try {
      const next = await api.sync.configure({
        endpointUrl: trimmedUrl || null,
        ...(bearerToken.trim() ? { bearerToken: bearerToken.trim() } : {}),
      });
      setStatus(next);
      setBearerToken('');
      onSettingSaved?.();
    } catch (err) {
      const msg = err instanceof Error ? err.message : t('common.actionFailed');
      setEndpointError(msg);
      showToast(msg, 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleRunSyncNow = async () => {
    if (busyAction) return;
    setBusyAction('run');
    try {
      const res = await api.sync.runNow();
      setStatus(res.status);
      if (res.ok) {
        showToast(t('sync.syncSuccessToast', { rev: res.revision }), 'success');
      } else {
        showToast(res.error ?? t('common.actionFailed'), 'error');
      }
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleDisconnect = async () => {
    if (busyAction) return;
    setBusyAction('disconnect');
    try {
      const next = await api.sync.disconnect(true);
      setStatus(next);
      setGeneratedSecret(null);
      setPassphrase('');
      setRecoveryInput('');
      setEndpointUrl('');
      setBearerToken('');
      setConfirmDisconnect(false);
      setAdvancedOpen(false);
      showToast(t('sync.disconnectedToast'), 'info');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const formattedLastSync = status.lastSyncAt
    ? t('sync.lastSyncLabel', { time: new Date(status.lastSyncAt).toLocaleString() })
    : t('sync.neverSynced');
  const hasSavedEndpoint = Boolean(status.endpointUrl && status.endpointUrl.trim().length > 0);
  const showUnauthenticatedWarning =
    Boolean(status.unauthenticatedEndpoint) || (hasSavedEndpoint && !status.hasBearerToken);

  return (
    <div className="space-y-5">
      <SectionTitle
        title={t('sync.title')}
        desc={t('sync.desc')}
        action={
          <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-mono font-semibold bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
            <Lock className="w-3 h-3" />
            {t('sync.privacyBadge')}
          </span>
        }
      />

      {/* Status Banner */}
      <div className="rounded-[18px] bg-[var(--aether-tonal-surface-low)] p-4 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5 min-w-0">
          <div
            className={`w-9 h-9 rounded-[12px] flex items-center justify-center shrink-0 ${
              status.configured
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-chrome-muted shadow-[var(--aether-shadow-rest)]'
            }`}
          >
            <ShieldCheck className="w-4 h-4" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-[13px] font-semibold text-chrome">
                {status.syncing
                  ? t('sync.statusSyncing')
                  : status.configured
                    ? t('sync.statusConfigured')
                    : t('sync.statusUnconfigured')}
              </span>
              {status.configured && (
                <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] text-[var(--aether-tonal-teal)] shadow-[var(--aether-shadow-rest)] tabular-nums">
                  {t('sync.revisionLabel', { rev: status.revision })}
                </span>
              )}
            </div>
            <p className="text-[11px] text-chrome-muted truncate">
              {status.namespaceId
                ? `${t('sync.namespaceLabel')}: ${status.namespaceId} · ${formattedLastSync}`
                : formattedLastSync}
            </p>
          </div>
        </div>

        {status.configured && (
          <div>
            {confirmDisconnect ? (
              <div className="flex items-center gap-1.5">
                <span className="text-[11px] text-chrome-secondary">{t('sync.disconnectConfirm')}</span>
                <button
                  type="button"
                  onClick={handleDisconnect}
                  disabled={busyAction !== null}
                  className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[11px] font-semibold"
                >
                  {t('common.confirm')}
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmDisconnect(false)}
                  className="px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] text-[11px] text-chrome-secondary"
                >
                  {t('common.cancel')}
                </button>
              </div>
            ) : (
              <button
                type="button"
                onClick={() => setConfirmDisconnect(true)}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-danger-bg)] shadow-[var(--aether-shadow-rest)] text-[12px] text-chrome-secondary hover:text-[var(--aether-danger-fg)] transition-colors"
              >
                <Unplug className="w-3.5 h-3.5" />
                {t('sync.disconnectBtn')}
              </button>
            )}
          </div>
        )}
      </div>

      {status.lastError && (
        <div
          role="alert"
          className="rounded-[14px] px-3.5 py-2.5 bg-[var(--aether-danger-bg)] text-[var(--aether-danger-fg)] text-[12px] border border-[var(--aether-danger-border)]"
        >
          {status.lastError}
        </div>
      )}

      {/* Step 1: Recovery Key or Passphrase */}
      <SettingCard
        title={t('sync.step1Title')}
        description={t('sync.keyCardDesc')}
        badge={
          <span
            className={`inline-flex items-center gap-1 text-[10.5px] font-mono font-semibold px-2 py-0.5 rounded-full ${
              status.configured
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
            }`}
          >
            {status.configured ? <Check className="w-3 h-3" /> : '1'}
          </span>
        }
      >
        <div className="space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <button
              type="button"
              onClick={handleGenerateRecoverySecret}
              disabled={busyAction !== null}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
            >
              <KeyRound className="w-3.5 h-3.5" />
              {t('sync.generateRecoveryBtn')}
            </button>
          </div>

          {generatedSecret && (
            <div className="rounded-[14px] p-3.5 bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="font-mono text-[11px] font-semibold uppercase tracking-wider text-[var(--aether-tonal-teal)]">
                  {t('sync.recoverySecretLabel')}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setRevealSecret((v) => !v)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-surface)] hover:bg-[var(--aether-tonal-surface-high)] text-[11px] text-chrome-secondary hover:text-chrome"
                  >
                    {revealSecret ? <EyeOff className="w-3 h-3" /> : <Eye className="w-3 h-3" />}
                    {revealSecret ? t('sync.hideSecret') : t('sync.revealSecret')}
                  </button>
                  <button
                    type="button"
                    onClick={handleCopySecret}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-[10px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[11px] font-semibold"
                  >
                    {copiedSecret ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                    {t('sync.copySecret')}
                  </button>
                </div>
              </div>
              <code className="block font-mono text-[11.5px] break-all select-all text-chrome">
                {revealSecret ? generatedSecret : 'AETHER-••••••••-••••••••-••••••••-••••••••'}
              </code>
              <p className="text-[11px] text-[var(--aether-warning-fg)]">
                {t('sync.recoveryWarning')}
              </p>
            </div>
          )}

          <form onSubmit={handleUseRecoverySecret} className="flex flex-col sm:flex-row gap-2">
            <input
              type="password"
              value={recoveryInput}
              onChange={(e) => setRecoveryInput(e.target.value)}
              placeholder={t('sync.recoverySecretPlaceholder')}
              aria-label={t('sync.recoverySecretLabel')}
              className="flex-1 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
            />
            <button
              type="submit"
              disabled={!recoveryInput.trim() || busyAction !== null}
              className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome transition-colors disabled:opacity-50"
            >
              {t('sync.importRecoveryBtn')}
            </button>
          </form>
        </div>

        <form onSubmit={handleSetupPassphrase} className="pt-2.5 border-t border-[var(--aether-border)] space-y-2.5">
          <div className="space-y-1">
            <label
              htmlFor="sync-passphrase-input"
              className="block text-[11.5px] font-medium text-chrome-secondary"
            >
              {t('sync.passphraseLabel')}
            </label>
            <div className={`flex ${compact ? 'flex-col' : 'flex-col sm:flex-row'} gap-2`}>
              <input
                id="sync-passphrase-input"
                type="password"
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
                placeholder={t('sync.passphrasePlaceholder')}
                aria-label={t('sync.passphraseLabel')}
                className="flex-1 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12.5px] outline-none"
              />
              <button
                type="submit"
                disabled={!passphraseLongEnough || busyAction !== null}
                className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome transition-colors disabled:opacity-50"
              >
                <KeyRound className="w-3.5 h-3.5" />
                {t('sync.setupPassphraseBtn')}
              </button>
            </div>
          </div>

          <PasswordStrengthMeter
            length={Array.from(passphrase).length}
            level={strength.level}
            bits={strength.bits}
            showMinLength={false}
          />
          <p
            className={`text-[11px] tabular-nums ${
              passphraseLongEnough ? 'text-[var(--aether-tonal-teal)]' : 'text-chrome-muted'
            }`}
          >
            {t('sync.passphraseMinHint', { count: Array.from(passphrase).length })}
          </p>
        </form>
      </SettingCard>

      {/* Step 2: Connect BYOS Endpoint, Bearer Token & Background Auto-Sync */}
      <SettingCard
        title={t('sync.step2Title')}
        description={t('sync.byosCardDesc')}
        badge={
          <span
            className={`inline-flex items-center gap-1 text-[10.5px] font-mono font-semibold px-2 py-0.5 rounded-full ${
              hasSavedEndpoint
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-surface)] text-chrome-secondary'
            }`}
          >
            {hasSavedEndpoint ? <Check className="w-3 h-3" /> : '2'}
          </span>
        }
      >
        <form onSubmit={handleSaveEndpoint} noValidate className="space-y-3">
          <div className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-2'}`}>
            <label className="block space-y-1">
              <span className="text-[11.5px] font-medium text-chrome-secondary">
                {t('sync.endpointLabel')}
              </span>
              <input
                type="url"
                value={endpointUrl}
                onChange={(e) => {
                  setEndpointUrl(e.target.value);
                  if (endpointError) setEndpointError(null);
                }}
                placeholder={t('sync.endpointPlaceholder')}
                aria-label={t('sync.endpointLabel')}
                className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono outline-none"
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11.5px] font-medium text-chrome-secondary">
                {t('sync.bearerTokenLabel')}
              </span>
              <input
                type="password"
                value={bearerToken}
                onChange={(e) => setBearerToken(e.target.value)}
                placeholder={
                  status.hasBearerToken
                    ? t('sync.bearerTokenSaved')
                    : t('sync.bearerTokenPlaceholder')
                }
                aria-label={t('sync.bearerTokenLabel')}
                className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
              />
            </label>
          </div>
          {endpointError && (
            <p role="alert" className="text-[11.5px] text-[var(--aether-danger-fg)]">
              {endpointError}
            </p>
          )}
          {showUnauthenticatedWarning && (
            <div
              role="status"
              data-testid="sync-unauthenticated-warning"
              className="flex items-start gap-2 rounded-[12px] px-3 py-2 bg-[var(--aether-warning-bg,rgba(245,158,11,0.12))] text-[var(--aether-warning-fg)] text-[11.5px] border border-[var(--aether-warning-border)]"
            >
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <span>{t('sync.unauthenticatedWarning')}</span>
            </div>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="submit"
              disabled={busyAction !== null}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome transition-colors disabled:opacity-50"
            >
              <Server className="w-3.5 h-3.5" />
              {t('sync.saveEndpointBtn')}
            </button>
            <button
              type="button"
              onClick={handleRunSyncNow}
              disabled={!status.configured || !status.endpointUrl || status.syncing || busyAction !== null}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${status.syncing ? 'animate-spin' : ''}`} />
              {t('sync.syncNowBtn')}
            </button>
          </div>
        </form>

        <div className="pt-2.5 border-t border-[var(--aether-border)]">
          <SettingRow label={t('sync.autoSyncLabel')} description={t('sync.autoSyncDesc')}>
            <ToggleSwitch
              checked={Boolean(status.autoSyncEnabled)}
              onChange={handleToggleAutoSync}
              disabled={busyAction !== null}
              ariaLabel={t('sync.autoSyncLabel')}
            />
          </SettingRow>
        </div>
      </SettingCard>

      {/* Collapsible Advanced Disclosure (Collections & Local .aethersync Bundles) */}
      <div className="space-y-3">
        <button
          type="button"
          aria-expanded={advancedOpen}
          aria-controls="sync-advanced-panel"
          onClick={() => setAdvancedOpen((v) => !v)}
          className="w-full flex items-center justify-between gap-2 px-4 py-3 rounded-[14px] bg-[var(--aether-tonal-surface-low)] hover:bg-[var(--aether-tonal-surface)] text-[12px] font-medium text-chrome-secondary hover:text-chrome transition-colors"
        >
          <span className="inline-flex items-center gap-2">
            {advancedOpen ? <ChevronDown className="w-4 h-4" /> : <ChevronRight className="w-4 h-4" />}
            {t('sync.advancedToggle')}
          </span>
        </button>

        {advancedOpen && (
          <div id="sync-advanced-panel" className="space-y-4">
            {/* Selective Collection Toggles */}
            <SettingCard
              title={t('sync.collectionsCardTitle')}
              description={t('sync.collectionsCardDesc')}
              badge={
                <span className="text-[10.5px] font-mono px-2 py-0.5 rounded-full bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]">
                  {t('sync.privacyBadge')}
                </span>
              }
            >
              <div className="divide-y divide-[var(--aether-border)]">
                <SettingRow label={t('sync.colBookmarks')} description={t('sync.colBookmarksDesc')}>
                  <ToggleSwitch
                    checked={status.collections.bookmarks}
                    onChange={(val) => handleToggleCollection('bookmarks', val)}
                    ariaLabel={t('sync.colBookmarks')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.colSettings')} description={t('sync.colSettingsDesc')}>
                  <ToggleSwitch
                    checked={status.collections.settings}
                    onChange={(val) => handleToggleCollection('settings', val)}
                    ariaLabel={t('sync.colSettings')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.colWorkspaces')} description={t('sync.colWorkspacesDesc')}>
                  <ToggleSwitch
                    checked={status.collections.workspaces}
                    onChange={(val) => handleToggleCollection('workspaces', val)}
                    ariaLabel={t('sync.colWorkspaces')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.colReadingList')} description={t('sync.colReadingListDesc')}>
                  <ToggleSwitch
                    checked={status.collections.readingList}
                    onChange={(val) => handleToggleCollection('readingList', val)}
                    ariaLabel={t('sync.colReadingList')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.scopeHistory')}>
                  <ToggleSwitch
                    checked={Boolean((status.collections as ExtendedSyncCollectionsConfig).history)}
                    onChange={(val) => handleToggleCollection('history', val)}
                    ariaLabel={t('sync.scopeHistory')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.scopeOpenTabs')}>
                  <ToggleSwitch
                    checked={Boolean((status.collections as ExtendedSyncCollectionsConfig).openTabs)}
                    onChange={(val) => handleToggleCollection('openTabs', val)}
                    ariaLabel={t('sync.scopeOpenTabs')}
                  />
                </SettingRow>
                <SettingRow label={t('sync.scopeVault')}>
                  <ToggleSwitch
                    checked={Boolean((status.collections as ExtendedSyncCollectionsConfig).vault)}
                    onChange={(val) => handleToggleCollection('vault', val)}
                    ariaLabel={t('sync.scopeVault')}
                  />
                </SettingRow>
              </div>
            </SettingCard>

            {/* Local Encrypted Bundle Card */}
            <SettingCard title={t('sync.bundleCardTitle')} description={t('sync.bundleCardDesc')}>
              <label className="block space-y-1">
                <span className="text-[11.5px] font-medium text-chrome-secondary">
                  {t('sync.bundlePassphraseLabel')}
                </span>
                <input
                  type="password"
                  value={bundlePassphrase}
                  onChange={(e) => setBundlePassphrase(e.target.value)}
                  placeholder={t('sync.bundlePassphrasePlaceholder')}
                  aria-label={t('sync.bundlePassphraseLabel')}
                  className="w-full px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] outline-none"
                />
              </label>
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  onClick={handleExportBundle}
                  disabled={busyAction !== null}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
                >
                  <Upload className="w-3.5 h-3.5" />
                  {t('sync.exportBundleBtn')}
                </button>
                <button
                  type="button"
                  onClick={handleImportBundle}
                  disabled={busyAction !== null}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome transition-colors disabled:opacity-50"
                >
                  <Download className="w-3.5 h-3.5" />
                  {t('sync.importBundleBtn')}
                </button>
              </div>
            </SettingCard>
          </div>
        )}
      </div>
    </div>
  );
};
