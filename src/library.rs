//! Yer imleri ve geçmiş: ne kaydedilir, nasıl aranır.
//!
//! Burada webview ya da dosya işi yok; sadece veri ve kuralları. Diske yazmayı
//! `config::save` yapar. Gizli sekmeler buraya hiç uğramaz.

use serde::{Deserialize, Serialize};

/// Geçmişte en fazla bu kadar adres tutulur; en eskiler silinir.
pub const MAX_HISTORY: usize = 5000;
/// Bir aramada arayüze gönderilen en fazla sonuç.
pub const HISTORY_PAGE: usize = 300;
const MAX_TITLE: usize = 300;
const MAX_URL: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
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
}

/// En yeni ziyaret başta.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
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

    pub fn remove(&mut self, url: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.url != url);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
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

fn clean_title(title: &str) -> String {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    title.chars().take(MAX_TITLE).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
