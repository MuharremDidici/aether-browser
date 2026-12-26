import React from 'react';
import { Copy, Download, Eye, EyeOff, KeyRound, Plus, Trash2, X } from 'lucide-react';
import type { VaultApiSecretSummary } from '@shared/types';
import { useI18n } from '../../../i18n';
import { formatRelativeDays } from '../../vault/vaultUtils';

interface VaultApiSecretsSectionProps {
  compact: boolean;
  busy: boolean;
  apiSecrets: VaultApiSecretSummary[];
  workspaceFilter: string;
  initialWorkspaceId: string;
  workspaceOptions: Array<{ id: string; label: string }>;
  showSecretForm: boolean;
  secName: string;
  secService: string;
  secEnvVar: string;
  secValue: string;
  secNotes: string;
  revealedSecrets: Record<string, string>;
  confirmDeleteSecId: string | null;
  onWorkspaceFilterChange: (ws: string) => void;
  onExportEnv: () => void;
  onToggleSecretForm: () => void;
  onCloseSecretForm: () => void;
  onSaveApiSecret: (e: React.FormEvent) => void;
  onSecNameChange: (v: string) => void;
  onSecServiceChange: (v: string) => void;
  onSecEnvVarChange: (v: string) => void;
  onSecValueChange: (v: string) => void;
  onSecNotesChange: (v: string) => void;
  onToggleRevealSecret: (sec: VaultApiSecretSummary) => void;
  onCopyApiSecret: (sec: VaultApiSecretSummary) => void;
  onRequestDeleteSecret: (id: string) => void;
  onCancelDeleteSecret: () => void;
  onConfirmDeleteSecret: (id: string) => void;
}

export const VaultApiSecretsSection: React.FC<VaultApiSecretsSectionProps> = ({
  compact,
  busy,
  apiSecrets,
  workspaceFilter,
  initialWorkspaceId,
  workspaceOptions,
  showSecretForm,
  secName,
  secService,
  secEnvVar,
  secValue,
  secNotes,
  revealedSecrets,
  confirmDeleteSecId,
  onWorkspaceFilterChange,
  onExportEnv,
  onToggleSecretForm,
  onCloseSecretForm,
  onSaveApiSecret,
  onSecNameChange,
  onSecServiceChange,
  onSecEnvVarChange,
  onSecValueChange,
  onSecNotesChange,
  onToggleRevealSecret,
  onCopyApiSecret,
  onRequestDeleteSecret,
  onCancelDeleteSecret,
  onConfirmDeleteSecret,
}) => {
  const { t } = useI18n();

  return (
    <section className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-subhead font-semibold text-chrome flex items-center gap-2">
          <KeyRound className="w-4 h-4 text-tonal-teal" />
          <span>{t('vault.secTitle')}</span>
          <span className="font-mono text-micro text-chrome-muted tabular-nums">
            ({apiSecrets.length})
          </span>
        </h2>
        <div className="flex flex-wrap items-center gap-1.5">
          <select
            value={workspaceFilter}
            onChange={(e) => onWorkspaceFilterChange(e.target.value)}
            aria-label={t('vault.secWorkspaceAria')}
            className="aether-input w-40 py-1.5 text-micro"
          >
            {workspaceOptions.map((ws) => (
              <option key={ws.id} value={ws.id}>
                {ws.label}
              </option>
            ))}
          </select>
          <button
            type="button"
            onClick={onExportEnv}
            className="aether-btn-secondary px-2.5 py-1.5 text-caption"
          >
            <Download className="w-3.5 h-3.5" />
            <span>{t('vault.secExportEnvBtn')}</span>
          </button>
          <button
            type="button"
            onClick={onToggleSecretForm}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-medium hover:opacity-90"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>{t('vault.secAddBtn')}</span>
          </button>
        </div>
      </div>

      {showSecretForm && (
        <form
          onSubmit={onSaveApiSecret}
          className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-3"
        >
          <div className="grid gap-3 md:grid-cols-2">
            <input
              type="text"
              required
              aria-label={t('vault.secNameAria')}
              placeholder={t('vault.secNamePlaceholder')}
              value={secName}
              onChange={(e) => onSecNameChange(e.target.value)}
              className="aether-input text-caption"
            />
            <input
              type="text"
              aria-label={t('vault.secServiceAria')}
              placeholder={t('vault.secServicePlaceholder')}
              value={secService}
              onChange={(e) => onSecServiceChange(e.target.value)}
              className="aether-input text-caption"
            />
            <input
              type="text"
              aria-label={t('vault.secEnvVarAria')}
              placeholder={t('vault.secEnvVarPlaceholder')}
              value={secEnvVar}
              onChange={(e) => onSecEnvVarChange(e.target.value)}
              className="aether-input font-mono text-caption"
            />
            <input
              type="password"
              required
              autoComplete="new-password"
              aria-label={t('vault.secValueAria')}
              placeholder={t('vault.secValuePlaceholder')}
              value={secValue}
              onChange={(e) => onSecValueChange(e.target.value)}
              className="aether-input font-mono text-caption"
            />
          </div>
          <input
            type="text"
            aria-label={t('vault.secNotesAria')}
            placeholder={t('vault.secNotesPlaceholder')}
            value={secNotes}
            onChange={(e) => onSecNotesChange(e.target.value)}
            className="aether-input text-caption"
          />
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={onCloseSecretForm}
              className="aether-btn-secondary px-3 py-1.5"
            >
              {t('common.cancel')}
            </button>
            <button
              type="submit"
              disabled={busy}
              className="aether-btn-primary px-3.5 py-1.5"
            >
              {t('vault.secSaveBtn')}
            </button>
          </div>
        </form>
      )}

      {apiSecrets.length === 0 ? (
        <div className="rounded-ae-2xl bg-tonal-surface-low py-8 px-6 text-center text-body font-medium text-chrome-secondary">
          {t('vault.secEmpty', { workspace: workspaceFilter || initialWorkspaceId })}
        </div>
      ) : (
        <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
          {apiSecrets.map((sec) => {
            const revealedVal = revealedSecrets[sec.id];
            return (
              <div
                key={sec.id}
                className="rounded-ae-2xl bg-tonal-surface-low p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-body font-semibold text-chrome truncate">
                      {sec.name}
                    </div>
                    <div className="text-caption text-chrome-muted truncate">
                      {[sec.service, `space:${sec.workspaceId}`].filter(Boolean).join(' · ')}
                    </div>
                  </div>
                  {sec.envVarName && (
                    <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-surface text-chrome-secondary text-micro font-mono font-semibold shrink-0">
                      {sec.envVarName}
                    </span>
                  )}
                </div>
                <div className="rounded-ae-lg bg-tonal-surface px-3 py-2 font-mono text-caption text-chrome-secondary break-all">
                  {revealedVal !== undefined ? revealedVal : '••••••••••••••••••••••••'}
                </div>
                <div className="flex items-center justify-between gap-2 text-caption text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(sec.updatedAt, t)}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => onToggleRevealSecret(sec)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium"
                    >
                      {revealedVal !== undefined ? (
                        <EyeOff className="w-3 h-3" />
                      ) : (
                        <Eye className="w-3 h-3" />
                      )}
                      <span>
                        {revealedVal !== undefined ? t('vault.secHideBtn') : t('vault.secRevealBtn')}
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => onCopyApiSecret(sec)}
                      className="inline-flex items-center gap-1 px-2 py-1 rounded-ae-md bg-tonal-surface hover:bg-tonal-surface-high text-chrome text-caption font-medium"
                    >
                      <Copy className="w-3 h-3" />
                      <span>{t('common.copy')}</span>
                    </button>
                    {confirmDeleteSecId === sec.id ? (
                      <div className="inline-flex items-center gap-1">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => onConfirmDeleteSecret(sec.id)}
                          className="aether-btn-danger px-2 py-1 rounded-ae-md text-caption"
                        >
                          {t('vault.confirmDelete')}
                        </button>
                        <button
                          type="button"
                          aria-label={t('common.cancel')}
                          onClick={onCancelDeleteSecret}
                          className="w-6 h-6 min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-md bg-tonal-tile text-chrome-muted hover:text-chrome"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => onRequestDeleteSecret(sec.id)}
                        aria-label={t('vault.secDeleteAria', { name: sec.name })}
                        className="inline-flex items-center justify-center w-6 h-6 min-w-6 min-h-6 rounded-ae-md bg-tonal-surface hover:text-status-danger-fg text-chrome-muted"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
};
