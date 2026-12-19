//! Adres çubuğuna yazılanı gidilecek bir URL'ye çevirir.
//!
//! "ornek.com" → "https://ornek.com", "localhost:3000" → "http://localhost:3000",
//! "rust dili nedir" → arama motoru adresi.

/// Kullanıcının yazdığı metni yüklenecek URL'ye çevirir.
/// `search_template` içindeki `{}` aranan kelimelerle değiştirilir.
/// Boş girdi için `None` döner.
pub fn resolve(input: &str, search_template: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if has_scheme(input) {
        return Some(input.to_string());
    }
    if !input.contains(char::is_whitespace) {
        let host = host_part(input);
        if is_local_host(host) {
            return Some(format!("http://{input}"));
        }
        if looks_like_domain(host) {
            return Some(format!("https://{input}"));
        }
    }
    Some(search_template.replace("{}", &encode_query(input)))
}

fn has_scheme(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    [
        "http://",
        "https://",
        "file://",
        "about:",
        "data:",
        "view-source:",
    ]
    .iter()
    .any(|scheme| lower.starts_with(scheme))
}

/// "ornek.com:8080/yol?x=1" → "ornek.com"
fn host_part(input: &str) -> &str {
    let end = input.find(['/', '?', '#']).unwrap_or(input.len());
    let authority = &input[..end];
    match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
        _ => authority,
    }
}

fn is_local_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || is_ipv4(host)
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok())
}

fn looks_like_domain(host: &str) -> bool {
    let Some((name, tld)) = host.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && !name.starts_with('.')
        && tld.chars().count() >= 2
        && tld.chars().all(char::is_alphabetic)
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.')
}

/// Arama metnini URL sorgusuna uygun hale getirir (boşluk → `+`).
fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DDG: &str = "https://duckduckgo.com/?q={}";

    #[test]
    fn empty_input_goes_nowhere() {
        assert_eq!(resolve("   ", DDG), None);
    }

    #[test]
    fn full_urls_are_kept() {
        assert_eq!(
            resolve("https://rust-lang.org", DDG).unwrap(),
            "https://rust-lang.org"
        );
        assert_eq!(
            resolve("  HTTP://Ornek.com/a ", DDG).unwrap(),
            "HTTP://Ornek.com/a"
        );
        assert_eq!(resolve("about:blank", DDG).unwrap(), "about:blank");
    }

    #[test]
    fn bare_domains_get_https() {
        assert_eq!(
            resolve("rust-lang.org", DDG).unwrap(),
            "https://rust-lang.org"
        );
        assert_eq!(
            resolve("docs.rs/wry/latest?x=1", DDG).unwrap(),
            "https://docs.rs/wry/latest?x=1"
        );
        assert_eq!(
            resolve("ornek.com.tr:8443", DDG).unwrap(),
            "https://ornek.com.tr:8443"
        );
        assert_eq!(
            resolve("türkçe.com.tr", DDG).unwrap(),
            "https://türkçe.com.tr"
        );
    }

    #[test]
    fn local_addresses_get_http() {
        assert_eq!(
            resolve("localhost:3000", DDG).unwrap(),
            "http://localhost:3000"
        );
        assert_eq!(
            resolve("192.168.1.1/admin", DDG).unwrap(),
            "http://192.168.1.1/admin"
        );
    }

    #[test]
    fn everything_else_is_searched() {
        assert_eq!(
            resolve("rust dili nedir", DDG).unwrap(),
            "https://duckduckgo.com/?q=rust+dili+nedir"
        );
        assert_eq!(
            resolve("merhaba", DDG).unwrap(),
            "https://duckduckgo.com/?q=merhaba"
        );
        assert_eq!(
            resolve("1.5", DDG).unwrap(),
            "https://duckduckgo.com/?q=1.5"
        );
        assert_eq!(
            resolve("c++ & ç", DDG).unwrap(),
            "https://duckduckgo.com/?q=c%2B%2B+%26+%C3%A7"
        );
    }
}
