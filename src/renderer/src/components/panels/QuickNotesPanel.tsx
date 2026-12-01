import React, { useEffect, useRef, useState } from 'react';
import { StickyNote } from 'lucide-react';
import { aetherExtras } from '../../services/aetherClient';
import { useI18n } from '../../i18n';

export const QuickNotesPanel: React.FC = () => {
  const { t } = useI18n();
  const [text, setText] = useState('');
  const [savedIndicator, setSavedIndicator] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    aetherExtras.notes.get().then(setText).catch(() => {});
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, []);

  const handleChange = (val: string) => {
    setText(val);
    setSavedIndicator(false);
    if (timerRef.current) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(async () => {
      await aetherExtras.notes.save(val);
      setSavedIndicator(true);
    }, 350);
  };

  return (
    <div className="h-full flex flex-col bg-chrome-bg text-chrome p-3 gap-2.5">
      <div className="flex items-center justify-between">
        <h2 className="text-[14px] font-bold flex items-center gap-2">
          <StickyNote className="w-4 h-4 text-amber-400" />
          {t('notes.title')}
        </h2>
        {savedIndicator && (
          <span className="text-[10px] text-emerald-400 font-medium">{t('notes.saved')}</span>
        )}
      </div>
      <textarea
        value={text}
        onChange={(e) => handleChange(e.target.value)}
        placeholder={t('notes.placeholder')}
        className="flex-1 w-full resize-none rounded-xl bg-chrome-surface border border-chrome p-3 text-[13px] leading-relaxed text-chrome outline-none focus:border-accent placeholder:text-chrome-muted select-text"
      />
    </div>
  );
};
