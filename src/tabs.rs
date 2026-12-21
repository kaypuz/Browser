//! Sekme listesi: hangi sekmeler açık, hangisi önde, hangileri uyuyor.
//!
//! Burada webview yok; sadece durum tutulur. Webview'leri `browser.rs` yönetir.

use std::time::{Duration, Instant};

pub type TabId = u64;

#[derive(Debug, Clone)]
pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Uyuyan sekmenin webview'i yoktur; RAM ve VRAM boşaltılmıştır.
    pub asleep: bool,
    /// Sekmenin en son önde olduğu an.
    pub last_active: Instant,
    /// Gizli sekme: çerez, geçmiş ve oturum kaydı tutulmaz. Hiç uyutulmaz,
    /// çünkü uyutmak (webview'i kapatmak) içindeki girişleri ve verileri siler.
    pub private: bool,
    /// Sitenin simgesinin adresi (favicon); bilinmiyorsa boş. Gizli sekmede hiç tutulmaz.
    pub icon: String,
    /// Sabitlenmiş sekmeler en solda, küçük durur.
    pub pinned: bool,
    /// Sekmenin sesi kapatıldı.
    pub muted: bool,
    /// Sekmede şu an ses/video çalıyor.
    pub audible: bool,
    /// Okuma modu açık.
    pub reader: bool,
}

#[derive(Debug, Default)]
pub struct TabStrip {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: TabId,
}

impl TabStrip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Listenin sonuna yeni bir sekme ekler.
    pub fn open(&mut self, url: &str, asleep: bool, now: Instant) -> TabId {
        self.open_with(url, asleep, false, now)
    }

    /// Gizli sekme açar (uyanık başlar).
    pub fn open_private(&mut self, url: &str, now: Instant) -> TabId {
        self.open_with(url, false, true, now)
    }

    fn open_with(&mut self, url: &str, asleep: bool, private: bool, now: Instant) -> TabId {
        self.next_id += 1;
        let id = self.next_id;
        self.tabs.push(Tab {
            id,
            url: url.to_string(),
            title: String::new(),
            loading: false,
            asleep,
            last_active: now,
            private,
            icon: String::new(),
            pinned: false,
            muted: false,
            audible: false,
            reader: false,
        });
        id
    }

    /// Sekmeyi öne getirir. Önceki ön sekmenin `last_active` zamanı güncellenir.
    pub fn activate(&mut self, id: TabId, now: Instant) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        if let Some(previous) = self.active.and_then(|p| self.get_mut(p)) {
            previous.last_active = now;
        }
        self.active = Some(id);
        if let Some(tab) = self.get_mut(id) {
            tab.last_active = now;
        }
        true
    }

    /// Sekmeyi kapatır. Kapanan sekme öndeyse sağındaki (yoksa solundaki) öne geçer;
    /// yeni ön sekmenin kimliği döner.
    pub fn close(&mut self, id: TabId, now: Instant) -> Option<TabId> {
        let index = self.index_of(id)?;
        self.tabs.remove(index);
        if self.active == Some(id) {
            self.active = None;
            if !self.tabs.is_empty() {
                let next = self.tabs[index.min(self.tabs.len() - 1)].id;
                self.activate(next, now);
            }
        }
        self.active
    }

    /// Ön sekmeden `step` kadar ileri (pozitif) veya geri (negatif) giden sekme, döngüsel.
    pub fn neighbor(&self, step: isize) -> Option<TabId> {
        let current = self.index_of(self.active?)? as isize;
        let len = self.tabs.len() as isize;
        Some(self.tabs[(current + step).rem_euclid(len) as usize].id)
    }

    /// `idle` süresinden uzun zamandır arka planda duran, uyanık sekmeler.
    pub fn idle_tabs(&self, now: Instant, idle: Duration) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| Some(t.id) != self.active && !t.asleep && !t.private)
            .filter(|t| now.saturating_duration_since(t.last_active) >= idle)
            .map(|t| t.id)
            .collect()
    }

    pub fn has_private(&self) -> bool {
        self.tabs.iter().any(|t| t.private)
    }

    /// Ön sekme dışındaki tüm uyanık (gizli olmayan) sekmeler.
    pub fn background_awake(&self) -> Vec<TabId> {
        self.idle_tabs(Instant::now(), Duration::ZERO)
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter()
    }

    /// Sabitlenmiş sekme sayısı; hepsi listenin başındadır.
    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
    }

    /// Sekmeyi sabitler ya da sabitlemeyi kaldırır; sabitler en solda toplanır.
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        if self.tabs[index].pinned == pinned {
            return false;
        }
        let mut tab = self.tabs.remove(index);
        tab.pinned = pinned;
        let at = self.pinned_count();
        self.tabs.insert(at, tab);
        true
    }

    /// Sekmeyi `to` sırasına taşır. Sabit sekmeler sabitlerin arasında, diğerleri
    /// diğerlerinin arasında kalır.
    pub fn move_to(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let tab = self.tabs.remove(from);
        let pinned = self.pinned_count();
        let to = if tab.pinned {
            to.min(pinned)
        } else {
            to.clamp(pinned, self.tabs.len())
        };
        self.tabs.insert(to, tab);
        from != to
    }

    /// Ctrl+1…8: o sıradaki sekme; Ctrl+9: son sekme.
    pub fn nth(&self, n: usize) -> Option<TabId> {
        if n >= 8 {
            return self.tabs.last().map(|t| t.id);
        }
        self.tabs.get(n).map(|t| t.id)
    }

    /// "Diğer sekmeleri kapat": bu sekme ve sabitler dışındakiler.
    pub fn others(&self, id: TabId) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| t.id != id && !t.pinned)
            .map(|t| t.id)
            .collect()
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_with(n: usize, now: Instant) -> (TabStrip, Vec<TabId>) {
        let mut strip = TabStrip::new();
        let ids: Vec<TabId> = (0..n)
            .map(|i| strip.open(&format!("https://{i}.example"), false, now))
            .collect();
        strip.activate(ids[0], now);
        (strip, ids)
    }

    #[test]
    fn closing_active_tab_moves_to_right_neighbor_then_left() {
        let now = Instant::now();
        let (mut strip, ids) = strip_with(3, now);
        strip.activate(ids[1], now);
        assert_eq!(strip.close(ids[1], now), Some(ids[2]));
        assert_eq!(strip.close(ids[2], now), Some(ids[0]));
        assert_eq!(strip.close(ids[0], now), None);
        assert_eq!(strip.iter().count(), 0);
    }

    #[test]
    fn pinned_tabs_stay_on_the_left() {
        let now = Instant::now();
        let (mut strip, ids) = strip_with(4, now);
        assert!(strip.set_pinned(ids[2], true));
        assert!(strip.set_pinned(ids[3], true));
        let order: Vec<_> = strip.iter().map(|t| t.id).collect();
        assert_eq!(order, vec![ids[2], ids[3], ids[0], ids[1]]);
        // Sabit olmayan sekme sabitlerin arasına giremez.
        strip.move_to(ids[1], 0);
        assert_eq!(strip.index_of(ids[1]), Some(2));
        // Sabit sekme diğerlerinin arasına giremez.
        strip.move_to(ids[2], 10);
        assert_eq!(strip.index_of(ids[2]), Some(1));
        assert!(strip.set_pinned(ids[3], false));
        assert_eq!(strip.index_of(ids[3]), Some(1));
        assert_eq!(strip.others(ids[0]), vec![ids[3], ids[1]]);
        assert_eq!(strip.nth(0), Some(ids[2]));
        assert_eq!(strip.nth(8), Some(ids[0]));
    }

    #[test]
    fn closing_background_tab_keeps_active() {
        let now = Instant::now();
        let (mut strip, ids) = strip_with(3, now);
        assert_eq!(strip.close(ids[2], now), Some(ids[0]));
        assert_eq!(strip.iter().count(), 2);
    }

    #[test]
    fn neighbor_wraps_around() {
        let now = Instant::now();
        let (mut strip, ids) = strip_with(3, now);
        assert_eq!(strip.neighbor(-1), Some(ids[2]));
        strip.activate(ids[2], now);
        assert_eq!(strip.neighbor(1), Some(ids[0]));
    }

    #[test]
    fn idle_tabs_are_background_awake_and_old_enough() {
        let start = Instant::now();
        let (mut strip, ids) = strip_with(4, start);
        let later = start + Duration::from_secs(600);
        strip.get_mut(ids[3]).unwrap().asleep = true;
        // ids[2] arka plana 10 dakika sonra geçti, yani henüz boşta sayılmaz.
        strip.activate(ids[2], later);
        strip.activate(ids[0], later);

        let idle = strip.idle_tabs(later, Duration::from_secs(300));
        assert_eq!(idle, vec![ids[1]]);
    }

    #[test]
    fn private_tabs_never_sleep() {
        let start = Instant::now();
        let (mut strip, ids) = strip_with(1, start);
        let private = strip.open_private("https://gizli.example", start);
        assert!(strip.has_private());
        let later = start + Duration::from_secs(3600);
        assert!(strip.idle_tabs(later, Duration::from_secs(60)).is_empty());
        assert!(strip.background_awake().is_empty());
        strip.close(private, later);
        assert!(!strip.has_private());
        assert_eq!(strip.active(), Some(ids[0]));
    }

    #[test]
    fn activating_unknown_tab_is_refused() {
        let now = Instant::now();
        let (mut strip, ids) = strip_with(1, now);
        assert!(!strip.activate(999, now));
        assert_eq!(strip.active(), Some(ids[0]));
    }
}
