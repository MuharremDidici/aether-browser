import React, { useState } from 'react';
import { BookOpen, Minus, Plus, X } from 'lucide-react';
import { useBrowser } from '../store/useBrowserStore';
import { useI18n } from '../i18n';

type ReaderTheme = 'dark' | 'light' | 'sepia';
type ReaderFont = 'serif' | 'sans';

export const ReaderOverlay: React.FC = () => {
  const { readerContent, setReaderContent } = useBrowser();
  const { t } = useI18n();
  const [fontSize, setFontSize] = useState(18);
  const [fontFamily, setFontFamily] = useState<ReaderFont>('serif');
  const [theme, setTheme] = useState<ReaderTheme>('dark');

  if (!readerContent) return null;

  const themeClasses: Record<ReaderTheme, string> = {
    dark: 'bg-[#0e1117] text-[#e5e7eb]',
    light: 'bg-[#fafafa] text-[#18181b]',
    sepia: 'bg-[#f5ecd7] text-[#3b2f20]',
  };

  return (
    <div className={`fixed inset-0 top-[84px] z-40 flex flex-col overflow-hidden ${themeClasses[theme]}`}>
      {/* Reader Controls Bar */}
      <div className="flex items-center justify-between px-6 h-12 border-b border-current/10 shrink-0">
        <div className="flex items-center gap-2 text-[12px] opacity-80">
          <BookOpen className="w-4 h-4 text-accent" />
          <span className="font-semibold">{t('reader.title')}</span>
          {readerContent.readingTimeMinutes > 0 && (
            <span>• {readerContent.readingTimeMinutes} {t('reader.minRead')}</span>
          )}
          {readerContent.wordCount > 0 && <span>• {readerContent.wordCount} {t('reader.words')}</span>}
        </div>

        <div className="flex items-center gap-3">
          {/* Font size */}
          <div className="flex items-center gap-1 border border-current/15 rounded-lg px-1 py-0.5">
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.max(14, s - 2))}
              className="p-1 hover:opacity-75"
              title="Decrease font size"
            >
              <Minus className="w-3.5 h-3.5" />
            </button>
            <span className="text-[11px] font-mono w-7 text-center">{fontSize}</span>
            <button
              type="button"
              onClick={() => setFontSize((s) => Math.min(28, s + 2))}
              className="p-1 hover:opacity-75"
              title="Increase font size"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>

          {/* Serif / Sans */}
          <div className="flex items-center rounded-lg border border-current/15 overflow-hidden text-[11px]">
            <button
              type="button"
              onClick={() => setFontFamily('serif')}
              className={`px-2.5 py-1 ${fontFamily === 'serif' ? 'bg-accent text-white' : 'opacity-75'}`}
            >
              Serif
            </button>
            <button
              type="button"
              onClick={() => setFontFamily('sans')}
              className={`px-2.5 py-1 ${fontFamily === 'sans' ? 'bg-accent text-white' : 'opacity-75'}`}
            >
              Sans
            </button>
          </div>

          {/* Theme */}
          <div className="flex items-center gap-1">
            {(
              [
                { id: 'light', bg: '#fafafa', label: 'Light' },
                { id: 'sepia', bg: '#f5ecd7', label: 'Sepia' },
                { id: 'dark', bg: '#0e1117', label: 'Dark' },
              ] as const
            ).map((t) => (
              <button
                key={t.id}
                type="button"
                title={t.label}
                onClick={() => setTheme(t.id)}
                className={`w-5 h-5 rounded-full border ${
                  theme === t.id ? 'ring-2 ring-accent border-white' : 'border-current/30'
                }`}
                style={{ backgroundColor: t.bg }}
              />
            ))}
          </div>

          <button
            type="button"
            onClick={() => setReaderContent(null)}
            className="flex items-center gap-1 px-2.5 py-1 rounded-lg bg-current/10 hover:bg-current/20 text-[12px]"
          >
            <X className="w-3.5 h-3.5" />
            Exit
          </button>
        </div>
      </div>

      {/* Article Body */}
      <article className="flex-1 overflow-y-auto px-6 py-10">
        <div
          className="max-w-2xl mx-auto leading-relaxed select-text"
          style={{
            fontSize: `${fontSize}px`,
            fontFamily:
              fontFamily === 'serif'
                ? 'Georgia, Cambria, "Times New Roman", serif'
                : 'Inter, "Segoe UI", system-ui, sans-serif',
          }}
        >
          <h1 className="text-3xl font-bold tracking-tight mb-3 leading-tight">
            {readerContent.title}
          </h1>
          {(readerContent.byline || readerContent.siteName) && (
            <div className="text-sm opacity-65 mb-8 pb-4 border-b border-current/10">
              {[readerContent.byline, readerContent.siteName].filter(Boolean).join(' • ')}
            </div>
          )}
          <div className="space-y-4 whitespace-pre-wrap">
            {readerContent.textContent}
          </div>
        </div>
      </article>
    </div>
  );
};
