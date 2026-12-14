import type { MediaSessionInfo, Tab } from '@shared/types';

/**
 * Builds fallback media session summaries from the renderer's live tab snapshot.
 */
export function buildLocalMediaSessions(tabs: Tab[]): MediaSessionInfo[] {
  return tabs
    .filter((tab) => tab.isAudible || tab.isMuted || tab.mediaPaused)
    .map((tab) => ({
      tabId: tab.id,
      title: tab.title || tab.url,
      url: tab.url,
      favicon: tab.favicon,
      isAudible: tab.isAudible,
      isMuted: tab.isMuted,
      isPaused: Boolean(tab.mediaPaused),
      ...(tab.isPip !== undefined ? { isPip: tab.isPip } : {}),
      workspaceId: tab.workspaceId,
    }));
}
