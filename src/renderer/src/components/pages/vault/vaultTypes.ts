import type { VaultAddress, VaultEntryCategory } from '@shared/security-types';
import type { ToastTone } from '../../../store/types';

export type VaultView =
  | 'all'
  | 'entries'
  | 'favorites'
  | 'notes'
  | 'cards'
  | 'addresses'
  | 'passkeys'
  | 'health'
  | 'security';

export type EntryQuickFilter = 'all' | 'favorites' | '2fa' | 'issues';

export type EntrySortOption = 'lastUsed' | 'updated' | 'alpha';

export type DetailCopyField = 'user' | 'pass' | 'totp' | 'notes';

export type TranslateFn = (key: string, vars?: Record<string, string | number>) => string;

export type ShowToastFn = (message: string, tone?: ToastTone) => void;

export const AUTO_LOCK_OPTIONS = [0, 1, 5, 15, 30, 60] as const;

export interface EntryFormDraft {
  editId: string | undefined;
  title: string;
  origin: string;
  username: string;
  password: string;
  showFormPassword: boolean;
  notes: string;
  totpSecret: string;
  category: VaultEntryCategory;
  favorite: boolean;
  tags: string[];
}

export const EMPTY_ENTRY_FORM: EntryFormDraft = {
  editId: undefined,
  title: '',
  origin: '',
  username: '',
  password: '',
  showFormPassword: false,
  notes: '',
  totpSecret: '',
  category: 'login',
  favorite: false,
  tags: [],
};

export function formatCardNumberDisplay(num: string): string {
  const digits = num.replace(/\s+/g, '');
  return digits.replace(/(.{4})/g, '$1 ').trim() || num;
}

export function formatCardExpiry(month: number, year: number): string {
  const mm = String(Math.max(1, Math.min(12, Number(month) || 1))).padStart(2, '0');
  const yyyy = String(Number(year) || '');
  return `${mm}/${yyyy}`;
}

export function formatAddressSummary(addr: VaultAddress): string {
  return [
    addr.fullName,
    addr.line1,
    addr.line2,
    [addr.city, addr.state, addr.postalCode].filter(Boolean).join(', '),
    addr.country,
    addr.email,
    addr.phone,
  ]
    .filter(Boolean)
    .join('\n');
}

export function getHealthScoreColor(score: number | undefined): string {
  const value = score ?? 100;
  if (value >= 85) return 'text-[var(--aether-tonal-teal)]';
  if (value >= 60) return 'text-[var(--aether-warning-fg)]';
  return 'text-[var(--aether-danger-fg)]';
}

export function pruneRecordByKeySet<T>(
  record: Record<string, T>,
  allowedIds: ReadonlySet<string>
): Record<string, T> {
  const next: Record<string, T> = {};
  for (const [id, value] of Object.entries(record)) {
    if (allowedIds.has(id)) {
      next[id] = value;
    }
  }
  return next;
}
