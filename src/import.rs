//! Chrome, Edge, Brave gibi Chromium tabanlı tarayıcılardan yer imi aktarma.
//!
//! Bu tarayıcılar yer imlerini her profilin klasöründeki `Bookmarks` adlı JSON dosyasında
//! tutar. Dosya sadece okunur; o tarayıcıya hiçbir şey yazılmaz.

use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Okunacak en büyük `Bookmarks` dosyası.
const MAX_FILE: u64 = 50 * 1024 * 1024;
/// Bir seferde aktarılacak en fazla yer imi.
pub const MAX_IMPORT: usize = 5000;

/// (Görünen ad, Windows'ta `%LOCALAPPDATA%` altındaki yol, Linux'ta `~/.config` altındaki yol,
/// macOS'ta `~/Library/Application Support` altındaki yol)
const BROWSERS: &[(&str, &str, &str, &str)] = &[
    (
        "Google Chrome",
        "Google/Chrome/User Data",
        "google-chrome",
        "Google/Chrome",
    ),
    (
        "Microsoft Edge",
        "Microsoft/Edge/User Data",
        "microsoft-edge",
        "Microsoft Edge",
    ),
    (
        "Brave",
        "BraveSoftware/Brave-Browser/User Data",
        "BraveSoftware/Brave-Browser",
        "BraveSoftware/Brave-Browser",
    ),
    ("Chromium", "Chromium/User Data", "chromium", "Chromium"),
    ("Vivaldi", "Vivaldi/User Data", "vivaldi", "Vivaldi"),
];

/// Bilgisayarda bulunan bir tarayıcı profili.
#[derive(Debug, Clone)]
pub struct Source {
    pub name: String,
    pub file: PathBuf,
}

/// Yer imi dosyası olan tarayıcı profillerini bulur.
pub fn find_sources() -> Vec<Source> {
    let base = if cfg!(windows) {
        dirs::data_local_dir()
    } else {
        dirs::config_dir()
    };
    let Some(base) = base else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (name, win, linux, mac) in BROWSERS {
        let sub = if cfg!(windows) {
            win
        } else if cfg!(target_os = "macos") {
            mac
        } else {
            linux
        };
        found.extend(profiles(name, &base.join(sub)));
    }
    found
}

fn profiles(browser: &str, dir: &Path) -> Vec<Source> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let names = profile_names(dir);
    let mut list: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let folder = e.file_name().to_string_lossy().into_owned();
            let is_profile = folder == "Default" || folder.starts_with("Profile ");
            let file = e.path().join("Bookmarks");
            (is_profile && file.is_file()).then_some((folder, file))
        })
        .collect();
    list.sort();
    let several = list.len() > 1;
    list.into_iter()
        .map(|(folder, file)| {
            let name = if several {
                let shown = names.get(&folder).cloned().unwrap_or(folder);
                format!("{browser} ({shown})")
            } else {
                browser.to_string()
            };
            Source { name, file }
        })
        .collect()
}

/// "Local State" dosyasından profillerin görünen adları ("Kişi 1", "İş" …).
fn profile_names(dir: &Path) -> HashMap<String, String> {
    #[derive(Deserialize, Default)]
    struct LocalState {
        #[serde(default)]
        profile: ProfileSection,
    }
    #[derive(Deserialize, Default)]
    struct ProfileSection {
        #[serde(default)]
        info_cache: HashMap<String, ProfileInfo>,
    }
    #[derive(Deserialize)]
    struct ProfileInfo {
        #[serde(default)]
        name: String,
    }
    let state: LocalState = read_limited(&dir.join("Local State"))
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    state
        .profile
        .info_cache
        .into_iter()
        .filter(|(_, info)| !info.name.trim().is_empty())
        .map(|(folder, info)| (folder, info.name))
        .collect()
}

fn read_limited(path: &Path) -> Option<String> {
    let size = fs::metadata(path).ok()?.len();
    (size <= MAX_FILE).then(|| fs::read_to_string(path).ok())?
}

#[derive(Deserialize)]
struct Node {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    children: Vec<Node>,
}

/// Dosyadaki yer imlerini (adres, ad) olarak verir: önce yer imleri çubuğu, sonra diğerleri.
/// Klasörler düzleştirilir; sadece http(s) adresleri alınır.
pub fn read_bookmarks(file: &Path) -> Result<Vec<(String, String)>, String> {
    let text = read_limited(file).ok_or("yer imi dosyası okunamadı")?;
    parse_bookmarks(&text)
}

fn parse_bookmarks(text: &str) -> Result<Vec<(String, String)>, String> {
    #[derive(Deserialize)]
    struct File {
        roots: HashMap<String, Node>,
    }
    let file: File = serde_json::from_str(text).map_err(|_| "yer imi dosyası anlaşılamadı")?;
    let mut out = Vec::new();
    let order = ["bookmark_bar", "other", "synced"];
    for key in order {
        if let Some(root) = file.roots.get(key) {
            flatten(root, &mut out, 0);
        }
    }
    let mut rest: Vec<_> = file
        .roots
        .iter()
        .filter(|(k, _)| !order.contains(&k.as_str()))
        .collect();
    rest.sort_by(|a, b| a.0.cmp(b.0));
    for (_, root) in rest {
        flatten(root, &mut out, 0);
    }
    Ok(out)
}

fn flatten(node: &Node, out: &mut Vec<(String, String)>, depth: usize) {
    if out.len() >= MAX_IMPORT || depth > 64 {
        return;
    }
    if node.kind == "url" {
        let lower = node.url.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            out.push((node.url.clone(), node.name.clone()));
        }
        return;
    }
    for child in &node.children {
        flatten(child, out, depth + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_chromium_bookmarks_file() {
        let text = r#"{
          "checksum": "x", "version": 1,
          "roots": {
            "other": {"type": "folder", "name": "Diğer", "children": [
              {"type": "url", "name": "Haber", "url": "https://haber.example/"}
            ]},
            "bookmark_bar": {"type": "folder", "name": "Çubuk", "children": [
              {"type": "url", "name": "GitHub", "url": "https://github.com/"},
              {"type": "folder", "name": "İş", "children": [
                {"type": "url", "name": "Takvim", "url": "https://takvim.example/"},
                {"type": "url", "name": "Betik", "url": "javascript:alert(1)"}
              ]}
            ]},
            "synced": {"type": "folder", "children": []}
          }
        }"#;
        let list = parse_bookmarks(text).unwrap();
        let urls: Vec<&str> = list.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://github.com/",
                "https://takvim.example/",
                "https://haber.example/"
            ]
        );
        assert_eq!(list[0].1, "GitHub");
        assert!(parse_bookmarks("bozuk").is_err());
    }
}
