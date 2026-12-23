import React, { useEffect, useRef, useState } from 'react';
import { Loader2, Mic, MicOff } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { VoiceSessionState, VoiceTranscriptPayload } from '@shared/types';

// Structural cast until Wave-2 wires src/shared/ipc/api.ts & events.ts.
interface VoiceApiSurface {
  voice?: {
    status?: () => Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
    start?: (params?: {
      modelId?: string;
      audioWavBase64?: string;
    }) => Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
    stop?: () => Promise<{ ok: boolean; state?: VoiceSessionState; error?: string }>;
  };
  on?: {
    voiceTranscript?: (cb: (payload: VoiceTranscriptPayload) => void) => () => void;
  };
}

export interface AiVoiceIndicatorProps {
  api: AetherAPI;
  disabled?: boolean;
  onTranscript: (text: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  tl: (key: string, fallback: string) => string;
}

export const AiVoiceIndicator: React.FC<AiVoiceIndicatorProps> = React.memo(
  ({ api, disabled = false, onTranscript, showToast, tl }) => {
    const voiceApi = api as unknown as VoiceApiSurface;
    const [capturing, setCapturing] = useState(false);
    const [busy, setBusy] = useState(false);
    const [modelId, setModelId] = useState('ggml-base.en.bin');
    const onTranscriptRef = useRef(onTranscript);
    onTranscriptRef.current = onTranscript;

    useEffect(() => {
      let active = true;
      if (typeof voiceApi.voice?.status === 'function') {
        void voiceApi.voice
          .status()
          .then((res) => {
            if (!active || !res?.ok || !res.state) return;
            setCapturing(Boolean(res.state.capturing));
            if (res.state.modelId) setModelId(res.state.modelId);
          })
          .catch(() => {});
      }
      const unsub = voiceApi.on?.voiceTranscript?.((payload) => {
        if (!payload || typeof payload.text !== 'string') return;
        const snippet = payload.text.trim();
        if (snippet) onTranscriptRef.current(snippet);
        if (payload.final) setCapturing(false);
      });
      return () => {
        active = false;
        unsub?.();
      };
    }, [voiceApi]);

    const handleToggle = async () => {
      if (busy || disabled) return;
      const fn = capturing ? voiceApi.voice?.stop : voiceApi.voice?.start;
      if (typeof fn !== 'function') {
        showToast(tl('voice.unavailable', 'Local Whisper voice backend is unavailable.'), 'error');
        return;
      }
      setBusy(true);
      try {
        const res = capturing
          ? await voiceApi.voice!.stop!()
          : await voiceApi.voice!.start!({ modelId });
        if (res?.state) setCapturing(Boolean(res.state.capturing));
        if (!res?.ok) {
          showToast(
            res?.error ||
              tl(
                'voice.missingRuntime',
                'Local Whisper model or binary is not installed. Download one in AI Settings.'
              ),
            'error'
          );
          setCapturing(false);
        } else if (!capturing && !res.state) {
          setCapturing(true);
        }
      } catch (err) {
        showToast(
          err instanceof Error
            ? err.message
            : tl('voice.startFailed', 'Local voice dictation could not start.'),
          'error'
        );
        setCapturing(false);
      } finally {
        setBusy(false);
      }
    };

    const tooltip = capturing
      ? tl('voice.stopTooltip', 'Stop local voice dictation (Whisper, zero cloud upload)')
      : tl('voice.startTooltip', 'Local-only voice dictation (Whisper, zero cloud upload)');

    return (
      <button
        type="button"
        disabled={disabled || busy}
        aria-pressed={capturing}
        aria-label={tooltip}
        title={tooltip}
        data-testid="ai-voice-indicator"
        onClick={() => void handleToggle()}
        className={`w-7 h-7 rounded-r-md flex items-center justify-center transition-colors disabled:opacity-45 ${
          capturing
            ? 'bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)]'
            : 'text-chrome-muted hover:text-chrome hover:bg-[var(--aether-tonal-surface)]'
        }`}
      >
        {busy ? (
          <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin" />
        ) : capturing ? (
          <MicOff aria-hidden="true" className="w-3.5 h-3.5" />
        ) : (
          <Mic aria-hidden="true" className="w-3.5 h-3.5" />
        )}
      </button>
    );
  }
);
AiVoiceIndicator.displayName = 'AiVoiceIndicator';
