//! Güvenlik ve gizlilik: "her zaman HTTPS" kuralı site izinleri, site verilerini silme.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use wry::{PermissionKind, PermissionResponse};

/// Bir izin için ne yapılacağı.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Motorun kendi davranışı: Windows ve macOS'ta site sorar; Linux'ta reddedilir.
    #[default]
    Ask,
    Allow,
    Block,
}

/// Sitelerin isteyebileceği izinler; tüm siteler için geçerli.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SitePermissions {
    pub camera: Permission,
    pub microphone: Permission,
    pub location: Permission,
    pub notifications: Permission,
    pub screen: Permission,
}

impl SitePermissions {
    pub fn response(&self, kind: PermissionKind) -> PermissionResponse {
        let rule = match kind {
            PermissionKind::Camera => self.camera,
            PermissionKind::Microphone => self.microphone,
            PermissionKind::Geolocation => self.location,
            PermissionKind::Notifications => self.notifications,
            PermissionKind::DisplayCapture => self.screen,
            _ => Permission::Ask,
        };
        match rule {
            Permission::Ask => PermissionResponse::Default,
            Permission::Allow => PermissionResponse::Allow,
            Permission::Block => PermissionResponse::Deny,
        }
    }
}

/// "Her zaman HTTPS" açıkken: `http://` adresinin `https://` karşılığı.
/// Yerel ağ adresleri (localhost, IP adresleri, `.local` vb.) çevrilmez; onların sertifikası olmaz.
pub fn https_upgrade(url: &str) -> Option<String> {
    let rest = url
        .get(..7)
        .filter(|scheme| scheme.eq_ignore_ascii_case("http://"))
        .map(|_| &url[7..])?;
    let host = host_of(rest);
    if host.is_empty() || is_local(host) {
        return None;
    }
    Some(format!("https://{rest}"))
}

/// Adresin sunucu adı (kullanıcı adı ve kapı numarası olmadan, küçük harfle).
pub fn http_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r)?;
    Some(host_of(rest).to_ascii_lowercase())
}

fn host_of(rest: &str) -> &str {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if authority.starts_with('[') {
        return authority; // IPv6
    }
    authority.split(':').next().unwrap_or("")
}

fn is_local(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host.starts_with('[')
        || !host.contains('.')
        || host.parse::<std::net::Ipv4Addr>().is_ok()
        || [
            ".localhost",
            ".local",
            ".lan",
            ".internal",
            ".home.arpa",
            ".test",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix))
}

/// Aynı site bu kadar çevrilip yine http'ye dönerse https sunmuyor demektir.
const MAX_UPGRADES: u32 = 3;
const UPGRADE_WINDOW: Duration = Duration::from_secs(15);

/// "Her zaman HTTPS" kararı. Sekmelerin gezinti işleyicileri de buna sorduğu için
/// (istek gönderilmeden önce) paylaşılır.
#[derive(Debug, Default)]
pub struct HttpsGuard {
    pub enabled: bool,
    /// http ile açılmasına izin verilen siteler (bu oturum için).
    allowed: HashSet<String>,
    /// Sekmede en son çevrilen site: adı, zamanı, kaç kez.
    tried: HashMap<u64, (String, Instant, u32)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum HttpsDecision {
    Pass,
    /// Bunun yerine bu adres açılmalı.
    Upgrade(String),
    /// Site hep http'ye geri döndü; http ile açılmasına izin verildi.
    FellBack(String),
}

impl HttpsGuard {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn allow(&mut self, host: String) {
        self.allowed.insert(host);
    }

    /// Hafif'in kendisinin açacağı adres: gerekiyorsa baştan https.
    pub fn secure(&self, url: &str) -> Option<String> {
        let host = http_host(url)?;
        (self.enabled && !self.allowed.contains(&host))
            .then(|| https_upgrade(url))
            .flatten()
    }

    /// Sayfanın gitmek istediği adres (bağlantı, yönlendirme) için karar.
    pub fn decide(&mut self, tab: u64, url: &str, now: Instant) -> HttpsDecision {
        let (Some(secure), Some(host)) = (self.secure(url), http_host(url)) else {
            return HttpsDecision::Pass;
        };
        let times = self
            .tried
            .get(&tab)
            .filter(|(h, at, _)| *h == host && now.duration_since(*at) < UPGRADE_WINDOW)
            .map_or(0, |(_, _, n)| *n);
        if times >= MAX_UPGRADES {
            self.tried.remove(&tab);
            self.allowed.insert(host.clone());
            return HttpsDecision::FellBack(host);
        }
        self.tried.insert(tab, (host, now, times + 1));
        HttpsDecision::Upgrade(secure)
    }

    /// Sekme https bir sayfayı açtı ya da kapandı: döngü sayacına gerek kalmadı.
    pub fn settled(&mut self, tab: u64) {
        self.tried.remove(&tab);
    }
}

/// Çerezleri ve site verilerini diskten siler (hiçbir sayfa açılmadan önce çağrılır).
/// WebView2'nin kayıtlı şifreleri ve onların anahtarı (`Local State`) yerinde kalır.
pub fn wipe_site_data(dir: &Path) -> io::Result<()> {
    wipe(dir, &|path: &str| {
        path == "EBWebView/Local State" || path.starts_with("EBWebView/Default/Login Data")
    })
}

fn wipe(dir: &Path, keep: &dyn Fn(&str) -> bool) -> io::Result<()> {
    fn walk(dir: &Path, prefix: &str, keep: &dyn Fn(&str) -> bool) -> io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let relative = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let path = entry.path();
            // Korunacak dosyalar sadece bu iki klasörün içinde olabilir.
            if matches!(relative.as_str(), "EBWebView" | "EBWebView/Default") {
                walk(&path, &format!("{relative}/"), keep)?;
            } else if keep(&relative) {
                continue;
            } else if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
        }
        Ok(())
    }
    if dir.exists() {
        walk(dir, "", keep)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_guard_upgrades_before_the_request_and_falls_back() {
        let now = Instant::now();
        let url = "http://a.example/x";
        let up = || HttpsDecision::Upgrade("https://a.example/x".into());
        assert_eq!(
            HttpsGuard::new(false).decide(1, url, now),
            HttpsDecision::Pass
        );
        let mut g = HttpsGuard::new(true);
        assert_eq!(g.secure(url).as_deref(), Some("https://a.example/x"));
        assert_eq!(g.decide(1, "https://a.example/", now), HttpsDecision::Pass);
        // Çift tıklama http'ye düşürmez; site ısrarla geri dönerse düşer.
        for _ in 0..MAX_UPGRADES {
            assert_eq!(g.decide(1, url, now), up());
        }
        assert_eq!(g.decide(2, url, now), up());
        assert_eq!(
            g.decide(1, url, now),
            HttpsDecision::FellBack("a.example".into())
        );
        assert_eq!(g.decide(1, url, now), HttpsDecision::Pass);
        assert_eq!(g.secure(url), None);
        // Süre dolunca ya da sayfa açılınca sayaç sıfırlanır.
        let other = "http://b.example/";
        for i in 0..10 {
            let later = now + UPGRADE_WINDOW * i;
            assert!(matches!(
                g.decide(1, other, later),
                HttpsDecision::Upgrade(_)
            ));
        }
        for _ in 0..10 {
            assert!(matches!(g.decide(3, other, now), HttpsDecision::Upgrade(_)));
            g.settled(3);
        }
        // Adres çubuğuna açıkça yazılan http.
        g.allow("c.example".into());
        assert_eq!(g.decide(1, "http://c.example/", now), HttpsDecision::Pass);
    }

    #[test]
    fn wiping_site_data_keeps_only_passwords() {
        let dir = std::env::temp_dir().join(format!("hafif-sil-{}", std::process::id()));
        let files = [
            "cookies.sqlite",
            "EBWebView/Local State",
            "EBWebView/BrowserMetrics/x",
            "EBWebView/Default/Login Data",
            "EBWebView/Default/Login Data-journal",
            "EBWebView/Default/Preferences",
            "EBWebView/Default/Network/Cookies",
            "EBWebView/Default/Cache/Login Data",
        ];
        for f in files {
            let path = dir.join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        wipe_site_data(&dir).unwrap();
        let left: Vec<_> = files.iter().filter(|f| dir.join(f).exists()).collect();
        assert_eq!(left, [&files[1], &files[3], &files[4]]);
        std::fs::remove_dir_all(&dir).unwrap();
        wipe_site_data(&dir).unwrap(); // klasör yoksa sorun değil
    }

    #[test]
    fn upgrades_only_public_http_sites() {
        assert_eq!(
            https_upgrade("http://example.com/a?b=1").as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(
            https_upgrade("HTTP://Example.com:8080/").as_deref(),
            Some("https://Example.com:8080/")
        );
        assert!(https_upgrade("https://example.com/").is_none());
        assert!(https_upgrade("http://localhost:3000/").is_none());
        assert!(https_upgrade("http://192.168.1.1/").is_none());
        assert!(https_upgrade("http://[::1]:8080/").is_none());
        assert!(https_upgrade("http://router/").is_none());
        assert!(https_upgrade("http://yazici.local/").is_none());
        assert!(https_upgrade("file:///tmp/a.html").is_none());
        assert_eq!(
            http_host("http://kim@Site.com:81/x").as_deref(),
            Some("site.com")
        );
    }

    #[test]
    fn permission_rules_map_to_engine_answers() {
        let p = SitePermissions {
            camera: Permission::Allow,
            microphone: Permission::Block,
            ..SitePermissions::default()
        };
        assert_eq!(
            p.response(PermissionKind::Camera),
            PermissionResponse::Allow
        );
        assert_eq!(
            p.response(PermissionKind::Microphone),
            PermissionResponse::Deny
        );
        assert_eq!(
            p.response(PermissionKind::Geolocation),
            PermissionResponse::Default
        );
        assert_eq!(
            p.response(PermissionKind::Other),
            PermissionResponse::Default
        );
    }
}
