import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Copy,
  FileSignature,
  Fingerprint,
  KeyRound,
  Loader2,
  Plus,
  Terminal,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type {
  PasskeyAlgorithm,
  SshKeyAlgorithm,
  VaultApiSecretSummary,
  VaultPasskeySummary,
  VaultSshKeySummary,
} from '@shared/types';
import { useI18n } from '../../../i18n';
import { useApi, useTabsCore } from '../../../store/useBrowserStore';
import { getLocalizedWorkspaceName } from '../../../utils/workspace';
import { formatRelativeDays } from '../../vault/vaultUtils';
import { VaultApiSecretsSection } from './VaultApiSecretsSection';

export interface VaultPasskeysTabProps {
  compact: boolean;
  onCopySecret: (text: string, label: string) => Promise<boolean>;
  onCountsLoaded?: (passkeysCount: number, sshCount: number) => void;
}

const FALLBACK_WORKSPACE = 'ws-default';

export const VaultPasskeysTab: React.FC<VaultPasskeysTabProps> = ({
  compact,
  onCopySecret,
  onCountsLoaded,
}) => {
  const api = useApi();
  const { workspaces, activeWorkspaceId } = useTabsCore();
  const { t } = useI18n();

  const initialWorkspaceId = activeWorkspaceId || workspaces[0]?.id || FALLBACK_WORKSPACE;

  const [passkeys, setPasskeys] = useState<VaultPasskeySummary[]>([]);
  const [sshKeys, setSshKeys] = useState<VaultSshKeySummary[]>([]);
  const [apiSecrets, setApiSecrets] = useState<VaultApiSecretSummary[]>([]);
  const [workspaceFilter, setWorkspaceFilter] = useState(initialWorkspaceId);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

  // Two-step inline delete confirmation states
  const [confirmDeletePkId, setConfirmDeletePkId] = useState<string | null>(null);
  const [confirmDeleteSshId, setConfirmDeleteSshId] = useState<string | null>(null);
  const [confirmDeleteSecId, setConfirmDeleteSecId] = useState<string | null>(null);

  // Passkey creation form
  const [showPasskeyForm, setShowPasskeyForm] = useState(false);
  const [pkRpId, setPkRpId] = useState('');
  const [pkUserName, setPkUserName] = useState('');
  const [pkAlgorithm, setPkAlgorithm] = useState<PasskeyAlgorithm>('ES256');

  // SSH generate / import forms
  const [sshFormMode, setSshFormMode] = useState<'none' | 'generate' | 'import'>('none');
  const [sshLabel, setSshLabel] = useState('');
  const [sshAlg, setSshAlg] = useState<SshKeyAlgorithm>('ssh-ed25519');
  const [sshComment, setSshComment] = useState('');
  const [sshScope, setSshScope] = useState('');
  const [sshPrivateKey, setSshPrivateKey] = useState('');

  // SSH signing preview
  const [signingKeyId, setSigningKeyId] = useState<string | null>(null);
  const [signMessage, setSignMessage] = useState('');
  const [lastSignature, setLastSignature] = useState<string>('');

  // API secret form & 30s auto-clear reveal map
  const [showSecretForm, setShowSecretForm] = useState(false);
  const [secName, setSecName] = useState('');
  const [secService, setSecService] = useState('');
  const [secEnvVar, setSecEnvVar] = useState('');
  const [secValue, setSecValue] = useState('');
  const [secNotes, setSecNotes] = useState('');
  const [revealedSecrets, setRevealedSecrets] = useState<Record<string, string>>({});
  const revealTimersRef = useRef<Record<string, number>>({});
  const revealSeqRef = useRef<Map<string, number>>(new Map());
  const loadSeqRef = useRef(0);
  const secretsLoadSeqRef = useRef(0);
  const signSeqRef = useRef(0);
  const mountedRef = useRef(true);

  const workspaceOptions = useMemo(() => {
    const items = workspaces.map((ws) => ({
      id: ws.id,
      label: getLocalizedWorkspaceName(ws, t),
    }));
    if (items.length === 0) {
      items.push({ id: FALLBACK_WORKSPACE, label: t('containers.personal') });
    }
    if (workspaceFilter && !items.some((item) => item.id === workspaceFilter)) {
      items.push({ id: workspaceFilter, label: workspaceFilter });
    }
    return items;
  }, [workspaces, workspaceFilter, t]);

  useEffect(() => {
    mountedRef.current = true;
    const timers = revealTimersRef.current;
    const revealSeqs = revealSeqRef.current;
    return () => {
      mountedRef.current = false;
      for (const timer of Object.values(timers)) {
        window.clearTimeout(timer);
      }
      revealTimersRef.current = {};
      revealSeqs.clear();
    };
  }, []);

  const loadCoreCredentials = useCallback(async () => {
    const reqSeq = ++loadSeqRef.current;
    setLoading(true);
    setError('');
    try {
      const [pkRes, sshRes] = await Promise.allSettled([
        typeof api.vault.passkeysList === 'function'
          ? api.vault.passkeysList()
          : Promise.resolve([] as VaultPasskeySummary[]),
        typeof api.vault.sshList === 'function'
          ? api.vault.sshList()
          : Promise.resolve([] as VaultSshKeySummary[]),
      ]);
      if (!mountedRef.current || loadSeqRef.current !== reqSeq) return;
      const errors: string[] = [];
      const safePk =
        pkRes.status === 'fulfilled' && Array.isArray(pkRes.value)
          ? pkRes.value
          : (() => {
              if (pkRes.status === 'rejected') {
                errors.push(
                  pkRes.reason instanceof Error ? pkRes.reason.message : String(pkRes.reason)
                );
              }
              return [] as VaultPasskeySummary[];
            })();
      const safeSsh =
        sshRes.status === 'fulfilled' && Array.isArray(sshRes.value)
          ? sshRes.value
          : (() => {
              if (sshRes.status === 'rejected') {
                errors.push(
                  sshRes.reason instanceof Error ? sshRes.reason.message : String(sshRes.reason)
                );
              }
              return [] as VaultSshKeySummary[];
            })();
      setPasskeys(safePk);
      setSshKeys(safeSsh);
      if (errors.length > 0) {
        setError(errors.join(' · '));
      }
      onCountsLoaded?.(safePk.length, safeSsh.length);
    } finally {
      if (mountedRef.current && loadSeqRef.current === reqSeq) {
        setLoading(false);
      }
    }
  }, [api.vault, onCountsLoaded]);

  const loadApiSecrets = useCallback(
    async (wsScope: string) => {
      const reqSeq = ++secretsLoadSeqRef.current;
      try {
        const res =
          typeof api.vault.apiSecretsList === 'function'
            ? await api.vault.apiSecretsList(wsScope.trim() || undefined)
            : ([] as VaultApiSecretSummary[]);
        if (!mountedRef.current || secretsLoadSeqRef.current !== reqSeq) return;
        setApiSecrets(Array.isArray(res) ? res : []);
      } catch (err) {
        if (!mountedRef.current || secretsLoadSeqRef.current !== reqSeq) return;
        setApiSecrets([]);
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [api.vault]
  );

  useEffect(() => {
    void loadCoreCredentials();
  }, [loadCoreCredentials]);

  useEffect(() => {
    void loadApiSecrets(workspaceFilter);
  }, [loadApiSecrets, workspaceFilter]);

  const handleCreatePasskey = async (e: React.FormEvent) => {
    e.preventDefault();
    if (typeof api.vault.passkeysCreate !== 'function') {
      setError(t('vault.pkIpcUnavailable'));
      return;
    }
    setBusy(true);
    setError('');
    try {
      await api.vault.passkeysCreate({
        rpId: pkRpId.trim(),
        userName: pkUserName.trim(),
        algorithm: pkAlgorithm,
      });
      if (!mountedRef.current) return;
      setPkRpId('');
      setPkUserName('');
      setShowPasskeyForm(false);
      await loadCoreCredentials();
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  const handleDeletePasskey = async (id: string) => {
    if (typeof api.vault.passkeysDelete !== 'function') return;
    setBusy(true);
    setError('');
    setConfirmDeletePkId(null);
    try {
      await api.vault.passkeysDelete(id);
      if (!mountedRef.current) return;
      await loadCoreCredentials();
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  const handleSubmitSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      if (sshFormMode === 'generate') {
        if (typeof api.vault.sshGenerate !== 'function') {
          throw new Error(t('vault.sshGenUnavailable'));
        }
        await api.vault.sshGenerate({
          label: sshLabel.trim(),
          algorithm: sshAlg,
          comment: sshComment.trim() || undefined,
          workspaceScope: sshScope.trim() || undefined,
        });
      } else if (sshFormMode === 'import') {
        if (typeof api.vault.sshImport !== 'function') {
          throw new Error(t('vault.sshImportUnavailable'));
        }
        await api.vault.sshImport({
          label: sshLabel.trim(),
          privateKey: sshPrivateKey.trim(),
          algorithm: sshAlg,
          comment: sshComment.trim() || undefined,
          workspaceScope: sshScope.trim() || undefined,
        });
      }
      if (!mountedRef.current) return;
      setSshLabel('');
      setSshComment('');
      setSshScope('');
      setSshPrivateKey('');
      setSshFormMode('none');
      await loadCoreCredentials();
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  const handleDeleteSsh = async (id: string) => {
    if (typeof api.vault.sshDelete !== 'function') return;
    setBusy(true);
    setError('');
    setConfirmDeleteSshId(null);
    try {
      await api.vault.sshDelete(id);
      if (!mountedRef.current) return;
      if (signingKeyId === id) {
        setSigningKeyId(null);
        setLastSignature('');
      }
      await loadCoreCredentials();
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  const handleSignSsh = async (id: string) => {
    if (typeof api.vault.sshSign !== 'function' || !signMessage.trim()) return;
    const reqSeq = ++signSeqRef.current;
    setBusy(true);
    setError('');
    try {
      const res = await api.vault.sshSign({ id, message: signMessage });
      if (!mountedRef.current || signSeqRef.current !== reqSeq) return;
      setLastSignature(res.signatureB64);
    } catch (err) {
      if (mountedRef.current && signSeqRef.current === reqSeq) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current && signSeqRef.current === reqSeq) {
        setBusy(false);
      }
    }
  };

  const handleSaveApiSecret = async (e: React.FormEvent) => {
    e.preventDefault();
    if (typeof api.vault.apiSecretsSave !== 'function') {
      setError(t('vault.secSaveUnavailable'));
      return;
    }
    const targetWs = workspaceFilter.trim() || initialWorkspaceId;
    setBusy(true);
    setError('');
    try {
      await api.vault.apiSecretsSave({
        workspaceId: targetWs,
        name: secName.trim(),
        service: secService.trim(),
        envVarName: secEnvVar.trim() || undefined,
        value: secValue,
        notes: secNotes.trim() || undefined,
      });
      if (!mountedRef.current) return;
      setSecName('');
      setSecService('');
      setSecEnvVar('');
      setSecValue('');
      setSecNotes('');
      setShowSecretForm(false);
      await loadApiSecrets(targetWs);
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  const clearRevealedSecret = (id: string) => {
    revealSeqRef.current.set(id, (revealSeqRef.current.get(id) ?? 0) + 1);
    if (revealTimersRef.current[id] !== undefined) {
      window.clearTimeout(revealTimersRef.current[id]);
      delete revealTimersRef.current[id];
    }
    setRevealedSecrets((prev) => {
      if (!(id in prev)) return prev;
      const next = { ...prev };
      delete next[id];
      return next;
    });
  };

  const handleToggleRevealSecret = async (sec: VaultApiSecretSummary) => {
    if (revealedSecrets[sec.id] !== undefined) {
      clearRevealedSecret(sec.id);
      return;
    }
    if (typeof api.vault.apiSecretsGet !== 'function') return;
    const reqSeq = (revealSeqRef.current.get(sec.id) ?? 0) + 1;
    revealSeqRef.current.set(sec.id, reqSeq);
    setError('');
    try {
      const res = await api.vault.apiSecretsGet({ id: sec.id, workspaceId: sec.workspaceId });
      if (!mountedRef.current || revealSeqRef.current.get(sec.id) !== reqSeq) return;
      setRevealedSecrets((prev) => ({ ...prev, [sec.id]: res.value }));
      if (revealTimersRef.current[sec.id] !== undefined) {
        window.clearTimeout(revealTimersRef.current[sec.id]);
      }
      revealTimersRef.current[sec.id] = window.setTimeout(() => {
        delete revealTimersRef.current[sec.id];
        if (!mountedRef.current || revealSeqRef.current.get(sec.id) !== reqSeq) return;
        setRevealedSecrets((prev) => {
          if (!(sec.id in prev)) return prev;
          const next = { ...prev };
          delete next[sec.id];
          return next;
        });
      }, 30_000);
    } catch (err) {
      if (mountedRef.current && revealSeqRef.current.get(sec.id) === reqSeq) {
        setError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleCopyApiSecret = async (sec: VaultApiSecretSummary) => {
    if (typeof api.vault.apiSecretsGet !== 'function') return;
    setError('');
    try {
      const res = await api.vault.apiSecretsGet({ id: sec.id, workspaceId: sec.workspaceId });
      if (!mountedRef.current) return;
      await onCopySecret(res.value, sec.envVarName || sec.name);
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleExportEnv = async () => {
    const ws = workspaceFilter.trim() || initialWorkspaceId;
    setError('');
    try {
      if (typeof api.vault.apiSecretsExportEnv === 'function') {
        const res = await api.vault.apiSecretsExportEnv(ws);
        if (!mountedRef.current) return;
        if (!res.envText) {
          setError(t('vault.secEnvEmpty', { workspace: ws }));
          return;
        }
        await onCopySecret(res.envText, `${ws}.env`);
      } else if (typeof api.vault.apiSecretsGet === 'function') {
        const envRows = apiSecrets.filter((s) => s.envVarName);
        if (envRows.length === 0) {
          setError(t('vault.secEnvEmpty', { workspace: ws }));
          return;
        }
        const lines: string[] = [];
        for (const row of envRows) {
          const val = await api.vault.apiSecretsGet({ id: row.id, workspaceId: row.workspaceId });
          if (!mountedRef.current) return;
          lines.push(`${row.envVarName}=${JSON.stringify(val.value)}`);
        }
        await onCopySecret(lines.join('\n'), `${ws}.env`);
      }
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleDeleteApiSecret = async (id: string) => {
    if (typeof api.vault.apiSecretsDelete !== 'function') return;
    setBusy(true);
    setError('');
    setConfirmDeleteSecId(null);
    try {
      clearRevealedSecret(id);
      await api.vault.apiSecretsDelete(id);
      if (!mountedRef.current) return;
      await loadApiSecrets(workspaceFilter);
    } catch (err) {
      if (mountedRef.current) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (mountedRef.current) {
        setBusy(false);
      }
    }
  };

  if (loading) {
    return (
      <div className="flex-1 flex items-center justify-center text-chrome-muted text-body gap-2">
        <Loader2 className="w-4 h-4 animate-spin text-tonal-teal" />
        <span>{t('vault.loading')}</span>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-y-auto space-y-6 min-h-0 pe-1">
      {error && (
        <div
          role="alert"
          className="rounded-ae-xl bg-status-danger-bg text-status-danger-fg px-3.5 py-2.5 text-caption"
        >
          {error}
        </div>
      )}

      {/* Passkeys Section */}
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
            <Fingerprint className="w-4 h-4 text-tonal-teal" />
            <span>{t('vault.passkeysTitle')}</span>
            <span className="font-mono text-micro text-chrome-muted tabular-nums">
              ({passkeys.length})
            </span>
          </h2>
          <button
            type="button"
            onClick={() => setShowPasskeyForm((v) => !v)}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-medium hover:opacity-90"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>{t('vault.pkNewBtn')}</span>
          </button>
        </div>

        {showPasskeyForm && (
          <form
            onSubmit={(e) => void handleCreatePasskey(e)}
            className="rounded-ae-2xl bg-tonal-surface-low p-4 grid gap-3 md:grid-cols-4"
          >
            <input
              type="text"
              required
              aria-label={t('vault.pkRpIdAria')}
              placeholder={t('vault.pkRpIdPlaceholder')}
              value={pkRpId}
              onChange={(e) => setPkRpId(e.target.value)}
              className="aether-input text-caption"
            />
            <input
              type="text"
              required
              aria-label={t('vault.pkUserAria')}
              placeholder={t('vault.pkUserPlaceholder')}
              value={pkUserName}
              onChange={(e) => setPkUserName(e.target.value)}
              className="aether-input text-caption"
            />
            <select
              aria-label={t('vault.pkAlgAria')}
              value={pkAlgorithm}
              onChange={(e) => setPkAlgorithm(e.target.value as PasskeyAlgorithm)}
              className="aether-input text-caption"
            >
              <option value="ES256">ES256 (P-256)</option>
              <option value="EdDSA">EdDSA (Ed25519)</option>
            </select>
            <button
              type="submit"
              disabled={busy}
              className="aether-btn-primary px-3 py-2"
            >
              {t('vault.pkCreateBtn')}
            </button>
          </form>
        )}

        {passkeys.length === 0 ? (
          <div className="rounded-ae-2xl bg-tonal-surface-low py-8 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft flex items-center justify-center">
              <Fingerprint className="w-5 h-5" />
            </div>
            <div className="text-body font-medium text-chrome-secondary">
              {t('vault.passkeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {passkeys.map((pk) => (
              <div
                key={pk.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-body font-semibold text-chrome truncate">
                      {pk.rpId}
                    </div>
                    <div className="text-micro text-chrome-muted truncate">{pk.userName}</div>
                  </div>
                  <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-teal-soft text-tonal-on-teal-soft text-micro font-mono font-semibold shrink-0">
                    {pk.algorithm}
                  </span>
                </div>
                <div className="text-micro font-mono text-chrome-muted truncate">
                  {t('vault.pkSignCount', { count: pk.signCount })} · {pk.credentialId.slice(0, 22)}...
                </div>
                <div className="flex items-center justify-between gap-2 pt-2 border-t border-chrome text-micro text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(pk.createdAt, t)}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        void onCopySecret(pk.publicKeyB64, t('vault.pkCopyLabel', { rpId: pk.rpId }))
                      }
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-micro font-medium"
                    >
                      <Copy className="w-3 h-3" />
                      <span>{t('vault.pkPubKeyBtn')}</span>
                    </button>
                    {confirmDeletePkId === pk.id ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleDeletePasskey(pk.id)}
                          className="aether-btn-danger px-2 py-1 rounded-ae-md text-micro"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          onClick={() => setConfirmDeletePkId(null)}
                          className="p-1 rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setConfirmDeletePkId(pk.id)}
                        aria-label={t('vault.pkDeleteAria', { rpId: pk.rpId })}
                        className="inline-flex items-center p-1 rounded-ae-md bg-tonal-surface hover:text-status-danger-fg text-chrome-muted"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* SSH Keys Section */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
            <Terminal className="w-4 h-4 text-tonal-indigo" />
            <span>{t('vault.sshKeysTitle')}</span>
            <span className="font-mono text-micro text-chrome-muted tabular-nums">
              ({sshKeys.length})
            </span>
          </h2>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setSshFormMode((m) => (m === 'generate' ? 'none' : 'generate'))}
              className="aether-btn-secondary px-2.5 py-1.5 text-micro"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>{t('vault.sshGenerateBtn')}</span>
            </button>
            <button
              type="button"
              onClick={() => setSshFormMode((m) => (m === 'import' ? 'none' : 'import'))}
              className="aether-btn-secondary px-2.5 py-1.5 text-micro"
            >
              <Upload className="w-3.5 h-3.5" />
              <span>{t('vault.sshImportBtn')}</span>
            </button>
          </div>
        </div>

        {sshFormMode !== 'none' && (
          <form
            onSubmit={(e) => void handleSubmitSsh(e)}
            className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3"
          >
            <div className="grid gap-3 md:grid-cols-4">
              <input
                type="text"
                required
                aria-label={t('vault.sshLabelAria')}
                placeholder={t('vault.sshLabelPlaceholder')}
                value={sshLabel}
                onChange={(e) => setSshLabel(e.target.value)}
                className="aether-input text-caption"
              />
              <select
                aria-label={t('vault.sshAlgAria')}
                value={sshAlg}
                onChange={(e) => setSshAlg(e.target.value as SshKeyAlgorithm)}
                className="aether-input text-caption"
              >
                <option value="ssh-ed25519">Ed25519</option>
                <option value="ecdsa-sha2-nistp256">ECDSA P-256</option>
              </select>
              <input
                type="text"
                aria-label={t('vault.sshCommentAria')}
                placeholder={t('vault.sshCommentPlaceholder')}
                value={sshComment}
                onChange={(e) => setSshComment(e.target.value)}
                className="aether-input text-caption"
              />
              <select
                aria-label={t('vault.sshScopeAria')}
                value={sshScope}
                onChange={(e) => setSshScope(e.target.value)}
                className="aether-input text-caption"
              >
                <option value="">{t('vault.sshScopeAll')}</option>
                {workspaceOptions.map((ws) => (
                  <option key={ws.id} value={ws.id}>
                    {ws.label}
                  </option>
                ))}
              </select>
            </div>
            {sshFormMode === 'import' && (
              <textarea
                required
                rows={4}
                aria-label={t('vault.sshPrivateKeyAria')}
                placeholder={t('vault.sshPrivateKeyPlaceholder')}
                value={sshPrivateKey}
                onChange={(e) => setSshPrivateKey(e.target.value)}
                className="aether-input font-mono text-micro"
              />
            )}
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setSshFormMode('none')}
                className="aether-btn-secondary px-3 py-1.5"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                disabled={busy}
                className="aether-btn-primary px-3.5 py-1.5"
              >
                {sshFormMode === 'generate'
                  ? t('vault.sshGenerateSubmit')
                  : t('vault.sshImportSubmit')}
              </button>
            </div>
          </form>
        )}

        {sshKeys.length === 0 ? (
          <div className="rounded-ae-2xl bg-tonal-surface-low py-8 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-ae-lg bg-tonal-surface text-chrome-secondary flex items-center justify-center">
              <KeyRound className="w-5 h-5" />
            </div>
            <div className="text-body font-medium text-chrome-secondary">
              {t('vault.sshKeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {sshKeys.map((key) => (
              <div
                key={key.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-body font-semibold text-chrome truncate">
                      {key.label}
                    </div>
                    <div className="text-micro text-chrome-muted truncate">
                      {[key.comment, key.workspaceScope ? `space:${key.workspaceScope}` : '']
                        .filter(Boolean)
                        .join(' · ')}
                    </div>
                  </div>
                  <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-surface text-chrome-secondary text-micro font-mono font-semibold shrink-0">
                    {key.algorithm}
                  </span>
                </div>
                <div className="rounded-ae-lg bg-tonal-surface px-3 py-2 font-mono text-micro text-chrome-secondary break-all select-text">
                  {key.fingerprintSha256}
                </div>
                {signingKeyId === key.id && (
                  <div className="space-y-2 pt-1">
                    <div className="flex gap-2">
                      <input
                        type="text"
                        aria-label={t('vault.sshSignMessageAria')}
                        placeholder={t('vault.sshSignMessagePlaceholder')}
                        value={signMessage}
                        onChange={(e) => setSignMessage(e.target.value)}
                        className="aether-input flex-1 text-micro py-1.5"
                      />
                      <button
                        type="button"
                        disabled={busy || !signMessage.trim()}
                        onClick={() => void handleSignSsh(key.id)}
                        className="aether-btn-primary px-2.5 py-1.5 text-micro"
                      >
                        {t('vault.sshSignBtn')}
                      </button>
                    </div>
                    {lastSignature && (
                      <div className="flex items-center justify-between gap-2 rounded-ae-lg bg-tonal-surface px-2.5 py-1.5">
                        <span className="font-mono text-micro text-chrome-secondary truncate">
                          {lastSignature}
                        </span>
                        <button
                          type="button"
                          onClick={() =>
                            void onCopySecret(
                              lastSignature,
                              t('vault.sshSigCopyLabel', { label: key.label })
                            )
                          }
                          className="text-micro text-tonal-teal shrink-0"
                        >
                          {t('common.copy')}
                        </button>
                      </div>
                    )}
                  </div>
                )}
                <div className="flex items-center justify-between gap-2 text-micro text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(key.createdAt, t)}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => {
                        setSigningKeyId((cur) => (cur === key.id ? null : key.id));
                        setLastSignature('');
                      }}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-micro font-medium"
                    >
                      <FileSignature className="w-3 h-3" />
                      <span>{t('vault.sshSignBtn')}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void onCopySecret(key.publicKeyOpenssh, key.label)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-micro font-medium"
                    >
                      <Copy className="w-3 h-3" />
                      <span>{t('common.copy')}</span>
                    </button>
                    {confirmDeleteSshId === key.id ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleDeleteSsh(key.id)}
                          className="aether-btn-danger px-2 py-1 rounded-ae-md text-micro"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          onClick={() => setConfirmDeleteSshId(null)}
                          className="p-1 rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setConfirmDeleteSshId(key.id)}
                        aria-label={t('vault.sshDeleteAria', { label: key.label })}
                        className="inline-flex items-center p-1 rounded-ae-md bg-tonal-surface hover:text-status-danger-fg text-chrome-muted"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <VaultApiSecretsSection
        compact={compact}
        busy={busy}
        apiSecrets={apiSecrets}
        workspaceFilter={workspaceFilter}
        initialWorkspaceId={initialWorkspaceId}
        workspaceOptions={workspaceOptions}
        showSecretForm={showSecretForm}
        secName={secName}
        secService={secService}
        secEnvVar={secEnvVar}
        secValue={secValue}
        secNotes={secNotes}
        revealedSecrets={revealedSecrets}
        confirmDeleteSecId={confirmDeleteSecId}
        onWorkspaceFilterChange={setWorkspaceFilter}
        onExportEnv={() => void handleExportEnv()}
        onToggleSecretForm={() => setShowSecretForm((v) => !v)}
        onCloseSecretForm={() => setShowSecretForm(false)}
        onSaveApiSecret={(e) => void handleSaveApiSecret(e)}
        onSecNameChange={setSecName}
        onSecServiceChange={setSecService}
        onSecEnvVarChange={setSecEnvVar}
        onSecValueChange={setSecValue}
        onSecNotesChange={setSecNotes}
        onToggleRevealSecret={(sec) => void handleToggleRevealSecret(sec)}
        onCopyApiSecret={(sec) => void handleCopyApiSecret(sec)}
        onRequestDeleteSecret={setConfirmDeleteSecId}
        onCancelDeleteSecret={() => setConfirmDeleteSecId(null)}
        onConfirmDeleteSecret={(id) => void handleDeleteApiSecret(id)}
      />
    </div>
  );
};
