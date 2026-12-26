import React from 'react';
import { SlidersHorizontal } from 'lucide-react';
import { useI18n } from '../../i18n';
import { usePopoverState, useSettingsCore, useTunnel } from '../../store/useBrowserStore';
import { shouldReduceMotionForEco } from '../../utils/theme';
import { setControlCenterAnchorSource, type ControlCenterAnchorSource } from '../popovers/usePopoverAnchor';
import { getControlCenterDotClass, getControlCenterStatusKey } from './ToolbarPrimitives';

export interface ControlCenterPillProps {
  anchorSource: Exclude<ControlCenterAnchorSource, null>;
  size?: 'sm' | 'md';
  labelBreakpoint?: 'md' | 'xl' | '2xl' | 'never';
  className?: string;
}

/**
 * Shared Control Center trigger pill used across Island, Classic/Vertical Toolbar, and AuraCaptionBar.
 */
export const ControlCenterPill: React.FC<ControlCenterPillProps> = React.memo(
  ({ anchorSource, size = 'md', labelBreakpoint = 'xl', className = '' }) => {
    const { t } = useI18n();
    const { settings } = useSettingsCore();
    const { tunnelStatus } = useTunnel();
    const { activePopover, setActivePopover } = usePopoverState();

    const isOpen = activePopover === 'control-center';
    const isEcoSurface = shouldReduceMotionForEco(settings.eco?.mode);
    const controlDotClass = getControlCenterDotClass(
      settings.shield.enabled,
      tunnelStatus.mode,
      tunnelStatus.state,
      settings.eco?.mode,
      isEcoSurface
    );
    const statusKey = getControlCenterStatusKey(
      settings.shield.enabled,
      tunnelStatus.mode,
      tunnelStatus.state,
      settings.eco?.mode
    );
    const statusText = t(statusKey);
    const titleLabel = t('controlCenter.title');
    const accessibleLabel = `${titleLabel} — ${statusText}`;

    const sizeClass = size === 'sm' ? 'h-6' : 'h-7';
    const iconClass = size === 'sm' ? 'w-3 h-3 shrink-0' : 'w-3.5 h-3.5 shrink-0';
    const labelVisibilityClass =
      labelBreakpoint === 'never'
        ? 'sr-only'
        : labelBreakpoint === 'md'
          ? 'hidden md:inline'
          : labelBreakpoint === '2xl'
            ? 'hidden 2xl:inline'
            : 'hidden xl:inline';

    return (
      <button
        type="button"
        data-control-center-anchor={anchorSource}
        aria-label={accessibleLabel}
        aria-expanded={isOpen}
        title={accessibleLabel}
        onClick={() => {
          if (!isOpen) setControlCenterAnchorSource(anchorSource);
          setActivePopover(isOpen ? 'none' : 'control-center');
        }}
        className={`app-no-drag inline-flex items-center gap-1.5 ${sizeClass} px-2.5 rounded-full text-caption font-semibold leading-none shrink-0 transition-[background-color,color,transform] duration-ae-micro ease-ae-out active:scale-[0.97] ${
          isOpen
            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft shadow-ae-rest'
            : `${isEcoSurface ? 'bg-tonal-tile' : 'aether-glass bg-tonal-tile'} text-chrome-secondary shadow-ae-rest hover:text-chrome hover:bg-tonal-surface-high`
        } ${className}`}
      >
        <span
          aria-hidden="true"
          className={`w-1.5 h-1.5 rounded-full shrink-0 ${controlDotClass}`}
        />
        <span className="sr-only">{statusText}</span>
        <SlidersHorizontal className={iconClass} />
        <span className={labelVisibilityClass}>{titleLabel}</span>
      </button>
    );
  }
);

ControlCenterPill.displayName = 'ControlCenterPill';
