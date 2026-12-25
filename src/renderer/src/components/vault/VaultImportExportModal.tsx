import React, { useRef, useState } from 'react';
import {
  AlertTriangle,
  ArrowDownToLine,
  ArrowUpFromLine,
  CheckCircle2,
  FileUp,
  Loader2,
  ShieldAlert,
} from 'lucide-react';
import { useI18n } from '../../i18n';
import { useApi, useToast } from '../../store/useBrowserStore';
import { ModalShell } from '../ModalShell';

interface VaultImportExportModalProps {
  open: boolean;
  onClose: () => void;
  onImported: () => Promise<void> | void;
}

export const VaultImportExportModal: React.FC<VaultImportExportModalProps> = ({
  open,
  onClose,
  onImported,
}) => {
  const api = useApi();
  const { t } = useI18n();
  const { showToast } = useToast();
  const fileInputRef = useRef<HTMLInputElement>(null);

  const [dragging, setDragging] = useState(false);
  const [importBusy, setImportBusy] = useState(false);
  const [importMessage, setImportMessage] = useState('');
  const [importError, setImportError] = useState('');

  const [exportBusy, setExportBusy] = useState<'csv' | 'json' | null>(null);
  const [exportMessage, setExportMessage] = useState('');
  const [exportError, setExportError] = useState('');

  const processImportContent = async (content: string) => {
    setImportError('');
    setImportMessage('');
    if (!content.trim()) {
      setImportError(t('vault.importError'));
      return;
    }
    setImportBusy(true);
    try {
      const res = await api.vault.importPasswords(content);
      if (res.ok) {
        const msg = t('vault.importSuccess', {
          imported: res.imported,
          skipped: res.skipped,
        });
        setImportMessage(msg);
        showToast(msg, 'success');
        await onImported();
      } else {
        setImportError(res.error || t('vault.importError'));
      }
    } catch (err) {
      setImportError(err instanceof Error ? err.message : t('vault.importError'));
    } finally {
      setImportBusy(false);
    }
  };

  const handleFile = async (file: File | undefined) => {
    if (!file) return;
    try {
      const text = await file.text();
      await processImportContent(text);
    } catch {
      setImportError(t('vault.importError'));
    }
  };

  const handleExport = async (format: 'csv' | 'json') => {
    setExportError('');
    setExportMessage('');
    setExportBusy(format);
    try {
      const res = await api.vault.exportPasswords(format);
      if (res.ok && typeof res.content === 'string') {
        const mime = format === 'json' ? 'application/json;charset=utf-8' : 'text/csv;charset=utf-8';
        const blob = new Blob([res.content], { type: mime });
        const url = URL.createObjectURL(blob);
        const link = document.createElement('a');
        link.href = url;
        link.download = `aether-vault-export.${format}`;
        document.body.appendChild(link);
        link.click();
        link.remove();
        URL.revokeObjectURL(url);
        const msg = t('vault.exportSuccess', { count: res.count ?? 0 });
        setExportMessage(msg);
        showToast(msg, 'success');
      } else {
        setExportError(res.error || t('common.actionFailed'));
      }
    } catch (err) {
      setExportError(err instanceof Error ? err.message : t('common.actionFailed'));
    } finally {
      setExportBusy(null);
    }
  };

  return (
    <ModalShell
      isOpen={open}
      onClose={() => {
        if (!importBusy && !exportBusy) onClose();
      }}
      ariaLabel={t('vault.importExportBtn')}
      title={t('vault.importExportBtn')}
      icon={<ArrowDownToLine className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
      closeLabel={t('common.close')}
      maxWidthClassName="max-w-lg"
      scrim
    >
      <div className="p-5 space-y-5">
        {/* Import section */}
        <section className="space-y-3">
          <div className="space-y-0.5">
            <h3 className="text-body font-semibold text-chrome flex items-center gap-2">
              <FileUp className="w-4 h-4 text-tonal-indigo" />
              <span>{t('vault.importTitle')}</span>
            </h3>
            <p className="text-micro text-chrome-muted">{t('vault.importDesc')}</p>
          </div>

          <div
            onDragOver={(e) => {
              e.preventDefault();
              setDragging(true);
            }}
            onDragLeave={() => setDragging(false)}
            onDrop={(e) => {
              e.preventDefault();
              setDragging(false);
              void handleFile(e.dataTransfer.files?.[0]);
            }}
            className={`rounded-ae-xl border-2 border-dashed p-5 text-center space-y-3 transition-colors ${
              dragging
                ? 'border-[var(--aether-tonal-indigo)] bg-tonal-surface'
                : 'border-chrome bg-tonal-surface-low'
            }`}
          >
            <p className="text-caption text-chrome-secondary">{t('vault.importDropHint')}</p>
            <input
              ref={fileInputRef}
              type="file"
              accept=".csv,.json,text/csv,application/json"
              aria-label={t('vault.importChooseFile')}
              className="hidden"
              onChange={(e) => {
                const file = e.target.files?.[0];
                e.target.value = '';
                void handleFile(file);
              }}
            />
            <button
              type="button"
              disabled={importBusy}
              onClick={() => fileInputRef.current?.click()}
              className="aether-btn-primary px-4 py-2"
            >
              {importBusy ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <FileUp className="w-3.5 h-3.5" />
              )}
              <span>{t('vault.importChooseFile')}</span>
            </button>
          </div>

          {importMessage && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-medium">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>{importMessage}</span>
            </div>
          )}
          {importError && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{importError}</span>
            </div>
          )}
        </section>

        <div className="border-t border-chrome" />

        {/* Export section */}
        <section className="space-y-3">
          <div className="space-y-0.5">
            <h3 className="text-body font-semibold text-chrome flex items-center gap-2">
              <ArrowUpFromLine className="w-4 h-4 text-tonal-teal" />
              <span>{t('vault.exportTitle')}</span>
            </h3>
            <p className="text-micro text-chrome-muted">{t('vault.exportDesc')}</p>
          </div>

          <div className="flex items-start gap-2.5 px-3.5 py-2.5 rounded-ae-lg bg-status-warning-bg border border-status-warning-border text-status-warning-fg text-micro leading-relaxed">
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
            <span>{t('vault.exportWarning')}</span>
          </div>

          <div className="grid grid-cols-2 gap-2.5">
            <button
              type="button"
              disabled={exportBusy !== null}
              onClick={() => void handleExport('csv')}
              className="aether-btn-secondary px-3.5 py-2.5 font-semibold"
            >
              {exportBusy === 'csv' ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <ArrowUpFromLine className="w-3.5 h-3.5 text-tonal-teal" />
              )}
              <span>{t('vault.exportCsvBtn')}</span>
            </button>
            <button
              type="button"
              disabled={exportBusy !== null}
              onClick={() => void handleExport('json')}
              className="aether-btn-secondary px-3.5 py-2.5 font-semibold"
            >
              {exportBusy === 'json' ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none" />
              ) : (
                <ArrowUpFromLine className="w-3.5 h-3.5 text-tonal-indigo" />
              )}
              <span>{t('vault.exportJsonBtn')}</span>
            </button>
          </div>

          {exportMessage && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-tonal-teal-soft text-tonal-on-teal-soft text-caption font-medium">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>{exportMessage}</span>
            </div>
          )}
          {exportError && (
            <div className="flex items-center gap-2 px-3 py-2 rounded-ae-lg bg-status-danger-bg border border-status-danger-border text-status-danger-fg text-caption">
              <ShieldAlert className="w-4 h-4 shrink-0" />
              <span>{exportError}</span>
            </div>
          )}
        </section>
      </div>
    </ModalShell>
  );
};
