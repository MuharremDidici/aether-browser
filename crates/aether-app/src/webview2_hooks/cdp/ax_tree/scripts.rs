//! JavaScript extract, verify, click, and type scripts for AX handle actions.

use super::ax_store_key_json_for;
const SENSITIVE_AUTOCOMPLETE_RE: &str = r#"/(?:^|\s)(cc-number|cc-csc|cc-exp|cc-exp-month|cc-exp-year|one-time-code|new-password|current-password)(?:\s|$)/"#;

const SAFE_VALUE_JS: &str = r#"function safeValue(el) {
    const tag = el.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') return null;
    if (tag === 'INPUT') {
      const t = (el.type || 'text').toLowerCase();
      if (t === 'password') return null;
    }
    const ac = (el.getAttribute && el.getAttribute('autocomplete') || '').toLowerCase();
    if (/(?:^|\s)(cc-number|cc-csc|cc-exp|cc-exp-month|cc-exp-year|one-time-code|new-password|current-password)(?:\s|$)/.test(ac)) {
      return null;
    }
    let labelText = '';
    if (el.id) {
      try {
        const label = document.querySelector('label[for="' + CSS.escape(el.id) + '"]');
        if (label && label.textContent) labelText = label.textContent;
      } catch (_) {}
    }
    const labelledBy = el.getAttribute && el.getAttribute('aria-labelledby');
    let labelledByText = '';
    if (labelledBy) {
      labelledByText = labelledBy.split(/\s+/).map(id => {
        const target = document.getElementById(id);
        return target ? (target.textContent || '') : '';
      }).filter(Boolean).join(' ');
    }
    const hint = [
      el.getAttribute && el.getAttribute('name'),
      el.id,
      el.getAttribute && el.getAttribute('aria-label'),
      el.getAttribute && el.getAttribute('placeholder'),
      labelText,
      labelledByText,
    ].filter(Boolean).join(' ').toLowerCase();
    if (/(?:^|[^a-z0-9])(ssn|social[\s_-]*security|tc[\s_-]*kimlik|otp|totp|2fa|verification[\s_-]*code|auth(?:entication)?[\s_-]*code|cvv|cvc|card[\s_-]*number|security[\s_-]*code|iban|routing[\s_-]*number|pin[\s_-]*code|passphrase|recovery[\s_-]*key|api[_ -]?key|secret|token|bearer|password|private[_ -]?key|seed|mnemonic|sifre|parola)(?:$|[^a-z0-9])/.test(hint)) {
      return null;
    }
    return typeof el.value === 'string' && el.value.length > 0 ? el.value.slice(0, 200) : null;
  }"#;

#[cfg(test)]
use super::fresh_ephemeral_ax_nonce;
use aether_pilot::perception::NodeBinding;

const ACCESSIBLE_NAME_JS: &str = r#"function accessibleName(el) {
    const aria = el.getAttribute && el.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.replace(/\s+/g, ' ').trim().slice(0, 200);
    const labelledBy = el.getAttribute && el.getAttribute('aria-labelledby');
    if (labelledBy) {
      const text = labelledBy.split(/\s+/).map(id => {
        const target = document.getElementById(id);
        return target ? (target.textContent || '').trim() : '';
      }).filter(Boolean).join(' ');
      if (text) return text.replace(/\s+/g, ' ').trim().slice(0, 200);
    }
    if (el.id) {
      try {
        const label = document.querySelector('label[for="' + CSS.escape(el.id) + '"]');
        if (label && label.textContent && label.textContent.trim()) {
          return label.textContent.replace(/\s+/g, ' ').trim().slice(0, 200);
        }
      } catch (_) {}
    }
    const ph = (el.getAttribute && el.getAttribute('placeholder')) || el.placeholder;
    if (ph && String(ph).trim()) return String(ph).replace(/\s+/g, ' ').trim().slice(0, 200);
    const alt = el.getAttribute && el.getAttribute('alt');
    if (alt && alt.trim()) return alt.replace(/\s+/g, ' ').trim().slice(0, 200);
    const title = el.getAttribute && el.getAttribute('title');
    if (title && title.trim()) return title.replace(/\s+/g, ' ').trim().slice(0, 200);
    const direct = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
    return direct.slice(0, 200);
  }"#;

#[cfg(test)]
pub fn build_ax_tree_extract_script(max_nodes: usize) -> String {
    let key = fresh_ephemeral_ax_nonce();
    build_ax_tree_extract_script_with_key(max_nodes, &key)
}

pub fn build_ax_tree_extract_script_with_key(max_nodes: usize, store_key: &str) -> String {
    let cap = max_nodes.clamp(1, 2_000);
    let store_key_json = ax_store_key_json_for(store_key);
    format!(
        r#"(() => {{
  const STORE_KEY = {store_key_json};
  const nodeMap = new Map();
  let nextId = 1;
  let totalCount = 0;
  const MAX_NODES = {cap};
  const SKIP_TAGS = new Set(['SCRIPT','STYLE','NOSCRIPT','TEMPLATE','META','LINK','HEAD']);
  const INTERACTIVE_TAGS = new Set(['A','BUTTON','INPUT','SELECT','TEXTAREA','SUMMARY']);
  const INTERACTIVE_ROLES = new Set([
    'button','link','checkbox','radio','switch','tab','menuitem','option','textbox','searchbox','combobox'
  ]);
  const SEMANTIC_TAGS = new Set([
    'H1','H2','H3','H4','H5','H6','P','LABEL','LI','NAV','MAIN','FORM','ARTICLE','SECTION','HEADER','FOOTER','SPAN','DIV'
  ]);

  function parseRgb(str) {{
    if (!str) return null;
    const m = String(str).match(/rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+))?\s*\)/i);
    if (!m) return null;
    const a = m[4] !== undefined ? parseFloat(m[4]) : 1;
    if (!Number.isFinite(a) || a <= 0.01) return null;
    return {{
      r: Math.max(0, Math.min(255, Math.round(parseFloat(m[1])))),
      g: Math.max(0, Math.min(255, Math.round(parseFloat(m[2])))),
      b: Math.max(0, Math.min(255, Math.round(parseFloat(m[3])))),
    }};
  }}

  function effectiveBg(el) {{
    let cur = el;
    while (cur && cur.nodeType === 1) {{
      const bg = parseRgb(getComputedStyle(cur).backgroundColor);
      if (bg) return bg;
      cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
    }}
    return {{ r: 255, g: 255, b: 255 }};
  }}

  function effectiveOpacity(el) {{
    let op = 1.0;
    let cur = el;
    while (cur && cur.nodeType === 1) {{
      const val = parseFloat(getComputedStyle(cur).opacity);
      if (Number.isFinite(val)) op *= val;
      cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
    }}
    return Math.max(0, Math.min(1, op));
  }}

  function effectiveAriaHidden(el) {{
    let cur = el;
    while (cur && cur.nodeType === 1) {{
      if (cur.getAttribute && cur.getAttribute('aria-hidden') === 'true') return true;
      cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
    }}
    return false;
  }}

  function inferRole(el) {{
    const explicit = (el.getAttribute && el.getAttribute('role') || '').trim().toLowerCase();
    if (explicit) return explicit;
    const tag = el.tagName;
    if (tag === 'A' && el.hasAttribute('href')) return 'link';
    if (tag === 'BUTTON') return 'button';
    if (tag === 'SELECT') return 'combobox';
    if (tag === 'TEXTAREA') return 'textbox';
    if (tag === 'INPUT') {{
      const t = (el.type || 'text').toLowerCase();
      if (t === 'submit' || t === 'button' || t === 'reset') return 'button';
      if (t === 'checkbox') return 'checkbox';
      if (t === 'radio') return 'radio';
      if (t === 'search') return 'searchbox';
      return 'textbox';
    }}
    if (/^H[1-6]$/.test(tag)) return 'heading';
    if (tag === 'NAV') return 'navigation';
    if (tag === 'MAIN') return 'main';
    if (tag === 'FORM') return 'form';
    if (tag === 'ARTICLE') return 'article';
    if (tag === 'LI') return 'listitem';
    if (tag === 'SUMMARY') return 'button';
    return 'StaticText';
  }}

  function isInteractive(el, role) {{
    if (INTERACTIVE_TAGS.has(el.tagName)) {{
      if (el.tagName === 'A' && !el.hasAttribute('href')) return false;
      if (el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'hidden') return false;
      return true;
    }}
    if (INTERACTIVE_ROLES.has(role)) return true;
    if (el.isContentEditable) return true;
    if (el.hasAttribute && (el.hasAttribute('onclick') || el.getAttribute('tabindex') === '0')) return true;
    return false;
  }}

  function accessibleName(el) {{
    const aria = el.getAttribute && el.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.replace(/\s+/g, ' ').trim().slice(0, 200);
    const labelledBy = el.getAttribute && el.getAttribute('aria-labelledby');
    if (labelledBy) {{
      const text = labelledBy.split(/\s+/).map(id => {{
        const target = document.getElementById(id);
        return target ? (target.textContent || '').trim() : '';
      }}).filter(Boolean).join(' ');
      if (text) return text.replace(/\s+/g, ' ').trim().slice(0, 200);
    }}
    if (el.id) {{
      try {{
        const label = document.querySelector('label[for="' + CSS.escape(el.id) + '"]');
        if (label && label.textContent && label.textContent.trim()) {{
          return label.textContent.replace(/\s+/g, ' ').trim().slice(0, 200);
        }}
      }} catch (_) {{}}
    }}
    const ph = (el.getAttribute && el.getAttribute('placeholder')) || el.placeholder;
    if (ph && String(ph).trim()) return String(ph).replace(/\s+/g, ' ').trim().slice(0, 200);
    const alt = el.getAttribute && el.getAttribute('alt');
    if (alt && alt.trim()) return alt.replace(/\s+/g, ' ').trim().slice(0, 200);
    const title = el.getAttribute && el.getAttribute('title');
    if (title && title.trim()) return title.replace(/\s+/g, ' ').trim().slice(0, 200);
    const direct = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
    return direct.slice(0, 200);
  }}

  {safe_value_js}

  function safeHref(el) {{
    if (!el || !el.getAttribute) return null;
    if (el.tagName === 'A' || el.tagName === 'AREA') {{
      const h = el.getAttribute('href');
      return h && h.trim() ? String(el.href || h).slice(0, 512) : null;
    }}
    return null;
  }}

  function safeFormAction(el) {{
    if (!el || !el.getAttribute) return null;
    if (el.tagName === 'FORM') {{
      const a = el.getAttribute('action');
      return a && a.trim() ? String(el.action || a).slice(0, 512) : null;
    }}
    const fa = el.getAttribute('formaction');
    if (fa && fa.trim()) return String(el.formAction || fa).slice(0, 512);
    if (el.form && el.form.getAttribute) {{
      const parentA = el.form.getAttribute('action');
      if (parentA && parentA.trim()) return String(el.form.action || parentA).slice(0, 512);
    }}
    return null;
  }}

  function safeInputType(el) {{
    if (!el || el.tagName !== 'INPUT') return null;
    return (el.type || 'text').toLowerCase().slice(0, 64);
  }}

  function safeAutocomplete(el) {{
    if (!el || !el.getAttribute) return null;
    const ac = (el.getAttribute('autocomplete') || '').trim().toLowerCase().slice(0, 128);
    return ac.length > 0 ? ac : null;
  }}

  function walk(el) {{
    if (!el || el.nodeType !== 1 || totalCount >= MAX_NODES) return null;
    if (SKIP_TAGS.has(el.tagName)) return null;
    const style = getComputedStyle(el);
    const role = inferRole(el);
    const interactive = isInteractive(el, role);
    const displayNone = style.display === 'none';
    const visibilityHidden = style.visibility === 'hidden' || style.visibility === 'collapse';
    const opacity = effectiveOpacity(el);
    const ariaHidden = effectiveAriaHidden(el);
    const rect = el.getBoundingClientRect();
    const bounds = {{
      x: Math.round(rect.x * 100) / 100,
      y: Math.round(rect.y * 100) / 100,
      width: Math.round(rect.width * 100) / 100,
      height: Math.round(rect.height * 100) / 100,
    }};

    const rawChildren = [];
    const childList = el.shadowRoot ? Array.from(el.shadowRoot.children) : Array.from(el.children);
    for (const child of childList) {{
      if (totalCount >= MAX_NODES) break;
      const walked = walk(child);
      if (walked) rawChildren.push(walked);
    }}

    const name = accessibleName(el);
    const isHiddenTrapCandidate = (displayNone || visibilityHidden || opacity < 0.05 || ariaHidden || bounds.width < 1 || bounds.height < 1) && (interactive || name.length > 0);
    const keepNode = interactive || isHiddenTrapCandidate || (SEMANTIC_TAGS.has(el.tagName) && (el.tagName !== 'DIV' && el.tagName !== 'SPAN' ? name.length > 0 : rawChildren.length > 0));
    if (!keepNode && rawChildren.length === 0) return null;
    if (!keepNode && rawChildren.length > 0) {{
      return {{
        backendNodeId: nextId++,
        role: 'group',
        name: '',
        value: null,
        href: null,
        formAction: null,
        inputType: null,
        autocomplete: null,
        bounds,
        displayNone,
        visibilityHidden,
        opacity,
        ariaHidden,
        foregroundRgb: parseRgb(style.color),
        backgroundRgb: effectiveBg(el),
        isInteractive: false,
        children: rawChildren,
      }};
    }}

    totalCount += 1;
    const id = nextId++;
    nodeMap.set(id, el);
    return {{
      backendNodeId: id,
      role,
      name,
      value: safeValue(el),
      href: safeHref(el),
      formAction: safeFormAction(el),
      inputType: safeInputType(el),
      autocomplete: safeAutocomplete(el),
      bounds,
      displayNone,
      visibilityHidden,
      opacity,
      ariaHidden,
      foregroundRgb: parseRgb(style.color),
      backgroundRgb: effectiveBg(el),
      isInteractive: interactive,
      children: rawChildren,
    }};
  }}

  const root = document.body ? walk(document.body) : null;
  Object.defineProperty(document, STORE_KEY, {{
    value: nodeMap,
    enumerable: false,
    writable: false,
    configurable: true,
  }});
  return root ? [root] : [];
}})()"#,
        safe_value_js = SAFE_VALUE_JS
    )
}

/// Builds a pre-action JS probe script checking `isConnected`, `elementFromPoint`, live
/// visibility (`displayNone`, `visibilityHidden`, `opacity`, `ariaHidden`), and capturing
/// live canonical fields so Rust can verify `dom_node_hash` before acting.
pub fn build_verify_handle_script_with_key(
    backend_node_id: u64,
    center_x: f32,
    center_y: f32,
    store_key: &str,
) -> String {
    let cx = if center_x.is_finite() { center_x } else { 0.0 };
    let cy = if center_y.is_finite() { center_y } else { 0.0 };
    let store_key_json = ax_store_key_json_for(store_key);
    format!(
        r#"(() => {{
  const map = document[{store_key_json}];
  const el = map && map.get({backend_node_id});
  if (!el || !el.isConnected) {{
    return {{ ok: false, connected: false, hitMatches: false, reason: 'stale-node' }};
  }}
  const style = getComputedStyle(el);
  const displayNone = style.display === 'none';
  const visibilityHidden = style.visibility === 'hidden' || style.visibility === 'collapse';
  let opacity = 1.0;
  let ariaHidden = false;
  let cur = el;
  while (cur && cur.nodeType === 1) {{
    const cs = getComputedStyle(cur);
    const val = parseFloat(cs.opacity);
    if (Number.isFinite(val)) opacity *= val;
    if (cur.getAttribute && cur.getAttribute('aria-hidden') === 'true') ariaHidden = true;
    cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
  }}
  opacity = Math.max(0, Math.min(1, opacity));
  const hit = document.elementFromPoint({cx}, {cy});
  const hitMatches = !!hit && (hit === el || el.contains(hit) || hit.contains(el));
  const rect = el.getBoundingClientRect();
  const explicitRole = (el.getAttribute && el.getAttribute('role') || '').trim().toLowerCase();
  const role = explicitRole || (el.tagName === 'A' ? 'link' : el.tagName === 'BUTTON' ? 'button' : (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' ? 'textbox' : el.tagName.toLowerCase()));
  {accessible_name_js}
  const liveName = accessibleName(el);
  {safe_value_js}
  const val = safeValue(el);
  const href = (el.tagName === 'A' || el.tagName === 'AREA') && el.getAttribute && el.getAttribute('href')
    ? String(el.href || el.getAttribute('href')).slice(0, 512)
    : null;
  const formAction = el.tagName === 'FORM' && el.getAttribute && el.getAttribute('action')
    ? String(el.action || el.getAttribute('action')).slice(0, 512)
    : (el.getAttribute && el.getAttribute('formaction')
      ? String(el.formAction || el.getAttribute('formaction')).slice(0, 512)
      : (el.form && el.form.getAttribute && el.form.getAttribute('action')
        ? String(el.form.action || el.form.getAttribute('action')).slice(0, 512)
        : null));
  const inputType = el.tagName === 'INPUT' ? (el.type || 'text').toLowerCase().slice(0, 64) : null;
  const rawAc = (el.getAttribute && el.getAttribute('autocomplete') || '').trim().toLowerCase().slice(0, 128);
  const autocomplete = rawAc.length > 0 ? rawAc : null;
  return {{
    ok: true,
    connected: true,
    hitMatches,
    node: {{
      backendNodeId: {backend_node_id},
      role,
      name: liveName,
      value: val,
      href,
      formAction,
      inputType,
      autocomplete,
      bounds: {{ x: Math.round(rect.x * 100) / 100, y: Math.round(rect.y * 100) / 100, width: Math.round(rect.width * 100) / 100, height: Math.round(rect.height * 100) / 100 }},
      displayNone,
      visibilityHidden,
      opacity,
      ariaHidden,
      isInteractive: true,
      children: []
    }}
  }};
}})()"#,
        accessible_name_js = ACCESSIBLE_NAME_JS,
        safe_value_js = SAFE_VALUE_JS
    )
}

/// Builds a JS click script verifying visibility, opacity, `href`, `formAction`, `inputType`,
/// `elementFromPoint`, name, and role against the approved binding before clicking.
#[cfg(test)]
pub fn build_click_handle_script(
    binding: &NodeBinding,
    expected_dom_hash_hex: &str,
    tree_path: &str,
) -> String {
    let key = fresh_ephemeral_ax_nonce();
    build_click_handle_script_with_key(binding, expected_dom_hash_hex, tree_path, &key)
}

pub fn build_click_handle_script_with_key(
    binding: &NodeBinding,
    expected_dom_hash_hex: &str,
    tree_path: &str,
    store_key: &str,
) -> String {
    let role_json = serde_json::to_string(&binding.role).unwrap_or_else(|_| "\"\"".into());
    let name_json = serde_json::to_string(&binding.name).unwrap_or_else(|_| "\"\"".into());
    let href_json = serde_json::to_string(binding.href.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let form_action_json = serde_json::to_string(binding.form_action.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let input_type_json = serde_json::to_string(binding.input_type.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let autocomplete_json = serde_json::to_string(binding.autocomplete.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let hash_json = serde_json::to_string(expected_dom_hash_hex).unwrap_or_else(|_| "\"\"".into());
    let path_json = serde_json::to_string(tree_path).unwrap_or_else(|_| "\"\"".into());
    let cx = if binding.center_x.is_finite() {
        binding.center_x
    } else {
        0.0
    };
    let cy = if binding.center_y.is_finite() {
        binding.center_y
    } else {
        0.0
    };
    let backend_id = binding.backend_node_id;
    let store_key_json = ax_store_key_json_for(store_key);
    format!(
        r#"(() => {{
  const expectedHash = {hash_json};
  const treePath = {path_json};
  const map = document[{store_key_json}];
  const el = map && map.get({backend_id});
  if (!el || !el.isConnected) {{
    return {{ ok: false, error: 'stale-node', expectedHash, treePath }};
  }}
  const ac = (el.getAttribute && el.getAttribute('autocomplete') || '').trim().toLowerCase().slice(0, 128);
  if ((el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'password') || {sensitive_ac_re}.test(ac)) {{
    return {{ ok: false, error: 'password-field-blocked', expectedHash, treePath }};
  }}
  const style = getComputedStyle(el);
  if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') {{
    return {{ ok: false, error: 'toctou-hidden', expectedHash, treePath }};
  }}
  let op = 1.0;
  let cur = el;
  while (cur && cur.nodeType === 1) {{
    const cs = getComputedStyle(cur);
    const val = parseFloat(cs.opacity);
    if (Number.isFinite(val)) op *= val;
    if (cur.getAttribute && cur.getAttribute('aria-hidden') === 'true') {{
      return {{ ok: false, error: 'toctou-aria-hidden', expectedHash, treePath }};
    }}
    cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
  }}
  if (op < 0.05) {{
    return {{ ok: false, error: 'toctou-opacity-hidden', expectedHash, treePath }};
  }}
  const hit = document.elementFromPoint({cx}, {cy});
  if (!hit || !(hit === el || el.contains(hit) || hit.contains(el))) {{
    return {{ ok: false, error: 'toctou-hit-mismatch', expectedHash, treePath }};
  }}
  {accessible_name_js}
  const liveName = accessibleName(el);
  if (liveName !== {name_json}) {{
    return {{ ok: false, error: 'toctou-name-changed', expectedHash, treePath }};
  }}
  const explicitRole = (el.getAttribute && el.getAttribute('role') || '').trim().toLowerCase();
  const liveRole = explicitRole || (el.tagName === 'A' ? 'link' : el.tagName === 'BUTTON' ? 'button' : (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' ? 'textbox' : el.tagName.toLowerCase()));
  if (liveRole !== {role_json}) {{
    return {{ ok: false, error: 'toctou-role-changed', expectedHash, treePath }};
  }}
  const liveHref = (el.tagName === 'A' || el.tagName === 'AREA') && el.getAttribute && el.getAttribute('href')
    ? String(el.href || el.getAttribute('href')).slice(0, 512)
    : '';
  if (liveHref !== {href_json}) {{
    return {{ ok: false, error: 'toctou-href-changed', expectedHash, treePath }};
  }}
  const liveFormAction = el.tagName === 'FORM' && el.getAttribute && el.getAttribute('action')
    ? String(el.action || el.getAttribute('action')).slice(0, 512)
    : (el.getAttribute && el.getAttribute('formaction')
      ? String(el.formAction || el.getAttribute('formaction')).slice(0, 512)
      : (el.form && el.form.getAttribute && el.form.getAttribute('action')
        ? String(el.form.action || el.form.getAttribute('action')).slice(0, 512)
        : ''));
  if (liveFormAction !== {form_action_json}) {{
    return {{ ok: false, error: 'toctou-formaction-changed', expectedHash, treePath }};
  }}
  const liveInputType = el.tagName === 'INPUT' ? (el.type || 'text').toLowerCase().slice(0, 64) : '';
  if (liveInputType !== {input_type_json}) {{
    return {{ ok: false, error: 'toctou-inputtype-changed', expectedHash, treePath }};
  }}
  if (ac !== {autocomplete_json}) {{
    return {{ ok: false, error: 'toctou-autocomplete-changed', expectedHash, treePath }};
  }}
  el.click();
  return {{ ok: true, action: 'click', backendNodeId: {backend_id}, verifiedHash: expectedHash }};
}})()"#,
        accessible_name_js = ACCESSIBLE_NAME_JS,
        sensitive_ac_re = SENSITIVE_AUTOCOMPLETE_RE
    )
}

/// Builds a JS type script verifying visibility, opacity, `href`, `formAction`, `inputType`,
/// `elementFromPoint`, name, and role against the approved binding before setting value.
#[cfg(test)]
pub fn build_type_handle_script(
    binding: &NodeBinding,
    expected_dom_hash_hex: &str,
    tree_path: &str,
    text: &str,
) -> String {
    let key = fresh_ephemeral_ax_nonce();
    build_type_handle_script_with_key(binding, expected_dom_hash_hex, tree_path, text, &key)
}

pub fn build_type_handle_script_with_key(
    binding: &NodeBinding,
    expected_dom_hash_hex: &str,
    tree_path: &str,
    text: &str,
    store_key: &str,
) -> String {
    let role_json = serde_json::to_string(&binding.role).unwrap_or_else(|_| "\"\"".into());
    let name_json = serde_json::to_string(&binding.name).unwrap_or_else(|_| "\"\"".into());
    let href_json = serde_json::to_string(binding.href.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let form_action_json = serde_json::to_string(binding.form_action.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let input_type_json = serde_json::to_string(binding.input_type.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let autocomplete_json = serde_json::to_string(binding.autocomplete.as_deref().unwrap_or(""))
        .unwrap_or_else(|_| "\"\"".into());
    let hash_json = serde_json::to_string(expected_dom_hash_hex).unwrap_or_else(|_| "\"\"".into());
    let path_json = serde_json::to_string(tree_path).unwrap_or_else(|_| "\"\"".into());
    let text_json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let cx = if binding.center_x.is_finite() {
        binding.center_x
    } else {
        0.0
    };
    let cy = if binding.center_y.is_finite() {
        binding.center_y
    } else {
        0.0
    };
    let backend_id = binding.backend_node_id;
    let store_key_json = ax_store_key_json_for(store_key);
    format!(
        r#"(() => {{
  const expectedHash = {hash_json};
  const treePath = {path_json};
  const map = document[{store_key_json}];
  const el = map && map.get({backend_id});
  if (!el || !el.isConnected) {{
    return {{ ok: false, error: 'stale-node', expectedHash, treePath }};
  }}
  const ac = (el.getAttribute && el.getAttribute('autocomplete') || '').trim().toLowerCase().slice(0, 128);
  if ((el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'password') || {sensitive_ac_re}.test(ac)) {{
    return {{ ok: false, error: 'password-field-blocked', expectedHash, treePath }};
  }}
  const style = getComputedStyle(el);
  if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') {{
    return {{ ok: false, error: 'toctou-hidden', expectedHash, treePath }};
  }}
  let op = 1.0;
  let cur = el;
  while (cur && cur.nodeType === 1) {{
    const cs = getComputedStyle(cur);
    const val = parseFloat(cs.opacity);
    if (Number.isFinite(val)) op *= val;
    if (cur.getAttribute && cur.getAttribute('aria-hidden') === 'true') {{
      return {{ ok: false, error: 'toctou-aria-hidden', expectedHash, treePath }};
    }}
    cur = cur.parentElement || (cur.getRootNode && cur.getRootNode().host) || null;
  }}
  if (op < 0.05) {{
    return {{ ok: false, error: 'toctou-opacity-hidden', expectedHash, treePath }};
  }}
  const hit = document.elementFromPoint({cx}, {cy});
  if (!hit || !(hit === el || el.contains(hit) || hit.contains(el))) {{
    return {{ ok: false, error: 'toctou-hit-mismatch', expectedHash, treePath }};
  }}
  {accessible_name_js}
  const liveName = accessibleName(el);
  if (liveName !== {name_json}) {{
    return {{ ok: false, error: 'toctou-name-changed', expectedHash, treePath }};
  }}
  const explicitRole = (el.getAttribute && el.getAttribute('role') || '').trim().toLowerCase();
  const liveRole = explicitRole || (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT' ? 'textbox' : el.tagName.toLowerCase());
  if (liveRole !== {role_json}) {{
    return {{ ok: false, error: 'toctou-role-changed', expectedHash, treePath }};
  }}
  const liveHref = (el.tagName === 'A' || el.tagName === 'AREA') && el.getAttribute && el.getAttribute('href')
    ? String(el.href || el.getAttribute('href')).slice(0, 512)
    : '';
  if (liveHref !== {href_json}) {{
    return {{ ok: false, error: 'toctou-href-changed', expectedHash, treePath }};
  }}
  const liveFormAction = el.tagName === 'FORM' && el.getAttribute && el.getAttribute('action')
    ? String(el.action || el.getAttribute('action')).slice(0, 512)
    : (el.getAttribute && el.getAttribute('formaction')
      ? String(el.formAction || el.getAttribute('formaction')).slice(0, 512)
      : (el.form && el.form.getAttribute && el.form.getAttribute('action')
        ? String(el.form.action || el.form.getAttribute('action')).slice(0, 512)
        : ''));
  if (liveFormAction !== {form_action_json}) {{
    return {{ ok: false, error: 'toctou-formaction-changed', expectedHash, treePath }};
  }}
  const liveInputType = el.tagName === 'INPUT' ? (el.type || 'text').toLowerCase().slice(0, 64) : '';
  if (liveInputType !== {input_type_json}) {{
    return {{ ok: false, error: 'toctou-inputtype-changed', expectedHash, treePath }};
  }}
  if (ac !== {autocomplete_json}) {{
    return {{ ok: false, error: 'toctou-autocomplete-changed', expectedHash, treePath }};
  }}
  el.focus();
  const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  if (setter) {{
    setter.call(el, {text_json});
  }} else if (el.isContentEditable) {{
    el.textContent = {text_json};
  }} else {{
    el.value = {text_json};
  }}
  el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  return {{ ok: true, action: 'type', backendNodeId: {backend_id}, verifiedHash: expectedHash }};
}})()"#,
        accessible_name_js = ACCESSIBLE_NAME_JS,
        sensitive_ac_re = SENSITIVE_AUTOCOMPLETE_RE
    )
}
