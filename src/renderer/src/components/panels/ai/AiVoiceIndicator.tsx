import React, { useEffect, useRef, useState } from 'react';
import { Loader2, Mic, MicOff } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { fireAndForgetIpc } from '../../../utils/ipcHelpers';

interface AiVoiceIndicatorProps {
  api: AetherAPI;
  disabled?: boolean;
  onTranscript: (text: string) => void;
  showToast: (msg: string, tone?: 'info' | 'success' | 'error' | 'shield') => void;
  tl: (key: string, fallback: string) => string;
}

export const AiVoiceIndicator: React.FC<AiVoiceIndicatorProps> = React.memo(
  ({ api, disabled = false, onTranscript, showToast, tl }) => {
    const [capturing, setCapturing] = useState(false);
    const [busy, setBusy] = useState(false);
    const [modelId, setModelId] = useState('ggml-base.en.bin');
    const onTranscriptRef = useLatestRef(onTranscript);
    const mountedRef = useRef(true);

    useEffect(() => {
      mountedRef.current = true;
      let active = true;
      if (typeof api.voice?.status === 'function') {
        fireAndForgetIpc(
          api.voice.status().then((res) => {
            if (!active || !res?.ok || !res.state) return;
            setCapturing(Boolean(res.state.capturing));
            if (res.state.modelId) setModelId(res.state.modelId);
          }),
          { label: 'AiVoiceIndicator.status' }
        );
      }
      const unsub = api.on?.voiceTranscript?.((payload) => {
        if (!active || !payload || typeof payload.text !== 'string') return;
        const snippet = payload.text.trim();
        if (snippet) onTranscriptRef.current(snippet);
        if (payload.final) setCapturing(false);
      });
      return () => {
        active = false;
        mountedRef.current = false;
        unsub?.();
      };
    }, [api, onTranscriptRef]);

    const handleToggle = async () => {
      if (busy || disabled) return;
      const fn = capturing ? api.voice?.stop : api.voice?.start;
      if (typeof fn !== 'function') {
        showToast(tl('voice.unavailable', 'Local Whisper voice backend is unavailable.'), 'error');
        return;
      }
      setBusy(true);
      try {
        const res = capturing
          ? await api.voice!.stop()
          : await api.voice!.start({ modelId });
        if (!mountedRef.current) return;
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
        if (!mountedRef.current) return;
        showToast(
          err instanceof Error
            ? err.message
            : tl('voice.startFailed', 'Local voice dictation could not start.'),
          'error'
        );
        setCapturing(false);
      } finally {
        if (mountedRef.current) setBusy(false);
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
        className={`w-7 h-7 rounded-ae-md flex items-center justify-center transition-colors disabled:opacity-45 ${
          capturing
            ? 'bg-status-danger-bg border border-status-danger-border text-status-danger-fg'
            : 'text-chrome-muted hover:text-chrome hover:bg-tonal-surface'
        }`}
      >
        {busy ? (
          <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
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
