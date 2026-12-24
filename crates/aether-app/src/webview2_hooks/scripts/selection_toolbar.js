(() => {
  if (window !== window.top) return;
  const TOKEN_JSON = "__AETHER_TOKEN_JSON__";
  const OUT_TOKEN_JSON = "__AETHER_OUT_TOKEN_JSON__";
  let selectionLabels = __AETHER_SELECTION_LABELS_JSON__;
  let uiDir = "__AETHER_UI_DIR__";
  let uiLocale = "__AETHER_UI_LOCALE__";

  const wvBridge = window.chrome && window.chrome.webview ? window.chrome.webview : null;
  const postMsg = wvBridge && wvBridge.postMessage
    ? wvBridge.postMessage.bind(wvBridge)
    : null;
  const jsonStringify = JSON.stringify;
  const jsonParse = JSON.parse;
  const objCreate = Object.create;
  const objectKeys = Object.keys;
  const strFn = String;
  const strSlice = String.prototype.slice;
  const mathMax = Math.max;
  const mathMin = Math.min;
  const mathRound = Math.round;
  const mathAbs = Math.abs;
  const dateNow = Date.now;
  const winGetSelection = window.getSelection ? window.getSelection.bind(window) : null;

  let tokenVal = '';
  try {
    tokenVal = jsonParse(TOKEN_JSON);
  } catch (_) {
    tokenVal = '';
  }
  let outTokenVal = '';
  try {
    outTokenVal = jsonParse(OUT_TOKEN_JSON);
  } catch (_) {
    outTokenVal = '';
  }

  const MAX_SELECTION_CHARS = 5000;
  const CJK_RE = /[\u3040-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uAC00-\uD7AF\uF900-\uFAFF]/;
  const URL_RE = /^(https?:\/\/\S+|[a-z0-9-]+(\.[a-z0-9-]+)+(\/\S*)?)$/i;

  const LANGUAGES = [
    ['en', 'English', 0],
    ['tr', 'Türkçe', 0],
    ['de', 'Deutsch', 0],
    ['fr', 'Français', 0],
    ['es', 'Español', 0],
    ['ar', 'العربية', 1],
    ['he', 'עברית', 1],
    ['fa', 'فارسی', 1],
    ['it', 'Italiano', 0],
    ['pt', 'Português', 0],
    ['ru', 'Русский', 0],
    ['uk', 'Українська', 0],
    ['pl', 'Polski', 0],
    ['nl', 'Nederlands', 0],
    ['ja', '日本語', 0],
    ['ko', '한국어', 0],
    ['zh-CN', '中文 (简体)', 0],
    ['zh-TW', '中文 (繁體)', 0],
    ['hi', 'हिन्दी', 0],
    ['bn', 'বাংলা', 0],
    ['ur', 'اردو', 1],
    ['id', 'Bahasa Indonesia', 0],
    ['ms', 'Bahasa Melayu', 0],
    ['vi', 'Tiếng Việt', 0],
    ['th', 'ไทย', 0],
    ['sv', 'Svenska', 0],
    ['da', 'Dansk', 0],
    ['no', 'Norsk', 0],
    ['fi', 'Suomi', 0],
    ['cs', 'Čeština', 0],
    ['sk', 'Slovenčina', 0],
    ['hu', 'Magyar', 0],
    ['ro', 'Română', 0],
    ['bg', 'Български', 0],
    ['el', 'Ελληνικά', 0],
    ['hr', 'Hrvatski', 0],
    ['sr', 'Српски', 0],
    ['sl', 'Slovenščina', 0],
    ['ca', 'Català', 0],
    ['az', 'Azərbaycanca', 0],
    ['ka', 'ქართული', 0],
    ['sw', 'Kiswahili', 0],
  ];

  const langMeta = (code) => {
    if (!code) return null;
    const norm = strFn(code).trim().toLowerCase();
    for (let i = 0; i < LANGUAGES.length; i++) {
      if (LANGUAGES[i][0].toLowerCase() === norm) return LANGUAGES[i];
    }
    const base = norm.split('-')[0];
    if (base === 'iw') return langMeta('he');
    for (let i = 0; i < LANGUAGES.length; i++) {
      if (LANGUAGES[i][0].toLowerCase().split('-')[0] === base) return LANGUAGES[i];
    }
    return null;
  };

  const langDisplayName = (code) => {
    if (!code || strFn(code).toLowerCase() === 'auto') {
      return selectionLabels.autoDetect || 'Auto';
    }
    const m = langMeta(code);
    return m ? m[1] : strFn(code).toUpperCase();
  };

  const isRtlLang = (code) => {
    const m = langMeta(code);
    return Boolean(m && m[2] === 1);
  };

  const hasValidSelectionLength = (text) => {
    if (!text) return false;
    if (text.length > MAX_SELECTION_CHARS) return false;
    if (text.length >= 2) return true;
    return CJK_RE.test(text);
  };

  let explicitTheme = null;
  const mediaLight = window.matchMedia ? window.matchMedia('(prefers-color-scheme: light)') : null;
  const resolvedScheme = () => {
    if (explicitTheme === 'light' || explicitTheme === 'dark') return explicitTheme;
    return mediaLight && mediaLight.matches ? 'light' : 'dark';
  };

  const sendPayload = (fields) => {
    if (!postMsg || !tokenVal) return;
    const payload = objCreate(null);
    payload.__aetherToken = tokenVal;
    const keys = objectKeys(fields);
    for (let i = 0; i < keys.length; i++) {
      payload[keys[i]] = fields[keys[i]];
    }
    const encoded = jsonStringify(payload);
    if (typeof encoded === 'string') postMsg(encoded);
  };

  const sendAuthenticated = (action, text) => {
    if (!action) return;
    if (action === 'translate-page') {
      sendPayload({ __aetherSelection: 'translate-page' });
      return;
    }
    if (!text) return;
    if (action !== 'copy' && action !== 'search' && action !== 'open' && action !== 'set-target-lang') return;
    const safeText = strSlice.call(strFn(text), 0, MAX_SELECTION_CHARS);
    if (action === 'set-target-lang') {
      sendPayload({ __aetherSelection: 'set-target-lang', targetLang: safeText });
      return;
    }
    sendPayload({ __aetherSelection: action, text: safeText });
  };

  let reqCounter = 0;
  const makeRequestId = () => {
    reqCounter += 1;
    return 'sel-' + dateNow().toString(36) + '-' + reqCounter.toString(36);
  };

  const sendTranslateRequest = (requestId, text, sourceLang, targetLang) => {
    if (!text) return;
    const fields = objCreate(null);
    fields.__aetherSelection = 'translate';
    fields.requestId = requestId;
    fields.text = strSlice.call(strFn(text), 0, MAX_SELECTION_CHARS);
    fields.sourceLang = sourceLang || 'auto';
    if (targetLang) fields.targetLang = targetLang;
    sendPayload(fields);
  };

  const copyRect = (r) => {
    if (!r) return null;
    if (r.width === 0 && r.height === 0 && r.left === 0 && r.top === 0) return null;
    return {
      left: r.left,
      top: r.top,
      right: r.right,
      bottom: r.bottom,
      width: r.width,
      height: r.height,
    };
  };

  const viewportBounds = () => {
    const vv = window.visualViewport;
    if (vv && vv.width > 0 && vv.height > 0) {
      return {
        left: vv.offsetLeft || 0,
        top: vv.offsetTop || 0,
        width: vv.width,
        height: vv.height,
      };
    }
    return {
      left: 0,
      top: 0,
      width: window.innerWidth || 1024,
      height: window.innerHeight || 768,
    };
  };

  const deepActiveElement = () => {
    let el = document.activeElement;
    while (el && el.shadowRoot && el.shadowRoot.activeElement) {
      el = el.shadowRoot.activeElement;
    }
    return el;
  };

  const isEditableTarget = (node) => {
    const el = node && node.nodeType === 1 ? node : node && node.parentElement;
    if (!el) return false;
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT' || el.isContentEditable) return true;
    return Boolean(el.closest && el.closest('input,textarea,select,[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]'));
  };

  const buildStyles = () => `
:host {
  all: initial !important;
  position: fixed !important;
  top: 0 !important;
  left: 0 !important;
  width: 0 !important;
  height: 0 !important;
  margin: 0 !important;
  padding: 0 !important;
  border: 0 !important;
  background: transparent !important;
  overflow: visible !important;
  z-index: 2147483647 !important;
  pointer-events: none !important;
  isolation: isolate !important;
  color-scheme: light dark !important;
}
:host(:popover-open) {
  position: fixed !important;
  inset: 0 !important;
  width: 0 !important;
  height: 0 !important;
  margin: 0 !important;
  padding: 0 !important;
  border: 0 !important;
  background: transparent !important;
  overflow: visible !important;
  pointer-events: none !important;
}
:host::backdrop {
  display: none !important;
  background: transparent !important;
  pointer-events: none !important;
}
.aether-root {
  --bg: rgba(20, 23, 33, 0.96);
  --bg-elev: rgba(30, 35, 50, 0.96);
  --bg-soft: rgba(255, 255, 255, 0.06);
  --bg-hover: rgba(255, 255, 255, 0.11);
  --border: rgba(255, 255, 255, 0.13);
  --border-strong: rgba(255, 255, 255, 0.22);
  --text: #eef1f8;
  --text-muted: #9aa3b8;
  --accent: #818cf8;
  --accent-bg: rgba(99, 102, 241, 0.2);
  --accent-hover: rgba(99, 102, 241, 0.3);
  --accent-text: #e0e7ff;
  --err-bg: rgba(239, 68, 68, 0.13);
  --err-border: rgba(248, 113, 113, 0.36);
  --err-text: #fecaca;
  --warn-bg: rgba(245, 158, 11, 0.14);
  --warn-text: #fde68a;
  --shadow: 0 14px 36px rgba(0, 0, 0, 0.48), 0 2px 8px rgba(0, 0, 0, 0.28);
  --shimmer-a: rgba(255, 255, 255, 0.06);
  --shimmer-b: rgba(255, 255, 255, 0.16);
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif;
  font-size: 13px;
  line-height: 1.45;
  color: var(--text);
  box-sizing: border-box;
  pointer-events: auto;
  text-transform: none;
  letter-spacing: normal;
  word-spacing: normal;
  white-space: normal;
  -webkit-font-smoothing: antialiased;
}
.aether-root[data-scheme="light"] {
  --bg: rgba(252, 252, 254, 0.98);
  --bg-elev: rgba(244, 246, 251, 0.98);
  --bg-soft: rgba(15, 23, 42, 0.05);
  --bg-hover: rgba(15, 23, 42, 0.09);
  --border: rgba(15, 23, 42, 0.12);
  --border-strong: rgba(15, 23, 42, 0.22);
  --text: #0f172a;
  --text-muted: #475569;
  --accent: #4f46e5;
  --accent-bg: rgba(79, 70, 229, 0.11);
  --accent-hover: rgba(79, 70, 229, 0.18);
  --accent-text: #3730a3;
  --err-bg: rgba(220, 38, 38, 0.08);
  --err-border: rgba(220, 38, 38, 0.28);
  --err-text: #991b1b;
  --warn-bg: rgba(217, 119, 6, 0.11);
  --warn-text: #92400e;
  --shadow: 0 14px 36px rgba(15, 23, 42, 0.18), 0 2px 8px rgba(15, 23, 42, 0.08);
  --shimmer-a: rgba(15, 23, 42, 0.06);
  --shimmer-b: rgba(15, 23, 42, 0.13);
}
.aether-root *, .aether-root *::before, .aether-root *::after {
  box-sizing: border-box;
  font-family: inherit;
}
.pill {
  position: fixed;
  z-index: 2147483647;
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 4px;
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: 11px;
  box-shadow: var(--shadow);
  backdrop-filter: blur(18px);
}
.pill-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--text);
  border-radius: 7px;
  padding: 5px 10px;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.2;
  cursor: pointer;
  white-space: nowrap;
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.pill-btn:hover { background: var(--bg-hover); }
.pill-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }
.pill-btn-accent {
  background: var(--accent-bg);
  color: var(--accent-text);
  font-weight: 600;
}
.pill-btn-accent:hover { background: var(--accent-hover); }

.card {
  position: fixed;
  z-index: 2147483647;
  width: min(392px, calc(100vw - 16px));
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: 14px;
  box-shadow: var(--shadow);
  backdrop-filter: blur(22px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.card-header {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 7px 8px;
  background: var(--bg-elev);
  border-bottom: 1px solid var(--border);
  cursor: grab;
  user-select: none;
}
.card-header:active { cursor: grabbing; }
.src-badge {
  display: inline-flex;
  align-items: center;
  max-width: 118px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  padding: 3px 8px;
  border-radius: 7px;
  background: var(--bg-soft);
  color: var(--text-muted);
  font-size: 11.5px;
  font-weight: 500;
}
.lang-select {
  appearance: auto;
  min-width: 0;
  flex: 1 1 auto;
  max-width: 150px;
  background: var(--bg-soft);
  color: var(--text);
  border: 1px solid var(--border);
  border-radius: 7px;
  padding: 3px 6px;
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
}
.lang-select option {
  background: #141721;
  color: #eef1f8;
}
.aether-root[data-scheme="light"] .lang-select option {
  background: #ffffff;
  color: #0f172a;
}
.lang-select:focus-visible { outline: 2px solid var(--accent); outline-offset: 0; }
.hdr-spacer { flex: 1 1 auto; min-width: 2px; }
.icon-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--text-muted);
  border-radius: 7px;
  width: 26px;
  height: 26px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 13px;
  line-height: 1;
  cursor: pointer;
  flex: 0 0 auto;
}
.icon-btn:hover:not(:disabled) { background: var(--bg-hover); color: var(--text); }
.icon-btn:disabled { opacity: 0.4; cursor: default; }
.icon-btn.active { background: var(--accent-bg); color: var(--accent-text); }
.icon-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }

.card-body {
  padding: 11px 13px;
  max-height: min(260px, 42vh);
  overflow-y: auto;
  overscroll-behavior: contain;
  user-select: text;
}
.orig-wrap {
  margin-bottom: 9px;
  padding-bottom: 8px;
  border-bottom: 1px dashed var(--border);
}
.orig-text {
  color: var(--text-muted);
  font-size: 12px;
  line-height: 1.45;
  white-space: pre-wrap;
  word-break: break-word;
}
.tr-result {
  color: var(--text);
  font-size: 13.5px;
  line-height: 1.55;
  white-space: pre-wrap;
  word-break: break-word;
  user-select: text;
}
.trunc-badge {
  display: inline-block;
  margin-top: 8px;
  padding: 2px 7px;
  border-radius: 999px;
  background: var(--warn-bg);
  color: var(--warn-text);
  font-size: 11px;
  font-weight: 500;
}
.shimmer-wrap {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 3px 0;
}
.shimmer-line {
  height: 12px;
  border-radius: 6px;
  background: linear-gradient(90deg, var(--shimmer-a) 25%, var(--shimmer-b) 50%, var(--shimmer-a) 75%);
  background-size: 200% 100%;
  animation: aether-shimmer 1.2s ease-in-out infinite;
}
@keyframes aether-shimmer {
  0% { background-position: 200% 0; }
  100% { background-position: -200% 0; }
}
@media (prefers-reduced-motion: reduce) {
  .shimmer-line { animation: none; background: var(--shimmer-b); }
}
.err-box {
  padding: 9px 11px;
  border-radius: 10px;
  background: var(--err-bg);
  border: 1px solid var(--err-border);
  color: var(--err-text);
  font-size: 12.5px;
  line-height: 1.45;
}
.err-actions {
  margin-top: 8px;
  display: flex;
  justify-content: flex-end;
}
.card-footer {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 6px 8px;
  border-top: 1px solid var(--border);
  background: var(--bg-elev);
  flex-wrap: wrap;
}
.ftr-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: var(--text-muted);
  border-radius: 7px;
  padding: 4px 8px;
  font-size: 11.5px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.ftr-btn:hover:not(:disabled) { background: var(--bg-hover); color: var(--text); }
.ftr-btn:disabled { opacity: 0.45; cursor: default; }
.ftr-btn.active { background: var(--accent-bg); color: var(--accent-text); }
.ftr-btn:focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }
.ftr-spacer { flex: 1 1 auto; }
.meta-chip {
  font-size: 10.5px;
  color: var(--text-muted);
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--bg-soft);
  white-space: nowrap;
}
`;

  // --- State ---
  let pillHost = null;
  let pillShadow = null;
  let pillRoot = null;
  let pillScrollOriginY = 0;
  let lastPillText = '';
  let lastPillRect = null;

  let cardHost = null;
  let cardShadow = null;
  let cardRoot = null;
  let cardEl = null;
  let cardBodyEl = null;
  let cardHeaderEl = null;
  let lastContextAnchor = null;
  let speaking = false;
  let copyResetTimer = null;
  let draggedPos = null;

  const cardState = {
    requestId: '',
    sourceText: '',
    translatedText: '',
    sourceLang: 'auto',
    detectedSourceLang: null,
    targetLang: uiLocale || 'en',
    provider: null,
    cached: false,
    truncated: false,
    loading: false,
    errorCode: null,
    errorMessage: null,
    showOriginal: false,
    pinned: false,
    anchorRect: null,
    docked: false,
    justOpenedAt: 0,
  };

  const stopSpeech = () => {
    speaking = false;
    try {
      if (window.speechSynthesis && typeof window.speechSynthesis.cancel === 'function') {
        window.speechSynthesis.cancel();
      }
    } catch (_) {}
  };

  const findLocalVoice = (langCode) => {
    try {
      if (!window.speechSynthesis || typeof window.speechSynthesis.getVoices !== 'function') return null;
      const voices = window.speechSynthesis.getVoices();
      if (!voices || !voices.length) return null;
      const norm = strFn(langCode || '').toLowerCase().replace('_', '-');
      const base = norm.split('-')[0];
      let baseMatch = null;
      for (let i = 0; i < voices.length; i++) {
        const v = voices[i];
        // Strictly allow local/on-device voices only — never send selected text to cloud TTS.
        if (!v || v.localService !== true) continue;
        const vl = strFn(v.lang || '').toLowerCase().replace('_', '-');
        if (vl === norm) return v;
        if (!baseMatch && base && vl.split('-')[0] === base) baseMatch = v;
      }
      return baseMatch;
    } catch (_) {
      return null;
    }
  };

  const promoteToTopLayer = (el) => {
    if (!el) return;
    try {
      el.setAttribute('popover', 'manual');
      if (typeof el.showPopover === 'function') {
        el.showPopover();
      }
    } catch (_) {}
  };

  const demoteFromTopLayer = (el) => {
    if (!el) return;
    try {
      if (typeof el.hidePopover === 'function') {
        el.hidePopover();
      }
    } catch (_) {}
  };

  const createPinIcon = (pinned) => {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(ns, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('width', '13');
    svg.setAttribute('height', '13');
    svg.setAttribute('fill', pinned ? 'currentColor' : 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '2');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('aria-hidden', 'true');
    const path = document.createElementNS(ns, 'path');
    path.setAttribute('d', 'M12 17v5M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 1 1 0 0 0 1-1V4a1 1 0 0 0-1-1H8a1 1 0 0 0-1 1v1a1 1 0 0 0 1 1 1 1 0 0 1 1 1z');
    svg.appendChild(path);
    return svg;
  };

  const removePill = () => {
    if (pillHost) {
      demoteFromTopLayer(pillHost);
      if (pillHost.parentNode) pillHost.parentNode.removeChild(pillHost);
    }
    pillHost = null;
    pillShadow = null;
    pillRoot = null;
  };

  const removeCard = () => {
    stopSpeech();
    if (copyResetTimer) { clearTimeout(copyResetTimer); copyResetTimer = null; }
    if (cardHost) {
      demoteFromTopLayer(cardHost);
      if (cardHost.parentNode) cardHost.parentNode.removeChild(cardHost);
    }
    cardHost = null;
    cardShadow = null;
    cardRoot = null;
    cardEl = null;
    cardBodyEl = null;
    cardHeaderEl = null;
    draggedPos = null;
    cardState.requestId = '';
  };

  const localizedErrorText = (code, fallbackMsg) => {
    const L = selectionLabels || {};
    if (code === 'blocked-private') return L.privateBlocked || 'External translation is disabled in Private mode.';
    if (code === 'blocked-forgetful') return L.forgetfulBlocked || 'External translation is disabled on Forgetful domains.';
    if (code === 'same-language') return L.sameLanguage || 'Selected text is already in this language.';
    if (code === 'rate-limited') return L.rateLimited || 'Translation service is temporarily rate-limited.';
    if (code === 'timeout') return L.timeout || 'Translation request timed out.';
    if (fallbackMsg && typeof fallbackMsg === 'string') return fallbackMsg;
    return L.errorGeneric || 'Could not translate selected text.';
  };

  const syncThemeAndDir = () => {
    const scheme = resolvedScheme();
    if (pillRoot) {
      pillRoot.setAttribute('data-scheme', scheme);
      pillRoot.setAttribute('dir', uiDir || 'ltr');
    }
    if (cardRoot) {
      cardRoot.setAttribute('data-scheme', scheme);
      cardRoot.setAttribute('dir', uiDir || 'ltr');
    }
  };

  if (mediaLight && typeof mediaLight.addEventListener === 'function') {
    try {
      mediaLight.addEventListener('change', syncThemeAndDir);
    } catch (_) {}
  }

  const resolveCardAnchor = (origin) => {
    if (origin === 'toolbar' && lastPillRect) {
      return { rect: lastPillRect, docked: false };
    }
    const sel = winGetSelection ? winGetSelection() : null;
    if (sel && !sel.isCollapsed && sel.rangeCount > 0 && !isEditableTarget(sel.anchorNode)) {
      const liveRect = copyRect(sel.getRangeAt(0).getBoundingClientRect());
      if (liveRect) return { rect: liveRect, docked: false };
    }
    if (lastContextAnchor && dateNow() - lastContextAnchor.at < 15000) {
      if (lastContextAnchor.rect) {
        return { rect: lastContextAnchor.rect, docked: false };
      }
      return {
        rect: {
          left: lastContextAnchor.x,
          top: lastContextAnchor.y,
          right: lastContextAnchor.x + 2,
          bottom: lastContextAnchor.y + 18,
          width: 2,
          height: 18,
        },
        docked: false,
      };
    }
    return { rect: null, docked: true };
  };

  const positionCard = () => {
    if (!cardEl) return;
    const vb = viewportBounds();
    const margin = 8;
    if (cardBodyEl) {
      const maxBody = mathMax(96, mathMin(260, mathRound(vb.height * 0.42)));
      cardBodyEl.style.maxHeight = maxBody + 'px';
    }
    const w = cardEl.offsetWidth || mathMin(392, vb.width - margin * 2);
    const h = cardEl.offsetHeight || 160;
    let left;
    let top;

    if (draggedPos) {
      left = mathMax(vb.left + margin, mathMin(vb.left + vb.width - w - margin, draggedPos.left));
      top = mathMax(vb.top + margin, mathMin(vb.top + vb.height - h - margin, draggedPos.top));
    } else if (cardState.docked || !cardState.anchorRect) {
      top = vb.top + 16;
      if (uiDir === 'rtl') {
        left = vb.left + 16;
      } else {
        left = vb.left + vb.width - w - 16;
      }
      left = mathMax(vb.left + margin, mathMin(vb.left + vb.width - w - margin, left));
    } else {
      const r = cardState.anchorRect;
      const centeredLeft = r.left + r.width / 2 - w / 2;
      left = mathMax(vb.left + margin, mathMin(vb.left + vb.width - w - margin, centeredLeft));

      const spaceBelow = vb.top + vb.height - r.bottom - margin;
      const spaceAbove = r.top - vb.top - margin;
      if (spaceBelow >= h + 8) {
        top = r.bottom + 8;
      } else if (spaceAbove >= h + 8) {
        top = r.top - h - 8;
      } else if (spaceBelow >= spaceAbove) {
        top = mathMax(vb.top + margin, mathMin(vb.top + vb.height - h - margin, r.bottom + 8));
      } else {
        top = mathMax(vb.top + margin, r.top - h - 8);
      }
    }

    cardEl.style.left = mathRound(left) + 'px';
    cardEl.style.top = mathRound(top) + 'px';
  };

  const attachDragHandler = (hdr) => {
    let dragging = false;
    let startX = 0;
    let startY = 0;
    let origLeft = 0;
    let origTop = 0;

    const onMove = (ev) => {
      if (!dragging || !cardEl) return;
      const nextLeft = origLeft + (ev.clientX - startX);
      const nextTop = origTop + (ev.clientY - startY);
      draggedPos = { left: nextLeft, top: nextTop };
      cardState.pinned = true;
      positionCard();
    };
    const onUp = () => {
      dragging = false;
      window.removeEventListener('mousemove', onMove, true);
      window.removeEventListener('mouseup', onUp, true);
    };

    hdr.addEventListener('mousedown', (ev) => {
      if (ev.button !== 0) return;
      const t = ev.target;
      if (t && t.closest && t.closest('button,select,option')) return;
      if (!cardEl) return;
      const rect = cardEl.getBoundingClientRect();
      dragging = true;
      startX = ev.clientX;
      startY = ev.clientY;
      origLeft = rect.left;
      origTop = rect.top;
      ev.preventDefault();
      window.addEventListener('mousemove', onMove, true);
      window.addEventListener('mouseup', onUp, true);
    }, true);
  };

  const ensureCardHost = () => {
    if (cardHost && cardEl) {
      syncThemeAndDir();
      return;
    }
    cardHost = document.createElement('div');
    cardHost.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;width:0;height:0;pointer-events:none;';
    cardShadow = cardHost.attachShadow({ mode: 'closed' });

    const styleEl = document.createElement('style');
    styleEl.textContent = buildStyles();
    cardShadow.appendChild(styleEl);

    cardRoot = document.createElement('div');
    cardRoot.className = 'aether-root';
    cardRoot.setAttribute('data-scheme', resolvedScheme());
    cardRoot.setAttribute('dir', uiDir || 'ltr');

    cardEl = document.createElement('div');
    cardEl.className = 'card';
    cardEl.setAttribute('role', 'dialog');
    cardEl.setAttribute('aria-label', selectionLabels.translate || 'Translate');

    cardRoot.appendChild(cardEl);
    cardShadow.appendChild(cardRoot);
    (document.documentElement || document.body).appendChild(cardHost);
    promoteToTopLayer(cardHost);
  };

  const mkIconBtn = (text, title, onClick, isActive, disabled) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'icon-btn' + (isActive ? ' active' : '');
    b.textContent = text;
    b.title = title;
    b.setAttribute('aria-label', title);
    b.disabled = Boolean(disabled);
    b.addEventListener('mousedown', (ev) => { ev.stopPropagation(); });
    b.addEventListener('click', (ev) => { ev.preventDefault(); ev.stopPropagation(); onClick(b); });
    return b;
  };

  const mkFooterBtn = (text, title, onClick, isActive, disabled) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'ftr-btn' + (isActive ? ' active' : '');
    b.textContent = text;
    b.title = title || text;
    b.setAttribute('aria-label', title || text);
    b.disabled = Boolean(disabled);
    b.addEventListener('mousedown', (ev) => { ev.stopPropagation(); });
    b.addEventListener('click', (ev) => { ev.preventDefault(); ev.stopPropagation(); onClick(b); });
    return b;
  };

  const startInCardTranslate = (text, sourceLang, targetLang) => {
    stopSpeech();
    const reqId = makeRequestId();
    cardState.requestId = reqId;
    cardState.sourceText = text;
    cardState.sourceLang = sourceLang || 'auto';
    if (targetLang) cardState.targetLang = targetLang;
    cardState.loading = true;
    cardState.errorCode = null;
    cardState.errorMessage = null;
    cardState.justOpenedAt = dateNow();
    renderCard();
    sendTranslateRequest(reqId, text, cardState.sourceLang, targetLang || cardState.targetLang);
  };

  const renderCard = () => {
    ensureCardHost();
    const L = selectionLabels || {};
    while (cardEl.firstChild) cardEl.removeChild(cardEl.firstChild);

    // Header
    const hdr = document.createElement('div');
    hdr.className = 'card-header';
    cardHeaderEl = hdr;

    const srcBadge = document.createElement('span');
    srcBadge.className = 'src-badge';
    if (cardState.detectedSourceLang) {
      const detName = langDisplayName(cardState.detectedSourceLang);
      srcBadge.textContent = cardState.sourceLang === 'auto'
        ? detName
        : detName;
      srcBadge.title = cardState.detectedSourceLang;
    } else {
      srcBadge.textContent = langDisplayName(cardState.sourceLang || 'auto');
    }
    hdr.appendChild(srcBadge);

    const canSwap = Boolean(
      !cardState.loading
      && cardState.errorCode !== 'blocked-private'
      && cardState.errorCode !== 'blocked-forgetful'
      && (cardState.detectedSourceLang || (cardState.sourceLang && cardState.sourceLang !== 'auto'))
    );
    hdr.appendChild(mkIconBtn('⇄', L.swap || 'Swap languages', () => {
      const nextTarget = cardState.detectedSourceLang || cardState.sourceLang;
      if (!nextTarget || nextTarget === 'auto') return;
      const prevTarget = cardState.targetLang;
      const nextText = cardState.translatedText && !cardState.errorCode
        ? cardState.translatedText
        : cardState.sourceText;
      startInCardTranslate(nextText, prevTarget, nextTarget);
    }, false, !canSwap));

    const select = document.createElement('select');
    select.className = 'lang-select';
    select.setAttribute('aria-label', L.targetLang || 'Target language');
    const currentTarget = cardState.targetLang || uiLocale || 'en';
    let matchedTarget = false;
    for (let i = 0; i < LANGUAGES.length; i++) {
      const opt = document.createElement('option');
      opt.value = LANGUAGES[i][0];
      opt.textContent = LANGUAGES[i][1];
      if (LANGUAGES[i][0].toLowerCase() === strFn(currentTarget).toLowerCase()) {
        opt.selected = true;
        matchedTarget = true;
      }
      select.appendChild(opt);
    }
    if (!matchedTarget && currentTarget) {
      const extraOpt = document.createElement('option');
      extraOpt.value = currentTarget;
      extraOpt.textContent = strFn(currentTarget).toUpperCase();
      extraOpt.selected = true;
      select.insertBefore(extraOpt, select.firstChild);
    }
    select.addEventListener('mousedown', (ev) => { ev.stopPropagation(); });
    select.addEventListener('change', (ev) => {
      ev.stopPropagation();
      const nextLang = select.value;
      if (!nextLang) return;
      cardState.targetLang = nextLang;
      sendAuthenticated('set-target-lang', nextLang);
      startInCardTranslate(cardState.sourceText, cardState.sourceLang, nextLang);
    });
    hdr.appendChild(select);

    const spacer = document.createElement('div');
    spacer.className = 'hdr-spacer';
    hdr.appendChild(spacer);

    const pinBtn = mkIconBtn(
      '',
      cardState.pinned ? (L.unpin || 'Unpin') : (L.pin || 'Pin'),
      () => {
        cardState.pinned = !cardState.pinned;
        renderCard();
      },
      cardState.pinned,
      false
    );
    pinBtn.appendChild(createPinIcon(cardState.pinned));
    hdr.appendChild(pinBtn);
    hdr.appendChild(mkIconBtn('×', L.close || 'Close', () => {
      removeCard();
    }, false, false));

    attachDragHandler(hdr);
    cardEl.appendChild(hdr);

    // Body
    const body = document.createElement('div');
    body.className = 'card-body';
    cardBodyEl = body;

    if (cardState.showOriginal && cardState.sourceText) {
      const origWrap = document.createElement('div');
      origWrap.className = 'orig-wrap';
      const origText = document.createElement('div');
      origText.className = 'orig-text';
      origText.setAttribute('dir', 'auto');
      origText.textContent = cardState.sourceText;
      origWrap.appendChild(origText);
      body.appendChild(origWrap);
    }

    if (cardState.loading) {
      const sh = document.createElement('div');
      sh.className = 'shimmer-wrap';
      sh.setAttribute('aria-label', L.translating || 'Translating…');
      const widths = ['94%', '82%', '56%'];
      for (let i = 0; i < widths.length; i++) {
        const line = document.createElement('div');
        line.className = 'shimmer-line';
        line.style.width = widths[i];
        sh.appendChild(line);
      }
      body.appendChild(sh);
    } else if (cardState.errorCode) {
      const errBox = document.createElement('div');
      errBox.className = 'err-box';
      errBox.setAttribute('role', 'alert');
      const errText = document.createElement('div');
      errText.textContent = localizedErrorText(cardState.errorCode, cardState.errorMessage);
      errBox.appendChild(errText);
      const isPolicyBlock = cardState.errorCode === 'blocked-private'
        || cardState.errorCode === 'blocked-forgetful';
      if (!isPolicyBlock && cardState.errorCode !== 'same-language') {
        const actions = document.createElement('div');
        actions.className = 'err-actions';
        actions.appendChild(mkFooterBtn(
          L.retry || 'Retry',
          L.retry || 'Retry',
          () => {
            startInCardTranslate(cardState.sourceText, cardState.sourceLang, cardState.targetLang);
          },
          true,
          false
        ));
        errBox.appendChild(actions);
      }
      body.appendChild(errBox);
    } else {
      const resEl = document.createElement('div');
      resEl.className = 'tr-result';
      resEl.setAttribute('dir', isRtlLang(cardState.targetLang) ? 'rtl' : 'auto');
      resEl.textContent = cardState.translatedText || '';
      body.appendChild(resEl);
    }

    if (cardState.truncated) {
      const tb = document.createElement('span');
      tb.className = 'trunc-badge';
      tb.textContent = L.truncated || 'Truncated';
      body.appendChild(tb);
    }
    cardEl.appendChild(body);

    // Footer
    const ftr = document.createElement('div');
    ftr.className = 'card-footer';

    const hasResult = !cardState.loading && !cardState.errorCode && Boolean(cardState.translatedText);
    const copyBtn = mkFooterBtn(
      L.copy || 'Copy',
      L.copyTranslation || L.copy || 'Copy',
      (btn) => {
        if (!cardState.translatedText) return;
        sendAuthenticated('copy', cardState.translatedText);
        btn.textContent = '✓ ' + (L.copied || 'Copied');
        if (copyResetTimer) clearTimeout(copyResetTimer);
        copyResetTimer = setTimeout(() => {
          btn.textContent = L.copy || 'Copy';
          copyResetTimer = null;
        }, 1400);
      },
      false,
      !hasResult
    );
    ftr.appendChild(copyBtn);

    if (cardState.sourceText) {
      ftr.appendChild(mkFooterBtn(
        L.original || 'Original',
        L.original || 'Original',
        () => {
          cardState.showOriginal = !cardState.showOriginal;
          renderCard();
        },
        cardState.showOriginal,
        false
      ));
    }

    const localVoice = hasResult ? findLocalVoice(cardState.targetLang) : null;
    if (hasResult && (localVoice || speaking)) {
      ftr.appendChild(mkFooterBtn(
        speaking ? (L.stopListen || 'Stop') : (L.listen || 'Listen'),
        speaking ? (L.stopListen || 'Stop') : (L.listen || 'Listen'),
        () => {
          if (speaking) {
            stopSpeech();
            renderCard();
            return;
          }
          const voice = findLocalVoice(cardState.targetLang);
          if (!voice || !window.speechSynthesis || typeof SpeechSynthesisUtterance !== 'function') return;
          try {
            stopSpeech();
            const utt = new SpeechSynthesisUtterance(cardState.translatedText);
            utt.voice = voice;
            utt.lang = voice.lang || cardState.targetLang;
            utt.onend = () => { speaking = false; if (cardEl) renderCard(); };
            utt.onerror = () => { speaking = false; if (cardEl) renderCard(); };
            speaking = true;
            renderCard();
            window.speechSynthesis.speak(utt);
          } catch (_) {
            speaking = false;
          }
        },
        speaking,
        false
      ));
    }

    const ftrSpacer = document.createElement('div');
    ftrSpacer.className = 'ftr-spacer';
    ftr.appendChild(ftrSpacer);

    if (cardState.cached) {
      const cc = document.createElement('span');
      cc.className = 'meta-chip';
      cc.textContent = L.cached || 'Cached';
      ftr.appendChild(cc);
    } else if (cardState.provider && !cardState.loading && !cardState.errorCode) {
      const pc = document.createElement('span');
      pc.className = 'meta-chip';
      pc.textContent = cardState.provider;
      ftr.appendChild(pc);
    }

    if (cardState.errorCode !== 'blocked-private' && cardState.errorCode !== 'blocked-forgetful') {
      ftr.appendChild(mkFooterBtn(
        L.fullPage || 'Full page',
        L.fullPage || 'Translate full page',
        () => {
          sendAuthenticated('translate-page', '');
          removeCard();
        },
        false,
        false
      ));
    }

    cardEl.appendChild(ftr);

    positionCard();
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(positionCard);
    }
  };

  // Legacy-compatible entry point (also keeps existing combined-script test contract).
  const showSelectionTranslation = (translated) => {
    cardState.requestId = makeRequestId();
    cardState.loading = false;
    cardState.errorCode = null;
    cardState.errorMessage = null;
    cardState.translatedText = typeof translated === 'string' ? translated : '';
    if (!cardHost) {
      const anchor = resolveCardAnchor('context-menu');
      cardState.anchorRect = anchor.rect;
      cardState.docked = anchor.docked;
      draggedPos = null;
    }
    cardState.justOpenedAt = dateNow();
    renderCard();
  };

  const handleTranslationStart = (msg) => {
    const reqId = typeof msg.requestId === 'string' ? msg.requestId : makeRequestId();
    const isSameOptimisticReq = Boolean(cardHost && cardState.requestId && reqId === cardState.requestId);
    removePill();
    stopSpeech();
    if (!isSameOptimisticReq) {
      const origin = msg.origin === 'toolbar' ? 'toolbar' : 'context-menu';
      const anchor = resolveCardAnchor(origin);
      draggedPos = null;
      cardState.anchorRect = anchor.rect;
      cardState.docked = anchor.docked;
    }
    cardState.requestId = reqId;
    cardState.sourceText = typeof msg.sourceText === 'string' ? msg.sourceText : cardState.sourceText;
    cardState.translatedText = '';
    cardState.sourceLang = typeof msg.sourceLang === 'string' && msg.sourceLang ? msg.sourceLang : 'auto';
    cardState.detectedSourceLang = null;
    cardState.targetLang = typeof msg.targetLang === 'string' && msg.targetLang ? msg.targetLang : (uiLocale || 'en');
    cardState.provider = null;
    cardState.cached = false;
    cardState.truncated = Boolean(msg.truncated);
    cardState.loading = true;
    cardState.errorCode = null;
    cardState.errorMessage = null;
    cardState.justOpenedAt = dateNow();
    renderCard();
  };

  const handleTranslationResult = (msg) => {
    const reqId = typeof msg.requestId === 'string' ? msg.requestId : '';
    if (!reqId || !cardState.requestId || reqId !== cardState.requestId) return;
    cardState.loading = false;
    cardState.targetLang = typeof msg.targetLang === 'string' && msg.targetLang ? msg.targetLang : cardState.targetLang;
    cardState.detectedSourceLang = typeof msg.detectedSourceLang === 'string' && msg.detectedSourceLang ? msg.detectedSourceLang : cardState.detectedSourceLang;
    cardState.provider = typeof msg.provider === 'string' && msg.provider ? msg.provider : null;
    cardState.cached = Boolean(msg.cached);
    cardState.truncated = Boolean(msg.truncated || cardState.truncated);
    if (msg.ok === true) {
      cardState.errorCode = null;
      cardState.errorMessage = null;
      cardState.translatedText = typeof msg.translatedText === 'string' ? msg.translatedText : '';
    } else {
      cardState.translatedText = '';
      cardState.errorCode = typeof msg.errorCode === 'string' && msg.errorCode ? msg.errorCode : 'unknown';
      cardState.errorMessage = typeof msg.errorMessage === 'string' ? msg.errorMessage : null;
    }
    renderCard();
  };

  if (wvBridge && wvBridge.addEventListener) {
    wvBridge.addEventListener('message', (ev) => {
      if (!ev) return;
      let d = ev.data;
      if (typeof d === 'string') {
        try { d = jsonParse(d); } catch (_) { return; }
      }
      if (!d || typeof d !== 'object') return;
      if (!outTokenVal || d.__aetherOutToken !== outTokenVal) return;
      if (d.__aetherBridge === 'selection-translation-start') {
        handleTranslationStart(d);
      } else if (d.__aetherBridge === 'selection-translation-result') {
        handleTranslationResult(d);
      } else if (d.__aetherBridge === 'selection-translation') {
        showSelectionTranslation(typeof d.text === 'string' ? d.text : '');
      } else if (d.__aetherBridge === 'selection-labels' && d.labels && typeof d.labels === 'object') {
        const next = objCreate(null);
        const curKeys = objectKeys(selectionLabels || {});
        for (let i = 0; i < curKeys.length; i++) next[curKeys[i]] = selectionLabels[curKeys[i]];
        const inKeys = objectKeys(d.labels);
        for (let i = 0; i < inKeys.length; i++) {
          const k = inKeys[i];
          if (typeof d.labels[k] === 'string') next[k] = d.labels[k];
        }
        selectionLabels = next;
        if (d.dir === 'rtl' || d.dir === 'ltr') uiDir = d.dir;
        if (typeof d.locale === 'string' && d.locale) uiLocale = d.locale;
        syncThemeAndDir();
        if (cardHost) renderCard();
      } else if (d.__aetherBridge === 'selection-theme') {
        explicitTheme = (d.scheme === 'light' || d.scheme === 'dark') ? d.scheme : null;
        syncThemeAndDir();
      }
    });
  }

  const looksLikeUrl = (s) => URL_RE.test(strFn(s || '').trim());

  const showPill = () => {
    if (document.fullscreenElement || document.webkitFullscreenElement) {
      removePill(); return;
    }
    if (isEditableTarget(deepActiveElement())) {
      removePill(); return;
    }
    const sel = winGetSelection ? winGetSelection() : null;
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) { removePill(); return; }
    if (isEditableTarget(sel.anchorNode) || isEditableTarget(sel.focusNode)) {
      removePill(); return;
    }
    if (cardHost && (sel.anchorNode === cardHost || cardHost.contains(sel.anchorNode))) {
      removePill(); return;
    }
    const text = sel.toString().trim();
    if (!hasValidSelectionLength(text)) { removePill(); return; }
    const rect = copyRect(sel.getRangeAt(0).getBoundingClientRect());
    if (!rect) { removePill(); return; }

    lastPillText = text;
    lastPillRect = rect;
    removePill();

    pillHost = document.createElement('div');
    pillHost.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;width:0;height:0;pointer-events:none;';
    pillShadow = pillHost.attachShadow({ mode: 'closed' });

    const styleEl = document.createElement('style');
    styleEl.textContent = buildStyles();
    pillShadow.appendChild(styleEl);

    pillRoot = document.createElement('div');
    pillRoot.className = 'aether-root';
    pillRoot.setAttribute('data-scheme', resolvedScheme());
    pillRoot.setAttribute('dir', uiDir || 'ltr');

    const pill = document.createElement('div');
    pill.className = 'pill';
    pill.setAttribute('role', 'toolbar');

    const mkBtn = (label, onClick, isAccent) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'pill-btn' + (isAccent ? ' pill-btn-accent' : '');
      b.textContent = label;
      b.addEventListener('mousedown', (e) => { e.preventDefault(); e.stopPropagation(); });
      b.addEventListener('click', (e) => { e.preventDefault(); e.stopPropagation(); onClick(b); });
      return b;
    };

    const L = selectionLabels || {};
    pill.appendChild(mkBtn(L.copy || 'Copy', (b) => {
      sendAuthenticated('copy', lastPillText);
      b.textContent = '✓ ' + (L.copied || 'Copied');
      setTimeout(removePill, 480);
    }, false));

    pill.appendChild(mkBtn(L.search || 'Search', () => {
      sendAuthenticated('search', lastPillText);
      removePill();
    }, false));

    if (looksLikeUrl(lastPillText)) {
      pill.appendChild(mkBtn(L.open || 'Open', () => {
        sendAuthenticated('open', lastPillText);
        removePill();
      }, false));
    }

    pill.appendChild(mkBtn(L.translate || 'Translate', () => {
      const textToTranslate = lastPillText;
      const anchorRect = lastPillRect;
      removePill();
      const reqId = makeRequestId();
      draggedPos = null;
      cardState.requestId = reqId;
      cardState.sourceText = textToTranslate;
      cardState.translatedText = '';
      cardState.sourceLang = 'auto';
      cardState.detectedSourceLang = null;
      cardState.provider = null;
      cardState.cached = false;
      cardState.truncated = false;
      cardState.loading = true;
      cardState.errorCode = null;
      cardState.errorMessage = null;
      cardState.anchorRect = anchorRect;
      cardState.docked = !anchorRect;
      cardState.justOpenedAt = dateNow();
      renderCard();
      sendTranslateRequest(reqId, textToTranslate, 'auto', '');
    }, true));

    pillRoot.appendChild(pill);
    pillShadow.appendChild(pillRoot);
    (document.documentElement || document.body).appendChild(pillHost);
    promoteToTopLayer(pillHost);

    const vb = viewportBounds();
    const pw = pill.offsetWidth || 240;
    const ph = pill.offsetHeight || 36;
    const spaceAbove = rect.top - vb.top;
    const rawTop = spaceAbove > ph + 14 ? rect.top - ph - 8 : rect.bottom + 8;
    const top = mathMax(vb.top + 8, mathMin(vb.top + vb.height - ph - 8, rawTop));
    const left = mathMax(vb.left + 8, mathMin(vb.left + vb.width - pw - 8, rect.left + rect.width / 2 - pw / 2));
    pill.style.top = mathRound(top) + 'px';
    pill.style.left = mathRound(left) + 'px';
    pillScrollOriginY = window.scrollY || window.pageYOffset || 0;
  };

  let timer = null;
  const schedule = () => { clearTimeout(timer); timer = setTimeout(showPill, 80); };

  document.addEventListener('mouseup', (e) => {
    if (cardHost && (e.target === cardHost || cardHost.contains(e.target))) return;
    if (pillHost && (e.target === pillHost || pillHost.contains(e.target))) return;
    if (e.button === 2) return;
    schedule();
  }, true);

  document.addEventListener('contextmenu', (e) => {
    if (cardHost && (e.target === cardHost || cardHost.contains(e.target))) return;
    const sel = winGetSelection ? winGetSelection() : null;
    let rect = null;
    if (sel && !sel.isCollapsed && sel.rangeCount > 0 && !isEditableTarget(sel.anchorNode)) {
      rect = copyRect(sel.getRangeAt(0).getBoundingClientRect());
    }
    lastContextAnchor = { x: e.clientX || 0, y: e.clientY || 0, rect, at: dateNow() };
  }, true);

  document.addEventListener('keyup', (e) => {
    if (cardHost && (e.target === cardHost || cardHost.contains(e.target))) {
      if (e.key === 'Escape') removeCard();
      return;
    }
    if (e.key === 'Escape') {
      removePill();
      removeCard();
      return;
    }
    const k = e.key || '';
    if (e.shiftKey || k === 'Shift' || k.startsWith('Arrow') || k === 'Home' || k === 'End' || (e.ctrlKey && k.toLowerCase() === 'a')) {
      schedule();
    }
  }, true);

  document.addEventListener('copy', (e) => {
    if (cardHost && (e.target === cardHost || cardHost.contains(e.target))) return;
    setTimeout(removePill, 150);
  }, true);

  document.addEventListener('selectionchange', () => {
    if (!pillHost) return;
    const sel = winGetSelection ? winGetSelection() : null;
    if (!sel || sel.isCollapsed) removePill();
  }, true);

  document.addEventListener('mousedown', (e) => {
    if (pillHost && e.target !== pillHost) removePill();
    if (cardHost && e.target !== cardHost && !cardState.pinned) {
      // Do not dismiss right as a context-menu action starts or during right-click menu open.
      if (e.button === 2) return;
      if (dateNow() - cardState.justOpenedAt < 250) return;
      removeCard();
    }
  }, true);

  document.addEventListener('fullscreenchange', () => {
    if (document.fullscreenElement || document.webkitFullscreenElement) {
      removePill();
      removeCard();
    }
  }, true);
  document.addEventListener('webkitfullscreenchange', () => {
    if (document.fullscreenElement || document.webkitFullscreenElement) {
      removePill();
      removeCard();
    }
  }, true);

  // Only dismiss the selection mini-pill on meaningful page scroll; NEVER dismiss the translation card
  // (especially when scrolling inside the card body itself!).
  window.addEventListener('scroll', () => {
    if (!pillHost) return;
    const curY = window.scrollY || window.pageYOffset || 0;
    if (mathAbs(curY - pillScrollOriginY) > 12) {
      removePill();
    }
  }, { passive: true });

  window.addEventListener('resize', () => {
    if (pillHost) removePill();
    if (cardHost) positionCard();
  }, { passive: true });

  if (window.visualViewport && typeof window.visualViewport.addEventListener === 'function') {
    window.visualViewport.addEventListener('resize', () => {
      if (cardHost) positionCard();
    });
  }

  window.addEventListener('pagehide', stopSpeech, true);
})()
