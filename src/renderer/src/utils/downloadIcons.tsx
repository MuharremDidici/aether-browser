import React from 'react';
import {
  Archive,
  File,
  FileAudio,
  FileCode,
  FileImage,
  FileText,
  FileVideo,
} from 'lucide-react';

type FileCategory = 'image' | 'video' | 'audio' | 'archive' | 'code' | 'document' | 'other';

function detectFileCategory(filename: string, mimeType: string): FileCategory {
  const lower = filename.toLowerCase();
  const mime = (mimeType || '').toLowerCase();

  if (mime.startsWith('image/') || /\.(png|jpe?g|gif|webp|svg|bmp|ico|avif)$/.test(lower)) {
    return 'image';
  }
  if (mime.startsWith('video/') || /\.(mp4|mkv|webm|mov|avi)$/.test(lower)) {
    return 'video';
  }
  if (mime.startsWith('audio/') || /\.(mp3|wav|flac|ogg|aac|m4a)$/.test(lower)) {
    return 'audio';
  }
  if (
    /\.(zip|rar|7z|tar|gz|bz2|xz)$/.test(lower) ||
    mime.includes('zip') ||
    mime.includes('compressed')
  ) {
    return 'archive';
  }
  if (/\.(json|js|ts|tsx|jsx|rs|py|html|css|md|xml|yaml|yml|sh|ps1)$/.test(lower)) {
    return 'code';
  }
  if (
    mime === 'application/pdf' ||
    mime.startsWith('text/') ||
    /\.(pdf|docx?|xlsx?|pptx?|txt|csv|rtf)$/.test(lower)
  ) {
    return 'document';
  }
  return 'other';
}

const CATEGORY_STYLES: Record<
  FileCategory,
  { textClass: string; badgeClass: string; Icon: React.ComponentType<{ className?: string }> }
> = {
  image: {
    textClass: 'text-[var(--aether-info-fg)]',
    badgeClass: 'bg-[var(--aether-info-bg)] text-[var(--aether-info-fg)]',
    Icon: FileImage,
  },
  video: {
    textClass: 'text-accent',
    badgeClass: 'bg-accent-soft text-accent',
    Icon: FileVideo,
  },
  audio: {
    textClass: 'text-[var(--aether-success-fg)]',
    badgeClass: 'bg-[var(--aether-success-bg)] text-[var(--aether-success-fg)]',
    Icon: FileAudio,
  },
  archive: {
    textClass: 'text-[var(--aether-warning-fg)]',
    badgeClass: 'bg-[var(--aether-warning-bg)] text-[var(--aether-warning-fg)]',
    Icon: Archive,
  },
  code: {
    textClass: 'text-accent',
    badgeClass: 'bg-accent-soft text-accent',
    Icon: FileCode,
  },
  document: {
    textClass: 'text-chrome-secondary',
    badgeClass: 'bg-chrome-elevated text-chrome-secondary',
    Icon: FileText,
  },
  other: {
    textClass: 'text-chrome-muted',
    badgeClass: 'bg-chrome-elevated text-chrome-muted',
    Icon: File,
  },
};

/**
 * Renders either a bare colored file-type icon (`variant="icon"`) or a rounded badge
 * container (`variant="badge"`) for a download item.
 */
export function renderDownloadFileIcon(
  filename: string,
  mimeType: string,
  variant: 'icon' | 'badge' = 'badge'
): React.ReactNode {
  const category = detectFileCategory(filename, mimeType);
  const { textClass, badgeClass, Icon } = CATEGORY_STYLES[category];

  if (variant === 'icon') {
    return <Icon className={`w-4 h-4 ${textClass}`} />;
  }

  return (
    <div
      className={`w-9 h-9 rounded-ae-xl ${badgeClass} flex items-center justify-center shrink-0`}
    >
      <Icon className="w-4 h-4" />
    </div>
  );
}
