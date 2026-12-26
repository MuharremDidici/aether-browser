import React from 'react';
import type { AetherAPI } from '@shared/ipc';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';

interface WorkspaceStripScopeBarProps {
  api: AetherAPI;
  currentStripScope: 'workspace' | 'unified';
  showToast: (message: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  t: (key: string, params?: Record<string, string | number>) => string;
}

export const WorkspaceStripScopeBar: React.FC<WorkspaceStripScopeBarProps> = ({
  api,
  currentStripScope,
  showToast,
  t,
}) => (
  <div className="p-2.5 rounded-ae-lg bg-[color-mix(in_srgb,var(--aether-tonal-surface)_75%,transparent)] space-y-1.5">
    <div className="flex items-center justify-between gap-2">
      <span className="text-caption font-semibold text-chrome">
        {t('spaces.stripScopeLabel')}
      </span>
      <div
        role="group"
        aria-label={t('spaces.stripScopeLabel')}
        className="inline-flex items-center rounded-ae-md bg-tonal-surface-lowest border border-chrome p-0.5"
      >
        <button
          type="button"
          aria-pressed={currentStripScope === 'workspace'}
          onClick={() =>
            fireAndForgetIpc(api.settings.update({ tabStripScope: 'workspace' }), {
              label: 'WorkspacePopover.setStripScopeWorkspace',
              notify: showToast,
              errorMessage: t('common.actionFailed'),
            })
          }
          className={`px-2 py-0.5 rounded-ae-sm text-caption font-medium transition-colors ${
            currentStripScope === 'workspace'
              ? 'bg-accent-soft text-accent font-semibold'
              : 'text-chrome-muted hover:text-chrome'
          }`}
        >
          {t('spaces.scopeWorkspace')}
        </button>
        <button
          type="button"
          aria-pressed={currentStripScope === 'unified'}
          onClick={() =>
            fireAndForgetIpc(api.settings.update({ tabStripScope: 'unified' }), {
              label: 'WorkspacePopover.setStripScopeUnified',
              notify: showToast,
              errorMessage: t('common.actionFailed'),
            })
          }
          className={`px-2 py-0.5 rounded-ae-sm text-caption font-medium transition-colors ${
            currentStripScope === 'unified'
              ? 'bg-accent-soft text-accent font-semibold'
              : 'text-chrome-muted hover:text-chrome'
          }`}
        >
          {t('spaces.scopeUnified')}
        </button>
      </div>
    </div>
    <p className="text-caption text-chrome-muted leading-snug">
      {t('spaces.unifiedPrivacyNote')}
    </p>
  </div>
);
