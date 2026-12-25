import type { DownloadItem } from '@shared/types';
export {
  copyDownloadUrlToClipboard,
  formatEtaSeconds,
  isCopyableDownloadUrl,
} from '../../../utils/downloadHelpers';

export type DownloadFilter = 'all' | 'in-progress' | 'completed' | 'failed';

export type DownloadVirtualRow =
  | { kind: 'header'; key: string; label: string }
  | { kind: 'item'; key: string; dl: DownloadItem };
