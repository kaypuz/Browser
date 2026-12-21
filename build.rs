//! Windows'ta Hafif'in simgesini ve dosya bilgilerini .exe dosyasının içine gömer.

fn main() {
    println!("cargo:rerun-if-changed=assets/hafif.ico");
    println!("cargo:rerun-if-changed=assets/hafif-gizli.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // Simge Windows araçlarıyla (rc.exe) derlenir; sadece Windows'ta, Windows için derlerken.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        // 1: Hafif simgesi. 2: görev çubuğu menüsündeki "Yeni gizli sekme" simgesi.
        res.set_icon_with_id("assets/hafif.ico", "1")
            .set_icon_with_id("assets/hafif-gizli.ico", "2")
            .set("ProductName", "Hafif")
            .set("FileDescription", "Hafif web tarayıcısı");
        if let Err(err) = res.compile() {
            println!("cargo:warning=simge eklenemedi: {err}");
        }
    }
}
