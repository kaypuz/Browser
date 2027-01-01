//! Oyun modu: tam ekran bir oyun (ya da başka bir program) öndeyken Hafif geri çekilir.
//!
//! WebView2, penceresi küçültülse ya da üstü tamamen kapansa bile bunu kendisi anlamaz;
//! söylenmezse görünmeyen sayfayı ekran kartıyla çizmeyi sürdürür ve oyunu yavaşlatır.
//! - Hafif görünmüyorsa (küçültülmüş ya da oyun aynı ekranda): çizim tamamen durur. Ses ve
//!   indirmeler sürer.
//! - Oyun çalışırken Hafif'in süreçleri işlemcide oyundan sonra gelir.
//!
//! Şimdilik sadece Windows.

pub const SUPPORTED: bool = cfg!(windows);

/// Hafif'in o anki durumu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scene {
    /// Öndeki pencere Hafif mi.
    pub front: bool,
    pub minimized: bool,
    /// Başka bir program tam ekran çalışıyor.
    pub game: bool,
    /// O program Hafif'in üstünü tamamen kapatıyor.
    pub covered: bool,
}

/// Ekran koordinatında dikdörtgen: sol, üst, sağ, alt.
#[cfg_attr(not(windows), allow(dead_code))]
type Rect = (i32, i32, i32, i32);

/// `outer`, `inner`i kaplıyor mu?
#[cfg_attr(not(windows), allow(dead_code))]
fn covers(outer: Rect, inner: Rect) -> bool {
    outer.0 <= inner.0 && outer.1 <= inner.1 && outer.2 >= inner.2 && outer.3 >= inner.3
}

/// `inner`in `outer` dışında kalan parçaları (16 pikselden ince olanlar sayılmaz).
#[cfg_attr(not(windows), allow(dead_code))]
fn outside(outer: Rect, inner: Rect) -> Vec<Rect> {
    let (l, t, r, b) = inner;
    [
        (l, t, outer.0.min(r), b),
        (outer.2.max(l), t, r, b),
        (l, t, r, outer.1.min(b)),
        (l, outer.3.max(t), r, b),
    ]
    .into_iter()
    .filter(|p| p.2 - p.0 > 16 && p.3 - p.1 > 16)
    .collect()
}

#[cfg(windows)]
pub use imp::{Throttle, look, watch};

#[cfg(windows)]
mod imp {
    use super::{Rect, Scene, covers, outside};
    use crate::memory;
    use std::collections::HashMap;
    use std::sync::OnceLock;
    use tao::window::Window;
    use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO,
        MonitorFromRect, MonitorFromWindow,
    };
    use windows::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
        NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_CREATION_FLAGS,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
        ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    };
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW,
        GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, IsZoomed, WINEVENT_OUTOFCONTEXT,
        WS_CAPTION,
    };

    fn window_rect(hwnd: HWND) -> Option<Rect> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
        Some((r.left, r.top, r.right, r.bottom))
    }

    fn monitor_rect(hwnd: HWND) -> Option<Rect> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let found = unsafe {
            GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
        };
        let r = info.rcMonitor;
        found
            .as_bool()
            .then_some((r.left, r.top, r.right, r.bottom))
    }

    /// Hiçbir ekrana denk gelmeyen parça (ekran dışına taşan kenar) zaten görünmez.
    fn on_a_monitor((left, top, right, bottom): Rect) -> bool {
        let rect = RECT {
            left,
            top,
            right,
            bottom,
        };
        !unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }.is_invalid()
    }

    /// Masaüstü, Alt+Tab, Başlat menüsü gibi ekranı kaplayan sistem pencereleri oyun değildir.
    fn is_shell(hwnd: HWND) -> bool {
        let mut buffer = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
        let class = String::from_utf16_lossy(&buffer[..len]);
        matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "MultitaskingViewFrame"
                | "XamlExplorerHostIslandWindow"
                | "ForegroundStaging"
                | "Windows.UI.Core.CoreWindow"
        )
    }

    /// Penceresi bulunduğu ekranın tamamını (görev çubuğu dahil) kaplıyorsa o pencerenin yeri.
    fn fullscreen_rect(hwnd: HWND) -> Option<Rect> {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || is_shell(hwnd) {
                return None;
            }
            // Görev çubuğu gizliyken büyütülmüş sıradan pencere de ekranı kaplar.
            let caption = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
            if caption && IsZoomed(hwnd).as_bool() {
                return None;
            }
        }
        let rect = window_rect(hwnd)?;
        covers(rect, monitor_rect(hwnd)?).then_some(rect)
    }

    pub fn look(window: &Window) -> Scene {
        use tao::platform::windows::WindowExtWindows;
        let own = HWND(window.hwnd() as *mut _);
        let other = unsafe { GetForegroundWindow() };
        let mut pid = 0u32;
        if !other.is_invalid() {
            unsafe { GetWindowThreadProcessId(other, Some(&mut pid)) };
        }
        let front = pid == std::process::id();
        let game = (!front && pid != 0)
            .then(|| fullscreen_rect(other))
            .flatten();
        let minimized = window.is_minimized();
        Scene {
            front,
            minimized,
            game: game.is_some(),
            covered: !minimized
                && game
                    .zip(window_rect(own))
                    .is_some_and(|(game, own)| !outside(game, own).into_iter().any(on_a_monitor)),
        }
    }

    type Callback = Box<dyn Fn() + Send + Sync>;
    static ON_CHANGE: OnceLock<Callback> = OnceLock::new();

    unsafe extern "system" fn changed(
        _: HWINEVENTHOOK,
        _: u32,
        _: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        if let Some(callback) = ON_CHANGE.get() {
            callback();
        }
    }

    /// Öndeki pencere değişince haber verir. Ana iş parçacığında bir kez çağrılır.
    pub fn watch(on_change: impl Fn() + Send + Sync + 'static) {
        if ON_CHANGE.set(Box::new(on_change)).is_ok() {
            unsafe {
                // Kanca süreç boyunca kalır.
                let _ = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
            }
        }
    }

    /// Hafif'in ve motorunun işlemci önceliği.
    #[derive(Default)]
    pub struct Throttle {
        /// (önceliği düşürüldü, verimlilik modunda)
        state: (bool, bool),
        /// Oyun başladığında süreçlerin öncelikleri.
        saved: HashMap<u32, u32>,
    }

    impl Throttle {
        /// `low`: oyundan sonra gelsin. `eco`: Hafif görünmüyor, verimlilik modu da açılsın.
        pub fn set(&mut self, low: bool, eco: bool) {
            if self.state == (low, eco) {
                return;
            }
            self.state = (low, eco);
            for pid in memory::own_processes() {
                self.apply(pid, low, eco);
            }
            if !low {
                self.saved.clear();
            }
        }

        fn apply(&mut self, pid: u32, low: bool, eco: bool) {
            unsafe {
                let Ok(process) = OpenProcess(
                    PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    pid,
                ) else {
                    return;
                };
                let class = GetPriorityClass(process);
                let lowered = BELOW_NORMAL_PRIORITY_CLASS;
                if low {
                    self.saved.entry(pid).or_insert(class);
                    // Motorun zaten kıstığı süreçlere dokunulmaz.
                    if class == NORMAL_PRIORITY_CLASS.0 || class == ABOVE_NORMAL_PRIORITY_CLASS.0 {
                        let _ = SetPriorityClass(process, lowered);
                    }
                } else if class == lowered.0 {
                    // Oyun sırasında başlayan süreçler düşük önceliği miras alır.
                    let old = self.saved.get(&pid).copied();
                    let old = old.map_or(NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS);
                    let _ = SetPriorityClass(process, old);
                }
                // Maske 0: karar yeniden Windows'a bırakılır.
                let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
                let state = PROCESS_POWER_THROTTLING_STATE {
                    Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: if eco { speed } else { 0 },
                    StateMask: if eco { speed } else { 0 },
                };
                let _ = SetProcessInformation(
                    process,
                    ProcessPowerThrottling,
                    (&raw const state).cast(),
                    size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                );
                let _ = CloseHandle(process);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::Threading::GetCurrentProcess;

        #[test]
        fn priority_drops_and_comes_back() {
            let class = || unsafe { GetPriorityClass(GetCurrentProcess()) };
            let before = class();
            let mut t = Throttle::default();
            t.set(true, true);
            assert_eq!(class(), BELOW_NORMAL_PRIORITY_CLASS.0);
            t.set(false, false);
            if before != BELOW_NORMAL_PRIORITY_CLASS.0 {
                assert_eq!(class(), before);
            }
        }
    }
}

#[cfg(not(windows))]
#[derive(Default)]
pub struct Throttle {}

#[cfg(not(windows))]
impl Throttle {
    pub fn set(&mut self, _low: bool, _eco: bool) {}
}

#[cfg(not(windows))]
pub fn look(window: &tao::window::Window) -> Scene {
    Scene {
        front: true,
        minimized: window.is_minimized(),
        ..Scene::default()
    }
}

#[cfg(not(windows))]
pub fn watch(_on_change: impl Fn() + Send + Sync + 'static) {}

#[cfg(test)]
mod tests {
    use super::{covers, outside};

    #[test]
    fn a_game_covers_only_its_own_screen() {
        let game = (0, 0, 1920, 1080);
        assert!(covers(game, game));
        assert!(!covers(game, (1920, 0, 3840, 1080)));
        // Büyütülmüş ya da aynı ekrandaki Hafif: dışarıda kalan parça yok.
        assert!(outside(game, (-8, -8, 1928, 1040)).is_empty());
        assert!(outside(game, (100, 100, 900, 700)).is_empty());
        // İkinci ekranda ya da iki ekrana yayılmış.
        assert!(!outside(game, (1920, 0, 3840, 1080)).is_empty());
        assert_eq!(
            outside(game, (1500, 100, 2300, 700)),
            [(1920, 100, 2300, 700)]
        );
    }
}
