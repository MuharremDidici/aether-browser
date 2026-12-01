import React from 'react';
import {
  ArrowLeft,
  ArrowRight,
  BookMarked,
  BookOpen,
  Camera,
  CheckSquare,
  Clipboard,
  Code2,
  Columns2,
  Copy,
  Download,
  ExternalLink,
  FileDown,
  Image as ImageIcon,
  Languages,
  Link2,
  PictureInPicture2,
  Printer,
  RotateCw,
  Scissors,
  Search,
  Shield,
  Terminal,
  Volume2,
  VolumeX,
} from 'lucide-react';
import { useOverlay, useSettings, useTabs, useTelemetry } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { TRANSLATE_TARGET_LANGUAGES } from '../i18n/translations';

export const PageContextMenu: React.FC = () => {
  const { api } = useSettings();
  const { tabs, toggleReaderMode } = useTabs();
  const { pageContextMenu, setPageContextMenu } = useOverlay();
  const { showToast } = useTelemetry();
  const { t, lang } = useI18n();

  if (!pageContextMenu) return null;

  const ctx = pageContextMenu;
  const tab = tabs.find((x) => x.id === ctx.tabId);
  const close = () => setPageContextMenu(null);

  const langLabel =
    TRANSLATE_TARGET_LANGUAGES.find((l) => l.code === lang)?.name ?? lang.toUpperCase();

  // Estimate height & clamp inside viewport bounds so menu never clips off-screen
  const menuWidth = 256;
  const estimatedHeight = 460;
  const left = Math.max(8, Math.min(ctx.x, window.innerWidth - menuWidth - 8));
  const top = Math.max(8, Math.min(ctx.y, window.innerHeight - estimatedHeight - 8));

  const trimmedSelection = ctx.selectionText?.trim() ?? '';
  const shortSelection =
    trimmedSelection.length > 22
      ? `${trimmedSelection.slice(0, 22)}…`
      : trimmedSelection;

  const runAction = async (action: string, payload?: string) => {
    close();
    await aetherExtras.pageContextAction(ctx.tabId, action, payload);
  };

  return (
    <div
      className="fixed inset-0 z-50"
      onClick={close}
      onContextMenu={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover fixed w-64 max-h-[82vh] overflow-y-auto rounded-2xl bg-chrome-surface border border-chrome py-1.5 text-[12px] text-chrome"
        style={{ left, top }}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Editable Input Actions */}
        {ctx.isEditable && (
          <>
            <CtxItem
              icon={<Scissors className="w-3.5 h-3.5" />}
              label={t('ctx.cut')}
              shortcut="Ctrl+X"
              onClick={() => runAction('cut')}
            />
            <CtxItem
              icon={<Copy className="w-3.5 h-3.5" />}
              label={t('ctx.copy')}
              shortcut="Ctrl+C"
              onClick={() => runAction('copy')}
            />
            <CtxItem
              icon={<Clipboard className="w-3.5 h-3.5" />}
              label={t('ctx.paste')}
              shortcut="Ctrl+V"
              onClick={() => runAction('paste')}
            />
            <CtxItem
              icon={<CheckSquare className="w-3.5 h-3.5" />}
              label={t('ctx.selectAll')}
              shortcut="Ctrl+A"
              onClick={() => runAction('select-all')}
            />
            <div className="my-1 border-t border-chrome" />
          </>
        )}

        {/* Link Actions */}
        {ctx.linkUri && (
          <>
            <CtxItem
              icon={<ExternalLink className="w-3.5 h-3.5" />}
              label={t('ctx.openLinkNewTab')}
              onClick={() => runAction('open-link-tab', ctx.linkUri!)}
            />
            <CtxItem
              icon={<Columns2 className="w-3.5 h-3.5" />}
              label={t('ctx.openLinkSplit')}
              onClick={() => runAction('open-link-split', ctx.linkUri!)}
            />
            <CtxItem
              icon={<Shield className="w-3.5 h-3.5 text-violet-400" />}
              label={t('ctx.openLinkPrivate')}
              onClick={() => runAction('open-link-private', ctx.linkUri!)}
            />
            <CtxItem
              icon={<Link2 className="w-3.5 h-3.5" />}
              label={t('ctx.copyLink')}
              onClick={async () => {
                await runAction('copy-text', ctx.linkUri!);
                showToast(t('ctx.copyLink'), 'info');
              }}
            />
            <CtxItem
              icon={<BookMarked className="w-3.5 h-3.5 text-accent" />}
              label={t('ctx.saveLinkReading')}
              onClick={async () => {
                close();
                await aetherExtras.readingList.add({
                  url: ctx.linkUri!,
                  title: ctx.linkUri!,
                });
                showToast(t('toolbar.saveReadingList'), 'success');
              }}
            />
            <div className="my-1 border-t border-chrome" />
          </>
        )}

        {/* Selected Text Actions */}
        {trimmedSelection && (
          <>
            <CtxItem
              icon={<Copy className="w-3.5 h-3.5" />}
              label={t('ctx.copySelection')}
              shortcut="Ctrl+C"
              onClick={async () => {
                await runAction('copy-text', trimmedSelection);
                showToast(t('common.copy'), 'info');
              }}
            />
            <CtxItem
              icon={<Search className="w-3.5 h-3.5" />}
              label={t('ctx.searchSelection', { text: shortSelection })}
              onClick={() => runAction('search-selection', trimmedSelection)}
            />
            <CtxItem
              icon={<Languages className="w-3.5 h-3.5 text-accent" />}
              label={`${t('ctx.translateSelection')} (${lang.toUpperCase()})`}
              onClick={async () => {
                close();
                const res = await aetherExtras.translateText(trimmedSelection, lang);
                if (res.translatedText) {
                  showToast(`${t('ctx.translatedResult')}: ${res.translatedText}`, 'success');
                }
              }}
            />
            <div className="my-1 border-t border-chrome" />
          </>
        )}

        {/* Image / Media Actions */}
        {ctx.srcUri && (
          <>
            <CtxItem
              icon={<ImageIcon className="w-3.5 h-3.5" />}
              label={t('ctx.openImageNewTab')}
              onClick={() => {
                close();
                api.tabs.create({ url: ctx.srcUri!, activate: true });
              }}
            />
            <CtxItem
              icon={<Link2 className="w-3.5 h-3.5" />}
              label={t('ctx.copyImageAddress')}
              onClick={async () => {
                await runAction('copy-text', ctx.srcUri!);
                showToast(t('ctx.copyImageAddress'), 'info');
              }}
            />
            <CtxItem
              icon={<Download className="w-3.5 h-3.5 text-emerald-400" />}
              label={t('ctx.saveImage')}
              onClick={async () => {
                close();
                const res = await aetherExtras.pageContextAction(
                  ctx.tabId,
                  'save-image',
                  ctx.srcUri!
                );
                showToast(
                  res.path ? `${t('ctx.saveImage')}: ${res.path}` : t('ctx.saveImage'),
                  'success'
                );
              }}
            />
            <div className="my-1 border-t border-chrome" />
          </>
        )}

        {/* Video Actions */}
        {ctx.kind === 'video' && (
          <>
            <CtxItem
              icon={<PictureInPicture2 className="w-3.5 h-3.5 text-accent" />}
              label={t('ctx.pip')}
              onClick={async () => {
                close();
                await aetherExtras.pip(ctx.tabId);
                showToast(t('ctx.pip'), 'info');
              }}
            />
            <CtxItem
              icon={
                tab?.isMuted ? (
                  <Volume2 className="w-3.5 h-3.5" />
                ) : (
                  <VolumeX className="w-3.5 h-3.5" />
                )
              }
              label={tab?.isMuted ? t('tabs.unmute') : t('tabs.mute')}
              onClick={() => {
                close();
                api.tabs.toggleMute(ctx.tabId);
              }}
            />
            <div className="my-1 border-t border-chrome" />
          </>
        )}

        {/* Standard Navigation */}
        <CtxItem
          icon={<ArrowLeft className="w-3.5 h-3.5" />}
          label={t('toolbar.back')}
          disabled={!ctx.canGoBack}
          onClick={() => {
            close();
            api.tabs.goBack(ctx.tabId);
          }}
        />
        <CtxItem
          icon={<ArrowRight className="w-3.5 h-3.5" />}
          label={t('toolbar.forward')}
          disabled={!ctx.canGoForward}
          onClick={() => {
            close();
            api.tabs.goForward(ctx.tabId);
          }}
        />
        <CtxItem
          icon={<RotateCw className="w-3.5 h-3.5" />}
          label={t('toolbar.reload')}
          shortcut="Ctrl+R"
          onClick={() => {
            close();
            api.tabs.reload(ctx.tabId);
          }}
        />

        <div className="my-1 border-t border-chrome" />

        {/* Page Tools */}
        <CtxItem
          icon={<Languages className="w-3.5 h-3.5 text-accent" />}
          label={t('ctx.translatePageTo', { lang: langLabel })}
          onClick={async () => {
            close();
            await aetherExtras.translateInPlace(ctx.tabId, lang);
            showToast(t('ctx.translatePageTo', { lang: langLabel }), 'success');
          }}
        />
        <CtxItem
          icon={<BookOpen className="w-3.5 h-3.5" />}
          label={t('reader.title')}
          onClick={() => {
            close();
            toggleReaderMode();
          }}
        />
        <CtxItem
          icon={<FileDown className="w-3.5 h-3.5" />}
          label={t('menu.savePdf')}
          onClick={async () => {
            close();
            const res = await aetherExtras.savePdf(ctx.tabId);
            showToast(res.path ? `PDF: ${res.path}` : t('menu.savePdf'), 'success');
          }}
        />
        <CtxItem
          icon={<Printer className="w-3.5 h-3.5" />}
          label={t('menu.print')}
          shortcut="Ctrl+P"
          onClick={() => {
            close();
            api.tabs.print(ctx.tabId);
          }}
        />
        <CtxItem
          icon={<Camera className="w-3.5 h-3.5" />}
          label={t('menu.screenshot')}
          onClick={async () => {
            close();
            const res = await api.tabs.captureScreenshot(ctx.tabId);
            showToast(res ? `${t('menu.screenshot')}: ${res.savedPath}` : t('menu.screenshot'), 'success');
          }}
        />

        <div className="my-1 border-t border-chrome" />

        <CtxItem
          icon={<Code2 className="w-3.5 h-3.5" />}
          label={t('ctx.viewSource')}
          shortcut="Ctrl+U"
          onClick={() => {
            close();
            api.tabs.create({ url: `view-source:${ctx.pageUrl}`, activate: true });
          }}
        />
        <CtxItem
          icon={<Terminal className="w-3.5 h-3.5" />}
          label={t('ctx.inspect')}
          shortcut="F12"
          onClick={() => runAction('inspect')}
        />
      </div>
    </div>
  );
};

const CtxItem: React.FC<{
  icon: React.ReactNode;
  label: string;
  shortcut?: string;
  disabled?: boolean;
  onClick: () => void;
}> = ({ icon, label, shortcut, disabled, onClick }) => (
  <button
    type="button"
    disabled={disabled}
    onClick={onClick}
    className={`w-full flex items-center gap-2.5 px-3 py-1.5 text-left transition-colors ${
      disabled
        ? 'opacity-35 cursor-not-allowed'
        : 'hover:bg-chrome-hover'
    }`}
  >
    <span className="text-chrome-muted shrink-0">{icon}</span>
    <span className="flex-1 truncate">{label}</span>
    {shortcut && <span className="text-[10px] font-mono text-chrome-muted shrink-0">{shortcut}</span>}
  </button>
);
