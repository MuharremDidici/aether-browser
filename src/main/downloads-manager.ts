import crypto from 'crypto';
import fs from 'fs';
import path from 'path';
import { app, shell, type DownloadItem as ElectronDownloadItem, type Session } from 'electron';
import type { DownloadItem } from '../shared/types';
import { DANGEROUS_DOWNLOAD_EXTENSIONS } from '../shared/constants';

/**
 * Pure helper to classify potentially dangerous downloaded filenames.
 */
export function inspectDownloadSafety(filename: string): {
  isDangerous: boolean;
  dangerReason?: string;
} {
  const lower = filename.trim().toLowerCase();
  const ext = path.extname(lower);
  if (DANGEROUS_DOWNLOAD_EXTENSIONS.has(ext)) {
    return {
      isDangerous: true,
      dangerReason: `Executable or script file type (${ext})`,
    };
  }
  // Check for double-extension spoofing (e.g. invoice.pdf.exe)
  const parts = lower.split('.');
  if (parts.length >= 3) {
    const lastExt = `.${parts[parts.length - 1]}`;
    if (DANGEROUS_DOWNLOAD_EXTENSIONS.has(lastExt)) {
      return {
        isDangerous: true,
        dangerReason: `Suspicious double extension (${lastExt})`,
      };
    }
  }
  return { isDangerous: false };
}

/**
 * Computes SHA-256 hex digest of a file on disk using streaming IO.
 */
export function computeFileSha256(filePath: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const hash = crypto.createHash('sha256');
    const stream = fs.createReadStream(filePath);
    stream.on('data', (chunk) => hash.update(chunk));
    stream.on('end', () => resolve(hash.digest('hex')));
    stream.on('error', (err) => reject(err));
  });
}

/**
 * Intercepts Electron session downloads, tracks progress/speed, computes SHA-256,
 * flags dangerous extensions, and exposes pause/resume/cancel/open controls.
 */
export class DownloadsManager {
  private readonly items = new Map<string, DownloadItem>();
  private readonly handles = new Map<string, ElectronDownloadItem>();
  private readonly attachedSessions = new WeakSet<Session>();
  private readonly onChange: (items: DownloadItem[]) => void;
  private getDownloadDirectory: () => string;

  constructor(
    onChange: (items: DownloadItem[]) => void,
    getDownloadDirectory?: () => string,
  ) {
    this.onChange = onChange;
    this.getDownloadDirectory =
      getDownloadDirectory ?? (() => app.getPath('downloads'));
  }

  attachToSession(ses: Session): void {
    if (this.attachedSessions.has(ses)) return;
    this.attachedSessions.add(ses);

    ses.on('will-download', (_event, item) => {
      const id = crypto.randomUUID();
      const filename = item.getFilename();
      const downloadDir = this.getDownloadDirectory() || app.getPath('downloads');
      const savePath = this.resolveUniquePath(downloadDir, filename);
      item.setSavePath(savePath);

      const safety = inspectDownloadSafety(filename);
      const record: DownloadItem = {
        id,
        filename,
        url: item.getURL(),
        savePath,
        mimeType: item.getMimeType(),
        totalBytes: item.getTotalBytes(),
        receivedBytes: 0,
        speedBytesPerSec: 0,
        state: 'progressing',
        startedAt: Date.now(),
        isDangerous: safety.isDangerous,
        dangerReason: safety.dangerReason,
      };

      this.items.set(id, record);
      this.handles.set(id, item);
      this.emitChange();

      let lastBytes = 0;
      let lastTime = Date.now();

      item.on('updated', (_e, state) => {
        const now = Date.now();
        const received = item.getReceivedBytes();
        const elapsedSec = Math.max(0.1, (now - lastTime) / 1000);

        record.receivedBytes = received;
        record.totalBytes = item.getTotalBytes();
        record.savePath = item.getSavePath() || record.savePath;
        record.speedBytesPerSec = Math.max(
          0,
          Math.round((received - lastBytes) / elapsedSec),
        );

        if (state === 'interrupted') {
          record.state = 'interrupted';
        } else if (item.isPaused()) {
          record.state = 'paused';
          record.speedBytesPerSec = 0;
        } else {
          record.state = 'progressing';
        }

        lastBytes = received;
        lastTime = now;
        this.emitChange();
      });

      item.once('done', async (_e, state) => {
        this.handles.delete(id);
        record.completedAt = Date.now();
        record.speedBytesPerSec = 0;
        record.receivedBytes = item.getReceivedBytes();

        if (state === 'completed') {
          record.state = 'completed';
          try {
            if (record.savePath && fs.existsSync(record.savePath)) {
              record.sha256 = await computeFileSha256(record.savePath);
            }
          } catch {
            // ignore hash errors if file moved/deleted
          }
        } else if (state === 'cancelled') {
          record.state = 'cancelled';
        } else {
          record.state = 'interrupted';
        }
        this.emitChange();
      });
    });
  }

  private resolveUniquePath(dir: string, filename: string): string {
    const safeName = filename.replace(/[<>:"/\\|?*\x00-\x1f]/g, '_');
    const ext = path.extname(safeName);
    const base = path.basename(safeName, ext);
    let candidate = path.join(dir, safeName);
    let counter = 1;
    while (fs.existsSync(candidate)) {
      candidate = path.join(dir, `${base} (${counter})${ext}`);
      counter++;
    }
    return candidate;
  }

  private emitChange(): void {
    this.onChange(this.list());
  }

  list(): DownloadItem[] {
    return Array.from(this.items.values())
      .sort((a, b) => b.startedAt - a.startedAt)
      .map((d) => ({ ...d }));
  }

  pause(id: string): boolean {
    const handle = this.handles.get(id);
    if (!handle || handle.isPaused()) return false;
    handle.pause();
    const record = this.items.get(id);
    if (record) {
      record.state = 'paused';
      record.speedBytesPerSec = 0;
      this.emitChange();
    }
    return true;
  }

  resume(id: string): boolean {
    const handle = this.handles.get(id);
    if (!handle || !handle.canResume()) return false;
    handle.resume();
    const record = this.items.get(id);
    if (record) {
      record.state = 'progressing';
      this.emitChange();
    }
    return true;
  }

  cancel(id: string): boolean {
    const handle = this.handles.get(id);
    if (!handle) return false;
    handle.cancel();
    return true;
  }

  async open(id: string): Promise<boolean> {
    const record = this.items.get(id);
    if (!record || record.state !== 'completed' || !record.savePath) return false;
    const errorMsg = await shell.openPath(record.savePath);
    return errorMsg === '';
  }

  showInFolder(id: string): boolean {
    const record = this.items.get(id);
    if (!record || !record.savePath) return false;
    shell.showItemInFolder(record.savePath);
    return true;
  }

  clearCompleted(): void {
    for (const [id, item] of this.items.entries()) {
      if (item.state !== 'progressing' && item.state !== 'paused') {
        this.items.delete(id);
      }
    }
    this.emitChange();
  }
}
