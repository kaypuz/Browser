//! Komut satırından gelen istekler ve Windows görev çubuğu menüsü (atlama listesi).
//!
//! Görev çubuğunda Hafif'e sağ tıklayınca "Yeni sekme" ve "Yeni gizli sekme" çıkar.
//! Bunlar `hafif.exe --yeni-sekme` / `--gizli` ile yeni bir süreç başlatır. Hafif varsayılan
//! tarayıcıysa başka programlardaki bağlantılar da `hafif.exe <adres>` ile gelir. Hafif zaten
//! açıksa yeni süreç isteği açık pencereye iletir ve hemen kapanır, böylece her şey
//! tek pencerede, tek tarayıcı verisiyle kalır. (Windows: pencere mesajı; Linux: yerel soket.)

use std::path::Path;

/// Açılışta ya da ikinci kez çalıştırılınca istenen iş.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    NewTab,
    PrivateTab,
    /// Başka bir programdan gelen bağlantı ya da çift tıklanan HTML dosyası.
    Open(String),
}

pub const ARG_NEW_TAB: &str = "--yeni-sekme";
pub const ARG_PRIVATE: &str = "--gizli";

impl Launch {
    pub fn from_args<I: IntoIterator<Item = String>>(args: I) -> Option<Self> {
        let mut found = None;
        for arg in args {
            match arg.as_str() {
                ARG_PRIVATE => return Some(Self::PrivateTab),
                ARG_NEW_TAB => found = found.or(Some(Self::NewTab)),
                _ => {
                    if let Some(url) = openable(&arg) {
                        found = Some(Self::Open(url));
                    }
                }
            }
        }
        found
    }
}

/// Dışarıdan gelen metin açılabilecek bir adres ya da var olan bir dosya mı?
/// Sadece http, https ve file: `javascript:` gibi adresler dışarıdan açtırılamaz.
fn openable(arg: &str) -> Option<String> {
    if let Some(url) = safe_url(arg) {
        return Some(url);
    }
    if arg.starts_with('-') || arg.contains("://") {
        return None;
    }
    let path = std::fs::canonicalize(arg).ok().filter(|p| p.is_file())?;
    Some(file_url(&path.to_string_lossy()))
}

fn safe_url(text: &str) -> Option<String> {
    let text = text.trim();
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let known = ["http://", "https://", "file://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    (known && text.len() <= MAX_URL && !text.contains(char::is_control)).then(|| text.to_string())
}

const MAX_URL: usize = 32 * 1024;

/// "C:\\a b.html" → "file:///C:/a%20b.html"
fn file_url(path: &str) -> String {
    // Windows'un tam yolları "\\\\?\\" ile başlar.
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let mut out = String::from("file://");
    if !path.starts_with('/') {
        out.push('/');
    }
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// İki süreç arasında tek satırlık istek.
#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Launch {
    fn encode(&self) -> String {
        match self {
            Self::NewTab => ARG_NEW_TAB.into(),
            Self::PrivateTab => ARG_PRIVATE.into(),
            Self::Open(url) => url.clone(),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        match text.trim() {
            ARG_NEW_TAB => Some(Self::NewTab),
            ARG_PRIVATE => Some(Self::PrivateTab),
            other => safe_url(other).map(Self::Open),
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux_impl::{hand_over_to_running, listen};

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::{Launch, MAX_URL, Path};
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::Duration;

    /// Hafif zaten açıksa isteği ona iletir ve `true` döner; bu süreç kapanmalıdır.
    pub fn hand_over_to_running(socket: &Path, launch: Option<&Launch>) -> bool {
        UnixStream::connect(socket).is_ok_and(|mut stream| {
            stream
                .write_all(launch.unwrap_or(&Launch::NewTab).encode().as_bytes())
                .is_ok()
        })
    }

    /// Sonradan başlatılan süreçlerin isteklerini dinler. Dinlenemezse sadece tek
    /// pencere özelliği çalışmaz.
    pub fn listen(socket: &Path, on_launch: impl Fn(Launch) + Send + 'static) {
        if let Some(dir) = socket.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Buraya gelindiyse kimse dinlemiyor: dosya önceki açılıştan kalmıştır.
        let _ = std::fs::remove_file(socket);
        let listener = match UnixListener::bind(socket) {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("hafif: tek pencere dinleyicisi açılamadı: {err}");
                return;
            }
        };
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut text = String::new();
                if stream
                    .take(MAX_URL as u64 + 1)
                    .read_to_string(&mut text)
                    .is_ok()
                    && let Some(launch) = Launch::decode(&text)
                {
                    on_launch(launch);
                }
            }
        });
    }
}

#[cfg(windows)]
pub use windows_impl::{decode_message, hand_over_to_running, set_jump_list};

#[cfg(windows)]
mod windows_impl {
    use super::{ARG_NEW_TAB, ARG_PRIVATE, Launch, Path};
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
    use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
    use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, HWND_BROADCAST, MSG, PostMessageW,
        RegisterWindowMessageW,
    };
    use windows::core::{HSTRING, Interface, w};

    /// Açık Hafif'e gönderilen, sisteme kayıtlı mesaj numarası.
    fn message_id() -> u32 {
        static ID: OnceLock<u32> = OnceLock::new();
        *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Hafif.Komut.v1")) })
    }

    /// Hafif zaten açıksa isteği ona iletir ve `true` döner; bu süreç kapanmalıdır.
    /// Açık değilse bu süreç "tek pencere" olur ve `false` döner.
    ///
    /// İsteğin kendisi `inbox` klasöründe bu sürecin numarasıyla bir dosyaya yazılır
    /// (adres pencere mesajına sığmaz); mesaj sadece numarayı taşır.
    pub fn hand_over_to_running(inbox: &Path, launch: Option<&Launch>) -> bool {
        let id = message_id();
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\Hafif-tek-pencere"));
            let already = GetLastError() == ERROR_ALREADY_EXISTS;
            match mutex {
                // Tanıtıcı hiç kapatılmaz: süreç boyunca açık kalır, süreç bitince Windows bırakır.
                Ok(_) if !already => {
                    let _ = std::fs::remove_dir_all(inbox); // yarım kalmış eski istekler
                    return false;
                }
                Ok(_) => {}
                Err(_) => return false,
            }
            if id == 0 {
                return false;
            }
            // Açık pencere öne gelebilsin (Windows başka sürecin öne çıkmasını engeller).
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let sender = GetCurrentProcessId();
            let text = launch.unwrap_or(&Launch::NewTab).encode();
            if let Err(err) = std::fs::create_dir_all(inbox)
                .and_then(|()| std::fs::write(inbox.join(sender.to_string()), text))
            {
                eprintln!("hafif: istek iletilemedi: {err}");
            }
            PostMessageW(Some(HWND_BROADCAST), id, WPARAM(0), LPARAM(sender as isize)).is_ok()
        }
    }

    /// Pencere mesajı bizim komutumuzsa istek. Aynı yayın birden çok pencereye gelebilir;
    /// istek dosyası ilkinde silindiği için bir kez işlenir (sonrakiler `Some(None)`).
    pub fn decode_message(inbox: &Path, msg: *const std::ffi::c_void) -> Option<Option<Launch>> {
        if msg.is_null() {
            return None;
        }
        let msg = unsafe { &*(msg as *const MSG) };
        let id = message_id();
        if id == 0 || msg.message != id {
            return None;
        }
        let file = inbox.join((msg.lParam.0 as u32).to_string());
        let text = std::fs::read_to_string(&file).ok();
        let _ = std::fs::remove_file(&file);
        Some(text.and_then(|t| Launch::decode(&t)))
    }

    /// Görev çubuğunda sağ tık menüsüne "Yeni sekme" ve "Yeni gizli sekme" ekler.
    pub fn set_jump_list() {
        if let Err(err) = unsafe { build_jump_list() } {
            eprintln!("hafif: görev çubuğu menüsü kurulamadı: {err}");
        }
    }

    unsafe fn build_jump_list() -> windows::core::Result<()> {
        let exe = std::env::current_exe().map_err(|_| windows::core::Error::empty())?;
        let exe = HSTRING::from(exe.as_os_str());
        unsafe {
            // Ana iş parçacığı zaten COM'a bağlı olabilir; sonucu önemsiz.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
            let mut slots = 0u32;
            let _removed: IObjectArray = list.BeginList(&mut slots)?;
            let tasks: IObjectCollection =
                CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
            // Simge numaraları build.rs'teki kaynaklar: 1 Hafif, 2 gizli sekme.
            for (arg, title, icon) in [
                (ARG_NEW_TAB, "Yeni sekme", -1),
                (ARG_PRIVATE, "Yeni gizli sekme", -2),
            ] {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.SetPath(&exe)?;
                link.SetArguments(&HSTRING::from(arg))?;
                link.SetIconLocation(&exe, icon)?;
                link.SetDescription(&HSTRING::from(title))?;
                let store: IPropertyStore = link.cast()?;
                store.SetValue(&PKEY_Title, &PROPVARIANT::from(title))?;
                store.Commit()?;
                tasks.AddObject(&link)?;
            }
            let tasks: IObjectArray = tasks.cast()?;
            list.AddUserTasks(&tasks)?;
            list.CommitList()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_launch_arguments() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Launch::from_args(args(&["hafif"])), None);
        assert_eq!(
            Launch::from_args(args(&["hafif", ARG_NEW_TAB])),
            Some(Launch::NewTab)
        );
        assert_eq!(
            Launch::from_args(args(&["hafif", ARG_NEW_TAB, ARG_PRIVATE])),
            Some(Launch::PrivateTab)
        );
        assert_eq!(
            Launch::from_args(args(&["hafif", "https://a.example/?q=1"])),
            Some(Launch::Open("https://a.example/?q=1".into()))
        );
    }

    #[test]
    fn requests_survive_the_trip_between_processes() {
        for l in [
            Launch::NewTab,
            Launch::PrivateTab,
            Launch::Open("https://a.example/ç?b=1".into()),
        ] {
            assert_eq!(Launch::decode(&l.encode()), Some(l));
        }
        assert_eq!(Launch::decode(""), None);
    }

    #[test]
    fn outside_programs_cannot_open_dangerous_addresses() {
        for bad in [
            "javascript:alert(1)",
            "data:text/html,x",
            "javascript://https://a",
            "--baska",
            "yok-boyle-dosya.html",
            "https://a\nb",
        ] {
            assert_eq!(openable(bad), None, "{bad}");
        }
    }

    #[test]
    fn files_become_file_addresses() {
        assert_eq!(file_url("/a b/ç.html"), "file:///a%20b/%C3%A7.html");
        #[cfg(windows)]
        assert_eq!(file_url(r"\\?\C:\a b\x.html"), "file:///C:/a%20b/x.html");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn second_process_reaches_the_first() {
        let dir = std::env::temp_dir().join(format!("hafif-soket-{}", std::process::id()));
        let socket = dir.join("hafif.sock");
        assert!(!hand_over_to_running(&socket, None));
        let (tx, rx) = std::sync::mpsc::channel();
        listen(&socket, move |l| tx.send(l).unwrap());
        let wanted = Launch::Open("https://a.example/".into());
        assert!(hand_over_to_running(&socket, Some(&wanted)));
        let got = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(got, wanted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn window_message_is_handled_once() {
        use ::windows::Win32::Foundation::LPARAM;
        use ::windows::Win32::UI::WindowsAndMessaging::{MSG, RegisterWindowMessageW};
        let dir = std::env::temp_dir().join(format!("hafif-istek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("42"), "https://a.example/").unwrap();
        let msg = MSG {
            message: unsafe { RegisterWindowMessageW(::windows::core::w!("Hafif.Komut.v1")) },
            lParam: LPARAM(42),
            ..Default::default()
        };
        let other = MSG::default();
        let ptr = (&raw const msg).cast();
        assert_eq!(
            decode_message(&dir, ptr),
            Some(Some(Launch::Open("https://a.example/".into())))
        );
        assert_eq!(decode_message(&dir, ptr), Some(None));
        assert_eq!(decode_message(&dir, (&raw const other).cast()), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
