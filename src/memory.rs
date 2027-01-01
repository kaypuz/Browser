//! RAM göstergesi: Hafif'in ve açtığı motor süreçlerinin toplam belleği.
//!
//! - Windows: süreç ağacındaki her sürecin özel çalışma kümesi (Görev Yöneticisi'nin
//!   gösterdiği sayı).
//! - Linux: PSS; süreçlerin ortak kullandığı bellek bir kez sayılır.
//! - macOS: motor süreçlerini sistem başlattığı için Hafif'e ait olanlar ayırt
//!   edilemez; yanlış sayı göstermektense gösterge hiç çıkmaz.

pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// Toplam bellek, bayt. Ölçülemezse `None`.
pub fn measure() -> Option<u64> {
    let total: u64 = own_processes().into_iter().filter_map(process_bytes).sum();
    (total > 0).then_some(total)
}

/// Hafif'in kendisi ve açtığı bütün motor süreçleri.
pub fn own_processes() -> Vec<u32> {
    tree(std::process::id(), &processes())
}

/// `root` ve ondan türeyen bütün süreçler. `all`: (süreç, onu başlatan süreç).
fn tree(root: u32, all: &[(u32, u32)]) -> Vec<u32> {
    let mut found = vec![root];
    let mut next = 0;
    while next < found.len() {
        let parent = found[next];
        for (pid, by) in all {
            if *by == parent && !found.contains(pid) {
                found.push(*pid);
            }
        }
        next += 1;
    }
    found
}

/// Göstergede yazan metin: "312 MB", "1,4 GB".
pub fn label(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    }
}

#[cfg(target_os = "linux")]
fn processes() -> Vec<(u32, u32)> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // "123 (ad) S 45 …": ad boşluk ve parantez içerebilir, son ")" esas alınır.
            let after = stat.rsplit_once(')')?.1;
            Some((pid, after.split_whitespace().nth(1)?.parse().ok()?))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn process_bytes(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("Pss:"))?;
    let kb: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(windows)]
fn processes() -> Vec<(u32, u32)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            out.push((entry.th32ProcessID, entry.th32ParentProcessID));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

#[cfg(windows)]
fn process_bytes(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut new = PROCESS_MEMORY_COUNTERS_EX2::default();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let bytes = if GetProcessMemoryInfo(process, (&raw mut new).cast(), size).is_ok() {
            Some(new.PrivateWorkingSetSize as u64)
        } else {
            // Eski Windows 10 sürümleri özel çalışma kümesini vermez; en yakını ayrılan bellek.
            let mut old = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            GetProcessMemoryInfo(process, (&raw mut old).cast(), size)
                .is_ok()
                .then_some(old.PrivateUsage as u64)
        };
        let _ = CloseHandle(process);
        bytes
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn processes() -> Vec<(u32, u32)> {
    Vec::new()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_bytes(_pid: u32) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_own_descendants() {
        let all = [(0, 0), (10, 1), (11, 10), (12, 11), (20, 1), (21, 20)];
        assert_eq!(tree(10, &all), vec![10, 11, 12]);
        assert_eq!(tree(99, &all), vec![99]);
        assert_eq!(tree(0, &all), vec![0]);
    }

    #[test]
    fn labels_are_short() {
        assert_eq!(label(312 * 1024 * 1024), "312 MB");
        assert_eq!(label(1434 * 1024 * 1024), "1,4 GB");
    }

    #[test]
    fn measures_this_process() {
        assert_eq!(measure().is_some_and(|b| b > 100_000), SUPPORTED);
    }
}
