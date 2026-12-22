//! Hafif'i varsayılan tarayıcı yapma.
//!
//! - Windows: Hafif kullanıcının kayıt defterine tarayıcı olarak yazılır (yönetici izni
//!   gerekmez) ve Windows'un "Varsayılan uygulamalar" sayfası açılır. Son seçimi Windows
//!   kullanıcıya bırakır; hiçbir program kendini sessizce varsayılan yapamaz.
//! - Linux: `hafif.desktop` yazılır ve `xdg-settings` ile varsayılan yapılır.
//! - macOS: bunun için bir uygulama paketi (.app) gerekir; Hafif tek dosya olduğundan
//!   şimdilik desteklenmez.

use std::path::Path;

pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// Başarılı olunca kullanıcıya ne söyleneceği.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Outcome {
    Done,
    /// Sistem ayarları açıldı; kullanıcı orada onaylamalı.
    ConfirmInSystemSettings,
}

pub fn is_default() -> bool {
    imp::is_default()
}

pub fn make_default() -> Result<Outcome, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    imp::make_default(&exe)
}

/// Hafif başka bir klasöre taşındıysa eski kaydı düzeltir; hiç kayıt yoksa dokunmaz.
pub fn refresh() {
    if let Ok(exe) = std::env::current_exe() {
        imp::refresh(&exe);
    }
}

#[cfg(windows)]
mod imp {
    use super::{Outcome, Path};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::{
        ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
        SHChangeNotify, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, PWSTR, w};

    /// Kayıt defterindeki adlar. Denemeler başka bir adla çalışır.
    pub struct Names {
        pub app: &'static str,
        pub prog_id: &'static str,
    }

    const HAFIF: Names = Names {
        app: "Hafif",
        prog_id: "HafifHTML",
    };

    /// (anahtar, değer adı, değer); boş ad anahtarın varsayılan değeridir.
    pub fn entries(names: &Names, exe: &str) -> Vec<(String, String, String)> {
        let class = format!("Software\\Classes\\{}", names.prog_id);
        let client = format!("Software\\Clients\\StartMenuInternet\\{}", names.app);
        let caps = format!("{client}\\Capabilities");
        let icon = format!("{exe},-1");
        let entry = |k: &str, n: &str, v: &str| (k.to_string(), n.to_string(), v.to_string());
        let mut out = vec![
            entry(&class, "", "Hafif belgesi"),
            entry(&class, "URL Protocol", ""),
            entry(&format!("{class}\\DefaultIcon"), "", &icon),
            entry(
                &format!("{class}\\shell\\open\\command"),
                "",
                &format!("\"{exe}\" \"%1\""),
            ),
            entry(&client, "", names.app),
            entry(&format!("{client}\\DefaultIcon"), "", &icon),
            entry(
                &format!("{client}\\shell\\open\\command"),
                "",
                &format!("\"{exe}\""),
            ),
            entry(&caps, "ApplicationName", names.app),
            entry(
                &caps,
                "ApplicationDescription",
                "Az RAM kullanan hafif web tarayıcısı",
            ),
            entry(&caps, "ApplicationIcon", &icon),
            entry("Software\\RegisteredApplications", names.app, &caps),
        ];
        for scheme in ["http", "https"] {
            out.push(entry(
                &format!("{caps}\\URLAssociations"),
                scheme,
                names.prog_id,
            ));
        }
        for ext in [".htm", ".html"] {
            out.push(entry(
                &format!("{caps}\\FileAssociations"),
                ext,
                names.prog_id,
            ));
        }
        out
    }

    fn write(key: &str, name: &str, value: &str) -> Result<(), String> {
        let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
        unsafe {
            let mut handle = HKEY::default();
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut handle,
                None,
            )
            .ok()
            .map_err(|e| e.message())?;
            let result = RegSetValueExW(handle, &HSTRING::from(name), None, REG_SZ, Some(&bytes));
            let _ = RegCloseKey(handle);
            result.ok().map_err(|e| e.message())
        }
    }

    pub fn read(key: &str, name: &str) -> Option<String> {
        let mut buffer = vec![0u16; 2048];
        let mut size = (buffer.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    pub fn register(names: &Names, exe: &Path) -> Result<(), String> {
        for (key, name, value) in entries(names, &exe.to_string_lossy()) {
            write(&key, &name, &value)?;
        }
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        Ok(())
    }

    pub fn is_default() -> bool {
        let mut buffer = [0u16; 256];
        let mut size = buffer.len() as u32;
        let found = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_PROGID,
                w!("https"),
                PCWSTR::null(),
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut size,
            )
        };
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(0);
        found.is_ok() && String::from_utf16_lossy(&buffer[..end]) == HAFIF.prog_id
    }

    pub fn make_default(exe: &Path) -> Result<Outcome, String> {
        register(&HAFIF, exe)?;
        let opened = unsafe {
            // Arka plan iş parçacığında çalışır; ShellExecute COM isteyebilir.
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:defaultapps?registeredAppUser=Hafif"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecute 32'den büyük değer dönerse başarılıdır.
        if opened.0 as usize > 32 {
            Ok(Outcome::ConfirmInSystemSettings)
        } else {
            Err("Windows ayarları açılamadı".into())
        }
    }

    pub fn refresh(exe: &Path) {
        let command = format!("Software\\Classes\\{}\\shell\\open\\command", HAFIF.prog_id);
        let wanted = format!("\"{}\" \"%1\"", exe.to_string_lossy());
        if read(&command, "").is_some_and(|now| now != wanted)
            && let Err(err) = register(&HAFIF, exe)
        {
            eprintln!("hafif: varsayılan tarayıcı kaydı yenilenemedi: {err}");
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegDeleteTreeW};

        #[test]
        fn registers_as_a_browser_and_reads_back() {
            const TEST: Names = Names {
                app: "HafifDeneme",
                prog_id: "HafifDenemeHTML",
            };
            register(&TEST, Path::new("C:\\Uygulama Çantası\\hafif.exe")).unwrap();
            let all = entries(&TEST, "C:\\Uygulama Çantası\\hafif.exe");
            let ok = all
                .iter()
                .all(|(key, name, value)| read(key, name).as_ref() == Some(value));
            unsafe {
                for key in [
                    "Software\\Classes\\HafifDenemeHTML",
                    "Software\\Clients\\StartMenuInternet\\HafifDeneme",
                ] {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
                }
                let _ = RegDeleteKeyValueW(
                    HKEY_CURRENT_USER,
                    w!("Software\\RegisteredApplications"),
                    w!("HafifDeneme"),
                );
            }
            assert!(ok);
            assert!(read("Software\\Classes\\HafifDenemeHTML", "").is_none());
        }

        #[test]
        fn asking_for_the_default_browser_works() {
            let _ = is_default();
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Outcome, Path};
    use std::path::PathBuf;
    use std::process::Command;

    const DESKTOP: &str = "hafif.desktop";

    fn desktop_file() -> Option<PathBuf> {
        Some(dirs::data_dir()?.join("applications").join(DESKTOP))
    }

    pub fn desktop_entry(exe: &str) -> String {
        let mut quoted = String::new();
        for c in exe.chars() {
            match c {
                '%' => quoted.push_str("%%"),
                // Dosya biçimi önce `\\`yi çözer, sonra tırnak içi kuralı uygulanır.
                '"' | '`' | '$' => {
                    quoted.push_str("\\\\");
                    quoted.push(c);
                }
                '\\' => quoted.push_str("\\\\\\\\"),
                _ => quoted.push(c),
            }
        }
        // `xdg-settings` tırnaklı yolu çözemiyor; tırnak sadece gerekiyorsa konur.
        let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
        if !exe.chars().all(plain) {
            quoted = format!("\"{quoted}\"");
        }
        format!(
            "[Desktop Entry]\nType=Application\nName=Hafif\nComment=Az RAM kullanan hafif web tarayıcısı\n\
             Exec={quoted} %u\nIcon=hafif\nTerminal=false\nCategories=Network;WebBrowser;\n\
             MimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;\n"
        )
    }

    fn register(exe: &Path) -> Result<(), String> {
        let file = desktop_file().ok_or("uygulama klasörü bulunamadı")?;
        let write = |path: &Path, data: &[u8]| {
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(path, data))
                .map_err(|e| e.to_string())
        };
        write(&file, desktop_entry(&exe.to_string_lossy()).as_bytes())?;
        if let Some(data) = dirs::data_dir() {
            let icon = data.join("icons/hicolor/scalable/apps/hafif.svg");
            let _ = write(&icon, include_bytes!("../assets/hafif.svg"));
        }
        Ok(())
    }

    pub fn is_default() -> bool {
        Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == DESKTOP)
    }

    pub fn make_default(exe: &Path) -> Result<Outcome, String> {
        register(exe)?;
        let run = |program: &str, args: &[&str]| {
            Command::new(program)
                .args(args)
                .output()
                .is_ok_and(|out| out.status.success())
        };
        let done = run("xdg-settings", &["set", "default-web-browser", DESKTOP])
            || run(
                "xdg-mime",
                &[
                    "default",
                    DESKTOP,
                    "x-scheme-handler/http",
                    "x-scheme-handler/https",
                    "text/html",
                ],
            );
        if done {
            Ok(Outcome::Done)
        } else {
            Err("xdg-utils kurulu olmalı".into())
        }
    }

    pub fn refresh(exe: &Path) {
        let wanted = desktop_entry(&exe.to_string_lossy());
        if desktop_file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .is_some_and(|now| now != wanted)
            && let Err(err) = register(exe)
        {
            eprintln!("hafif: varsayılan tarayıcı kaydı yenilenemedi: {err}");
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn desktop_entry_quotes_the_program_path() {
            let text = super::desktop_entry("/ev/100% $x/hafif");
            assert!(text.contains("Exec=\"/ev/100%% \\\\$x/hafif\" %u\n"));
            assert!(text.contains("x-scheme-handler/https;"));
            assert!(super::desktop_entry("/opt/hafif").contains("Exec=/opt/hafif %u\n"));
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::{Outcome, Path};

    pub fn is_default() -> bool {
        false
    }

    pub fn make_default(_exe: &Path) -> Result<Outcome, String> {
        Err("bu sistemde desteklenmiyor".into())
    }

    pub fn refresh(_exe: &Path) {}
}
