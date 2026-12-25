use super::super::AsWebViewRef;

pub fn post_chrome_json<W: AsWebViewRef + ?Sized>(_webview: &W, _json: &str) -> bool {
    false
}
pub fn write_text_to_clipboard(_text: &str) -> bool {
    false
}
#[allow(dead_code)]
pub fn read_text_from_clipboard() -> Option<String> {
    None
}
pub fn clear_clipboard_if_matches(_expected: &str) -> bool {
    false
}
pub fn paste_text_in_tab<W: AsWebViewRef + ?Sized>(_webview: &W) {}
#[allow(clippy::too_many_arguments)]
pub fn send_selection_translation_start<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: &str,
    _request_id: &str,
    _source_text: &str,
    _source_lang: &str,
    _target_lang: &str,
    _truncated: bool,
    _origin: &str,
) {
}
pub fn send_selection_translation_result<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: &str,
    _request_id: &str,
    _result: &Result<crate::translator::TranslateResult, crate::translator::TranslateError>,
    _target_lang: &str,
    _truncated: bool,
) {
}
pub fn update_selection_toolbar_locale<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: &str,
    _locale: &crate::app_runtime::LocaleStrings,
) {
}
pub fn update_selection_toolbar_theme<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _tab_id: &str,
    _theme: &str,
) {
}
pub fn fill_credentials_in_tab<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _username: &str,
    _password: &str,
) {
}
#[allow(dead_code)]
pub fn fill_credentials_in_tab_for_origin<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _username: &str,
    _password: &str,
    _expected_origin: &str,
) -> Result<(), String> {
    Err("Credential autofill is only supported on Windows".to_string())
}
pub fn fill_generated_password_in_tab<W: AsWebViewRef + ?Sized>(_webview: &W, _password: &str) {}
#[allow(dead_code)]
pub fn fill_generated_password_in_tab_for_origin<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _password: &str,
    _expected_origin: &str,
) -> Result<(), String> {
    Err("Password autofill is only supported on Windows".to_string())
}
#[allow(dead_code)]
pub fn fill_credentials_in_tab_if_empty<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _username: &str,
    _password: &str,
) {
}
pub fn cleanup_tab_bridge_token(_tab_id: &str) {}
pub fn start_element_zapper<W: AsWebViewRef + ?Sized>(_webview: &W, _tab_id: &str) -> bool {
    false
}
pub fn stop_element_zapper<W: AsWebViewRef + ?Sized>(_webview: &W, _tab_id: &str) -> bool {
    false
}
