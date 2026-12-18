let privatePendingPrompt: { text: string; tabId?: string | null } | null = null;

export function setPrivatePendingAiPrompt(prompt: string, tabId?: string | null): void {
  const trimmed = prompt.trim();
  privatePendingPrompt = trimmed ? { text: trimmed, tabId } : null;
}

export function clearPrivatePendingAiPrompt(): void {
  privatePendingPrompt = null;
}

export function consumePrivatePendingAiPrompt(currentTabId?: string | null): string {
  if (!privatePendingPrompt) return '';
  if (
    privatePendingPrompt.tabId != null &&
    currentTabId != null &&
    privatePendingPrompt.tabId !== currentTabId
  ) {
    return '';
  }
  const val = privatePendingPrompt.text;
  privatePendingPrompt = null;
  return val;
}
