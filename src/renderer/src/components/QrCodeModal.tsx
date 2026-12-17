import React, { useMemo, useRef } from 'react';
import { AlertTriangle, Copy, Download, Info, QrCode } from 'lucide-react';
import { useApi, useOverlayCore, useTabsCore, useToast } from '../store/useBrowserStore';
import { useI18n } from '../i18n';
import { isInternalUrl } from '../utils/format';
import { ModalShell } from './ModalShell';

interface QrBlockSpec {
  count: number;
  dataBytes: number;
}

interface QrVersionSpec {
  v: number;
  size: number;
  totalDataBytes: number;
  ecBytesPerBlock: number;
  groups: QrBlockSpec[];
  align: number[];
  versionBits?: number;
}

/**
 * Pure-TypeScript ISO/IEC 18004 QR Code (ECC Level L, Byte mode, Versions 1..10)
 * Generates real, phone-scannable QR matrices with zero external dependencies or network calls.
 */
const QR_VERSIONS: readonly QrVersionSpec[] = [
  { v: 1, size: 21, totalDataBytes: 19, ecBytesPerBlock: 7, groups: [{ count: 1, dataBytes: 19 }], align: [] },
  { v: 2, size: 25, totalDataBytes: 34, ecBytesPerBlock: 10, groups: [{ count: 1, dataBytes: 34 }], align: [6, 18] },
  { v: 3, size: 29, totalDataBytes: 55, ecBytesPerBlock: 15, groups: [{ count: 1, dataBytes: 55 }], align: [6, 22] },
  { v: 4, size: 33, totalDataBytes: 80, ecBytesPerBlock: 20, groups: [{ count: 1, dataBytes: 80 }], align: [6, 26] },
  { v: 5, size: 37, totalDataBytes: 108, ecBytesPerBlock: 26, groups: [{ count: 1, dataBytes: 108 }], align: [6, 30] },
  { v: 6, size: 41, totalDataBytes: 136, ecBytesPerBlock: 18, groups: [{ count: 2, dataBytes: 68 }], align: [6, 34] },
  { v: 7, size: 45, totalDataBytes: 156, ecBytesPerBlock: 20, groups: [{ count: 2, dataBytes: 78 }], align: [6, 22, 38], versionBits: 0x07c94 },
  { v: 8, size: 49, totalDataBytes: 194, ecBytesPerBlock: 24, groups: [{ count: 2, dataBytes: 97 }], align: [6, 24, 42], versionBits: 0x085bc },
  { v: 9, size: 53, totalDataBytes: 232, ecBytesPerBlock: 30, groups: [{ count: 2, dataBytes: 116 }], align: [6, 26, 46], versionBits: 0x09a99 },
  {
    v: 10,
    size: 57,
    totalDataBytes: 274,
    ecBytesPerBlock: 18,
    groups: [
      { count: 2, dataBytes: 68 },
      { count: 2, dataBytes: 69 },
    ],
    align: [6, 28, 50],
    versionBits: 0x0a4d3,
  },
];

// Version 10 Byte mode max capacity: (274 * 8 - 4 (mode) - 16 (len)) / 8 = 271 bytes
const MAX_QR_PAYLOAD_BYTES = 271;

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
  for (let i = 255; i < 512; i++) {
    GF_EXP[i] = GF_EXP[i - 255] ?? 0;
  }
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  const logA = GF_LOG[a] ?? 0;
  const logB = GF_LOG[b] ?? 0;
  return GF_EXP[logA + logB] ?? 0;
}

function rsGenerator(degree: number): Uint8Array {
  let poly: Uint8Array = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i] ?? 1;
    for (let j = 0; j < poly.length; j++) {
      const p = poly[j] ?? 0;
      next[j] = (next[j] ?? 0) ^ p;
      next[j + 1] = (next[j + 1] ?? 0) ^ gfMul(p, factor);
    }
    poly = next;
  }
  return poly;
}

function rsRemainder(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGenerator(ecCount);
  const rem = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i++) {
    const factor = (data[i] ?? 0) ^ (rem[0] ?? 0);
    rem.copyWithin(0, 1);
    rem[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j++) {
        rem[j] = (rem[j] ?? 0) ^ gfMul(gen[j + 1] ?? 0, factor);
      }
    }
  }
  return rem;
}

function getMaxBytesForSpec(spec: QrVersionSpec): number {
  const headerBits = spec.v >= 10 ? 4 + 16 : 4 + 8;
  return Math.floor((spec.totalDataBytes * 8 - headerBits) / 8);
}

function generateQrMatrix(text: string): { matrix: boolean[][]; exceeded: boolean } {
  const rawBytes = new TextEncoder().encode(text);
  if (rawBytes.length > MAX_QR_PAYLOAD_BYTES) {
    return { matrix: [], exceeded: true };
  }

  const spec =
    QR_VERSIONS.find((s) => rawBytes.length <= getMaxBytesForSpec(s)) ??
    QR_VERSIONS[QR_VERSIONS.length - 1]!;
  const payload = rawBytes;
  const lenFieldBits = spec.v >= 10 ? 16 : 8;

  // Encode Byte-mode bitstream: [0100][8/16-bit len][bytes][0000 terminator][pad]
  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i--) bits.push((val >> i) & 1);
  };
  pushBits(0b0100, 4);
  pushBits(payload.length, lenFieldBits);
  for (const b of payload) pushBits(b, 8);
  for (let i = 0; i < 4 && bits.length < spec.totalDataBytes * 8; i++) bits.push(0);
  while (bits.length % 8 !== 0) bits.push(0);

  const dataCw = new Uint8Array(spec.totalDataBytes);
  let byteIdx = 0;
  for (let i = 0; i < bits.length; i += 8) {
    let val = 0;
    for (let j = 0; j < 8; j++) val = (val << 1) | (bits[i + j] ?? 0);
    dataCw[byteIdx++] = val;
  }
  const pads = [0xec, 0x11];
  let p = 0;
  while (byteIdx < spec.totalDataBytes) {
    dataCw[byteIdx++] = pads[p++ & 1] ?? 0xec;
  }

  // Reed-Solomon interleaving across block groups
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  let maxBlockDataLen = 0;
  for (const grp of spec.groups) {
    for (let k = 0; k < grp.count; k++) {
      const slice = dataCw.slice(offset, offset + grp.dataBytes);
      offset += grp.dataBytes;
      maxBlockDataLen = Math.max(maxBlockDataLen, slice.length);
      dataBlocks.push(slice);
      ecBlocks.push(rsRemainder(slice, spec.ecBytesPerBlock));
    }
  }

  const finalBytes: number[] = [];
  for (let i = 0; i < maxBlockDataLen; i++) {
    for (const blk of dataBlocks) {
      if (i < blk.length) finalBytes.push(blk[i] ?? 0);
    }
  }
  for (let i = 0; i < spec.ecBytesPerBlock; i++) {
    for (const ec of ecBlocks) {
      if (i < ec.length) finalBytes.push(ec[i] ?? 0);
    }
  }

  const n = spec.size;
  const grid: boolean[][] = Array.from({ length: n }, () => Array<boolean>(n).fill(false));
  const reserved: boolean[][] = Array.from({ length: n }, () => Array<boolean>(n).fill(false));

  const setModule = (r: number, c: number, dark: boolean) => {
    const row = grid[r];
    const resRow = reserved[r];
    if (row && resRow && c >= 0 && c < n) {
      row[c] = dark;
      resRow[c] = true;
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

  // Alignment patterns (skip corners overlapping finder patterns)
  if (spec.align.length >= 2) {
    const first = spec.align[0] ?? 6;
    const last = spec.align[spec.align.length - 1] ?? first;
    for (const ar of spec.align) {
      for (const ac of spec.align) {
        const overlapsTopLeft = ar === first && ac === first;
        const overlapsTopRight = ar === first && ac === last;
        const overlapsBottomLeft = ar === last && ac === first;
        if (overlapsTopLeft || overlapsTopRight || overlapsBottomLeft) continue;
        for (let r = -2; r <= 2; r++) {
          for (let c = -2; c <= 2; c++) {
            const dark = Math.max(Math.abs(r), Math.abs(c)) !== 1;
            setModule(ar + r, ac + c, dark);
          }
        }
      }
    }
  }

  // Reserve format info strips + dark module
  for (let i = 0; i < 9; i++) {
    const resRow8 = reserved[8];
    const resRowI = reserved[i];
    if (resRow8 && !resRow8[i]) resRow8[i] = true;
    if (resRowI && !resRowI[8]) resRowI[8] = true;
  }
  for (let i = n - 8; i < n; i++) {
    const resRow8 = reserved[8];
    const resRowI = reserved[i];
    if (resRow8) resRow8[i] = true;
    if (resRowI) resRowI[8] = true;
  }
  setModule(n - 8, 8, true);

  // Version Information (required for QR Versions >= 7)
  if (spec.versionBits !== undefined) {
    const vb = spec.versionBits;
    for (let i = 0; i < 18; i++) {
      const bit = ((vb >> i) & 1) === 1;
      const a = Math.floor(i / 3);
      const b = n - 11 + (i % 3);
      setModule(a, b, bit);
      setModule(b, a, bit);
    }
  }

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
      const row = grid[r];
      const resRow = reserved[r];
      if (!row || !resRow) continue;
      for (const dc of [0, -1]) {
        const c = col + dc;
        if (c >= 0 && c < n && !resRow[c]) {
          const bit = bitIdx < bitStream.length ? (bitStream[bitIdx++] ?? 0) === 1 : false;
          row[c] = (r + c) % 2 === 0 ? !bit : bit;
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
    const p1 = coords1[i];
    const p2 = coords2[i];
    if (p1) {
      const row1 = grid[p1[0]];
      if (row1) row1[p1[1]] = val;
    }
    if (p2) {
      const row2 = grid[p2[0]];
      if (row2) row2[p2[1]] = val;
    }
  }

  return { matrix: grid, exceeded: false };
}

export const QrCodeModal: React.FC = () => {
  const api = useApi();
  const { activeTab, activeTabId } = useTabsCore();
  const { qrModalOpen, setQrModalOpen } = useOverlayCore();
  const { showToast } = useToast();
  const { t } = useI18n();
  const svgRef = useRef<SVGSVGElement>(null);

  const isInternal = !activeTab || isInternalUrl(activeTab.url);
  const url = !isInternal && activeTab?.url ? activeTab.url : '';

  const { matrix, exceeded } = useMemo(() => {
    if (!qrModalOpen || !url) return { matrix: [] as boolean[][], exceeded: false };
    return generateQrMatrix(url);
  }, [qrModalOpen, url]);

  const qrPathD = useMemo(() => {
    if (matrix.length === 0) return '';
    const segments: string[] = [];
    for (let r = 0; r < matrix.length; r++) {
      const row = matrix[r];
      if (!row) continue;
      for (let c = 0; c < row.length; c++) {
        if (row[c]) {
          segments.push(`M${c} ${r}h1v1h-1z`);
        }
      }
    }
    return segments.join('');
  }, [matrix]);

  if (!qrModalOpen) return null;

  const size = matrix.length;

  const handleCopyCleanUrl = async () => {
    if (!url) return;
    try {
      if (activeTabId) {
        await api.tabs.copyCleanUrl(activeTabId, url);
      } else if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(url);
      }
      showToast(t('qr.copiedClean'), 'success');
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDownloadSvg = () => {
    const svg = svgRef.current;
    if (!svg) return;
    try {
      const serializer = new XMLSerializer();
      const source = serializer.serializeToString(svg);
      const blob = new Blob([source], { type: 'image/svg+xml;charset=utf-8' });
      const blobUrl = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = blobUrl;
      a.download = `aether-qr-${Date.now()}.svg`;
      a.click();
      window.setTimeout(() => URL.revokeObjectURL(blobUrl), 1000);
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  const handleDownloadPng = () => {
    if (matrix.length === 0) return;
    try {
      const quiet = 4;
      const scale = 8;
      const total = (size + quiet * 2) * scale;
      const canvas = document.createElement('canvas');
      canvas.width = total;
      canvas.height = total;
      const ctx = canvas.getContext('2d');
      if (!ctx) return;
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, total, total);
      ctx.fillStyle = '#090a0f';
      matrix.forEach((row, r) => {
        row.forEach((dark, c) => {
          if (dark) {
            ctx.fillRect((c + quiet) * scale, (r + quiet) * scale, scale, scale);
          }
        });
      });
      const dataUrl = canvas.toDataURL('image/png');
      const a = document.createElement('a');
      a.href = dataUrl;
      a.download = `aether-qr-${Date.now()}.png`;
      a.click();
    } catch {
      showToast(t('common.actionFailed'), 'error');
    }
  };

  return (
    <ModalShell
      isOpen={qrModalOpen}
      onClose={() => setQrModalOpen(false)}
      ariaLabel={t('qr.title')}
      maxWidthClassName="max-w-xs"
      scrim
      closeLabel={t('common.close')}
      icon={<QrCode className="w-4 h-4 text-[var(--aether-tonal-teal)]" />}
      title={t('qr.title')}
    >
      <div className="p-5 space-y-4 text-center">
        {isInternal || !url ? (
          <div className="py-6 px-3 rounded-[14px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)] space-y-2 text-center">
            <Info className="w-6 h-6 text-[var(--aether-tonal-teal)] mx-auto" />
            <div className="text-[12.5px] font-semibold text-chrome">{t('siteInfo.internal')}</div>
            <p className="text-[11.5px] text-chrome-muted">{t('reader.webOnly')}</p>
          </div>
        ) : exceeded ? (
          <div className="space-y-3">
            <div className="py-4 px-3 rounded-[14px] bg-[var(--aether-warning-bg)] border border-[var(--aether-warning-border)] space-y-2 text-left text-[var(--aether-warning-fg)]">
              <div className="flex items-start gap-2 text-[12px] font-semibold">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <span>{t('qr.capacityExceeded', { max: MAX_QR_PAYLOAD_BYTES })}</span>
              </div>
              <p className="text-[11px] opacity-90 pl-6">{t('qr.capacityWarning')}</p>
            </div>
            <div className="text-[11px] font-mono text-chrome truncate px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
              {url}
            </div>
            <button
              type="button"
              onClick={() => void handleCopyCleanUrl()}
              className="w-full flex items-center justify-center gap-1.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
            >
              <Copy className="w-3.5 h-3.5" />
              {t('qr.copyClean')}
            </button>
          </div>
        ) : (
          <>
            <div className="inline-block p-3 rounded-[16px] bg-white shadow-[var(--aether-shadow-rest)]">
              <svg
                ref={svgRef}
                role="img"
                aria-label={t('qr.title')}
                xmlns="http://www.w3.org/2000/svg"
                width={200}
                height={200}
                viewBox={`-4 -4 ${size + 8} ${size + 8}`}
                shapeRendering="crispEdges"
              >
                <rect x={-4} y={-4} width={size + 8} height={size + 8} fill="#ffffff" />
                <path d={qrPathD} fill="#090a0f" />
              </svg>
            </div>

            <div className="space-y-1.5">
              <div className="text-[12px] text-chrome-muted">{t('qr.subtitle')}</div>
              <div className="text-[11px] font-mono text-chrome truncate px-2.5 py-1.5 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] shadow-[var(--aether-shadow-rest)]">
                {url}
              </div>
            </div>

            <div className="space-y-2">
              <button
                type="button"
                onClick={() => void handleCopyCleanUrl()}
                className="w-full flex items-center justify-center gap-1.5 py-2.5 rounded-[12px] bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 transition-opacity"
              >
                <Copy className="w-3.5 h-3.5" />
                {t('qr.copyClean')}
              </button>

              <div className="grid grid-cols-2 gap-2">
                <button
                  type="button"
                  onClick={handleDownloadPng}
                  className="flex items-center justify-center gap-1.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11.5px] font-medium text-chrome transition-colors"
                >
                  <Download className="w-3.5 h-3.5" />
                  PNG
                </button>
                <button
                  type="button"
                  onClick={handleDownloadSvg}
                  className="flex items-center justify-center gap-1.5 py-2 rounded-[12px] bg-[var(--aether-tonal-tile,var(--aether-tonal-surface-lowest))] hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[11.5px] font-medium text-chrome transition-colors"
                >
                  <Download className="w-3.5 h-3.5" />
                  SVG
                </button>
              </div>
            </div>
          </>
        )}
      </div>
    </ModalShell>
  );
};
