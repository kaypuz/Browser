//! Güncelleme bildirimi: açılışta ve birkaç saatte bir GitHub'daki son sürüme bakar.
//! Hiçbir şey indirmez ya da kurmaz; yeni sürüm varsa sadece haber verir.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::Duration;

const LATEST_API: &str = "https://api.github.com/repos/kaypuz/Browser/releases/latest";
/// "İndir" düğmesinin açtığı sayfa.
pub const RELEASES_PAGE: &str = "https://github.com/kaypuz/Browser/releases/latest";
/// Hafif açıkken iki denetim arasındaki süre (saniye).
pub const CHECK_EVERY: u64 = 3 * 60 * 60;
/// Açılışta ve Ayarlar açılınca: son denetim bundan eskiyse yeniden bakılır.
pub const FRESH_FOR: u64 = 10 * 60;
/// Denetim başarısız olursa bu kadar sonra yeniden denenir.
const RETRY_AFTER: u64 = 10 * 60;
/// "Daha sonra" bildirimi bu kadar susturur.
const SNOOZE_FOR: u64 = 24 * 60 * 60;

/// `update.json`: son denetim ve kullanıcının "daha sonra" dediği sürüm.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    /// Son başarılı denetim, Unix saniyesi.
    pub last_check: u64,
    /// Bulunan en son sürüm (ör. "0.6.0").
    pub latest: String,
    /// "Daha sonra" denen sürüm ve zamanı; bir gün sonra yeniden hatırlatılır.
    pub dismissed: String,
    pub dismissed_at: u64,
    /// Son denetim başarısız olduysa zamanı, yoksa 0. Diske yazılmaz.
    #[serde(skip)]
    pub failed_at: u64,
}

impl UpdateState {
    /// Gösterilecek yeni sürüm varsa onu verir.
    pub fn available(&self, current: &str, now: u64) -> Option<&str> {
        let snoozed =
            self.dismissed == self.latest && now.saturating_sub(self.dismissed_at) < SNOOZE_FOR;
        (is_newer(&self.latest, current) && !snoozed).then_some(self.latest.as_str())
    }

    /// Son denetimin üzerinden `every` saniye geçti mi? Az önce başarısız olduysa beklenir.
    pub fn due(&self, now: u64, every: u64) -> bool {
        now.saturating_sub(self.last_check) >= every
            && now.saturating_sub(self.failed_at) >= RETRY_AFTER
    }

    pub fn snooze(&mut self, now: u64) {
        self.dismissed = self.latest.clone();
        self.dismissed_at = now;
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
        let now = 1_000_000;
        assert_eq!(s.available("0.6.0", now), Some("0.7.0"));
        assert_eq!(s.available("0.7.0", now), None);
        // "Daha sonra" bir gün susturur, sonsuza kadar değil; yeni sürümü hiç susturmaz.
        s.snooze(now);
        assert_eq!(s.available("0.6.0", now + 60), None);
        assert_eq!(s.available("0.6.0", now + SNOOZE_FOR), Some("0.7.0"));
        s.latest = "0.8.0".into();
        assert_eq!(s.available("0.6.0", now + 60), Some("0.8.0"));
    }

    #[test]
    fn old_versions_permanent_dismissal_ends() {
        let s: UpdateState =
            serde_json::from_str(r#"{"last_check":5,"latest":"0.7.1","dismissed":"0.7.1"}"#)
                .unwrap();
        assert_eq!(s.available("0.6.0", 1_000_000), Some("0.7.1"));
    }

    #[test]
    fn checks_again_when_stale_or_after_a_failure() {
        let now = 1_000_000;
        let mut s = UpdateState::default();
        assert!(s.due(now, CHECK_EVERY));
        s.failed_at = now;
        assert!(!s.due(now + 1, FRESH_FOR));
        assert!(s.due(now + RETRY_AFTER, CHECK_EVERY));
        s.failed_at = 0;
        s.last_check = now;
        assert!(!s.due(now + FRESH_FOR - 1, FRESH_FOR));
        assert!(s.due(now + FRESH_FOR, FRESH_FOR));
        assert!(!s.due(now + FRESH_FOR, CHECK_EVERY));
    }
}
