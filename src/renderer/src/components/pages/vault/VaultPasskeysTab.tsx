import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  Copy,
  Download,
  Eye,
  EyeOff,
  FileSignature,
  Fingerprint,
  KeyRound,
  Loader2,
  Plus,
  Terminal,
  Trash2,
  Upload,
} from 'lucide-react';
import type {
  PasskeyAlgorithm,
  SshKeyAlgorithm,
  VaultPasskeySummary,
  VaultSshKeySummary,
} from '@shared/types';
import { useI18n } from '../../../i18n';
import { useApi } from '../../../store/useBrowserStore';
import { formatRelativeDays } from '../../vault/vaultUtils';

interface VaultApiSecretSummary {
  id: string;
  workspaceId: string;
  name: string;
  service: string;
  envVarName?: string;
  createdAt: number;
  updatedAt: number;
  lastUsedAt?: number;
}

interface ExtendedVaultDevApi {
  passkeysList?: (rpId?: string) => Promise<VaultPasskeySummary[]>;
  passkeysCreate?: (payload: {
    rpId: string;
    userName: string;
    userHandle?: string;
    algorithm: PasskeyAlgorithm;
  }) => Promise<VaultPasskeySummary>;
  passkeysDelete?: (id: string) => Promise<boolean>;
  sshList?: (workspaceId?: string) => Promise<VaultSshKeySummary[]>;
  sshGenerate?: (payload: {
    label: string;
    algorithm: SshKeyAlgorithm;
    comment?: string;
    workspaceScope?: string;
  }) => Promise<VaultSshKeySummary>;
  sshImport?: (payload: {
    label: string;
    privateKey: string;
    algorithm?: SshKeyAlgorithm;
    comment?: string;
    workspaceScope?: string;
  }) => Promise<VaultSshKeySummary>;
  sshDelete?: (id: string) => Promise<boolean>;
  sshSign?: (payload: { id: string; message?: string; dataB64?: string }) => Promise<{
    keyId: string;
    algorithm: SshKeyAlgorithm;
    fingerprintSha256: string;
    signatureB64: string;
  }>;
  apiSecretsList?: (workspaceId?: string) => Promise<VaultApiSecretSummary[]>;
  apiSecretsSave?: (payload: {
    workspaceId: string;
    name: string;
    service: string;
    envVarName?: string;
    value: string;
    notes?: string;
  }) => Promise<VaultApiSecretSummary>;
  apiSecretsGet?: (payload: {
    id: string;
    workspaceId: string;
  }) => Promise<{ id: string; workspaceId: string; value: string }>;
  apiSecretsExportEnv?: (workspaceId: string) => Promise<{
    workspaceId: string;
    envText: string;
    count: number;
  }>;
  apiSecretsDelete?: (id: string) => Promise<boolean>;
}

export interface VaultPasskeysTabProps {
  compact: boolean;
  onCopySecret: (text: string, label: string) => Promise<boolean>;
  onCountsLoaded?: (passkeysCount: number, sshCount: number) => void;
}

const DEFAULT_WORKSPACE = 'ws-default';

export const VaultPasskeysTab: React.FC<VaultPasskeysTabProps> = ({
  compact,
  onCopySecret,
  onCountsLoaded,
}) => {
  const api = useApi();
  const devApi = api.vault as unknown as ExtendedVaultDevApi;
  const { t } = useI18n();

  const [passkeys, setPasskeys] = useState<VaultPasskeySummary[]>([]);
  const [sshKeys, setSshKeys] = useState<VaultSshKeySummary[]>([]);
  const [apiSecrets, setApiSecrets] = useState<VaultApiSecretSummary[]>([]);
  const [workspaceFilter, setWorkspaceFilter] = useState(DEFAULT_WORKSPACE);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);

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
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      for (const timer of Object.values(revealTimersRef.current)) {
        window.clearTimeout(timer);
      }
      revealTimersRef.current = {};
    };
  }, []);

  const loadAll = useCallback(
    async (wsScope: string) => {
      setLoading(true);
      setError('');
      try {
        const [pkList, sshList, secList] = await Promise.all([
          typeof devApi.passkeysList === 'function'
            ? devApi.passkeysList().catch(() => [] as VaultPasskeySummary[])
            : Promise.resolve([] as VaultPasskeySummary[]),
          typeof devApi.sshList === 'function'
            ? devApi.sshList().catch(() => [] as VaultSshKeySummary[])
            : Promise.resolve([] as VaultSshKeySummary[]),
          typeof devApi.apiSecretsList === 'function'
            ? devApi
                .apiSecretsList(wsScope.trim() || undefined)
                .catch(() => [] as VaultApiSecretSummary[])
            : Promise.resolve([] as VaultApiSecretSummary[]),
        ]);
        if (!mountedRef.current) return;
        const safePk = Array.isArray(pkList) ? pkList : [];
        const safeSsh = Array.isArray(sshList) ? sshList : [];
        const safeSec = Array.isArray(secList) ? secList : [];
        setPasskeys(safePk);
        setSshKeys(safeSsh);
        setApiSecrets(safeSec);
        onCountsLoaded?.(safePk.length, safeSsh.length);
      } finally {
        if (mountedRef.current) setLoading(false);
      }
    },
    [devApi, onCountsLoaded]
  );

  useEffect(() => {
    void loadAll(workspaceFilter);
  }, [loadAll, workspaceFilter]);

  const handleCreatePasskey = async (e: React.FormEvent) => {
    e.preventDefault();
    if (typeof devApi.passkeysCreate !== 'function') {
      setError('Passkey creation IPC is unavailable');
      return;
    }
    setBusy(true);
    setError('');
    try {
      await devApi.passkeysCreate({
        rpId: pkRpId.trim(),
        userName: pkUserName.trim(),
        algorithm: pkAlgorithm,
      });
      setPkRpId('');
      setPkUserName('');
      setShowPasskeyForm(false);
      await loadAll(workspaceFilter);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeletePasskey = async (id: string) => {
    if (typeof devApi.passkeysDelete !== 'function') return;
    setBusy(true);
    setError('');
    try {
      await devApi.passkeysDelete(id);
      await loadAll(workspaceFilter);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSubmitSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError('');
    try {
      if (sshFormMode === 'generate') {
        if (typeof devApi.sshGenerate !== 'function') {
          throw new Error('SSH key generation IPC is unavailable');
        }
        await devApi.sshGenerate({
          label: sshLabel.trim(),
          algorithm: sshAlg,
          comment: sshComment.trim() || undefined,
          workspaceScope: sshScope.trim() || undefined,
        });
      } else if (sshFormMode === 'import') {
        if (typeof devApi.sshImport !== 'function') {
          throw new Error('SSH key import IPC is unavailable');
        }
        await devApi.sshImport({
          label: sshLabel.trim(),
          privateKey: sshPrivateKey.trim(),
          algorithm: sshAlg,
          comment: sshComment.trim() || undefined,
          workspaceScope: sshScope.trim() || undefined,
        });
      }
      setSshLabel('');
      setSshComment('');
      setSshScope('');
      setSshPrivateKey('');
      setSshFormMode('none');
      await loadAll(workspaceFilter);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteSsh = async (id: string) => {
    if (typeof devApi.sshDelete !== 'function') return;
    setBusy(true);
    setError('');
    try {
      await devApi.sshDelete(id);
      if (signingKeyId === id) {
        setSigningKeyId(null);
        setLastSignature('');
      }
      await loadAll(workspaceFilter);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSignSsh = async (id: string) => {
    if (typeof devApi.sshSign !== 'function' || !signMessage.trim()) return;
    setBusy(true);
    setError('');
    try {
      const res = await devApi.sshSign({ id, message: signMessage });
      setLastSignature(res.signatureB64);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSaveApiSecret = async (e: React.FormEvent) => {
    e.preventDefault();
    if (typeof devApi.apiSecretsSave !== 'function') {
      setError('API secret save IPC is unavailable');
      return;
    }
    const targetWs = workspaceFilter.trim() || DEFAULT_WORKSPACE;
    setBusy(true);
    setError('');
    try {
      await devApi.apiSecretsSave({
        workspaceId: targetWs,
        name: secName.trim(),
        service: secService.trim(),
        envVarName: secEnvVar.trim() || undefined,
        value: secValue,
        notes: secNotes.trim() || undefined,
      });
      setSecName('');
      setSecService('');
      setSecEnvVar('');
      setSecValue('');
      setSecNotes('');
      setShowSecretForm(false);
      await loadAll(targetWs);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const clearRevealedSecret = (id: string) => {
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
    if (typeof devApi.apiSecretsGet !== 'function') return;
    setError('');
    try {
      const res = await devApi.apiSecretsGet({ id: sec.id, workspaceId: sec.workspaceId });
      if (!mountedRef.current) return;
      setRevealedSecrets((prev) => ({ ...prev, [sec.id]: res.value }));
      if (revealTimersRef.current[sec.id] !== undefined) {
        window.clearTimeout(revealTimersRef.current[sec.id]);
      }
      revealTimersRef.current[sec.id] = window.setTimeout(() => {
        delete revealTimersRef.current[sec.id];
        if (!mountedRef.current) return;
        setRevealedSecrets((prev) => {
          if (!(sec.id in prev)) return prev;
          const next = { ...prev };
          delete next[sec.id];
          return next;
        });
      }, 30_000);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleCopyApiSecret = async (sec: VaultApiSecretSummary) => {
    if (typeof devApi.apiSecretsGet !== 'function') return;
    setError('');
    try {
      const res = await devApi.apiSecretsGet({ id: sec.id, workspaceId: sec.workspaceId });
      await onCopySecret(res.value, sec.envVarName || sec.name);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleExportEnv = async () => {
    const ws = workspaceFilter.trim() || DEFAULT_WORKSPACE;
    setError('');
    try {
      if (typeof devApi.apiSecretsExportEnv === 'function') {
        const res = await devApi.apiSecretsExportEnv(ws);
        if (!res.envText) {
          setError(`No .env variables configured for ${ws}`);
          return;
        }
        await onCopySecret(res.envText, `${ws}.env`);
      } else if (typeof devApi.apiSecretsGet === 'function') {
        const envRows = apiSecrets.filter((s) => s.envVarName);
        if (envRows.length === 0) {
          setError(`No .env variables configured for ${ws}`);
          return;
        }
        const lines: string[] = [];
        for (const row of envRows) {
          const val = await devApi.apiSecretsGet({ id: row.id, workspaceId: row.workspaceId });
          lines.push(`${row.envVarName}=${JSON.stringify(val.value)}`);
        }
        await onCopySecret(lines.join('\n'), `${ws}.env`);
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteApiSecret = async (id: string) => {
    if (typeof devApi.apiSecretsDelete !== 'function') return;
    setBusy(true);
    setError('');
    try {
      clearRevealedSecret(id);
      await devApi.apiSecretsDelete(id);
      await loadAll(workspaceFilter);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  if (loading) {
    return (
      <div className="flex-1 flex items-center justify-center text-chrome-muted text-[13px] gap-2">
        <Loader2 className="w-4 h-4 animate-spin text-[var(--aether-tonal-teal)]" />
        <span>{t('vault.loading')}</span>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-y-auto space-y-6 min-h-0 pr-1">
      {error && (
        <div className="rounded-r-xl bg-[var(--aether-danger-bg,rgba(239,68,68,0.12))] text-[var(--aether-danger-fg,#f87171)] px-3.5 py-2.5 text-[12px]">
          {error}
        </div>
      )}

      {/* Passkeys Section */}
      <section className="space-y-3">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
            <Fingerprint className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
            <span>{t('vault.passkeysTitle')}</span>
            <span className="font-mono text-[11.5px] text-chrome-muted tabular-nums">
              ({passkeys.length})
            </span>
          </h2>
          <button
            type="button"
            onClick={() => setShowPasskeyForm((v) => !v)}
            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11.5px] font-medium hover:opacity-90"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>New Passkey</span>
          </button>
        </div>

        {showPasskeyForm && (
          <form
            onSubmit={(e) => void handleCreatePasskey(e)}
            className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 grid gap-3 md:grid-cols-4"
          >
            <input
              type="text"
              required
              placeholder="RP ID (e.g. github.com)"
              value={pkRpId}
              onChange={(e) => setPkRpId(e.target.value)}
              className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
            />
            <input
              type="text"
              required
              placeholder="User name / email"
              value={pkUserName}
              onChange={(e) => setPkUserName(e.target.value)}
              className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
            />
            <select
              value={pkAlgorithm}
              onChange={(e) => setPkAlgorithm(e.target.value as PasskeyAlgorithm)}
              className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
            >
              <option value="ES256">ES256 (P-256)</option>
              <option value="EdDSA">EdDSA (Ed25519)</option>
            </select>
            <button
              type="submit"
              disabled={busy}
              className="rounded-r-lg bg-[var(--aether-tonal-teal)] text-white px-3 py-2 text-[12px] font-medium disabled:opacity-60"
            >
              Create
            </button>
          </form>
        )}

        {passkeys.length === 0 ? (
          <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-8 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <Fingerprint className="w-5 h-5" />
            </div>
            <div className="text-[13px] font-medium text-chrome-secondary">
              {t('vault.passkeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {passkeys.map((pk) => (
              <div
                key={pk.id}
                className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-semibold text-chrome truncate">
                      {pk.rpId}
                    </div>
                    <div className="text-[11.5px] text-chrome-muted truncate">{pk.userName}</div>
                  </div>
                  <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-mono font-semibold shrink-0">
                    {pk.algorithm}
                  </span>
                </div>
                <div className="text-[10.5px] font-mono text-chrome-muted truncate">
                  signCount: {pk.signCount} · {pk.credentialId.slice(0, 22)}...
                </div>
                <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--aether-border)] text-[11px] text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(pk.createdAt, t)}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void onCopySecret(pk.publicKeyB64, `${pk.rpId} public key`)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                    >
                      <Copy className="w-3 h-3" />
                      <span>PubKey</span>
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleDeletePasskey(pk.id)}
                      aria-label={`Delete passkey ${pk.rpId}`}
                      className="inline-flex items-center p-1 rounded-r-md bg-tonal-tile hover:text-[var(--aether-danger-fg,#f87171)] text-chrome-muted"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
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
          <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
            <Terminal className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />
            <span>{t('vault.sshKeysTitle')}</span>
            <span className="font-mono text-[11.5px] text-chrome-muted tabular-nums">
              ({sshKeys.length})
            </span>
          </h2>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setSshFormMode((m) => (m === 'generate' ? 'none' : 'generate'))}
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-lg bg-tonal-tile text-chrome text-[11.5px] font-medium hover:bg-[var(--aether-tonal-surface)]"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Generate</span>
            </button>
            <button
              type="button"
              onClick={() => setSshFormMode((m) => (m === 'import' ? 'none' : 'import'))}
              className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-r-lg bg-tonal-tile text-chrome text-[11.5px] font-medium hover:bg-[var(--aether-tonal-surface)]"
            >
              <Upload className="w-3.5 h-3.5" />
              <span>Import</span>
            </button>
          </div>
        </div>

        {sshFormMode !== 'none' && (
          <form
            onSubmit={(e) => void handleSubmitSsh(e)}
            className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-3"
          >
            <div className="grid gap-3 md:grid-cols-4">
              <input
                type="text"
                required
                placeholder="Label (e.g. Work GitHub)"
                value={sshLabel}
                onChange={(e) => setSshLabel(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              />
              <select
                value={sshAlg}
                onChange={(e) => setSshAlg(e.target.value as SshKeyAlgorithm)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              >
                <option value="ssh-ed25519">Ed25519</option>
                <option value="ecdsa-sha2-nistp256">ECDSA P-256</option>
              </select>
              <input
                type="text"
                placeholder="Comment (optional)"
                value={sshComment}
                onChange={(e) => setSshComment(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              />
              <input
                type="text"
                placeholder="Workspace scope (optional)"
                value={sshScope}
                onChange={(e) => setSshScope(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              />
            </div>
            {sshFormMode === 'import' && (
              <textarea
                required
                rows={4}
                placeholder="Paste unencrypted OpenSSH private key PEM or 32-byte hex/base64 seed"
                value={sshPrivateKey}
                onChange={(e) => setSshPrivateKey(e.target.value)}
                className="w-full rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[11px] text-chrome outline-none"
              />
            )}
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setSshFormMode('none')}
                className="px-3 py-1.5 rounded-r-lg bg-tonal-tile text-[12px] text-chrome-secondary"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={busy}
                className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-white text-[12px] font-medium disabled:opacity-60"
              >
                {sshFormMode === 'generate' ? 'Generate Key' : 'Import Key'}
              </button>
            </div>
          </form>
        )}

        {sshKeys.length === 0 ? (
          <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-8 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-r-xl bg-[var(--aether-tonal-surface)] text-chrome-secondary flex items-center justify-center">
              <KeyRound className="w-5 h-5" />
            </div>
            <div className="text-[13px] font-medium text-chrome-secondary">
              {t('vault.sshKeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {sshKeys.map((key) => (
              <div
                key={key.id}
                className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-semibold text-chrome truncate">
                      {key.label}
                    </div>
                    <div className="text-[11.5px] text-chrome-muted truncate">
                      {[key.comment, key.workspaceScope ? `space:${key.workspaceScope}` : '']
                        .filter(Boolean)
                        .join(' · ')}
                    </div>
                  </div>
                  <span className="px-2 py-0.5 rounded-[6px] bg-tonal-tile text-chrome-secondary text-[11px] font-mono font-semibold shrink-0">
                    {key.algorithm}
                  </span>
                </div>
                <div className="rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[11px] text-chrome-secondary break-all select-text">
                  {key.fingerprintSha256}
                </div>
                {signingKeyId === key.id && (
                  <div className="space-y-2 pt-1">
                    <div className="flex gap-2">
                      <input
                        type="text"
                        placeholder="Challenge / message to sign"
                        value={signMessage}
                        onChange={(e) => setSignMessage(e.target.value)}
                        className="flex-1 rounded-r-lg bg-tonal-tile px-2.5 py-1.5 text-[11.5px] text-chrome outline-none"
                      />
                      <button
                        type="button"
                        disabled={busy || !signMessage.trim()}
                        onClick={() => void handleSignSsh(key.id)}
                        className="px-2.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-white text-[11px] font-medium disabled:opacity-50"
                      >
                        Sign
                      </button>
                    </div>
                    {lastSignature && (
                      <div className="flex items-center justify-between gap-2 rounded-r-lg bg-tonal-tile px-2.5 py-1.5">
                        <span className="font-mono text-[10.5px] text-chrome-secondary truncate">
                          {lastSignature}
                        </span>
                        <button
                          type="button"
                          onClick={() => void onCopySecret(lastSignature, `${key.label} signature`)}
                          className="text-[10.5px] text-[var(--aether-tonal-teal)] shrink-0"
                        >
                          Copy
                        </button>
                      </div>
                    )}
                  </div>
                )}
                <div className="flex items-center justify-between gap-2 text-[11px] text-chrome-muted">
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
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                    >
                      <FileSignature className="w-3 h-3" />
                      <span>Sign</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void onCopySecret(key.publicKeyOpenssh, key.label)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                    >
                      <Copy className="w-3 h-3" />
                      <span>{t('common.copy')}</span>
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleDeleteSsh(key.id)}
                      aria-label={`Delete SSH key ${key.label}`}
                      className="inline-flex items-center p-1 rounded-r-md bg-tonal-tile hover:text-[var(--aether-danger-fg,#f87171)] text-chrome-muted"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Workspace API & .env Secrets Section */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
            <KeyRound className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
            <span>Workspace API &amp; .env Secrets</span>
            <span className="font-mono text-[11.5px] text-chrome-muted tabular-nums">
              ({apiSecrets.length})
            </span>
          </h2>
          <div className="flex flex-wrap items-center gap-1.5">
            <input
              type="text"
              value={workspaceFilter}
              onChange={(e) => setWorkspaceFilter(e.target.value)}
              placeholder="Workspace ID"
              aria-label="Workspace scope filter"
              className="w-32 rounded-r-lg bg-tonal-tile px-2.5 py-1.5 font-mono text-[11px] text-chrome outline-none"
            />
            <button
              type="button"
              onClick={() => void handleExportEnv()}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-lg bg-tonal-tile text-chrome text-[11.5px] font-medium hover:bg-[var(--aether-tonal-surface)]"
            >
              <Download className="w-3.5 h-3.5" />
              <span>Export .env</span>
            </button>
            <button
              type="button"
              onClick={() => setShowSecretForm((v) => !v)}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11.5px] font-medium hover:opacity-90"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Add Secret</span>
            </button>
          </div>
        </div>

        {showSecretForm && (
          <form
            onSubmit={(e) => void handleSaveApiSecret(e)}
            className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-3"
          >
            <div className="grid gap-3 md:grid-cols-2">
              <input
                type="text"
                required
                placeholder="Name (e.g. OpenAI Prod)"
                value={secName}
                onChange={(e) => setSecName(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              />
              <input
                type="text"
                placeholder="Service (e.g. openai)"
                value={secService}
                onChange={(e) => setSecService(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
              />
              <input
                type="text"
                placeholder="ENV var (e.g. OPENAI_API_KEY)"
                value={secEnvVar}
                onChange={(e) => setSecEnvVar(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[12px] text-chrome outline-none"
              />
              <input
                type="password"
                required
                placeholder="Secret value"
                value={secValue}
                onChange={(e) => setSecValue(e.target.value)}
                className="rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[12px] text-chrome outline-none"
              />
            </div>
            <input
              type="text"
              placeholder="Notes (optional)"
              value={secNotes}
              onChange={(e) => setSecNotes(e.target.value)}
              className="w-full rounded-r-lg bg-tonal-tile px-3 py-2 text-[12px] text-chrome outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowSecretForm(false)}
                className="px-3 py-1.5 rounded-r-lg bg-tonal-tile text-[12px] text-chrome-secondary"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={busy}
                className="px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal)] text-white text-[12px] font-medium disabled:opacity-60"
              >
                Save Secret
              </button>
            </div>
          </form>
        )}

        {apiSecrets.length === 0 ? (
          <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-8 px-6 text-center text-[13px] font-medium text-chrome-secondary">
            No API secrets saved for workspace <span className="font-mono">{workspaceFilter || DEFAULT_WORKSPACE}</span>.
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {apiSecrets.map((sec) => {
              const revealedVal = revealedSecrets[sec.id];
              return (
                <div
                  key={sec.id}
                  className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="text-[13.5px] font-semibold text-chrome truncate">
                        {sec.name}
                      </div>
                      <div className="text-[11.5px] text-chrome-muted truncate">
                        {[sec.service, `space:${sec.workspaceId}`].filter(Boolean).join(' · ')}
                      </div>
                    </div>
                    {sec.envVarName && (
                      <span className="px-2 py-0.5 rounded-[6px] bg-tonal-tile text-chrome-secondary text-[11px] font-mono font-semibold shrink-0">
                        {sec.envVarName}
                      </span>
                    )}
                  </div>
                  <div className="rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[11px] text-chrome-secondary break-all">
                    {revealedVal !== undefined ? revealedVal : '••••••••••••••••••••••••'}
                  </div>
                  <div className="flex items-center justify-between gap-2 text-[11px] text-chrome-muted">
                    <span className="tabular-nums">
                      {t('vault.metaCreated')}: {formatRelativeDays(sec.updatedAt, t)}
                    </span>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => void handleToggleRevealSecret(sec)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                      >
                        {revealedVal !== undefined ? (
                          <EyeOff className="w-3 h-3" />
                        ) : (
                          <Eye className="w-3 h-3" />
                        )}
                        <span>{revealedVal !== undefined ? 'Hide' : 'Reveal'}</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleCopyApiSecret(sec)}
                        className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                      >
                        <Copy className="w-3 h-3" />
                        <span>{t('common.copy')}</span>
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleDeleteApiSecret(sec.id)}
                        aria-label={`Delete secret ${sec.name}`}
                        className="inline-flex items-center p-1 rounded-r-md bg-tonal-tile hover:text-[var(--aether-danger-fg,#f87171)] text-chrome-muted"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
};
