export interface AiProviderDefault {
  endpoint: string;
  model: string;
}

export const AI_PROVIDER_DEFAULTS: Record<string, AiProviderDefault> = {
  ollama: { endpoint: 'http://127.0.0.1:11434', model: 'llama3.2' },
  lmstudio: { endpoint: 'http://127.0.0.1:1234/v1', model: 'local-model' },
  llamacpp: { endpoint: 'http://127.0.0.1:8080/v1', model: 'local-model' },
  openai: { endpoint: 'https://api.openai.com/v1', model: 'gpt-4o-mini' },
  anthropic: { endpoint: 'https://api.anthropic.com/v1', model: 'claude-3-5-sonnet-latest' },
  custom: { endpoint: '', model: '' },
};

const LOOPBACK_HOSTS = new Set(['localhost', '127.0.0.1', '::1', '[::1]', '0.0.0.0']);

/**
 * Returns true when `endpoint` targets a local loopback host (strictly parsed via `URL`,
 * rejecting spoofed subdomains such as `https://localhost.evil.com`).
 */
export function isLocalAiEndpoint(endpoint?: string | null): boolean {
  const trimmed = endpoint?.trim() ?? '';
  if (!trimmed) return false;
  if (/[\u0000-\u001f\u007f\s]/.test(trimmed)) return false;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return false;
    const host = parsed.hostname.toLowerCase();
    return LOOPBACK_HOSTS.has(host) || host.endsWith('.localhost');
  } catch {
    return false;
  }
}

/** Validates an AI endpoint URL for the chosen provider (empty allowed for built-in defaults). */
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
