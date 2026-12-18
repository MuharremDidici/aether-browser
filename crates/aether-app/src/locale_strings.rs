//! Localized native context-menu, selection mini-toolbar, and folder-picker strings.

use std::sync::{LazyLock, Mutex};

#[derive(Debug, Clone)]
pub struct LocaleStrings {
    #[allow(dead_code)]
    pub lang: String,
    pub open_link_tab: &'static str,
    pub open_link_window: &'static str,
    pub open_link_split: &'static str,
    pub open_link_private: &'static str,
    pub copy_link: &'static str,
    pub save_reading_list: &'static str,
    pub open_image_tab: &'static str,
    pub copy_image_address: &'static str,
    pub save_image_as: &'static str,
    pub search_selection: &'static str,
    pub translate_selection: &'static str,
    pub pip: &'static str,
    pub translate_page: &'static str,
    pub save_pdf: &'static str,
    pub screenshot: &'static str,
    pub view_source: &'static str,
    pub inspect: &'static str,
    pub mini_copy: &'static str,
    pub mini_search: &'static str,
    pub mini_open: &'static str,
    pub mini_translate: &'static str,
    pub select_download_folder: &'static str,
}

impl LocaleStrings {
    pub fn for_language(lang: &str) -> Self {
        let norm = lang
            .trim()
            .split(['-', '_'])
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase();
        match norm.as_str() {
            "tr" => Self {
                lang: "tr".into(),
                open_link_tab: "Bağlantıyı Yeni Sekmede Aç",
                open_link_window: "Bağlantıyı Yeni Pencerede Aç",
                open_link_split: "Bağlantıyı Bölünmüş Görünümde Aç",
                open_link_private: "Bağlantıyı Gizli Sekmede Aç",
                copy_link: "Bağlantı Adresini Kopyala",
                save_reading_list: "Okuma Listesine Kaydet",
                open_image_tab: "Görseli Yeni Sekmede Aç",
                copy_image_address: "Görsel Adresini Kopyala",
                save_image_as: "Görseli Farklı Kaydet",
                search_selection: "Yeni sekmede ara",
                translate_selection: "Seçimi çevir",
                pip: "Resim içinde Resim",
                translate_page: "Sayfayı çevir",
                save_pdf: "PDF olarak kaydet",
                screenshot: "Ekran Görüntüsü Al",
                view_source: "Sayfa Kaynağını Görüntüle",
                inspect: "Öğeyi İncele",
                mini_copy: "Kopyala",
                mini_search: "Ara",
                mini_open: "Aç",
                mini_translate: "Çevir",
                select_download_folder: "İndirme Klasörünü Seç",
            },
            "de" => Self {
                lang: "de".into(),
                open_link_tab: "Link in neuem Tab öffnen",
                open_link_window: "Link in neuem Fenster öffnen",
                open_link_split: "Link in geteilter Ansicht öffnen",
                open_link_private: "Link in privatem Tab öffnen",
                copy_link: "Link-Adresse kopieren",
                save_reading_list: "In Leseliste speichern",
                open_image_tab: "Bild in neuem Tab öffnen",
                copy_image_address: "Bildadresse kopieren",
                save_image_as: "Bild speichern unter",
                search_selection: "In neuem Tab suchen",
                translate_selection: "Auswahl übersetzen",
                pip: "Bild-in-Bild",
                translate_page: "Seite übersetzen",
                save_pdf: "Als PDF speichern",
                screenshot: "Screenshot aufnehmen",
                view_source: "Seitenquelltext anzeigen",
                inspect: "Element untersuchen",
                mini_copy: "Kopieren",
                mini_search: "Suchen",
                mini_open: "Öffnen",
                mini_translate: "Übersetzen",
                select_download_folder: "Download-Ordner auswählen",
            },
            "fr" => Self {
                lang: "fr".into(),
                open_link_tab: "Ouvrir le lien dans un nouvel onglet",
                open_link_window: "Ouvrir le lien dans une nouvelle fenêtre",
                open_link_split: "Ouvrir le lien en vue scindée",
                open_link_private: "Ouvrir le lien dans un onglet privé",
                copy_link: "Copier l'adresse du lien",
                save_reading_list: "Enregistrer dans la liste de lecture",
                open_image_tab: "Ouvrir l'image dans un nouvel onglet",
                copy_image_address: "Copier l'adresse de l'image",
                save_image_as: "Enregistrer l'image sous",
                search_selection: "Rechercher dans un nouvel onglet",
                translate_selection: "Traduire la sélection",
                pip: "Image dans l'image",
                translate_page: "Traduire la page",
                save_pdf: "Enregistrer en PDF",
                screenshot: "Prendre une capture d'écran",
                view_source: "Afficher le code source",
                inspect: "Inspecter l'élément",
                mini_copy: "Copier",
                mini_search: "Rechercher",
                mini_open: "Ouvrir",
                mini_translate: "Traduire",
                select_download_folder: "Sélectionner le dossier de téléchargement",
            },
            "es" => Self {
                lang: "es".into(),
                open_link_tab: "Abrir enlace en una pestaña nueva",
                open_link_window: "Abrir enlace en una ventana nueva",
                open_link_split: "Abrir enlace en vista dividida",
                open_link_private: "Abrir enlace en pestaña privada",
                copy_link: "Copiar dirección del enlace",
                save_reading_list: "Guardar en la lista de lectura",
                open_image_tab: "Abrir imagen en una pestaña nueva",
                copy_image_address: "Copiar dirección de la imagen",
                save_image_as: "Guardar imagen como",
                search_selection: "Buscar en una pestaña nueva",
                translate_selection: "Traducir selección",
                pip: "Imagen en imagen",
                translate_page: "Traducir página",
                save_pdf: "Guardar como PDF",
                screenshot: "Capturar pantalla",
                view_source: "Ver código fuente",
                inspect: "Inspeccionar elemento",
                mini_copy: "Copiar",
                mini_search: "Buscar",
                mini_open: "Abrir",
                mini_translate: "Traducir",
                select_download_folder: "Seleccionar carpeta de descargas",
            },
            _ => Self {
                lang: "en".into(),
                open_link_tab: "Open Link in New Tab",
                open_link_window: "Open Link in New Window",
                open_link_split: "Open Link in Split View",
                open_link_private: "Open Link in Private Tab",
                copy_link: "Copy Link Address",
                save_reading_list: "Save Link to Reading List",
                open_image_tab: "Open Image in New Tab",
                copy_image_address: "Copy Image Address",
                save_image_as: "Save Image As",
                search_selection: "Search in New Tab",
                translate_selection: "Translate Selection",
                pip: "Picture-in-Picture",
                translate_page: "Translate Page",
                save_pdf: "Save as PDF",
                screenshot: "Take Screenshot",
                view_source: "View Page Source",
                inspect: "Inspect Element",
                mini_copy: "Copy",
                mini_search: "Search",
                mini_open: "Open",
                mini_translate: "Translate",
                select_download_folder: "Select Download Folder",
            },
        }
    }
}

impl Default for LocaleStrings {
    fn default() -> Self {
        Self::for_language("en")
    }
}

pub(crate) static GLOBAL_LOCALE: LazyLock<Mutex<LocaleStrings>> =
    LazyLock::new(|| Mutex::new(LocaleStrings::default()));

pub fn current_global_locale() -> LocaleStrings {
    GLOBAL_LOCALE.lock().map(|g| g.clone()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_default_locales_fall_back_to_english() {
        assert_eq!(LocaleStrings::default().lang, "en");
        assert_eq!(LocaleStrings::for_language("").lang, "en");
        assert_eq!(LocaleStrings::for_language("ja-JP").lang, "en");
        assert_eq!(LocaleStrings::for_language("zz").lang, "en");
        assert_eq!(LocaleStrings::for_language("tr-TR").lang, "tr");
        assert_eq!(LocaleStrings::for_language("de").lang, "de");
        assert_eq!(LocaleStrings::for_language("fr_FR").lang, "fr");
        assert_eq!(LocaleStrings::for_language("es-ES").lang, "es");
    }
}
