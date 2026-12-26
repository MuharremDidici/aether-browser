import React from 'react';
import { AlertTriangle, EyeOff, Globe, Lock, X } from 'lucide-react';
import { AetherPageMark } from '../TabItem';

export interface DisplayUrlParts {
  protocol: string;
  host: string;
  rest: string;
}

export interface OmniboxSecurityButtonProps {
  secState: 'internal' | 'secure' | 'warning' | 'insecure' | string;
  isSiteInfoOpen: boolean;
  siteSecurityLabel: string;
  permissionsTitle: string;
  onClick: () => void;
}

export const OmniboxSecurityButton: React.FC<OmniboxSecurityButtonProps> = ({
  secState,
  isSiteInfoOpen,
  siteSecurityLabel,
  permissionsTitle,
  onClick,
}) => {
  const icon =
    secState === 'internal' ? (
      <AetherPageMark className="w-3.5 h-3.5 text-accent" />
    ) : secState === 'secure' ? (
      <Lock className="w-3.5 h-3.5 text-[var(--aether-success-fg)]" strokeWidth={1.75} />
    ) : secState === 'warning' || secState === 'insecure' ? (
      <AlertTriangle className="w-3.5 h-3.5 text-[var(--aether-warning-fg)]" strokeWidth={1.75} />
    ) : (
      <Globe className="w-3.5 h-3.5 text-chrome-muted" strokeWidth={1.75} />
    );

  return (
    <button
      type="button"
      aria-label={siteSecurityLabel}
      aria-expanded={isSiteInfoOpen}
      title={permissionsTitle}
      onMouseDown={(e) => {
        if (e.button === 0) e.preventDefault();
      }}
      onClick={onClick}
      className={`flex items-center justify-center rounded-full transition-colors shrink-0 w-6 h-6 min-w-6 min-h-6 ${
        isSiteInfoOpen
          ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
          : secState === 'insecure' || secState === 'warning'
            ? 'bg-[var(--aether-warning-bg)] hover:opacity-90'
            : 'hover:bg-tonal-surface-high'
      }`}
    >
      {icon}
    </button>
  );
};

export const OmniboxPrivatePill: React.FC<{
  compact: boolean;
  label: string;
}> = ({ compact, label }) => (
  <span
    data-omnibox-private-pill="true"
    title={label}
    aria-label={label}
    className={`inline-flex items-center justify-center rounded-full bg-[var(--aether-private-bg)] text-[var(--aether-private-fg)] border border-status-private-border shrink-0 ${
      compact ? 'w-5 h-5' : 'gap-1 h-5 px-2 text-micro font-semibold'
    }`}
  >
    <EyeOff className="w-3 h-3 text-[var(--aether-private-fg)] shrink-0" strokeWidth={1.75} />
    {!compact && <span>{label}</span>}
  </span>
);

export const OmniboxUrlOverlay: React.FC<{
  captionInline: boolean;
  isCaptionActive: boolean;
  isInternalTab: boolean;
  activeTabUrl?: string;
  captionIdleText: string;
  displayParts: DisplayUrlParts | null;
  balanceRightShield?: boolean;
}> = ({
  captionInline,
  isCaptionActive,
  isInternalTab,
  activeTabUrl,
  captionIdleText,
  displayParts,
  balanceRightShield = false,
}) => {
  if (captionInline && !isCaptionActive) {
    return (
      <span
        dir="ltr"
        style={{ unicodeBidi: 'isolate' }}
        title={activeTabUrl || undefined}
        className={`block w-full text-center text-caption truncate select-none leading-none${
          balanceRightShield ? ' sm:ps-5' : ''
        } ${
          !isInternalTab ? 'font-medium text-chrome-secondary group-hover:text-chrome' : 'text-chrome-muted'
        }`}
      >
        {captionIdleText}
      </span>
    );
  }
  if (!displayParts) return null;
  return (
    <div
      aria-hidden="true"
      dir="ltr"
      style={{ unicodeBidi: 'isolate' }}
      className="pointer-events-none absolute inset-0 flex items-center text-body truncate select-none"
    >
      <span style={{ color: 'var(--aether-text-protocol, var(--aether-text-muted))' }}>
        {displayParts.protocol}
      </span>
      <span className="font-medium text-chrome">{displayParts.host}</span>
      <span className="text-chrome-muted truncate">{displayParts.rest}</span>
    </div>
  );
};

export const OmniboxClearButton: React.FC<{
  label: string;
  hasValue: boolean;
  onClear: () => void;
}> = ({ label, hasValue, onClear }) => (
  <button
    type="button"
    aria-label={label}
    title={label}
    onMouseDown={(e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      onClear();
    }}
    onClick={(e) => {
      e.stopPropagation();
      if (hasValue) onClear();
    }}
    className="flex items-center justify-center w-6 h-6 rounded-full text-chrome-muted hover:text-chrome hover:bg-tonal-surface-high shrink-0 transition-colors"
  >
    <X className="w-3.5 h-3.5" strokeWidth={1.75} />
  </button>
);
