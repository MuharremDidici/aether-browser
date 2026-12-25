use crate::traits::{BrowserEngineBackend, ExtensionHostBackend};
use crate::types::{
    ContainerId, ContainerSpec, EngineError, EngineKind, NetworkInterceptor, PhysicalRect,
    TabCreateSpec, TabLifecycleState,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use url::Url;

/// Rule matching a Widevine Verified Media Path (VMP) protected streaming domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VmpDomainRule {
    /// Human-readable streaming service name shown in the Protected Media Mode badge.
    pub service_name: String,
    /// Host patterns (exact domain `"netflix.com"` or wildcard subdomain `"*.netflix.com"`).
    pub host_patterns: Vec<String>,
    /// Optional URL path prefixes (empty matches any path on the host).
    pub path_prefixes: Vec<String>,
    /// Whether this service requires OS-managed Widevine VMP fallback.
    pub requires_widevine_vmp: bool,
}

impl VmpDomainRule {
    /// Canonical default rules with Prime Video correctly split into dedicated domain vs Amazon video path.
    pub fn canonical_rules() -> Vec<Self> {
        vec![
            Self {
                service_name: "Netflix".to_string(),
                host_patterns: vec!["netflix.com".to_string(), "*.netflix.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Spotify".to_string(),
                host_patterns: vec!["open.spotify.com".to_string(), "*.spotify.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Prime Video".to_string(),
                host_patterns: vec!["primevideo.com".to_string(), "*.primevideo.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Prime Video".to_string(),
                host_patterns: vec![
                    "amazon.com",
                    "www.amazon.com",
                    "amazon.co.uk",
                    "www.amazon.co.uk",
                    "amazon.de",
                    "www.amazon.de",
                    "amazon.fr",
                    "www.amazon.fr",
                    "amazon.it",
                    "www.amazon.it",
                    "amazon.es",
                    "www.amazon.es",
                    "amazon.ca",
                    "www.amazon.ca",
                    "amazon.co.jp",
                    "www.amazon.co.jp",
                    "amazon.com.au",
                    "www.amazon.com.au",
                    "amazon.com.tr",
                    "www.amazon.com.tr",
                    "amazon.in",
                    "www.amazon.in",
                    "amazon.com.br",
                    "www.amazon.com.br",
                    "amazon.com.mx",
                    "www.amazon.com.mx",
                    "amazon.nl",
                    "www.amazon.nl",
                    "amazon.se",
                    "www.amazon.se",
                    "amazon.pl",
                    "www.amazon.pl",
                    "amazon.sg",
                    "www.amazon.sg",
                    "amazon.ae",
                    "www.amazon.ae",
                    "amazon.sa",
                    "www.amazon.sa",
                    "amazon.eg",
                    "www.amazon.eg",
                ]
                .into_iter()
                .map(str::to_string)
                .collect(),
                path_prefixes: vec!["/gp/video".to_string()],
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Disney+".to_string(),
                host_patterns: vec!["disneyplus.com".to_string(), "*.disneyplus.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Max".to_string(),
                host_patterns: vec!["max.com".to_string(), "*.max.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
            Self {
                service_name: "Apple TV+".to_string(),
                host_patterns: vec!["tv.apple.com".to_string()],
                path_prefixes: Vec::new(),
                requires_widevine_vmp: true,
            },
        ]
    }

    /// Returns `true` if `parsed_url` matches this VMP rule.
    pub fn matches_url(&self, parsed_url: &Url) -> bool {
        if !self.requires_widevine_vmp {
            return false;
        }
        let Some(host) = parsed_url.host_str() else {
            return false;
        };
        let host_lower = host.trim_end_matches('.').to_ascii_lowercase();
        let host_matched = self
            .host_patterns
            .iter()
            .any(|pattern| host_matches(&host_lower, pattern));
        if !host_matched {
            return false;
        }
        if self.path_prefixes.is_empty() {
            return true;
        }
        let path = parsed_url.path();
        self.path_prefixes.iter().any(|prefix| {
            let trimmed = prefix.trim_end_matches('/');
            path == trimmed
                || path
                    .strip_prefix(trimmed)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

fn host_matches(host_lower: &str, pattern: &str) -> bool {
    let pat = pattern.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(suffix) = pat.strip_prefix("*.") {
        // Strict subdomain match so `*.spotify.com` does not match apex `spotify.com`.
        host_lower.ends_with(&format!(".{suffix}"))
    } else {
        host_lower == pat
    }
}

/// UX metadata and engine selection result produced by [`CompositeEngineRouter`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineRouteDecision {
    /// Engine selected to host the tab.
    pub selected_engine: EngineKind,
    /// `true` when routed to the OS-WebView VMP fallback engine.
    pub is_vmp_fallback: bool,
    /// `true` if the matched VMP domain has an available VMP-capable backend.
    pub vmp_supported: bool,
    /// Matched streaming service name (e.g. `"Netflix"`), if any.
    pub matched_service: Option<String>,
    /// Short badge label for the browser omnibox/tab strip (e.g. `"Protected Media Mode"`).
    pub ux_badge_title: Option<String>,
    /// User-facing explanation of extension & vault state during fallback.
    pub ux_badge_detail: Option<String>,
    /// Whether Chrome Web Store extensions are paused on this tab due to VMP sandbox fallback.
    pub extensions_paused: bool,
    /// Whether `aether-vault` credential autofill remains active on this tab.
    pub vault_active: bool,
}

#[derive(Debug, Clone)]
struct RoutedTabRecord {
    engine: EngineKind,
    spec: TabCreateSpec,
}

#[derive(Default)]
struct InFlightOps {
    tabs: HashSet<String>,
    containers: HashSet<ContainerId>,
}

struct TabOpGuard<'a> {
    state: &'a Mutex<InFlightOps>,
    cv: &'a Condvar,
    tab_id: String,
}

impl Drop for TabOpGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.tabs.remove(&self.tab_id);
        self.cv.notify_all();
    }
}

struct ContainerOpGuard<'a> {
    state: &'a Mutex<InFlightOps>,
    cv: &'a Condvar,
    container_id: ContainerId,
}

impl Drop for ContainerOpGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.containers.remove(&self.container_id);
        self.cv.notify_all();
    }
}

/// Dual-engine router pairing a primary engine (e.g. `CefChromeRuntime`) with an optional
/// OS-WebView Widevine VMP fallback engine (`WebView2` on Windows, `WebKit` on macOS).
pub struct CompositeEngineRouter {
    primary: Arc<dyn BrowserEngineBackend>,
    vmp_fallback: Option<Arc<dyn BrowserEngineBackend>>,
    vmp_rules: Vec<VmpDomainRule>,
    containers: RwLock<HashMap<ContainerId, ContainerSpec>>,
    tab_records: RwLock<HashMap<String, RoutedTabRecord>>,
    in_flight: Mutex<InFlightOps>,
    in_flight_cv: Condvar,
}

impl CompositeEngineRouter {
    /// Builds a router using [`VmpDomainRule::canonical_rules`].
    pub fn new(
        primary: Arc<dyn BrowserEngineBackend>,
        vmp_fallback: Option<Arc<dyn BrowserEngineBackend>>,
    ) -> Self {
        Self::with_rules(primary, vmp_fallback, VmpDomainRule::canonical_rules())
    }

    /// Builds a router with custom VMP domain routing rules.
    pub fn with_rules(
        primary: Arc<dyn BrowserEngineBackend>,
        vmp_fallback: Option<Arc<dyn BrowserEngineBackend>>,
        vmp_rules: Vec<VmpDomainRule>,
    ) -> Self {
        Self {
            primary,
            vmp_fallback,
            vmp_rules,
            containers: RwLock::new(HashMap::new()),
            tab_records: RwLock::new(HashMap::new()),
            in_flight: Mutex::new(InFlightOps::default()),
            in_flight_cv: Condvar::new(),
        }
    }

    /// Serializes operations targeting the same `tab_id` without holding any lock across backend IO.
    fn acquire_tab_op<'a>(&'a self, tab_id: &str) -> Result<TabOpGuard<'a>, EngineError> {
        let mut guard = self
            .in_flight
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        while guard.tabs.contains(tab_id) {
            guard = self
                .in_flight_cv
                .wait(guard)
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        }
        guard.tabs.insert(tab_id.to_string());
        Ok(TabOpGuard {
            state: &self.in_flight,
            cv: &self.in_flight_cv,
            tab_id: tab_id.to_string(),
        })
    }

    /// Serializes operations targeting the same `container_id` without holding any lock across backend IO.
    fn acquire_container_op<'a>(
        &'a self,
        container_id: &ContainerId,
    ) -> Result<ContainerOpGuard<'a>, EngineError> {
        let mut guard = self
            .in_flight
            .lock()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        while guard.containers.contains(container_id) {
            guard = self
                .in_flight_cv
                .wait(guard)
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?;
        }
        guard.containers.insert(container_id.clone());
        Ok(ContainerOpGuard {
            state: &self.in_flight,
            cv: &self.in_flight_cv,
            container_id: container_id.clone(),
        })
    }

    /// Evaluates which engine should handle `raw_url` and produces clear UX metadata.
    pub fn decide_route(&self, raw_url: &str) -> EngineRouteDecision {
        let primary_kind = self.primary.engine_kind();
        let primary_has_vmp = self.primary.capabilities().supports_widevine_vmp;

        let matched_service = Url::parse(raw_url).ok().and_then(|parsed| {
            let scheme = parsed.scheme();
            if scheme != "http" && scheme != "https" {
                return None;
            }
            self.vmp_rules
                .iter()
                .find(|rule| rule.matches_url(&parsed))
                .map(|rule| rule.service_name.clone())
        });

        let Some(service) = matched_service else {
            return EngineRouteDecision {
                selected_engine: primary_kind,
                is_vmp_fallback: false,
                vmp_supported: primary_has_vmp,
                matched_service: None,
                ux_badge_title: None,
                ux_badge_detail: None,
                extensions_paused: false,
                vault_active: true,
            };
        };

        if primary_has_vmp {
            return EngineRouteDecision {
                selected_engine: primary_kind,
                is_vmp_fallback: false,
                vmp_supported: true,
                matched_service: Some(service),
                ux_badge_title: None,
                ux_badge_detail: None,
                extensions_paused: false,
                vault_active: true,
            };
        }

        if let Some(fallback) = &self.vmp_fallback {
            if fallback.capabilities().supports_widevine_vmp {
                return EngineRouteDecision {
                    selected_engine: fallback.engine_kind(),
                    is_vmp_fallback: true,
                    vmp_supported: true,
                    matched_service: Some(service.clone()),
                    ux_badge_title: Some("Protected Media Mode".to_string()),
                    ux_badge_detail: Some(format!(
                        "{service} is running in an isolated OS WebView for Widevine DRM playback — CWS extensions are paused while Aether Vault remains active."
                    )),
                    extensions_paused: true,
                    vault_active: true,
                };
            }
        }

        EngineRouteDecision {
            selected_engine: primary_kind,
            is_vmp_fallback: false,
            vmp_supported: false,
            matched_service: Some(service.clone()),
            ux_badge_title: Some("Protected Media Unavailable".to_string()),
            ux_badge_detail: Some(format!(
                "{service} requires Widevine VMP DRM, which is unavailable on the current platform engine configuration."
            )),
            extensions_paused: false,
            vault_active: true,
        }
    }

    /// Registers a container across both the primary engine and any VMP fallback engine,
    /// rolling back newly created primary state if fallback registration fails.
    pub fn ensure_container(&self, spec: &ContainerSpec) -> Result<(), EngineError> {
        spec.proxy_policy.validate()?;
        let _op = self.acquire_container_op(&spec.id)?;
        let prev_spec = self
            .containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(&spec.id)
            .cloned();

        self.primary.ensure_container(spec)?;
        if let Some(fallback) = &self.vmp_fallback {
            if let Err(err) = fallback.ensure_container(spec) {
                match &prev_spec {
                    Some(prev) => {
                        let _ = self.primary.ensure_container(prev);
                    }
                    None => {
                        let _ = self.primary.destroy_container(&spec.id);
                    }
                }
                return Err(err);
            }
        }
        let mut write = match self.containers.write() {
            Ok(w) => w,
            Err(e) => {
                match &prev_spec {
                    Some(prev) => {
                        let _ = self.primary.ensure_container(prev);
                        if let Some(fallback) = &self.vmp_fallback {
                            let _ = fallback.ensure_container(prev);
                        }
                    }
                    None => {
                        let _ = self.primary.destroy_container(&spec.id);
                        if let Some(fallback) = &self.vmp_fallback {
                            let _ = fallback.destroy_container(&spec.id);
                        }
                    }
                }
                return Err(EngineError::BackendFailure(e.to_string()));
            }
        };
        write.insert(spec.id.clone(), spec.clone());
        Ok(())
    }

    /// Destroys a container across both primary and fallback engines, rolling back primary
    /// if fallback destruction fails.
    pub fn destroy_container(&self, container_id: &ContainerId) -> Result<(), EngineError> {
        let _op = self.acquire_container_op(container_id)?;
        let prev_spec = self
            .containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(container_id)
            .cloned();

        self.primary.destroy_container(container_id)?;
        if let Some(fallback) = &self.vmp_fallback {
            if let Err(err) = fallback.destroy_container(container_id) {
                if let Some(prev) = &prev_spec {
                    let _ = self.primary.ensure_container(prev);
                }
                return Err(err);
            }
        }
        self.containers
            .write()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(container_id);
        Ok(())
    }

    /// Creates a tab on the appropriate engine (routing VMP domains to the fallback engine).
    pub fn create_tab(&self, spec: TabCreateSpec) -> Result<EngineRouteDecision, EngineError> {
        let _op = self.acquire_tab_op(&spec.tab_id)?;

        if self
            .tab_records
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .contains_key(&spec.tab_id)
        {
            return Err(EngineError::InvalidSpec(format!(
                "tab '{}' already exists",
                spec.tab_id
            )));
        }

        let decision = if spec.is_webui {
            EngineRouteDecision {
                selected_engine: self.primary.engine_kind(),
                is_vmp_fallback: false,
                vmp_supported: self.primary.capabilities().supports_widevine_vmp,
                matched_service: None,
                ux_badge_title: None,
                ux_badge_detail: None,
                extensions_paused: false,
                vault_active: true,
            }
        } else {
            self.decide_route(&spec.initial_url)
        };

        let backend = self.backend_for_engine(decision.selected_engine)?;
        if spec.is_webui {
            backend.create_webui_view(spec.clone())?;
        } else {
            backend.create_tab(spec.clone())?;
        }

        let mut records = match self.tab_records.write() {
            Ok(w) => w,
            Err(e) => {
                let _ = backend.destroy_tab(&spec.tab_id);
                return Err(EngineError::BackendFailure(e.to_string()));
            }
        };
        records.insert(
            spec.tab_id.clone(),
            RoutedTabRecord {
                engine: decision.selected_engine,
                spec,
            },
        );
        Ok(decision)
    }

    /// Navigates a tab, seamlessly handing off between primary and VMP fallback engines if needed.
    pub fn navigate(&self, tab_id: &str, url: &str) -> Result<EngineRouteDecision, EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;

        let existing = self
            .tab_records
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(tab_id)
            .cloned()
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;

        let decision = if existing.spec.is_webui {
            EngineRouteDecision {
                selected_engine: self.primary.engine_kind(),
                is_vmp_fallback: false,
                vmp_supported: self.primary.capabilities().supports_widevine_vmp,
                matched_service: None,
                ux_badge_title: None,
                ux_badge_detail: None,
                extensions_paused: false,
                vault_active: true,
            }
        } else {
            self.decide_route(url)
        };

        if existing.engine == decision.selected_engine {
            let backend = self.backend_for_engine(existing.engine)?;
            backend.navigate(tab_id, url)?;
            if let Some(record) = self
                .tab_records
                .write()
                .map_err(|e| EngineError::BackendFailure(e.to_string()))?
                .get_mut(tab_id)
            {
                record.spec.initial_url = url.to_string();
            }
            return Ok(decision);
        }

        // Cross-engine VMP handoff serialized per tab without holding locks across backend IO:
        // query live lifecycle state (avoiding stale `is_background`), create on target engine,
        // destroy old tab, and roll back target tab on destroy failure.
        let old_backend = self.backend_for_engine(existing.engine)?;
        let live_state = old_backend.tab_state(tab_id)?;
        let mut migrated_spec = existing.spec.clone();
        migrated_spec.initial_url = url.to_string();
        migrated_spec.is_background = matches!(live_state, TabLifecycleState::Background);

        let target_backend = self.backend_for_engine(decision.selected_engine)?;
        if let Some(container_spec) = self
            .containers
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(&migrated_spec.container_id)
            .cloned()
        {
            target_backend.ensure_container(&container_spec)?;
        }
        target_backend.create_tab(migrated_spec.clone())?;

        if let Err(err) = old_backend.destroy_tab(tab_id) {
            let _ = target_backend.destroy_tab(tab_id);
            return Err(err);
        }

        let mut records = match self.tab_records.write() {
            Ok(w) => w,
            Err(e) => {
                let _ = target_backend.destroy_tab(tab_id);
                return Err(EngineError::BackendFailure(e.to_string()));
            }
        };
        records.insert(
            tab_id.to_string(),
            RoutedTabRecord {
                engine: decision.selected_engine,
                spec: migrated_spec,
            },
        );

        Ok(decision)
    }

    /// Destroys a tab on its owning engine.
    pub fn destroy_tab(&self, tab_id: &str) -> Result<(), EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let engine = self.owning_engine(tab_id)?;
        self.backend_for_engine(engine)?.destroy_tab(tab_id)?;
        self.tab_records
            .write()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .remove(tab_id);
        Ok(())
    }

    /// Suspends a tab on its owning engine.
    pub fn suspend_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let engine = self.owning_engine(tab_id)?;
        self.backend_for_engine(engine)?.suspend_tab(tab_id)
    }

    /// Hibernates a tab on its owning engine.
    pub fn hibernate_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let engine = self.owning_engine(tab_id)?;
        self.backend_for_engine(engine)?.hibernate_tab(tab_id)
    }

    /// Resumes a tab on its owning engine.
    pub fn resume_tab(&self, tab_id: &str) -> Result<TabLifecycleState, EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let engine = self.owning_engine(tab_id)?;
        self.backend_for_engine(engine)?.resume_tab(tab_id)
    }

    /// Reparents a tab on its owning engine and updates tracked bounds/container with rollback on metadata failure.
    pub fn reparent_tab(
        &self,
        tab_id: &str,
        new_container: Option<&ContainerId>,
        new_bounds: PhysicalRect,
    ) -> Result<(), EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let existing = self
            .tab_records
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(tab_id)
            .cloned()
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        let backend = self.backend_for_engine(existing.engine)?;
        backend.reparent_tab(tab_id, new_container, new_bounds)?;
        let mut records = match self.tab_records.write() {
            Ok(w) => w,
            Err(e) => {
                let _ = backend.reparent_tab(
                    tab_id,
                    Some(&existing.spec.container_id),
                    existing.spec.bounds,
                );
                return Err(EngineError::BackendFailure(e.to_string()));
            }
        };
        if let Some(record) = records.get_mut(tab_id) {
            record.spec.bounds = new_bounds;
            if let Some(cid) = new_container {
                record.spec.container_id = cid.clone();
            }
        }
        Ok(())
    }

    /// Updates tab bounds on its owning engine with rollback on metadata failure.
    pub fn set_bounds(&self, tab_id: &str, bounds: PhysicalRect) -> Result<(), EngineError> {
        let _op = self.acquire_tab_op(tab_id)?;
        let existing = self
            .tab_records
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(tab_id)
            .cloned()
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))?;
        let backend = self.backend_for_engine(existing.engine)?;
        backend.set_bounds(tab_id, bounds)?;
        let mut records = match self.tab_records.write() {
            Ok(w) => w,
            Err(e) => {
                let _ = backend.set_bounds(tab_id, existing.spec.bounds);
                return Err(EngineError::BackendFailure(e.to_string()));
            }
        };
        if let Some(record) = records.get_mut(tab_id) {
            record.spec.bounds = bounds;
        }
        Ok(())
    }

    /// Captures a PNG preview from the tab's owning engine.
    pub fn capture_preview_png(
        &self,
        tab_id: &str,
        max_width: u32,
        max_height: u32,
    ) -> Result<Vec<u8>, EngineError> {
        let engine = self.owning_engine(tab_id)?;
        self.backend_for_engine(engine)?
            .capture_preview_png(tab_id, max_width, max_height)
    }

    /// Installs or clears the network interceptor across primary and fallback engines.
    pub fn set_network_interceptor(
        &self,
        interceptor: Option<Arc<dyn NetworkInterceptor>>,
    ) -> Result<(), EngineError> {
        self.primary.set_network_interceptor(interceptor.clone())?;
        if let Some(fallback) = &self.vmp_fallback {
            fallback.set_network_interceptor(interceptor)?;
        }
        Ok(())
    }

    /// Propagates low-memory pressure hints to both engines.
    pub fn set_memory_target_low(&self, low_memory: bool) -> Result<(), EngineError> {
        self.primary.set_memory_target_low(low_memory)?;
        if let Some(fallback) = &self.vmp_fallback {
            fallback.set_memory_target_low(low_memory)?;
        }
        Ok(())
    }

    /// Returns the primary engine's extension host (VMP fallback tabs pause extensions).
    pub fn extension_host(&self) -> Option<&dyn ExtensionHostBackend> {
        self.primary.extension_host()
    }

    /// Returns which [`EngineKind`] currently owns `tab_id`.
    pub fn owning_engine(&self, tab_id: &str) -> Result<EngineKind, EngineError> {
        self.tab_records
            .read()
            .map_err(|e| EngineError::BackendFailure(e.to_string()))?
            .get(tab_id)
            .map(|r| r.engine)
            .ok_or_else(|| EngineError::TabNotFound(tab_id.to_string()))
    }

    fn backend_for_engine(
        &self,
        engine: EngineKind,
    ) -> Result<&Arc<dyn BrowserEngineBackend>, EngineError> {
        if self.primary.engine_kind() == engine {
            return Ok(&self.primary);
        }
        if let Some(fallback) = &self.vmp_fallback {
            if fallback.engine_kind() == engine {
                return Ok(fallback);
            }
        }
        Err(EngineError::Unsupported(format!(
            "engine {engine:?} is not registered in CompositeEngineRouter"
        )))
    }
}
