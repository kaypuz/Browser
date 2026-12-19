//! İşletim sistemine özel kaynak ayarları.
//!
//! - Windows (Edge WebView2): GPU'yu kapatma, site başına tek süreç,
//!   arka plandaki sekmelere "az bellek kullan" bildirimi.
//! - Linux (WebKitGTK): GPU hızlandırmasını kapatma, geri/ileri önbelleğini kapatma.
//! - macOS (WKWebView): sistem kendisi yönetir; ek ayar yok.

use crate::config::Settings;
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
        builder = builder.with_additional_browser_args(windows_browser_args(settings));
    }
    builder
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
