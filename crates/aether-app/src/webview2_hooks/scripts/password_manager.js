(() => {
  if (window !== window.top) return;
  const TOKEN_JSON = "__AETHER_TOKEN_JSON__";
  const postMsg = window.chrome && window.chrome.webview && window.chrome.webview.postMessage
    ? window.chrome.webview.postMessage.bind(window.chrome.webview)
    : null;
  const jsonStringify = JSON.stringify;
  const strFn = String;
  const strSlice = String.prototype.slice;

  const isVisible = (el) => {
    if (!el || el.disabled) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') return false;
    const r = el.getBoundingClientRect();
    return r.width > 4 && r.height > 4;
  };

  const collectInputs = (root, extraRoot) => {
    const res = [];
    const seen = new Set();
    const addFrom = (node) => {
      if (!node || !node.querySelectorAll) return;
      const direct = node.querySelectorAll('input');
      for (let i = 0; i < direct.length; i++) {
        if (!seen.has(direct[i])) {
          seen.add(direct[i]);
          res.push(direct[i]);
        }
      }
    };
    addFrom(root || document);
    if (extraRoot && extraRoot !== root) addFrom(extraRoot);
    return res;
  };

  const trackedPasswordInputs = new WeakSet();
  let lastPassEl = null;
  const isPasswordInput = (el) => {
    if (!el || el.tagName !== 'INPUT') return false;
    const t = (el.type || '').toLowerCase();
    if (t === 'password') {
      trackedPasswordInputs.add(el);
      lastPassEl = el;
      return true;
    }
    return trackedPasswordInputs.has(el);
  };

  // Layout-free password input presence check (never triggers getComputedStyle / getBoundingClientRect).
  const hasPasswordInputCandidate = (root) => {
    const scope = (root && root.querySelectorAll) ? root : document;
    if (!scope || !scope.querySelectorAll) return false;
    const list = scope.querySelectorAll('input[type="password"]');
    for (let i = 0; i < list.length; i++) {
      const p = list[i];
      trackedPasswordInputs.add(p);
      lastPassEl = p;
      if (!p.disabled && !p.hidden && p.getAttribute('aria-hidden') !== 'true') return true;
    }
    return false;
  };

  const hasVisiblePasswordInput = (root) => {
    const scope = (root && root.querySelectorAll) ? root : document;
    if (!scope || !scope.querySelectorAll) return false;
    const list = scope.querySelectorAll('input[type="password"]');
    for (let i = 0; i < list.length; i++) {
      trackedPasswordInputs.add(list[i]);
      lastPassEl = list[i];
      if (isVisible(list[i])) return true;
    }
    return false;
  };

  const isUsernameLike = (el) => {
    if (!el || el.tagName !== 'INPUT') return false;
    if (trackedPasswordInputs.has(el)) return false;
    const t = (el.type || 'text').toLowerCase();
    if (t === 'email') return true;
    if (t !== 'text' && t !== 'tel' && t !== 'url') return false;
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    if (ac.includes('username') || ac.includes('email')) return true;
    const hint = `${el.name || ''} ${el.id || ''} ${el.placeholder || ''} ${el.getAttribute('aria-label') || ''}`.toLowerCase();
    return /(user|email|e-mail|mail|login|account|nick|handle|kullanici|eposta|hesap|telefon|phone|mobile|numara)/i.test(hint);
  };

  let lastUser = '';
  let lastPass = '';
  let passEditedByUser = false;
  let lastPassIdleTimer = 0;
  let lastPassBlurTimer = 0;
  let lastSubmitSig = '';
  let lastSubmitAt = 0;
  let lastDetectedHref = '';
  let lastFormPresent = false;
  let lastFocusNotifyAt = 0;

  const PASSWORD_CACHE_IDLE_MS = 60000;
  const clearCachedPassword = (clearSig = false) => {
    if (lastPassIdleTimer) {
      clearTimeout(lastPassIdleTimer);
      lastPassIdleTimer = 0;
    }
    if (lastPassBlurTimer) {
      clearTimeout(lastPassBlurTimer);
      lastPassBlurTimer = 0;
    }
    lastPass = '';
    passEditedByUser = false;
    if (clearSig) lastSubmitSig = '';
  };
  const schedulePasswordIdleClear = () => {
    if (lastPassIdleTimer) clearTimeout(lastPassIdleTimer);
    lastPassIdleTimer = setTimeout(() => {
      clearCachedPassword(true);
    }, PASSWORD_CACHE_IDLE_MS);
  };

  const encodeField = (val, maxLen) => {
    const s = strSlice.call(strFn(val || ''), 0, maxLen);
    return jsonStringify(s);
  };

  const sendSimple = (kind) => {
    if (!postMsg || !TOKEN_JSON) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const originEnc = encodeField(location.origin, 256);
    if (typeof originEnc !== 'string') return;
    postMsg('{"__aetherToken":' + TOKEN_JSON + ',"__aetherPassword":"' + kind + '","origin":' + originEnc + '}');
  };

  const sendSubmitted = (username, password) => {
    if (!postMsg || !TOKEN_JSON || !password) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const sig = location.origin + '\0' + username + '\0' + password;
    const now = Date.now();
    if (sig === lastSubmitSig && now - lastSubmitAt < 1500) return;
    lastSubmitSig = sig;
    lastSubmitAt = now;
    clearCachedPassword(false);
    const originEnc = encodeField(location.origin, 256);
    const titleEnc = encodeField(document.title || '', 256);
    const userEnc = encodeField(username, 256);
    const passEnc = encodeField(password, 512);
    if (
      typeof originEnc !== 'string' ||
      typeof titleEnc !== 'string' ||
      typeof userEnc !== 'string' ||
      typeof passEnc !== 'string'
    ) return;
    postMsg(
      '{"__aetherToken":' + TOKEN_JSON +
      ',"__aetherPassword":"submitted","origin":' + originEnc +
      ',"title":' + titleEnc +
      ',"username":' + userEnc +
      ',"password":' + passEnc + '}'
    );
  };

  const extractCredentials = (rootEl) => {
    const extraRoot = (lastPassEl && lastPassEl.isConnected && lastPassEl.getRootNode)
      ? lastPassEl.getRootNode()
      : null;
    const inputs = collectInputs(rootEl || document, extraRoot);
    const allDocInputs = rootEl ? collectInputs(document, extraRoot) : inputs;
    let passEl = inputs.find((el) => isPasswordInput(el) && el.value) ||
      allDocInputs.find((el) => isPasswordInput(el) && el.value);
    if (!passEl && lastPassEl && lastPassEl.isConnected && isPasswordInput(lastPassEl) && lastPassEl.value) {
      passEl = lastPassEl;
    }
    const password = (passEl && passEl.value) ? passEl.value : (passEditedByUser ? lastPass : '');
    let username = '';
    if (passEl) {
      const pool = passEl.form
        ? collectInputs(passEl.form, extraRoot)
        : allDocInputs;
      const userEl = pool.find((el) => isUsernameLike(el) && el.value && el.value.trim());
      if (userEl) {
        username = userEl.value.trim();
      } else {
        const pIdx = pool.indexOf(passEl);
        for (let i = pIdx - 1; i >= 0; i--) {
          if (isPasswordInput(pool[i])) continue;
          const t = (pool[i].type || 'text').toLowerCase();
          if ((t === 'text' || t === 'email' || t === 'tel') && pool[i].value && pool[i].value.trim()) {
            username = pool[i].value.trim();
            break;
          }
        }
      }
    }
    if (!username && lastUser) username = lastUser;
    return { username, password };
  };

  const isSubmitControl = (btn) => {
    if (!btn) return false;
    if (btn.tagName === 'INPUT') {
      return (btn.type || '').toLowerCase() === 'submit';
    }
    if (btn.tagName === 'BUTTON') {
      const typeAttr = (btn.getAttribute('type') || '').toLowerCase();
      if (typeAttr === 'submit') return true;
      if (typeAttr === 'button' || typeAttr === 'reset') return false;
      return !!(btn.form || (btn.closest && btn.closest('form')));
    }
    return false;
  };

  document.addEventListener('input', (e) => {
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (!el || el.tagName !== 'INPUT') return;
    if (isPasswordInput(el)) {
      if (e.isTrusted) {
        lastPass = el.value || '';
        passEditedByUser = lastPass.length > 0;
        if (passEditedByUser) schedulePasswordIdleClear();
        else clearCachedPassword(false);
      }
    } else if (isUsernameLike(el)) {
      if (e.isTrusted && el.value && el.value.trim()) lastUser = el.value.trim();
    }
  }, true);

  document.addEventListener('change', (e) => {
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (!el || el.tagName !== 'INPUT') return;
    if (isPasswordInput(el)) {
      if (e.isTrusted && el.value) {
        lastPass = el.value;
        passEditedByUser = true;
        schedulePasswordIdleClear();
      }
    } else if (isUsernameLike(el)) {
      if (e.isTrusted && el.value && el.value.trim()) lastUser = el.value.trim();
    }
  }, true);

  document.addEventListener('submit', (e) => {
    if (!e.isTrusted) return;
    const { username, password } = extractCredentials(e.target);
    if (password) sendSubmitted(username, password);
    else passEditedByUser = false;
  }, true);

  document.addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (e.key === 'Enter' && isPasswordInput(el) && el.value) {
      const { username, password } = extractCredentials(el.form || document);
      if (password) sendSubmitted(username, password);
    }
  }, true);

  document.addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    const btn = e.target && e.target.closest ? e.target.closest('button, input[type="submit"]') : null;
    if (!isSubmitControl(btn)) return;
    const scope = btn.form || (btn.closest ? btn.closest('form') : null) || document;
    const { username, password } = extractCredentials(scope);
    if (password && passEditedByUser) {
      sendSubmitted(username, password);
    }
  }, true);

  window.addEventListener('pagehide', () => {
    if (passEditedByUser && lastPass) {
      sendSubmitted(lastUser, lastPass);
    }
    clearCachedPassword(true);
  }, true);
  window.addEventListener('beforeunload', () => {
    clearCachedPassword(true);
  }, true);
  window.addEventListener('unload', () => {
    clearCachedPassword(true);
  }, true);

  let pillHost = null;
  let pillShadow = null;
  let pillTarget = null;
  let pillRafId = 0;

  const removeAutofillPill = () => {
    if (pillRafId) {
      cancelAnimationFrame(pillRafId);
      pillRafId = 0;
    }
    if (pillHost && pillHost.parentNode) pillHost.parentNode.removeChild(pillHost);
    pillHost = null;
    pillShadow = null;
    pillTarget = null;
  };

  // Pure DOM/attribute classification — zero getComputedStyle / getBoundingClientRect on focusin!
  const classifyAutofillKind = (el) => {
    if (!el || (el.tagName !== 'INPUT' && el.tagName !== 'SELECT')) return null;
    if (el.disabled || el.readOnly || el.hidden) return null;
    const t = (el.type || 'text').toLowerCase();
    if (el.tagName === 'INPUT' && (t === 'hidden' || t === 'submit' || t === 'button' || t === 'reset' || t === 'checkbox' || t === 'radio' || t === 'file' || t === 'search')) return null;
    if (isPasswordInput(el)) return 'password';
    const ac = (el.getAttribute('autocomplete') || '').toLowerCase();
    const hint = `${el.name || ''} ${el.id || ''} ${el.placeholder || ''} ${el.getAttribute('aria-label') || ''}`.toLowerCase();
    if (t === 'email' || ac.includes('username') || isUsernameLike(el)) {
      const rootNode = el.getRootNode ? el.getRootNode() : document;
      const hasPassCandidate = lastFormPresent
        || (el.form && hasPasswordInputCandidate(el.form))
        || hasPasswordInputCandidate(rootNode)
        || (rootNode !== document && hasPasswordInputCandidate(document))
        || Boolean(lastPassEl && lastPassEl.isConnected && !lastPassEl.disabled && !lastPassEl.hidden && isPasswordInput(lastPassEl));
      if (hasPassCandidate) return 'password';
    }
    if (/\bcc-(?:name|number|exp|exp-month|exp-year|csc|type)\b/.test(ac)
      || /(card.?number|cc.?num|credit.?card|debit.?card|cardholder|cvv|cvc|csc|expir|cc-exp|kart.?no|son.?kullanma)/i.test(hint)) {
      return 'card';
    }
    if (/\b(street-address|address-line[12]|postal-code|country|address-level[12]|given-name|family-name|organization)\b/.test(ac)
      || /(street|address|addr1|postal|zip.?code|postcode|city|state|province|country|adres|posta.?kodu|sehir)/i.test(hint)) {
      return 'address';
    }
    return null;
  };

  const sendInlineAutofillRequest = (kind, el) => {
    if (!postMsg || !TOKEN_JSON) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    if (kind !== 'password' && kind !== 'card' && kind !== 'address') return;
    const originEnc = encodeField(location.origin, 256);
    if (typeof originEnc !== 'string') return;
    const r = el && el.getBoundingClientRect ? el.getBoundingClientRect() : { left: 0, top: 0, bottom: 0, width: 0, height: 0 };
    postMsg(
      '{"__aetherToken":' + TOKEN_JSON +
      ',"type":"inline_autofill_request","origin":' + originEnc +
      ',"kind":"' + kind +
      '","rect":{"x":' + Math.round(r.left) +
      ',"top":' + Math.round(r.top) +
      ',"y":' + Math.round(r.bottom) +
      ',"width":' + Math.round(r.width) +
      ',"height":' + Math.round(r.height) + '}}'
    );
  };

  const createAutofillIconSvg = (kind) => {
    const NS = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 16 16');
    svg.setAttribute('width', '14');
    svg.setAttribute('height', '14');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '1.45');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');
    svg.setAttribute('aria-hidden', 'true');
    if (kind === 'card') {
      const rect = document.createElementNS(NS, 'rect');
      rect.setAttribute('x', '1.75');
      rect.setAttribute('y', '3.5');
      rect.setAttribute('width', '12.5');
      rect.setAttribute('height', '9');
      rect.setAttribute('rx', '1.6');
      const line = document.createElementNS(NS, 'path');
      line.setAttribute('d', 'M1.75 6.8h12.5M4.5 9.8h2.5');
      svg.appendChild(rect);
      svg.appendChild(line);
    } else if (kind === 'address') {
      const pin = document.createElementNS(NS, 'path');
      pin.setAttribute('d', 'M8 14s4.25-4.1 4.25-7.25a4.25 4.25 0 1 0-8.5 0C3.75 9.9 8 14 8 14z');
      const dot = document.createElementNS(NS, 'circle');
      dot.setAttribute('cx', '8');
      dot.setAttribute('cy', '6.75');
      dot.setAttribute('r', '1.5');
      svg.appendChild(pin);
      svg.appendChild(dot);
    } else {
      const bow = document.createElementNS(NS, 'circle');
      bow.setAttribute('cx', '5.2');
      bow.setAttribute('cy', '8');
      bow.setAttribute('r', '2.8');
      const shaft = document.createElementNS(NS, 'path');
      shaft.setAttribute('d', 'M8 8h6M11.6 8v2.2M13.6 8v1.6');
      svg.appendChild(bow);
      svg.appendChild(shaft);
    }
    return svg;
  };

  const mountAutofillPill = (el, kind) => {
    if (!el || !el.isConnected || !kind) { removeAutofillPill(); return; }
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    if (document.fullscreenElement || document.webkitFullscreenElement) { removeAutofillPill(); return; }
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden') { removeAutofillPill(); return; }
    const r = el.getBoundingClientRect();
    if (!r || r.width < 32 || r.height < 14) { removeAutofillPill(); return; }

    removeAutofillPill();
    pillTarget = el;
    pillHost = document.createElement('div');
    pillHost.style.cssText = 'position:fixed;z-index:2147483647;top:0;left:0;pointer-events:none;';
    pillShadow = pillHost.attachShadow({ mode: 'closed' });

    const pillWidth = 28;
    const pillHeight = 22;
    const isRtl = style.direction === 'rtl';
    const isPassField = kind === 'password' && (el.type || '').toLowerCase() === 'password';
    const padRight = parseFloat(style.paddingRight) || 0;
    const padLeft = parseFloat(style.paddingLeft) || 0;
    // Leave clear breathing room for built-in browser/site password reveal eye icons.
    const edgeOffset = isPassField && r.width >= 92
      ? Math.min(44, Math.max(32, (isRtl ? padLeft : padRight) + 4))
      : 6;
    const rawLeft = isRtl ? r.left + edgeOffset : r.right - pillWidth - edgeOffset;
    const minLeft = Math.max(4, r.left + 4);
    const maxLeft = Math.min(window.innerWidth - pillWidth - 4, r.right - pillWidth - 4);
    const top = Math.max(4, Math.min(window.innerHeight - pillHeight - 4, r.top + (r.height - pillHeight) / 2));
    const left = maxLeft >= minLeft ? Math.max(minLeft, Math.min(maxLeft, rawLeft)) : Math.max(4, Math.min(window.innerWidth - pillWidth - 4, rawLeft));

    const label = kind === 'card' ? 'Aether Card Autofill' : (kind === 'address' ? 'Aether Address Autofill' : 'Aether Autofill');
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.setAttribute('aria-label', label);
    btn.setAttribute('title', label);
    btn.style.cssText = `position:fixed;top:${Math.round(top)}px;left:${Math.round(left)}px;width:${pillWidth}px;height:${pillHeight}px;padding:0;pointer-events:auto;border-radius:6px;border:1px solid rgba(129,140,248,0.42);background:rgba(18,21,31,0.9);color:#c7d2fe;cursor:pointer;box-shadow:0 3px 10px rgba(0,0,0,0.32);display:inline-flex;align-items:center;justify-content:center;backdrop-filter:blur(8px);transition:background 120ms ease,border-color 120ms ease,color 120ms ease;`;
    btn.appendChild(createAutofillIconSvg(kind));
    btn.onmouseenter = () => {
      btn.style.background = 'rgba(49,46,129,0.95)';
      btn.style.borderColor = 'rgba(165,180,252,0.72)';
      btn.style.color = '#eef2ff';
    };
    btn.onmouseleave = () => {
      btn.style.background = 'rgba(18,21,31,0.9)';
      btn.style.borderColor = 'rgba(129,140,248,0.42)';
      btn.style.color = '#c7d2fe';
    };
    btn.onmousedown = (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      sendInlineAutofillRequest(kind, el);
    };

    pillShadow.appendChild(btn);
    (document.documentElement || document.body).appendChild(pillHost);
  };

  const showAutofillPill = (el, kind) => {
    removeAutofillPill();
    if (!el || !kind) return;
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    pillTarget = el;
    // Defer layout reads (getComputedStyle / getBoundingClientRect) to the next animation frame
    // so focusin never forces synchronous style/layout reflow.
    pillRafId = requestAnimationFrame(() => {
      pillRafId = 0;
      if (pillTarget !== el || !el.isConnected) return;
      mountAutofillPill(el, kind);
    });
  };

  document.addEventListener('focusin', (e) => {
    if (!e.isTrusted) return;
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    const kind = classifyAutofillKind(el);
    if (!kind) {
      removeAutofillPill();
      return;
    }
    showAutofillPill(el, kind);
    if (kind !== 'password') return;
    if (location.protocol === 'http:' || location.protocol === 'https:') {
      lastDetectedHref = location.href;
      lastFormPresent = true;
    }
    const now = Date.now();
    if (now - lastFocusNotifyAt > 1200) {
      lastFocusNotifyAt = now;
      sendSimple('field-focused');
    }
  }, true);

  document.addEventListener('focusout', (e) => {
    const el = (e.composedPath && e.composedPath()[0]) || e.target;
    if (isPasswordInput(el)) {
      if (lastPassBlurTimer) clearTimeout(lastPassBlurTimer);
      lastPassBlurTimer = setTimeout(() => {
        clearCachedPassword(true);
      }, 250);
    }
    setTimeout(() => {
      const active = document.activeElement;
      if (!active || active !== pillTarget) {
        removeAutofillPill();
      }
    }, 40);
  }, true);
  window.addEventListener('scroll', removeAutofillPill, true);
  window.addEventListener('resize', removeAutofillPill, true);
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') removeAutofillPill(); }, true);

  const scanForPasswordForm = () => {
    if (location.protocol !== 'http:' && location.protocol !== 'https:') return;
    const href = location.href;
    const hasPass = hasVisiblePasswordInput(document)
      || Boolean(lastPassEl && lastPassEl.isConnected && isPasswordInput(lastPassEl) && isVisible(lastPassEl));
    if (!hasPass) {
      lastFormPresent = false;
      return;
    }
    if (lastDetectedHref === href && lastFormPresent) return;
    lastDetectedHref = href;
    lastFormPresent = true;
    sendSimple('form-detected');
  };

  const onSpaNavigate = () => {
    if (passEditedByUser && lastPass) {
      sendSubmitted(lastUser, lastPass);
    }
    clearCachedPassword(true);
    lastDetectedHref = '';
    lastFormPresent = false;
    setTimeout(scanForPasswordForm, 80);
  };

  try {
    const origPush = history.pushState;
    if (typeof origPush === 'function') {
      history.pushState = function (...args) {
        const ret = origPush.apply(this, args);
        onSpaNavigate();
        return ret;
      };
    }
    const origReplace = history.replaceState;
    if (typeof origReplace === 'function') {
      history.replaceState = function (...args) {
        const ret = origReplace.apply(this, args);
        onSpaNavigate();
        return ret;
      };
    }
  } catch (_) {}
  window.addEventListener('popstate', onSpaNavigate);
  window.addEventListener('hashchange', onSpaNavigate);

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', scanForPasswordForm, { once: true });
  } else {
    scanForPasswordForm();
  }
})()
