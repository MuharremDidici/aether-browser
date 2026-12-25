import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  useApi,
  useModalOverlayState,
  useOverlayActions,
  useSettingsCore,
  useToast,
} from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { useModalInert } from '../hooks/useModalInert';
import { fireAndForgetIpc } from '../utils/ipcHelpers';
import { resolveScheduledTheme, resolveThemePolarity } from '../utils/theme';
import { parseSafeReaderBlocks } from './reader/readerParser';
import {
  buildReaderThemeVars,
  loadReaderPrefs,
  saveReaderPrefs,
  type ColumnWidth,
  type ReaderFont,
  type ReaderTheme,
} from './reader/readerTypes';
import { ReaderToolbar } from './reader/ReaderToolbar';
import { ReaderArticleBody } from './reader/ReaderArticleBody';

export { parseSafeReaderBlocks };

export const ReaderOverlay: React.FC = () => {
  const api = useApi();
  const { settings } = useSettingsCore();
  const { readerContent } = useModalOverlayState();
  const { setReaderContent } = useOverlayActions();
  const { showToast } = useToast();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);
  const articleRef = useRef<HTMLElement>(null);

  const resolveReaderThemeFromSettings = useCallback((): ReaderTheme => {
    const effective = settings.themeScheduleEnabled
      ? resolveScheduledTheme(settings)
      : settings.theme;
    if (effective === 'paper') return 'sepia';
    return resolveThemePolarity(effective) === 'light' ? 'light' : 'dark';
  }, [settings]);

  const initialPrefs = useMemo(() => loadReaderPrefs(), []);

  const [fontSize, setFontSize] = useState<number>(() =>
    typeof initialPrefs.fontSize === 'number'
      ? Math.min(28, Math.max(14, initialPrefs.fontSize))
      : 18
  );
  const [lineHeight, setLineHeight] = useState<number>(() =>
    typeof initialPrefs.lineHeight === 'number'
      ? Math.min(2.2, Math.max(1.3, initialPrefs.lineHeight))
      : 1.7
  );
  const [columnWidth, setColumnWidth] = useState<ColumnWidth>(
    () => initialPrefs.columnWidth ?? 'medium'
  );
  const [fontFamily, setFontFamily] = useState<ReaderFont>(
    () => initialPrefs.fontFamily ?? 'serif'
  );
  const [theme, setTheme] = useState<ReaderTheme>(
    () => initialPrefs.theme ?? resolveReaderThemeFromSettings()
  );
  const [hasExplicitTheme, setHasExplicitTheme] = useState<boolean>(() =>
    Boolean(initialPrefs.theme)
  );
  const [readProgress, setReadProgress] = useState(0);

  useEffect(() => {
    if (!hasExplicitTheme) {
      setTheme(resolveReaderThemeFromSettings());
    }
  }, [hasExplicitTheme, resolveReaderThemeFromSettings]);

  useEffect(() => {
    saveReaderPrefs({
      fontSize,
      lineHeight,
      columnWidth,
      fontFamily,
      ...(hasExplicitTheme ? { theme } : {}),
    });
  }, [fontSize, lineHeight, columnWidth, fontFamily, theme, hasExplicitTheme]);

  // Web Speech API Read-Aloud (TTS)
  const [ttsState, setTtsState] = useState<'idle' | 'playing' | 'paused'>('idle');
  const [ttsRate, setTtsRate] = useState(1);
  const ttsSupported = typeof window !== 'undefined' && 'speechSynthesis' in window;
  const ttsQueueRef = useRef<string[]>([]);
  const ttsIndexRef = useRef(0);
  const ttsSessionRef = useRef(0);

  const stopTts = useCallback(() => {
    ttsSessionRef.current += 1;
    if (ttsSupported) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
    setTtsState('idle');
    ttsIndexRef.current = 0;
  }, [ttsSupported]);

  useFocusTrap(Boolean(readerContent), dialogRef, {
    onEscape: () => {
      stopTts();
      setReaderContent(null);
    },
  });
  useModalInert(Boolean(readerContent), dialogRef);

  useEffect(() => {
    if (readerContent) {
      dialogRef.current?.focus({ preventScroll: true });
    }
  }, [readerContent]);

  useEffect(() => {
    setReadProgress(0);
    if (articleRef.current) {
      articleRef.current.scrollTop = 0;
    }
    return () => {
      stopTts();
    };
  }, [readerContent?.tabId, stopTts]);

  const blocks = useMemo(
    () =>
      readerContent
        ? parseSafeReaderBlocks(readerContent.contentHtml, readerContent.textContent)
        : [],
    [readerContent]
  );

  const readerThemeVars = useMemo(
    () => buildReaderThemeVars(Boolean(settings.highContrast)),
    [settings.highContrast]
  );

  if (!readerContent) return null;

  const speakFromIndex = (startIdx: number, rate: number) => {
    if (!ttsSupported || typeof SpeechSynthesisUtterance === 'undefined') return;
    const synth = window.speechSynthesis;
    const queue = [readerContent.title, ...blocks.map((b) => b.plainText).filter(Boolean)];
    ttsQueueRef.current = queue;
    if (startIdx >= queue.length) {
      stopTts();
      return;
    }

    const sessionId = ++ttsSessionRef.current;
    synth.cancel();

    const speakNext = (idx: number) => {
      if (ttsSessionRef.current !== sessionId || idx >= queue.length) {
        if (ttsSessionRef.current === sessionId) {
          setTtsState('idle');
          ttsIndexRef.current = 0;
        }
        return;
      }
      ttsIndexRef.current = idx;
      const chunk = (queue[idx] ?? '').slice(0, 4000);
      if (!chunk) {
        speakNext(idx + 1);
        return;
      }
      const utterance = new SpeechSynthesisUtterance(chunk);
      utterance.rate = rate;
      utterance.onend = () => speakNext(idx + 1);
      utterance.onerror = () => {
        if (ttsSessionRef.current === sessionId) {
          setTtsState('idle');
        }
      };
      synth.speak(utterance);
    };

    setTtsState('playing');
    speakNext(startIdx);
  };

  const startOrToggleTts = () => {
    if (!ttsSupported) return;
    const synth = window.speechSynthesis;
    if (ttsState === 'playing') {
      synth.pause();
      setTtsState('paused');
      return;
    }
    if (ttsState === 'paused') {
      synth.resume();
      setTtsState('playing');
      return;
    }
    speakFromIndex(0, ttsRate);
  };

  const cycleTtsRate = () => {
    const rates = [0.75, 1, 1.25, 1.5, 2];
    const next = rates[(rates.indexOf(ttsRate) + 1) % rates.length] ?? 1;
    setTtsRate(next);
    if (ttsState === 'playing' || ttsState === 'paused') {
      speakFromIndex(ttsIndexRef.current, next);
    }
  };

  const handleScroll = (e: React.UIEvent<HTMLElement>) => {
    const el = e.currentTarget;
    const maxScroll = el.scrollHeight - el.clientHeight;
    if (maxScroll <= 0) {
      setReadProgress(100);
      return;
    }
    const pct = Math.min(100, Math.max(0, Math.round((el.scrollTop / maxScroll) * 100)));
    setReadProgress(pct);
  };

  const openArticleLink = (href: string) => {
    fireAndForgetIpc(api.tabs.create({ url: href, activate: true }), {
      label: 'ReaderOverlay.openArticleLink',
      notify: (msg, tone) => showToast(msg, tone),
      errorMessage: t('common.actionFailed'),
    });
  };

  const handleExit = () => {
    stopTts();
    setReaderContent(null);
  };

  return (
    <div
      ref={dialogRef}
      tabIndex={-1}
      role="dialog"
      aria-modal="true"
      aria-label={t('reader.title')}
      style={readerThemeVars[theme]}
      className="absolute inset-0 z-chromeOverlay flex flex-col overflow-hidden bg-[var(--reader-bg)] text-[var(--reader-fg)]"
    >
      <ReaderToolbar
        readingTimeMinutes={readerContent.readingTimeMinutes}
        wordCount={readerContent.wordCount}
        readProgress={readProgress}
        ttsSupported={ttsSupported}
        ttsState={ttsState}
        ttsRate={ttsRate}
        fontSize={fontSize}
        lineHeight={lineHeight}
        columnWidth={columnWidth}
        fontFamily={fontFamily}
        theme={theme}
        onToggleTts={startOrToggleTts}
        onStopTts={stopTts}
        onCycleTtsRate={cycleTtsRate}
        onDecreaseFont={() => setFontSize((s) => Math.max(14, s - 2))}
        onIncreaseFont={() => setFontSize((s) => Math.min(28, s + 2))}
        onCycleLineHeight={() => setLineHeight((lh) => (lh < 1.6 ? 1.7 : lh < 1.9 ? 2.0 : 1.45))}
        onChangeColumnWidth={setColumnWidth}
        onChangeFontFamily={setFontFamily}
        onSelectTheme={(nextTheme) => {
          setHasExplicitTheme(true);
          setTheme(nextTheme);
        }}
        onExit={handleExit}
      />

      {/* Top Reading-Progress Bar */}
      <div
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={readProgress}
        aria-label={t('reader.progress', { percent: readProgress })}
        className="h-[3px] w-full bg-[var(--reader-pill)] shrink-0"
      >
        <div
          className="h-full w-full origin-left rtl:origin-right bg-accent transition-transform duration-ae-micro ease-ae-out"
          style={{ transform: `scaleX(${readProgress / 100})` }}
        />
      </div>

      <ReaderArticleBody
        articleRef={articleRef}
        title={readerContent.title}
        byline={readerContent.byline}
        siteName={readerContent.siteName}
        blocks={blocks}
        columnWidth={columnWidth}
        fontSize={fontSize}
        lineHeight={lineHeight}
        fontFamily={fontFamily}
        onScroll={handleScroll}
        onOpenLink={openArticleLink}
      />
    </div>
  );
};
