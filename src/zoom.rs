//! Site başına yakınlaştırma (Ctrl+artı / Ctrl+eksi / Ctrl+0).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Ctrl+artı/eksi ile geçilen basamaklar (Chrome'daki gibi).
const STEPS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];
/// Saklanan en fazla site.
const MAX_SITES: usize = 500;

/// Site adı → yakınlaştırma oranı. 1.0 olanlar saklanmaz.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Zoom {
    pub sites: HashMap<String, f64>,
}

impl Zoom {
    pub fn level(&self, site: &str) -> f64 {
        self.sites
            .get(site)
            .copied()
            .filter(|z| z.is_finite())
            .map_or(1.0, |z| z.clamp(STEPS[0], STEPS[STEPS.len() - 1]))
    }

    /// Oranı değiştirir; değiştiyse `true`.
    pub fn set(&mut self, site: &str, level: f64) -> bool {
        if site.is_empty() || site.len() > 253 {
            return false;
        }
        let old = self.level(site);
        if (level - 1.0).abs() < 0.001 {
            self.sites.remove(site);
        } else {
            if !self.sites.contains_key(site) && self.sites.len() >= MAX_SITES {
                return false;
            }
            self.sites.insert(site.to_string(), level);
        }
        (old - level).abs() >= 0.001
    }
}

/// Bir basamak büyütür (`up`) ya da küçültür.
pub fn step(level: f64, up: bool) -> f64 {
    if up {
        STEPS
            .iter()
            .copied()
            .find(|s| *s > level + 0.001)
            .unwrap_or(STEPS[STEPS.len() - 1])
    } else {
        STEPS
            .iter()
            .rev()
            .copied()
            .find(|s| *s < level - 0.001)
            .unwrap_or(STEPS[0])
    }
}

/// Yüzde olarak (ör. 1.1 → 110).
pub fn percent(level: f64) -> u32 {
    (level * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_sites() {
        assert_eq!(step(1.0, true), 1.1);
        assert_eq!(step(1.0, false), 0.9);
        assert_eq!(step(5.0, true), 5.0);
        assert_eq!(step(0.25, false), 0.25);
        assert_eq!(step(1.05, true), 1.1);
        assert_eq!(percent(0.67), 67);

        let mut z = Zoom::default();
        assert_eq!(z.level("a.com"), 1.0);
        assert!(z.set("a.com", 1.25));
        assert_eq!(z.level("a.com"), 1.25);
        assert!(!z.set("a.com", 1.25));
        assert!(z.set("a.com", 1.0));
        assert!(z.sites.is_empty());
        assert!(!z.set("", 2.0));
    }
}
