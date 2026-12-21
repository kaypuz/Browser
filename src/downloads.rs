//! İndirilenler listesi: başlayan ve biten indirmeler, `downloads.json` dosyasında saklanır.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Listede tutulan en fazla indirme.
pub const MAX_DOWNLOADS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// Dosyanın diskteki tam yolu.
    pub path: String,
    /// Başladığı an, Unix saniyesi.
    pub started: u64,
    pub state: State,
    /// Gizli sekmeden indirildiyse listede sadece Hafif kapanana kadar durur.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
}

impl Download {
    pub fn name(&self) -> String {
        Path::new(&self.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.clone())
    }
}

/// En yeni indirme başta.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Downloads {
    pub items: Vec<Download>,
    next_id: u64,
}

impl Downloads {
    /// Dosyadan okunduktan sonra: Hafif kapanırken yarıda kalan indirmeler başarısız sayılır.
    pub fn after_load(mut self) -> Self {
        for d in &mut self.items {
            if d.state == State::Running {
                d.state = State::Failed;
            }
        }
        self.items.retain(|d| !d.private);
        self.next_id = self.items.iter().map(|d| d.id + 1).max().unwrap_or(1);
        self
    }

    /// Kaydedilecek hali: gizli sekmelerden gelen indirmeler yazılmaz.
    pub fn for_saving(&self) -> Self {
        Self {
            items: self.items.iter().filter(|d| !d.private).cloned().collect(),
            next_id: self.next_id,
        }
    }

    pub fn start(&mut self, url: &str, path: &str, private: bool, now: u64) -> u64 {
        self.next_id = self.next_id.max(1);
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(
            0,
            Download {
                id,
                url: url.to_string(),
                path: path.to_string(),
                started: now,
                state: State::Running,
                private,
            },
        );
        // Sürmekte olanlar silinmez; liste dolunca en eski bitmişler gider.
        while self.items.len() > MAX_DOWNLOADS {
            match self.items.iter().rposition(|d| d.state != State::Running) {
                Some(i) => {
                    self.items.remove(i);
                }
                None => break,
            }
        }
        id
    }

    /// İndirme bitti. Önce aynı adresten süren en yeni indirme aranır, yoksa aynı dosya yolu.
    /// Bulunan indirmenin numarası döner.
    pub fn finish(&mut self, url: &str, path: Option<&str>, success: bool) -> Option<u64> {
        let running = |d: &Download| d.state == State::Running;
        let pos = self
            .items
            .iter()
            .position(|d| running(d) && d.url == url)
            .or_else(|| {
                let path = path?;
                self.items.iter().position(|d| running(d) && d.path == path)
            })?;
        let item = &mut self.items[pos];
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            item.path = path.to_string();
        }
        item.state = if success { State::Done } else { State::Failed };
        Some(item.id)
    }

    pub fn get(&self, id: u64) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|d| d.id != id);
        self.items.len() != before
    }

    /// Süren indirmeler dışında listeyi boşaltır (dosyalar silinmez).
    pub fn clear(&mut self) {
        self.items.retain(|d| d.state == State::Running);
    }
}

/// Dosyayı sistemdeki varsayılan uygulamayla açar.
pub fn open_file(path: &Path) {
    #[cfg(windows)]
    spawn_windows(&format!("\"{}\"", path.display()));
    #[cfg(target_os = "macos")]
    spawn("open", &[path.as_os_str()]);
    #[cfg(all(unix, not(target_os = "macos")))]
    spawn("xdg-open", &[path.as_os_str()]);
}

/// Dosyanın bulunduğu klasörü açar (Windows ve macOS'ta dosya seçili gelir).
pub fn show_in_folder(path: &Path) {
    #[cfg(windows)]
    spawn_windows(&format!("/select,\"{}\"", path.display()));
    #[cfg(target_os = "macos")]
    spawn("open", &["-R".as_ref(), path.as_os_str()]);
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(dir) = path.parent() {
        spawn("xdg-open", &[dir.as_os_str()]);
    }
}

#[cfg(unix)]
fn spawn(program: &str, args: &[&std::ffi::OsStr]) {
    match std::process::Command::new(program).args(args).spawn() {
        // Süreç bitince sistemde "zombi" kalmasın diye beklenir.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => eprintln!("hafif: {program} çalıştırılamadı: {err}"),
    }
}

/// Windows yollarında `"` olamaz; argüman tırnaklarıyla birlikte olduğu gibi verilir.
#[cfg(windows)]
fn spawn_windows(raw: &str) {
    use std::os::windows::process::CommandExt;
    if let Err(err) = std::process::Command::new("explorer.exe")
        .raw_arg(raw)
        .spawn()
    {
        eprintln!("hafif: explorer çalıştırılamadı: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_are_tracked_from_start_to_finish() {
        let mut d = Downloads::default();
        let a = d.start("https://a.com/x.zip", "/i/x.zip", false, 1);
        let b = d.start("https://b.com/y.pdf", "/i/y.pdf", true, 2);
        assert_eq!(d.items[0].id, b);
        assert_eq!(d.finish("https://a.com/x.zip", None, true), Some(a));
        assert_eq!(d.get(a).unwrap().state, State::Done);
        // Adres tutmazsa dosya yoluna bakılır.
        assert_eq!(d.finish("https://cdn/y", Some("/i/y (1).pdf"), false), None);
        assert_eq!(d.finish("https://cdn/y", Some("/i/y.pdf"), false), Some(b));
        assert_eq!(d.get(b).unwrap().state, State::Failed);
        assert_eq!(d.get(a).unwrap().name(), "x.zip");

        // Gizli indirme kaydedilmez; yarım kalan başarısız sayılır.
        d.start("https://c.com/z", "/i/z", false, 3);
        let saved = d.for_saving();
        assert_eq!(saved.items.len(), 2);
        let loaded = saved.after_load();
        assert!(loaded.items.iter().all(|x| x.state != State::Running));
        let mut loaded = loaded;
        assert!(loaded.start("u", "p", false, 4) > b);
        loaded.clear();
        assert!(loaded.items.iter().all(|x| x.state == State::Running));
    }

    #[test]
    fn list_is_capped_but_keeps_running_downloads() {
        let mut d = Downloads::default();
        let first = d.start("https://a/0", "/0", false, 0);
        for i in 1..150 {
            let id = d.start(&format!("https://a/{i}"), &format!("/{i}"), false, i);
            d.finish(&format!("https://a/{i}"), None, true);
            let _ = id;
        }
        assert_eq!(d.items.len(), MAX_DOWNLOADS);
        assert!(d.get(first).is_some());
    }
}
