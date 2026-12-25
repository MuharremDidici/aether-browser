import { isRecord } from '../../src/shared/ipcValidation';

const SETTINGS_OBJECT_KEYS = [
  'ntpWidgets',
  'resourceLimiter',
  'eco',
  'shield',
  'tunnel',
] as const;

const UNSAFE_OBJECT_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

function stripUnsafeKeys(source: Record<string, unknown>): Record<string, unknown> {
  const clean: Record<string, unknown> = {};
  for (const key of Object.keys(source)) {
    if (UNSAFE_OBJECT_KEYS.has(key)) continue;
    clean[key] = source[key];
  }
  return clean;
}

/**
 * Validates that a settings patch payload is a plain object, strips prototype-pollution
 * keys (`__proto__`, `constructor`, `prototype`), and validates that known nested
 * configuration sections are also plain objects when provided.
 */
export function validateSettingsPatch(raw: unknown): Record<string, unknown> | null {
  if (!isRecord(raw)) return null;
  const sanitized = stripUnsafeKeys(raw);
  for (const key of SETTINGS_OBJECT_KEYS) {
    if (key in sanitized && sanitized[key] !== undefined) {
      if (!isRecord(sanitized[key])) {
        return null;
      }
      sanitized[key] = stripUnsafeKeys(sanitized[key]);
    }
  }
  return sanitized;
}
