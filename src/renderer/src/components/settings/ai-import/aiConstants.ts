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
  summary: string;
}

export const UNIVERSAL_IMPORT_SOURCES: ReadonlyArray<UniversalImportSource> = [
  { id: 'zen', name: 'Zen', kind: 'browser', summary: 'Bookmarks, History & Spaces' },
  { id: 'arc', name: 'Arc', kind: 'browser', summary: 'Bookmarks, History & Pinned Spaces' },
  { id: 'ardia', name: 'Ardia', kind: 'browser', summary: 'Bookmarks & Browsing History' },
  { id: 'compass', name: 'Compass', kind: 'browser', summary: 'Bookmarks & Browsing History' },
  { id: 'bitwarden', name: 'Bitwarden', kind: 'vault', summary: 'Encrypted Vault CSV' },
  { id: '1password', name: '1Password', kind: 'vault', summary: 'Passwords CSV Export' },
  { id: 'keepass', name: 'KeePass', kind: 'vault', summary: 'Passwords CSV Export' },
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
