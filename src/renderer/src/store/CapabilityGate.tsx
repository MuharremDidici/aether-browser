import React, { useContext, useMemo } from 'react';
import {
  DEFAULT_FEATURE_CAPABILITIES,
  FEATURE_CAPABILITIES_BY_PRESET,
  normalizePersonaPreset,
} from '@shared/constants';
import type { BrowserSettings, FeatureCapabilities } from '@shared/types';
import { SettingsContext, SettingsCoreContext } from './contexts';

export type CapabilityKey =
  | 'spacesEnabled'
  | 'spaceRouterEnabled'
  | 'essentialsAndTodayEnabled'
  | 'glanceEnabled'
  | 'nestedAndLiveFoldersEnabled'
  | 'tunnelUiEnabled'
  | 'aggressiveShieldDefault'
  | 'ecoHudEnabled'
  | 'gameDetectionEnabled'
  | 'workCanvasEnabled'
  | 'biometricSpaceLockEnabled'
  | 'split4Pane'
  | 'aiAssist'
  | 'aiPilot';

/**
 * Resolves effective `FeatureCapabilities` from `personaPreset`, user capability
 * overrides, and `aiPosture` with zero side effects.
 */
export function resolveFeatureCapabilities(
  settings?: Pick<
    BrowserSettings,
    'personaPreset' | 'featureCapabilitiesOverride' | 'aiPosture'
  > | null
): FeatureCapabilities {
  if (!settings) {
    return { ...DEFAULT_FEATURE_CAPABILITIES };
  }
  const preset = normalizePersonaPreset(settings.personaPreset);
  const base = FEATURE_CAPABILITIES_BY_PRESET[preset] ?? DEFAULT_FEATURE_CAPABILITIES;
  const overrides = settings.featureCapabilitiesOverride;
  const resolved: FeatureCapabilities = {
    ...base,
    ...(overrides ?? {}),
    persona: preset,
  };
  if (settings.aiPosture && (preset === 'custom' || overrides?.aiPosture === undefined)) {
    if (preset === 'custom') {
      resolved.aiPosture = settings.aiPosture;
    }
  }
  return resolved;
}

export function isCapabilityEnabled(
  capabilities: FeatureCapabilities,
  feature: CapabilityKey
): boolean {
  switch (feature) {
    case 'split4Pane':
      return capabilities.splitMaxPanes >= 4;
    case 'aiAssist':
      return capabilities.aiPosture !== 'pure';
    case 'aiPilot':
      return capabilities.aiPosture === 'pilot';
    default:
      return Boolean(capabilities[feature]);
  }
}

/**
 * Returns the memoized `FeatureCapabilities` for the active Persona preset + overrides.
 * Safely returns `DEFAULT_FEATURE_CAPABILITIES` if rendered outside `BrowserProvider`.
 */
export function useCapabilities(): FeatureCapabilities {
  const legacy = useContext(SettingsContext);
  const core = useContext(SettingsCoreContext);
  const settings = legacy?.settings ?? core?.settings ?? null;

  return useMemo(
    () => resolveFeatureCapabilities(settings),
    [
      settings?.personaPreset,
      settings?.featureCapabilitiesOverride,
      settings?.aiPosture,
    ]
  );
}

export interface CapabilityGateProps {
  feature?: CapabilityKey;
  when?: (capabilities: FeatureCapabilities) => boolean;
  capabilities?: FeatureCapabilities;
  fallback?: React.ReactNode;
  children: React.ReactNode;
}

/**
 * Zero-overhead capability boundary: when disabled, children are never mounted
 * (preventing React.lazy chunk fetches, effects, and DOM nodes).
 */
export const CapabilityGate: React.FC<CapabilityGateProps> = ({
  feature,
  when,
  capabilities: capabilitiesProp,
  fallback = null,
  children,
}) => {
  const contextCaps = useCapabilities();
  const caps = capabilitiesProp ?? contextCaps;

  const allowed = useMemo(() => {
    const featureOk = feature ? isCapabilityEnabled(caps, feature) : true;
    const predicateOk = when ? when(caps) : true;
    return featureOk && predicateOk;
  }, [caps, feature, when]);

  if (!allowed) {
    return <>{fallback}</>;
  }
  return <>{children}</>;
};
