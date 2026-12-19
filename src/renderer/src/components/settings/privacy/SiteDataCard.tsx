import React, { useState } from 'react';
import { Flame, Trash2 } from 'lucide-react';
import { useApi, useOverlayCore, useToast } from '../../../store/useBrowserStore';
import { useI18n } from '../../../i18n';
import { SettingCard } from '../SettingsPrimitives';

interface SiteDataCardProps {
  clearDataShortcut?: string;
}

export const SiteDataCard: React.FC<SiteDataCardProps> = ({ clearDataShortcut }) => {
  const api = useApi();
  const { showToast } = useToast();
  const { setClearDataModalOpen } = useOverlayCore();
  const { t } = useI18n();
  const [panicConfirm, setPanicConfirm] = useState(false);
  const [burning, setBurning] = useState(false);

  const handlePanicBurn = async () => {
    setBurning(true);
    try {
      await api.security.panicBurn();
      setPanicConfirm(false);
      showToast(t('panic.doneToast'), 'shield');
    } catch (err) {
      showToast(err instanceof Error ? err.message : t('panic.title'), 'error');
    } finally {
      setBurning(false);
    }
  };

  return (
    <SettingCard title={t('settings.clearDataTitle')}>
      <div className="flex items-center justify-between gap-3">
        {clearDataShortcut ? <kbd className="aether-kbd">{clearDataShortcut}</kbd> : <span />}
        <button
          type="button"
          onClick={() => setClearDataModalOpen(true)}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
        >
          <Trash2 className="w-3.5 h-3.5" />
          {t('settings.clearDataBtn')}
        </button>
      </div>

      <div className="pt-3 border-t border-chrome flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[12.5px] font-semibold text-[var(--aether-danger-fg)] flex items-center gap-1.5">
            <Flame className="w-3.5 h-3.5" />
            {t('panic.title')}
          </div>
          <p className="text-[11.5px] text-chrome-muted mt-0.5">{t('panic.confirmDesc')}</p>
        </div>
        {panicConfirm ? (
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setPanicConfirm(false)}
              className="px-2.5 py-1.5 rounded-xl bg-chrome-elevated text-[12px]"
            >
              {t('common.cancel')}
            </button>
            <button
              type="button"
              disabled={burning}
              onClick={() => void handlePanicBurn()}
              className="px-3 py-1.5 rounded-xl bg-[#dc2626] text-white hover:bg-[#b91c1c] text-[12px] font-semibold disabled:opacity-50"
            >
              {burning ? t('panic.burning') : t('panic.button')}
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => setPanicConfirm(true)}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--aether-danger-bg)] border border-[var(--aether-danger-border)] text-[var(--aether-danger-fg)] hover:opacity-90 text-[12px] font-semibold"
          >
            <Flame className="w-3.5 h-3.5" />
            {t('panic.button')}
          </button>
        )}
      </div>
    </SettingCard>
  );
};
