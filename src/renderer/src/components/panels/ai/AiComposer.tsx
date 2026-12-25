import React, { useEffect, useId, useMemo, useRef, useState } from 'react';
import { AtSign, Check, Cpu, FileText, Send, Square, X } from 'lucide-react';
import type { AiImageAttachment, AiPosture, Tab } from '@shared/types';
import { tl as translateWithFallback } from '../../../i18n';
import { getHostname } from '../../../utils/format';
import { Checkbox } from '../../Checkbox';
import {
  AI_MAX_CONTEXT_TABS,
  extractAtMentionQuery,
  stripAtMentionToken,
} from './aiChatUtils';
import { AiVisionPreviewStrip, AiVisionToolbarButtons } from './AiVisionAttachments';

interface AiComposerProps {
  textareaRef: React.RefObject<HTMLTextAreaElement | null>;
  input: string;
  onChangeInput: (val: string) => void;
  onSubmit: (e?: React.FormEvent) => void;
  onStop: () => void;
  loading: boolean;
  configIncomplete: boolean;
  canUsePageContext: boolean;
  includeContext: boolean;
  onChangeIncludeContext: (checked: boolean) => void;
  activeHost: string;
  eligibleContextTabs?: Tab[];
  selectedContextTabIds?: string[];
  onToggleContextTab?: (tabId: string) => void;
  onRemoveContextTab?: (tabId: string) => void;
  isPrivateMode?: boolean;
  activePosture?: Exclude<AiPosture, 'pure'>;
  pilotAgentMode?: boolean;
  onChangePilotAgentMode?: (enabled: boolean) => void;
  pilotMaxSteps?: number;
  onChangePilotMaxSteps?: (maxSteps: number) => void;
  attachments?: AiImageAttachment[];
  capturingTab?: boolean;
  canCaptureTab?: boolean;
  onCaptureTab?: () => void;
  onAddImageFiles?: (files: File[]) => void;
  onRemoveAttachment?: (index: number) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
  tl?: (key: string, fallback: string) => string;
}

export const AiComposer: React.FC<AiComposerProps> = React.memo(
  ({
    textareaRef,
    input,
    onChangeInput,
    onSubmit,
    onStop,
    loading,
    configIncomplete,
    canUsePageContext,
    includeContext,
    onChangeIncludeContext,
    activeHost,
    eligibleContextTabs = [],
    selectedContextTabIds = [],
    onToggleContextTab,
    onRemoveContextTab,
    isPrivateMode = false,
    activePosture,
    pilotAgentMode = false,
    onChangePilotAgentMode,
    pilotMaxSteps = 8,
    onChangePilotMaxSteps,
    attachments = [],
    capturingTab = false,
    canCaptureTab,
    onCaptureTab,
    onAddImageFiles,
    onRemoveAttachment,
    t,
    tl,
  }) => {
    const pickerContainerRef = useRef<HTMLDivElement>(null);
    const toggleBtnRef = useRef<HTMLButtonElement>(null);
    const focusRafRef = useRef<number | null>(null);
    const listboxId = useId();

    useEffect(() => {
      return () => {
        if (focusRafRef.current !== null) {
          window.cancelAnimationFrame(focusRafRef.current);
          focusRafRef.current = null;
        }
      };
    }, []);
    const [manualPickerOpen, setManualPickerOpen] = useState(false);
    const [caretPos, setCaretPos] = useState<number>(input.length);
    const [dismissedMentionToken, setDismissedMentionToken] = useState<string | null>(null);
    const [highlightedIndex, setHighlightedIndex] = useState(0);

    const label = (key: string, fallback: string) =>
      tl ? tl(key, fallback) : translateWithFallback(t, key, fallback);

    const canAttachTabs = !isPrivateMode && eligibleContextTabs.length > 0 && Boolean(onToggleContextTab);
    const showPilotAgentControls =
      activePosture === 'pilot' && !isPrivateMode && Boolean(onChangePilotAgentMode);

    const activeMention = useMemo(
      () => (canAttachTabs ? extractAtMentionQuery(input, caretPos) : null),
      [canAttachTabs, input, caretPos]
    );
    const mentionKey = activeMention ? `${activeMention.start}:${activeMention.query}` : null;
    const mentionOpen = Boolean(activeMention && mentionKey !== dismissedMentionToken);
    const pickerOpen = canAttachTabs && (manualPickerOpen || mentionOpen);

    const selectedSet = useMemo(() => new Set(selectedContextTabIds), [selectedContextTabIds]);
    const tabById = useMemo(
      () => new Map(eligibleContextTabs.map((tab) => [tab.id, tab])),
      [eligibleContextTabs]
    );
    const selectedTabs = useMemo(
      () =>
        isPrivateMode
          ? []
          : selectedContextTabIds
              .map((id) => tabById.get(id))
              .filter((tab): tab is Tab => Boolean(tab)),
      [isPrivateMode, selectedContextTabIds, tabById]
    );

    const filteredTabs = useMemo(() => {
      const q = (mentionOpen ? activeMention?.query ?? '' : '').trim().toLowerCase();
      if (!q) return eligibleContextTabs;
      return eligibleContextTabs.filter((tab) => {
        const host = getHostname(tab.url).toLowerCase();
        const title = (tab.title || '').toLowerCase();
        return title.includes(q) || host.includes(q) || tab.url.toLowerCase().includes(q);
      });
    }, [eligibleContextTabs, mentionOpen, activeMention]);

    const safeHighlightedIndex =
      filteredTabs.length === 0 ? -1 : Math.min(highlightedIndex, filteredTabs.length - 1);
    const activeOptionId =
      pickerOpen && safeHighlightedIndex >= 0
        ? `${listboxId}-opt-${safeHighlightedIndex}`
        : undefined;

    useEffect(() => {
      setHighlightedIndex(0);
    }, [activeMention?.query, pickerOpen]);

    useEffect(() => {
      if (!pickerOpen) return;
      const onMouseDown = (e: MouseEvent) => {
        const target = e.target as Node;
        if (
          pickerContainerRef.current &&
          !pickerContainerRef.current.contains(target) &&
          !toggleBtnRef.current?.contains(target)
        ) {
          setManualPickerOpen(false);
          if (mentionKey) setDismissedMentionToken(mentionKey);
        }
      };
      document.addEventListener('mousedown', onMouseDown);
      return () => document.removeEventListener('mousedown', onMouseDown);
    }, [pickerOpen, mentionKey]);

    useEffect(() => {
      if (isPrivateMode) {
        setManualPickerOpen(false);
        setDismissedMentionToken(null);
      }
    }, [isPrivateMode]);

    const handleSelectTabFromPicker = (tab: Tab) => {
      if (!onToggleContextTab) return;
      const alreadySelected = selectedSet.has(tab.id);
      if (!alreadySelected && selectedContextTabIds.length >= AI_MAX_CONTEXT_TABS) {
        return;
      }
      onToggleContextTab(tab.id);
      if (activeMention && mentionOpen) {
        const nextText = stripAtMentionToken(input, activeMention);
        onChangeInput(nextText);
        setCaretPos(Math.min(activeMention.start, nextText.length));
        setDismissedMentionToken(null);
        if (focusRafRef.current !== null) window.cancelAnimationFrame(focusRafRef.current);
        focusRafRef.current = window.requestAnimationFrame(() => {
          focusRafRef.current = null;
          const el = textareaRef.current;
          if (!el) return;
          el.focus();
          const pos = Math.min(activeMention.start, nextText.length);
          el.setSelectionRange?.(pos, pos);
        });
      }
      if (!alreadySelected || manualPickerOpen) {
        setManualPickerOpen(false);
      }
    };

    const atTabButtonLabel = label('ai.attachTab', 'Attach tab');
    const atLimitReached = selectedContextTabIds.length >= AI_MAX_CONTEXT_TABS;

    return (
      <form
        onSubmit={onSubmit}
        className="px-3 pt-2.5 pb-1.5 border-t border-[var(--aether-border)] bg-tonal-surface-low space-y-2 shrink-0"
      >
        {(canUsePageContext || canAttachTabs || onCaptureTab || onAddImageFiles) && (
          <div className="flex items-center justify-between gap-2 flex-wrap">
            <div className="flex items-center gap-2 min-w-0 flex-1">
              {canUsePageContext && (
                <Checkbox
                  checked={includeContext}
                  onChange={onChangeIncludeContext}
                  label={
                    <span className="inline-flex items-center gap-1.5 text-micro text-chrome-secondary">
                      <FileText className="w-3 h-3 text-tonal-teal shrink-0" />
                      <span className="truncate">{t('ai.includeContext')}</span>
                    </span>
                  }
                />
              )}
            </div>
            <div className="flex items-center gap-1 flex-wrap shrink-0">
              {canUsePageContext && includeContext && activeHost && selectedTabs.length === 0 && (
                <span className="px-2 py-0.5 rounded-ae-sm bg-tonal-surface text-micro text-tonal-teal font-mono truncate max-w-[120px] shrink-0">
                  {t('ai.contextAttached', { host: activeHost })}
                </span>
              )}
              {(onCaptureTab || onAddImageFiles) && (
                <AiVisionToolbarButtons
                  disabled={configIncomplete || loading}
                  capturing={capturingTab}
                  canCaptureTab={canCaptureTab ?? Boolean(activeHost || canUsePageContext)}
                  attachmentCount={attachments.length}
                  onCaptureTab={onCaptureTab}
                  onSelectFiles={onAddImageFiles}
                  tl={label}
                />
              )}
              {canAttachTabs && (
                <button
                  ref={toggleBtnRef}
                  type="button"
                  aria-haspopup="listbox"
                  aria-expanded={pickerOpen}
                  aria-controls={pickerOpen ? listboxId : undefined}
                  onClick={() => {
                    if (pickerOpen) {
                      setManualPickerOpen(false);
                      if (mentionKey) setDismissedMentionToken(mentionKey);
                    } else {
                      setDismissedMentionToken(null);
                      setManualPickerOpen(true);
                    }
                  }}
                  className={`inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-md text-micro font-medium transition-colors ${
                    pickerOpen || selectedTabs.length > 0
                      ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                      : 'bg-tonal-surface hover:bg-tonal-surface-high text-chrome-secondary hover:text-chrome'
                  }`}
                >
                  <AtSign className="w-3 h-3 shrink-0" />
                  <span>{atTabButtonLabel}</span>
                  {selectedTabs.length > 0 && (
                    <span className="font-mono tabular-nums">
                      {selectedTabs.length}/{AI_MAX_CONTEXT_TABS}
                    </span>
                  )}
                </button>
              )}
            </div>
          </div>
        )}

        {showPilotAgentControls && (
          <div className="flex items-center gap-1.5 flex-wrap">
            <button
              type="button"
              aria-pressed={pilotAgentMode}
              onClick={() => onChangePilotAgentMode?.(!pilotAgentMode)}
              className={`inline-flex items-center gap-1 min-h-6 px-2 py-0.5 rounded-ae-md text-micro font-semibold transition-colors ${
                pilotAgentMode
                  ? 'bg-tonal-indigo text-tonal-on-indigo'
                  : 'bg-tonal-surface hover:bg-tonal-surface-high text-chrome-secondary hover:text-chrome'
              }`}
            >
              <Cpu aria-hidden="true" className="w-3 h-3 shrink-0" />
              <span>{label('pilot.agentModeToggle', 'Pilot Agent')}</span>
            </button>
            {pilotAgentMode && onChangePilotMaxSteps && (
              <select
                aria-label={label('pilot.maxStepsLabel', 'Max Pilot steps')}
                value={pilotMaxSteps}
                onChange={(e) => onChangePilotMaxSteps(Number(e.target.value))}
                className="min-h-6 px-2 py-0.5 rounded-ae-md bg-tonal-tile border border-[var(--aether-border)] text-micro font-mono tabular-nums text-chrome shadow-ae-rest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
              >
                {[4, 8, 12].map((steps) => (
                  <option key={steps} value={steps}>
                    {steps} {label('pilot.maxStepsOption', 'steps')}
                  </option>
                ))}
              </select>
            )}
          </div>
        )}

        {selectedTabs.length > 0 && (
          <div className="flex flex-wrap gap-1" aria-label={label('ai.attachedTabs', 'Attached tabs')}>
            {selectedTabs.map((tab) => {
              const host = getHostname(tab.url);
              const chipLabel = tab.title?.trim() || host || tab.url;
              return (
                <span
                  key={tab.id}
                  title={`${chipLabel} (${host})`}
                  className="inline-flex items-center gap-1 max-w-[180px] px-2 py-0.5 rounded-ae-sm bg-accent-soft border border-[var(--aether-border)] text-micro text-accent"
                >
                  <span className="truncate font-medium">{chipLabel}</span>
                  {onRemoveContextTab && (
                    <button
                      type="button"
                      aria-label={`${label('ai.removeContextTab', 'Remove tab context')}: ${chipLabel}`}
                      onClick={() => onRemoveContextTab(tab.id)}
                      className="min-w-6 min-h-6 inline-flex items-center justify-center rounded-ae-xs text-chrome-muted hover:text-chrome hover:bg-tonal-surface shrink-0"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </span>
              );
            })}
          </div>
        )}

        {attachments.length > 0 && onRemoveAttachment && (
          <AiVisionPreviewStrip
            attachments={attachments}
            isPrivateMode={isPrivateMode}
            onRemove={onRemoveAttachment}
            tl={label}
          />
        )}

        <div ref={pickerContainerRef} className="relative">
          {pickerOpen && (
            <div
              id={listboxId}
              role="listbox"
              aria-label={label('ai.selectContextTabs', 'Select tabs for context')}
              className="absolute bottom-full inset-x-0 mb-1.5 z-popover rounded-ae-lg bg-tonal-surface-lowest border border-[var(--aether-border)] shadow-ae-flyout overflow-hidden"
            >
              <div className="flex items-center justify-between px-2.5 py-1.5 border-b border-[var(--aether-border)] text-micro text-chrome-muted">
                <span className="font-medium truncate">
                  {label('ai.selectContextTabs', 'Attach tab context')}
                </span>
                <span className="font-mono tabular-nums shrink-0">
                  {selectedContextTabIds.length}/{AI_MAX_CONTEXT_TABS}
                </span>
              </div>
              <div className="max-h-44 overflow-y-auto p-1 space-y-0.5">
                {filteredTabs.length === 0 ? (
                  <div className="px-2.5 py-3 text-center text-micro text-chrome-muted">
                    {label('ai.noMatchingTabs', 'No matching open tabs')}
                  </div>
                ) : (
                  filteredTabs.map((tab, idx) => {
                    const isSelected = selectedSet.has(tab.id);
                    const isDisabled = !isSelected && atLimitReached;
                    const isHighlighted = idx === safeHighlightedIndex;
                    const host = getHostname(tab.url);
                    const title = tab.title?.trim() || host || tab.url;
                    return (
                      <button
                        key={tab.id}
                        id={`${listboxId}-opt-${idx}`}
                        type="button"
                        role="option"
                        aria-selected={isSelected}
                        disabled={isDisabled}
                        onMouseEnter={() => setHighlightedIndex(idx)}
                        onMouseDown={(e) => {
                          e.preventDefault();
                        }}
                        onClick={() => handleSelectTabFromPicker(tab)}
                        className={`w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-ae-sm text-start transition-colors ${
                          isSelected
                            ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                            : isHighlighted
                              ? 'bg-tonal-surface text-chrome'
                              : 'text-chrome-secondary hover:bg-tonal-surface hover:text-chrome'
                        } disabled:opacity-45`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="text-micro font-medium truncate">{title}</div>
                          {host && (
                            <div className="text-micro text-chrome-muted font-mono truncate">
                              {host}
                            </div>
                          )}
                        </div>
                        {isSelected && <Check className="w-3.5 h-3.5 shrink-0" />}
                      </button>
                    );
                  })
                )}
              </div>
            </div>
          )}

          <div className="flex items-end gap-1.5">
            <textarea
              ref={textareaRef}
              rows={2}
              value={input}
              disabled={configIncomplete}
              aria-label={t('ai.placeholder')}
              role={pickerOpen ? 'combobox' : undefined}
              aria-autocomplete={pickerOpen ? 'list' : undefined}
              aria-expanded={pickerOpen ? true : undefined}
              aria-controls={pickerOpen ? listboxId : undefined}
              aria-activedescendant={activeOptionId}
              onChange={(e) => {
                const val = e.target.value;
                onChangeInput(val);
                setCaretPos(e.target.selectionStart ?? val.length);
                if (dismissedMentionToken) setDismissedMentionToken(null);
              }}
              onClick={(e) => {
                setCaretPos(e.currentTarget.selectionStart ?? input.length);
              }}
              onKeyUp={(e) => {
                setCaretPos(e.currentTarget.selectionStart ?? input.length);
              }}
              onPaste={(e) => {
                if (!onAddImageFiles || !e.clipboardData) return;
                const imageFiles: File[] = [];
                if (e.clipboardData.items) {
                  for (const item of Array.from(e.clipboardData.items)) {
                    if (item.kind === 'file' && item.type.startsWith('image/')) {
                      const file = item.getAsFile();
                      if (file) imageFiles.push(file);
                    }
                  }
                }
                if (imageFiles.length === 0 && e.clipboardData.files) {
                  for (const file of Array.from(e.clipboardData.files)) {
                    if (file.type.startsWith('image/')) imageFiles.push(file);
                  }
                }
                if (imageFiles.length > 0) {
                  const hasText = Boolean(e.clipboardData.getData('text/plain'));
                  if (!hasText) e.preventDefault();
                  onAddImageFiles(imageFiles);
                }
              }}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                if (pickerOpen) {
                  if (e.key === 'ArrowDown') {
                    e.preventDefault();
                    if (filteredTabs.length > 0) {
                      setHighlightedIndex((idx) => (idx + 1) % filteredTabs.length);
                    }
                    return;
                  }
                  if (e.key === 'ArrowUp') {
                    e.preventDefault();
                    if (filteredTabs.length > 0) {
                      setHighlightedIndex(
                        (idx) => (idx - 1 + filteredTabs.length) % filteredTabs.length
                      );
                    }
                    return;
                  }
                  if (e.key === 'Escape') {
                    e.preventDefault();
                    e.stopPropagation();
                    setManualPickerOpen(false);
                    if (mentionKey) setDismissedMentionToken(mentionKey);
                    return;
                  }
                  if (e.key === 'Enter' && !e.shiftKey) {
                    const target = filteredTabs[safeHighlightedIndex];
                    if (target) {
                      e.preventDefault();
                      handleSelectTabFromPicker(target);
                      return;
                    }
                  }
                }
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  onSubmit();
                }
              }}
              placeholder={t('ai.placeholder')}
              className="flex-1 resize-none px-3 py-2 rounded-ae-lg bg-tonal-tile border border-transparent focus:border-accent text-caption text-chrome placeholder:text-chrome-muted focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 shadow-ae-rest disabled:opacity-50"
            />
            {loading ? (
              <button
                type="button"
                onClick={onStop}
                aria-label={t('ai.stop')}
                title={t('ai.stop')}
                className="aether-btn-danger p-2.5 rounded-ae-lg shrink-0"
              >
                <Square className="w-4 h-4 fill-current" />
              </button>
            ) : (
              <button
                type="submit"
                disabled={(!input.trim() && attachments.length === 0) || configIncomplete}
                aria-label={t('ai.send')}
                title={t('ai.send')}
                className="p-2.5 rounded-ae-lg bg-tonal-indigo text-tonal-on-indigo hover:opacity-95 transition-opacity shrink-0 disabled:opacity-45"
              >
                <Send className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>
      </form>
    );
  }
);
AiComposer.displayName = 'AiComposer';
