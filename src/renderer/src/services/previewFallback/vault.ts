import type { AetherAPI } from '@shared/ipc';
import type { PreviewFallbackState } from './state';
import { createVaultAuthMethods } from './vaultAuth';
import { createVaultEntryMethods } from './vaultEntries';
import { createVaultItemMethods } from './vaultItems';

export type PreviewVaultDomain = Pick<AetherAPI, 'vault'>;

export function createVaultDomain(state: PreviewFallbackState): PreviewVaultDomain {
  return {
    vault: {
      ...createVaultAuthMethods(state),
      ...createVaultEntryMethods(state),
      ...createVaultItemMethods(state),
    },
  };
}
