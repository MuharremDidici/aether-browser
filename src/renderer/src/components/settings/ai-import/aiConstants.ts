export const AI_PROVIDER_DEFAULTS: Record<string, { endpoint: string; model: string }> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  lmstudio: { endpoint: 'http://127.0.0.1:1234/v1', model: 'local-model' },
  llamacpp: { endpoint: 'http://127.0.0.1:8080/v1', model: 'local-model' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

export interface UniversalImportSource {
  id: string;
  name: string;
  kind: 'browser' | 'vault';
  summaryKey: string;
}

export const UNIVERSAL_IMPORT_SOURCES: ReadonlyArray<UniversalImportSource> = [
  { id: 'zen', name: 'Zen', kind: 'browser', summaryKey: 'importer.sourceZen' },
  { id: 'arc', name: 'Arc', kind: 'browser', summaryKey: 'importer.sourceArc' },
  { id: 'ardia', name: 'Ardia', kind: 'browser', summaryKey: 'importer.sourceArdia' },
  { id: 'compass', name: 'Compass', kind: 'browser', summaryKey: 'importer.sourceCompass' },
  { id: 'bitwarden', name: 'Bitwarden', kind: 'vault', summaryKey: 'importer.sourceBitwarden' },
  { id: '1password', name: '1Password', kind: 'vault', summaryKey: 'importer.source1Password' },
  { id: 'keepass', name: 'KeePass', kind: 'vault', summaryKey: 'importer.sourceKeePass' },
];

export function isValidAiEndpoint(raw: string, provider: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) {
    return provider !== 'custom';
  }
  if (/[\u0000-\u001f\u007f\s]/.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    return (parsed.protocol === 'http:' || parsed.protocol === 'https:') && Boolean(parsed.hostname);
  } catch {
    return false;
  }
}
