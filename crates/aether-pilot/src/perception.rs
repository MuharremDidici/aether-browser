use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;

/// sRGB color triplet used for low-contrast hidden injection detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRgb {
    /// Red channel (`0..=255`).
    pub r: u8,
    /// Green channel (`0..=255`).
    pub g: u8,
    /// Blue channel (`0..=255`).
    pub b: u8,
}

impl ColorRgb {
    /// Computes WCAG 2.1 relative luminance in `0.0..=1.0`.
    pub fn relative_luminance(self) -> f32 {
        fn linearize(channel: u8) -> f64 {
            let srgb = f64::from(channel) / 255.0;
            if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            }
        }
        (0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b))
            as f32
    }

    /// Computes WCAG 2.1 contrast ratio (`1.0..=21.0`) between two sRGB colors.
    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (bright, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (bright + 0.05) / (dark + 0.05)
    }
}

/// Bounding rectangle in CSS/viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AxRect {
    /// Left coordinate.
    pub x: f32,
    /// Top coordinate.
    pub y: f32,
    /// Width in pixels.
    pub width: f32,
    /// Height in pixels.
    pub height: f32,
}

impl AxRect {
    /// Center X coordinate for pointer click dispatch.
    pub fn center_x(self) -> f32 {
        self.x + self.width * 0.5
    }

    /// Center Y coordinate for pointer click dispatch.
    pub fn center_y(self) -> f32 {
        self.y + self.height * 0.5
    }
}

/// Raw Accessibility Tree node extracted from the renderer before sanitization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawAxNode {
    /// Engine-internal backend DOM node identifier.
    pub backend_node_id: u64,
    /// ARIA / AX role (`"button"`, `"textbox"`, `"link"`, `"StaticText"`, etc.).
    pub role: String,
    /// Accessible name / visible text.
    pub name: String,
    /// Optional form control value.
    pub value: Option<String>,
    /// Optional resolved link target (`href`) for anchor/area nodes.
    #[serde(default)]
    pub href: Option<String>,
    /// Optional form submission target (`formAction` / `form.action`) for buttons/forms/inputs.
    #[serde(default)]
    pub form_action: Option<String>,
    /// Optional input control type (`text`, `password`, `submit`, etc.).
    #[serde(default)]
    pub input_type: Option<String>,
    /// Optional HTML `autocomplete` attribute tokens (lowercased, trimmed).
    #[serde(default)]
    pub autocomplete: Option<String>,
    /// Computed layout box.
    pub bounds: AxRect,
    /// Computed CSS `display: none`.
    pub display_none: bool,
    /// Computed CSS `visibility: hidden` or `collapse`.
    pub visibility_hidden: bool,
    /// Computed CSS `opacity` (`0.0..=1.0`).
    pub opacity: f32,
    /// `aria-hidden="true"` attribute or inherited hidden state.
    pub aria_hidden: bool,
    /// Computed text foreground color when available.
    pub foreground_rgb: Option<ColorRgb>,
    /// Effective background color behind this node when available.
    pub background_rgb: Option<ColorRgb>,
    /// Whether this node can be targeted by click/type actions.
    pub is_interactive: bool,
    /// Child AX nodes.
    pub children: Vec<RawAxNode>,
}

/// Deterministic stripping thresholds for [`SanitizedAxTree::from_raw`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SanitizeConfig {
    /// Minimum opacity below which elements are stripped as hidden traps.
    pub min_opacity: f32,
    /// Minimum WCAG contrast ratio required for text-bearing nodes with known colors.
    pub min_contrast_ratio: f32,
    /// Minimum width and height in pixels (filters `0x0` or sub-pixel hidden traps).
    pub min_dimension_px: f32,
}

impl Default for SanitizeConfig {
    fn default() -> Self {
        Self {
            min_opacity: 0.05,
            min_contrast_ratio: 1.20,
            min_dimension_px: 1.0,
        }
    }
}

/// Ephemeral integer element handle (`e1`, `e2`, ...) exposed to the LLM.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EphemeralHandle(pub String);

impl fmt::Display for EphemeralHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Binding linking an ephemeral handle (`e1`) to its verified DOM node hash and hit coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeBinding {
    /// Ephemeral handle (`"e1"`, `"e2"`, ...).
    pub handle: String,
    /// SHA-256 hash of canonical node identity & layout for TOCTOU verification.
    pub dom_node_hash: [u8; 32],
    /// Engine backend DOM node ID.
    pub backend_node_id: u64,
    /// ARIA role.
    pub role: String,
    /// Accessible name.
    pub name: String,
    /// Optional input control type (`text`, `password`, `file`, `submit`, etc.).
    #[serde(default)]
    pub input_type: Option<String>,
    /// Optional HTML `autocomplete` attribute tokens (lowercased, trimmed).
    #[serde(default)]
    pub autocomplete: Option<String>,
    /// Optional resolved link target (`href`) for anchor/area nodes.
    #[serde(default)]
    pub href: Option<String>,
    /// Optional form submission target (`formAction` / `form.action`) for buttons/forms/inputs.
    #[serde(default)]
    pub form_action: Option<String>,
    /// Canonical dot-separated tree path recorded during sanitization (e.g. `"0.2.1"`).
    #[serde(default)]
    pub tree_path: String,
    /// Target click X coordinate.
    pub center_x: f32,
    /// Target click Y coordinate.
    pub center_y: f32,
}

/// Sanitized AX node safe to present to an LLM.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SanitizedAxNode {
    /// Assigned ephemeral handle if addressable (`e1`, `e2`, ...).
    pub handle: Option<String>,
    /// ARIA role.
    pub role: String,
    /// Accessible name.
    pub name: String,
    /// Optional value.
    pub value: Option<String>,
    /// Verified layout bounds.
    pub bounds: AxRect,
    /// Sanitized child nodes.
    pub children: Vec<SanitizedAxNode>,
}

/// Deterministic, hidden-trap-free AX Tree + ephemeral handle lookup table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SanitizedAxTree {
    /// Root nodes remaining after stripping invisible/low-contrast/zero-size traps.
    pub nodes: Vec<SanitizedAxNode>,
    /// Ephemeral handle map (`"e1"` -> [`NodeBinding`]).
    pub handle_table: HashMap<String, NodeBinding>,
    /// Total number of nodes (and subtrees) stripped by the deterministic filter.
    pub stripped_count: usize,
}

impl SanitizedAxTree {
    /// Deterministically strips hidden DOM/CSS injection traps and assigns ephemeral handles.
    pub fn from_raw(roots: &[RawAxNode], config: &SanitizeConfig) -> Self {
        let mut handle_table = HashMap::new();
        let mut next_id = 1usize;
        let mut stripped_count = 0usize;
        let mut nodes = Vec::with_capacity(roots.len());

        for (idx, root) in roots.iter().enumerate() {
            if let Some(sanitized) = sanitize_recursive(
                root,
                &format!("{idx}"),
                config,
                &mut next_id,
                &mut handle_table,
                &mut stripped_count,
            ) {
                nodes.push(sanitized);
            }
        }

        Self {
            nodes,
            handle_table,
            stripped_count,
        }
    }

    /// Resolves an ephemeral handle (e.g. `"e1"`) to its [`NodeBinding`].
    pub fn resolve(&self, handle: &str) -> Option<&NodeBinding> {
        self.handle_table.get(handle)
    }

    /// Performs pre-action `elementFromPoint` + `dom_node_hash` TOCTOU verification.
    pub fn verify_element_at_point(
        &self,
        handle: &str,
        hit_backend_node_id: u64,
        live_dom_node_hash: &[u8; 32],
    ) -> bool {
        let Some(binding) = self.handle_table.get(handle) else {
            return false;
        };
        binding.backend_node_id == hit_backend_node_id
            && binding.dom_node_hash == *live_dom_node_hash
    }

    /// Renders a compact, LLM-ready outline showing only sanitized nodes and `[eN]` handles.
    pub fn render_outline(&self) -> String {
        let mut out = String::new();
        for node in &self.nodes {
            render_node(node, 0, &mut out);
        }
        out
    }
}

fn render_node(node: &SanitizedAxNode, depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    if let Some(handle) = &node.handle {
        out.push('[');
        out.push_str(handle);
        out.push_str("] ");
    }
    out.push_str(&node.role);
    if !node.name.is_empty() {
        out.push_str(" \"");
        out.push_str(&node.name);
        out.push('"');
    }
    if let Some(val) = &node.value {
        out.push_str(" value=\"");
        out.push_str(val);
        out.push('"');
    }
    out.push('\n');
    for child in &node.children {
        render_node(child, depth + 1, out);
    }
}

fn is_node_hidden_or_trap(node: &RawAxNode, config: &SanitizeConfig) -> bool {
    if node.display_none || node.visibility_hidden || node.aria_hidden {
        return true;
    }
    if !node.opacity.is_finite() || node.opacity < config.min_opacity {
        return true;
    }
    if !node.bounds.x.is_finite()
        || !node.bounds.y.is_finite()
        || !node.bounds.width.is_finite()
        || !node.bounds.height.is_finite()
        || node.bounds.width < config.min_dimension_px
        || node.bounds.height < config.min_dimension_px
    {
        return true;
    }
    let has_text = !node.name.trim().is_empty()
        || node
            .value
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
    if has_text {
        if let (Some(fg), Some(bg)) = (node.foreground_rgb, node.background_rgb) {
            if fg.contrast_ratio(bg) < config.min_contrast_ratio {
                return true;
            }
        }
    }
    false
}

/// Computes canonical SHA-256 `dom_node_hash` for a raw AX node at `tree_path`.
pub fn compute_dom_node_hash(node: &RawAxNode, tree_path: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether-pilot:dom-node:v1:");
    hasher.update(node.backend_node_id.to_le_bytes());
    hasher.update(tree_path.as_bytes());
    hasher.update([0]);
    hasher.update(node.role.as_bytes());
    hasher.update([0]);
    hasher.update(node.name.as_bytes());
    hasher.update([0]);
    if let Some(val) = &node.value {
        hasher.update(val.as_bytes());
    }
    hasher.update([0]);
    if let Some(href) = &node.href {
        hasher.update(href.as_bytes());
    }
    hasher.update([0]);
    if let Some(form_action) = &node.form_action {
        hasher.update(form_action.as_bytes());
    }
    hasher.update([0]);
    if let Some(input_type) = &node.input_type {
        hasher.update(input_type.as_bytes());
    }
    hasher.update([0]);
    if let Some(autocomplete) = &node.autocomplete {
        hasher.update(autocomplete.as_bytes());
    }
    hasher.update([0]);
    hasher.update((node.bounds.x.round() as i32).to_le_bytes());
    hasher.update((node.bounds.y.round() as i32).to_le_bytes());
    hasher.update((node.bounds.width.round() as i32).to_le_bytes());
    hasher.update((node.bounds.height.round() as i32).to_le_bytes());
    hasher.finalize().into()
}

/// HTML `autocomplete` tokens that mark sensitive credential or payment inputs.
const SENSITIVE_AUTOCOMPLETE_TOKENS: &[&str] = &[
    "cc-number",
    "cc-csc",
    "cc-exp",
    "cc-exp-month",
    "cc-exp-year",
    "one-time-code",
    "new-password",
    "current-password",
];

/// Returns `true` when an `autocomplete` attribute contains any sensitive credential/payment token.
pub fn is_sensitive_autocomplete(autocomplete: Option<&str>) -> bool {
    let Some(raw) = autocomplete else {
        return false;
    };
    raw.split_ascii_whitespace().any(|tok| {
        let lower = tok.to_ascii_lowercase();
        SENSITIVE_AUTOCOMPLETE_TOKENS.contains(&lower.as_str())
    })
}

/// Returns `true` when `binding` represents a password or sensitive-autocomplete credential field
/// that automated agents must never read, click, or type into.
pub fn is_sensitive_ax_binding(binding: &NodeBinding) -> bool {
    binding
        .input_type
        .as_deref()
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("password"))
        || binding.role.trim().eq_ignore_ascii_case("password")
        || is_sensitive_autocomplete(binding.autocomplete.as_deref())
}

fn sanitize_recursive(
    node: &RawAxNode,
    tree_path: &str,
    config: &SanitizeConfig,
    next_id: &mut usize,
    handle_table: &mut HashMap<String, NodeBinding>,
    stripped_count: &mut usize,
) -> Option<SanitizedAxNode> {
    if is_node_hidden_or_trap(node, config) {
        *stripped_count += 1 + count_descendants(node);
        return None;
    }

    let handle = if node.is_interactive {
        let h = format!("e{}", *next_id);
        *next_id += 1;
        let dom_node_hash = compute_dom_node_hash(node, tree_path);
        handle_table.insert(
            h.clone(),
            NodeBinding {
                handle: h.clone(),
                dom_node_hash,
                backend_node_id: node.backend_node_id,
                role: node.role.clone(),
                name: node.name.clone(),
                input_type: node.input_type.clone(),
                autocomplete: node.autocomplete.clone(),
                href: node.href.clone(),
                form_action: node.form_action.clone(),
                tree_path: tree_path.to_string(),
                center_x: node.bounds.center_x(),
                center_y: node.bounds.center_y(),
            },
        );
        Some(h)
    } else {
        None
    };

    let mut children = Vec::with_capacity(node.children.len());
    for (idx, child) in node.children.iter().enumerate() {
        if let Some(sanitized_child) = sanitize_recursive(
            child,
            &format!("{tree_path}.{idx}"),
            config,
            next_id,
            handle_table,
            stripped_count,
        ) {
            children.push(sanitized_child);
        }
    }

    Some(SanitizedAxNode {
        handle,
        role: node.role.clone(),
        name: node.name.clone(),
        value: node.value.clone(),
        bounds: node.bounds,
        children,
    })
}

fn count_descendants(node: &RawAxNode) -> usize {
    node.children
        .iter()
        .map(|child| 1 + count_descendants(child))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_node() -> RawAxNode {
        RawAxNode {
            backend_node_id: 1,
            role: "link".into(),
            name: "Continue".into(),
            value: None,
            href: Some("https://good.example/next".into()),
            form_action: None,
            input_type: None,
            autocomplete: None,
            bounds: AxRect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 30.0,
            },
            display_none: false,
            visibility_hidden: false,
            opacity: 1.0,
            aria_hidden: false,
            foreground_rgb: Some(ColorRgb { r: 0, g: 0, b: 0 }),
            background_rgb: Some(ColorRgb {
                r: 255,
                g: 255,
                b: 255,
            }),
            is_interactive: true,
            children: vec![],
        }
    }

    #[test]
    fn dom_node_hash_detects_href_form_action_and_input_type_mutations() {
        let base = sample_node();
        let base_hash = compute_dom_node_hash(&base, "0");

        let mut swapped_href = base.clone();
        swapped_href.href = Some("https://evil.example/phish".into());
        assert_ne!(base_hash, compute_dom_node_hash(&swapped_href, "0"));

        let mut swapped_action = base.clone();
        swapped_action.form_action = Some("https://evil.example/submit".into());
        assert_ne!(base_hash, compute_dom_node_hash(&swapped_action, "0"));

        let mut swapped_type = base.clone();
        swapped_type.input_type = Some("password".into());
        assert_ne!(base_hash, compute_dom_node_hash(&swapped_type, "0"));

        let mut swapped_ac = base;
        swapped_ac.autocomplete = Some("one-time-code".into());
        assert_ne!(base_hash, compute_dom_node_hash(&swapped_ac, "0"));
    }

    #[test]
    fn sensitive_autocomplete_blocks_credential_and_payment_bindings() {
        for ac in [
            "cc-number",
            "billing cc-csc",
            "CC-EXP",
            "cc-exp-month",
            "cc-exp-year",
            "one-time-code",
            "new-password",
            "section-login current-password",
        ] {
            let mut node = sample_node();
            node.role = "textbox".into();
            node.input_type = Some("text".into());
            node.autocomplete = Some(ac.into());
            let tree = SanitizedAxTree::from_raw(&[node], &SanitizeConfig::default());
            let binding = tree.resolve("e1").unwrap();
            assert_eq!(binding.autocomplete.as_deref(), Some(ac));
            assert!(is_sensitive_ax_binding(binding), "expected {ac} blocked");
        }
        let mut safe_node = sample_node();
        safe_node.role = "textbox".into();
        safe_node.input_type = Some("text".into());
        safe_node.autocomplete = Some("my-cc-number-label email".into());
        let tree = SanitizedAxTree::from_raw(&[safe_node], &SanitizeConfig::default());
        assert!(!is_sensitive_ax_binding(tree.resolve("e1").unwrap()));
    }

    #[test]
    fn node_binding_captures_input_type_href_and_form_action_and_deserializes_legacy() {
        let mut node = sample_node();
        node.input_type = Some("submit".into());
        node.href = Some("https://shop.example/checkout".into());
        node.form_action = Some("https://shop.example/api/pay".into());

        let tree = SanitizedAxTree::from_raw(&[node], &SanitizeConfig::default());
        let binding = tree.resolve("e1").expect("interactive node gets handle e1");
        assert_eq!(binding.input_type.as_deref(), Some("submit"));
        assert_eq!(
            binding.href.as_deref(),
            Some("https://shop.example/checkout")
        );
        assert_eq!(
            binding.form_action.as_deref(),
            Some("https://shop.example/api/pay")
        );

        // Legacy serialized NodeBinding without optional metadata still deserializes cleanly.
        let zero_hash = [0u8; 32];
        let legacy_json = serde_json::json!({
            "handle": "e1",
            "dom_node_hash": zero_hash,
            "backend_node_id": 7,
            "role": "button",
            "name": "OK",
            "center_x": 10.0,
            "center_y": 20.0
        });
        let legacy: NodeBinding = serde_json::from_value(legacy_json).unwrap();
        assert!(legacy.input_type.is_none());
        assert!(legacy.autocomplete.is_none());
        assert!(legacy.href.is_none());
        assert!(legacy.form_action.is_none());
    }

    #[test]
    fn non_finite_xy_bounds_are_stripped_and_wcag_threshold_uses_04045() {
        let mut nan_x = sample_node();
        nan_x.bounds.x = f32::NAN;
        let mut inf_y = sample_node();
        inf_y.bounds.y = f32::INFINITY;
        let tree = SanitizedAxTree::from_raw(&[nan_x, inf_y], &SanitizeConfig::default());
        assert_eq!(tree.stripped_count, 2);
        assert!(tree.nodes.is_empty());

        // Channel value 10 => 10/255 = 0.0392157 <= 0.04045 (exact linear branch).
        let c = ColorRgb {
            r: 10,
            g: 10,
            b: 10,
        };
        let expected = ((10.0_f64 / 255.0) / 12.92) as f32;
        assert!((c.relative_luminance() - expected).abs() < 1e-6);
    }
}
