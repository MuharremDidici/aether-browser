export interface CreateTabOptions {
  url?: string;
  workspaceId?: string;
  groupId?: string | null;
  activate?: boolean;
  isPinned?: boolean;
  isPrivate?: boolean;
  parentTabId?: string | null;
}

export interface AiDraftConfig {
  provider?: string;
  endpoint?: string;
  model?: string;
  apiKey?: string;
}
