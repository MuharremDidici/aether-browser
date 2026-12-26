import React from 'react';
import {
  Copy,
  FileSignature,
  KeyRound,
  Plus,
  Terminal,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import type { SshKeyAlgorithm, VaultSshKeySummary } from '@shared/types';
import { formatRelativeDays } from '../../vault/vaultUtils';

interface VaultSshKeysSectionProps {
  compact: boolean;
  busy: boolean;
  sshKeys: VaultSshKeySummary[];
  sshFormMode: 'none' | 'generate' | 'import';
  sshLabel: string;
  sshAlg: SshKeyAlgorithm;
  sshComment: string;
  sshScope: string;
  sshPrivateKey: string;
  workspaceOptions: Array<{ id: string; label: string }>;
  signingKeyId: string | null;
  signMessage: string;
  lastSignature: string;
  confirmDeleteSshId: string | null;
  onToggleGenerate: () => void;
  onToggleImport: () => void;
  onCloseForm: () => void;
  onSubmitSsh: (e: React.FormEvent) => void;
  onSshLabelChange: (v: string) => void;
  onSshAlgChange: (v: SshKeyAlgorithm) => void;
  onSshCommentChange: (v: string) => void;
  onSshScopeChange: (v: string) => void;
  onSshPrivateKeyChange: (v: string) => void;
  onToggleSignKey: (id: string) => void;
  onSignMessageChange: (v: string) => void;
  onSignSsh: (id: string) => void;
  onCopySecret: (text: string, label: string) => void;
  onRequestDeleteSsh: (id: string) => void;
  onCancelDeleteSsh: () => void;
  onConfirmDeleteSsh: (id: string) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const VaultSshKeysSection: React.FC<VaultSshKeysSectionProps> = ({
  compact,
  busy,
  sshKeys,
  sshFormMode,
  sshLabel,
  sshAlg,
  sshComment,
  sshScope,
  sshPrivateKey,
  workspaceOptions,
  signingKeyId,
  signMessage,
  lastSignature,
  confirmDeleteSshId,
  onToggleGenerate,
  onToggleImport,
  onCloseForm,
  onSubmitSsh,
  onSshLabelChange,
  onSshAlgChange,
  onSshCommentChange,
  onSshScopeChange,
  onSshPrivateKeyChange,
  onToggleSignKey,
  onSignMessageChange,
  onSignSsh,
  onCopySecret,
  onRequestDeleteSsh,
  onCancelDeleteSsh,
  onConfirmDeleteSsh,
  t,
}) => (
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
          onClick={onToggleGenerate}
          className="aether-btn-secondary px-2.5 py-1.5 text-caption"
        >
          <Plus className="w-3.5 h-3.5" />
          <span>{t('vault.sshGenerateBtn')}</span>
        </button>
        <button
          type="button"
          onClick={onToggleImport}
          className="aether-btn-secondary px-2.5 py-1.5 text-caption"
        >
          <Upload className="w-3.5 h-3.5" />
          <span>{t('vault.sshImportBtn')}</span>
        </button>
      </div>
    </div>

    {sshFormMode !== 'none' && (
      <form onSubmit={onSubmitSsh} className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3">
        <div className="grid gap-3 md:grid-cols-4">
          <input
            type="text"
            required
            aria-label={t('vault.sshLabelAria')}
            placeholder={t('vault.sshLabelPlaceholder')}
            value={sshLabel}
            onChange={(e) => onSshLabelChange(e.target.value)}
            className="aether-input text-caption"
          />
          <select
            aria-label={t('vault.sshAlgAria')}
            value={sshAlg}
            onChange={(e) => onSshAlgChange(e.target.value as SshKeyAlgorithm)}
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
            onChange={(e) => onSshCommentChange(e.target.value)}
            className="aether-input text-caption"
          />
          <select
            aria-label={t('vault.sshScopeAria')}
            value={sshScope}
            onChange={(e) => onSshScopeChange(e.target.value)}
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
            onChange={(e) => onSshPrivateKeyChange(e.target.value)}
            className="aether-input font-mono text-micro"
          />
        )}
        <div className="flex justify-end gap-2">
          <button type="button" onClick={onCloseForm} className="aether-btn-secondary px-3 py-1.5">
            {t('common.cancel')}
          </button>
          <button type="submit" disabled={busy} className="aether-btn-primary px-3.5 py-1.5">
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
        <div className="text-body font-medium text-chrome-secondary">{t('vault.sshKeysEmpty')}</div>
      </div>
    ) : (
      <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
        {sshKeys.map((key) => (
          <div key={key.id} className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5">
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0">
                <div className="text-body font-semibold text-chrome truncate">{key.label}</div>
                <div className="text-caption text-chrome-muted truncate">
                  {[key.comment, key.workspaceScope ? `space:${key.workspaceScope}` : '']
                    .filter(Boolean)
                    .join(' · ')}
                </div>
              </div>
              <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-surface text-chrome-secondary text-micro font-mono font-semibold shrink-0">
                {key.algorithm}
              </span>
            </div>
            <div className="rounded-ae-lg bg-tonal-surface px-3 py-2 font-mono text-caption text-chrome-secondary break-all select-text">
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
                    onChange={(e) => onSignMessageChange(e.target.value)}
                    className="aether-input flex-1 text-micro py-1.5"
                  />
                  <button
                    type="button"
                    disabled={busy || !signMessage.trim()}
                    onClick={() => onSignSsh(key.id)}
                    className="aether-btn-primary px-2.5 py-1.5 text-caption"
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
                        onCopySecret(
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
            <div className="flex items-center justify-between gap-2 text-caption text-chrome-muted">
              <span className="tabular-nums">
                {t('vault.metaCreated')}: {formatRelativeDays(key.createdAt, t)}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => onToggleSignKey(key.id)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium"
                >
                  <FileSignature className="w-3 h-3" />
                  <span>{t('vault.sshSignBtn')}</span>
                </button>
                <button
                  type="button"
                  onClick={() => onCopySecret(key.publicKeyOpenssh, key.label)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium"
                >
                  <Copy className="w-3 h-3" />
                  <span>{t('common.copy')}</span>
                </button>
                {confirmDeleteSshId === key.id ? (
                  <div className="inline-flex items-center gap-1">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => onConfirmDeleteSsh(key.id)}
                      className="aether-btn-danger px-2 py-1 rounded-ae-md text-caption"
                    >
                      {t('vault.confirmDelete')}
                    </button>
                    <button
                      type="button"
                      aria-label={t('common.cancel')}
                      onClick={onCancelDeleteSsh}
                      className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => onRequestDeleteSsh(key.id)}
                    aria-label={t('vault.sshDeleteAria', { label: key.label })}
                    className="inline-flex items-center justify-center w-6 h-6 min-w-6 min-h-6 rounded-ae-md bg-tonal-surface hover:text-status-danger-fg text-chrome-muted"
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
);
