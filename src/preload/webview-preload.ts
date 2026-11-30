import { webFrame } from 'electron';

/**
 * Hardened, zero-privilege preload for untrusted web content views (`WebContentsView`).
 *
 * Security guarantees:
 * - Exposes ZERO Node.js or Electron APIs (`ipcRenderer`, `process`, `Buffer`, `window.aether` are never exposed).
 * - Injects lightweight anti-fingerprinting protections into the page's main JS world
 *   ONLY when anti-fingerprinting is enabled (`--aether-anti-fingerprint=0` disables it).
 */

function isAntiFingerprintEnabled(): boolean {
  try {
    const argv = typeof process !== 'undefined' && Array.isArray(process.argv) ? process.argv : [];
    if (argv.includes('--aether-anti-fingerprint=0')) {
      return false;
    }
    return true;
  } catch {
    return true;
  }
}

function buildAntiFingerprintScript(seed: number): string {
  return `(() => {
    'use strict';
    if (window.__aetherAntiFpApplied) return;
    Object.defineProperty(window, '__aetherAntiFpApplied', {
      value: true,
      enumerable: false,
      configurable: false,
      writable: false,
    });

    // Deterministic per-session PRNG (Mulberry32)
    let state = ${seed >>> 0};
    const nextRand = () => {
      state = (state + 0x6D2B79F5) >>> 0;
      let t = Math.imul(state ^ (state >>> 15), 1 | state);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };

    const defineSafeGetter = (obj, prop, getter) => {
      try {
        Object.defineProperty(obj, prop, {
          get: getter,
          enumerable: true,
          configurable: true,
        });
      } catch {
        // Ignore non-configurable properties
      }
    };

    // 1. Global Privacy Control (GPC)
    try {
      defineSafeGetter(Navigator.prototype, 'globalPrivacyControl', () => true);
    } catch {}

    // 2. Hardware concurrency & deviceMemory capping
    try {
      const origCores = navigator.hardwareConcurrency || 4;
      const cappedCores = Math.min(origCores, 4);
      defineSafeGetter(Navigator.prototype, 'hardwareConcurrency', () => cappedCores);
    } catch {}

    try {
      const origMem = navigator.deviceMemory || 8;
      const cappedMem = Math.min(origMem, 8);
      defineSafeGetter(Navigator.prototype, 'deviceMemory', () => cappedMem);
    } catch {}

    // 3. Subtle Canvas 2D pixel noise (+/- 1 LSB RGB)
    try {
      const noiseDelta = () => (nextRand() < 0.5 ? -1 : 1);
      const perturbImageData = (imageData) => {
        const data = imageData && imageData.data;
        if (!data || data.length < 4) return imageData;
        // Perturb a deterministic sparse subset of pixels to defeat hashing without visible artifacts
        const stride = Math.max(4, Math.floor(data.length / 64) & ~3);
        for (let i = 0; i < data.length; i += stride) {
          const channel = i + (Math.floor(nextRand() * 3));
          if (channel < data.length) {
            const val = data[channel];
            data[channel] = val === 0 ? 1 : val === 255 ? 254 : val + noiseDelta();
          }
        }
        return imageData;
      };

      const origGetImageData = CanvasRenderingContext2D.prototype.getImageData;
      CanvasRenderingContext2D.prototype.getImageData = function getImageData(...args) {
        const result = origGetImageData.apply(this, args);
        try {
          return perturbImageData(result);
        } catch {
          return result;
        }
      };

      const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      HTMLCanvasElement.prototype.toDataURL = function toDataURL(...args) {
        try {
          const ctx = this.getContext && this.getContext('2d');
          if (ctx && this.width > 0 && this.height > 0 && this.width * this.height <= 262144) {
            const img = origGetImageData.call(ctx, 0, 0, this.width, this.height);
            perturbImageData(img);
            ctx.putImageData(img, 0, 0);
          }
        } catch {
          // Cross-origin tainted canvas or non-2d context
        }
        return origToDataURL.apply(this, args);
      };
    } catch {}

    // 4. WebGL Vendor & Renderer spoofing
    try {
      const UNMASKED_VENDOR_WEBGL = 0x9245;
      const UNMASKED_RENDERER_WEBGL = 0x9246;
      const patchWebGL = (proto) => {
        if (!proto || !proto.getParameter) return;
        const origGetParam = proto.getParameter;
        proto.getParameter = function getParameter(param) {
          if (param === UNMASKED_VENDOR_WEBGL) return 'Google Inc. (Generic)';
          if (param === UNMASKED_RENDERER_WEBGL) return 'ANGLE (Generic GPU)';
          return origGetParam.apply(this, arguments);
        };
      };
      if (typeof WebGLRenderingContext !== 'undefined') patchWebGL(WebGLRenderingContext.prototype);
      if (typeof WebGL2RenderingContext !== 'undefined') patchWebGL(WebGL2RenderingContext.prototype);
    } catch {}

    // 5. AudioContext fingerprint perturbation
    try {
      if (typeof AudioBuffer !== 'undefined' && AudioBuffer.prototype.getChannelData) {
        const origGetChannelData = AudioBuffer.prototype.getChannelData;
        AudioBuffer.prototype.getChannelData = function getChannelData(channel) {
          const data = origGetChannelData.apply(this, arguments);
          try {
            if (data && data.length > 0 && !data.__aetherPerturbed) {
              const step = Math.max(1, Math.floor(data.length / 32));
              for (let i = 0; i < data.length; i += step) {
                data[i] = data[i] + (nextRand() - 0.5) * 1e-7;
              }
              Object.defineProperty(data, '__aetherPerturbed', { value: true, enumerable: false });
            }
          } catch {}
          return data;
        };
      }
    } catch {}
  })();`;
}

if (isAntiFingerprintEnabled()) {
  try {
    // Generate a random 32-bit per-session seed using Web Crypto if available
    let seed = (Date.now() ^ (Math.floor(Math.random() * 0xffffffff))) >>> 0;
    if (typeof globalThis.crypto !== 'undefined' && typeof globalThis.crypto.getRandomValues === 'function') {
      const buf = new Uint32Array(1);
      globalThis.crypto.getRandomValues(buf);
      seed = buf[0] >>> 0;
    }
    void webFrame.executeJavaScript(buildAntiFingerprintScript(seed), true).catch(() => undefined);
  } catch {
    // Fail safely without impacting page execution
  }
}
