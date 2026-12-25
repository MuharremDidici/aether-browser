import React from 'react';
import type { FormEvent } from 'react';
import { Check, Server } from 'lucide-react';
import type { TunnelMode } from '@shared/security-types';
import { isValidCustomProxyUrl } from '../../../utils/format';
import { ToggleSwitch } from '../../ToggleSwitch';
import type { TunnelTranslateFn } from './types';

interface TunnelProxySectionProps {
  isProxy: boolean;
  proxyExpanded: boolean;
  onToggleExpanded: () => void;
  onExpand: () => void;
  customProxyDisplay?: string;
  switchingMode: TunnelMode | null;
  customProxyDraft: string;
  savingCustomProxy: boolean;
  customProxyError: string;
  onDraftChange: (value: string) => void;
  onSave: (e: FormEvent) => void;
  onSelectMode: (mode: TunnelMode) => void;
  t: TunnelTranslateFn;
}

export const TunnelProxySection: React.FC<TunnelProxySectionProps> = ({
  isProxy,
  proxyExpanded,
  onToggleExpanded,
  onExpand,
  customProxyDisplay,
  switchingMode,
  customProxyDraft,
  savingCustomProxy,
  customProxyError,
  onDraftChange,
  onSave,
  onSelectMode,
  t,
}) => (
  <div className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2">
    <div className="flex items-center justify-between gap-2">
      <button
        type="button"
        onClick={onToggleExpanded}
        className="flex items-center gap-2 min-w-0 text-start text-caption font-medium text-chrome hover:text-[var(--aether-tonal-indigo)] transition-colors"
      >
        <Server className="w-3.5 h-3.5 text-[var(--aether-warning-fg)] shrink-0" />
        <span className="truncate">{t('tunnel.modeProxy')}</span>
        {customProxyDisplay && (
          <span className="text-micro font-mono tabular-nums text-chrome-muted truncate max-w-[120px]">
            {customProxyDisplay}
          </span>
        )}
      </button>
      <ToggleSwitch
        size="sm"
        ariaLabel={t('tunnel.modeProxy')}
        checked={isProxy}
        disabled={switchingMode !== null}
        onChange={(checked) => {
          if (checked) {
            onExpand();
            if (isValidCustomProxyUrl(customProxyDraft.trim())) {
              onSelectMode('proxy');
            }
          } else if (isProxy) {
            onSelectMode('off');
          }
        }}
      />
    </div>

    {(isProxy || proxyExpanded) && (
      <form onSubmit={onSave} className="space-y-1.5 pt-1">
        <div className="flex items-center gap-1.5">
          <input
            id="tunnel-custom-proxy-url"
            type="text"
            value={customProxyDraft}
            onChange={(e) => onDraftChange(e.target.value)}
            placeholder={t('tunnel.customProxyPlaceholder')}
            aria-label={t('tunnel.customProxyLabel')}
            className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-micro font-mono"
          />
          <button
            type="submit"
            disabled={savingCustomProxy || !customProxyDraft.trim()}
            className="aether-btn-primary px-2.5 py-1.5 rounded-ae-md text-micro shrink-0"
          >
            <Check className="w-3 h-3" />
            {t('tunnel.saveCustomProxy')}
          </button>
        </div>
        {customProxyError && (
          <p className="text-micro text-[var(--aether-danger-fg)] leading-snug">
            {customProxyError}
          </p>
        )}
        <p className="text-micro text-chrome-muted leading-snug">
          {t('tunnel.customProxyHint')}
        </p>
      </form>
    )}
  </div>
);
