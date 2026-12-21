//! Güncelleme bildirimi: günde bir kez GitHub'daki son sürüme bakar.
//! Hiçbir şey indirmez ya da kurmaz; yeni sürüm varsa sadece haber verir.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::Duration;

const LATEST_API: &str = "https://api.github.com/repos/kaypuz/Browser/releases/latest";
/// "İndir" düğmesinin açtığı sayfa.
pub const RELEASES_PAGE: &str = "https://github.com/kaypuz/Browser/releases/latest";
/// İki denetim arasındaki süre (saniye).
pub const CHECK_EVERY: u64 = 24 * 60 * 60;
/// Denetim başarısız olursa bu kadar sonra yeniden denenir (saniye).
pub const RETRY_AFTER: u64 = 60 * 60;

/// `update.json`: son denetim ve kullanıcının "daha sonra" dediği sürüm.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// Son denetim, Unix saniyesi.
    pub last_check: u64,
    /// Bulunan en son sürüm (ör. "0.6.0").
    pub latest: String,
    /// Bildirimi kapatılan sürüm; bir sonraki sürüme kadar tekrar gösterilmez.
    pub dismissed: String,
}

impl UpdateState {
    /// Gösterilecek yeni sürüm varsa onu verir.
    pub fn available(&self, current: &str) -> Option<&str> {
        (is_newer(&self.latest, current) && self.dismissed != self.latest)
            .then_some(self.latest.as_str())
    }

    pub fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.last_check) >= CHECK_EVERY
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// GitHub'dan son yayınlanan sürümü sorar ("v0.6.0" → "0.6.0").
/// Ağ işi yapar: ana iş parçacığında çağrılmamalı.
pub fn fetch_latest() -> Result<String, String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent(concat!("Hafif-Tarayici/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let response = agent
        .get(LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    let mut text = String::new();
    response
        .into_body()
        .into_reader()
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let release: Release = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if release.draft || release.prerelease {
        return Err("son sürüm henüz taslak".into());
    }
    let version = release.tag_name.trim_start_matches(['v', 'V']).to_string();
    parse(&version).ok_or_else(|| format!("anlaşılmayan sürüm: {}", release.tag_name))?;
    Ok(version)
}

/// "1.2.3" → (1, 2, 3). Sonundaki "-beta" gibi ekler yok sayılır.
fn parse(version: &str) -> Option<(u32, u32, u32)> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next().unwrap_or(Some(0))?;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.6.0", "0.5.0"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(!is_newer("0.5.0", "0.5.0"));
        assert!(!is_newer("0.4.9", "0.5.0"));
        assert!(!is_newer("", "0.5.0"));
        assert!(!is_newer("abc", "0.5.0"));

        let mut s = UpdateState {
            latest: "0.7.0".into(),
            ..UpdateState::default()
        };
        assert_eq!(s.available("0.6.0"), Some("0.7.0"));
        s.dismissed = "0.7.0".into();
        assert_eq!(s.available("0.6.0"), None);
        assert!(s.due(CHECK_EVERY));
        s.last_check = 10;
        assert!(!s.due(20));
    }
}
