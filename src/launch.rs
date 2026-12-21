//! Komut satırından gelen istekler ve Windows görev çubuğu menüsü (atlama listesi).
//!
//! Görev çubuğunda Hafif'e sağ tıklayınca "Yeni sekme" ve "Yeni gizli sekme" çıkar.
//! Bunlar `hafif.exe --yeni-sekme` / `--gizli` ile yeni bir süreç başlatır; Hafif zaten
//! açıksa yeni süreç isteği açık pencereye iletir ve hemen kapanır, böylece her şey
//! tek pencerede, tek tarayıcı verisiyle kalır.

/// Açılışta ya da ikinci kez çalıştırılınca istenen iş.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    NewTab,
    PrivateTab,
}

pub const ARG_NEW_TAB: &str = "--yeni-sekme";
pub const ARG_PRIVATE: &str = "--gizli";

impl Launch {
    pub fn from_args<I: IntoIterator<Item = String>>(args: I) -> Option<Self> {
        let mut found = None;
        for arg in args {
            match arg.as_str() {
                ARG_PRIVATE => return Some(Self::PrivateTab),
                ARG_NEW_TAB => found = Some(Self::NewTab),
                _ => {}
            }
        }
        found
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn code(self) -> usize {
        match self {
            Self::NewTab => 1,
            Self::PrivateTab => 2,
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn from_code(code: usize) -> Option<Self> {
        match code {
            1 => Some(Self::NewTab),
            2 => Some(Self::PrivateTab),
            _ => None,
        }
    }
}

#[cfg(windows)]
pub use windows_impl::{decode_message, hand_over_to_running, set_jump_list};

#[cfg(windows)]
mod windows_impl {
    use super::{ARG_NEW_TAB, ARG_PRIVATE, Launch};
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
    pub fn hand_over_to_running(launch: Option<Launch>) -> bool {
        let id = message_id();
        unsafe {
            let mutex = CreateMutexW(None, false, w!("Local\\Hafif-tek-pencere"));
            let already = GetLastError() == ERROR_ALREADY_EXISTS;
            match mutex {
                // Tanıtıcı hiç kapatılmaz: süreç boyunca açık kalır, süreç bitince Windows bırakır.
                Ok(_) if !already => return false,
                Ok(_) => {}
                Err(_) => return false,
            }
            if id == 0 {
                return false;
            }
            // Açık pencere öne gelebilsin (Windows başka sürecin öne çıkmasını engeller).
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let code = launch.unwrap_or(Launch::NewTab).code();
            PostMessageW(
                Some(HWND_BROADCAST),
                id,
                WPARAM(code),
                LPARAM(GetCurrentProcessId() as isize),
            )
            .is_ok()
        }
    }

    /// Pencere mesajı bizim komutumuzsa: (istek, gönderen süreç). Aynı yayın birden çok
    /// pencereye gelebildiği için gönderen süreç numarasıyla tekrarlar ayıklanır.
    pub fn decode_message(msg: *const std::ffi::c_void) -> Option<(Launch, isize)> {
        if msg.is_null() {
            return None;
        }
        let msg = unsafe { &*(msg as *const MSG) };
        let id = message_id();
        if id == 0 || msg.message != id {
            return None;
        }
        Launch::from_code(msg.wParam.0).map(|l| (l, msg.lParam.0))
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
        for l in [Launch::NewTab, Launch::PrivateTab] {
            assert_eq!(Launch::from_code(l.code()), Some(l));
        }
        assert_eq!(Launch::from_code(0), None);
    }
}
