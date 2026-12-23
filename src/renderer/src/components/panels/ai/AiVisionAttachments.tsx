import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Camera, ImagePlus, Loader2, Lock, X } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { AiCaptureTabScreenshotResult, AiImageAttachment } from '@shared/types';

export const MAX_AI_VISION_ATTACHMENTS = 4;
export const MAX_AI_VISION_FILE_BYTES = 4 * 1024 * 1024;
const ALLOWED_VISION_MIMES = new Set<AiImageAttachment['mimeType']>([
  'image/png',
  'image/jpeg',
  'image/webp',
]);

type AiVisionApiExtras = {
  captureTabScreenshot?: (tabId?: string) => Promise<AiCaptureTabScreenshotResult>;
};

export interface VisionValidationError extends Error {
  code: 'invalid-type' | 'too-large' | 'read-error';
}

function makeVisionError(
  code: VisionValidationError['code'],
  message: string
): VisionValidationError {
  const err = new Error(message) as VisionValidationError;
  err.code = code;
  return err;
}

export async function validateAndConvertImageFile(file: File): Promise<AiImageAttachment> {
  const normalizedMime = (file.type || '').trim().toLowerCase() as AiImageAttachment['mimeType'];
  if (!ALLOWED_VISION_MIMES.has(normalizedMime)) {
    throw makeVisionError(
      'invalid-type',
      'Only PNG, JPEG, and WebP images are supported.'
    );
  }
  if (!Number.isFinite(file.size) || file.size <= 0) {
    throw makeVisionError('read-error', 'Failed to read image file.');
  }
  if (file.size > MAX_AI_VISION_FILE_BYTES) {
    throw makeVisionError('too-large', 'Each image must be 4 MB or smaller.');
  }

  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(makeVisionError('read-error', 'Failed to read image file.'));
    reader.onabort = () => reject(makeVisionError('read-error', 'Failed to read image file.'));
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        resolve(reader.result);
      } else {
        reject(makeVisionError('read-error', 'Failed to read image file.'));
      }
    };
    reader.readAsDataURL(file);
  });

  const prefixMatch = dataUrl.match(/^data:([^;]+);base64,(.+)$/s);
  const rawBase64 = (prefixMatch?.[2] ?? dataUrl).replace(/\s+/g, '');
  if (!rawBase64) {
    throw makeVisionError('read-error', 'Failed to read image file.');
  }

  return {
    mimeType: normalizedMime,
    base64Data: rawBase64,
  };
}

export function formatVisionError(
  err: unknown,
  tl: (key: string, fallback: string) => string
): string {
  const code = (err as Partial<VisionValidationError> | null)?.code;
  if (code === 'invalid-type') {
    return tl('ai.visionInvalidType', 'Only PNG, JPEG, and WebP images are supported.');
  }
  if (code === 'too-large') {
    return tl('ai.visionFileTooLarge', 'Each image must be 4 MB or smaller.');
  }
  if (code === 'read-error') {
    return tl('ai.visionReadError', 'Failed to read image file.');
  }
  if (err instanceof Error && err.message.trim()) return err.message;
  return tl('ai.visionReadError', 'Failed to read image file.');
}

export interface UseAiVisionAttachmentsOptions {
  api: AetherAPI;
  activeTabId: string | null;
  sessionKey: string;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  tl: (key: string, fallback: string) => string;
}

export function useAiVisionAttachments({
  api,
  activeTabId,
  sessionKey,
  showToast,
  tl,
}: UseAiVisionAttachmentsOptions) {
  const [attachments, setAttachments] = useState<AiImageAttachment[]>([]);
  const [capturing, setCapturing] = useState(false);
  const attachmentsRef = useRef<AiImageAttachment[]>(attachments);
  attachmentsRef.current = attachments;
  const sessionKeyRef = useRef(sessionKey);
  sessionKeyRef.current = sessionKey;

  useEffect(() => {
    setAttachments((prev) => (prev.length === 0 ? prev : []));
  }, [sessionKey]);

  const addFiles = useCallback(
    async (files: readonly File[]) => {
      if (files.length === 0) return;
      const remaining = MAX_AI_VISION_ATTACHMENTS - attachmentsRef.current.length;
      if (remaining <= 0) {
        showToast(tl('ai.visionMaxExceeded', 'Maximum 4 images per message.'), 'error');
        return;
      }
      const targetSession = sessionKeyRef.current;
      const batch = files.slice(0, remaining);
      if (files.length > remaining) {
        showToast(tl('ai.visionMaxExceeded', 'Maximum 4 images per message.'), 'error');
      }
      const converted: AiImageAttachment[] = [];
      for (const file of batch) {
        try {
          converted.push(await validateAndConvertImageFile(file));
        } catch (err) {
          showToast(formatVisionError(err, tl), 'error');
        }
      }
      if (converted.length === 0 || sessionKeyRef.current !== targetSession) return;
      setAttachments((prev) => [...prev, ...converted].slice(0, MAX_AI_VISION_ATTACHMENTS));
    },
    [showToast, tl]
  );

  const captureActiveTab = useCallback(async () => {
    if (capturing) return;
    if (attachmentsRef.current.length >= MAX_AI_VISION_ATTACHMENTS) {
      showToast(tl('ai.visionMaxExceeded', 'Maximum 4 images per message.'), 'error');
      return;
    }
    const aiExtras = api.ai as unknown as AiVisionApiExtras;
    if (typeof aiExtras.captureTabScreenshot !== 'function') {
      showToast(tl('ai.visionCaptureUnavailable', 'Screenshot capture is unavailable.'), 'error');
      return;
    }
    const targetSession = sessionKeyRef.current;
    setCapturing(true);
    try {
      const res = await aiExtras.captureTabScreenshot(activeTabId ?? undefined);
      if (sessionKeyRef.current !== targetSession) return;
      if (!res?.ok || !res.attachment) {
        showToast(
          res?.error || tl('ai.visionCaptureFailed', 'Could not capture page screenshot.'),
          'error'
        );
        return;
      }
      setAttachments((prev) => {
        if (prev.length >= MAX_AI_VISION_ATTACHMENTS) {
          showToast(tl('ai.visionMaxExceeded', 'Maximum 4 images per message.'), 'error');
          return prev;
        }
        return [...prev, res.attachment!];
      });
    } catch (err) {
      if (sessionKeyRef.current !== targetSession) return;
      const msg =
        err instanceof Error && err.message.trim()
          ? err.message
          : tl('ai.visionCaptureFailed', 'Could not capture page screenshot.');
      showToast(msg, 'error');
    } finally {
      setCapturing(false);
    }
  }, [api, activeTabId, capturing, showToast, tl]);

  const removeAttachment = useCallback((index: number) => {
    setAttachments((prev) => prev.filter((_, idx) => idx !== index));
  }, []);

  const clearAttachments = useCallback(() => {
    setAttachments((prev) => (prev.length === 0 ? prev : []));
  }, []);

  return {
    attachments,
    capturing,
    addFiles,
    captureActiveTab,
    removeAttachment,
    clearAttachments,
  };
}

export interface AiVisionPreviewStripProps {
  attachments: AiImageAttachment[];
  isPrivateMode?: boolean;
  onRemove: (index: number) => void;
  tl: (key: string, fallback: string) => string;
}

export const AiVisionPreviewStrip: React.FC<AiVisionPreviewStripProps> = React.memo(
  ({ attachments, isPrivateMode = false, onRemove, tl }) => {
    if (attachments.length === 0) return null;
    const removeLabel = tl('ai.visionRemoveAttachment', 'Remove image');
    const localOnlyLabel = tl('ai.visionLocalOnlyBadge', 'Local vision only');
    const tabBadgeLabel = tl('ai.visionFromTabBadge', 'Tab');

    return (
      <div
        className="space-y-1"
        aria-label={tl('ai.visionAttachmentsLabel', 'Attached images')}
        data-testid="ai-vision-strip"
      >
        {isPrivateMode && (
          <div className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] text-[11px] font-medium text-[var(--aether-warning-fg)]">
            <Lock aria-hidden="true" className="w-3 h-3 shrink-0" />
            <span>{localOnlyLabel}</span>
          </div>
        )}
        <div className="flex flex-wrap gap-1.5">
          {attachments.map((att, idx) => {
            const dims =
              att.width && att.height ? `${att.width}×${att.height}` : null;
            return (
              <div
                key={`${att.mimeType}-${idx}-${att.sourceTabId ?? 'file'}`}
                className="relative group rounded-[8px] overflow-hidden bg-tonal-tile border border-[var(--aether-border)] shadow-[var(--aether-shadow-rest)] w-16 h-16 shrink-0"
              >
                <img
                  src={`data:${att.mimeType};base64,${att.base64Data}`}
                  alt={`${tl('ai.visionAttachmentsLabel', 'Attached images')} ${idx + 1}`}
                  className="w-full h-full object-cover"
                />
                {(dims || att.sourceTabId) && (
                  <div className="absolute bottom-0 inset-x-0 px-1 py-0.5 bg-[var(--aether-tonal-surface-lowest)]/90 flex items-center justify-between gap-0.5 text-[11px] font-mono leading-none text-chrome">
                    <span className="truncate">{dims ?? tabBadgeLabel}</span>
                  </div>
                )}
                {att.sourceTabId && dims && (
                  <span className="sr-only">{tabBadgeLabel}</span>
                )}
                <button
                  type="button"
                  aria-label={`${removeLabel} ${idx + 1}`}
                  title={removeLabel}
                  onClick={() => onRemove(idx)}
                  className="absolute top-0.5 right-0.5 w-4 h-4 rounded-full bg-[var(--aether-tonal-surface-lowest)]/90 text-chrome hover:bg-[var(--aether-danger-bg)] hover:text-[var(--aether-danger-fg)] flex items-center justify-center transition-colors"
                >
                  <X aria-hidden="true" className="w-2.5 h-2.5" />
                </button>
              </div>
            );
          })}
        </div>
      </div>
    );
  }
);
AiVisionPreviewStrip.displayName = 'AiVisionPreviewStrip';

export interface AiVisionToolbarButtonsProps {
  disabled?: boolean;
  capturing?: boolean;
  canCaptureTab: boolean;
  attachmentCount: number;
  onCaptureTab?: () => void;
  onSelectFiles?: (files: File[]) => void;
  tl: (key: string, fallback: string) => string;
}

export const AiVisionToolbarButtons: React.FC<AiVisionToolbarButtonsProps> = React.memo(
  ({
    disabled = false,
    capturing = false,
    canCaptureTab,
    attachmentCount,
    onCaptureTab,
    onSelectFiles,
    tl,
  }) => {
    const fileInputRef = useRef<HTMLInputElement>(null);
    const atLimit = attachmentCount >= MAX_AI_VISION_ATTACHMENTS;
    const captureLabel = capturing
      ? tl('ai.visionCapturing', 'Capturing…')
      : tl('ai.visionCapturePage', 'Capture Page');
    const attachLabel = tl('ai.visionAttachImage', 'Attach Image');

    return (
      <div className="flex items-center gap-1 shrink-0">
        {onCaptureTab && (
          <button
            type="button"
            disabled={disabled || capturing || atLimit || !canCaptureTab}
            title={captureLabel}
            aria-label={captureLabel}
            onClick={onCaptureTab}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome shadow-[var(--aether-shadow-rest)] text-[11px] font-medium transition-colors disabled:opacity-45"
          >
            {capturing ? (
              <Loader2 aria-hidden="true" className="w-3 h-3 animate-spin motion-reduce:animate-none shrink-0" />
            ) : (
              <Camera aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-teal)] shrink-0" />
            )}
            <span className="truncate">{captureLabel}</span>
          </button>
        )}
        {onSelectFiles && (
          <>
            <input
              ref={fileInputRef}
              type="file"
              accept="image/png,image/jpeg,image/webp"
              multiple
              tabIndex={-1}
              className="hidden"
              data-testid="ai-vision-file-input"
              onChange={(e) => {
                const selected = e.currentTarget.files
                  ? Array.from(e.currentTarget.files)
                  : [];
                e.currentTarget.value = '';
                if (selected.length > 0) onSelectFiles(selected);
              }}
            />
            <button
              type="button"
              disabled={disabled || atLimit}
              title={attachLabel}
              aria-label={attachLabel}
              onClick={() => fileInputRef.current?.click()}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome-secondary hover:text-chrome shadow-[var(--aether-shadow-rest)] text-[11px] font-medium transition-colors disabled:opacity-45"
            >
              <ImagePlus aria-hidden="true" className="w-3 h-3 text-[var(--aether-tonal-indigo)] shrink-0" />
              <span className="truncate">{attachLabel}</span>
              {attachmentCount > 0 && (
                <span className="font-mono tabular-nums">
                  {attachmentCount}/{MAX_AI_VISION_ATTACHMENTS}
                </span>
              )}
            </button>
          </>
        )}
      </div>
    );
  }
);
AiVisionToolbarButtons.displayName = 'AiVisionToolbarButtons';
