import React, { useRef, useState, type MutableRefObject } from 'react';
import { Download, Loader2, Mic, MicOff, Shield, Upload } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { VoiceSessionState } from '@shared/types';
import type { ToastTone } from '../../../../store/types';
import {
  MAX_WAV_BYTES,
  SHIELD_BADGE_CLS,
  VOICE_MODEL_OPTIONS,
  arrayBufferToBase64,
} from './phase4Constants';

interface AiVoiceSubsectionProps {
  api: AetherAPI;
  mountedRef: MutableRefObject<boolean>;
  voiceState: VoiceSessionState | null;
  setVoiceState: React.Dispatch<React.SetStateAction<VoiceSessionState | null>>;
  voiceModelId: string;
  setVoiceModelId: React.Dispatch<React.SetStateAction<string>>;
  voiceTranscript: string;
  setVoiceTranscript: React.Dispatch<React.SetStateAction<string>>;
  voiceError: string | null;
  setVoiceError: React.Dispatch<React.SetStateAction<string | null>>;
  showToast: (message: string, tone?: ToastTone) => void;
  tl: (key: string, fallback: string) => string;
}

export const AiVoiceSubsection: React.FC<AiVoiceSubsectionProps> = ({
  api,
  mountedRef,
  voiceState,
  setVoiceState,
  voiceModelId,
  setVoiceModelId,
  voiceTranscript,
  setVoiceTranscript,
  voiceError,
  setVoiceError,
  showToast,
  tl,
}) => {
  const [voiceBusy, setVoiceBusy] = useState<'idle' | 'download' | 'transcribe' | 'stop'>('idle');
  const voiceBusyRef = useRef<'idle' | 'download' | 'transcribe' | 'stop'>('idle');
  const wavInputRef = useRef<HTMLInputElement>(null);

  const setBusy = (next: 'idle' | 'download' | 'transcribe' | 'stop') => {
    voiceBusyRef.current = next;
    if (mountedRef.current) setVoiceBusy(next);
  };

  const handleVoiceDownload = async () => {
    if (voiceBusyRef.current !== 'idle') return;
    if (typeof api.voice?.modelDownload !== 'function') {
      const msg = tl('voice.unavailable', 'Local Whisper voice backend is unavailable.');
      setVoiceError(msg);
      showToast(msg, 'error');
      return;
    }
    setBusy('download');
    setVoiceError(null);
    try {
      const res = await api.voice.modelDownload({ modelId: voiceModelId });
      if (!mountedRef.current) return;
      if (res?.state) setVoiceState(res.state);
      if (!res?.ok) {
        const msg = res?.error || tl('voice.downloadFailed', 'Failed to download local model.');
        setVoiceError(msg);
        showToast(msg, 'error');
        return;
      }
      showToast(tl('voice.downloadDone', 'Local Whisper model ready.'), 'success');
    } catch (err) {
      if (!mountedRef.current) return;
      const msg =
        err instanceof Error
          ? err.message
          : tl('voice.downloadFailed', 'Failed to download local model.');
      setVoiceError(msg);
      showToast(msg, 'error');
    } finally {
      setBusy('idle');
    }
  };

  const handleVoiceWavSelected = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || voiceBusyRef.current !== 'idle') return;
    if (file.size > MAX_WAV_BYTES) {
      const msg = tl('voice.wavReadFailed', 'Could not read the selected WAV file (max 10 MB).');
      setVoiceError(msg);
      showToast(msg, 'error');
      return;
    }
    if (typeof api.voice?.start !== 'function') {
      const msg = tl('voice.unavailable', 'Local Whisper voice backend is unavailable.');
      setVoiceError(msg);
      showToast(msg, 'error');
      return;
    }
    setBusy('transcribe');
    setVoiceError(null);
    try {
      const buf = await file.arrayBuffer();
      if (!mountedRef.current) return;
      const audioWavBase64 = arrayBufferToBase64(buf);
      const res = await api.voice.start({ modelId: voiceModelId, audioWavBase64 });
      if (!mountedRef.current) return;
      if (res?.state) setVoiceState(res.state);
      if (!res?.ok) {
        const msg = res?.error || tl('voice.startFailed', 'Local voice dictation could not start.');
        setVoiceError(msg);
        showToast(msg, 'error');
      } else if (res.state?.lastTranscript) {
        setVoiceTranscript(res.state.lastTranscript);
      }
    } catch (err) {
      if (!mountedRef.current) return;
      const msg =
        err instanceof Error
          ? err.message
          : tl('voice.wavReadFailed', 'Could not read the selected WAV file.');
      setVoiceError(msg);
      showToast(msg, 'error');
    } finally {
      setBusy('idle');
    }
  };

  const handleVoiceStop = async () => {
    if (voiceBusyRef.current !== 'idle' || typeof api.voice?.stop !== 'function') return;
    setBusy('stop');
    setVoiceError(null);
    try {
      const res = await api.voice.stop();
      if (!mountedRef.current) return;
      if (res?.state) setVoiceState(res.state);
    } catch (err) {
      if (!mountedRef.current) return;
      const msg =
        err instanceof Error
          ? err.message
          : tl('voice.startFailed', 'Local voice dictation could not start.');
      setVoiceError(msg);
      showToast(msg, 'error');
    } finally {
      setBusy('idle');
    }
  };

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 flex-wrap">
          <Mic aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-indigo)]" />
          <span className="text-body font-semibold text-chrome">
            {tl('voice.sectionTitle', 'Opt-in Local Voice (Whisper)')}
          </span>
          <span className={SHIELD_BADGE_CLS}>
            <Shield aria-hidden="true" className="w-3 h-3 shrink-0" />
            <span>{tl('voice.localOnlyBadge', 'Local-Only · Zero cloud audio upload')}</span>
          </span>
        </div>
        <div className="flex items-center gap-1.5 flex-wrap text-micro">
          <span
            className={`aether-badge ${
              voiceState?.modelInstalled
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : 'bg-tonal-tile text-chrome-muted border border-chrome'
            }`}
          >
            {voiceState?.modelInstalled
              ? tl('voice.modelInstalled', 'Model installed')
              : tl('voice.modelMissing', 'Model missing')}
          </span>
          <span
            className={`aether-badge ${
              voiceState?.binaryAvailable
                ? 'bg-tonal-teal-soft text-tonal-on-teal-soft'
                : 'bg-tonal-tile text-chrome-muted border border-chrome'
            }`}
          >
            {voiceState?.binaryAvailable
              ? tl('voice.binaryReady', 'Whisper ready')
              : tl('voice.binaryMissing', 'Binary missing')}
          </span>
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <select
          aria-label={tl('voice.modelLabel', 'Whisper model')}
          value={voiceModelId}
          onChange={(e) => setVoiceModelId(e.target.value)}
          className="aether-input w-auto font-mono text-caption"
        >
          {VOICE_MODEL_OPTIONS.map((m) => (
            <option key={m.id} value={m.id}>
              {`${m.id} (${
                m.langType === 'multilingual'
                  ? tl('aiPhase4.multilingual', 'Multilingual')
                  : tl('aiPhase4.english', 'English')
              })`}
            </option>
          ))}
        </select>
        <button
          type="button"
          disabled={voiceBusy !== 'idle'}
          onClick={() => void handleVoiceDownload()}
          className="aether-btn-secondary"
        >
          {voiceBusy === 'download' ? (
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          ) : (
            <Download aria-hidden="true" className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
          )}
          <span>{tl('voice.downloadModel', 'Download Model')}</span>
        </button>
        <input
          ref={wavInputRef}
          type="file"
          accept=".wav,audio/wav"
          aria-label={tl('voice.pickWavFile', 'Transcribe Local WAV')}
          onChange={(e) => void handleVoiceWavSelected(e)}
          className="hidden"
        />
        <button
          type="button"
          disabled={voiceBusy !== 'idle'}
          onClick={() => wavInputRef.current?.click()}
          className="aether-btn-primary"
        >
          {voiceBusy === 'transcribe' ? (
            <Loader2 aria-hidden="true" className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
          ) : (
            <Upload aria-hidden="true" className="w-3.5 h-3.5" />
          )}
          <span>{tl('voice.pickWavFile', 'Transcribe Local WAV')}</span>
        </button>
        {voiceState?.capturing && (
          <button
            type="button"
            disabled={voiceBusy !== 'idle'}
            onClick={() => void handleVoiceStop()}
            className="aether-btn-danger"
          >
            <MicOff aria-hidden="true" className="w-3.5 h-3.5" />
            <span>{tl('voice.stopDictation', 'Stop Dictation')}</span>
          </button>
        )}
      </div>
      <p className="text-caption text-chrome-muted leading-snug">
        {tl(
          'voice.wavOnlyHint',
          'Choose a local .wav file (processed locally, zero cloud upload). Live microphone capture is not yet available.'
        )}
      </p>

      {voiceError && (
        <p role="alert" className="text-caption text-[var(--aether-danger-fg)]">
          {voiceError}
        </p>
      )}
      {voiceTranscript && (
        <div className="px-3 py-2 rounded-ae-lg bg-tonal-tile border border-chrome text-caption text-chrome-secondary">
          <span className="font-mono text-caption text-chrome-muted me-2">
            {tl('voice.transcriptPreview', 'Transcript')}:
          </span>
          <span>{voiceTranscript}</span>
        </div>
      )}
    </div>
  );
};
