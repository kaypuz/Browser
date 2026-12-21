//! Güvenlik ve gizlilik: "her zaman HTTPS" kuralı ve site izinleri.

use serde::{Deserialize, Serialize};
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

#[cfg(test)]
mod tests {
    use super::*;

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
