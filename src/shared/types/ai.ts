import type { AiPosture } from './settings';
import type { TabGroupColor } from './tabs';

export type PilotRiskTier = 0 | 1 | 2 | 3;

export type PilotRunStatus =
  | 'running'
  | 'paused-checkpoint'
  | 'completed'
  | 'budget-exhausted'
  | 'cancelled'
  | 'failed';

export interface PilotStepRecord {
  stepIndex: number;
  toolName?: string | null;
  riskTier: PilotRiskTier;
  summary: string;
  status: string;
  timestampMs: number;
}

export interface PilotRunState {
  runId: string;
  tabId: string;
  goal: string;
  stepsUsed: number;
  maxSteps: number;
  status: PilotRunStatus;
  steps: PilotStepRecord[];
  finalAnswer?: string | null;
  error?: string | null;
}

export interface PilotRunStartParams {
  goal: string;
  tabId?: string;
  maxSteps?: number;
}

export interface PilotRunRpcResult {
  ok: boolean;
  run?: PilotRunState;
  cancelled?: boolean;
  error?: string;
}

export interface PilotRunStatusResult {
  ok: boolean;
  run?: PilotRunState;
  runs?: PilotRunState[];
  activeRun?: PilotRunState | null;
  error?: string;
}

export type PilotActionKind =
  | 'ReadDom'
  | 'Scroll'
  | 'NavigateSameOrigin'
  | 'NavigateCrossOrigin'
  | 'ClickSafe'
  | 'FormInput'
  | 'FormSubmit'
  | 'PaymentCheckout'
  | 'LoginOAuth'
  | 'DeleteResource'
  | 'FileUpload'
  | 'FileDownload'
  | 'VaultAccess'
  | 'ExternalNetworkPost';

export interface CheckpointChallenge {
  id: string;
  tabId: string;
  origin: string;
  actionKind: PilotActionKind | string;
  riskTier: PilotRiskTier;
  summary: string;
  targetLabel?: string;
  domNodeHash?: string;
  createdAt: number;
  expiresAt: number;
}

export interface MemoryFact {
  id: string;
  key: string;
  value: string;
  sourceOrigin?: string | null;
  tags: string[];
  userVerified: boolean;
  createdAtUnix: number;
  updatedAtUnix: number;
}

export interface PilotStatus {
  posture: AiPosture;
  dormant: boolean;
  activeSubprocessCount: number;
  activeExpeditions: number;
  pendingCheckpoint: CheckpointChallenge | null;
  memoryCount?: number;
  engineKind?: string;
  activeThreads?: number;
}

export interface PilotTidyGroup {
  name: string;
  color: TabGroupColor;
  tabIds: string[];
}

export interface PilotTidyResult {
  ok: boolean;
  applied?: boolean;
  groups: PilotTidyGroup[];
  payloads?: Array<{ tabId: string; origin: string; title: string }>;
  error?: string;
}

export interface PilotBoostResult {
  ok: boolean;
  css: string;
  origin?: string;
  domain?: string;
  source?: 'ai' | 'template';
  error?: string;
}

export interface AiChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
  timestamp?: number;
}

export interface AiChatResponse {
  ok: boolean;
  message: string;
  model?: string;
  provider?: string;
  error?: string;
}

export interface AiModelsResponse {
  ok: boolean;
  models: string[];
  error?: string;
}

export interface AiStreamStartResponse {
  ok: boolean;
  requestId: string;
  streaming: boolean;
  provider?: string;
  model?: string;
  error?: string;
  cancelled?: boolean;
}

export interface AiStreamChunkPayload {
  requestId: string;
  delta: string;
  fullText: string;
  seq: number;
  provider?: string;
  model?: string;
}

export type AiRewriteMode =
  | 'improve'
  | 'shorter'
  | 'formal'
  | 'casual'
  | 'fix-grammar'
  | 'reply'
  | 'custom';

export interface AiRewriteResponse {
  ok: boolean;
  message?: string;
  error?: string;
  provider?: string;
  model?: string;
}

export interface AiInlineActionPayload {
  action: 'ask' | 'rewrite';
  text: string;
  tabId?: string;
}

export interface AiStreamDonePayload {
  requestId: string;
  ok: boolean;
  fullText: string;
  cancelled?: boolean;
  provider?: string;
  model?: string;
  error?: string;
}

export interface AiImageAttachment {
  mimeType: 'image/png' | 'image/jpeg' | 'image/webp';
  base64Data: string;
  sourceTabId?: string;
  width?: number;
  height?: number;
}

export interface AiCaptureTabScreenshotResult {
  ok: boolean;
  attachment?: AiImageAttachment;
  isPrivate?: boolean;
  error?: string;
}

export interface PilotSkillManifest {
  id: string;
  name: string;
  description: string;
  version: string;
  maxSteps: number;
  allowedTools: string[];
  promptTemplate: string;
  requiredPosture: Exclude<AiPosture, 'pure'>;
  minTierOverride?: 0 | 1 | 2 | 3 | null;
  builtIn?: boolean;
}

export type WorkExpeditionStatus =
  | 'pending'
  | 'running'
  | 'paused-checkpoint'
  | 'completed'
  | 'budget-exhausted'
  | 'cancelled';

export interface WorkExpeditionStep {
  stepIndex: number;
  action: string;
  targetUrl: string;
  summary: string;
  timestampUnix: number;
}

export interface WorkExpedition {
  id: string;
  containerId: string;
  goal: string;
  maxSteps: number;
  stepsUsed: number;
  status: WorkExpeditionStatus;
  visitedOrigins: string[];
  steps: WorkExpeditionStep[];
}

export interface WorkSourceCitation {
  tabId: string;
  url: string;
  title: string;
  quote: string;
}

export interface WorkComparisonCell {
  value: string;
  citations: WorkSourceCitation[];
}

export interface WorkComparisonRow {
  entity: string;
  url?: string;
  cells: WorkComparisonCell[];
}

export interface WorkCanvas {
  id?: string;
  title: string;
  columns: string[];
  rows: WorkComparisonRow[];
  createdAtUnix: number;
}

export interface WorkUpdatedPayload {
  expedition?: WorkExpedition | null;
  canvas?: WorkCanvas | null;
  expeditions: WorkExpedition[];
  activeExpeditionId?: string | null;
  error?: string;
}

export type RagDocKind = 'history' | 'bookmark' | 'note';

export interface RagDocument {
  id: string;
  kind: RagDocKind;
  url: string;
  title: string;
  snippet: string;
  workspaceId: string;
  updatedAtUnix: number;
}

export interface RagQueryResult {
  docId: string;
  bm25Score: number;
  vectorScore: number;
  rrfScore: number;
  kind: RagDocKind;
  workspaceId: string;
  updatedAtUnix: number;
  citation: WorkSourceCitation;
}

export interface VoiceSessionState {
  enabled: boolean;
  modelId: string;
  capturing: boolean;
  localOnly: true;
  modelInstalled: boolean;
  binaryAvailable: boolean;
  modelPath?: string | null;
  lastTranscript?: string | null;
  error?: string | null;
}

export interface VoiceTranscriptPayload {
  text: string;
  final: boolean;
  modelId: string;
  localOnly: true;
  timestampUnix: number;
}

export type ScheduledTaskStatus =
  | 'idle'
  | 'running'
  | 'paused-checkpoint'
  | 'completed'
  | 'budget-exhausted'
  | 'failed'
  | 'paused';

export interface ScheduledPilotTask {
  id: string;
  name: string;
  skillId: string;
  scheduleExpr: string;
  workspaceId: string;
  maxSteps: number;
  maxDurationSecs: number;
  allowedOrigins: string[];
  enabled: boolean;
  lastRunStatus: ScheduledTaskStatus;
  lastRunAtUnix?: number | null;
  pendingCheckpointReason?: string | null;
}

export interface PilotTaskEventPayload {
  event: string;
  task?: ScheduledPilotTask | null;
  tasks: ScheduledPilotTask[];
  reason?: string | null;
}
