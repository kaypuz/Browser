//! Reklam ve takipçi engelleme: hangi alan adları engellenir, liste nereden gelir.
//!
//! Liste EasyList / EasyPrivacy projesinden (GPLv3 / CC BY-SA) çalışma anında indirilir
//! ve haftada bir güncellenir; tarayıcının içine gömülmez. İlk açılışta ya da internet
//! yokken aşağıdaki kısa yerleşik liste kullanılır.
//!
//! Engelleme "üçüncü taraf" kuralıyla yapılır: doubleclick.net'e giden istek başka bir
//! sitedeyken engellenir ama doğrudan doubleclick.net'i açarsan sayfa yüklenir.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SOURCES: &[&str] = &[
    "https://raw.githubusercontent.com/easylist/easylist/master/easylist/easylist_adservers.txt",
    "https://raw.githubusercontent.com/easylist/easylist/master/easyprivacy/easyprivacy_trackingservers.txt",
    "https://raw.githubusercontent.com/easylist/easylist/master/easyprivacy/easyprivacy_trackingservers_thirdparty.txt",
    "https://raw.githubusercontent.com/easylist/easylist/master/easyprivacy/easyprivacy_trackingservers_general.txt",
];

pub const UPDATE_EVERY: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// İndirilen liste bundan kısaysa bozuk sayılır ve eskisi korunur.
const MIN_DOWNLOADED_DOMAINS: usize = 1_000;
const MAX_LIST_BYTES: u64 = 16 * 1024 * 1024;

/// İlk açılış ve çevrimdışı durum için büyük reklam/takip ağları.
pub const BUILTIN: &[&str] = &[
    "2mdn.net",
    "33across.com",
    "adcolony.com",
    "adform.net",
    "adnxs.com",
    "adroll.com",
    "adsafeprotected.com",
    "adservice.google.com",
    "adsrvr.org",
    "advertising.com",
    "amazon-adsystem.com",
    "applovin.com",
    "bidswitch.net",
    "bluekai.com",
    "casalemedia.com",
    "chartbeat.com",
    "contextweb.com",
    "criteo.com",
    "criteo.net",
    "demdex.net",
    "doubleclick.net",
    "doubleverify.com",
    "everesttech.net",
    "exelator.com",
    "google-analytics.com",
    "googleadservices.com",
    "googlesyndication.com",
    "googletagmanager.com",
    "googletagservices.com",
    "hotjar.com",
    "indexww.com",
    "krxd.net",
    "lijit.com",
    "mathtag.com",
    "media.net",
    "moatads.com",
    "mookie1.com",
    "openx.net",
    "outbrain.com",
    "popads.net",
    "propellerads.com",
    "pubmatic.com",
    "quantserve.com",
    "rlcdn.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "sharethrough.com",
    "smartadserver.com",
    "spotxchange.com",
    "taboola.com",
    "tapad.com",
    "teads.tv",
    "tradedoubler.com",
    "yieldmo.com",
    "zedo.com",
];

/// Engellenecek alan adları kümesi. Windows istek istek buna bakar; Linux ve macOS
/// aynı listeden derlenmiş WebKit kurallarını kullanır.
#[derive(Debug, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Blocklist {
    domains: HashSet<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Blocklist {
    pub fn new(domains: impl IntoIterator<Item = String>) -> Self {
        Self {
            domains: domains.into_iter().collect(),
        }
    }

    /// `page_url` sayfasındayken `request_url` isteği engellenmeli mi?
    pub fn blocks(&self, request_url: &str, page_url: &str) -> bool {
        let Some(request_host) = host_of(request_url) else {
            return false;
        };
        let Some(domain) = self.matching_domain(&request_host) else {
            return false;
        };
        // Reklam şirketinin kendi sitesindeyken onun istekleri birinci taraftır.
        match host_of(page_url) {
            Some(page) => !is_within(&page, domain),
            None => true,
        }
    }

    /// "a.b.ads.com" için sırayla "a.b.ads.com", "b.ads.com", "ads.com", "com" denenir.
    fn matching_domain<'a>(&self, host: &'a str) -> Option<&'a str> {
        let mut candidate = host;
        loop {
            if self.domains.contains(candidate) {
                return Some(candidate);
            }
            candidate = &candidate[candidate.find('.')? + 1..];
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn is_within(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// "https://kullanici@Ads.Example.com:8080/yol" → "ads.example.com"
#[cfg_attr(not(windows), allow(dead_code))]
pub fn host_of(url: &str) -> Option<String> {
    let rest = &url[url.find("://")? + 3..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host.starts_with('[') {
        host // IPv6, port ayrıştırılmaz
    } else {
        host.split(':').next().unwrap_or(host)
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// EasyList biçimindeki listeden sadece "||alanadi.com^" kurallarını çıkarır.
/// Yol, joker ya da başka seçenek içeren kurallar atlanır.
pub fn parse_list(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let rule = line.trim().strip_prefix("||")?;
            let (domain, tail) = rule.split_once('^')?;
            if !(tail.is_empty() || tail == "$third-party") {
                return None;
            }
            let domain = domain.to_ascii_lowercase();
            let valid = domain.contains('.')
                && !domain.starts_with(['.', '-'])
                && !domain.ends_with('.')
                && domain
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
            valid.then_some(domain)
        })
        .collect()
}

#[cfg_attr(windows, allow(dead_code))]
#[derive(Serialize)]
struct ContentRule {
    trigger: Trigger,
    action: Action,
}

#[cfg_attr(windows, allow(dead_code))]
#[derive(Serialize)]
struct Trigger {
    #[serde(rename = "url-filter")]
    url_filter: String,
    #[serde(rename = "load-type")]
    load_type: [&'static str; 1],
}

#[cfg_attr(windows, allow(dead_code))]
#[derive(Serialize)]
struct Action {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[cfg_attr(windows, allow(dead_code))]
/// WebKit'in (Linux ve macOS) içerik engelleme kuralları biçimi.
pub fn content_rules_json<'a>(domains: impl IntoIterator<Item = &'a str>) -> String {
    let rules: Vec<ContentRule> = domains
        .into_iter()
        .map(|domain| ContentRule {
            trigger: Trigger {
                url_filter: format!("^[^:]+://+([^:/]+\\.)?{}[:/]", domain.replace('.', "\\.")),
                load_type: ["third-party"],
            },
            action: Action { kind: "block" },
        })
        .collect();
    serde_json::to_string(&rules).unwrap_or_else(|_| "[]".to_string())
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct ListInfo {
    /// Son başarılı indirmenin zamanı (Unix saniyesi). 0 = hiç indirilmedi.
    pub updated: u64,
    pub count: usize,
}

impl ListInfo {
    pub fn is_stale(&self, now: SystemTime) -> bool {
        let updated = UNIX_EPOCH + Duration::from_secs(self.updated);
        now.duration_since(updated)
            .map_or(true, |age| age >= UPDATE_EVERY)
    }

    #[cfg_attr(windows, allow(dead_code))]
    /// WebKit'in derlenmiş kural önbelleği için sürüm adı.
    pub fn rules_id(&self) -> String {
        format!("hafif-reklam-{}-{}", self.updated, self.count)
    }
}

/// İndirilen listelerin diskteki yeri.
pub struct ListStore {
    dir: PathBuf,
}

impl ListStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// WebKit'in derlenmiş kurallarını sakladığı klasör.
    pub fn compiled_dir(&self) -> PathBuf {
        self.dir.join("derlenmis")
    }

    /// Kayıtlı listeyi okur; yoksa yerleşik listeyi döner.
    pub fn load(&self) -> (Vec<String>, ListInfo) {
        let info: ListInfo = crate::config::load(&self.dir.join("liste.json"));
        let domains: Vec<String> = fs::read_to_string(self.dir.join("alan-adlari.txt"))
            .map(|text| {
                text.lines()
                    .map(str::to_string)
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if domains.is_empty() {
            let builtin = builtin_domains();
            let info = ListInfo {
                updated: 0,
                count: builtin.len(),
            };
            return (builtin, info);
        }
        (domains, info)
    }

    pub fn save(&self, domains: &[String], info: &ListInfo) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("alan-adlari.txt.tmp");
        fs::write(&tmp, domains.join("\n"))?;
        fs::rename(&tmp, self.dir.join("alan-adlari.txt"))?;
        crate::config::save(&self.dir.join("liste.json"), info)
    }
}

pub fn builtin_domains() -> Vec<String> {
    BUILTIN.iter().map(|d| d.to_string()).collect()
}

/// Tüm kaynakları indirir, yerleşik listeyle birleştirir. Ağ işi yapar: ana iş
/// parçacığında çağrılmamalı.
pub fn download() -> Result<(Vec<String>, ListInfo), String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    let agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("Hafif-Tarayici")
        .build()
        .new_agent();

    let mut domains = builtin_domains();
    for url in SOURCES {
        let response = agent.get(*url).call().map_err(|e| format!("{url}: {e}"))?;
        let mut text = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_LIST_BYTES)
            .read_to_string(&mut text)
            .map_err(|e| format!("{url}: {e}"))?;
        domains.extend(parse_list(&text));
    }
    domains.sort();
    domains.dedup();
    if domains.len() < MIN_DOWNLOADED_DOMAINS {
        return Err(format!(
            "liste beklenenden kısa ({} alan adı)",
            domains.len()
        ));
    }
    let updated = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let info = ListInfo {
        updated,
        count: domains.len(),
    };
    Ok((domains, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Blocklist {
        Blocklist::new(["doubleclick.net".to_string(), "ads.example.com".to_string()])
    }

    #[test]
    fn blocks_third_party_requests_to_listed_domains_and_subdomains() {
        let l = list();
        let page = "https://haber.com.tr/makale";
        assert!(l.blocks("https://doubleclick.net/x.js", page));
        assert!(l.blocks("https://stats.g.DoubleClick.net:443/pixel?a=1", page));
        assert!(l.blocks("https://ads.example.com/banner.png", page));
        assert!(!l.blocks("https://example.com/logo.png", page));
        assert!(!l.blocks("https://notdoubleclick.net/x.js", page));
    }

    #[test]
    fn first_party_requests_are_allowed() {
        let l = list();
        assert!(!l.blocks(
            "https://doubleclick.net/x.js",
            "https://www.doubleclick.net/"
        ));
        assert!(!l.blocks("https://ads.example.com/a", "https://ads.example.com/"));
        // example.com, ads.example.com'un ana sitesi değil, alt alanı da değil.
        assert!(l.blocks("https://ads.example.com/a", "https://example.com/"));
    }

    #[test]
    fn host_parsing() {
        assert_eq!(
            host_of("https://u:p@Ads.Example.com:8080/a?b#c").unwrap(),
            "ads.example.com"
        );
        assert_eq!(host_of("http://example.com.").unwrap(), "example.com");
        assert_eq!(host_of("about:blank"), None);
        assert_eq!(host_of("data:text/html,x"), None);
    }

    #[test]
    fn parses_only_plain_domain_rules() {
        let text = "! yorum\n[Adblock Plus 2.0]\n||ads.com^\n||Track.Net^$third-party\n\
                    ||bet365.com/*?affiliate=$document\n||popup.org^$document\n||get-me-wow.\n\
                    ||mkto-*.com^$third-party\n@@||izinli.com^\n||-kotu.com^\n";
        assert_eq!(parse_list(text), vec!["ads.com", "track.net"]);
    }

    #[test]
    fn content_rules_escape_dots_and_are_third_party() {
        let json = content_rules_json(["ads.example.com"]);
        let rules: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            rules[0]["trigger"]["url-filter"],
            "^[^:]+://+([^:/]+\\.)?ads\\.example\\.com[:/]"
        );
        assert_eq!(rules[0]["trigger"]["load-type"][0], "third-party");
        assert_eq!(rules[0]["action"]["type"], "block");
    }

    #[test]
    fn staleness() {
        let now = SystemTime::now();
        let secs = now.duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert!(
            ListInfo {
                updated: 0,
                count: 1
            }
            .is_stale(now)
        );
        assert!(
            !ListInfo {
                updated: secs - 3600,
                count: 1
            }
            .is_stale(now)
        );
        assert!(
            ListInfo {
                updated: secs - 8 * 24 * 3600,
                count: 1
            }
            .is_stale(now)
        );
    }

    #[test]
    fn store_falls_back_to_builtin_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("hafif-adblock-{}", std::process::id()));
        let store = ListStore::new(dir.clone());
        let (domains, info) = store.load();
        assert_eq!(domains.len(), BUILTIN.len());
        assert_eq!(info.updated, 0);

        let saved = vec!["a.com".to_string(), "b.net".to_string()];
        let saved_info = ListInfo {
            updated: 42,
            count: 2,
        };
        store.save(&saved, &saved_info).unwrap();
        assert_eq!(store.load(), (saved, saved_info));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn builtin_list_is_valid_and_sorted() {
        let parsed = parse_list(
            &BUILTIN
                .iter()
                .map(|d| format!("||{d}^\n"))
                .collect::<String>(),
        );
        assert_eq!(parsed.len(), BUILTIN.len());
        assert!(BUILTIN.windows(2).all(|w| w[0] < w[1]));
    }

    /// İnternet ister: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn downloads_real_lists() {
        let (domains, info) = download().expect("indirme");
        assert!(domains.len() > 10_000, "{} alan adı", domains.len());
        assert_eq!(info.count, domains.len());
        assert!(domains.iter().any(|d| d == "doubleclick.net"));
    }
}
