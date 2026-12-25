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

    fn is_valid_css_selector(sel: &str) -> bool {
        let s = sel.trim();
        if s.is_empty() || s.len() > 2048 {
            return false;
        }
        let lower = s.to_ascii_lowercase();
        if lower.contains("</style") || s.contains("##") {
            return false;
        }
        let mut paren_depth = 0i32;
        let mut bracket_depth = 0i32;
        let mut quote: Option<char> = None;
        let mut escaped = false;
        let mut prev_comma_or_start = true;
        for ch in s.chars() {
            if ch.is_control() {
                return false;
            }
            if escaped {
                escaped = false;
                prev_comma_or_start = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
                prev_comma_or_start = false;
                continue;
            }
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                }
                prev_comma_or_start = false;
                continue;
            }
            match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    prev_comma_or_start = false;
                }
                '{' | '}' | ';' => return false,
                '(' => {
                    paren_depth += 1;
                    prev_comma_or_start = false;
                }
                ')' => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        return false;
                    }
                    prev_comma_or_start = false;
                }
                '[' => {
                    bracket_depth += 1;
                    prev_comma_or_start = false;
                }
                ']' => {
                    bracket_depth -= 1;
                    if bracket_depth < 0 {
                        return false;
                    }
                    prev_comma_or_start = false;
                }
                ',' if paren_depth == 0 && bracket_depth == 0 => {
                    if prev_comma_or_start {
                        return false;
                    }
                    prev_comma_or_start = true;
                }
                c if c.is_whitespace() => {}
                _ => prev_comma_or_start = false,
            }
        }
        quote.is_none()
            && !escaped
            && paren_depth == 0
            && bracket_depth == 0
            && !prev_comma_or_start
    }

    fn build_cosmetic_style_js(
        element_id: &str,
        selectors: &[String],
        excluded_cosmetic_json: &str,
    ) -> String {
        let valid_selectors: Vec<&str> = selectors
            .iter()
            .map(|s| s.trim())
            .filter(|s| Self::is_valid_css_selector(s))
            .collect();
        let mut css_chunks: Vec<String> = Vec::new();
        for chunk in valid_selectors.chunks(40) {
            if !chunk.is_empty() {
                css_chunks.push(format!(
                    "{} {{ display: none !important; visibility: hidden !important; height: 0 !important; min-height: 0 !important; }}",
                    chunk.join(", ")
                ));
            }
        }
        let css_rule = css_chunks.join("\n");
        let css_json = serde_json::to_string(&css_rule).unwrap_or_else(|_| "\"\"".into());
        let id_json = serde_json::to_string(element_id)
            .unwrap_or_else(|_| "\"aether-cosmetic-shield\"".into());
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
    ) -> (
        Vec<String>,
        HashSet<String>,
        bool,
        HashSet<String>,
        Vec<String>,
    ) {
        let mut selectors: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut generichide = false;
        let mut exceptions: HashSet<String> = HashSet::new();
        let mut scriptlet_blocks: Vec<String> = Vec::new();

        if url.starts_with("http://") || url.starts_with("https://") {
            let mut raw_hide_selectors: Vec<String> = Vec::new();
            if policy.block_ads || policy.block_annoyances || policy.block_cookie_banners {
                let res = self.content_engine.url_cosmetic_resources(url);
                generichide |= res.generichide;
                exceptions.extend(res.exceptions);
                if !res.injected_script.trim().is_empty() {
                    scriptlet_blocks.push(res.injected_script);
                }
                raw_hide_selectors.extend(res.hide_selectors);
            }
            for sel in raw_hide_selectors {
                if !exceptions.contains(&sel)
                    && !is_procedural_cosmetic_selector(&sel)
                    && seen.insert(sel.clone())
                {
                    selectors.push(sel);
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

        let (selectors, _, _, _, scriptlet_blocks) =
            self.collect_site_cosmetic_resources(url, policy);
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

            if is_wildcard {
                let ad_excluded_json = serde_json::to_string(&self.cosmetic_excluded_hosts())
                    .unwrap_or_else(|_| "[]".into());
                let annoyance_excluded_json =
                    serde_json::to_string(&self.annoyance_cosmetic_excluded_hosts())
                        .unwrap_or_else(|_| "[]".into());

                if !generichide && policy.block_ads {
                    for sel in &self.generic_ad_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            selectors.push(sel.clone());
                        }
                    }
                }

                if !selectors.is_empty() {
                    // Runs in BOTH main frame AND subframes (removes `window !== window.top` bypass!)
                    parts.push(Self::build_cosmetic_style_js(
                        "aether-cosmetic-shield",
                        &selectors,
                        &ad_excluded_json,
                    ));
                }

                if !generichide && (policy.block_cookie_banners || policy.block_annoyances) {
                    let mut annoyance_selectors = Vec::new();
                    for sel in &self.generic_annoyance_selectors {
                        if !exceptions.contains(sel) && seen.insert(sel.clone()) {
                            annoyance_selectors.push(sel.clone());
                        }
                    }
                    if !annoyance_selectors.is_empty() {
                        parts.push(Self::build_cosmetic_style_js(
                            "aether-cosmetic-shield-annoyances",
                            &annoyance_selectors,
                            &annoyance_excluded_json,
                        ));
                    }
                }

                if policy.block_ads {
                    parts.push(Self::build_video_ad_skipper_js(&ad_excluded_json));
                }
            } else {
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
                    parts.push(Self::build_cosmetic_style_js(
                        "aether-cosmetic-shield",
                        &selectors,
                        "[]",
                    ));
                }

                if policy.block_ads {
                    parts.push(Self::build_video_ad_skipper_js("[]"));
                }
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
            if !ov.enabled || !ov.block_ads {
                set.insert(host.clone());
            }
        }
        let mut out: Vec<String> = set.into_iter().collect();
        out.sort();
        out
    }

    fn annoyance_cosmetic_excluded_hosts(&self) -> Vec<String> {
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

    fn build_video_ad_skipper_js(excluded_cosmetic_json: &str) -> String {
        use std::collections::hash_map::RandomState;
        use std::hash::BuildHasher;
        use std::sync::OnceLock;
        static GUARD_KEY: OnceLock<String> = OnceLock::new();
        let guard_key = GUARD_KEY.get_or_init(|| {
            let a = RandomState::new().hash_one("vskip-a");
            let b = RandomState::new().hash_one("vskip-b");
            format!("_v{a:016x}{b:016x}")
        });
        GENERIC_VIDEO_AD_SKIPPER_JS
            .replace("__AETHER_EXCLUDED_HOSTS__", excluded_cosmetic_json)
            .replace("__AETHER_VS_GUARD_KEY__", guard_key)
    }
}

pub(crate) fn is_procedural_cosmetic_selector(selector: &str) -> bool {
    const PROCEDURAL_MARKERS: &[&str] = &[
        ":has-text",
        ":-abp-",
        ":xpath",
        ":upward",
        ":matches-css",
        ":remove(",
    ];
    let lower = selector.to_ascii_lowercase();
    PROCEDURAL_MARKERS.iter().any(|m| lower.contains(m))
}

pub(crate) fn extract_generic_selectors(rules: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in rules.lines() {
        let trimmed = line.trim();
        if let Some(sel) = trimmed.strip_prefix("##") {
            let s = sel.trim();
            if !s.is_empty() && !s.starts_with("+js(") && !is_procedural_cosmetic_selector(s) {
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
    var excluded = __AETHER_EXCLUDED_HOSTS__;
    if (excluded.length > 0) {
      var h = ((location && location.hostname) || '').toLowerCase();
      for (var i = 0; i < excluded.length; i++) {
        var d = excluded[i];
        if (h === d || (h.length > d.length && h.endsWith('.' + d))) return;
      }
    }
    if (!document) return;
    var guardKey = '__AETHER_VS_GUARD_KEY__';
    if (Object.prototype.hasOwnProperty.call(document, guardKey)) return;
    Object.defineProperty(document, guardKey, { value: 1, configurable: false, enumerable: false });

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
    use super::{extract_generic_selectors, ShieldEngine, GENERIC_VIDEO_AD_SKIPPER_JS};
    use crate::updater::{CategorizedRuleList, FilterCategory, FilterListStatus};
    use aether_core::models::{ShieldConfig, SiteShieldOverride};

    #[test]
    fn video_ad_skipper_guards_mutation_observer_behind_video_presence() {
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("document.querySelector('video')"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("loadedmetadata"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("new MutationObserver(onMutate)"));
        assert!(!GENERIC_VIDEO_AD_SKIPPER_JS.contains("Symbol.for("));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("__AETHER_VS_GUARD_KEY__"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS
            .contains("if (Object.prototype.hasOwnProperty.call(document, guardKey)) return;"));
        assert!(GENERIC_VIDEO_AD_SKIPPER_JS.contains("Object.defineProperty(document, guardKey"));
        let built = ShieldEngine::build_video_ad_skipper_js("[]");
        assert!(!built.contains("__AETHER_VS_GUARD_KEY__"));
        assert!(!built.contains("Symbol.for("));
        assert!(!GENERIC_VIDEO_AD_SKIPPER_JS.contains("new WeakMap()"));
        assert!(!GENERIC_VIDEO_AD_SKIPPER_JS.contains("window.__aether"));
        assert!(!GENERIC_VIDEO_AD_SKIPPER_JS.contains("__aetherVideoAdSkipper"));
    }

    #[test]
    fn rsec16_site_override_disabling_ads_excludes_generic_cosmetics_and_video_skipper() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        let mut ov = SiteShieldOverride::for_host("no-ads.example");
        ov.enabled = true;
        ov.block_ads = false;
        shield.set_site_override(ov);

        assert!(shield
            .cosmetic_excluded_hosts()
            .contains(&"no-ads.example".to_string()));

        // Wildcard script embeds exclusion list into both CSS injection and video ad-skipper
        let wildcard = shield.cosmetic_script("*");
        let skipper_idx = wildcard
            .find("AD_CONTAINER_SEL")
            .expect("wildcard includes video ad skipper");
        assert!(
            wildcard[..skipper_idx].contains("no-ads.example"),
            "cosmetic CSS script must exclude no-ads.example"
        );
        let skipper_start = wildcard[..skipper_idx]
            .rfind("var excluded =")
            .expect("video ad skipper includes excluded host list");
        let skipper_section = &wildcard[skipper_start..];
        assert!(
            skipper_section.contains("no-ads.example"),
            "GENERIC_VIDEO_AD_SKIPPER_JS must also exclude no-ads.example"
        );

        // Per-URL script when block_ads=false omits generic ad hiding & video ad-skipper
        let per_url = shield.cosmetic_script("https://no-ads.example/watch");
        assert!(!per_url.contains("AD_CONTAINER_SEL"));
        assert!(!per_url.contains("__aetherVideoAdSkipper"));
        assert!(!per_url.contains(".ad-banner"));
        // Generic cookie/annoyance exclusions remain separate from ad-only overrides
        assert!(!shield
            .annoyance_cosmetic_excluded_hosts()
            .contains(&"no-ads.example".to_string()));
        let ann_idx = wildcard
            .find("aether-cosmetic-shield-annoyances")
            .expect("wildcard includes separate annoyance cosmetic block");
        let ann_section = &wildcard[ann_idx.saturating_sub(300)..ann_idx];
        assert!(
            !ann_section.contains("no-ads.example"),
            "annoyance cosmetic block must NOT exclude ad-only override host"
        );

        let mut fully_disabled = SiteShieldOverride::for_host("all-off.example");
        fully_disabled.enabled = false;
        shield.set_site_override(fully_disabled);
        assert!(shield
            .cosmetic_excluded_hosts()
            .contains(&"all-off.example".to_string()));
        assert!(shield
            .annoyance_cosmetic_excluded_hosts()
            .contains(&"all-off.example".to_string()));
    }

    #[test]
    fn rsec16_collect_site_cosmetic_resources_combines_exceptions_and_generichide_across_engines() {
        let mut shield = ShieldEngine::new(ShieldConfig::default());
        shield.apply_categorized_rules(
            vec![
                CategorizedRuleList {
                    id: "easylist".to_string(),
                    category: FilterCategory::Ad,
                    content: "example.org##.ad-box\nexample.org##.keep-me\n".to_string(),
                    is_trusted: true,
                },
                CategorizedRuleList {
                    id: "ublock-annoyances-cookies".to_string(),
                    category: FilterCategory::Annoyance,
                    content: "example.org#@#.ad-box\n@@||example.org^$generichide\n".to_string(),
                    is_trusted: true,
                },
            ],
            vec![
                FilterListStatus {
                    id: "easylist".to_string(),
                    name: "EasyList".to_string(),
                    rule_count: 2,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                },
                FilterListStatus {
                    id: "ublock-annoyances-cookies".to_string(),
                    name: "uBlock Annoyances".to_string(),
                    rule_count: 2,
                    last_updated: 0,
                    enabled: true,
                    etag: None,
                    last_modified: None,
                },
            ],
        );

        let policy = shield.effective_policy_for("https://example.org/");
        let (selectors, _, generichide, exceptions, _) =
            shield.collect_site_cosmetic_resources("https://example.org/", policy);

        assert!(generichide, "annoyance_engine generichide must propagate");
        assert!(exceptions.contains(".ad-box"));
        assert!(
            !selectors.iter().any(|s| s == ".ad-box"),
            "annoyance_engine exception must suppress ad_engine selector"
        );
        assert!(selectors.iter().any(|s| s == ".keep-me"));

        // Because generichide=true, generic ad selectors are omitted on https://example.org/
        let script = shield.cosmetic_script("https://example.org/");
        assert!(!script.contains(".ad-leaderboard"));
        assert!(script.contains(".keep-me"));
    }

    #[test]
    fn rsec21_extract_generic_selectors_filters_procedural_and_chunks_at_40() {
        let rules = "\
##.valid-ad
##div:has-text(Sponsored)
##div:-abp-has(.ad)
##div:xpath(//span)
##div:upward(2)
##div:matches-css(color: red)
##div:remove()
##+js(set-constant, x, 1)
";
        let extracted = extract_generic_selectors(rules);
        assert_eq!(extracted, vec![".valid-ad".to_string()]);

        let many: Vec<String> = (0..85).map(|i| format!(".ad-{i}")).collect();
        let js = ShieldEngine::build_cosmetic_style_js("test-id", &many, "[]");
        // 85 selectors chunked at 40 => 3 CSS rules (40 + 40 + 5)
        assert_eq!(js.matches("display: none !important").count(), 3);

        // Malformed selectors must be filtered out before chunking so valid ones survive
        let mixed = vec![
            ".good-one".to_string(),
            ".bad-unclosed[attr".to_string(),
            ".bad-brace{color:red}".to_string(),
            ".good-two".to_string(),
        ];
        let filtered_js = ShieldEngine::build_cosmetic_style_js("test-id", &mixed, "[]");
        assert!(filtered_js.contains(".good-one"));
        assert!(filtered_js.contains(".good-two"));
        assert!(!filtered_js.contains(".bad-unclosed"));
        assert!(!filtered_js.contains(".bad-brace"));
    }
}
