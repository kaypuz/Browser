//! Yer imleri ve geçmiş: ne kaydedilir, nasıl aranır.
//!
//! Burada webview ya da dosya işi yok; sadece veri ve kuralları. Diske yazmayı
//! `config::save` yapar. Gizli sekmeler buraya hiç uğramaz.

use serde::{Deserialize, Serialize};

/// Geçmişte en fazla bu kadar adres tutulur; en eskiler silinir.
pub const MAX_HISTORY: usize = 5000;
/// Bir aramada arayüze gönderilen en fazla sonuç.
pub const HISTORY_PAGE: usize = 300;
/// "En son kapatılan" listesinde en fazla bu kadar sekme tutulur.
pub const MAX_CLOSED: usize = 25;
const MAX_TITLE: usize = 300;
const MAX_URL: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    /// Sitenin simgesinin adresi (favicon); bilinmiyorsa boş.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmarks {
    pub items: Vec<Bookmark>,
}

impl Bookmarks {
    pub fn contains(&self, url: &str) -> bool {
        self.items.iter().any(|b| b.url == url)
    }

    /// Sona ekler. Zaten varsa bir şey yapmaz; eklendiyse `true`.
    pub fn add(&mut self, url: &str, title: &str) -> bool {
        if url.len() > MAX_URL || self.contains(url) {
            return false;
        }
        self.items.push(Bookmark {
            url: url.to_string(),
            title: clean_title(title),
            icon: String::new(),
        });
        true
    }

    pub fn remove(&mut self, url: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|b| b.url != url);
        self.items.len() != before
    }

    pub fn rename(&mut self, url: &str, title: &str) -> bool {
        match self.items.iter_mut().find(|b| b.url == url) {
            Some(b) => {
                b.title = clean_title(title);
                true
            }
            None => false,
        }
    }

    /// Bu adresteki yer iminin simgesini günceller; değiştiyse `true`.
    pub fn set_icon(&mut self, url: &str, icon: &str) -> bool {
        let mut changed = false;
        for b in self
            .items
            .iter_mut()
            .filter(|b| b.url == url && b.icon != icon)
        {
            b.icon = icon.to_string();
            changed = true;
        }
        changed
    }

    /// Yer imini `to` sırasına taşır (çubukta sürükle-bırak).
    pub fn move_to(&mut self, url: &str, to: usize) -> bool {
        let Some(from) = self.items.iter().position(|b| b.url == url) else {
            return false;
        };
        let item = self.items.remove(from);
        self.items.insert(to.min(self.items.len()), item);
        true
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    /// Son ziyaret, Unix saniyesi.
    pub visited: u64,
    pub visits: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

/// Kapatılan bir sekme; Hafif menüsünden ya da Ctrl+Shift+T ile geri açılır.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    /// Kapatıldığı an, Unix saniyesi.
    pub closed: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

/// En yeni ziyaret başta.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
    /// En son kapatılan sekmeler, en yenisi başta. Geçmişle birlikte silinir.
    pub closed: Vec<ClosedTab>,
}

impl History {
    /// Ziyareti kaydeder. Aynı adres daha önce varsa en başa taşınır.
    pub fn record(&mut self, url: &str, title: &str, now: u64) {
        if url.len() > MAX_URL {
            return;
        }
        let mut entry = match self.entries.iter().position(|e| e.url == url) {
            Some(i) => self.entries.remove(i),
            None => HistoryEntry {
                url: url.to_string(),
                title: String::new(),
                visited: now,
                visits: 0,
                icon: String::new(),
            },
        };
        entry.visited = now;
        entry.visits = entry.visits.saturating_add(1);
        if !title.trim().is_empty() {
            entry.title = clean_title(title);
        }
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_HISTORY);
    }

    /// Sayfa başlığı yüklemeden sonra gelir; kayıtlı girişin başlığını günceller.
    pub fn set_title(&mut self, url: &str, title: &str) -> bool {
        if title.trim().is_empty() {
            return false;
        }
        match self.entries.iter_mut().find(|e| e.url == url) {
            Some(e) => {
                e.title = clean_title(title);
                true
            }
            None => false,
        }
    }

    /// Bu adresin geçmişteki simgesini günceller; değiştiyse `true`.
    pub fn set_icon(&mut self, url: &str, icon: &str) -> bool {
        match self.entries.iter_mut().find(|e| e.url == url) {
            Some(e) if e.icon != icon => {
                e.icon = icon.to_string();
                true
            }
            _ => false,
        }
    }

    /// Daha önce kaydedilmiş simge (oturumdan geri gelen uyuyan sekmeler için).
    pub fn icon_for(&self, url: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.url == url && !e.icon.is_empty())
            .map(|e| e.icon.as_str())
    }

    pub fn remove(&mut self, url: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.url != url);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.closed.clear();
    }

    /// Kapatılan sekmeyi listenin başına ekler; aynı adres önceden varsa yer değiştirir.
    pub fn record_closed(&mut self, url: &str, title: &str, icon: &str, now: u64) {
        if url.len() > MAX_URL {
            return;
        }
        self.closed.retain(|c| c.url != url);
        self.closed.insert(
            0,
            ClosedTab {
                url: url.to_string(),
                title: clean_title(title),
                closed: now,
                icon: icon.to_string(),
            },
        );
        self.closed.truncate(MAX_CLOSED);
    }

    /// Kapatılan sekmeyi listeden çıkarır (geri açmak için). `None`: en son kapatılan.
    pub fn take_closed(&mut self, index: Option<usize>) -> Option<ClosedTab> {
        let index = index.unwrap_or(0);
        (index < self.closed.len()).then(|| self.closed.remove(index))
    }

    /// Başlıkta ya da adreste geçen girişler, en yeni başta. Boş arama hepsini verir.
    /// Birden fazla kelime yazılırsa hepsinin geçmesi gerekir.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&HistoryEntry> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.entries
            .iter()
            .filter(|e| {
                if words.is_empty() {
                    return true;
                }
                let hay = format!("{} {}", e.title, e.url).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .take(limit)
            .collect()
    }
}

/// Adres çubuğunda yazarken çıkan öneri.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub icon: &'a str,
    pub bookmark: bool,
}

/// Adresin "https://www." kısmı atılmış hali; yazılanla başından karşılaştırmak için.
fn bare_url(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.strip_prefix("www.").unwrap_or(rest)
}

/// Yazılan kelimelere uyan yer imleri ve geçmiş, en uygunu başta.
/// Adresi yazılanla başlayanlar, yer imleri ve sık girilenler öne çıkar.
pub fn suggest<'a>(
    query: &str,
    bookmarks: &'a Bookmarks,
    history: &'a History,
    limit: usize,
) -> Vec<Suggestion<'a>> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let bare_query = bare_url(&query);
    let score = |url: &str, title: &str| -> Option<u64> {
        let url_l = url.to_lowercase();
        let title_l = title.to_lowercase();
        if !words
            .iter()
            .all(|w| url_l.contains(w) || title_l.contains(w))
        {
            return None;
        }
        let mut s = 0;
        if bare_url(&url_l).starts_with(bare_query) {
            s += 1000;
        }
        if title_l.starts_with(words[0])
            || title_l.split_whitespace().any(|t| t.starts_with(words[0]))
        {
            s += 200;
        }
        Some(s)
    };

    let mut found: Vec<(u64, usize, Suggestion<'a>)> = Vec::new();
    for b in &bookmarks.items {
        if let Some(s) = score(&b.url, &b.title) {
            found.push((
                s + 300,
                found.len(),
                Suggestion {
                    url: &b.url,
                    title: &b.title,
                    icon: &b.icon,
                    bookmark: true,
                },
            ));
        }
    }
    // Geçmiş en yeniden eskiye sıralı; yakın zamanda girilenler eşitlikte önde kalır.
    for e in &history.entries {
        if found.iter().any(|(_, _, f)| f.url == e.url) {
            continue;
        }
        if let Some(s) = score(&e.url, &e.title) {
            let visits = u64::from(e.visits.min(50)) * 4;
            found.push((
                s + visits,
                found.len(),
                Suggestion {
                    url: &e.url,
                    title: &e.title,
                    icon: &e.icon,
                    bookmark: false,
                },
            ));
        }
        if found.len() >= 400 {
            break;
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().take(limit).map(|(_, _, s)| s).collect()
}

fn clean_title(title: &str) -> String {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    title.chars().take(MAX_TITLE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_prefer_address_start_and_bookmarks() {
        let mut h = History::default();
        h.record("https://www.youtube.com/", "YouTube", 1);
        h.record("https://example.com/you", "Başka sayfa", 2);
        h.record("https://haber.com/", "Günün haberleri", 3);
        let mut b = Bookmarks::default();
        b.add("https://github.com/", "GitHub");
        let s = suggest("you", &b, &h, 5);
        assert_eq!(s[0].url, "https://www.youtube.com/");
        assert_eq!(s.len(), 2);
        let s = suggest("git", &b, &h, 5);
        assert!(s[0].bookmark);
        let s = suggest("günün", &b, &h, 5);
        assert_eq!(s[0].url, "https://haber.com/");
        assert!(suggest("  ", &b, &h, 5).is_empty());
        assert!(suggest("yok-boyle", &b, &h, 5).is_empty());
    }

    #[test]
    fn closed_tabs_newest_first_without_duplicates() {
        let mut h = History::default();
        h.record_closed("https://a.com/", "A", "", 1);
        h.record_closed("https://b.com/", "B", "", 2);
        h.record_closed("https://a.com/", "A yeni", "", 3);
        assert_eq!(h.closed.len(), 2);
        assert_eq!(h.closed[0].title, "A yeni");
        for i in 0..40 {
            h.record_closed(&format!("https://x{i}.com/"), "", "", 10 + i);
        }
        assert_eq!(h.closed.len(), MAX_CLOSED);
        assert_eq!(h.take_closed(None).unwrap().url, "https://x39.com/");
        assert_eq!(h.take_closed(Some(1)).unwrap().url, "https://x37.com/");
        assert!(h.take_closed(Some(99)).is_none());
        h.clear();
        assert!(h.closed.is_empty());
    }

    #[test]
    fn bookmarks_have_no_duplicates() {
        let mut b = Bookmarks::default();
        assert!(b.add("https://a.example/", "A"));
        assert!(!b.add("https://a.example/", "A tekrar"));
        assert!(b.contains("https://a.example/"));
        assert!(b.rename("https://a.example/", "  Yeni   ad "));
        assert_eq!(b.items[0].title, "Yeni ad");
        assert!(b.remove("https://a.example/"));
        assert!(!b.remove("https://a.example/"));
        assert!(b.items.is_empty());
    }

    #[test]
    fn bookmarks_can_be_reordered() {
        let mut b = Bookmarks::default();
        for u in ["a", "b", "c"] {
            b.add(u, u);
        }
        assert!(b.move_to("c", 0));
        assert!(b.move_to("a", 99));
        let order: Vec<_> = b.items.iter().map(|x| x.url.as_str()).collect();
        assert_eq!(order, ["c", "b", "a"]);
        assert!(!b.move_to("yok", 0));
    }

    #[test]
    fn revisits_move_to_top_and_count() {
        let mut h = History::default();
        h.record("https://a.example/", "A", 10);
        h.record("https://b.example/", "B", 20);
        h.record("https://a.example/", "", 30);
        assert_eq!(h.entries.len(), 2);
        assert_eq!(h.entries[0].url, "https://a.example/");
        assert_eq!(h.entries[0].visits, 2);
        assert_eq!(h.entries[0].visited, 30);
        // Başlıksız ziyaret eski başlığı silmez.
        assert_eq!(h.entries[0].title, "A");
    }

    #[test]
    fn history_is_capped() {
        let mut h = History::default();
        for i in 0..MAX_HISTORY + 10 {
            h.record(&format!("https://e.example/{i}"), "", i as u64);
        }
        assert_eq!(h.entries.len(), MAX_HISTORY);
        assert_eq!(
            h.entries[0].url,
            format!("https://e.example/{}", MAX_HISTORY + 9)
        );
    }

    #[test]
    fn search_matches_title_and_url_words() {
        let mut h = History::default();
        h.record("https://www.rust-lang.org/", "Rust Programlama Dili", 1);
        h.record("https://haber.example/spor", "Günün haberleri", 2);
        assert_eq!(h.search("rust", 10).len(), 1);
        assert_eq!(h.search("HABER spor", 10).len(), 1);
        assert_eq!(h.search("rust spor", 10).len(), 0);
        assert_eq!(h.search("", 10).len(), 2);
        assert_eq!(h.search("", 1)[0].url, "https://haber.example/spor");
    }

    #[test]
    fn titles_update_and_entries_delete() {
        let mut h = History::default();
        h.record("https://a.example/", "", 1);
        assert!(h.set_title("https://a.example/", "Başlık"));
        assert!(!h.set_title("https://yok.example/", "X"));
        assert_eq!(h.entries[0].title, "Başlık");
        assert!(h.remove("https://a.example/"));
        h.record("https://b.example/", "", 2);
        h.clear();
        assert!(h.entries.is_empty());
    }
}
