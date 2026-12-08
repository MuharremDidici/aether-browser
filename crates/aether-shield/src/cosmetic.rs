//! Cosmetic CSS hiding, uBO `##+js(...)` scriptlet assembly, generic HTML5 video ad-skipper,
//! and cached wildcard/anti-fingerprinting script generation.

use std::collections::HashSet;

use crate::{normalize_hostname, scriptlets, EffectivePolicy, ShieldEngine};

impl ShieldEngine {
    pub(crate) fn rebuild_script_caches(&mut self) {
        if !self.config.enabled {
            self.cached_anti_fp_script.clear();
            self.cached_wildcard_cosmetic_script.clear();
            return;
        }
        let excluded = self.anti_fp_excluded_hosts();
        self.cached_anti_fp_script =
            scriptlets::build_anti_fingerprint_script_with_exclusions(self.session_seed, &excluded);
        self.cached_wildcard_cosmetic_script = self.build_cosmetic_script_uncached("*");
    }

    fn build_cosmetic_style_js(
        element_id: &str,
        selectors: &[String],
        excluded_cosmetic_json: &str,
    ) -> String {
        let mut css_chunks: Vec<String> = Vec::new();
        for chunk in selectors.chunks(200) {
            if !chunk.is_empty() {
                css_chunks.push(format!(
                    "{} {{ display: none !important; visibility: hidden !important; height: 0 !important; min-height: 0 !important; }}",
                    chunk.join(", ")
                ));
            }
        }
        let css_rule = css_chunks.join("\n");
        let css_json = serde_json::to_string(&css_rule).unwrap_or_else(|_| "\"\"".into());
        let id_json =
            serde_json::to_string(element_id).unwrap_or_else(|_| "\"aether-cosmetic-shield\"".into());
        format!(
            r#"(function(){{
  try {{
    if (document.contentType && !document.contentType.includes('html')) return;
    var excluded = {excluded_cosmetic_json};
    if (excluded.length > 0) {{
      var h = ((location && location.hostname) || '').toLowerCase();
      for (var i = 0; i < excluded.length; i++) {{
        var d = excluded[i];
        if (h === d || (h.length > d.length && h.endsWith('.' + d))) return;
      }}
    }}
    var css = {css_json};
    var inject = function() {{
      try {{
        var el = document.getElementById({id_json});
        if (el) {{ el.textContent = css; return; }}
        var style = document.createElement('style');
        style.id = {id_json};
        style.textContent = css;
        (document.head || document.documentElement).appendChild(style);
      }} catch (_) {{}}
    }};
    if (document.head || document.documentElement) inject();
    else document.addEventListener('DOMContentLoaded', inject, {{ once: true }});
  }} catch (_) {{}}
}})();"#
        )
    }

    fn collect_site_cosmetic_resources(
        &self,
        url: &str,
        policy: EffectivePolicy,
    ) -> (Vec<String>, HashSet<String>, bool, HashSet<String>, Vec<String>) {
        let mut selectors: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut generichide = false;
        let mut exceptions: HashSet<String> = HashSet::new();
        let mut scriptlet_blocks: Vec<String> = Vec::new();

        if url.starts_with("http://") || url.starts_with("https://") {
            if policy.block_ads {
                let res = self.ad_engine.url_cosmetic_resources(url);
                generichide |= res.generichide;
                exceptions.extend(res.exceptions);
                if !res.injected_script.trim().is_empty() {
                    scriptlet_blocks.push(res.injected_script);
                }
                for sel in res.hide_selectors {
                    if !exceptions.contains(&sel) && seen.insert(sel.clone()) {
                        selectors.push(sel);
                    }
                }
            }
            if policy.block_annoyances || policy.block_cookie_banners {
                let res = self.annoyance_engine.url_cosmetic_resources(url);
                exceptions.extend(res.exceptions);
                if !res.injected_script.trim().is_empty() {
                    scriptlet_blocks.push(res.injected_script);
                }
                for sel in res.hide_selectors {
                    if !exceptions.contains(&sel) && seen.insert(sel.clone()) {
                        selectors.push(sel);
                    }
                }
            }
        }

        (selectors, seen, generichide, exceptions, scriptlet_blocks)
    }

    /// Generates ONLY per-URL site-specific cosmetic CSS & uBO `##+js(...)` scriptlets
    /// (for `DOMContentLoaded` / SPA `SourceChanged` without re-running `ANTI_FINGERPRINT`,
    /// `GENERIC_VIDEO_AD_SKIPPER_JS`, or generic selectors already registered at `document_start`).
    pub fn site_cosmetic_delta_script(&self, url: &str) -> String {
        if !self.config.enabled || !(url.starts_with("http://") || url.starts_with("https://")) {
            return String::new();
        }
        let host = normalize_hostname(url);
        if self.is_whitelisted_host(&host) {
            return String::new();
        }
        let policy = self.effective_policy_for_host(&host);
        if !policy.enabled
            || !(policy.block_ads || policy.block_annoyances || policy.block_cookie_banners)
        {
            return String::new();
        }

        let (selectors, _, _, _, scriptlet_blocks) = self.collect_site_cosmetic_resources(url, policy);
        if selectors.is_empty() && scriptlet_blocks.is_empty() {
            return String::new();
        }

        let mut parts = Vec::new();
        if !scriptlet_blocks.is_empty() {
            let joined = scriptlet_blocks.join("\n");
            parts.push(format!(
                "(function(){{\n  try {{\n    if (document.contentType && !document.contentType.includes('html')) return;\n{joined}\n  }} catch (_) {{}}\n}})();"
            ));
        }
        if !selectors.is_empty() {
            parts.push(Self::build_cosmetic_style_js(
                "aether-cosmetic-shield-site",
                &selectors,
                "[]",
            ));
        }
        parts.join("\n")
    }

    /// Generates the JavaScript injection script for a page (works across BOTH main frame AND iframes):
    /// 1. Full `adblock-rust` cosmetic CSS hiding + uBO `##+js(...)` scriptlets (ads + annoyances/cookies).
    /// 2. Generic, domain-agnostic HTML5 video ad-skipper (0% idle CPU).
    /// 3. Deterministic per-session + per-eTLD+1 Anti-Fingerprinting (main frame + all iframes).
    pub fn cosmetic_script(&self, url: &str) -> String {
        if !self.config.enabled {
            return String::new();
        }
        if url.is_empty() || url == "*" {
            return self.cached_wildcard_cosmetic_script.clone();
        }
        self.build_cosmetic_script_uncached(url)
    }

    fn build_cosmetic_script_uncached(&self, url: &str) -> String {
        if !self.config.enabled {
            return String::new();
        }
        let is_wildcard = url.is_empty() || url == "*";
        let policy = if is_wildcard {
            self.global_policy()
        } else {
            let host = normalize_hostname(url);
            if self.is_whitelisted_host(&host) {
                return String::new();
            }
            self.effective_policy_for_host(&host)
        };
        if !policy.enabled {
            return String::new();
        }

        let mut parts: Vec<String> = Vec::new();

        // 1. Cosmetic CSS & uBO ##+js(...) Scriptlets
        if policy.block_ads || policy.block_annoyances || policy.block_cookie_banners {
            let (mut selectors, mut seen, generichide, exceptions, scriptlet_blocks) =
                self.collect_site_cosmetic_resources(url, policy);

            // Inject matching uBO ##+js(...) scriptlets across main frame AND iframes
            if !scriptlet_blocks.is_empty() {
                let joined = scriptlet_blocks.join("\n");
                parts.push(format!(
                    "(function(){{\n  try {{\n    if (document.contentType && !document.contentType.includes('html')) return;\n{joined}\n  }} catch (_) {{}}\n}})();"
                ));
            }

            if !generichide {
                if policy.block_ads {
                    for sel in &self.generic_ad_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            selectors.push(sel.clone());
                        }
                    }
                }
                if policy.block_cookie_banners || policy.block_annoyances {
                    for sel in &self.generic_annoyance_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            selectors.push(sel.clone());
                        }
                    }
                }
            }

            if !selectors.is_empty() {
                let excluded_cosmetic_json = if is_wildcard {
                    let excluded = self.cosmetic_excluded_hosts();
                    serde_json::to_string(&excluded).unwrap_or_else(|_| "[]".into())
                } else {
                    "[]".to_string()
                };
                // Runs in BOTH main frame AND subframes (removes `window !== window.top` bypass!)
                parts.push(Self::build_cosmetic_style_js(
                    "aether-cosmetic-shield",
                    &selectors,
                    &excluded_cosmetic_json,
                ));
            }

            if policy.block_ads {
                parts.push(GENERIC_VIDEO_AD_SKIPPER_JS.to_string());
            }
        }

        // 2. Deterministic Per-Session + Per-eTLD+1 Anti-Fingerprinting (main frame + all iframes)
        if policy.anti_fingerprint {
            parts.push(self.cached_anti_fp_script.clone());
        }

        parts.join("\n")
    }

    fn anti_fp_excluded_hosts(&self) -> Vec<String> {
        let mut set: HashSet<String> = self.whitelist.iter().cloned().collect();
        for (host, ov) in &self.site_overrides {
            if !ov.enabled || !ov.anti_fingerprint {
                set.insert(host.clone());
            }
        }
        let mut out: Vec<String> = set.into_iter().collect();
        out.sort();
        out
    }

    fn cosmetic_excluded_hosts(&self) -> Vec<String> {
        let mut set: HashSet<String> = self.whitelist.iter().cloned().collect();
        for (host, ov) in &self.site_overrides {
            if !ov.enabled {
                set.insert(host.clone());
            }
        }
        let mut out: Vec<String> = set.into_iter().collect();
        out.sort();
        out
    }
}

pub(crate) fn extract_generic_selectors(rules: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in rules.lines() {
        let trimmed = line.trim();
        if let Some(sel) = trimmed.strip_prefix("##") {
            let s = sel.trim();
            if !s.is_empty() && !s.starts_with("+js(") {
                out.push(s.to_string());
            }
        }
    }
    out
}

/// 100% domain-agnostic, zero-idle-CPU generic HTML5 video ad-skipper.
const GENERIC_VIDEO_AD_SKIPPER_JS: &str = r#"(function(){
  try {
    if (document.contentType && !document.contentType.includes('html')) return;
    if (window.__aetherVideoAdSkipper) return;
    Object.defineProperty(window, '__aetherVideoAdSkipper', { value: true, enumerable: false });

    var AD_CONTAINER_SEL = '.html5-video-player.ad-showing, [class*="ad-showing"], [class*="ad-interrupting"]';
    var SKIP_BTN_SEL = 'button[class*="skip-ad"], button[class*="ad-skip"], .ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button, .ytp-ad-overlay-close-button';

    var activeTimer = null;
    var mutTimer = null;
    var savedMuteState = null;
    var savedPlaybackRate = null;
    var trackedVideo = null;

    var clickSkipButtons = function() {
      var btns = document.querySelectorAll(SKIP_BTN_SEL);
      for (var i = 0; i < btns.length; i++) {
        try {
          var btn = btns[i];
          if (btn.offsetParent !== null) {
            btn.click();
            btn.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
          }
        } catch (_) {}
      }
    };

    var tickAdState = function() {
      clickSkipButtons();
      var adContainer = document.querySelector(AD_CONTAINER_SEL);
      if (adContainer) {
        var videos = adContainer.querySelectorAll('video');
        var list = videos.length > 0 ? videos : document.querySelectorAll('video');
        for (var j = 0; j < list.length; j++) {
          var video = list[j];
          try {
            if (savedMuteState === null) {
              savedMuteState = Boolean(video.muted);
              savedPlaybackRate = video.playbackRate || 1;
              trackedVideo = video;
            }
            video.muted = true;
            if (isFinite(video.duration) && video.duration > 0) {
              video.currentTime = video.duration;
            } else {
              video.playbackRate = 16;
            }
          } catch (_) {}
        }
        if (!activeTimer) {
          activeTimer = setInterval(tickAdState, 250);
        }
      } else {
        if (activeTimer) {
          clearInterval(activeTimer);
          activeTimer = null;
        }
        if (savedMuteState !== null) {
          if (trackedVideo) {
            try {
              trackedVideo.muted = savedMuteState;
              trackedVideo.playbackRate = savedPlaybackRate || 1;
            } catch (_) {}
          }
          savedMuteState = null;
          savedPlaybackRate = null;
          trackedVideo = null;
        }
      }
    };

    var onMutate = function() {
      if (mutTimer) return;
      mutTimer = setTimeout(function() {
        mutTimer = null;
        tickAdState();
      }, 120);
    };

    var observer = null;
    var observerAttached = false;
    var attachObserver = function() {
      if (observerAttached || !document.body) return;
      observerAttached = true;
      document.removeEventListener('loadedmetadata', onMediaEvent, true);
      document.removeEventListener('play', onMediaEvent, true);
      observer = new MutationObserver(onMutate);
      tickAdState();
      observer.observe(document.body, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ['class']
      });
    };
    var onMediaEvent = function(e) {
      if (e && e.target && e.target.tagName === 'VIDEO') {
        attachObserver();
      }
    };
    var start = function() {
      if (document.querySelector('video')) {
        attachObserver();
      } else {
        document.addEventListener('loadedmetadata', onMediaEvent, { capture: true, passive: true });
        document.addEventListener('play', onMediaEvent, { capture: true, passive: true });
      }
    };

    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', start, { once: true });
    } else {
      start();
    }
  } catch (_) {}
})();"#;

#[cfg(test)]
mod tests {
    use super::GENERIC_VIDEO_AD_SKIPPER_JS;

    #[test]
    fn video_ad_skipper_guards_mutation_observer_behind_video_presence() {
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("document.querySelector('video')"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("loadedmetadata"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("new MutationObserver(onMutate)"));
    }
}
