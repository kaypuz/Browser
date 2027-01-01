//! Ayarlar ve oturum (açık sekmeler) dosyaları.
//!
//! Dosya bozuksa ya da yoksa varsayılanlar kullanılır; tarayıcı hiçbir zaman
//! bir ayar dosyası yüzünden açılmamazlık etmez.

use crate::security::SitePermissions;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const APP_DIR: &str = "hafif";

pub const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("DuckDuckGo", "https://duckduckgo.com/?q={}"),
    ("Google", "https://www.google.com/search?q={}"),
    ("Bing", "https://www.bing.com/search?q={}"),
    ("Brave Search", "https://search.brave.com/search?q={}"),
    ("Startpage", "https://www.startpage.com/do/search?q={}"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `{}` aranan kelimelerle değiştirilir.
    pub search_engine: String,
    /// Arka plandaki sekme kaç dakika sonra uyusun. 0 = uyutma.
    pub sleep_after_minutes: u32,
    /// Ekran kartı hızlandırması. Kapatmak VRAM'i neredeyse sıfıra indirir,
    /// ama video ve animasyonlar işlemciye yüklenir. Yeniden başlatınca geçerli.
    pub hardware_acceleration: bool,
    /// Daha az süreç ve önbellek: RAM düşer, geri/ileri biraz yavaşlar.
    /// Yeniden başlatınca geçerli.
    pub low_memory_mode: bool,
    /// Kapatırken açık sekmeleri hatırla. Geri gelen sekmeler uyur durumda açılır.
    pub restore_session: bool,
    /// Yeni sekmede açılacak adres. Boşsa sayfa boş açılır (en az RAM).
    pub new_tab_url: String,
    /// Reklam ve takipçi sunucularına giden istekleri engelle.
    pub block_ads: bool,
    /// Arayüz ve sitelere bildirilen renk tercihi.
    pub theme: Theme,
    /// Kendi koyu teması olmayan siteleri de karart (koyu temadayken).
    pub force_dark_pages: bool,
    /// Adres çubuğunun altındaki yer imleri çubuğu.
    pub show_bookmarks_bar: bool,
    /// Ziyaret edilen sayfaları geçmişe yaz. Gizli sekmeler hiçbir zaman yazılmaz.
    pub save_history: bool,
    /// `http://` ile açılan siteleri `https://` ile aç.
    pub https_only: bool,
    /// Hafif kapanınca (bir sonraki açılışta kesin olarak) çerezleri ve site verilerini sil.
    pub clear_on_exit: bool,
    /// Kamera, mikrofon, konum… isteklerine verilecek cevap.
    pub permissions: SitePermissions,
    /// Arada bir yeni Hafif sürümü var mı diye bak (sadece haber verir, kendisi kurmaz).
    pub check_updates: bool,
    /// Giriş yapınca şifreyi kaydetmeyi öner (Windows; şifreleri WebView2 saklar).
    pub save_passwords: bool,
    /// Araç çubuğunda toplam RAM kullanımını göster.
    pub show_memory: bool,
    /// Tam ekran bir oyun öndeyken çizimi durdur ve önceliği düşür (Windows).
    pub game_mode: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            search_engine: SEARCH_ENGINES[0].1.to_string(),
            sleep_after_minutes: 10,
            hardware_acceleration: true,
            low_memory_mode: true,
            restore_session: true,
            new_tab_url: String::new(),
            block_ads: true,
            theme: Theme::System,
            force_dark_pages: false,
            show_bookmarks_bar: true,
            save_history: true,
            https_only: false,
            clear_on_exit: false,
            permissions: SitePermissions::default(),
            check_updates: true,
            save_passwords: true,
            show_memory: true,
            game_mode: true,
        }
    }
}

impl Settings {
    /// Kullanıcıdan gelen değerleri güvenli aralığa çeker.
    pub fn sanitized(mut self) -> Self {
        if !self.search_engine.contains("{}") || !self.search_engine.starts_with("http") {
            self.search_engine = Settings::default().search_engine;
        }
        self.sleep_after_minutes = self.sleep_after_minutes.min(24 * 60);
        self.new_tab_url = self.new_tab_url.trim().to_string();
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<String>,
    /// `tabs` ile aynı sırada; uyuyan sekmeler açılışta başlıklarıyla görünsün diye.
    pub titles: Vec<String>,
    pub active: usize,
    /// `tabs` ile aynı sırada: sabitlenmiş sekmeler.
    #[serde(default)]
    pub pinned: Vec<bool>,
}

pub struct Paths {
    pub settings: PathBuf,
    pub session: PathBuf,
    /// Çerezler, önbellek ve site verileri.
    pub web_data: PathBuf,
    /// İndirilen reklam listeleri ve derlenmiş kuralları.
    pub ad_lists: PathBuf,
    pub bookmarks: PathBuf,
    pub history: PathBuf,
    pub downloads: PathBuf,
    /// Site başına yakınlaştırma.
    pub zoom: PathBuf,
    /// Güncelleme denetiminin durumu.
    pub update: PathBuf,
    /// İkinci kez çalıştırılan Hafif'in isteğini bıraktığı yer: Windows'ta klasör, Linux'ta soket.
    pub handover: PathBuf,
}

impl Paths {
    pub fn detect() -> Self {
        let config = dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(APP_DIR);
        let data = dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(APP_DIR);
        Self {
            settings: config.join("settings.json"),
            session: data.join("session.json"),
            web_data: data.join("web"),
            ad_lists: data.join("reklam-engelleyici"),
            bookmarks: data.join("bookmarks.json"),
            history: data.join("history.json"),
            downloads: data.join("downloads.json"),
            zoom: data.join("zoom.json"),
            update: data.join("update.json"),
            handover: data.join(if cfg!(windows) { "istek" } else { "hafif.sock" }),
        }
    }
}

pub fn load<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Önce geçici dosyaya yazar, sonra yerine taşır; yarım yazılmış dosya kalmaz.
pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"sleep_after_minutes": 3}"#).unwrap();
        assert_eq!(s.sleep_after_minutes, 3);
        assert_eq!(s.search_engine, Settings::default().search_engine);
        assert!(s.restore_session);
    }

    #[test]
    fn broken_or_missing_file_gives_defaults() {
        let dir = std::env::temp_dir().join(format!("hafif-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let broken = dir.join("broken.json");
        fs::write(&broken, "{ bu json değil").unwrap();
        assert_eq!(load::<Settings>(&broken), Settings::default());
        assert_eq!(load::<Session>(&dir.join("yok.json")), Session::default());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = std::env::temp_dir().join(format!("hafif-rt-{}", std::process::id()));
        let path = dir.join("alt").join("session.json");
        let session = Session {
            tabs: vec!["https://a.example".into()],
            titles: vec!["A".into()],
            active: 0,
            pinned: vec![true],
        };
        save(&path, &session).unwrap();
        assert_eq!(load::<Session>(&path), session);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_session_files_without_titles_still_load() {
        let s: Session =
            serde_json::from_str(r#"{"tabs":["https://a.example"],"active":0}"#).unwrap();
        assert_eq!(s.tabs.len(), 1);
        assert!(s.titles.is_empty());
        assert!(s.pinned.is_empty());
    }

    #[test]
    fn theme_is_stored_in_lowercase() {
        let s: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(s.theme, Theme::Dark);
        assert!(s.block_ads);
        assert!(
            serde_json::to_string(&s)
                .unwrap()
                .contains(r#""theme":"dark""#)
        );
    }

    #[test]
    fn sanitize_rejects_bad_search_engine() {
        let s = Settings {
            search_engine: "javascript:alert(1)".into(),
            ..Settings::default()
        };
        assert_eq!(
            s.sanitized().search_engine,
            Settings::default().search_engine
        );
    }
}
