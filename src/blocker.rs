//! Reklam engelleyiciyi webview'lere bağlar.
//!
//! - Linux (WebKitGTK) ve macOS (WKWebView): ağ kuralları WebKit'in yerleşik içerik
//!   engelleyicisine verilir. Kurallar bir kez derlenip diske kaydedilir; sonraki
//!   açılışlarda hazır yüklenir. Engelleme motorun içinde, istek hiç başlamadan yapılır.
//! - Windows (WebView2): her istek ve her gömülü çerçeve yakalanır ve Brave'in
//!   engelleme motoruna sorulur; engellenecekse tarayıcıdan çıkmadan durdurulur.
//! - Kozmetik kurallar (reklam kutularını gizleme) her platformda aynı motordan gelir;
//!   onları `browser.rs` sayfaya ekler.
//!
//! Hepsi ana iş parçacığında çalışır.

use crate::adfilter::{Filters, ListInfo};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wry::WebView;

/// WebKit'te derlenmiş kurallar hep bu adla saklanır; yeni liste eskisinin üzerine yazar.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const RULES_ID: &str = "hafif-reklam";

pub struct AdBlocker {
    inner: Rc<Inner>,
}

struct Inner {
    enabled: Cell<bool>,
    filters: RefCell<Rc<Filters>>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    compiled: RefCell<Option<webkit::Rules>>,
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    compiled_dir: PathBuf,
}

impl AdBlocker {
    pub fn new(enabled: bool, compiled_dir: PathBuf) -> Self {
        Self {
            inner: Rc::new(Inner {
                enabled: Cell::new(enabled),
                filters: RefCell::new(Rc::new(Filters::builtin())),
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                compiled: RefCell::new(None),
                compiled_dir,
            }),
        }
    }

    /// Engelleyiciyi açar/kapatır. Ardından `apply` ile açık webview'lere uygulanmalı.
    pub fn set_enabled(&self, enabled: bool) {
        self.inner.enabled.set(enabled);
    }

    pub fn enabled(&self) -> bool {
        self.inner.enabled.get()
    }

    /// Güncel filtre motoru (kozmetik kurallar için).
    pub fn filters(&self) -> Rc<Filters> {
        Rc::clone(&self.inner.filters.borrow())
    }

    /// Derlenmiş kurallar hazır mı? (Windows'ta derleme yoktur, hep hazırdır.)
    pub fn ready(&self) -> bool {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return self.inner.compiled.borrow().is_some();
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        true
    }

    /// Yeni filtreleri kullanmaya başlar. Linux/macOS'ta WebKit kuralları derlenir
    /// (liste değişmediyse diskteki derlenmiş hali yüklenir; `content_rules` hiç
    /// çağrılmaz); bitince `on_ready` çağrılır.
    #[allow(unused_variables)]
    pub fn set_filters(
        &self,
        filters: Filters,
        info: ListInfo,
        content_rules: impl FnOnce() -> String + 'static,
        on_ready: impl FnOnce(bool) + 'static,
    ) {
        *self.inner.filters.borrow_mut() = Rc::new(filters);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let inner = Rc::clone(&self.inner);
            webkit::prepare(
                &self.inner.compiled_dir,
                &info.rules_id(),
                content_rules,
                move |compiled| {
                    let ok = compiled.is_some();
                    if ok {
                        *inner.compiled.borrow_mut() = compiled;
                    }
                    on_ready(ok);
                },
            );
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        on_ready(true);
    }

    /// Yeni açılan sekme webview'ine engelleyiciyi bağlar. Sayfa yüklenmeden çağrılmalı.
    pub fn attach(&self, view: &WebView) {
        #[cfg(windows)]
        windows::attach(view, Rc::clone(&self.inner));
        #[cfg(not(windows))]
        self.apply(view);
    }

    /// Açık/kapalı durumunu ve güncel kuralları webview'e uygular.
    #[allow(unused_variables)]
    pub fn apply(&self, view: &WebView) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let compiled = self.inner.compiled.borrow();
            let rules = compiled.as_ref().filter(|_| self.inner.enabled.get());
            webkit::apply(view, rules);
        }
        // Windows'taki yakalayıcı her istekte `enabled`'a bakar; ayrıca bir şey gerekmez.
    }
}

#[cfg(target_os = "linux")]
mod webkit {
    //! WebKitGTK içerik filtresi. Rust kütüphanesi bu API'yi sarmalamadığı için C
    //! fonksiyonları doğrudan çağrılır.

    use gtk::gio::ffi as gio_ffi;
    use gtk::glib::ffi as glib_ffi;
    use gtk::glib::gobject_ffi;
    use gtk::glib::translate::ToGlibPtr;
    use std::ffi::CString;
    use std::fs;
    use std::path::Path;
    use std::ptr;
    use webkit2gtk::WebViewExt;
    use webkit2gtk_sys as ffi;
    use wry::{WebView, WebViewExtUnix};

    /// Derlenmiş filtre; düşünce referansı bırakılır.
    pub struct Rules(*mut ffi::WebKitUserContentFilter);

    impl Drop for Rules {
        fn drop(&mut self) {
            unsafe { ffi::webkit_user_content_filter_unref(self.0) }
        }
    }

    type Done = Box<dyn FnOnce(Option<Rules>)>;

    struct Job {
        store: *mut ffi::WebKitUserContentFilterStore,
        id: CString,
        rules: Option<Box<dyn FnOnce() -> String>>,
        version_file: std::path::PathBuf,
        version: String,
        done: Option<Done>,
    }

    impl Job {
        fn finish(mut self, rules: Option<Rules>) {
            if let Some(done) = self.done.take() {
                done(rules);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe { gobject_ffi::g_object_unref(self.store.cast()) }
        }
    }

    pub fn prepare(
        dir: &Path,
        version: &str,
        rules: impl FnOnce() -> String + 'static,
        done: impl FnOnce(Option<Rules>) + 'static,
    ) {
        let _ = fs::create_dir_all(dir);
        let version_file = dir.join("surum.txt");
        let up_to_date = fs::read_to_string(&version_file).is_ok_and(|v| v == version);
        let (Ok(path), Ok(id)) = (
            CString::new(dir.to_string_lossy().as_bytes()),
            CString::new(super::RULES_ID),
        ) else {
            done(None);
            return;
        };
        let job = Box::new(Job {
            store: unsafe { ffi::webkit_user_content_filter_store_new(path.as_ptr()) },
            id,
            rules: Some(Box::new(rules)),
            version_file,
            version: version.to_string(),
            done: Some(Box::new(done)),
        });
        if up_to_date {
            unsafe {
                ffi::webkit_user_content_filter_store_load(
                    job.store,
                    job.id.as_ptr(),
                    ptr::null_mut(),
                    Some(loaded),
                    Box::into_raw(job).cast(),
                );
            }
        } else {
            compile(job);
        }
    }

    fn compile(mut job: Box<Job>) {
        let Some(rules) = job.rules.take().map(|make| make()) else {
            job.finish(None);
            return;
        };
        unsafe {
            let bytes = glib_ffi::g_bytes_new(rules.as_ptr().cast(), rules.len());
            ffi::webkit_user_content_filter_store_save(
                job.store,
                job.id.as_ptr(),
                bytes,
                ptr::null_mut(),
                Some(saved),
                Box::into_raw(job).cast(),
            );
            glib_ffi::g_bytes_unref(bytes);
        }
    }

    unsafe fn take_filter(
        result: *mut ffi::WebKitUserContentFilter,
        error: *mut glib_ffi::GError,
    ) -> Option<Rules> {
        if !error.is_null() {
            unsafe {
                let message = std::ffi::CStr::from_ptr((*error).message).to_string_lossy();
                eprintln!("hafif: reklam kuralları: {message}");
                glib_ffi::g_error_free(error);
            }
        }
        (!result.is_null()).then_some(Rules(result))
    }

    unsafe extern "C" fn loaded(
        _source: *mut gobject_ffi::GObject,
        result: *mut gio_ffi::GAsyncResult,
        data: glib_ffi::gpointer,
    ) {
        let job = unsafe { Box::from_raw(data.cast::<Job>()) };
        let mut error = ptr::null_mut();
        let filter = unsafe {
            let raw =
                ffi::webkit_user_content_filter_store_load_finish(job.store, result, &mut error);
            take_filter(raw, error)
        };
        match filter {
            Some(rules) => job.finish(Some(rules)),
            None => compile(job), // önbellek silinmiş olabilir; yeniden derle
        }
    }

    unsafe extern "C" fn saved(
        _source: *mut gobject_ffi::GObject,
        result: *mut gio_ffi::GAsyncResult,
        data: glib_ffi::gpointer,
    ) {
        let job = unsafe { Box::from_raw(data.cast::<Job>()) };
        let mut error = ptr::null_mut();
        let filter = unsafe {
            let raw =
                ffi::webkit_user_content_filter_store_save_finish(job.store, result, &mut error);
            take_filter(raw, error)
        };
        if filter.is_some() {
            let _ = fs::write(&job.version_file, &job.version);
        }
        job.finish(filter);
    }

    pub fn apply(view: &WebView, rules: Option<&Rules>) {
        let Some(manager) = view.webview().user_content_manager() else {
            return;
        };
        let manager: *mut ffi::WebKitUserContentManager = manager.to_glib_none().0;
        unsafe {
            ffi::webkit_user_content_manager_remove_all_filters(manager);
            if let Some(rules) = rules {
                ffi::webkit_user_content_manager_add_filter(manager, rules.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod webkit {
    //! WKContentRuleList: Safari'nin içerik engelleyicisiyle aynı altyapı.

    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_foundation::{NSError, NSString};
    use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
    use std::cell::RefCell;
    use std::fs;
    use std::path::Path;
    use std::rc::Rc;
    use wry::{WebView, WebViewExtMacOS};

    pub type Rules = Retained<WKContentRuleList>;
    type Done = Box<dyn FnOnce(Option<Rules>)>;
    type MakeRules = Box<dyn FnOnce() -> String>;

    pub fn prepare(
        dir: &Path,
        version: &str,
        rules: impl FnOnce() -> String + 'static,
        done: impl FnOnce(Option<Rules>) + 'static,
    ) {
        let Some(mtm) = MainThreadMarker::new() else {
            done(None);
            return;
        };
        let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
            done(None);
            return;
        };
        let _ = fs::create_dir_all(dir);
        let version_file = dir.join("surum.txt");
        let up_to_date = fs::read_to_string(&version_file).is_ok_and(|v| v == version);
        let done: Done = Box::new(done);
        let rules: MakeRules = Box::new(rules);
        let version = version.to_string();

        if !up_to_date {
            compile(&store, rules, version_file, version, done);
            return;
        }
        // Önce diskteki derlenmiş hali dene; yoksa derle.
        let pending = Rc::new(RefCell::new(Some((rules, version_file, version, done))));
        let store_for_compile = store.clone();
        let block = RcBlock::new(move |list: *mut WKContentRuleList, _error: *mut NSError| {
            let Some((rules, version_file, version, done)) = pending.borrow_mut().take() else {
                return;
            };
            match unsafe { Retained::retain(list) } {
                Some(list) => done(Some(list)),
                None => compile(&store_for_compile, rules, version_file, version, done),
            }
        });
        let id = NSString::from_str(super::RULES_ID);
        unsafe {
            store.lookUpContentRuleListForIdentifier_completionHandler(Some(&id), Some(&block))
        };
    }

    fn compile(
        store: &WKContentRuleListStore,
        rules: MakeRules,
        version_file: std::path::PathBuf,
        version: String,
        done: Done,
    ) {
        let encoded = NSString::from_str(&rules());
        let pending = RefCell::new(Some((version_file, version, done)));
        let block = RcBlock::new(move |list: *mut WKContentRuleList, error: *mut NSError| {
            let Some((version_file, version, done)) = pending.borrow_mut().take() else {
                return;
            };
            if let Some(error) = unsafe { error.as_ref() } {
                eprintln!("hafif: reklam kuralları: {}", error.localizedDescription());
            }
            let list = unsafe { Retained::retain(list) };
            if list.is_some() {
                let _ = fs::write(&version_file, &version);
            }
            done(list);
        });
        let id = NSString::from_str(super::RULES_ID);
        unsafe {
            store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(&id),
                Some(&encoded),
                Some(&block),
            )
        };
    }

    pub fn apply(view: &WebView, rules: Option<&Rules>) {
        let webview = view.webview();
        unsafe {
            let controller = webview.configuration().userContentController();
            controller.removeAllContentRuleLists();
            if let Some(rules) = rules {
                controller.addContentRuleList(rules);
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::Inner;
    use std::rc::Rc;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL, ICoreWebView2, ICoreWebView2_22,
    };
    use webview2_com::{
        NavigationStartingEventHandler, WebResourceRequestedEventHandler, take_pwstr,
    };
    use windows_core::{HSTRING, Interface, PWSTR};
    use wry::{WebView, WebViewExtWindows};

    /// WebView2'nin kaynak türü → filtre listelerindeki tür adı.
    fn request_kind(context: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        match context {
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => "stylesheet",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => "image",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => "media",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => "font",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => "script",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST
            | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => "xhr",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET => "websocket",
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING => "ping",
            _ => "other",
        }
    }

    /// Sekmenin şu an gösterdiği sayfanın adresi (birinci/üçüncü taraf ayrımı için).
    unsafe fn page_url(webview: &ICoreWebView2) -> windows_core::Result<String> {
        let mut source = PWSTR::null();
        unsafe { webview.Source(&mut source)? };
        Ok(take_pwstr(source))
    }

    pub fn attach(view: &WebView, inner: Rc<Inner>) {
        let webview = view.webview();
        let environment = view.environment();

        // 1) Alt kaynaklar: betik, resim, xhr, ... Engellenene 403 cevabı verilir.
        let resources = {
            let inner = inner.clone();
            WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                let (Some(sender), Some(args)) = (sender, args) else {
                    return Ok(());
                };
                if !inner.enabled.get() {
                    return Ok(());
                }
                unsafe {
                    let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                    args.ResourceContext(&mut context)?;
                    // Sayfa gezintileri burada engellenmez: kullanıcının açtığı sayfa
                    // hiçbir zaman engellenmemeli. Reklam çerçeveleri aşağıda (2) yakalanır.
                    if context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                        return Ok(());
                    }
                    let mut uri = PWSTR::null();
                    args.Request()?.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    let page = page_url(&sender)?;
                    let kind = request_kind(context);
                    if inner.filters.borrow().blocks(&uri, &page, kind) {
                        let response = environment.CreateWebResourceResponse(
                            None,
                            403,
                            &HSTRING::from("Blocked"),
                            &HSTRING::new(),
                        )?;
                        args.SetResponse(&response)?;
                    }
                }
                Ok(())
            }))
        };

        // 2) Sayfaya gömülü çerçeveler (iframe). Reklamların çoğu böyle gelir:
        // çerçevenin kendisi reklam sunucusundaysa hiç açılmaz.
        let frames = NavigationStartingEventHandler::create(Box::new(move |sender, args| {
            let (Some(sender), Some(args)) = (sender, args) else {
                return Ok(());
            };
            if !inner.enabled.get() {
                return Ok(());
            }
            unsafe {
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let page = page_url(&sender)?;
                if inner.filters.borrow().blocks(&uri, &page, "subdocument") {
                    args.SetCancel(true)?;
                }
            }
            Ok(())
        }));

        unsafe {
            // Eski WebView2 sürümleri yalnızca ana sayfanın isteklerini bildirir;
            // yenileri (ICoreWebView2_22) çerçevelerin içinden gelenleri de.
            let filtered = match webview.cast::<ICoreWebView2_22>() {
                Ok(webview22) => webview22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &HSTRING::from("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                ),
                Err(_) => webview.AddWebResourceRequestedFilter(
                    &HSTRING::from("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                ),
            };
            let mut token = 0i64;
            if filtered.is_ok() {
                let _ = webview.add_WebResourceRequested(&resources, &mut token);
            }
            let _ = webview.add_FrameNavigationStarting(&frames, &mut token);
        }
    }
}
