<p align="center"><img src="assets/hafif-256.png" width="128" alt="Hafif logosu: beyaz bir tüy"></p>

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

Pencere, sekmeler, adres çubuğu, reklam engelleyici ve kaynak yönetimi Rust ile yazıldı
([wry](https://github.com/tauri-apps/wry) + [tao](https://github.com/tauri-apps/tao)).
Bu sayede bütün siteler (YouTube, Gmail vb.) çalışır ve tarayıcının kendi dosyası 1–2 MB kadardır.

**Dürüst not:** Bir tarayıcının bellek tüketiminin çoğu açık olan sitelerden gelir. Rust tek başına
RAM'i düşürmez; Rust'ın katkısı kararlılık ve güvenliktir. Hafif'in tasarrufu aşağıdaki özelliklerden gelir.

## Reklam engelleyici

Hafif, [Brave tarayıcısının açık kaynak reklam engelleme motorunu](https://github.com/brave/adblock-rust)
(MPL-2.0) kullanır. Motor, uBlock Origin ve AdBlock gibi eklentilerin kullandığı filtre listelerinin
tamamını anlar.

- **İstekler hiç yapılmaz:** reklam ve takipçi sunucularına giden istekler, adresinde reklam
  kalıbı olanlar (`/ads/banner…` gibi) ve reklam çerçeveleri yüklenmez. Bu, modern sitelerde en
  büyük RAM ve işlemci kazancını sağlar.
- **Boş kutular gizlenir:** reklamdan kalan alanlar ve sitenin kendi koyduğu reklam kutuları
  (kozmetik filtreler) sayfada görünmez. Sonradan eklenen kutular da yakalanır.
- Araç çubuğundaki **kalkan** düğmesi engelleyiciyi açıp kapatır; sayfa hemen yeniden yüklenir.
  Kalkan yeşilse açık, üstü çizgiliyse kapalıdır.
- Listeler: [EasyList](https://easylist.to), [EasyPrivacy](https://easylist.to) ve Türk siteleri için
  [AdGuard Türkçe](https://github.com/AdguardTeam/AdGuardFilters) (~147 bin kural). İlk açılışta
  GitHub üzerinden indirilir, 4 günde bir kendiliğinden güncellenir. Ayarlar'daki
  "Listeleri şimdi güncelle" ile elle de güncellenebilir. Listeler tarayıcının içine gömülmez.
- Listeler indirilene kadar ya da internet yokken, büyük reklam ağlarından oluşan kısa bir yerleşik liste kullanılır.
- Windows'ta WebView2 her isteği ve her gömülü çerçeveyi motora sorar.
  Linux ve macOS'ta ağ kuralları WebKit'in yerleşik içerik engelleyicisine çevrilir (yaklaşık
  114 bin kural): bir kez derlenir ve sonraki açılışlarda diskten hazır yüklenir.
- Derlenmiş motor diske kaydedilir; tarayıcı açıldıktan yarım saniye sonra engelleme hazırdır.
  Motor tarayıcının ana sürecinde birkaç on MB bellek kullanır.

**Sınırlar:** Sayfanın içinde çalışan reklam önleyici betikleri (uBlock'un "scriptlet"leri) henüz
desteklenmez; bu yüzden YouTube video reklamları gibi sitenin kendi oynatıcısına gömülü reklamlar
ve bazı "reklam engelleyiciyi kapat" uyarıları geçebilir. Gömülü çerçevelerin içindeki kutular
gizlenmez (istekleri yine engellenir).

## Koyu mod

- Araç çubuğundaki **ay/güneş** düğmesi koyu ve açık mod arasında geçiş yapar.
- Ayarlar → Görünüm → Tema: "Sistem ayarını izle", "Açık" veya "Koyu".
- Koyu mod hem tarayıcının arayüzüne hem de sitelere uygulanır: kendi koyu teması olan siteler
  (`prefers-color-scheme` destekleyenler) otomatik olarak koyu görünür.
- **"Koyu temada her siteyi karart"** (isteğe bağlı): kendi koyu teması olmayan siteleri de renkleri
  ters çevirerek karartır. Zaten koyu olan sayfalara dokunmaz. Resim ve videolar geri çevrilir ama
  renkleri biraz soluk görünebilir; bu tekniğin bilinen bir yan etkisidir.

## Yer imleri

- Adres çubuğundaki **yıldıza** tıkla ya da **Ctrl+D**'ye bas: sayfa yer imlerine eklenir (tekrar basınca çıkar).
- Yer imleri adres çubuğunun altındaki **yer imleri çubuğunda** durur. Tıklayınca açılır;
  orta tık ya da Ctrl+tık yeni sekmede açar. Sırayı sürükleyip bırakarak değiştirebilirsin.
- Bir yer imine **sağ tıklayınca** ya da **"Tüm yer imleri"** düğmesine basınca yer imleri sayfası açılır:
  buradan adını değiştirebilir veya silebilirsin. Çubuğa sığmayanlar için "»" düğmesi çıkar.
- Çubuğu **Ctrl+Shift+B** ile ya da Ayarlar'dan gizleyebilirsin.
- Sitelerin simgeleri (favicon) yer imlerinde, sekmelerde, menüde ve geçmişte görünür. Simge
  yüklenemezse dünya simgesi çıkar. Gizli sekmelerin simgesi hiçbir yere kaydedilmez.

## Hafif menüsü

Sol üst köşedeki **Hafif logosuna** tıkla (ya da **Ctrl+Shift+A**). Sayfa sağa kayar, solda menü açılır:

- **Yeni sekme** ve **yeni gizli sekme** düğmeleri.
- **Sekme ara:** açık sekmelerde, kapatılanlarda ve geçmişte birlikte arar.
- **Açık sekmeler**, **En son kapatılan** ve **Geçmiş** listeleri; başlıklarına tıklayarak daraltabilirsin.
- Son kapatılan 25 sekme hatırlanır (gizli sekmeler hariç); **Ctrl+Shift+T** en son kapatılanı geri açar.
- Sayfaya ya da araç çubuğuna tıklayınca, veya Esc ile menü kapanır.

## Sekmeler

- **Sekmeler pencerenin en üstünde** (Windows): ayrı bir başlık çubuğu yoktur; küçült, büyüt ve kapat
  düğmeleri sekmelerle aynı satırdadır. Pencereyi sekmelerin yanındaki boş yerden tutup taşı; oraya çift
  tıklamak ekranı kaplatır. (Linux ve macOS'ta sistemin başlık çubuğu durur.)
- Sekmeye **sağ tıkla**: üstte küçük bir çubuk açılır: **Sabitle**, **Sessize al**, **Yenile**,
  **Çoğalt**, **Diğerlerini kapat**, **Kapat**.
- **Sabitlenen sekmeler** en solda, sadece simgeyle durur; "Diğerlerini kapat" onlara dokunmaz
  ve Hafif yeniden açıldığında yine sabit gelir.
- Sekmeleri **sürükleyip bırakarak** sıralayabilirsin.
- Ses çalan sekmede **hoparlör** simgesi çıkar; tıklayınca sekme sessize alınır, tekrar tıklayınca açılır.
- **Ctrl+1 … Ctrl+8** o sıradaki sekmeye, **Ctrl+9** son sekmeye geçer.

## Günlük kullanım

- **Adres önerileri:** adres çubuğuna yazarken yer imlerinden ve geçmişten uyan sayfalar listelenir
  (yer imleri yıldızla). Ok tuşlarıyla seçip Enter'a basabilirsin; ilk satır her zaman yazdığını arar.
- **Sayfada bul (Ctrl+F):** araç çubuğunun altında bir arama bandı açılır. Bütün eşleşmeler sarı,
  seçili olan turuncu boyanır; Enter / F3 sonrakine, Shift+Enter önceki eşleşmeye gider, Esc kapatır.
- **Yakınlaştırma (Ctrl+artı / Ctrl+eksi / Ctrl+0 ya da Ctrl+fare tekerleği):** her site için ayrı
  hatırlanır. %100 değilse adres çubuğunda yüzdesi görünür; tıklayınca sıfırlanır.
  Gizli sekmede yapılan yakınlaştırma kaydedilmez.
- **İndirilenler (Ctrl+J):** indirilen dosyaların listesi; "Aç" ve "Klasörde göster" düğmeleriyle.
  İndirme sürerken araç çubuğunda indirme simgesi çıkar. Gizli sekmede indirilenler Hafif kapanınca listeden düşer.
- **Yazdır / PDF olarak kaydet (Ctrl+P):** sistemin yazdırma penceresi açılır; PDF için yazıcı olarak
  "PDF olarak kaydet" / "Microsoft Print to PDF" / "Print to File" seç.
- Hepsi Hafif menüsünden de açılır.

## Kolaylık

- **Varsayılan tarayıcı** (Ayarlar → Genel, Windows ve Linux): başka programlarda tıklanan bağlantılar
  Hafif'te, açık pencerede yeni sekme olarak açılır. Windows son onayı kendi ayar sayfasında ister.
  Hafif'i sabit bir klasöre koyduktan sonra yap; klasörü taşırsan Hafif'i bir kez elle açman yeterli.
- **Okuma modu (F9 ya da adres çubuğundaki kitap düğmesi):** sayfadaki asıl yazı reklamsız, menüsüz,
  büyük ve rahat bir yazı tipiyle açılır. Esc ya da aynı düğme kapatır.
- **Yer imlerini içe aktar** (Ayarlar → Yer imleri ve geçmiş): bilgisayardaki Chrome, Edge, Brave,
  Chromium ya da Vivaldi profilleri listelenir; seçip "Aktar"a basınca yer imleri (klasörleri düzleştirilerek)
  eklenir. Zaten olanlar atlanır, o tarayıcıya hiçbir şey yazılmaz.
- **Güncelleme bildirimi:** Hafif açılışta, Ayarlar'ı açınca ve 3 saatte bir GitHub'daki son sürüme bakar. Yeni sürüm varsa araç
  çubuğunun altında bir bant çıkar: "İndirme sayfasını aç" ya da "Daha sonra" (bir gün sonra yeniden hatırlatır). Hafif kendini indirip
  kurmaz. Ayarlar → Hakkında'dan kapatılabilir ya da "Şimdi denetle" ile hemen bakılabilir.

## Gizlilik ve güvenlik

- Adres çubuğunun solunda **kilit** (https: bağlantı şifreli) ya da kırmızı **uyarı** (http: şifresiz)
  simgesi görünür; tıklayınca ne anlama geldiği yazar.
- **Her zaman güvenli bağlantı (HTTPS)** (Ayarlar → Gizlilik ve güvenlik, varsayılan kapalı): `http://`
  ile açılan siteler `https://` ile açılır. Yerel ağ adresleri (localhost, 192.168.x.x, .local…) çevrilmez.
  Windows'ta bağlantılar ve yönlendirmeler de istek gönderilmeden önce çevrilir, yani şifresiz istek hiç
  çıkmaz. Linux ve macOS'ta adres çubuğundan, yer imlerinden, yeni sekmede ya da başka programdan açılanlar
  için de öyledir; sayfa içindeki bir `http://` bağlantısına tıklayınca ise ilk istek şifresiz gidebilir.
  Site ısrarla https'ten http'ye geri yönlendirirse o oturumda http ile açılır. Bir siteyi yine de http ile
  açmak için adres çubuğuna başında `http://` ile yaz.
- **Kapatınca çerezleri ve site verilerini sil** (varsayılan kapalı): Hafif her açıldığında bütün sitelerden
  çıkış yapılmış olur. Geçmiş, yer imleri, indirilenler listesi ve kayıtlı şifreler silinmez. "Şimdi sil" düğmesi hemen siler.
- **Şifreleri kaydet** (Windows, varsayılan açık): giriş yapınca şifreyi kaydetmeyi önerir ve sonraki
  girişte doldurur. Şifreleri Hafif değil WebView2 saklar (Windows hesabına bağlı şifreleme ile, sadece bu
  bilgisayarda). Gizli sekmede kaydedilmez. Ayarlar'dan hepsi silinebilir; tek tek görme ve düzenleme yok.
- **Site izinleri:** kamera, mikrofon, konum, bildirimler ve ekran paylaşımı için "Site sorsun",
  "Her zaman izin ver" ya da "Her zaman engelle" (tüm siteler için). Windows'ta "Site sorsun" seçiliyken
  izin penceresi çıkar; Linux'ta (WebKitGTK soru penceresi göstermediği için) istek reddedilir.

## Görev çubuğu menüsü (Windows)

Görev çubuğunda Hafif simgesine sağ tıklayınca **Yeni sekme** ve **Yeni gizli sekme** çıkar.
Hafif zaten açıksa sekme açık pencerede açılır; ikinci bir pencere açılmaz. Hafif'i ikinci kez
çalıştırmak da açık pencerede yeni sekme açar. Komut satırından: `hafif --yeni-sekme`, `hafif --gizli`.

## Geçmiş

- **Ctrl+H** (macOS'ta Cmd+Y), Hafif menüsündeki **"Tüm geçmişi aç"** ya da Ayarlar'daki Geçmiş bölümü geçmiş sayfasını açar.
- Gün gün listelenir; başlıkta ya da adreste geçen kelimeyle arayabilirsin.
- Tek tek silebilir ya da **"Tüm geçmişi sil"** ile hepsini silebilirsin (yanlışlıkla silinmesin
  diye ikinci kez onay ister).
- En fazla 5000 adres saklanır; en eskiler kendiliğinden silinir.
- Ayarlar sayfasındaki **Geçmiş** bölümünde son ziyaretler görünür ve aranabilir.
- Ayarlar'dan geçmiş kaydını tamamen kapatabilirsin.

## Gizli sekme

- Sekme çubuğundaki **maske** düğmesi ya da **Ctrl+Shift+N** yeni bir gizli sekme açar.
  Gizli sekmeler mor maske işaretiyle, adres çubuğunda da **"Gizli"** etiketiyle görünür.
- Gizli sekmede gezdiğin sayfalar **geçmişe yazılmaz**, sekme **oturuma kaydedilmez**
  (tarayıcıyı kapatıp açınca geri gelmez).
- Çerezler ve site verileri diske yazılmaz; normal sekmelerdeki girişlerini de göremez.
  Gizli sekme kapanınca hepsi silinir.
- Gizli sekmeden açılan bağlantılar da gizli sekmede açılır.
- Gizli sekmeler **uyutulmaz**, çünkü uyutmak içindeki girişleri silerdi.
- Linux ve macOS'ta her gizli sekme birbirinden de ayrıdır: birinde giriş yaptığın site,
  diğer gizli sekmede giriş yapılmamış görünür. Windows'ta gizli sekmeler kendi aralarında
  verileri paylaşır ve sonuncusu kapanınca silinir.
- Gizli mod seni internet sağlayıcından ya da ziyaret ettiğin sitelerden gizlemez; sadece
  bu bilgisayarda iz bırakmaz. İndirdiğin dosyalar ve eklediğin yer imleri kalır.

## Kaynak tasarrufu sağlayan özellikler

- **Sekme uyutma:** Arka planda belirli süre (varsayılan 10 dakika) kullanılmayan sekmenin motoru
  tamamen kapatılır; sadece adresi ve başlığı saklanır. Uyuyan sekme "z" işaretiyle soluk görünür ve
  tıklayınca kaldığı adresten yeniden yüklenir.
- **Hepsini şimdi uyut:** Araç çubuğundaki "Zz" düğmesi, öndeki dışındaki tüm sekmeleri anında uyutur.
- **Oyun modu** (Windows, varsayılan açık): tam ekran bir oyun öndeyken, Hafif'in üstü kapanıyorsa sayfa
  çizimi tamamen durur ve süreçleri işlemcide oyundan sonra gelir. Hafif ikinci ekrandaysa görünmeye devam
  eder, sadece önceliği düşer. Ses ve indirmeler sürer; oyundan çıkınca her şey kendiliğinden geri gelir.
  Hafif küçültülünce de çizim durur.
- **RAM göstergesi:** Araç çubuğu, Hafif'in bütün süreçleriyle birlikte kullandığı toplam RAM'i gösterir
  (öndeyken 5 saniyede, arkadayken dakikada bir yenilenir; Ayarlar → Performans'tan kapatılabilir). macOS'ta gösterilmez: orada motorun
  süreçleri ayırt edilemiyor.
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
| Ctrl+Shift+N | Yeni gizli sekme |
| Ctrl+D | Sayfayı yer imlerine ekle / çıkar |
| Ctrl+Shift+B | Yer imleri çubuğunu göster / gizle |
| Ctrl+Shift+O | Tüm yer imleri |
| Ctrl+H (macOS: Cmd+Y) | Geçmiş |
| Ctrl+Shift+A | Hafif menüsü ve sekme arama |
| Ctrl+Shift+T | Kapatılan sekmeyi geri aç |
| Ctrl+W | Sekmeyi kapat |
| Ctrl+Tab / Ctrl+Shift+Tab | Sonraki / önceki sekme |
| Ctrl+1 … Ctrl+8 / Ctrl+9 | O sıradaki sekme / son sekme |
| Ctrl+F, F3 / Shift+F3 | Sayfada bul, sonraki / önceki |
| Ctrl+artı / Ctrl+eksi / Ctrl+0 | Yakınlaştır / uzaklaştır / %100 |
| Ctrl+J | İndirilenler |
| Ctrl+P | Yazdır / PDF olarak kaydet |
| F9 | Okuma modu |
| Ctrl+L veya F6 | Adres çubuğuna git |
| F5 / Ctrl+R | Yenile |
| Alt+Sol / Alt+Sağ | Geri / İleri |
| Orta tık (sekmede) | Sekmeyi kapat |

macOS'ta Ctrl yerine Cmd de çalışır.

## İndirme

Hazır derlenmiş sürümler için en alttaki **[Hafif'i indir](#hafifi-indir)** bölümüne bak.

## Kaynaktan derleme

[Rust](https://rustup.rs) 1.92 veya daha yenisi gerekir.

```bash
# Linux'ta önce (Ubuntu/Debian):
sudo apt install libwebkit2gtk-4.1-dev libssl-dev

cargo run --release            # derle ve çalıştır
cargo test                     # testler
cargo test -- --ignored        # reklam listesini gerçekten indiren test (internet ister)
```

## Dosyalar nerede?

| | Windows | Linux | macOS |
|---|---|---|---|
| Ayarlar | `%APPDATA%\hafif\settings.json` | `~/.config/hafif/settings.json` | `~/Library/Application Support/hafif/settings.json` |
| Oturum, yer imleri, geçmiş, indirilenler listesi, yakınlaştırmalar, çerezler, reklam listesi | `%LOCALAPPDATA%\hafif\` | `~/.local/share/hafif/` | `~/Library/Application Support/hafif/` |

## Henüz olmayanlar

- Site bazında reklam engelleyici istisnası (şimdilik kalkan tüm siteler için açar/kapatır)
- Reklam önleyici sayfa betikleri (scriptlet) ve gömülü çerçevelerde kutu gizleme
- Yer imi klasörleri (aktarılan klasörler düzleştirilir)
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
  adfilter.rs    reklam filtreleri: listeleri indirme, Brave motoru, WebKit kuralları, kozmetik (test edilir)
  blocker.rs     engelleyiciyi webview'lere bağlar (Linux / macOS / Windows)
  config.rs      ayarlar ve oturum dosyaları (test edilir)
  library.rs     yer imleri ve geçmiş: ekleme, silme, arama, adres önerileri (test edilir)
  downloads.rs   indirilenler listesi; dosyayı açma / klasörde gösterme (test edilir)
  zoom.rs        site başına yakınlaştırma (test edilir)
  security.rs    "her zaman HTTPS" kuralı, site izinleri, site verilerini silme (test edilir)
  launch.rs      komut satırı, tek pencere, Windows görev çubuğu menüsü (test edilir)
  default_browser.rs  varsayılan tarayıcı yapma (test edilir)
  game.rs        oyun modu: oyun öndeyken çizimi durdurma, önceliği düşürme (test edilir)
  memory.rs      RAM göstergesi için ölçüm (test edilir)
  update.rs      güncelleme denetimi (test edilir)
  import.rs      Chrome / Edge / Brave yer imlerini okuma (test edilir)
  platform.rs    Windows / Linux'a özel kaynak ve tema ayarları
  ui/chrome.html sekme çubuğu, adres ve yer imleri çubuğu; ayarlar, yer imleri, geçmiş sayfaları
  ui/content.js  sayfalara eklenen kısayol, sayfada bul, okuma modu, koyu mod ve reklam kutusu gizleme betiği
assets/          logo (hafif.svg) ve ondan üretilen simgeler
build.rs         Windows'ta simgeyi .exe'ye gömer
```

## Hafif'i indir

Her zaman en son sürümü indirir:

| Sistem | İndir | Ne gerekir? |
|---|---|---|
| **Windows** 10 / 11 (64 bit) | [hafif-windows.zip](https://github.com/kaypuz/Browser/releases/latest/download/hafif-windows.zip) | Windows 11'de hiçbir şey. Windows 10'da WebView2 yoksa [Microsoft'un sayfasından](https://developer.microsoft.com/microsoft-edge/webview2/) "Evergreen Runtime" kur. |
| **macOS** (Apple çipli: M1 ve sonrası) | [hafif-macos.tar.gz](https://github.com/kaypuz/Browser/releases/latest/download/hafif-macos.tar.gz) | Ek bir şey gerekmez. |
| **Linux** (64 bit) | [hafif-linux.tar.gz](https://github.com/kaypuz/Browser/releases/latest/download/hafif-linux.tar.gz) | `sudo apt install libwebkit2gtk-4.1-0 libssl3` (Ubuntu/Debian) veya dağıtımının WebKitGTK 4.1 paketi. |

**Nasıl açılır?**

- **Windows:** Zip dosyasına sağ tıkla → "Tümünü ayıkla", sonra `hafif.exe`'ye çift tıkla.
  İmzasız olduğu için Windows "Bilgisayarınız korundu" diyebilir: "Ek bilgi" → "Yine de çalıştır".
  Bunu sadece ilk açılışta bir kez yapman yeterli.
- **macOS:** Dosyaya çift tıklayınca `hafif` çıkar. İmzasız olduğu için ilk açılışta
  `hafif`'e sağ tıkla → "Aç" → "Aç" de. Bir kez yapman yeterli.
- **Linux:** `tar -xzf hafif-linux.tar.gz && ./hafif`

Eski sürümler ve değişiklikler: [Sürümler sayfası](https://github.com/kaypuz/Browser/releases).
Geliştirme sırasındaki en yeni (denenmemiş olabilir) derlemeler deponun **Actions** sekmesinde
durur; oradan indirmek için GitHub hesabıyla giriş yapmak gerekir.
