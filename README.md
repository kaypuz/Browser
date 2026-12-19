# Hafif

Rust ile yazılmış, az RAM ve az ekran kartı belleği (VRAM) kullanmaya odaklanan bir web tarayıcısı.
Windows, macOS ve Linux'ta çalışır.

## Nasıl çalışır?

Hafif sayfa çizme motorunu sıfırdan yazmaz; işletim sisteminin hazır motorunu kullanır:

| Sistem  | Motor                    |
|---------|--------------------------|
| Windows | Microsoft Edge WebView2  |
| macOS   | WKWebView (Safari motoru)|
| Linux   | WebKitGTK 4.1            |

Pencere, sekmeler, adres çubuğu ve kaynak yönetimi Rust ile yazıldı
([wry](https://github.com/tauri-apps/wry) + [tao](https://github.com/tauri-apps/tao)).
Bu sayede bütün siteler (YouTube, Gmail vb.) çalışır ve tarayıcının kendi dosyası 1–2 MB kadardır.

**Dürüst not:** Bir tarayıcının bellek tüketiminin çoğu açık olan sitelerden gelir. Rust tek başına
RAM'i düşürmez; Rust'ın katkısı kararlılık ve güvenliktir. Hafif'in tasarrufu aşağıdaki özelliklerden gelir.

## Kaynak tasarrufu sağlayan özellikler

- **Sekme uyutma:** Arka planda belirli süre (varsayılan 10 dakika) kullanılmayan sekmenin motoru
  tamamen kapatılır; sadece adresi ve başlığı saklanır. Uyuyan sekme ☾ işaretiyle soluk görünür ve
  tıklayınca kaldığı adresten yeniden yüklenir.
- **Hepsini şimdi uyut:** Araç çubuğundaki ay düğmesi, öndeki dışındaki tüm sekmeleri anında uyutur.
- **Uyuyarak geri gelen oturum:** Tarayıcıyı kapatıp açınca sekmeler geri gelir ama sadece öndeki yüklenir.
- **Ekran kartı hızlandırmasını kapatma:** VRAM kullanımını neredeyse sıfıra indirir. Karşılığında
  video ve animasyonlar işlemciye yüklenir. (Windows ve Linux; macOS'ta sistem yönetir.)
- **Düşük bellek modu:** Windows'ta site başına tek süreç kullanılır ve arka plandaki sekmelere
  WebView2 üzerinden "az bellek kullan" bildirimi gider. Linux'ta geri/ileri önbelleği kapatılır.

### Ölçüm (Linux, sanal ekran, sürüm derlemesi)

Bu ölçümler ekran kartı olmayan bir sunucuda alındı. Test sayfalarının her biri bilerek ~40 MB veri tutuyor.

| Durum | Toplam bellek |
|---|---|
| 3 sekme açık ve uyanık | ~1050 MB (RSS) |
| Aynı 3 sekme, arka plandakiler uyutulunca | ~610 MB (RSS) |
| Tek boş sekme, hızlandırma açık (yazılımsal OpenGL) | ~490 MB (PSS) |
| Tek boş sekme, hızlandırma kapalı | ~220 MB (PSS) |

Gerçek bir bilgisayarda rakamlar farklı olacaktır. Kendi makinende Görev Yöneticisi'yle
karşılaştırman en doğrusu.

## Kısayollar

| Kısayol | İş |
|---|---|
| Ctrl+T | Yeni sekme |
| Ctrl+W | Sekmeyi kapat |
| Ctrl+Tab / Ctrl+Shift+Tab | Sonraki / önceki sekme |
| Ctrl+L veya F6 | Adres çubuğuna git |
| F5 / Ctrl+R | Yenile |
| Alt+Sol / Alt+Sağ | Geri / İleri |
| Orta tık (sekmede) | Sekmeyi kapat |

macOS'ta Ctrl yerine Cmd de çalışır.

## İndirme

Her `git push` sonrası GitHub Actions üç sistem için de derler. Deponun **Actions** sekmesinde son
çalışmayı açıp `hafif-Windows`, `hafif-macOS` veya `hafif-Linux` dosyasını indirebilirsin.

- **Windows:** Windows 11'de WebView2 hazır gelir. Windows 10'da yoksa
  [Microsoft'un sayfasından](https://developer.microsoft.com/microsoft-edge/webview2/) "Evergreen Runtime" kur.
- **Linux:** `sudo apt install libwebkit2gtk-4.1-0` (Ubuntu/Debian) veya dağıtımının WebKitGTK 4.1 paketi.
- **macOS:** Ek bir şey gerekmez. İmzasız olduğu için ilk açılışta sağ tık → Aç demen gerekir.

## Kaynaktan derleme

[Rust](https://rustup.rs) 1.92 veya daha yenisi gerekir.

```bash
# Linux'ta önce (Ubuntu/Debian):
sudo apt install libwebkit2gtk-4.1-dev

cargo run --release    # derle ve çalıştır
cargo test             # testler
```

## Dosyalar nerede?

| | Windows | Linux | macOS |
|---|---|---|---|
| Ayarlar | `%APPDATA%\hafif\settings.json` | `~/.config/hafif/settings.json` | `~/Library/Application Support/hafif/settings.json` |
| Oturum, çerezler | `%LOCALAPPDATA%\hafif\` | `~/.local/share/hafif/` | `~/Library/Application Support/hafif/` |

## Henüz olmayanlar

- Reklam engelleyici (en büyük RAM kazancını sağlayacak bir sonraki adım)
- Yer imleri ve geçmiş sayfası
- İndirmeler listesi (şimdilik dosyalar İndirilenler klasörüne iner ve bildirim çıkar)
- Gizli pencere
- Eklentiler
- Açılır pencereler (ör. "Google ile giriş yap") ayrı pencere yerine yeni sekmede açılır;
  bazı giriş akışları bu yüzden çalışmayabilir.

## Proje yapısı

```
src/
  main.rs        pencere ve olay döngüsü
  browser.rs     sekmeler ↔ webview'ler, uyutma, oturum, arayüzle mesajlaşma
  tabs.rs        sekme listesi mantığı (test edilir)
  address.rs     adres çubuğu: URL mi arama mı? (test edilir)
  config.rs      ayarlar ve oturum dosyaları (test edilir)
  platform.rs    Windows / Linux'a özel kaynak ayarları
  ui/chrome.html sekme çubuğu, adres çubuğu, ayarlar paneli
  ui/content.js  sayfalara eklenen kısayol betiği
```
