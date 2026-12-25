mod matching;
mod math;
mod resolve;
mod suggestions;
mod suggestions_builders;

#[cfg(test)]
mod tests;

pub use math::evaluate_safe_math;
pub use resolve::{
    resolve_omnibox_input, resolve_omnibox_input_with_custom, BangDef, SearchEngineDef,
};
pub use suggestions::{
    build_omnibox_suggestions, build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext,
};
