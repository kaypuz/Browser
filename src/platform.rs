//! İşletim sistemine özel kaynak ayarları.
//!
//! - Windows (Edge WebView2): GPU'yu kapatma, site başına tek süreç,
//!   arka plandaki sekmelere "az bellek kullan" bildirimi.
//! - Linux (WebKitGTK): GPU hızlandırmasını kapatma, geri/ileri önbelleğini kapatma.
//! - macOS (WKWebView): sistem kendisi yönetir; ek ayar yok.

use crate::config::{Settings, Theme};
use wry::{WebView, WebViewBuilder};

/// Tüm webview'lere (arayüz dahil) aynı ayarlar uygulanmalı: WebView2 aynı veri
/// klasörünü paylaşan webview'lerin aynı tarayıcı argümanlarına sahip olmasını şart koşar.
#[allow(unused_variables, unused_mut)]
pub fn configure_builder<'a>(
    mut builder: WebViewBuilder<'a>,
    settings: &Settings,
) -> WebViewBuilder<'a> {
    #[cfg(windows)]
    {
        use wry::WebViewBuilderExtWindows;
        builder = builder
            .with_additional_browser_args(windows_browser_args(settings))
            .with_theme(wry_theme(settings.theme));
    }
    builder
}

/// Pencerenin temasını değiştirir. macOS ve Linux'ta webview'ler (ve sitelerin
/// `prefers-color-scheme` sorgusu) pencereyi izler.
pub fn set_window_theme(window: &tao::window::Window, theme: Theme) {
    window.set_theme(match theme {
        Theme::System => None,
        Theme::Light => Some(tao::window::Theme::Light),
        Theme::Dark => Some(tao::window::Theme::Dark),
    });
}

/// Windows'ta WebView2 pencereyi izlemez; temayı her webview'e ayrıca söylemek gerekir.
#[allow(unused_variables)]
pub fn set_view_theme(view: &WebView, theme: Theme) {
    #[cfg(windows)]
    {
        use wry::WebViewExtWindows;
        let _ = view.set_theme(wry_theme(theme));
    }
}

/// Şifre kaydetmeyi motorun kendisi yapabiliyor mu?
pub const CAN_SAVE_PASSWORDS: bool = cfg!(windows);

/// WebView2'nin "şifre kaydedilsin mi?" sorusunu ve otomatik doldurmasını açar/kapatır.
/// Şifreleri WebView2, Windows hesabına bağlı şifreleme ile saklar; Hafif onları görmez.
#[allow(unused_variables)]
pub fn set_password_saving(view: &WebView, on: bool) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
        use windows_core::Interface;
        use wry::WebViewExtWindows;
        let result = unsafe {
            view.webview()
                .Settings()
                .and_then(|s| s.cast::<ICoreWebView2Settings4>())
                .and_then(|s| s.SetIsPasswordAutosaveEnabled(on))
        };
        if let Err(err) = result {
            eprintln!("hafif: şifre kaydetme ayarlanamadı: {err}");
        }
    }
}

/// Çerezleri, site verilerini ve önbelleği siler; kayıtlı şifrelere dokunmaz.
pub fn clear_site_data(view: &WebView) -> Result<(), String> {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE,
            COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
        };
        clear_browsing_data(
            view,
            COREWEBVIEW2_BROWSING_DATA_KINDS(
                COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0,
            ),
        )
    }
    #[cfg(not(windows))]
    view.clear_all_browsing_data().map_err(|e| e.to_string())
}

/// Kayıtlı bütün şifreleri siler.
#[allow(unused_variables)]
pub fn clear_passwords(view: &WebView) -> Result<(), String> {
    #[cfg(windows)]
    return clear_browsing_data(
        view,
        webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE,
    );
    #[cfg(not(windows))]
    Err("bu sistemde desteklenmiyor".into())
}

#[cfg(windows)]
fn clear_browsing_data(
    view: &WebView,
    kinds: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_BROWSING_DATA_KINDS,
) -> Result<(), String> {
    use webview2_com::ClearBrowsingDataCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_13, ICoreWebView2Profile2};
    use windows_core::Interface;
    use wry::WebViewExtWindows;
    unsafe {
        view.webview()
            .cast::<ICoreWebView2_13>()
            .and_then(|w| w.Profile())
            .and_then(|p| p.cast::<ICoreWebView2Profile2>())
            .and_then(|p| {
                p.ClearBrowsingData(
                    kinds,
                    &ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(()))),
                )
            })
            .map_err(|e| e.message())
    }
}

#[cfg(windows)]
fn wry_theme(theme: Theme) -> wry::Theme {
    match theme {
        Theme::System => wry::Theme::Auto,
        Theme::Light => wry::Theme::Light,
        Theme::Dark => wry::Theme::Dark,
    }
}

#[cfg(any(windows, test))]
fn windows_browser_args(settings: &Settings) -> String {
    // wry'nin varsayılanı; argüman verince kendimiz eklemeliyiz.
    let mut args = vec!["--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"];
    if !settings.hardware_acceleration {
        args.push("--disable-gpu");
        args.push("--disable-gpu-compositing");
    }
    if settings.low_memory_mode {
        args.push("--process-per-site");
    }
    args.join(" ")
}

/// Webview oluşturulduktan hemen sonra çağrılır.
#[allow(unused_variables)]
pub fn tune_webview(webview: &WebView, settings: &Settings) {
    // Yakınlaştırmayı Hafif yönetir (site başına saklanır); WebView2'nin kendi
    // Ctrl+artı/eksi ve Ctrl+tekerlek yakınlaştırması kapatılır.
    #[cfg(windows)]
    {
        use wry::WebViewExtWindows;
        unsafe {
            if let Ok(web_settings) = webview.webview().Settings() {
                let _ = web_settings.SetIsZoomControlEnabled(false);
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
        use wry::WebViewExtUnix;
        if let Some(web_settings) = WebViewExt::settings(&webview.webview()) {
            if !settings.hardware_acceleration {
                web_settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
            }
            if settings.low_memory_mode {
                web_settings.set_enable_page_cache(false);
            }
        }
    }
}

/// Sekme arka plana geçince `true`, öne gelince `false` ile çağrılır.
/// Windows'ta WebView2'ye belleği azaltmasını söyler; diğer sistemler
/// görünmeyen webview'leri zaten kendileri kısar.
#[allow(unused_variables)]
pub fn set_background(webview: &WebView, background: bool) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
        };
        use windows_core::Interface;
        use wry::WebViewExtWindows;

        let level = if background {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        // Eski WebView2 sürümlerinde bu arayüz yoktur; o zaman sessizce geçilir.
        if let Ok(webview19) = webview.webview().cast::<ICoreWebView2_19>() {
            unsafe {
                let _ = webview19.SetMemoryUsageTargetLevel(level);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_args_follow_settings() {
        let lean = Settings {
            hardware_acceleration: false,
            low_memory_mode: true,
            ..Settings::default()
        };
        let args = windows_browser_args(&lean);
        assert!(args.starts_with("--disable-features=msWebOOUI"));
        assert!(args.contains("--disable-gpu"));
        assert!(args.contains("--process-per-site"));

        let full = Settings {
            hardware_acceleration: true,
            low_memory_mode: false,
            ..Settings::default()
        };
        assert!(!windows_browser_args(&full).contains("--disable-gpu"));
        assert!(!windows_browser_args(&full).contains("--process-per-site"));
    }
}
