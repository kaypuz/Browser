//! Reklam ve takipçi filtreleri: listeler nereden gelir, nasıl derlenir, nasıl sorulur.
//!
//! Karar verme işi Brave tarayıcısının açık kaynak engelleme motoruna (`adblock`,
//! MPL-2.0) bırakılır. Motor uBlock Origin / Adblock Plus biçimindeki listelerin
//! tamamını anlar: alan adı kuralları, adres kalıpları (`/reklam/*`), istisnalar ve
//! sayfadaki reklam kutularını gizleyen kozmetik kurallar (`##.reklam-alani`).
//!
//! Listeler (EasyList, EasyPrivacy, AdGuard Türkçe; GPLv3 / CC BY-SA) çalışma anında
//! indirilir ve birkaç günde bir güncellenir; tarayıcının içine gömülmez. İlk açılışta
//! ya da internet yokken aşağıdaki kısa yerleşik liste kullanılır.
//!
//! - Windows: her istek motora sorulur.
//! - Linux ve macOS: ağ kuralları WebKit'in içerik engelleme biçimine çevrilir ve
//!   motorun içinde uygulanır (istek hiç başlamaz).
//! - Kozmetik kurallar her platformda sayfaya stil olarak eklenir.

use adblock::Engine;
use adblock::cosmetic_filter_cache::UrlSpecificResources;
use adblock::lists::{FilterSet, ParseOptions, RuleTypes};
use adblock::request::Request;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// (ad, adres). GitHub üzerinden indirilir.
pub const SOURCES: &[(&str, &str)] = &[
    (
        "EasyList",
        "https://raw.githubusercontent.com/easylist/easylist/gh-pages/easylist.txt",
    ),
    (
        "EasyPrivacy",
        "https://raw.githubusercontent.com/easylist/easylist/gh-pages/easyprivacy.txt",
    ),
    (
        "AdGuard Türkçe",
        "https://raw.githubusercontent.com/AdguardTeam/FiltersRegistry/master/platforms/extension/ublock/filters/13.txt",
    ),
];

/// Listeler bu kadar eskiyince yenisi indirilir (EasyList 4 günde bir yenilenmesini önerir).
pub const UPDATE_EVERY: Duration = Duration::from_secs(4 * 24 * 60 * 60);
/// İndirilenlerin toplamı bundan az kural içeriyorsa bozuk sayılır ve eskisi korunur.
const MIN_DOWNLOADED_RULES: usize = 20_000;
const MAX_LIST_BYTES: u64 = 16 * 1024 * 1024;
/// Bir sayfadan bir seferde kabul edilen en fazla sınıf/kimlik adı.
pub const MAX_COSMETIC_NAMES: usize = 4_000;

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

/// Yerleşik listenin filtre biçimi.
fn builtin_list() -> String {
    BUILTIN
        .iter()
        .map(|d| format!("||{d}^$third-party"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Derlenmiş motor. Ana iş parçacığında yaşar.
pub struct Filters {
    engine: Engine,
}

impl Filters {
    pub fn builtin() -> Self {
        Self {
            engine: build_engine(&[builtin_list()]),
        }
    }

    /// `Compiled::engine` baytlarından motoru geri kurar.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut engine = Engine::default();
        engine.deserialize(bytes).ok()?;
        Some(Self { engine })
    }

    /// `page_url` sayfasındayken `kind` türündeki `request_url` isteği engellenmeli mi?
    /// `kind`: "script", "image", "stylesheet", "xhr", "subdocument", "media", "font", ...
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn blocks(&self, request_url: &str, page_url: &str, kind: &str) -> bool {
        Request::new(request_url, page_url, kind, "GET")
            .map(|request| self.engine.check_network_request(&request).should_block())
            .unwrap_or(false)
    }

    /// Bu adres için gizlenecek öğeler (siteye özel kurallar) ve genel kurallara istisnalar.
    pub fn cosmetic(&self, page_url: &str) -> UrlSpecificResources {
        self.engine.url_cosmetic_resources(page_url)
    }

    /// Sayfada görülen sınıf ve kimlik adlarına uyan genel gizleme seçicileri.
    pub fn generic_selectors(
        &self,
        classes: &[String],
        ids: &[String],
        exceptions: &HashSet<String>,
    ) -> Vec<String> {
        self.engine
            .hidden_class_id_selectors(classes, ids, exceptions)
    }
}

/// Seçicileri tek tek kurala çevirir: biri geçersizse sadece o atlanır.
pub fn hide_css<'a>(selectors: impl IntoIterator<Item = &'a String>) -> String {
    let mut css = String::new();
    for selector in selectors {
        // Seçici stilin dışına taşamasın.
        if selector.contains(['{', '}', '<']) || selector.contains("/*") {
            continue;
        }
        css.push_str(selector);
        css.push_str("{display:none!important}\n");
    }
    css
}

fn build_engine(lists: &[String]) -> Engine {
    let mut set = FilterSet::new(false);
    for text in lists {
        set.add_filter_list(text.clone(), ParseOptions::default());
    }
    Engine::new_with_filter_set(set)
}

/// WebKit'in (Linux ve macOS) içerik engelleme kuralları. Sadece ağ kuralları çevrilir;
/// kozmetik kurallar sayfaya ayrıca eklenir.
#[cfg_attr(windows, allow(dead_code))]
pub fn content_rules_json(lists: &[String]) -> String {
    let mut set = FilterSet::new(true);
    for text in lists {
        set.add_filter_list(
            text.clone(),
            ParseOptions {
                rule_types: RuleTypes::NetworkOnly,
                ..ParseOptions::default()
            },
        );
    }
    let rules = set
        .into_content_blocking()
        .map(|(rules, _)| rules)
        .unwrap_or_default();
    // WebKit ASCII dışı karakter içeren kuralı derleyemez ve tüm listeyi reddeder.
    let rules: Vec<_> = rules
        .into_iter()
        .filter(|rule| serde_json::to_string(rule).is_ok_and(|json| json.is_ascii()))
        .collect();
    serde_json::to_string(&rules).unwrap_or_else(|_| "[]".to_string())
}

/// Yorum ve boş satır dışındaki satır sayısı (arayüzde gösterilir).
fn count_rules(text: &str) -> usize {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('['))
        .count()
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct ListInfo {
    /// Son başarılı indirmenin zamanı (Unix saniyesi). 0 = hiç indirilmedi.
    pub updated: u64,
    /// Kural sayısı.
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
        format!("hafif-reklam-2-{}-{}", self.updated, self.count)
    }
}

/// Arka planda hazırlanan, ana iş parçacığına gönderilen sonuç.
pub struct Compiled {
    /// `Engine::serialize` çıktısı.
    pub engine: Vec<u8>,
    /// WebKit kuralları (Windows'ta boş).
    pub content_rules: String,
    pub info: ListInfo,
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compiled")
            .field("engine_bytes", &self.engine.len())
            .field("info", &self.info)
            .finish()
    }
}

/// Listeleri motora ve (gerekiyorsa) WebKit kurallarına derler. Ağır iştir.
pub fn compile(lists: &[String], updated: u64) -> Compiled {
    let engine = build_engine(lists).serialize();
    let content_rules = if cfg!(windows) {
        String::new()
    } else {
        content_rules_json(lists)
    };
    Compiled {
        engine,
        content_rules,
        info: ListInfo {
            updated,
            count: lists.iter().map(|t| count_rules(t)).sum(),
        },
    }
}

/// İndirilen ve derlenen listelerin diskteki yeri.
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

    /// Kayıtlı motoru okur; yoksa ya da bozuksa (veya kütüphane sürümü değiştiyse)
    /// yerleşik listeyi döner.
    pub fn load(&self) -> (Filters, ListInfo) {
        let info: ListInfo = crate::config::load(&self.dir.join("liste.json"));
        let saved = fs::read(self.dir.join("motor.dat"))
            .ok()
            .and_then(|bytes| Filters::from_bytes(&bytes));
        match saved {
            Some(filters) if info.updated > 0 => (filters, info),
            _ => (
                Filters::builtin(),
                ListInfo {
                    updated: 0,
                    count: BUILTIN.len(),
                },
            ),
        }
    }

    /// Linux/macOS için WebKit kuralları: kaydedilmişse o, yoksa yerleşik liste.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn content_rules(&self, info: &ListInfo) -> String {
        if info.updated > 0
            && let Ok(json) = fs::read_to_string(self.dir.join("kurallar.json"))
        {
            return json;
        }
        content_rules_json(&[builtin_list()])
    }

    pub fn save(&self, compiled: &Compiled) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        write_atomic(&self.dir.join("motor.dat"), &compiled.engine)?;
        if !compiled.content_rules.is_empty() {
            write_atomic(
                &self.dir.join("kurallar.json"),
                compiled.content_rules.as_bytes(),
            )?;
        }
        // Eski sürümün (sadece alan adı) dosyası artık kullanılmıyor.
        let _ = fs::remove_file(self.dir.join("alan-adlari.txt"));
        crate::config::save(&self.dir.join("liste.json"), &compiled.info)
    }
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// Tüm listeleri indirir ve derler. Ağ ve işlemci işi yapar: ana iş parçacığında
/// çağrılmamalı.
pub fn download() -> Result<Compiled, String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    let agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(90)))
        .user_agent("Hafif-Tarayici")
        .build()
        .new_agent();

    let mut lists = vec![builtin_list()];
    for (name, url) in SOURCES {
        let response = agent.get(*url).call().map_err(|e| format!("{name}: {e}"))?;
        let mut text = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_LIST_BYTES)
            .read_to_string(&mut text)
            .map_err(|e| format!("{name}: {e}"))?;
        lists.push(text);
    }
    let total: usize = lists.iter().map(|t| count_rules(t)).sum();
    if total < MIN_DOWNLOADED_RULES {
        return Err(format!("listeler beklenenden kısa ({total} kural)"));
    }
    let updated = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok(compile(&lists, updated))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://haber.example/gundem";

    fn filters(list: &str) -> Filters {
        let compiled = compile(&[list.to_string()], 1);
        Filters::from_bytes(&compiled.engine).expect("motor geri yüklenebilmeli")
    }

    #[test]
    fn builtin_blocks_third_party_ad_servers() {
        let f = Filters::builtin();
        assert!(f.blocks(
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            PAGE,
            "script"
        ));
        assert!(!f.blocks("https://haber.example/app.js", PAGE, "script"));
        // Reklam şirketinin kendi sitesindeyken onun istekleri birinci taraftır.
        assert!(!f.blocks(
            "https://www.doubleclick.net/logo.png",
            "https://www.doubleclick.net/",
            "image"
        ));
    }

    #[test]
    fn path_patterns_and_exceptions_work() {
        let f = filters("/reklam/*\n@@||haber.example/reklam/izinli.js\n||ads.example^");
        assert!(f.blocks("https://cdn.other/reklam/banner.png", PAGE, "image"));
        assert!(!f.blocks("https://haber.example/reklam/izinli.js", PAGE, "script"));
        assert!(f.blocks("https://ads.example/x.js", PAGE, "script"));
        assert!(!f.blocks("https://cdn.other/haber.png", PAGE, "image"));
    }

    #[test]
    fn request_types_are_respected() {
        let f = filters("||cdn.example/kutu$subdocument");
        assert!(f.blocks("https://cdn.example/kutu", PAGE, "subdocument"));
        assert!(!f.blocks("https://cdn.example/kutu", PAGE, "image"));
    }

    #[test]
    fn cosmetic_rules_for_site_and_generic() {
        let f = filters("haber.example##.yan-reklam\n##.reklam-alani\n##div[data-ad]");
        let site = f.cosmetic(PAGE);
        assert!(site.hide_selectors.contains(".yan-reklam"));
        assert!(!site.generichide);
        let other = f.cosmetic("https://baska.example/");
        assert!(!other.hide_selectors.contains(".yan-reklam"));
        let generic = f.generic_selectors(
            &["reklam-alani".to_string(), "icerik".to_string()],
            &[],
            &site.exceptions,
        );
        assert_eq!(generic, vec![".reklam-alani".to_string()]);
    }

    #[test]
    fn hide_css_skips_selectors_that_escape() {
        let sels = [".a".to_string(), "x{}body".to_string(), "#b".to_string()];
        let css = hide_css(&sels);
        assert_eq!(
            css,
            ".a{display:none!important}\n#b{display:none!important}\n"
        );
    }

    #[test]
    fn content_rules_are_webkit_json() {
        let json = content_rules_json(&["||ads.example^$third-party\n##.kutu".to_string()]);
        let rules: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
        assert!(rules.iter().any(|r| r["action"]["type"] == "block"
            && r["trigger"]["url-filter"].as_str().unwrap().contains("ads")));
        // Kozmetik kurallar WebKit'e verilmez.
        assert!(
            rules
                .iter()
                .all(|r| r["action"]["type"] != "css-display-none")
        );
    }

    #[test]
    fn corrupt_engine_bytes_are_rejected() {
        assert!(Filters::from_bytes(b"bozuk").is_none());
    }

    #[test]
    fn stale_after_update_period() {
        let now = SystemTime::now();
        assert!(ListInfo::default().is_stale(now));
        let fresh = ListInfo {
            updated: now.duration_since(UNIX_EPOCH).unwrap().as_secs(),
            count: 1,
        };
        assert!(!fresh.is_stale(now));
        assert!(fresh.is_stale(now + UPDATE_EVERY));
    }

    #[test]
    #[ignore = "internetten gerçek listeleri indirir"]
    fn downloads_and_compiles_real_lists() {
        let start = std::time::Instant::now();
        let compiled = download().expect("indirme");
        let rules: Vec<serde_json::Value> =
            serde_json::from_str(&compiled.content_rules).unwrap_or_default();
        eprintln!(
            "{} kural, motor {} KB, WebKit kuralı {} ({} KB), {:?}",
            compiled.info.count,
            compiled.engine.len() / 1024,
            rules.len(),
            compiled.content_rules.len() / 1024,
            start.elapsed()
        );
        let f = Filters::from_bytes(&compiled.engine).unwrap();
        assert!(f.blocks(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            PAGE,
            "script"
        ));
    }
}
