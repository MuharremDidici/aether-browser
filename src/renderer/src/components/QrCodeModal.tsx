import React, { useMemo, useRef } from 'react';
import { Copy, QrCode, X } from 'lucide-react';
import { useOverlay, useTabsCore, useToast } from '../store/useBrowserStore';
import { aetherExtras } from '../services/aetherClient';
import { useI18n } from '../i18n';
import { useFocusTrap } from '../hooks/useFocusTrap';

/**
 * Pure-TypeScript ISO/IEC 18004 QR Code (ECC Level L, Byte mode, Versions 1..6)
 * Generates real, phone-scannable QR matrices with zero external dependencies or network calls.
 */
const QR_VERSIONS = [
  { v: 1, size: 21, dataBytes: 19, ecBytes: 7, align: [] as number[] },
  { v: 2, size: 25, dataBytes: 34, ecBytes: 10, align: [6, 18] },
  { v: 3, size: 29, dataBytes: 55, ecBytes: 15, align: [6, 22] },
  { v: 4, size: 33, dataBytes: 80, ecBytes: 20, align: [6, 26] },
  { v: 5, size: 37, dataBytes: 108, ecBytes: 26, align: [6, 30] },
  { v: 6, size: 41, dataBytes: 136, ecBytes: 18, blocks: 2, align: [6, 34] },
];

const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) GF_EXP[i] = GF_EXP[i - 255];
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGenerator(degree: number): Uint8Array {
  let poly: Uint8Array = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i];
    for (let j = 0; j < poly.length; j++) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function rsRemainder(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGenerator(ecCount);
  const rem = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j++) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function generateQrMatrix(text: string): boolean[][] {
  const rawBytes = new TextEncoder().encode(text.slice(0, 130));
  const spec =
    QR_VERSIONS.find((s) => rawBytes.length + 2 <= s.dataBytes) ??
    QR_VERSIONS[QR_VERSIONS.length - 1];
  const payload = rawBytes.slice(0, spec.dataBytes - 2);

  // Encode Byte-mode bitstream: [0100][8-bit len][bytes][0000 terminator][pad]
  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i--) bits.push((val >> i) & 1);
  };
  pushBits(0b0100, 4);
  pushBits(payload.length, 8);
  for (const b of payload) pushBits(b, 8);
  for (let i = 0; i < 4 && bits.length < spec.dataBytes * 8; i++) bits.push(0);
  while (bits.length % 8 !== 0) bits.push(0);

  const dataCw = new Uint8Array(spec.dataBytes);
  let byteIdx = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let val = 0;
    for (let j = 0; j < 8; j++) val = (val << 1) | bits[i + j];
    dataCw[byteIdx++] = val;
  }
  const pads = [0xec, 0x11];
  let p = 0;
  while (byteIdx < spec.dataBytes) {
    dataCw[byteIdx++] = pads[p++ & 1];
  }

  // Reed-Solomon interleaving (1 block for v1..v5, 2 blocks for v6)
  const blocks = spec.blocks ?? 1;
  const blockLen = spec.dataBytes / blocks;
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  for (let b = 0; b < blocks; b++) {
    const slice = dataCw.slice(b * blockLen, (b + 1) * blockLen);
    dataBlocks.push(slice);
    ecBlocks.push(rsRemainder(slice, spec.ecBytes));
  }
  const finalBytes: number[] = [];
  for (let i = 0; i < blockLen; i++) {
    for (let b = 0; b < blocks; b++) finalBytes.push(dataBlocks[b][i]);
  }
  for (let i = 0; i < spec.ecBytes; i++) {
    for (let b = 0; b < blocks; b++) finalBytes.push(ecBlocks[b][i]);
  }

  const n = spec.size;
  const grid: boolean[][] = Array.from({ length: n }, () => Array(n).fill(false));
  const reserved: boolean[][] = Array.from({ length: n }, () => Array(n).fill(false));

  const setModule = (r: number, c: number, dark: boolean) => {
    if (r >= 0 && r < n && c >= 0 && c < n) {
      grid[r][c] = dark;
      reserved[r][c] = true;
    }
  };

  const placeFinder = (r0: number, c0: number) => {
    for (let r = -1; r <= 7; r++) {
      for (let c = -1; c <= 7; c++) {
        const dark =
          r >= 0 &&
          r <= 6 &&
          c >= 0 &&
          c <= 6 &&
          (r === 0 || r === 6 || c === 0 || c === 6 || (r >= 2 && r <= 4 && c >= 2 && c <= 4));
        setModule(r0 + r, c0 + c, dark);
      }
    }
  };

  placeFinder(0, 0);
  placeFinder(0, n - 7);
  placeFinder(n - 7, 0);

  // Timing patterns
  for (let i = 8; i < n - 8; i++) {
    setModule(6, i, i % 2 === 0);
    setModule(i, 6, i % 2 === 0);
  }

  // Alignment pattern
  if (spec.align.length >= 2) {
    const pos = spec.align[1];
    for (let r = -2; r <= 2; r++) {
      for (let c = -2; c <= 2; c++) {
        const dark = Math.max(Math.abs(r), Math.abs(c)) !== 1;
        setModule(pos + r, pos + c, dark);
      }
    }
  }

  // Reserve format info strips + dark module
  for (let i = 0; i < 9; i++) {
    if (!reserved[8][i]) reserved[8][i] = true;
    if (!reserved[i][8]) reserved[i][8] = true;
  }
  for (let i = n - 8; i < n; i++) {
    reserved[8][i] = true;
    reserved[i][8] = true;
  }
  setModule(n - 8, 8, true);

  // Place data bits in zigzag + apply Mask 0 ((r + c) % 2 === 0)
  const bitStream: number[] = [];
  for (const byte of finalBytes) {
    for (let i = 7; i >= 0; i--) bitStream.push((byte >> i) & 1);
  }
  let bitIdx = 0;
  let upward = true;
  for (let col = n - 1; col > 0; col -= 2) {
    if (col === 6) col--;
    for (let step = 0; step < n; step++) {
      const r = upward ? n - 1 - step : step;
      for (const dc of [0, -1]) {
        const c = col + dc;
        if (!reserved[r][c]) {
          const bit = bitIdx < bitStream.length ? bitStream[bitIdx++] === 1 : false;
          grid[r][c] = (r + c) % 2 === 0 ? !bit : bit;
        }
      }
    }
    upward = !upward;
  }

  // Format bits for ECC Level L (01) + Mask 0 (000) -> 0x77C4 (15 bits)
  const fmt = 0x77c4;
  const fbit = (i: number) => ((fmt >> (14 - i)) & 1) === 1;
  const coords1: [number, number][] = [
    [8, 0], [8, 1], [8, 2], [8, 3], [8, 4], [8, 5], [8, 7], [8, 8],
    [7, 8], [5, 8], [4, 8], [3, 8], [2, 8], [1, 8], [0, 8],
  ];
  const coords2: [number, number][] = [
    [n - 1, 8], [n - 2, 8], [n - 3, 8], [n - 4, 8], [n - 5, 8], [n - 6, 8], [n - 7, 8],
    [8, n - 8], [8, n - 7], [8, n - 6], [8, n - 5], [8, n - 4], [8, n - 3], [8, n - 2], [8, n - 1],
  ];
  for (let i = 0; i < 15; i++) {
    const val = fbit(i);
    grid[coords1[i][0]][coords1[i][1]] = val;
    grid[coords2[i][0]][coords2[i][1]] = val;
  }

  return grid;
}

export const QrCodeModal: React.FC = () => {
  const { activeTab, activeTabId } = useTabsCore();
  const { qrModalOpen, setQrModalOpen } = useOverlay();
  const { showToast } = useToast();
  const { t } = useI18n();
  const dialogRef = useRef<HTMLDivElement>(null);

  useFocusTrap(qrModalOpen, dialogRef, {
    onEscape: () => setQrModalOpen(false),
  });

  const url = activeTab?.url ?? 'https://aether.browser';
  const matrix = useMemo(() => (qrModalOpen ? generateQrMatrix(url) : []), [qrModalOpen, url]);

  if (!qrModalOpen) return null;

  const size = matrix.length;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center"
      onClick={() => setQrModalOpen(false)}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={t('qr.title')}
        data-aether-cutout="true"
        data-cutout-interactive="true"
        className="surface-popover w-full max-w-xs mx-4 rounded-2xl bg-chrome-surface border border-chrome p-5 space-y-4 text-center"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <QrCode className="w-4 h-4 text-accent" />
            <span className="text-[14px] font-semibold">{t('qr.title')}</span>
          </div>
          <button
            type="button"
            aria-label={t('common.close')}
            onClick={() => setQrModalOpen(false)}
            className="btn-ghost w-7 h-7"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>

        <div className="inline-block p-3 rounded-2xl bg-white shadow-sm">
          <svg
            width={200}
            height={200}
            viewBox={`-2 -2 ${size + 4} ${size + 4}`}
            shapeRendering="crispEdges"
          >
            <rect x={-2} y={-2} width={size + 4} height={size + 4} fill="#ffffff" />
            {matrix.map((row, r) =>
              row.map((dark, c) =>
                dark ? <rect key={`${r}-${c}`} x={c} y={r} width={1} height={1} fill="#090a0f" /> : null
              )
            )}
          </svg>
        </div>

        <div className="space-y-1">
          <div className="text-[12px] text-chrome-muted">{t('qr.subtitle')}</div>
          <div className="text-[11px] font-mono text-chrome truncate px-2 py-1 rounded-lg bg-chrome-bg border border-chrome">
            {url}
          </div>
        </div>

        <button
          type="button"
          onClick={async () => {
            if (activeTabId) {
              await aetherExtras.copyCleanUrl(activeTabId, url);
              showToast(t('qr.copiedClean'), 'success');
            }
          }}
          className="w-full flex items-center justify-center gap-1.5 py-2 rounded-xl bg-accent text-[var(--aether-accent-fg)] text-[12px] font-semibold hover:opacity-90"
        >
          <Copy className="w-3.5 h-3.5" />
          {t('qr.copyClean')}
        </button>
      </div>
    </div>
  );
};
