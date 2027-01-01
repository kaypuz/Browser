//! Tarayıcının çekirdeği: pencere, üstteki arayüz (sekme çubuğu + adres çubuğu)
//! ve her sekme için bir webview.
//!
//! Kaynak tasarrufu buradan gelir:
//! - Arka plandaki sekme gizlenir ve sisteme "az bellek kullan" denir.
//! - Belirli süre kullanılmayan sekme uyutulur: webview'i tamamen kapatılır,
//!   sadece adresi ve başlığı saklanır. Tıklanınca kaldığı adresten yeniden açılır.
//! - Önceki oturumdan geri gelen sekmeler uyur durumda başlar.
//!
//! Gizli sekmeler kendi geçici veri deposuyla açılır; geçmişe ve oturuma yazılmaz,
//! kapanınca çerezleri ve site verileri silinir.

use crate::address;
use crate::adfilter::{self, Compiled, ListInfo, ListStore};
use crate::blocker::AdBlocker;
use crate::config::{self, Paths, SEARCH_ENGINES, Session, Settings, Theme};
use crate::default_browser::{self, Outcome};
use crate::downloads::{self, Downloads};
use crate::game;
use crate::import;
use crate::launch::Launch;
use crate::library::{self, Bookmark, Bookmarks, History};
use crate::memory;
use crate::platform;
use crate::security::{self, HttpsDecision, HttpsGuard, SitePermissions};
use crate::tabs::{TabId, TabStrip};
use crate::update::{self, UpdateState};
use crate::zoom::{self, Zoom};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, SystemTime};
use tao::event_loop::EventLoopProxy;
use tao::window::Window;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

/// Sekme çubuğu + araç çubuğu yüksekliği (mantıksal piksel). `ui/chrome.html` ile aynı olmalı.
const CHROME_HEIGHT: f64 = 80.0;
/// Pencerenin kendi başlık çubuğu yok; düğmeleri ve sürüklemeyi arayüz sağlar.
const OWN_TITLE_BAR: bool = cfg!(windows);
/// Yer imleri çubuğu açıksa arayüz bu kadar uzar.
const BOOKMARKS_BAR_HEIGHT: f64 = 28.0;
/// Hafif menüsünün genişliği; menü açıkken sayfa bu kadar sağa kayar. `ui/chrome.html` ile aynı olmalı.
const MENU_WIDTH: f64 = 340.0;
/// "Sayfada bul" çubuğu açıkken arayüz bu kadar uzar.
const FIND_BAR_HEIGHT: f64 = 40.0;
/// "Yeni sürüm var" bandının yüksekliği.
const UPDATE_BAR_HEIGHT: f64 = 36.0;
/// Adres çubuğunda gösterilen en fazla öneri.
const MAX_SUGGESTIONS: usize = 7;
/// Aranan metnin en fazla uzunluğu.
const MAX_FIND: usize = 500;
/// Sayfanın bildirebileceği en uzun simge adresi.
const MAX_ICON_URL: usize = 2048;
/// RAM göstergesinin yenilenme aralığı.
const MEMORY_EVERY: Duration = Duration::from_secs(5);
/// Hafif önde değilken RAM göstergesi daha seyrek ölçülür.
const MEMORY_EVERY_IN_BACKGROUND: Duration = Duration::from_secs(60);
/// Hafif önde değilken tam ekran oyun var mı diye bakma aralığı.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Tam ekran bu kadar sürerse oyun sayılır (Alt+Tab gibi kısa geçişler sayılmaz).
const GAME_AFTER: Duration = Duration::from_millis(1500);
const TICK_EVERY: Duration = Duration::from_secs(30);
/// Reklam listesi indirilemezse bu süre geçmeden yeniden denenmez.
const AD_LIST_RETRY: Duration = Duration::from_secs(60 * 60);
/// Bir sayfanın art arda sekme açarak tarayıcıyı boğmasını engeller.
const MIN_GAP_BETWEEN_PAGE_OPENED_TABS: Duration = Duration::from_millis(400);
const BLANK: &str = "about:blank";

const CHROME_HTML: &str = include_str!("ui/chrome.html");
const LOGO_SVG: &str = include_str!("../assets/hafif.svg");

/// Arayüz sayfası; logo dosya okumadan, sayfanın içine gömülür.
fn chrome_html() -> String {
    CHROME_HTML.replace("__LOGO__", &svg_data_url(LOGO_SVG))
}

fn svg_data_url(svg: &str) -> String {
    let mut out = String::from("data:image/svg+xml,");
    for c in svg.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        match c {
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '"' => out.push('\''),
            _ => out.push(c),
        }
    }
    out
}

fn lock(guard: &Mutex<HttpsGuard>) -> MutexGuard<'_, HttpsGuard> {
    guard
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sekmenin gitmek istediği adrese izin verilsin mi? http ise durdurulur, https'si açılır.
#[cfg(windows)]
fn allow_navigation(
    guard: &Mutex<HttpsGuard>,
    proxy: &EventLoopProxy<UserEvent>,
    tab: TabId,
    url: &str,
) -> bool {
    let decision = lock(guard).decide(tab, url, Instant::now());
    match decision {
        HttpsDecision::Pass => true,
        HttpsDecision::Upgrade(url) => {
            let _ = proxy.send_event(UserEvent::OpenSecure { tab, url });
            false
        }
        HttpsDecision::FellBack(host) => {
            let _ = proxy.send_event(UserEvent::HttpsUnavailable(host));
            true
        }
    }
}

const CONTENT_JS: &str = include_str!("ui/content.js");

/// Webview'lerden ana döngüye gelen olaylar.
#[derive(Debug)]
pub enum UserEvent {
    Chrome(String),
    /// Görev çubuğu menüsünden, başka bir programdan ya da ikinci kez çalıştırılınca gelen istek.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Launch(Launch),
    Content {
        tab: TabId,
        message: String,
    },
    PageLoad {
        tab: TabId,
        started: bool,
        url: String,
    },
    Title {
        tab: TabId,
        title: String,
    },
    /// Sayfa yeni pencere istedi; gizli sekmeden geldiyse yeni sekme de gizli açılır.
    OpenInNewTab {
        from: TabId,
        url: String,
    },
    DownloadStarted {
        url: String,
        path: PathBuf,
        private: bool,
    },
    DownloadFinished {
        url: String,
        path: Option<PathBuf>,
        success: bool,
    },
    /// Arka plandaki indirme bitti.
    AdListDownloaded(Result<Compiled, String>),
    /// Reklam kuralları derlendi (ya da derlenemedi).
    AdRulesReady(bool),
    /// Güncelleme denetimi bitti: son sürüm ya da hata.
    UpdateChecked(Result<String, String>),
    /// "Her zaman HTTPS": http isteği gönderilmeden durduruldu, yerine bu adres açılacak.
    #[cfg_attr(not(windows), allow(dead_code))]
    OpenSecure {
        tab: TabId,
        url: String,
    },
    /// Site https sunmuyor; http ile açıldı.
    #[cfg_attr(not(windows), allow(dead_code))]
    HttpsUnavailable(String),
    /// "Varsayılan yap" bitti.
    DefaultBrowser(Result<Outcome, String>),
    /// Arayüzdeki "Kapat" düğmesi; olay döngüsü (`main.rs`) işler.
    Quit,
    /// Öndeki pencere değişti (Windows).
    ForegroundChanged,
    /// Toplam RAM ölçüldü (bayt).
    MemoryMeasured(Option<u64>),
}

/// Arayüzden (chrome.html) gelen komutlar.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
enum ChromeCommand {
    Ready,
    Navigate {
        input: String,
    },
    Back,
    Forward,
    Reload,
    Stop,
    NewTab,
    CloseTab {
        id: TabId,
    },
    Activate {
        id: TabId,
    },
    SleepTab {
        id: TabId,
    },
    SleepBackground,
    NextTab,
    PrevTab,
    OpenPanel {
        panel: Panel,
    },
    ClosePanel,
    SaveSettings {
        settings: Settings,
    },
    ToggleAdBlock,
    UpdateAdList,
    ToggleDark,
    NewPrivateTab,
    /// Ön sekmeyi yer imlerine ekler ya da çıkarır.
    ToggleBookmark,
    RemoveBookmark {
        url: String,
    },
    RenameBookmark {
        url: String,
        title: String,
    },
    MoveBookmark {
        url: String,
        to: usize,
    },
    ToggleBookmarksBar,
    /// Yer imi ya da geçmişten bir adres açar.
    OpenUrl {
        url: String,
        new_tab: bool,
    },
    SearchHistory {
        query: String,
    },
    RemoveHistory {
        url: String,
    },
    ClearHistory,
    TogglePin {
        id: TabId,
    },
    ToggleMute {
        id: TabId,
    },
    MoveTab {
        id: TabId,
        to: usize,
    },
    /// Ctrl+1…9.
    SelectTab {
        index: usize,
    },
    DuplicateTab {
        id: TabId,
    },
    ReloadTab {
        id: TabId,
    },
    CloseOtherTabs {
        id: TabId,
    },
    /// Adres çubuğuna yazılan metin: öneriler gösterilir.
    Suggest {
        query: String,
    },
    SuggestClose,
    FindOpen,
    Find {
        query: String,
        #[serde(default)]
        back: bool,
    },
    FindClose,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Print,
    OpenDownload {
        id: u64,
    },
    ShowDownload {
        id: u64,
    },
    RemoveDownload {
        id: u64,
    },
    ClearDownloads,
    /// Çerezleri ve site verilerini hemen siler.
    ClearSiteData,
    /// Kayıtlı bütün şifreleri siler.
    ClearPasswords,
    /// Hafif'i varsayılan tarayıcı yapar.
    MakeDefault,
    /// Sekme çubuğunun boş yerinden tutup pencereyi taşıma.
    WindowDrag,
    /// Pencerenin üst kenarından boyutlandırma (öbür kenarlar sistemindir).
    WindowResizeTop,
    WindowMinimize,
    WindowMaximize,
    WindowClose,
    CheckUpdate,
    DismissUpdate,
    OpenUpdate,
    ImportBookmarks {
        source: usize,
    },
    /// Okuma modunu açar/kapatır.
    Reader,
    /// Kapatılan sekmeyi geri açar. `index` yoksa en son kapatılanı.
    ReopenClosed {
        #[serde(default)]
        index: Option<usize>,
    },
}

/// Arayüzün tüm pencereyi kapladığı sayfalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Panel {
    Settings,
    Bookmarks,
    History,
    /// Logoya tıklayınca açılan menü: sayfa görünür kalır, menünün yanına kayar.
    Menu,
    Downloads,
}

#[derive(Serialize)]
struct TabView<'a> {
    id: TabId,
    title: &'a str,
    url: &'a str,
    loading: bool,
    asleep: bool,
    private: bool,
    icon: &'a str,
    pinned: bool,
    muted: bool,
    audible: bool,
    /// Yakınlaştırma yüzdesi.
    zoom: u32,
    reader: bool,
}

#[derive(Serialize)]
struct ChromeState<'a> {
    tabs: Vec<TabView<'a>>,
    active: Option<TabId>,
    settings: &'a Settings,
    engines: Vec<Engine<'a>>,
    restart_needed: bool,
    /// Şu an koyu tema mı görünüyor (sistem ayarı dahil).
    dark: bool,
    adblock: AdBlockView,
    panel: Option<Panel>,
    bookmarks: &'a [Bookmark],
    /// Ön sekmenin adresi yer imlerinde mi.
    bookmarked: bool,
    history_count: usize,
    version: &'static str,
    closed: &'a [library::ClosedTab],
    /// Arayüzün sayfanın üstündeki yüksekliği (sekmeler + araç çubuğu + yer imleri + bul).
    top: f64,
    find_open: bool,
    downloads_running: usize,
    update: UpdateView<'a>,
    /// Yer imi aktarılabilecek tarayıcılar (Ayarlar açılınca bulunur).
    import_sources: Vec<&'a str>,
    /// Varsayılan tarayıcı Hafif mi; bu sistemde yapılamıyorsa `None`.
    default_browser: Option<bool>,
    can_save_passwords: bool,
    can_show_memory: bool,
    can_game_mode: bool,
    own_title_bar: bool,
    maximized: bool,
}

#[derive(Serialize)]
struct UpdateView<'a> {
    /// Bildirim bandında gösterilecek yeni sürüm.
    available: Option<&'a str>,
    latest: &'a str,
    /// Bulunan sürüm şu ankinden yeni mi (bildirim kapatılmış olsa da).
    newer: bool,
    checking: bool,
    /// Son denetim, Unix saniyesi; 0 = hiç.
    last_check: u64,
    /// Son denetim başarısız oldu.
    failed: bool,
}

#[derive(Serialize)]
struct DownloadView<'a> {
    id: u64,
    name: String,
    url: &'a str,
    path: &'a str,
    started: u64,
    state: downloads::State,
    /// Dosya hâlâ yerinde mi.
    exists: bool,
}

#[derive(Serialize)]
struct HistoryView<'a> {
    query: &'a str,
    entries: Vec<&'a library::HistoryEntry>,
    total: usize,
}

#[derive(Serialize)]
struct AdBlockView {
    enabled: bool,
    ready: bool,
    domains: usize,
    /// Unix saniyesi; 0 = sadece yerleşik liste.
    updated: u64,
    updating: bool,
}

#[derive(Serialize)]
struct Engine<'a> {
    name: &'a str,
    url: &'a str,
}

/// Webview'lerin yerleştiği yer. Linux'ta `gtk::Fixed` gerekir (X11 ve Wayland'da çalışsın diye).
struct Host {
    window: Window,
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
}

impl Host {
    fn new(window: Window) -> Self {
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            let fixed = gtk::Fixed::new();
            let vbox = window
                .default_vbox()
                .expect("tao pencere kutusu bulunamadı");
            vbox.pack_start(&fixed, true, true, 0);
            fixed.show_all();
            Self { window, fixed }
        }
        #[cfg(not(target_os = "linux"))]
        Self { window }
    }

    fn build<'a>(&'a self, builder: WebViewBuilder<'a>) -> wry::Result<WebView> {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            builder.build_gtk(&self.fixed)
        }
        #[cfg(not(target_os = "linux"))]
        builder.build_as_child(&self.window)
    }

    fn logical_size(&self) -> (f64, f64) {
        let size = self
            .window
            .inner_size()
            .to_logical::<f64>(self.window.scale_factor());
        (size.width, size.height)
    }
}

pub struct Browser {
    host: Host,
    context: WebContext,
    proxy: EventLoopProxy<UserEvent>,
    paths: Paths,
    /// Güncel ayarlar.
    settings: Settings,
    /// Açılışta geçerli olan ayarlar (GPU ve düşük bellek modu yeniden başlatma ister).
    startup_settings: Settings,
    chrome: WebView,
    tabs: TabStrip,
    views: HashMap<TabId, WebView>,
    panel: Option<Panel>,
    /// Sayfadaki bir video (ya da başka öğe) tam ekranda mı.
    fullscreen: bool,
    maximized: bool,
    scene: game::Scene,
    next_look: Instant,
    /// Tam ekran program ilk ne zaman görüldü.
    game_since: Option<Instant>,
    /// Hafif görünmüyor: hiçbir webview çizim yapmaz.
    resting: bool,
    throttle: game::Throttle,
    bookmarks: Bookmarks,
    history: History,
    history_dirty: bool,
    history_query: String,
    session_dirty: bool,
    next_tick: Instant,
    last_page_opened_tab: Option<Instant>,
    blocker: AdBlocker,
    ad_store: ListStore,
    ad_info: ListInfo,
    ad_updating: bool,
    /// Kullanıcı "şimdi güncelle" dediyse sonucu bildirilir.
    ad_update_manual: bool,
    ad_last_attempt: Option<Instant>,
    /// Sekmedeki sayfanın kozmetik kurallarına istisnalar ve "genel gizleme yok" bayrağı.
    cosmetic: HashMap<TabId, (HashSet<String>, bool)>,
    /// Adres çubuğunun önerileri açık: arayüz pencereyi kaplar, sayfa gizlenir.
    suggesting: bool,
    find_open: bool,
    zoom: Zoom,
    /// Gizli sekmelerde değiştirilen yakınlaştırma; diske yazılmaz.
    zoom_private: HashMap<String, f64>,
    downloads: Downloads,
    /// Site izinleri; her sekmenin izin işleyicisi buradan okur.
    permissions: Arc<RwLock<SitePermissions>>,
    /// "Her zaman HTTPS" kararları; Windows'ta sekmelerin gezinti işleyicisi de buraya sorar.
    https: Arc<Mutex<HttpsGuard>>,
    update: UpdateState,
    update_checking: bool,
    /// Kullanıcı "şimdi denetle" dediyse sonuç bildirilir.
    update_manual: bool,
    import_sources: Vec<import::Source>,
    is_default_browser: bool,
    next_memory: Instant,
    /// Ölçüm başka iş parçacığında sürüyor.
    measuring: bool,
    /// Göstergede yazan son metin.
    memory: String,
}

/// Sayfanın bildirdiği sınıf ve kimlik adları (kozmetik genel kurallar için).
#[derive(Deserialize)]
struct CosmeticNames {
    #[serde(default)]
    c: Vec<String>,
    #[serde(default)]
    i: Vec<String>,
}

impl Browser {
    pub fn new(window: Window, proxy: EventLoopProxy<UserEvent>) -> wry::Result<Self> {
        let paths = Paths::detect();
        let settings: Settings = config::load::<Settings>(&paths.settings).sanitized();
        let host = Host::new(window);
        platform::set_window_theme(&host.window, settings.theme);
        // "Kapatınca sil": önceki oturumun çerezleri ve site verileri, hiçbir sayfa
        // açılmadan silinir. macOS'ta veriler sistemin deposunda durur; aşağıda temizlenir.
        if settings.clear_on_exit
            && cfg!(not(target_os = "macos"))
            && let Err(err) = security::wipe_site_data(&paths.web_data)
        {
            eprintln!("hafif: site verileri silinemedi: {err}");
        }
        let mut context = WebContext::new(Some(paths.web_data.clone()));

        let chrome = {
            let proxy = proxy.clone();
            #[cfg(target_os = "linux")]
            let proxy_downloads = proxy.clone();
            let builder = WebViewBuilder::new_with_web_context(&mut context)
                .with_html(chrome_html())
                .with_bounds(chrome_rect(
                    host.logical_size(),
                    chrome_height(&settings),
                    false,
                ))
                .with_ipc_handler(move |request| {
                    let _ = proxy.send_event(UserEvent::Chrome(request.body().clone()));
                })
                // Arayüz hiçbir siteye gidemez; sürükle-bırak ile bile.
                .with_navigation_handler(|url| !is_web_url(&url))
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny);
            // Linux'ta normal sekmelerin indirmeleri buradan geçer (bkz. `wake`).
            #[cfg(target_os = "linux")]
            let builder = with_download_handlers(builder, &proxy_downloads, false);
            let chrome = host.build(platform::configure_builder(builder, &settings))?;
            platform::tune_webview(&chrome, &settings);
            platform::set_password_saving(&chrome, settings.save_passwords);
            #[cfg(target_os = "macos")]
            if settings.clear_on_exit {
                let _ = chrome.clear_all_browsing_data();
            }
            chrome
        };

        let ad_store = ListStore::new(paths.ad_lists.clone());
        let blocker = AdBlocker::new(settings.block_ads, ad_store.compiled_dir());
        let bookmarks: Bookmarks = config::load(&paths.bookmarks);
        let history: History = config::load(&paths.history);
        let zoom: Zoom = config::load(&paths.zoom);
        let update: UpdateState = config::load(&paths.update);
        let downloads = config::load::<Downloads>(&paths.downloads).after_load();

        let settings_permissions = settings.permissions.clone();
        let https = HttpsGuard::new(settings.https_only);
        let mut browser = Self {
            host,
            context,
            proxy,
            paths,
            blocker,
            ad_store,
            ad_info: ListInfo::default(),
            ad_updating: false,
            ad_update_manual: false,
            ad_last_attempt: None,
            cosmetic: HashMap::new(),
            startup_settings: settings.clone(),
            settings,
            chrome,
            tabs: TabStrip::new(),
            views: HashMap::new(),
            panel: None,
            fullscreen: false,
            maximized: false,
            scene: game::Scene {
                front: true,
                ..game::Scene::default()
            },
            next_look: Instant::now() + LOOK_EVERY,
            game_since: None,
            resting: false,
            throttle: game::Throttle::default(),
            bookmarks,
            history,
            history_dirty: false,
            history_query: String::new(),
            session_dirty: false,
            next_tick: Instant::now() + TICK_EVERY,
            last_page_opened_tab: None,
            suggesting: false,
            find_open: false,
            zoom,
            zoom_private: HashMap::new(),
            downloads,
            permissions: Arc::new(RwLock::new(settings_permissions)),
            https: Arc::new(Mutex::new(https)),
            update,
            update_checking: false,
            update_manual: false,
            import_sources: Vec::new(),
            is_default_browser: false,
            next_memory: Instant::now() + Duration::from_secs(1),
            measuring: false,
            memory: String::new(),
        };
        browser.load_ad_list();
        browser.restore_or_start();
        browser.check_update_if_older(update::FRESH_FOR);
        default_browser::refresh();
        {
            let proxy = Mutex::new(browser.proxy.clone());
            game::watch(move || {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(UserEvent::ForegroundChanged);
                }
            });
        }
        Ok(browser)
    }

    /// Diskteki (yoksa yerleşik) listeyi kullanmaya başlar; eskiyse yenisini indirir.
    fn load_ad_list(&mut self) {
        let (filters, info) = self.ad_store.load();
        self.use_filters(filters, info);
        if self.ad_info.is_stale(SystemTime::now()) {
            self.start_ad_download(false);
        }
    }

    fn use_filters(&mut self, filters: adfilter::Filters, info: ListInfo) {
        self.ad_info = info;
        let proxy = self.proxy.clone();
        let store = ListStore::new(self.paths.ad_lists.clone());
        self.blocker.set_filters(
            filters,
            info,
            move || store.content_rules(&info),
            move |ok| {
                let _ = proxy.send_event(UserEvent::AdRulesReady(ok));
            },
        );
    }

    fn start_ad_download(&mut self, manual: bool) {
        self.ad_update_manual |= manual;
        if self.ad_updating {
            return;
        }
        self.ad_updating = true;
        self.ad_last_attempt = Some(Instant::now());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::AdListDownloaded(adfilter::download()));
        });
        self.render();
    }

    fn on_ad_list_downloaded(&mut self, result: Result<Compiled, String>) {
        self.ad_updating = false;
        let manual = std::mem::take(&mut self.ad_update_manual);
        let result = result.and_then(|compiled| {
            adfilter::Filters::from_bytes(&compiled.engine)
                .map(|filters| (compiled, filters))
                .ok_or_else(|| "derlenen motor açılamadı".to_string())
        });
        match result {
            Ok((compiled, filters)) => {
                if let Err(err) = self.ad_store.save(&compiled) {
                    eprintln!("hafif: reklam listesi kaydedilemedi: {err}");
                }
                let info = compiled.info;
                if manual {
                    self.chrome_call(
                        "toast",
                        &format!(
                            "Reklam listeleri güncellendi: {} kural",
                            format_count(info.count)
                        ),
                    );
                }
                // Kurallar diskten okunur; derlenmiş metni bellekte tutmaya gerek yok.
                drop(compiled);
                self.use_filters(filters, info);
            }
            Err(err) => {
                eprintln!("hafif: reklam listesi indirilemedi: {err}");
                if manual {
                    self.chrome_call(
                        "toast",
                        "Reklam listeleri indirilemedi; eski liste kullanılıyor",
                    );
                }
            }
        }
        self.render();
    }

    fn on_ad_rules_ready(&mut self, ok: bool) {
        if !ok {
            self.chrome_call("toast", "Reklam kuralları hazırlanamadı");
        }
        for view in self.views.values() {
            self.blocker.apply(view);
        }
        self.render();
    }

    fn set_ad_block(&mut self, enabled: bool) {
        self.settings.block_ads = enabled;
        self.blocker.set_enabled(enabled);
        for view in self.views.values() {
            self.blocker.apply(view);
            if !enabled {
                // Eklenmiş gizleme stillerini kaldır.
                let _ =
                    view.evaluate_script("window.__hafifGizle && window.__hafifGizle(null, false)");
            }
        }
        if !enabled {
            self.cosmetic.clear();
        }
    }

    /// Şu an koyu tema mı geçerli? "Sistem" seçiliyse pencerenin bildirdiğine bakılır.
    fn is_dark(&self) -> bool {
        match self.settings.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => self.host.window.theme() == tao::window::Theme::Dark,
        }
    }

    fn force_dark_now(&self) -> bool {
        self.settings.force_dark_pages && self.is_dark()
    }

    /// Tema ayarı değişti: pencereye, arayüze ve açık sekmelere uygular.
    fn apply_theme(&self) {
        platform::set_window_theme(&self.host.window, self.settings.theme);
        self.refresh_theme();
    }

    /// Pencerenin teması değişti (sistemden ya da `apply_theme`'den). Burada pencereye
    /// tekrar tema verilmez: Linux'ta bu yeni bir değişiklik olayı doğurur ve döngüye girer.
    pub fn refresh_theme(&self) {
        platform::set_view_theme(&self.chrome, self.settings.theme);
        let js = format!(
            "window.__hafifKoyu && window.__hafifKoyu({})",
            self.force_dark_now()
        );
        for view in self.views.values() {
            platform::set_view_theme(view, self.settings.theme);
            let _ = view.evaluate_script(&js);
        }
        self.render();
    }

    fn save_settings(&self) -> bool {
        match config::save(&self.paths.settings, &self.settings) {
            Ok(()) => true,
            Err(err) => {
                self.chrome_call("toast", &format!("Ayarlar kaydedilemedi: {err}"));
                false
            }
        }
    }

    fn restore_or_start(&mut self) {
        let session: Session = if self.settings.restore_session {
            config::load(&self.paths.session)
        } else {
            Session::default()
        };
        if session.tabs.is_empty() {
            self.new_tab(None, true, false);
            return;
        }
        let now = Instant::now();
        let ids: Vec<TabId> = session
            .tabs
            .iter()
            .enumerate()
            .map(|(i, url)| {
                let id = self.tabs.open(url, true, now);
                let icon = self.history.icon_for(url).unwrap_or_default().to_string();
                if session.pinned.get(i).copied().unwrap_or(false) {
                    self.tabs.set_pinned(id, true);
                }
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.icon = icon;
                    if let Some(title) = session.titles.get(i) {
                        tab.title = title.clone();
                    }
                }
                id
            })
            .collect();
        let active = ids[session.active.min(ids.len() - 1)];
        self.activate(active);
    }

    pub fn next_tick(&self) -> Instant {
        let mut next = self.next_tick;
        if self.shows_memory() && !self.scene.game {
            next = next.min(self.next_memory);
        }
        if self.watches_games() && !self.scene.front {
            next = next.min(self.next_look);
        }
        next
    }

    fn watches_games(&self) -> bool {
        game::SUPPORTED && self.settings.game_mode
    }

    /// Oyun başladı mı, bitti mi, Hafif görünüyor mu? Değiştiyse çizimi ve önceliği ayarlar.
    fn look_around(&mut self) {
        if !game::SUPPORTED {
            return;
        }
        let now = Instant::now();
        self.next_look = now + LOOK_EVERY;
        self.scene = game::look(&self.host.window);
        self.game_since =
            (self.settings.game_mode && self.scene.game).then(|| self.game_since.unwrap_or(now));
        let playing = self
            .game_since
            .is_some_and(|since| now.duration_since(since) >= GAME_AFTER);
        let resting = self.scene.minimized || (playing && self.scene.covered);
        self.throttle.set(playing, playing && resting);
        self.set_resting(resting);
    }

    fn set_resting(&mut self, resting: bool) {
        if self.resting == resting {
            return;
        }
        self.resting = resting;
        let _ = self.chrome.set_visible(!resting && !self.fullscreen);
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_visible(self.content_visible());
        }
        if !resting {
            self.next_memory = Instant::now();
        }
    }

    fn shows_memory(&self) -> bool {
        memory::SUPPORTED && self.settings.show_memory
    }

    /// Belleği arka planda ölçer; pencere küçültülmüşken boşuna çalışmaz.
    fn measure_memory(&mut self, now: Instant) {
        if !self.shows_memory() || now < self.next_memory {
            return;
        }
        self.next_memory = now
            + if self.scene.front {
                MEMORY_EVERY
            } else {
                MEMORY_EVERY_IN_BACKGROUND
            };
        if self.measuring || self.resting || self.scene.game {
            return;
        }
        self.measuring = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _ = proxy.send_event(UserEvent::MemoryMeasured(memory::measure()));
        });
    }

    fn on_memory_measured(&mut self, bytes: Option<u64>) {
        self.measuring = false;
        let text = bytes.map(memory::label).unwrap_or_default();
        if text != self.memory {
            self.chrome_call("memory", &text);
            self.memory = text;
        }
    }

    /// Pencere öne geldi: kullanıcı Windows ayarlarından dönmüş olabilir.
    pub fn on_focus(&mut self) {
        self.look_around();
        if self.panel == Some(Panel::Settings) {
            let now = default_browser::is_default();
            if now != self.is_default_browser {
                self.is_default_browser = now;
                self.render();
            }
        }
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        if self.watches_games() && !self.scene.front && now >= self.next_look {
            self.look_around();
        }
        self.measure_memory(now);
        if now < self.next_tick {
            return;
        }
        self.next_tick = now + TICK_EVERY;
        if self.settings.sleep_after_minutes > 0 {
            let idle = Duration::from_secs(u64::from(self.settings.sleep_after_minutes) * 60);
            let sleepy = self.tabs.idle_tabs(now, idle);
            if !sleepy.is_empty() {
                for id in sleepy {
                    self.sleep_tab(id);
                }
                self.render();
            }
        }
        if self.session_dirty {
            self.save_session();
        }
        if self.scene.game {
            return; // indirme ve denetimler oyundan sonraya kalır
        }
        self.check_update_if_older(update::CHECK_EVERY);
        // "Daha sonra" süresi dolunca bant geri gelir; sayfa ona yer açsın.
        if self.update_bar_shown() {
            self.layout();
        }
        if self.history_dirty {
            self.save_history();
        }
        let may_retry = self
            .ad_last_attempt
            .is_none_or(|last| now.duration_since(last) >= AD_LIST_RETRY);
        if may_retry && self.ad_info.is_stale(SystemTime::now()) {
            self.start_ad_download(false);
        }
    }

    fn chrome_height(&self) -> f64 {
        let find = if self.find_open && !self.full_chrome() {
            FIND_BAR_HEIGHT
        } else {
            0.0
        };
        let update = if self.update_bar_shown() && !self.full_chrome() {
            UPDATE_BAR_HEIGHT
        } else {
            0.0
        };
        chrome_height(&self.settings) + find + update
    }

    fn update_bar_shown(&self) -> bool {
        self.settings.check_updates
            && self
                .update
                .available(env!("CARGO_PKG_VERSION"), unix_now())
                .is_some()
    }

    /// Arayüz pencerenin tamamını kaplıyor mu (panel ya da adres önerileri).
    fn full_chrome(&self) -> bool {
        self.panel.is_some() || self.suggesting
    }

    fn content_rect(&self) -> Rect {
        if self.fullscreen {
            return content_rect(self.host.logical_size(), 0.0, 0.0);
        }
        let left = if self.panel == Some(Panel::Menu) {
            MENU_WIDTH
        } else {
            0.0
        };
        content_rect(self.host.logical_size(), self.chrome_height(), left)
    }

    /// Sayfa görünür mü: tam sayfa paneller (ayarlar, geçmiş…) sayfayı gizler, menü gizlemez.
    fn content_visible(&self) -> bool {
        matches!(self.panel, None | Some(Panel::Menu)) && !self.suggesting && !self.resting
    }

    /// Sayfa bir öğeyi (çoğunlukla videoyu) tam ekrana aldığında ya da çıktığında:
    /// pencere gerçek tam ekrana geçer, sekme çubuğu gizlenir ve sayfa bütün ekranı kaplar.
    fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen == on {
            return;
        }
        self.fullscreen = on;
        // macOS'ta WKWebView tam ekranı kendi penceresiyle zaten doğru yapar.
        #[cfg(not(target_os = "macos"))]
        self.host
            .window
            .set_fullscreen(on.then_some(tao::window::Fullscreen::Borderless(None)));
        let _ = self.chrome.set_visible(!on && !self.resting);
        self.layout();
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.focus();
        }
    }

    /// Tam ekrandaki sayfadan çıkmadan sekme değişirse önce tam ekrandan çıkılır.
    fn leave_fullscreen(&mut self) {
        if !self.fullscreen {
            return;
        }
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.evaluate_script("document.fullscreenElement && document.exitFullscreen()");
        }
        self.set_fullscreen(false);
    }

    pub fn on_resize(&mut self) {
        self.look_around(); // küçültme ve geri açma da buradan gelir
        self.layout();
        let maximized = self.host.window.is_maximized();
        if maximized != self.maximized {
            self.maximized = maximized;
            self.render();
        }
    }

    pub fn layout(&self) {
        let size = self.host.logical_size();
        let _ = self
            .chrome
            .set_bounds(chrome_rect(size, self.chrome_height(), self.full_chrome()));
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_bounds(self.content_rect());
        }
    }

    pub fn shutdown(&mut self) {
        if self.settings.clear_on_exit {
            // Asıl silme bir sonraki açılışta yapılır; bu, açık kalan verileri de boşaltır.
            let _ = platform::clear_site_data(&self.chrome);
        }
        self.save_session();
        if self.history_dirty {
            self.save_history();
        }
    }

    pub fn handle(&mut self, event: UserEvent) {
        match event {
            UserEvent::Chrome(body) => match serde_json::from_str::<ChromeCommand>(&body) {
                Ok(command) => self.on_chrome(command),
                Err(err) => eprintln!("hafif: anlaşılmayan arayüz mesajı: {err}"),
            },
            UserEvent::Content { tab, message } => self.on_content(tab, &message),
            UserEvent::PageLoad { tab, started, url } => {
                // Yeni webview önce boş sayfayla açılır (engelleyici bağlansın diye);
                // o ara adımın sekmenin adresini ezmesine izin verilmez.
                let interim_blank = url == BLANK
                    && self
                        .tabs
                        .get(tab)
                        .is_some_and(|t| t.url != BLANK && !t.url.is_empty());
                if interim_blank {
                    return;
                }
                if started && self.upgrade_to_https(tab, &url) {
                    return;
                }
                if let Some(t) = self.tabs.get_mut(tab) {
                    // Başka siteye geçince eski simge kalmasın; yenisini sayfa bildirir.
                    if started && url_host(&t.url) != url_host(&url) {
                        t.icon.clear();
                    }
                    if started {
                        t.audible = false;
                        t.reader = false;
                    }
                    t.loading = started;
                    t.url = url;
                    self.session_dirty = true;
                }
                self.apply_zoom(tab);
                if !started {
                    // https sayfası açıldıysa çevirme işe yaradı; döngü korumasına gerek kalmadı.
                    let secure = self.tabs.get(tab).is_some_and(|t| {
                        t.url
                            .get(..8)
                            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
                    });
                    if secure {
                        self.guard().settled(tab);
                    }
                    self.record_visit(tab);
                    // Sessize alınmış sekmede yeni sayfa da sessiz açılsın.
                    if self.tabs.get(tab).is_some_and(|t| t.muted)
                        && let Some(view) = self.views.get(&tab)
                    {
                        let _ =
                            view.evaluate_script("window.__hafifSes && window.__hafifSes(true)");
                    }
                }
                // Sayfa betiği sekme açılırkenki ayarla oluşur; her yeni sayfada güncelini bildir.
                if let Some(view) = self.views.get(&tab) {
                    let _ = view.evaluate_script(&format!(
                        "window.__hafifKoyu && window.__hafifKoyu({})",
                        self.force_dark_now()
                    ));
                }
                self.render();
            }
            UserEvent::Title { tab, title } => {
                if let Some(t) = self.tabs.get_mut(tab) {
                    if !t.private && self.settings.save_history {
                        self.history_dirty |= self.history.set_title(&t.url, &title);
                    }
                    t.title = title;
                }
                if self.tabs.active() == Some(tab) {
                    self.update_window_title();
                }
                self.render();
            }
            UserEvent::OpenInNewTab { from, url } => {
                if self.page_may_open_tab() {
                    let private = self.tabs.get(from).is_some_and(|t| t.private);
                    self.new_tab(Some(&url), false, private);
                }
            }
            UserEvent::DownloadStarted { url, path, private } => {
                self.downloads
                    .start(&url, &path.to_string_lossy(), private, unix_now());
                self.downloads_changed();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.chrome_call("toast", &format!("İndiriliyor: {name} (Ctrl+J)"));
            }
            UserEvent::DownloadFinished { url, path, success } => {
                let path_text = path.as_deref().map(|p| p.to_string_lossy().into_owned());
                let id = self.downloads.finish(&url, path_text.as_deref(), success);
                self.downloads_changed();
                let name = path
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned())
                    .or_else(|| id.and_then(|id| self.downloads.get(id)).map(|d| d.name()))
                    .unwrap_or_default();
                let text = if success {
                    format!("İndirildi: {name}")
                } else {
                    format!("İndirme başarısız oldu: {name}")
                };
                self.chrome_call("toast", &text);
            }
            UserEvent::AdListDownloaded(result) => self.on_ad_list_downloaded(result),
            UserEvent::AdRulesReady(ok) => self.on_ad_rules_ready(ok),
            UserEvent::Launch(launch) => self.on_launch(launch),
            UserEvent::UpdateChecked(result) => self.on_update_checked(result),
            UserEvent::OpenSecure { tab, url } => self.open_secure(tab, url),
            UserEvent::HttpsUnavailable(host) => self.toast_https_unavailable(&host),
            UserEvent::DefaultBrowser(result) => {
                let text = match result {
                    Ok(Outcome::Done) => "Hafif artık varsayılan tarayıcın".to_string(),
                    Ok(Outcome::ConfirmInSystemSettings) => {
                        "Açılan Windows ayarlarında Hafif için \"Varsayılan yap\"a tıkla"
                            .to_string()
                    }
                    Err(err) => format!("Varsayılan yapılamadı: {err}"),
                };
                self.chrome_call("toast", &text);
                self.is_default_browser = default_browser::is_default();
                self.render();
            }
            UserEvent::Quit => {} // `main.rs` işler
            UserEvent::ForegroundChanged => self.look_around(),
            UserEvent::MemoryMeasured(bytes) => self.on_memory_measured(bytes),
        }
    }

    fn on_chrome(&mut self, command: ChromeCommand) {
        match command {
            ChromeCommand::Ready => {
                self.render();
                if !self.memory.is_empty() {
                    self.chrome_call("memory", &self.memory);
                }
            }
            ChromeCommand::Navigate { input } => {
                self.set_suggesting(false);
                self.navigate(&input);
            }
            ChromeCommand::Back => self.run_in_active("history.back()"),
            ChromeCommand::Forward => self.run_in_active("history.forward()"),
            ChromeCommand::Stop => self.run_in_active("window.stop()"),
            ChromeCommand::Reload => self.reload(),
            ChromeCommand::NewTab => self.new_tab(None, true, false),
            ChromeCommand::NewPrivateTab => self.new_tab(None, true, true),
            ChromeCommand::CloseTab { id } => self.close_tab(id),
            ChromeCommand::Activate { id } => self.activate(id),
            ChromeCommand::NextTab => self.cycle(1),
            ChromeCommand::PrevTab => self.cycle(-1),
            ChromeCommand::SleepTab { id } => {
                self.sleep_tab(id);
                self.render();
            }
            ChromeCommand::SleepBackground => {
                for id in self.tabs.background_awake() {
                    self.sleep_tab(id);
                }
                self.render();
            }
            ChromeCommand::OpenPanel { panel } => self.set_panel(Some(panel)),
            ChromeCommand::ClosePanel => self.set_panel(None),
            ChromeCommand::SaveSettings { settings } => {
                let previous = std::mem::replace(&mut self.settings, settings.sanitized());
                if previous.show_bookmarks_bar != self.settings.show_bookmarks_bar {
                    self.layout();
                }
                if previous.block_ads != self.settings.block_ads {
                    self.set_ad_block(self.settings.block_ads);
                }
                if previous.check_updates != self.settings.check_updates {
                    self.layout();
                    self.check_update_if_older(update::FRESH_FOR);
                }
                self.guard().enabled = self.settings.https_only;
                self.look_around();
                if previous.save_passwords != self.settings.save_passwords {
                    let on = self.settings.save_passwords;
                    platform::set_password_saving(&self.chrome, on);
                    for tab in self.tabs.iter().filter(|t| !t.private) {
                        if let Some(view) = self.views.get(&tab.id) {
                            platform::set_password_saving(view, on);
                        }
                    }
                }
                if !previous.show_memory && self.settings.show_memory {
                    self.next_memory = Instant::now();
                }
                if previous.permissions != self.settings.permissions
                    && let Ok(mut rules) = self.permissions.write()
                {
                    *rules = self.settings.permissions.clone();
                }
                if previous.theme != self.settings.theme
                    || previous.force_dark_pages != self.settings.force_dark_pages
                {
                    self.apply_theme();
                }
                // Ayarlar sayfası her değişikliği hemen gönderir; başarı sessizdir,
                // hata olursa `save_settings` uyarı gösterir.
                self.save_settings();
                self.session_dirty = true;
                self.render();
            }
            ChromeCommand::ToggleAdBlock => {
                self.set_ad_block(!self.settings.block_ads);
                self.save_settings();
                let text = if self.settings.block_ads {
                    "Reklam engelleyici açık"
                } else {
                    "Reklam engelleyici kapalı"
                };
                self.chrome_call("toast", text);
                // Değişiklik sayfada hemen görünsün.
                self.reload();
                self.render();
            }
            ChromeCommand::UpdateAdList => self.start_ad_download(true),
            ChromeCommand::ToggleDark => {
                self.settings.theme = if self.is_dark() {
                    Theme::Light
                } else {
                    Theme::Dark
                };
                self.save_settings();
                self.apply_theme();
            }
            ChromeCommand::ToggleBookmark => self.toggle_bookmark(),
            ChromeCommand::RemoveBookmark { url } => {
                if self.bookmarks.remove(&url) {
                    self.save_bookmarks();
                }
            }
            ChromeCommand::RenameBookmark { url, title } => {
                if self.bookmarks.rename(&url, &title) {
                    self.save_bookmarks();
                }
            }
            ChromeCommand::MoveBookmark { url, to } => {
                if self.bookmarks.move_to(&url, to) {
                    self.save_bookmarks();
                }
            }
            ChromeCommand::ToggleBookmarksBar => self.toggle_bookmarks_bar(),
            ChromeCommand::OpenUrl { url, new_tab } => {
                // Arayüz yalnızca kayıtlı web adreslerini açabilir.
                if !is_web_url(&url) {
                    return;
                }
                if self.panel.is_some() {
                    self.set_panel(None);
                }
                if new_tab {
                    let private = self.tabs.active_tab().is_some_and(|t| t.private);
                    self.new_tab(Some(&url), false, private);
                } else {
                    self.navigate_to(url);
                }
            }
            ChromeCommand::SearchHistory { query } => {
                self.history_query = query;
                self.send_history();
            }
            ChromeCommand::RemoveHistory { url } => {
                if self.history.remove(&url) {
                    self.history_dirty = true;
                    self.save_history();
                }
                self.send_history();
                self.render();
            }
            ChromeCommand::ReopenClosed { index } => self.reopen_closed(index),
            ChromeCommand::Suggest { query } => self.suggest(&query),
            ChromeCommand::SuggestClose => self.set_suggesting(false),
            ChromeCommand::FindOpen => self.open_find(),
            ChromeCommand::Find { query, back } => self.find(&query, back),
            ChromeCommand::FindClose => self.close_find(),
            ChromeCommand::ZoomIn => self.change_zoom(Some(true)),
            ChromeCommand::ZoomOut => self.change_zoom(Some(false)),
            ChromeCommand::ZoomReset => self.change_zoom(None),
            ChromeCommand::Print => self.print(),
            ChromeCommand::OpenDownload { id } => {
                if let Some(d) = self
                    .downloads
                    .get(id)
                    .filter(|d| d.state == downloads::State::Done)
                {
                    downloads::open_file(Path::new(&d.path));
                }
            }
            ChromeCommand::ShowDownload { id } => {
                if let Some(d) = self.downloads.get(id) {
                    downloads::show_in_folder(Path::new(&d.path));
                }
            }
            ChromeCommand::RemoveDownload { id } => {
                if self.downloads.remove(id) {
                    self.downloads_changed();
                }
            }
            ChromeCommand::ClearSiteData => {
                let text = match platform::clear_site_data(&self.chrome) {
                    Ok(()) => "Çerezler ve site verileri silindi",
                    Err(_) => "Site verileri silinemedi",
                };
                self.chrome_call("toast", text);
            }
            ChromeCommand::ClearPasswords => {
                let text = match platform::clear_passwords(&self.chrome) {
                    Ok(()) => "Kayıtlı şifreler silindi",
                    Err(_) => "Şifreler silinemedi",
                };
                self.chrome_call("toast", text);
            }
            ChromeCommand::MakeDefault => {
                // Linux'ta `xdg-settings` saniyelerce sürebilir; arayüz beklemesin.
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = default_browser::make_default();
                    let _ = proxy.send_event(UserEvent::DefaultBrowser(result));
                });
            }
            ChromeCommand::WindowDrag => {
                let _ = self.host.window.drag_window();
            }
            ChromeCommand::WindowResizeTop => {
                let _ = self
                    .host
                    .window
                    .drag_resize_window(tao::window::ResizeDirection::North);
            }
            ChromeCommand::WindowMinimize => self.host.window.set_minimized(true),
            ChromeCommand::WindowMaximize => {
                let window = &self.host.window;
                window.set_maximized(!window.is_maximized());
            }
            ChromeCommand::WindowClose => {
                let _ = self.proxy.send_event(UserEvent::Quit);
            }
            ChromeCommand::CheckUpdate => self.start_update_check(true),
            ChromeCommand::DismissUpdate => {
                self.update.snooze(unix_now());
                self.save_update_state();
                self.layout();
                self.render();
            }
            ChromeCommand::OpenUpdate => {
                self.new_tab(Some(update::RELEASES_PAGE), false, false);
                self.update.snooze(unix_now());
                self.save_update_state();
                self.layout();
                self.render();
            }
            ChromeCommand::ImportBookmarks { source } => self.import_bookmarks(source),
            ChromeCommand::Reader => {
                self.run_in_active("window.__hafifOku && window.__hafifOku()");
            }
            ChromeCommand::ClearDownloads => {
                self.downloads.clear();
                self.downloads_changed();
            }
            ChromeCommand::TogglePin { id } => {
                let pinned = self.tabs.get(id).is_some_and(|t| t.pinned);
                if self.tabs.set_pinned(id, !pinned) {
                    self.session_dirty = true;
                    self.render();
                }
            }
            ChromeCommand::ToggleMute { id } => self.toggle_mute(id),
            ChromeCommand::MoveTab { id, to } => {
                if self.tabs.move_to(id, to) {
                    self.session_dirty = true;
                }
                self.render();
            }
            ChromeCommand::SelectTab { index } => self.select_tab(index),
            ChromeCommand::DuplicateTab { id } => {
                if let Some(tab) = self.tabs.get(id).filter(|t| is_web_url(&t.url)) {
                    let (url, private) = (tab.url.clone(), tab.private);
                    let at = self.tabs.index_of(id).map_or(usize::MAX, |i| i + 1);
                    self.new_tab(Some(&url), false, private);
                    if let Some(new) = self.tabs.active() {
                        self.tabs.move_to(new, at);
                    }
                    self.render();
                }
            }
            ChromeCommand::ReloadTab { id } => {
                if self.tabs.active() == Some(id) {
                    self.reload();
                } else if let Some(view) = self.views.get(&id) {
                    let _ = view.evaluate_script("location.reload()");
                }
            }
            ChromeCommand::CloseOtherTabs { id } => {
                for other in self.tabs.others(id) {
                    self.close_tab(other);
                }
                self.activate(id);
            }
            ChromeCommand::ClearHistory => {
                self.history.clear();
                self.save_history();
                self.chrome_call("toast", "Geçmiş temizlendi");
                self.send_history();
                self.render();
            }
        }
    }

    fn toggle_bookmark(&mut self) {
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };
        if !is_web_url(&tab.url) {
            self.chrome_call("toast", "Boş sayfa yer imlerine eklenemez");
            return;
        }
        let (url, title) = (tab.url.clone(), tab.title.clone());
        let icon = if tab.private {
            String::new()
        } else {
            tab.icon.clone()
        };
        let text = if self.bookmarks.remove(&url) {
            "Yer imi kaldırıldı"
        } else {
            let title = if title.trim().is_empty() {
                &url
            } else {
                &title
            };
            self.bookmarks.add(&url, title);
            self.bookmarks.set_icon(&url, &icon);
            "Yer imlerine eklendi"
        };
        self.save_bookmarks();
        self.chrome_call("toast", text);
    }

    fn toggle_bookmarks_bar(&mut self) {
        self.settings.show_bookmarks_bar = !self.settings.show_bookmarks_bar;
        self.save_settings();
        self.layout();
        self.render();
    }

    /// Sayfa kendi simgesinin adresini bildirdi. Sadece http(s) adresi kabul edilir;
    /// simgeyi arayüz bir resim olarak yükler. Gizli sekmenin simgesi hiç tutulmaz.
    fn set_tab_icon(&mut self, tab: TabId, icon: &str) {
        if icon.len() > MAX_ICON_URL || !is_http_url(icon) || icon.contains(char::is_whitespace) {
            return;
        }
        let Some(t) = self.tabs.get_mut(tab) else {
            return;
        };
        if t.private || t.icon == icon {
            return;
        }
        t.icon = icon.to_string();
        let url = t.url.clone();
        if self.bookmarks.set_icon(&url, icon) {
            self.save_bookmarks();
        }
        if self.settings.save_history {
            self.history_dirty |= self.history.set_icon(&url, icon);
        }
        self.render();
    }

    fn save_bookmarks(&self) {
        if let Err(err) = config::save(&self.paths.bookmarks, &self.bookmarks) {
            self.chrome_call("toast", &format!("Yer imleri kaydedilemedi: {err}"));
        }
        self.render();
    }

    /// Sayfa yüklendi: gizli değilse ve geçmiş açıksa geçmişe yazılır.
    fn record_visit(&mut self, id: TabId) {
        if !self.settings.save_history {
            return;
        }
        let Some(tab) = self.tabs.get(id) else { return };
        if tab.private || !is_http_url(&tab.url) {
            return;
        }
        self.history.record(&tab.url, &tab.title, unix_now());
        if !tab.icon.is_empty() {
            self.history.set_icon(&tab.url, &tab.icon);
        }
        self.history_dirty = true;
    }

    /// "Yeni sekme" ya da "Yeni gizli sekme" istendi: pencere öne gelir, sekme açılır.
    pub fn on_launch(&mut self, launch: Launch) {
        if self.panel.is_some() {
            self.set_panel(None);
        }
        self.leave_fullscreen();
        match launch {
            Launch::NewTab => self.new_tab(None, true, false),
            Launch::PrivateTab => self.new_tab(None, true, true),
            Launch::Open(url) => {
                // Adres çubuğu odakta kalırsa yeni adres yazılmaz.
                let _ = self
                    .chrome
                    .evaluate_script("document.activeElement && document.activeElement.blur()");
                // Hafif bu bağlantı için açıldıysa yanında boş bir sekme kalmasın.
                let blank = self
                    .tabs
                    .active_tab()
                    .is_some_and(|t| !t.private && (t.url.is_empty() || t.url == BLANK));
                if blank {
                    self.navigate_to(url);
                } else {
                    self.new_tab(Some(&url), false, false);
                }
            }
        }
        let window = &self.host.window;
        window.set_minimized(false);
        window.set_visible(true);
        window.set_focus();
    }

    fn reopen_closed(&mut self, index: Option<usize>) {
        let Some(closed) = self.history.take_closed(index) else {
            if index.is_none() {
                self.chrome_call("toast", "Geri açılacak kapatılmış sekme yok");
            }
            return;
        };
        self.history_dirty = true;
        if !is_web_url(&closed.url) {
            return;
        }
        if self.panel.is_some() {
            self.set_panel(None);
        }
        self.new_tab(Some(&closed.url), false, false);
        if let Some(id) = self.tabs.active()
            && let Some(tab) = self.tabs.get_mut(id)
            && tab.title.is_empty()
        {
            tab.title = closed.title;
        }
        self.render();
    }

    fn save_history(&mut self) {
        if let Err(err) = config::save(&self.paths.history, &self.history) {
            eprintln!("hafif: geçmiş kaydedilemedi: {err}");
        }
        self.history_dirty = false;
    }

    /// Geçmiş sayfası açıkken arama sonuçlarını arayüze yollar.
    fn send_history(&self) {
        let view = HistoryView {
            query: &self.history_query,
            entries: self
                .history
                .search(&self.history_query, library::HISTORY_PAGE),
            total: self.history.entries.len(),
        };
        if let Ok(json) = serde_json::to_string(&view) {
            let _ = self
                .chrome
                .evaluate_script(&format!("window.hafif && window.hafif.history({json})"));
        }
    }

    /// Sayfanın içinden gelen mesajlar. Sayfa yabancı koddur: sadece zararsız
    /// klavye kısayolları ve "adres değişti" ipucu kabul edilir.
    fn on_content(&mut self, tab: TabId, message: &str) {
        if message == "cosmetic" {
            self.send_site_cosmetics(tab);
            return;
        }
        if message == "reader-on" || message == "reader-off" {
            if let Some(t) = self.tabs.get_mut(tab) {
                t.reader = message == "reader-on";
                self.render();
            }
            return;
        }
        if message == "audio-on" || message == "audio-off" {
            if let Some(t) = self.tabs.get_mut(tab) {
                let audible = message == "audio-on";
                if t.audible != audible {
                    t.audible = audible;
                    self.render();
                }
            }
            return;
        }
        if let Some(icon) = message.strip_prefix("favicon:") {
            self.set_tab_icon(tab, icon);
            return;
        }
        if let Some(json) = message.strip_prefix("cosmetic-names:") {
            self.send_generic_cosmetics(tab, json);
            return;
        }
        if let Some(result) = message.strip_prefix("find:") {
            // "find:<eşleşme sayısı>:<kaçıncı>": sadece sayılar arayüze geçer.
            if self.tabs.active() == Some(tab)
                && let Some((n, i)) = result.split_once(':')
                && let (Ok(n), Ok(i)) = (n.parse::<u32>(), i.parse::<u32>())
            {
                let _ = self.chrome.evaluate_script(&format!(
                    "window.hafif && window.hafif.findResult({n}, {i})"
                ));
            }
            return;
        }
        if message == "url-changed" {
            // Sayfanın söylediği adrese değil, motorun bildiği gerçek adrese bakılır.
            if let Some(url) = self.views.get(&tab).and_then(|v| v.url().ok())
                && let Some(t) = self.tabs.get_mut(tab)
            {
                t.url = url;
                self.session_dirty = true;
                self.apply_zoom(tab);
                self.record_visit(tab);
                self.render();
            }
            return;
        }
        if self.tabs.active() != Some(tab) {
            return;
        }
        match message {
            "new-tab" if self.page_may_open_tab() => self.new_tab(None, true, false),
            "private-tab" if self.page_may_open_tab() => self.new_tab(None, true, true),
            "bookmark" => self.toggle_bookmark(),
            "page-click" if self.panel == Some(Panel::Menu) => self.set_panel(None),
            "tab-search" => self.set_panel(Some(Panel::Menu)),
            "reopen-closed" if self.page_may_open_tab() => self.reopen_closed(None),
            "bookmarks-bar" => self.toggle_bookmarks_bar(),
            "bookmarks" => self.set_panel(Some(Panel::Bookmarks)),
            "history" => self.set_panel(Some(Panel::History)),
            "fullscreen-on" => self.set_fullscreen(true),
            "fullscreen-off" => self.set_fullscreen(false),
            "close-tab" => self.close_tab(tab),
            "next-tab" => self.cycle(1),
            "audio-on" | "audio-off" => {}
            m if m.len() == 5 && m.starts_with("tab-") => {
                if let Some(n) = m[4..].parse::<usize>().ok().filter(|n| (1..=9).contains(n)) {
                    self.select_tab(n - 1);
                }
            }
            "prev-tab" => self.cycle(-1),
            "find" => self.open_find(),
            "find-next" | "find-prev" if self.find_open => {
                let _ = self.chrome.evaluate_script(&format!(
                    "window.hafif && window.hafif.findAgain({})",
                    message == "find-prev"
                ));
            }
            "find-close" if self.find_open => self.close_find(),
            "zoom-in" => self.change_zoom(Some(true)),
            "zoom-out" => self.change_zoom(Some(false)),
            "zoom-reset" => self.change_zoom(None),
            "print" => self.print(),
            "downloads" => self.set_panel(Some(Panel::Downloads)),
            "reader-none" => {
                self.chrome_call("toast", "Bu sayfada okuma moduna uygun bir yazı bulunamadı");
            }
            "reload" => self.reload(),
            "back" => self.run_in_active("history.back()"),
            "forward" => self.run_in_active("history.forward()"),
            "focus-address" => self.focus_address(),
            _ => {}
        }
    }

    /// Sayfa açılırken: bu siteye özel gizleme kurallarını sayfaya ekler.
    fn send_site_cosmetics(&mut self, tab: TabId) {
        if !self.blocker.enabled() {
            return;
        }
        // Sayfanın söylediği adrese değil, motorun bildiği gerçek adrese bakılır.
        let Some(view) = self.views.get(&tab) else {
            return;
        };
        let Some(url) = view.url().ok().filter(|u| is_http_url(u)) else {
            return;
        };
        let resources = self.blocker.filters().cosmetic(&url);
        let css = adfilter::hide_css(&resources.hide_selectors);
        inject_hide_css(view, &css, !resources.generichide);
        self.cosmetic
            .insert(tab, (resources.exceptions, resources.generichide));
    }

    /// Sayfa, içinde gördüğü sınıf ve kimlik adlarını bildirdi: bunlara uyan genel
    /// gizleme kurallarını ekler. Sayfa yabancı koddur; boyut sınırlanır, gelen adlar
    /// yalnızca aynı sayfaya geri dönecek seçicileri bulmak için kullanılır.
    fn send_generic_cosmetics(&mut self, tab: TabId, json: &str) {
        if !self.blocker.enabled() || json.len() > 256 * 1024 {
            return;
        }
        let Some((exceptions, generichide)) = self.cosmetic.get(&tab) else {
            return;
        };
        if *generichide {
            return;
        }
        let Ok(mut names) = serde_json::from_str::<CosmeticNames>(json) else {
            return;
        };
        names.c.truncate(adfilter::MAX_COSMETIC_NAMES);
        names.i.truncate(adfilter::MAX_COSMETIC_NAMES);
        let selectors = self
            .blocker
            .filters()
            .generic_selectors(&names.c, &names.i, exceptions);
        if selectors.is_empty() {
            return;
        }
        if let Some(view) = self.views.get(&tab) {
            inject_hide_css(view, &adfilter::hide_css(&selectors), true);
        }
    }

    fn page_may_open_tab(&mut self) -> bool {
        let now = Instant::now();
        let allowed = self
            .last_page_opened_tab
            .is_none_or(|last| now.duration_since(last) >= MIN_GAP_BETWEEN_PAGE_OPENED_TABS);
        if allowed {
            self.last_page_opened_tab = Some(now);
        }
        allowed
    }

    fn new_tab(&mut self, url: Option<&str>, focus_address: bool, private: bool) {
        let url = match url {
            Some(u) => u.to_string(),
            None if self.settings.new_tab_url.is_empty() => BLANK.to_string(),
            None => address::resolve(&self.settings.new_tab_url, &self.settings.search_engine)
                .unwrap_or_else(|| BLANK.to_string()),
        };
        let id = if private {
            self.tabs.open_private(&url, Instant::now())
        } else {
            self.tabs.open(&url, true, Instant::now())
        };
        self.activate(id);
        if focus_address {
            self.focus_address();
        }
    }

    fn activate(&mut self, id: TabId) {
        let previous = self.tabs.active();
        if previous != Some(id) {
            self.leave_fullscreen();
            self.set_suggesting(false);
            if self.find_open {
                self.close_find();
            }
        }
        if !self.tabs.activate(id, Instant::now()) {
            return;
        }
        if let Some(prev) = previous.filter(|p| *p != id)
            && let Some(view) = self.views.get(&prev)
        {
            let _ = view.set_visible(false);
            platform::set_background(view, true);
        }
        if !self.views.contains_key(&id) {
            self.wake(id);
        }
        if let Some(view) = self.views.get(&id) {
            platform::set_background(view, false);
            let _ = view.set_bounds(self.content_rect());
            let _ = view.set_visible(self.content_visible());
            if self.panel == Some(Panel::Menu) {
                let _ = view.evaluate_script("window.__hafifMenu = true");
            }
            if self.panel.is_none() {
                let _ = view.focus();
            }
        }
        self.session_dirty = true;
        self.update_window_title();
        self.render();
    }

    fn select_tab(&mut self, index: usize) {
        if let Some(id) = self.tabs.nth(index) {
            self.activate(id);
        }
    }

    /// Sekmenin sesini kapatır/açar. Sayfadaki ses ve videolar susturulur (`ui/content.js`).
    fn toggle_mute(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get_mut(id) else {
            return;
        };
        tab.muted = !tab.muted;
        let muted = tab.muted;
        if let Some(view) = self.views.get(&id) {
            let _ =
                view.evaluate_script(&format!("window.__hafifSes && window.__hafifSes({muted})"));
        }
        self.render();
    }

    fn cycle(&mut self, step: isize) {
        if let Some(id) = self.tabs.neighbor(step) {
            self.activate(id);
        }
    }

    fn close_tab(&mut self, id: TabId) {
        if self.tabs.active() == Some(id) {
            self.leave_fullscreen();
        }
        self.views.remove(&id);
        self.cosmetic.remove(&id);
        self.guard().settled(id);
        let was_active = self.tabs.active() == Some(id);
        let was_private = self.tabs.get(id).is_some_and(|t| t.private);
        if let Some(tab) = self.tabs.get(id)
            && !tab.private
            && self.settings.save_history
            && is_http_url(&tab.url)
        {
            self.history
                .record_closed(&tab.url, &tab.title, &tab.icon, unix_now());
            self.history_dirty = true;
        }
        let next = self.tabs.close(id, Instant::now());
        if was_private && !self.tabs.has_private() {
            self.chrome_call(
                "toast",
                "Son gizli sekme kapandı: çerezleri ve site verileri silindi",
            );
        }
        match next {
            None => self.new_tab(None, true, false),
            Some(next) if was_active => self.activate(next),
            Some(_) => {}
        }
        self.session_dirty = true;
        self.render();
    }

    /// Webview'i kapatıp RAM/VRAM'i boşaltır. Ön sekme uyutulmaz.
    fn sleep_tab(&mut self, id: TabId) {
        if self.tabs.active() == Some(id) || self.tabs.get(id).is_none_or(|t| t.private) {
            return;
        }
        self.cosmetic.remove(&id);
        if let Some(view) = self.views.remove(&id) {
            let url = view.url().ok().filter(|u| !u.is_empty());
            if let (Some(url), Some(tab)) = (url, self.tabs.get_mut(id)) {
                tab.url = url;
            }
            drop(view);
        }
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.asleep = true;
            tab.loading = false;
            tab.audible = false;
        }
    }

    /// Uyuyan sekmeye yeni bir webview açar.
    fn wake(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get(id) else { return };
        let private = tab.private;
        let url = if tab.url.is_empty() {
            BLANK.to_string()
        } else {
            // Uyanan, yeni açılan ya da geri yüklenen sekme de baştan https ile başlar.
            self.guard().secure(&tab.url).unwrap_or(tab.url.clone())
        };
        if url != BLANK
            && let Some(tab) = self.tabs.get_mut(id)
        {
            tab.url = url.clone();
        }
        let bounds = self.content_rect();
        let handle_reload = cfg!(not(windows)); // WebView2 F5/Ctrl+R'yi kendisi yapar.
        let script = CONTENT_JS
            .replace(
                "__HANDLE_RELOAD__",
                if handle_reload { "true" } else { "false" },
            )
            .replace(
                "__FORCE_DARK__",
                if self.force_dark_now() {
                    "true"
                } else {
                    "false"
                },
            );

        let send = |proxy: &EventLoopProxy<UserEvent>, event| {
            let _ = proxy.send_event(event);
        };
        let (p1, p2, p3, p4, p5) = (
            self.proxy.clone(),
            self.proxy.clone(),
            self.proxy.clone(),
            self.proxy.clone(),
            self.proxy.clone(),
        );

        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
            // Önce boş sayfa: engelleyici ilk istekten önce bağlanabilsin.
            .with_url(BLANK)
            .with_bounds(bounds)
            .with_visible(false)
            // Gizli sekme: kalıcı veri deposu yerine geçici bir depo kullanılır.
            .with_incognito(private)
            .with_initialization_script_for_main_only(script, true)
            .with_back_forward_navigation_gestures(true)
            .with_ipc_handler(move |request| {
                send(
                    &p1,
                    UserEvent::Content {
                        tab: id,
                        message: request.body().clone(),
                    },
                );
            })
            .with_on_page_load_handler(move |event, url| {
                let started = matches!(event, PageLoadEvent::Started);
                send(
                    &p2,
                    UserEvent::PageLoad {
                        tab: id,
                        started,
                        url,
                    },
                );
            })
            .with_document_title_changed_handler(move |title| {
                send(&p3, UserEvent::Title { tab: id, title });
            })
            .with_new_window_req_handler(move |url, _features| {
                send(&p4, UserEvent::OpenInNewTab { from: id, url });
                NewWindowResponse::Deny
            });
        // "Her zaman HTTPS": WebView2 bu işleyiciyi sadece sayfanın kendisi için, istek
        // gönderilmeden önce çağırır; http isteği hiç çıkmaz. WebKit gömülü çerçeveler için
        // de çağırdığından orada sayfa açılırken çevrilir (`upgrade_to_https`).
        #[cfg(windows)]
        let builder = {
            let proxy = self.proxy.clone();
            let guard = Arc::clone(&self.https);
            builder.with_navigation_handler(move |url| allow_navigation(&guard, &proxy, id, &url))
        };
        // Linux'ta indirme olayları webview'in değil veri deposunun (WebContext) olayıdır ve
        // ortak depoya ilk bağlanan işleyici hepsini alır: o yüzden normal sekmelerin
        // indirmelerini arayüz webview'i dinler. Gizli sekmenin kendi geçici deposu vardır.
        let rules = Arc::clone(&self.permissions);
        let builder = builder.with_permission_handler(move |kind| {
            rules
                .read()
                .map_or(wry::PermissionResponse::Default, |r| r.response(kind))
        });
        let builder = if cfg!(not(target_os = "linux")) || private {
            with_download_handlers(builder, &p5, private)
        } else {
            builder
        };
        let builder = platform::configure_builder(builder, &self.startup_settings);

        match self.host.build(builder) {
            Ok(view) => {
                platform::tune_webview(&view, &self.startup_settings);
                platform::set_view_theme(&view, self.settings.theme);
                if !private {
                    platform::set_password_saving(&view, self.settings.save_passwords);
                }
                self.blocker.attach(&view);
                if url != BLANK {
                    let _ = view.load_url(&url);
                }
                self.views.insert(id, view);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.asleep = false;
                }
            }
            Err(err) => eprintln!("hafif: sekme açılamadı: {err}"),
        }
    }

    fn navigate(&mut self, input: &str) {
        if let Some(url) = address::resolve(input, &self.settings.search_engine) {
            // Adres çubuğuna açıkça "http://" yazılan site, "her zaman HTTPS" açıkken de http ile açılır.
            if url
                .get(..7)
                .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
                && let Some(host) = security::http_host(&url)
            {
                self.guard().allow(host);
            }
            self.navigate_to(url);
        }
    }

    fn navigate_to(&mut self, url: String) {
        let url = self.guard().secure(&url).unwrap_or(url);
        let Some(id) = self.tabs.active() else { return };
        if let Some(tab) = self.tabs.get_mut(id) {
            tab.url = url.clone();
        }
        match self.views.get(&id) {
            Some(view) => {
                let _ = view.load_url(&url);
                let _ = view.focus();
            }
            None => self.activate(id),
        }
        self.session_dirty = true;
        self.render();
    }

    fn reload(&self) {
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.reload();
        }
    }

    fn run_in_active(&self, js: &str) {
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.evaluate_script(js);
        }
    }

    fn focus_address(&self) {
        let _ = self.chrome.focus();
        let _ = self
            .chrome
            .evaluate_script("window.hafif && window.hafif.focusAddress()");
    }

    fn set_panel(&mut self, panel: Option<Panel>) {
        let open = panel.is_some();
        if open {
            self.leave_fullscreen();
        }
        let was_menu = self.panel == Some(Panel::Menu);
        self.suggesting = false;
        self.panel = panel;
        if panel == Some(Panel::Downloads) {
            self.send_downloads();
        }
        if panel == Some(Panel::Settings) {
            self.import_sources = import::find_sources();
            self.is_default_browser = default_browser::is_default();
            self.check_update_if_older(update::FRESH_FOR);
        }
        if matches!(panel, Some(Panel::History | Panel::Settings | Panel::Menu)) {
            self.history_query.clear();
            self.send_history();
        }
        let menu = panel == Some(Panel::Menu);
        let visible = self.content_visible();
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_visible(visible);
            if menu != was_menu {
                // Menü açıkken sayfaya tıklamak menüyü kapatır (`ui/content.js`).
                let _ = view.evaluate_script(&format!("window.__hafifMenu = {menu}"));
            }
            if !open {
                let _ = view.focus();
            }
        }
        if open {
            let _ = self.chrome.focus();
        }
        self.layout();
        self.render();
    }

    fn update_window_title(&self) {
        let title = match self.tabs.active_tab() {
            Some(tab) if tab.private && !tab.title.is_empty() => {
                format!("{} — Hafif (Gizli)", tab.title)
            }
            Some(tab) if tab.private => "Hafif (Gizli)".to_string(),
            Some(tab) if !tab.title.is_empty() => format!("{} — Hafif", tab.title),
            _ => "Hafif".to_string(),
        };
        self.host.window.set_title(&title);
    }

    /// Arayüze güncel durumu gönderir.
    fn render(&self) {
        let restart_needed = self.settings.hardware_acceleration
            != self.startup_settings.hardware_acceleration
            || self.settings.low_memory_mode != self.startup_settings.low_memory_mode;
        let state = ChromeState {
            tabs: self
                .tabs
                .iter()
                .map(|t| TabView {
                    id: t.id,
                    title: &t.title,
                    url: &t.url,
                    loading: t.loading,
                    asleep: t.asleep,
                    private: t.private,
                    icon: &t.icon,
                    pinned: t.pinned,
                    muted: t.muted,
                    audible: t.audible,
                    zoom: zoom::percent(self.zoom_level(t.private, &t.url)),
                    reader: t.reader,
                })
                .collect(),
            active: self.tabs.active(),
            settings: &self.settings,
            engines: SEARCH_ENGINES
                .iter()
                .map(|(name, url)| Engine { name, url })
                .collect(),
            restart_needed,
            dark: self.is_dark(),
            adblock: AdBlockView {
                enabled: self.settings.block_ads,
                ready: self.blocker.ready(),
                domains: self.ad_info.count,
                updated: self.ad_info.updated,
                updating: self.ad_updating,
            },
            panel: self.panel,
            bookmarks: &self.bookmarks.items,
            bookmarked: self
                .tabs
                .active_tab()
                .is_some_and(|t| self.bookmarks.contains(&t.url)),
            history_count: self.history.entries.len(),
            version: env!("CARGO_PKG_VERSION"),
            closed: &self.history.closed,
            top: chrome_height(&self.settings),
            find_open: self.find_open,
            downloads_running: self
                .downloads
                .items
                .iter()
                .filter(|d| d.state == downloads::State::Running)
                .count(),
            update: UpdateView {
                available: if self.settings.check_updates {
                    self.update.available(env!("CARGO_PKG_VERSION"), unix_now())
                } else {
                    None
                },
                latest: &self.update.latest,
                newer: update::is_newer(&self.update.latest, env!("CARGO_PKG_VERSION")),
                checking: self.update_checking,
                last_check: self.update.last_check,
                failed: self.update.failed_at > 0,
            },
            import_sources: self
                .import_sources
                .iter()
                .map(|s| s.name.as_str())
                .collect(),
            default_browser: default_browser::SUPPORTED.then_some(self.is_default_browser),
            can_save_passwords: platform::CAN_SAVE_PASSWORDS,
            can_show_memory: memory::SUPPORTED,
            can_game_mode: game::SUPPORTED,
            own_title_bar: OWN_TITLE_BAR,
            maximized: self.maximized,
        };
        if let Ok(json) = serde_json::to_string(&state) {
            let _ = self
                .chrome
                .evaluate_script(&format!("window.hafif && window.hafif.render({json})"));
        }
    }

    /// "Her zaman HTTPS" açıksa http ile başlayan sayfayı https ile yeniden açar.
    /// Çevirdiyse `true`. Site https'ten http'ye geri yönlendirirse o site bu oturumda
    /// http ile açılır (yoksa sayfa sonsuza kadar gidip gelirdi).
    fn upgrade_to_https(&mut self, tab: TabId, url: &str) -> bool {
        let decision = self.guard().decide(tab, url, Instant::now());
        match decision {
            HttpsDecision::Pass => false,
            HttpsDecision::Upgrade(secure) => {
                self.open_secure(tab, secure);
                true
            }
            HttpsDecision::FellBack(host) => {
                self.toast_https_unavailable(&host);
                false
            }
        }
    }

    fn open_secure(&mut self, tab: TabId, url: String) {
        let Some(view) = self.views.get(&tab) else {
            return;
        };
        let _ = view.load_url(&url);
        if let Some(t) = self.tabs.get_mut(tab) {
            t.url = url;
            t.loading = true;
        }
        self.render();
    }

    fn toast_https_unavailable(&self, host: &str) {
        self.chrome_call(
            "toast",
            &format!("{host} güvenli bağlantı sunmuyor; http ile açıldı"),
        );
    }

    fn guard(&self) -> MutexGuard<'_, HttpsGuard> {
        lock(&self.https)
    }

    /// Son denetim `seconds` saniyeden eskiyse yeni sürüm var mı diye arka planda bakar.
    fn check_update_if_older(&mut self, seconds: u64) {
        if self.settings.check_updates && self.update.due(unix_now(), seconds) {
            self.start_update_check(false);
        }
    }

    fn start_update_check(&mut self, manual: bool) {
        self.update_manual |= manual;
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        let proxy = self.proxy.clone();
        let started = std::thread::Builder::new()
            .name("guncelleme".into())
            .spawn(move || {
                let _ = proxy.send_event(UserEvent::UpdateChecked(update::fetch_latest()));
            });
        if started.is_err() {
            self.update_checking = false;
        }
        if manual {
            self.render();
        }
    }

    fn on_update_checked(&mut self, result: Result<String, String>) {
        self.update_checking = false;
        let manual = std::mem::take(&mut self.update_manual);
        let now = unix_now();
        let current = env!("CARGO_PKG_VERSION");
        match result {
            Ok(latest) => {
                self.update.last_check = now;
                self.update.failed_at = 0;
                self.update.latest = latest;
                if manual {
                    // Elle denetlenince, daha önce kapatılan bildirim de yeniden gösterilir.
                    self.update.dismissed.clear();
                    let text = if update::is_newer(&self.update.latest, current) {
                        format!("Yeni sürüm var: Hafif {}", self.update.latest)
                    } else {
                        format!("Hafif güncel (sürüm {current})")
                    };
                    self.chrome_call("toast", &text);
                }
            }
            Err(err) => {
                eprintln!("hafif: güncelleme denetlenemedi: {err}");
                self.update.failed_at = now;
                if manual {
                    self.chrome_call(
                        "toast",
                        "Güncelleme denetlenemedi (internet bağlantısını kontrol et)",
                    );
                }
            }
        }
        self.save_update_state();
        self.layout();
        self.render();
    }

    fn save_update_state(&self) {
        if let Err(err) = config::save(&self.paths.update, &self.update) {
            eprintln!("hafif: güncelleme durumu kaydedilemedi: {err}");
        }
    }

    /// Seçilen tarayıcının yer imlerini sona ekler; zaten olanlar atlanır.
    fn import_bookmarks(&mut self, source: usize) {
        let Some(src) = self.import_sources.get(source) else {
            return;
        };
        let name = src.name.clone();
        let text = match import::read_bookmarks(&src.file) {
            Ok(list) => {
                let total = list.len();
                let added = list
                    .iter()
                    .filter(|(url, title)| self.bookmarks.add(url, title))
                    .count();
                if added > 0 {
                    self.save_bookmarks();
                }
                match (total, added) {
                    (0, _) => format!("{name}: aktarılacak yer imi yok"),
                    (_, 0) => format!("{name}: yer imlerinin hepsi zaten Hafif'te"),
                    _ => format!("{name}: {added} yer imi aktarıldı"),
                }
            }
            Err(err) => format!("{name}: {err}"),
        };
        self.chrome_call("toast", &text);
        self.render();
    }

    /// Adres çubuğuna yazılan metne uyan yer imleri ve geçmiş.
    fn suggest(&mut self, query: &str) {
        let query: String = query.chars().take(200).collect();
        let found = library::suggest(&query, &self.bookmarks, &self.history, MAX_SUGGESTIONS);
        let json = serde_json::to_string(&found).unwrap_or_else(|_| "[]".into());
        let open = !found.is_empty() && self.panel.is_none();
        let _ = self
            .chrome
            .evaluate_script(&format!("window.hafif && window.hafif.suggestions({json})"));
        self.set_suggesting(open);
    }

    fn set_suggesting(&mut self, on: bool) {
        if self.suggesting == on {
            return;
        }
        self.suggesting = on;
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_visible(self.content_visible());
        }
        self.layout();
        if !on {
            let _ = self
                .chrome
                .evaluate_script("window.hafif && window.hafif.suggestions([])");
        }
    }

    fn open_find(&mut self) {
        if self.panel.is_some_and(|p| p != Panel::Menu) {
            return;
        }
        self.set_suggesting(false);
        if !self.find_open {
            self.find_open = true;
            self.layout();
            self.render();
        }
        let _ = self.chrome.focus();
        let _ = self
            .chrome
            .evaluate_script("window.hafif && window.hafif.focusFind()");
    }

    fn find(&mut self, query: &str, back: bool) {
        let query: String = query.chars().take(MAX_FIND).collect();
        if let Ok(arg) = serde_json::to_string(&query) {
            self.run_in_active(&format!(
                "window.__hafifBul && window.__hafifBul({arg}, {back})"
            ));
        }
    }

    fn close_find(&mut self) {
        self.run_in_active("window.__hafifBul && window.__hafifBul('', false)");
        if self.find_open {
            self.find_open = false;
            self.layout();
            self.render();
        }
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id))
            && self.panel.is_none()
        {
            let _ = view.focus();
        }
    }

    fn zoom_level(&self, private: bool, url: &str) -> f64 {
        let site = url_host(url);
        if private && let Some(level) = self.zoom_private.get(site) {
            return *level;
        }
        self.zoom.level(site)
    }

    /// Sekmenin sitesine kayıtlı yakınlaştırmayı uygular.
    fn apply_zoom(&self, tab: TabId) {
        if let (Some(t), Some(view)) = (self.tabs.get(tab), self.views.get(&tab)) {
            let _ = view.zoom(self.zoom_level(t.private, &t.url));
        }
    }

    /// `Some(true)` büyütür, `Some(false)` küçültür, `None` %100'e döndürür.
    /// Oran site için saklanır; aynı sitenin açık sekmeleri de değişir.
    fn change_zoom(&mut self, up: Option<bool>) {
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };
        if !is_web_url(&tab.url) {
            return;
        }
        let (private, url) = (tab.private, tab.url.clone());
        let site = url_host(&url).to_string();
        let now = self.zoom_level(private, &url);
        let next = up.map_or(1.0, |up| zoom::step(now, up));
        if private {
            self.zoom_private.insert(site.clone(), next);
        } else if self.zoom.set(&site, next)
            && let Err(err) = config::save(&self.paths.zoom, &self.zoom)
        {
            eprintln!("hafif: yakınlaştırma kaydedilemedi: {err}");
        }
        let same_site: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| t.private == private && url_host(&t.url) == site)
            .map(|t| t.id)
            .collect();
        for id in same_site {
            self.apply_zoom(id);
        }
        self.chrome_call("toast", &format!("Yakınlaştırma: %{}", zoom::percent(next)));
        self.render();
    }

    fn print(&self) {
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id))
            && self.content_visible()
        {
            let _ = view.print();
        }
    }

    fn send_downloads(&self) {
        let list: Vec<DownloadView> = self
            .downloads
            .items
            .iter()
            .map(|d| DownloadView {
                id: d.id,
                name: d.name(),
                url: &d.url,
                path: &d.path,
                started: d.started,
                state: d.state,
                exists: d.state == downloads::State::Done && Path::new(&d.path).exists(),
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&list) {
            let _ = self
                .chrome
                .evaluate_script(&format!("window.hafif && window.hafif.downloads({json})"));
        }
    }

    fn downloads_changed(&mut self) {
        if let Err(err) = config::save(&self.paths.downloads, &self.downloads.for_saving()) {
            eprintln!("hafif: indirilenler kaydedilemedi: {err}");
        }
        if self.panel == Some(Panel::Downloads) {
            self.send_downloads();
        }
        self.render();
    }

    fn chrome_call(&self, function: &str, text: &str) {
        if let Ok(arg) = serde_json::to_string(text) {
            let _ = self
                .chrome
                .evaluate_script(&format!("window.hafif && window.hafif.{function}({arg})"));
        }
    }

    fn save_session(&mut self) {
        let session = if self.settings.restore_session {
            let tabs: Vec<_> = self
                .tabs
                .iter()
                .filter(|t| !t.private && is_web_url(&t.url))
                .collect();
            let active = self.tabs.active();
            Session {
                active: tabs.iter().position(|t| Some(t.id) == active).unwrap_or(0),
                tabs: tabs.iter().map(|t| t.url.clone()).collect(),
                titles: tabs.iter().map(|t| t.title.clone()).collect(),
                pinned: tabs.iter().map(|t| t.pinned).collect(),
            }
        } else {
            Session::default()
        };
        if let Err(err) = config::save(&self.paths.session, &session) {
            eprintln!("hafif: oturum kaydedilemedi: {err}");
        }
        self.session_dirty = false;
    }
}

/// Adresin sunucu kısmı (`https://a.com:8080/x` → `a.com:8080`).
fn url_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

fn chrome_height(settings: &Settings) -> f64 {
    if settings.show_bookmarks_bar {
        CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT
    } else {
        CHROME_HEIGHT
    }
}

fn chrome_rect((width, height): (f64, f64), top: f64, full: bool) -> Rect {
    let h = if full { height } else { top.min(height) };
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(width, h).into(),
    }
}

fn content_rect((width, height): (f64, f64), top: f64, left: f64) -> Rect {
    let left = left.min(width - 1.0).max(0.0);
    Rect {
        position: LogicalPosition::new(left, top).into(),
        size: LogicalSize::new((width - left).max(1.0), (height - top).max(1.0)).into(),
    }
}

/// Gizleme stilini sayfaya ekler (`ui/content.js` içindeki `__hafifGizle`).
fn inject_hide_css(view: &WebView, css: &str, want_names: bool) {
    if let Ok(arg) = serde_json::to_string(css) {
        let _ = view.evaluate_script(&format!(
            "window.__hafifGizle && window.__hafifGizle({arg}, {want_names})"
        ));
    }
}

/// 51752 → "51.752"
fn format_count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file:")
}

/// İndirme başlayınca ve bitince ana döngüye haber verir.
fn with_download_handlers<'a>(
    builder: WebViewBuilder<'a>,
    proxy: &EventLoopProxy<UserEvent>,
    private: bool,
) -> WebViewBuilder<'a> {
    let (started, finished) = (proxy.clone(), proxy.clone());
    builder
        .with_download_started_handler(move |url, path| {
            place_download(path);
            let _ = started.send_event(UserEvent::DownloadStarted {
                url,
                path: path.clone(),
                private,
            });
            true
        })
        .with_download_completed_handler(move |url, path, success| {
            let _ = finished.send_event(UserEvent::DownloadFinished { url, path, success });
        })
}

/// Motor yalnızca dosya adı önerdiyse dosyayı İndirilenler klasörüne koyar.
fn place_download(path: &mut PathBuf) {
    let has_dir = path.parent().is_some_and(|p| !p.as_os_str().is_empty());
    if has_dir && path.is_absolute() {
        return;
    }
    let name = path
        .file_name()
        .map(|n| n.to_owned())
        .unwrap_or_else(|| "indirilen-dosya".into());
    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    *path = dir.join(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_commands_parse() {
        let cmd: ChromeCommand = serde_json::from_str(r#"{"cmd":"close-tab","id":4}"#).unwrap();
        assert!(matches!(cmd, ChromeCommand::CloseTab { id: 4 }));
        let cmd: ChromeCommand =
            serde_json::from_str(r#"{"cmd":"navigate","input":"rust"}"#).unwrap();
        assert!(matches!(cmd, ChromeCommand::Navigate { input } if input == "rust"));
        assert!(serde_json::from_str::<ChromeCommand>(r#"{"cmd":"rm-rf"}"#).is_err());
    }

    #[test]
    fn url_host_takes_server_part() {
        assert_eq!(url_host("https://a.com:8080/x?y"), "a.com:8080");
        assert_eq!(url_host("https://a.com"), "a.com");
        assert_eq!(url_host("about:blank"), "about:blank");
    }

    #[test]
    fn content_sits_below_chrome() {
        let mut settings = Settings::default();
        let top = chrome_height(&settings);
        assert_eq!(top, CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT);
        let rect = content_rect((1000.0, 700.0), top, 0.0);
        assert_eq!(rect.position, LogicalPosition::new(0.0, top).into());
        assert_eq!(rect.size, LogicalSize::new(1000.0, 700.0 - top).into());
        // Menü açıkken sayfa menünün yanına kayar.
        let rect = content_rect((1000.0, 700.0), top, MENU_WIDTH);
        assert_eq!(rect.position, LogicalPosition::new(MENU_WIDTH, top).into());
        assert_eq!(
            rect.size,
            LogicalSize::new(1000.0 - MENU_WIDTH, 700.0 - top).into()
        );
        settings.show_bookmarks_bar = false;
        assert_eq!(chrome_height(&settings), CHROME_HEIGHT);
    }

    #[test]
    fn panel_and_bookmark_commands_parse() {
        let cmd: ChromeCommand =
            serde_json::from_str(r#"{"cmd":"open-panel","panel":"history"}"#).unwrap();
        assert!(matches!(
            cmd,
            ChromeCommand::OpenPanel {
                panel: Panel::History
            }
        ));
        let cmd: ChromeCommand =
            serde_json::from_str(r#"{"cmd":"open-url","url":"https://a.example","new_tab":true}"#)
                .unwrap();
        assert!(matches!(cmd, ChromeCommand::OpenUrl { new_tab: true, .. }));
        assert!(
            serde_json::from_str::<ChromeCommand>(r#"{"cmd":"open-panel","panel":"x"}"#).is_err()
        );
    }

    #[test]
    fn counts_use_turkish_thousands_separator() {
        assert_eq!(format_count(7), "7");
        assert_eq!(format_count(1000), "1.000");
        assert_eq!(format_count(151752), "151.752");
    }

    #[test]
    fn bare_download_names_go_to_downloads() {
        let mut path = PathBuf::from("rapor.pdf");
        place_download(&mut path);
        assert!(path.is_absolute());
        assert!(path.ends_with("rapor.pdf"));
    }
}
