//! Tarayıcının çekirdeği: pencere, üstteki arayüz (sekme çubuğu + adres çubuğu)
//! ve her sekme için bir webview.
//!
//! Kaynak tasarrufu buradan gelir:
//! - Arka plandaki sekme gizlenir ve sisteme "az bellek kullan" denir.
//! - Belirli süre kullanılmayan sekme uyutulur: webview'i tamamen kapatılır,
//!   sadece adresi ve başlığı saklanır. Tıklanınca kaldığı adresten yeniden açılır.
//! - Önceki oturumdan geri gelen sekmeler uyur durumda başlar.

use crate::adblock::{self, ListInfo, ListStore};
use crate::address;
use crate::blocker::AdBlocker;
use crate::config::{self, Paths, SEARCH_ENGINES, Session, Settings, Theme};
use crate::platform;
use crate::tabs::{TabId, TabStrip};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use tao::event_loop::EventLoopProxy;
use tao::window::Window;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

/// Sekme çubuğu + araç çubuğu yüksekliği (mantıksal piksel). `ui/chrome.html` ile aynı olmalı.
const CHROME_HEIGHT: f64 = 76.0;
const TICK_EVERY: Duration = Duration::from_secs(30);
/// Reklam listesi indirilemezse bu süre geçmeden yeniden denenmez.
const AD_LIST_RETRY: Duration = Duration::from_secs(60 * 60);
/// Bir sayfanın art arda sekme açarak tarayıcıyı boğmasını engeller.
const MIN_GAP_BETWEEN_PAGE_OPENED_TABS: Duration = Duration::from_millis(400);
const BLANK: &str = "about:blank";

const CHROME_HTML: &str = include_str!("ui/chrome.html");
const CONTENT_JS: &str = include_str!("ui/content.js");

/// Webview'lerden ana döngüye gelen olaylar.
#[derive(Debug)]
pub enum UserEvent {
    Chrome(String),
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
    OpenInNewTab(String),
    DownloadFinished {
        path: Option<PathBuf>,
        success: bool,
    },
    /// Arka plandaki indirme bitti.
    AdListDownloaded(Result<(Vec<String>, ListInfo), String>),
    /// Reklam kuralları derlendi (ya da derlenemedi).
    AdRulesReady(bool),
}

/// Arayüzden (chrome.html) gelen komutlar.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
enum ChromeCommand {
    Ready,
    Navigate { input: String },
    Back,
    Forward,
    Reload,
    Stop,
    NewTab,
    CloseTab { id: TabId },
    Activate { id: TabId },
    SleepTab { id: TabId },
    SleepBackground,
    NextTab,
    PrevTab,
    OpenSettings,
    CloseSettings,
    SaveSettings { settings: Settings },
    ToggleAdBlock,
    UpdateAdList,
    ToggleDark,
}

#[derive(Serialize)]
struct TabView<'a> {
    id: TabId,
    title: &'a str,
    url: &'a str,
    loading: bool,
    asleep: bool,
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
    settings_open: bool,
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
}

impl Browser {
    pub fn new(window: Window, proxy: EventLoopProxy<UserEvent>) -> wry::Result<Self> {
        let paths = Paths::detect();
        let settings: Settings = config::load::<Settings>(&paths.settings).sanitized();
        let host = Host::new(window);
        platform::set_window_theme(&host.window, settings.theme);
        let mut context = WebContext::new(Some(paths.web_data.clone()));

        let chrome = {
            let proxy = proxy.clone();
            let builder = WebViewBuilder::new_with_web_context(&mut context)
                .with_html(CHROME_HTML)
                .with_bounds(chrome_rect(host.logical_size(), false))
                .with_ipc_handler(move |request| {
                    let _ = proxy.send_event(UserEvent::Chrome(request.body().clone()));
                })
                // Arayüz hiçbir siteye gidemez; sürükle-bırak ile bile.
                .with_navigation_handler(|url| !is_web_url(&url))
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny);
            let chrome = host.build(platform::configure_builder(builder, &settings))?;
            platform::tune_webview(&chrome, &settings);
            chrome
        };

        let ad_store = ListStore::new(paths.ad_lists.clone());
        let blocker = AdBlocker::new(settings.block_ads, ad_store.compiled_dir());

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
            startup_settings: settings.clone(),
            settings,
            chrome,
            tabs: TabStrip::new(),
            views: HashMap::new(),
            settings_open: false,
            session_dirty: false,
            next_tick: Instant::now() + TICK_EVERY,
            last_page_opened_tab: None,
        };
        browser.load_ad_list();
        browser.restore_or_start();
        Ok(browser)
    }

    /// Diskteki (yoksa yerleşik) listeyi kullanmaya başlar; eskiyse yenisini indirir.
    fn load_ad_list(&mut self) {
        let (domains, info) = self.ad_store.load();
        self.use_ad_list(domains, info);
        if self.ad_info.is_stale(SystemTime::now()) {
            self.start_ad_download(false);
        }
    }

    fn use_ad_list(&mut self, domains: Vec<String>, info: ListInfo) {
        self.ad_info = info;
        let proxy = self.proxy.clone();
        self.blocker.set_list(domains, info, move |ok| {
            let _ = proxy.send_event(UserEvent::AdRulesReady(ok));
        });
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
            let _ = proxy.send_event(UserEvent::AdListDownloaded(adblock::download()));
        });
        self.render();
    }

    fn on_ad_list_downloaded(&mut self, result: Result<(Vec<String>, ListInfo), String>) {
        self.ad_updating = false;
        let manual = std::mem::take(&mut self.ad_update_manual);
        match result {
            Ok((domains, info)) => {
                if let Err(err) = self.ad_store.save(&domains, &info) {
                    eprintln!("hafif: reklam listesi kaydedilemedi: {err}");
                }
                if manual {
                    self.chrome_call(
                        "toast",
                        &format!("Reklam listesi güncellendi: {} alan adı", info.count),
                    );
                }
                self.use_ad_list(domains, info);
            }
            Err(err) => {
                eprintln!("hafif: reklam listesi indirilemedi: {err}");
                if manual {
                    self.chrome_call(
                        "toast",
                        "Reklam listesi indirilemedi; eski liste kullanılıyor",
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
            self.new_tab(None, true);
            return;
        }
        let now = Instant::now();
        let ids: Vec<TabId> = session
            .tabs
            .iter()
            .enumerate()
            .map(|(i, url)| {
                let id = self.tabs.open(url, true, now);
                if let (Some(title), Some(tab)) = (session.titles.get(i), self.tabs.get_mut(id)) {
                    tab.title = title.clone();
                }
                id
            })
            .collect();
        let active = ids[session.active.min(ids.len() - 1)];
        self.activate(active);
    }

    pub fn next_tick(&self) -> Instant {
        self.next_tick
    }

    /// Periyodik iş: boştaki sekmeleri uyut, oturumu kaydet.
    pub fn tick(&mut self) {
        let now = Instant::now();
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
        let may_retry = self
            .ad_last_attempt
            .is_none_or(|last| now.duration_since(last) >= AD_LIST_RETRY);
        if may_retry && self.ad_info.is_stale(SystemTime::now()) {
            self.start_ad_download(false);
        }
    }

    pub fn layout(&self) {
        let size = self.host.logical_size();
        let _ = self
            .chrome
            .set_bounds(chrome_rect(size, self.settings_open));
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_bounds(content_rect(size));
        }
    }

    pub fn shutdown(&mut self) {
        self.save_session();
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
                if let Some(t) = self.tabs.get_mut(tab) {
                    t.loading = started;
                    t.url = url;
                    self.session_dirty = true;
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
                    t.title = title;
                }
                if self.tabs.active() == Some(tab) {
                    self.update_window_title();
                }
                self.render();
            }
            UserEvent::OpenInNewTab(url) => {
                if self.page_may_open_tab() {
                    self.new_tab(Some(&url), false);
                }
            }
            UserEvent::DownloadFinished { path, success } => {
                let name = path
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|n| n.to_string_lossy().into_owned())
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
        }
    }

    fn on_chrome(&mut self, command: ChromeCommand) {
        match command {
            ChromeCommand::Ready => self.render(),
            ChromeCommand::Navigate { input } => self.navigate(&input),
            ChromeCommand::Back => self.run_in_active("history.back()"),
            ChromeCommand::Forward => self.run_in_active("history.forward()"),
            ChromeCommand::Stop => self.run_in_active("window.stop()"),
            ChromeCommand::Reload => self.reload(),
            ChromeCommand::NewTab => self.new_tab(None, true),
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
            ChromeCommand::OpenSettings => self.set_settings_open(true),
            ChromeCommand::CloseSettings => self.set_settings_open(false),
            ChromeCommand::SaveSettings { settings } => {
                let previous = std::mem::replace(&mut self.settings, settings.sanitized());
                if previous.block_ads != self.settings.block_ads {
                    self.set_ad_block(self.settings.block_ads);
                }
                if previous.theme != self.settings.theme
                    || previous.force_dark_pages != self.settings.force_dark_pages
                {
                    self.apply_theme();
                }
                if self.save_settings() {
                    self.chrome_call("toast", "Ayarlar kaydedildi");
                }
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
        }
    }

    /// Sayfanın içinden gelen mesajlar. Sayfa yabancı koddur: sadece zararsız
    /// klavye kısayolları ve "adres değişti" ipucu kabul edilir.
    fn on_content(&mut self, tab: TabId, message: &str) {
        if message == "url-changed" {
            // Sayfanın söylediği adrese değil, motorun bildiği gerçek adrese bakılır.
            if let Some(url) = self.views.get(&tab).and_then(|v| v.url().ok())
                && let Some(t) = self.tabs.get_mut(tab)
            {
                t.url = url;
                self.session_dirty = true;
                self.render();
            }
            return;
        }
        if self.tabs.active() != Some(tab) {
            return;
        }
        match message {
            "new-tab" if self.page_may_open_tab() => self.new_tab(None, true),
            "close-tab" => self.close_tab(tab),
            "next-tab" => self.cycle(1),
            "prev-tab" => self.cycle(-1),
            "reload" => self.reload(),
            "back" => self.run_in_active("history.back()"),
            "forward" => self.run_in_active("history.forward()"),
            "focus-address" => self.focus_address(),
            _ => {}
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

    fn new_tab(&mut self, url: Option<&str>, focus_address: bool) {
        let url = match url {
            Some(u) => u.to_string(),
            None if self.settings.new_tab_url.is_empty() => BLANK.to_string(),
            None => address::resolve(&self.settings.new_tab_url, &self.settings.search_engine)
                .unwrap_or_else(|| BLANK.to_string()),
        };
        let id = self.tabs.open(&url, true, Instant::now());
        self.activate(id);
        if focus_address {
            self.focus_address();
        }
    }

    fn activate(&mut self, id: TabId) {
        let previous = self.tabs.active();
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
            let _ = view.set_bounds(content_rect(self.host.logical_size()));
            let _ = view.set_visible(!self.settings_open);
            if !self.settings_open {
                let _ = view.focus();
            }
        }
        self.session_dirty = true;
        self.update_window_title();
        self.render();
    }

    fn cycle(&mut self, step: isize) {
        if let Some(id) = self.tabs.neighbor(step) {
            self.activate(id);
        }
    }

    fn close_tab(&mut self, id: TabId) {
        self.views.remove(&id);
        let was_active = self.tabs.active() == Some(id);
        let next = self.tabs.close(id, Instant::now());
        match next {
            None => self.new_tab(None, true),
            Some(next) if was_active => self.activate(next),
            Some(_) => {}
        }
        self.session_dirty = true;
        self.render();
    }

    /// Webview'i kapatıp RAM/VRAM'i boşaltır. Ön sekme uyutulmaz.
    fn sleep_tab(&mut self, id: TabId) {
        if self.tabs.active() == Some(id) {
            return;
        }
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
        }
    }

    /// Uyuyan sekmeye yeni bir webview açar.
    fn wake(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get(id) else { return };
        let url = if tab.url.is_empty() {
            BLANK.to_string()
        } else {
            tab.url.clone()
        };
        let bounds = content_rect(self.host.logical_size());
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
                send(&p4, UserEvent::OpenInNewTab(url));
                NewWindowResponse::Deny
            })
            .with_download_started_handler(|_url, path| {
                place_download(path);
                true
            })
            .with_download_completed_handler(move |_url, path, success| {
                send(&p5, UserEvent::DownloadFinished { path, success });
            });
        let builder = platform::configure_builder(builder, &self.startup_settings);

        match self.host.build(builder) {
            Ok(view) => {
                platform::tune_webview(&view, &self.startup_settings);
                platform::set_view_theme(&view, self.settings.theme);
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
        let Some(url) = address::resolve(input, &self.settings.search_engine) else {
            return;
        };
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

    fn set_settings_open(&mut self, open: bool) {
        self.settings_open = open;
        if let Some(view) = self.tabs.active().and_then(|id| self.views.get(&id)) {
            let _ = view.set_visible(!open);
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
        };
        if let Ok(json) = serde_json::to_string(&state) {
            let _ = self
                .chrome
                .evaluate_script(&format!("window.hafif && window.hafif.render({json})"));
        }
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
            let tabs: Vec<_> = self.tabs.iter().filter(|t| is_web_url(&t.url)).collect();
            let active = self.tabs.active();
            Session {
                active: tabs.iter().position(|t| Some(t.id) == active).unwrap_or(0),
                tabs: tabs.iter().map(|t| t.url.clone()).collect(),
                titles: tabs.iter().map(|t| t.title.clone()).collect(),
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

fn chrome_rect((width, height): (f64, f64), full: bool) -> Rect {
    let h = if full {
        height
    } else {
        CHROME_HEIGHT.min(height)
    };
    Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(width, h).into(),
    }
}

fn content_rect((width, height): (f64, f64)) -> Rect {
    Rect {
        position: LogicalPosition::new(0.0, CHROME_HEIGHT).into(),
        size: LogicalSize::new(width, (height - CHROME_HEIGHT).max(1.0)).into(),
    }
}

fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file:")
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
    fn content_sits_below_chrome() {
        let rect = content_rect((1000.0, 700.0));
        assert_eq!(
            rect.position,
            LogicalPosition::new(0.0, CHROME_HEIGHT).into()
        );
        assert_eq!(
            rect.size,
            LogicalSize::new(1000.0, 700.0 - CHROME_HEIGHT).into()
        );
    }

    #[test]
    fn bare_download_names_go_to_downloads() {
        let mut path = PathBuf::from("rapor.pdf");
        place_download(&mut path);
        assert!(path.is_absolute());
        assert!(path.ends_with("rapor.pdf"));
    }
}
