import { logIgnoredError } from './logIgnoredError';

export const CLIPBOARD_TIMEOUT_STORAGE_KEY = 'aether_vault_clipboard_secs';

/** Reads the user-configured vault clipboard auto-clear timeout (clamped to 15–120s, default 30s). */
export function getClipboardTimeoutSecs(): number {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return 30;
    const raw = window.localStorage.getItem(CLIPBOARD_TIMEOUT_STORAGE_KEY);
    const parsed = raw ? Number(raw) : NaN;
    if (Number.isFinite(parsed)) {
      return Math.min(120, Math.max(15, Math.round(parsed)));
    }
  } catch (err) {
    logIgnoredError('clipboard.getTimeoutSecs', err);
  }
  return 30;
}

interface NativeClipboardBridge {
  writeSensitive(text: string): Promise<boolean>;
  clearIfMatches(expected: string): Promise<boolean>;
}

// Per-session ephemeral salt used when digesting DOM-fallback clipboard values so
// plaintext secrets are never retained in module-level JS heap state.
const DIGEST_SALT = new Uint8Array(16);
if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
  crypto.getRandomValues(DIGEST_SALT);
} else {
  for (let i = 0; i < DIGEST_SALT.length; i += 1) {
    DIGEST_SALT[i] = ((Date.now() >>> (i % 4)) ^ (i * 73 + 19)) & 0xff;
  }
}

// Pure synchronous SHA-256 constants so DOM clipboard comparison never retains
// plaintext and never delays timer/focus callbacks on extra WebCrypto microtasks.
const SHA256_K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

function encodeUtf8(text: string): Uint8Array {
  if (typeof TextEncoder !== 'undefined') {
    return new TextEncoder().encode(text);
  }
  const encoded = unescape(encodeURIComponent(text));
  const out = new Uint8Array(encoded.length);
  for (let i = 0; i < encoded.length; i += 1) {
    out[i] = encoded.charCodeAt(i);
  }
  return out;
}

function decodeUtf8(bytes: Uint8Array): string {
  if (typeof TextDecoder !== 'undefined') {
    return new TextDecoder().decode(bytes);
  }
  let raw = '';
  for (let i = 0; i < bytes.length; i += 1) {
    raw += String.fromCharCode(bytes[i] ?? 0);
  }
  return decodeURIComponent(escape(raw));
}

function rotr(value: number, bits: number): number {
  return (value >>> bits) | (value << (32 - bits));
}

function digestClipboardValue(value: string): string {
  const input = encodeUtf8(value);
  const totalLen = DIGEST_SALT.length + input.length;
  const paddedLen = Math.ceil((totalLen + 9) / 64) * 64;
  const buf = new Uint8Array(paddedLen);
  buf.set(DIGEST_SALT, 0);
  buf.set(input, DIGEST_SALT.length);
  input.fill(0);
  buf[totalLen] = 0x80;
  const view = new DataView(buf.buffer);
  const bitLen = totalLen * 8;
  view.setUint32(paddedLen - 8, Math.floor(bitLen / 0x100000000), false);
  view.setUint32(paddedLen - 4, bitLen >>> 0, false);

  let h0 = 0x6a09e667;
  let h1 = 0xbb67ae85;
  let h2 = 0x3c6ef372;
  let h3 = 0xa54ff53a;
  let h4 = 0x510e527f;
  let h5 = 0x9b05688c;
  let h6 = 0x1f83d9ab;
  let h7 = 0x5be0cd19;
  const w = new Uint32Array(64);

  for (let offset = 0; offset < paddedLen; offset += 64) {
    for (let i = 0; i < 16; i += 1) {
      w[i] = view.getUint32(offset + i * 4, false);
    }
    for (let i = 16; i < 64; i += 1) {
      const w15 = w[i - 15] ?? 0;
      const w2 = w[i - 2] ?? 0;
      const s0 = rotr(w15, 7) ^ rotr(w15, 18) ^ (w15 >>> 3);
      const s1 = rotr(w2, 17) ^ rotr(w2, 19) ^ (w2 >>> 10);
      w[i] = ((w[i - 16] ?? 0) + s0 + (w[i - 7] ?? 0) + s1) >>> 0;
    }

    let a = h0;
    let b = h1;
    let c = h2;
    let d = h3;
    let e = h4;
    let f = h5;
    let g = h6;
    let h = h7;

    for (let i = 0; i < 64; i += 1) {
      const s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      const ch = (e & f) ^ (~e & g);
      const temp1 = (h + s1 + ch + (SHA256_K[i] ?? 0) + (w[i] ?? 0)) >>> 0;
      const s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const temp2 = (s0 + maj) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + temp1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (temp1 + temp2) >>> 0;
    }

    h0 = (h0 + a) >>> 0;
    h1 = (h1 + b) >>> 0;
    h2 = (h2 + c) >>> 0;
    h3 = (h3 + d) >>> 0;
    h4 = (h4 + e) >>> 0;
    h5 = (h5 + f) >>> 0;
    h6 = (h6 + g) >>> 0;
    h7 = (h7 + h) >>> 0;
  }

  buf.fill(0);
  w.fill(0);
  return [h0, h1, h2, h3, h4, h5, h6, h7].map((n) => n.toString(16).padStart(8, '0')).join('');
}

interface PendingClipboardEntry {
  digest: string;
  // Masked bytes are retained ONLY while a native Win32 bridge is active (whose IPC
  // `clipboard:clear-if-matches` contract requires the raw value for atomic native match).
  // Both arrays are zeroed immediately upon scrub, flush, cancel, or replacement.
  maskedBytes: Uint8Array | null;
  maskPad: Uint8Array | null;
}

let activeClearTimer: ReturnType<typeof setTimeout> | null = null;
let pendingEntry: PendingClipboardEntry | null = null;
let pendingFocusCleanup: (() => void) | null = null;
let nativeClipboardBridge: NativeClipboardBridge | null = null;

function createPendingEntry(value: string, retainForNativeBridge: boolean): PendingClipboardEntry {
  const digest = digestClipboardValue(value);
  if (!retainForNativeBridge) {
    return { digest, maskedBytes: null, maskPad: null };
  }
  const raw = encodeUtf8(value);
  const pad = new Uint8Array(raw.length);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(pad);
  } else {
    for (let i = 0; i < pad.length; i += 1) {
      pad[i] = ((Date.now() >>> (i % 4)) ^ (i * 97 + 41)) & 0xff;
    }
  }
  const masked = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i += 1) {
    masked[i] = (raw[i] ?? 0) ^ (pad[i] ?? 0);
  }
  raw.fill(0);
  return { digest, maskedBytes: masked, maskPad: pad };
}

function consumePendingEntry(entry: PendingClipboardEntry | null): {
  digest: string;
  nativeValue: string | null;
} | null {
  if (!entry) return null;
  const { digest, maskedBytes, maskPad } = entry;
  let nativeValue: string | null = null;
  if (maskedBytes && maskPad && maskedBytes.length === maskPad.length) {
    const plain = new Uint8Array(maskedBytes.length);
    try {
      for (let i = 0; i < maskedBytes.length; i += 1) {
        plain[i] = (maskedBytes[i] ?? 0) ^ (maskPad[i] ?? 0);
      }
      nativeValue = decodeUtf8(plain);
    } finally {
      plain.fill(0);
    }
  }
  if (maskedBytes) maskedBytes.fill(0);
  if (maskPad) maskPad.fill(0);
  entry.maskedBytes = null;
  entry.maskPad = null;
  entry.digest = '';
  return { digest, nativeValue };
}

function wipePendingEntry(): PendingClipboardEntry | null {
  const current = pendingEntry;
  pendingEntry = null;
  return current;
}

/**
 * Registers (or clears with `null`) the native OS clipboard bridge used for
 * blur-safe sensitive writes (with Windows privacy flags) and atomic match-conditional scrubs.
 */
export function registerNativeClipboardBridge(
  bridge: {
    writeSensitive(text: string): Promise<boolean>;
    clearIfMatches(expected: string): Promise<boolean>;
  } | null
): void {
  nativeClipboardBridge = bridge;
  if (!bridge && pendingEntry) {
    if (pendingEntry.maskedBytes) pendingEntry.maskedBytes.fill(0);
    if (pendingEntry.maskPad) pendingEntry.maskPad.fill(0);
    pendingEntry.maskedBytes = null;
    pendingEntry.maskPad = null;
  }
}

function clearPendingFocusListener(): void {
  if (pendingFocusCleanup) {
    pendingFocusCleanup();
    pendingFocusCleanup = null;
  }
}

async function scrubClipboardByDigest(
  expectedDigest: string,
  expectedForNative: string | null
): Promise<void> {
  if (nativeClipboardBridge && expectedForNative !== null) {
    try {
      await nativeClipboardBridge.clearIfMatches(expectedForNative);
    } catch (err) {
      logIgnoredError('clipboard.nativeClearIfMatches', err);
    }
    return;
  }
  if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
    return;
  }
  try {
    if (typeof navigator.clipboard.readText !== 'function') {
      return;
    }
    const current = await navigator.clipboard.readText();
    if (digestClipboardValue(current) !== expectedDigest) {
      return;
    }
    await navigator.clipboard.writeText('');
  } catch (err) {
    logIgnoredError('clipboard.domScrub', err);
  }
}

export async function scrubClipboardIfUnchanged(expected: string): Promise<void> {
  if (nativeClipboardBridge) {
    try {
      await nativeClipboardBridge.clearIfMatches(expected);
    } catch (err) {
      logIgnoredError('clipboard.scrubNative', err);
    }
    return;
  }
  await scrubClipboardByDigest(digestClipboardValue(expected), null);
}

/**
 * Immediately cancels any pending auto-clear timer and scrubs the clipboard if it
 * still contains the pending sensitive value (e.g., when the Password Vault locks).
 */
export async function flushClipboardAutoClear(): Promise<void> {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  clearPendingFocusListener();
  const consumed = consumePendingEntry(wipePendingEntry());
  if (!consumed) return;
  try {
    await scrubClipboardByDigest(consumed.digest, consumed.nativeValue);
  } finally {
    consumed.digest = '';
    consumed.nativeValue = null;
  }
}

/**
 * Schedules clearing the clipboard after `delayMs` (default 30s) ONLY if the clipboard
 * still contains `value`. When a native clipboard bridge is registered, scrubs directly
 * via Win32 even while the window is blurred; otherwise defers DOM clipboard scrub until
 * focus using a salted SHA-256 digest (no plaintext retained in JS heap).
 */
export function scheduleClipboardAutoClear(value: string, delayMs = 30_000): void {
  if (activeClearTimer !== null) {
    clearTimeout(activeClearTimer);
    activeClearTimer = null;
  }
  clearPendingFocusListener();
  consumePendingEntry(wipePendingEntry());

  if (!value || delayMs <= 0) {
    return;
  }

  pendingEntry = createPendingEntry(value, Boolean(nativeClipboardBridge));

  activeClearTimer = setTimeout(() => {
    activeClearTimer = null;
    const consumed = consumePendingEntry(wipePendingEntry());
    if (!consumed) {
      return;
    }
    if (nativeClipboardBridge && consumed.nativeValue !== null) {
      const target = consumed.nativeValue;
      consumed.nativeValue = null;
      void scrubClipboardByDigest(consumed.digest, target);
      return;
    }
    if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
      consumed.digest = '';
      consumed.nativeValue = null;
      return;
    }
    if (
      typeof document !== 'undefined' &&
      typeof document.hasFocus === 'function' &&
      !document.hasFocus()
    ) {
      // Do not attempt DOM clipboard read/write while blurred (avoids phantom NotAllowedError);
      // retain only the salted SHA-256 digest and scrub once the window regains focus.
      const deferredDigest = consumed.digest;
      consumed.nativeValue = null;
      if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
        const onFocus = () => {
          clearPendingFocusListener();
          if (typeof document.hasFocus !== 'function' || document.hasFocus()) {
            void scrubClipboardByDigest(deferredDigest, null);
          }
        };
        window.addEventListener('focus', onFocus, { once: true });
        pendingFocusCleanup = () => {
          window.removeEventListener('focus', onFocus);
        };
      }
      return;
    }

    const digest = consumed.digest;
    consumed.digest = '';
    consumed.nativeValue = null;
    void scrubClipboardByDigest(digest, null);
  }, delayMs);
}

/**
 * Copies `value` to clipboard and schedules auto-clear after `delayMs`.
 * Prioritizes the native Win32 clipboard bridge (privacy flags + blur-safe scrub).
 * When a native bridge is registered (desktop host), fails closed if `writeSensitive`
 * returns `false` or throws so Win32 clipboard exclusion flags are never bypassed.
 * Falls back to `navigator.clipboard.writeText` only in non-native web preview hosts.
 */
export async function clipboardAutoClear(value: string, delayMs = 30_000): Promise<boolean> {
  if (nativeClipboardBridge) {
    try {
      const ok = await nativeClipboardBridge.writeSensitive(value);
      if (ok) {
        scheduleClipboardAutoClear(value, delayMs);
        return true;
      }
      return false;
    } catch (err) {
      logIgnoredError('clipboard.nativeWriteSensitive', err);
      return false;
    }
  }
  if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
    return false;
  }
  try {
    await navigator.clipboard.writeText(value);
    scheduleClipboardAutoClear(value, delayMs);
    return true;
  } catch (err) {
    logIgnoredError('clipboard.domWriteText', err);
    return false;
  }
}
