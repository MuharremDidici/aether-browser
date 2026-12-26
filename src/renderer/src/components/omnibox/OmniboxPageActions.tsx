import React from 'react';
import {
  BookMarked,
  BookOpen,
  Check,
  Languages,
  Link2,
  Loader2,
  QrCode,
  Shield,
  ShieldOff,
  Wand2,
} from 'lucide-react';
import { usePopoverState, useSettingsCore, useShieldStats } from '../../store/useBrowserStore';
import { useI18n } from '../../i18n';
import { AnchoredPopover } from '../AnchoredPopover';

const preventBlurMouseDown = (e: React.MouseEvent<HTMLElement>) => {
  if (e.button === 0) e.preventDefault();
};

export const ShieldOmniboxButton: React.FC<{
  blockedOnPage: number;
  onBeforeActionOpen?: () => void;
}> = ({ blockedOnPage, onBeforeActionOpen }) => {
  const { settings } = useSettingsCore();
  const { shieldStats } = useShieldStats();
  const { activePopover, setActivePopover } = usePopoverState();
  const { t } = useI18n();

  return (
    <button
      type="button"
      data-popover-trigger="shield"
      aria-label={t('shield.title')}
      aria-expanded={activePopover === 'shield'}
      title={`${t('shield.title')}: ${shieldStats.totalBlocked}`}
      onMouseDown={preventBlurMouseDown}
      onClick={() => {
        if (activePopover !== 'shield') onBeforeActionOpen?.();
        setActivePopover(activePopover === 'shield' ? 'none' : 'shield');
      }}
      className={`relative flex items-center justify-center h-6 rounded-full transition-colors shrink-0 ${
        blockedOnPage > 0 ? 'px-2 gap-1' : 'w-6'
      } ${
        activePopover === 'shield'
          ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
          : blockedOnPage > 0 && settings.shield.enabled
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90'
            : 'hover:bg-tonal-surface-high text-chrome-secondary hover:text-chrome'
      }`}
    >
      {settings.shield.enabled ? (
        <Shield className="w-3.5 h-3.5 text-tonal-teal" strokeWidth={1.75} />
      ) : (
        <ShieldOff className="w-3.5 h-3.5 text-[var(--aether-danger-fg)]" strokeWidth={1.75} />
      )}
      {blockedOnPage > 0 && (
        <span className="font-mono text-micro font-semibold tabular-nums text-tonal-on-teal-soft">
          {blockedOnPage}
        </span>
      )}
    </button>
  );
};

const PageActionItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  badge?: string;
  active?: boolean;
  onClick: () => void;
}> = ({ icon, label, badge, active, onClick }) => (
  <button
    type="button"
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-ae-lg text-start transition-colors ${
      active
        ? 'bg-tonal-teal-soft text-tonal-on-teal-soft font-medium'
        : 'hover:bg-tonal-surface-high text-chrome'
    }`}
  >
    <span className="shrink-0">{icon}</span>
    <span className="truncate flex-1">{label}</span>
    {badge && (
      <span className="font-mono text-micro opacity-80 shrink-0 truncate max-w-[84px]">
        {badge}
      </span>
    )}
    {active && <Check className="w-3 h-3 shrink-0" strokeWidth={1.75} />}
  </button>
);

export const OmniboxPageActionsPopover: React.FC<{
  isOpen: boolean;
  anchorRef: React.RefObject<HTMLButtonElement | null>;
  readerActive: boolean;
  translateStatus: string;
  translateBadge?: string;
  effectiveTranslated: boolean;
  hasActiveBoost: boolean;
  onClose: () => void;
  onToggleReader: () => void;
  onOpenTranslate: () => void;
  onOpenBoost: () => void;
  onOpenQr: () => void;
  onSaveReadingList: () => void;
  onCopyCleanUrl: () => void;
  t: (key: string) => string;
}> = ({
  isOpen,
  anchorRef,
  readerActive,
  translateStatus,
  translateBadge,
  effectiveTranslated,
  hasActiveBoost,
  onClose,
  onToggleReader,
  onOpenTranslate,
  onOpenBoost,
  onOpenQr,
  onSaveReadingList,
  onCopyCleanUrl,
  t,
}) => (
  <AnchoredPopover
    isOpen={isOpen}
    onClose={onClose}
    anchorRef={anchorRef}
    align="end"
    size="sm"
    ariaLabel={t('boost.title')}
  >
    <div className="p-1.5 space-y-0.5 text-caption text-chrome">
      <PageActionItem
        icon={<BookOpen className="w-3.5 h-3.5" strokeWidth={1.75} />}
        label={t('toolbar.readerMode')}
        active={readerActive}
        onClick={onToggleReader}
      />
      <PageActionItem
        icon={
          translateStatus === 'translating' ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" strokeWidth={1.75} />
          ) : (
            <Languages className="w-3.5 h-3.5" strokeWidth={1.75} />
          )
        }
        label={t('toolbar.translate')}
        badge={translateBadge}
        active={effectiveTranslated}
        onClick={onOpenTranslate}
      />
      <PageActionItem
        icon={<Wand2 className="w-3.5 h-3.5" strokeWidth={1.75} />}
        label={t('boost.title')}
        active={hasActiveBoost}
        onClick={onOpenBoost}
      />
      <PageActionItem
        icon={<QrCode className="w-3.5 h-3.5" strokeWidth={1.75} />}
        label={t('qr.title')}
        onClick={onOpenQr}
      />
      <div className="my-1 h-px mx-1.5 bg-tonal-surface-high" />
      <PageActionItem
        icon={<BookMarked className="w-3.5 h-3.5" strokeWidth={1.75} />}
        label={t('toolbar.saveReadingList')}
        onClick={onSaveReadingList}
      />
      <PageActionItem
        icon={<Link2 className="w-3.5 h-3.5" strokeWidth={1.75} />}
        label={t('qr.copyClean')}
        onClick={onCopyCleanUrl}
      />
    </div>
  </AnchoredPopover>
);
