mod matching;
mod math;
mod resolve;
mod suggestions;

#[cfg(test)]
mod tests;

pub use math::evaluate_safe_math;
pub use resolve::{
    resolve_omnibox_input, resolve_omnibox_input_with_custom, BangDef, SearchEngineDef,
    BANG_DEFINITIONS, SEARCH_ENGINES,
};
pub use suggestions::{
    build_omnibox_suggestions, build_omnibox_suggestions_with_options,
    build_omnibox_suggestions_with_workspace, OmniboxWorkspaceContext,
};
