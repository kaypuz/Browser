//! Windows'ta Hafif'in simgesini ve dosya bilgilerini .exe dosyasının içine gömer.

fn main() {
    println!("cargo:rerun-if-changed=assets/hafif.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // Simge Windows araçlarıyla (rc.exe) derlenir; sadece Windows'ta, Windows için derlerken.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/hafif.ico")
            .set("ProductName", "Hafif")
            .set("FileDescription", "Hafif web tarayıcısı");
        if let Err(err) = res.compile() {
            println!("cargo:warning=simge eklenemedi: {err}");
        }
    }
}
