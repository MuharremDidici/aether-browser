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
pub fn show_selection_translation<W: AsWebViewRef + ?Sized>(_webview: &W, _translated: &str) {}
#[allow(dead_code)]
pub fn update_selection_toolbar_locale<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _locale: &crate::app_runtime::LocaleStrings,
) {
}
pub fn fill_credentials_in_tab<W: AsWebViewRef + ?Sized>(
    _webview: &W,
    _username: &str,
    _password: &str,
) {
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
