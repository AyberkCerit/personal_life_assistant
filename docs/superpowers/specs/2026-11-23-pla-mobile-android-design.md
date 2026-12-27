# PLA Mobil (Android) — Gereksinim ve Tasarım Belgesi

| | |
|---|---|
| **Belge** | PLA Mobil SRS / tasarım belgesi (masaüstü SRS v1.4'ün eki) |
| **Sürüm / durum** | v1.1 — M0 sonuçları işlendi (2026-12-09; Ayberk M0 kararı (a): Q4_0 ile devam). v1.0 ONAYLANDI (Ayberk, 2026-12-02); üç denetim turundan geçti |
| **Tarih** | 2026-11-23 |
| **Yazar** | Claude (ana agent), Ayberk Cerit adına; Ayberk onayladı |
| **Hedef** | PLA'yı Android telefonda çalıştırmak ve Google Play'de yayımlamak |

> Bu belge Ayberk uyurken yazıldı. Ona soru sorulamadığı için alınan her karar **§17 İnisiyatif kararları**'nda listelendi; Ayberk 2026-12-02'de belgeyi ve 18 kararın tamamını onayladı. §16.2'deki açık sorular hâlâ cevap bekliyor.

---

## 1. Amaç ve kapsam

### 1.1 Amaç
PLA bugün yalnız Windows'ta (Linux'ta kaynaktan) çalışan, notları cihaz üstü küçük bir dil modeliyle okuyup görev, hatırlatıcı ve sağlık ölçümüne çeviren bir masaüstü uygulaması. Bu belge aynı ürünü **Android telefona** taşımanın gereksinimlerini, mimari kararlarını, Google Play yayın şartlarını ve aşamalı yol haritasını tanımlar.

### 1.2 Neden (ürün gerekçesi)
- Notların çoğu gün içinde, bilgisayar başında değilken yazılıyor: spor salonunda antrenman, sabah uyku süresi, yolda akla gelen iş. Masaüstü sürüm bu anları kaçırıyor.
- Hatırlatıcılar telefonda daha işe yarar: masaüstü bildirimi bilgisayar kapalıyken gelmez.
- Portföy değeri: cihaz üstü LLM'in **telefonda** çalışması (ARM, termal sınırlar, batarya) masaüstüne göre daha güçlü bir edge-AI kanıtı.

### 1.3 Kapsam (Mobil v1)
**İçinde:**
- Android telefon (arm64-v8a), Google Play üzerinden dağıtım.
- Masaüstüyle aynı Rust çekirdeği (`pla-core`) ve aynı veri biçimleri: Markdown vault, `pla.db`, `cache.db`.
- Not yazma/okuma (Markdown editörü, wikilink, etiket, tam metin arama), görev paneli, hatırlatıcı bildirimleri, ölçümler ekranı, cihaz üstü çıkarım.
- Asistan paneli **koşullu**: M0'da ölçülen ilk yanıt süresi MH2'yi karşılarsa v1'de, karşılamazsa v1.1'de. v1 asistanı anlamsal (embedding) arama olmadan, yalnız FTS ile çalışır.
- Hızlı yakalama: Android paylaşım menüsünden PLA'ya metin gönderme, ana ekrandan yeni not.
- İlk açılışta model indirme (masaüstüyle aynı onaylı akış).
- Türkçe ve İngilizce arayüz.

**Dışında (Mobil v1):**
- iOS (mimari kapıyı açık bırakır, bkz. §5.4), tablet için ayrı düzen, Wear OS, widget'lar (v1.1 adayı).
- Bulut senkronizasyon hizmeti işletmek. Senkronizasyon §9'da tanımlanan **dosya tabanlı** yolla, kullanıcının zaten kullandığı araç (Syncthing, Obsidian Sync, Drive vb.) üzerinden yapılır; PLA'nın kendi sunucusu olmaz.
- Bulut LLM API'leri, telemetri, reklam, uygulama içi satın alma.
- Masaüstüne özgü özellikler: sistem tepsisi, otomatik başlatma, tek örnek kilidi, Ollama/LM Studio model tarama.
- **v1.1'e ertelenenler** (kapsam şişmesini önlemek için, denetçi önerisi): anlamsal bellek / EmbeddingGemma, hafıza katmanı (`recall`), PDF içe aktarma, graf görünümü, haftalık raporun telefonda üretilmesi, widget'lar.
- Masaüstü ↔ telefon senkronu v1'in parçası değil, M5'te gelir (§9). v1 "tek cihaz" ya da "yalnız telefon" kullanıcısı içindir; aynı vault'u iki cihazda gören PLA bunu algılayıp uyarır (§9.6).

### 1.4 Hedefler (ölçülebilir)
Hız ve enerji hedefleri **geçici**; M0 fizibilite deneyinde referans telefonda ölçüldükten sonra kesinleşir (§18). Geçici değerler masaüstü ölçümlerinden türetildi (BENCHMARKS.md: 10 bloklu not 46,5 s; asistan ilk yanıt ~42 s, araçlı 64 s, 3 iş parçacığı, i7 CPU).

| # | Hedef | Ölçüt | Nasıl ölçülür |
|---|---|---|---|
| MH1 | Telefonda çıkarım kalitesi masaüstüyle aynı | Çıkarım ayrık test setinde (masaüstü %91) geçerli JSON %100; aynı örnekler üzerinde masaüstü–telefon farkı eşleştirilmiş McNemar testinde anlamlı değil (p ≥ 0,05) **ve** her dilde alan doğruluğu ≥ %85 (masaüstü MVP kabul çizgisi). Not: ~200 örnekte güven aralığı ±4 puan; "2 puan" gibi bir eşik gürültü içinde kalır | `research/` değerlendirme koşucusunun telefonda (adb ile) koşturulması; aynı model ve kuantizasyon. Kuantizasyon değişirse masaüstünde de aynı kuantizasyon yeniden koşulur |
| MH2 | Kullanılabilir hız (geçici) | 10 değişmiş bloklu not ≤ 2 × masaüstü (≤ 95 s), arka planda; asistan ilk token ≤ masaüstü NFR-PERF-010 sınırı (45 s araçsız / 70 s araçlı) | §15 performans koşucusu, p95, 20 tekrar |
| MH3 | Batarya | §13.3'teki "tipik gün" senaryosunda PLA'nın batarya payı ≤ %5 | Android `batterystats` / `dumpsys batterystats --charged` dökümü, 24 saatlik senaryo, referans telefon |
| MH4 | Yayın | Google Play üretim kanalında yayında | Play Console |
| MH5 | Kullanım | Ayberk telefonda PLA'yı 2 hafta günlük not ve hatırlatıcı aracı olarak kullanır | Kullanım günlüğü (yerel, telemetri yok) |

### 1.5 Amaç dışı ve "başarısızlık" sayılacaklar (anti-goals)
- Telefonu ısıtıp bataryayı bitiren bir uygulama: model arka planda sınırsız çalışırsa ürün teknik olarak çalışsa bile başarısızdır.
- Notları buluta gönderen ya da hesap isteyen bir sürüm: PLA'nın tek farkı gizlilik.
- Masaüstüyle ayrı kod tabanına bölünen bir proje: iki ayrı çıkarım/doğrulama mantığı bakımı imkânsız kılar.
- Telefonu ve bilgisayarı aynı vault'ta kullanan birinin görevlerinin iki kez oluşması.

---

## 2. Genel tanım

### 2.1 Kullanıcılar
Birincil kullanıcı Ayberk. Genel kitle masaüstüyle aynı: verisini buluta vermek istemeyen, Markdown ile not tutan, Obsidian kullanan kişiler. Mobilde ek profil: **yalnız telefonu olan** kullanıcı (bilgisayarı yok); PLA onun için tek başına çalışmalı.

### 2.2 Kullanım senaryoları (mobil)
| # | Senaryo | Not |
|---|---|---|
| MS-1 | Spor salonunda "omuz press 3x10 40 kg" yazar, kilitler. Ekran kapalıyken çıkarım bekler, şarja takınca ya da uygulamaya dönünce ölçüm oluşur. | Arka plan politikası §8 |
| MS-2 | Sabah "7 saat uyudum, yarın 9'da diş" yazar. Yarın 08:50'de bildirim gelir. | Tam zamanlı alarm §10 |
| MS-3 | Tarayıcıda bir yazıyı "Paylaş → PLA" ile gönderir; inbox'a not olarak düşer. | Share intent |
| MS-4 | Asistana "bu hafta kaç saat uyudum?" diye sorar; SQL'den hesaplanmış yanıt ve kaynak notlar gelir. | Asistan §7 |
| MS-5 | Bilgisayarda yazdığı not telefonda görünür; iki cihaz aynı görevi iki kez oluşturmaz. | Senkron §9 |
| MS-6 | Telefonda 6 GB RAM var; model indirmeye çalışınca PLA uygun modeli önerir ya da yapay zekâsız mod önerir. | Cihaz sınıfları §2.3 |

### 2.3 Cihaz sınıfları ve referans cihaz
Veri (araştırma raporu 2): Ekim 2026'da cihazların %56,4'ü Android 14+; Türkiye web trafiğinde Android 16 %34,7. RAM (AnTuTu 2026 Ç2 kullanıcı örneği, pazarın tamamı değil): 8 GB %40,0, 12 GB %35,8, 16 GB %6,2, 6 GB %9,5, 4 GB %7,6 — yani örneğin ~%82'si ≥ 8 GB. Tauri'nin varsayılan minSdk'si 24; PLA için **minSdk 30** (Android 11): depolama tasarımı `MANAGE_EXTERNAL_STORAGE`'a dayanıyor ve bu izin 30'da geldi; `getThermalHeadroom` da 30'dan beri var.

| Sınıf | Tanım | Yapay zekâ |
|---|---|---|
| A — Tam | arm64-v8a, ≥ 8 GB RAM, dotprod/i8mm | Çıkarım + asistan (v1); embedding (v1.1) |
| B — Kısıtlı | arm64-v8a, 6 GB RAM | Yapay zekâ **kapalı başlar**; kullanıcı "yine de dene" diyebilir, o zaman yalnız şarjda çıkarım, asistan kapalı |
| C — Yapay zekâsız | < 6 GB RAM | Not, görev, ölçüm, hatırlatıcı çalışır; model yok (masaüstü NFR-REL-003 gibi) |

Eşikler M0 ölçümüyle (tepe RSS + Android'in arka plan bellek baskısı) doğrulanır. Cihaz üstü llama.cpp için Gemma 4 E2B decode hızına dair bağımsız kaynaklar 5–35 tk/s arasında çelişkili; gerçek değer referans telefonda `llama-bench` ile ölçülür.

**Referans telefon:** Samsung Galaxy S25 FE (SM-S731B): Exynos 2400, 10 çekirdek, 8 GB RAM, Android 17 / API 37; `asimddp`, `i8mm`, SVE2 var; GPU Xclipse (AMD), Adreno değil, bu yüzden OpenCL varyantı uygulanmaz (M0, 2026-12-09). A sınıfının alt ucunda bir cihaz. Ölçümler emülatörde değil gerçek cihazda yapılır.

### 2.4 Varsayımlar ve kısıtlar
- Ayberk tek geliştirici; mevcut kod Rust ve Svelte ağırlıklı (~32 bin satır Rust testler dahil, ~5,9 bin satır Svelte, ~5,8 bin satır TypeScript). Yeniden yazım bütçesi yok.
- Ağ yalnız model indirmek için kullanılır (masaüstü NFR-SEC-001 aynen geçerli).
- Geliştirme makinesi Linux (Ubuntu). Android SDK/NDK kurulumu gerekecek.

---

## 3. Mevcut durum: kod tabanı ne kadar taşınabilir?

Bu tablo `crates/pla-core` ve `apps/desktop/src-tauri` modüllerinin mobile taşınma durumunu verir (2026-11-23, `main` @ 3093be4).

| Modül | Ne yapar | Mobil durumu | Gerekli iş |
|---|---|---|---|
| `pla-core::vault`, `files`, `fs_atomic`, `notes`, `markdown`, `index`, `fileops` | Vault, atomik yazma (geçici dosya + rename), ayrıştırma, FTS | **Taşınır — yalnız gerçek dosya yolu varsa** | Hepsi `PathBuf` ve `std::fs` varsayıyor. SAF (`content://` URI) seçilirse atomik yazma ve klasör gezme çalışmaz; çekirdeğin tamamı etkilenir. Bu yüzden §6 kararı çekirdek mimarisini belirler. UI'daki klasör seçiciler de yol bekliyor (`App.svelte`, `Wizard.svelte`, `settings/Vault.svelte`) |
| `pla-core::db`, `tasks`, `metrics`, `reminders`, `routines`, `report`, `summary`, `jobs`, `recovery`, `export` | İş mantığı, SQLite | **Taşınır** | rusqlite `bundled` NDK ile derlenmeli |
| `pla-core::memory` + `sqlite-vec` | Embedding, vektör arama | **Taşınır (kontrol)** | sqlite-vec'in Android derlemesi doğrulanmalı |
| `pla-core::extraction`, `pipeline`, `qa`, `recall` | Çıkarım şeması, doğrulama, asistan araçları, hafıza | **Taşınır, ama model sözleşmesi HTTP biçimine bağlı** | Trait'ler (`Extractor`, `ChatModel`, `Embedder`) OpenAI-uyumlu JSON gövdesi alıp veriyor; `response_format: json_schema` (`extraction/prompt.rs:52`, `qa/engine.rs`, `recall/extract.rs`, `recall/infer.rs`) ve `cache_prompt` llama-server'a özgü. Süreç içi bir motor bu sözleşmeyi taklit etmeli: şema→GBNF, Gemma sohbet şablonu, akış (stream), prompt önbelleği, FR-QA-017 ön okuma |
| `pla-core::llm` | `llama-server`'ı alt süreç olarak başlatır (`Command::new`, 127.0.0.1 boş port, Windows Job Object ile ebeveyne bağlama), HTTP ile konuşur | **Yeniden** | §7 kararı: mobil model host'u. Android'de uygulama veri dizininden exec yasak (targetSdk ≥ 29) |
| `pla-core::pdf` | pdfium-render ile PDF → Markdown | **Uyarlanmalı** | Android arm64 libpdfium.so paketleme |
| `pla-core::models` (download, scan, policy) | Model indirme, diskte GGUF tarama | **Kısmen** | İndirme taşınır; Ollama/LM Studio taraması masaüstüne özgü |
| `desktop::watcher` (notify-debouncer-full) | Dış değişiklikleri izler | **Uyarlanmalı** | Uygulama-özel depolamada çalışır; SAF'ta çalışmaz (§6) |
| `desktop::scheduler`, `worker`, `system` (boşta süre, AC güç, boş RAM) | 30 s'lik zamanlayıcı döngüsü, iş kuyruğu thread'i, bakım zamanı | **Yeniden** | Masaüstü "süreç hep açık" varsayıyor (`AppState.session`); Android süreci her an öldürebilir. Hatırlatıcılar AlarmManager'a, çıkarım/bakım WorkManager'a (§8, §10). **Ayrıca masaüstü hatası:** Windows dışında `idle_seconds()` hep 0 döndüğü için (`system.rs:64-71`) günlük bakım Linux'ta hiç tetiklenmiyor (`scheduler.rs:187`); `available_ram_mb()` `None` döndüğü için embedding modeli her soruda bırakılıyor. Bu, mobil işten bağımsız düzeltilmeli (§16) |
| Vault'a yazan çekirdek işleri: `.pla/config` (vault_id), `jobs::backup` (`.pla/backup/pla-YYYY-MM-DD.db`), `report` (`reports/weekly/`), `recall` hafıza dosyaları, asistan önerileri, bugünün notunun oluşturulması | — | **Çok cihazda çakışır** | İki cihaz aynı dosya adlarını üretir; dosya senkron aracında `.sync-conflict` kopyaları birikir. Envanter ve kurallar §9.5 |
| `desktop::notify` | Windows toast | **Yeniden** | Android bildirim kanalı, eylem düğmeleri |
| `desktop::tray`, autostart, single-instance, `settings_screen` (explorer.exe) | Masaüstü kabuk | **Masaüstüne özgü** | `cfg(desktop)` altına alınır |
| Svelte UI (`App.svelte` üç bölmeli düzen, min 1024 px) | Arayüz | **Kısmen** | Bileşenler (`lib/*`) yeniden kullanılır; telefon için yeni kabuk düzeni (§11) |
| CodeMirror 6 editör | Markdown editörü | **Kontrol** | Dokunmatik, Android klavyesi (IME), seçim tutamaçları test edilmeli |

**Ek bulgular (denetçi agent, 2026-11-23):** `notify` tabanlı izleyici Android'de inotify ile uygulama dizininde çalışır ama PLA kapalıyken Syncthing gibi araçların yaptığı değişiklikleri kaçırır; açılışta tam yeniden tarama şart. `pdfium-render` kütüphaneyi çalışma anında yükler (`pdf/read.rs`); `sqlite-vec` `sqlite3_auto_extension` ile bağlanır (`memory.rs:28`), NDK derlemesi doğrulanmadı. CI'da Android işi yok.

**Önemli bulgu:** Çıkarım ve asistan, llama.cpp'nin **JSON şemasıyla kısıtlı çıktı** (`response_format: json_schema` → GBNF grammar) özelliğine dayanıyor (`extraction/prompt.rs`, `qa/tools.rs`). %91 çıkarım doğruluğu ve %100 geçerli JSON bu kısıta bağlı. Bu yüzden mobil model motoru seçiminde **grammar desteği zorunlu ölçüttür**; desteklemeyen motor (ör. yalnız serbest metin üreten bir API) değerlendirme setlerini baştan geçmek zorunda kalır.

---

## 4. Yaklaşımlar (uygulama çerçevesi)

Kaynak: araştırmacı agent raporu 1 (2026-11-23), sürümler crates.io / npm / resmi bloglardan.

| Seçenek | Ne yeniden kullanılır | Artı | Eksi |
|---|---|---|---|
| **A — Tauri 2 Android (önerilen)** | `pla-core` (Rust), Svelte 5 UI, CodeMirror 6, tasarım token'ları, mevcut testler | Tek kod tabanı; Tauri 2.12 (2026-09-26, crate 2.12.7) şablonu Gradle 9 + Kotlin 2 + targetSdk 37; notification, dialog, store, deep-link, biometric gibi resmi plugin'ler Android'de çalışıyor; Kotlin ile özel plugin yazmak belgelenmiş; iOS kapısı açık | Foreground service, AlarmManager, SAF, Play AI pack için **ince Kotlin plugin'leri** yazılmalı; `fs` plugin'inin Android durumu belirsiz; dialog Android'de `content://` URI döndürüyor; açık klavye/viewport sorunları (tauri #7868, #13479) editörü doğrudan etkiliyor; Android etiketli ~92 açık issue |
| B — Kotlin + Jetpack Compose + UniFFI (0.32.2) | `pla-core` | En iyi platform entegrasyonu | UI baştan yazılır (~5,9 bin satır Svelte + 5,8 bin TS); editör yine WebView'de CodeMirror olur; iOS için ayrı UI |
| C — Flutter (3.50.1) + flutter_rust_bridge (2.13.0) | `pla-core` | iOS aynı kodla | UI baştan yazılır; Markdown editör ekosistemi CodeMirror kadar olgun değil |
| D — Capacitor (8.6.2) / React Native (0.88.1) | Svelte UI (Capacitor) | — | Rust çekirdeği için ek köprü; Tauri'ye göre bu projeye artısı yok |

**Karar (inisiyatif İK-01):** A — Tauri 2 Android. Gerekçe: tek geliştirici, mevcut ~44 bin satırın neredeyse tamamı korunur, "iki ayrı kod tabanı" anti-goal'ü önlenir. B'nin tek üstünlüğü platform entegrasyonu; bu da A'da ince Kotlin plugin'leriyle elde edilir. **Geri dönüş noktası:** M0/M2'de CodeMirror + Android klavyesi kullanılamaz çıkarsa (ör. Türkçe IME bileşimi bozuk, klavye editörü örtüyor ve çözülemiyor) B'ye geçiş değerlendirilir; `pla-core` iki durumda da aynı kalır.

### 4.1 Yazılacak Kotlin plugin'leri (Tauri mobil plugin'i olarak)
| Plugin | Görev |
|---|---|
| `pla-android-runtime` | Foreground service + WorkManager: çıkarım ve bakım işleri; Rust'a "çalış / dur" sinyali; termal ve batarya durumu (§8) |
| `pla-android-alarms` | AlarmManager ile tam zamanlı hatırlatıcılar, bildirim kanalları, Done/Snooze eylemleri, açılışta/yeniden başlatmada (BOOT_COMPLETED) alarmları yeniden kurma (§10) |
| `pla-android-storage` | Vault klasörü erişimi (§6 kararına göre) |
| `pla-android-models` | Model indirme ya da Play AI pack teslimi, boş alan kontrolü, hücresel veri onayı (§7.4) |

---

## 5. Hedef mimari

### 5.1 Bileşenler
```
┌──────────────────────── Android uygulama süreci (dev.ayberkcerit.pla) ────────────────────────┐
│                                                                                                │
│  MainActivity (Tauri)                         Kotlin plugin'leri (§4.1)                         │
│  ┌──────────────────────────────┐            ┌───────────────────────────────────────────┐     │
│  │ WebView: Svelte MobileApp    │            │ PlaRuntimeService (foreground service)    │     │
│  │  + ortak lib/ bileşenleri    │            │ ExtractionWorker (WorkManager)            │     │
│  └──────────┬───────────────────┘            │ ReminderReceiver / BootReceiver (Alarm)   │     │
│             │ Tauri IPC (invoke/events)      │ ModelDownloadWorker                       │     │
│  ┌──────────▼───────────────────┐            └──────────┬────────────────────────────────┘     │
│  │ pla_app (Tauri kabuğu, Rust) │                       │ JNI (başsız giriş, §5.2)             │
│  │  komutlar, oturum, platform/ │◄──────────────────────┤                                      │
│  └──────────┬───────────────────┘                       │                                      │
│             │                                           │                                      │
│  ┌──────────▼───────────────────────────────────────────▼───────────┐                          │
│  │ pla-core (değişmeden ortak): vault, db, pipeline, qa, tasks, …    │                          │
│  │ model trait'leri → MobileModelHost                                 │                          │
│  └──────────┬────────────────────────────────────────────────────────┘                          │
│             │ HTTP 127.0.0.1:<rastgele>, API anahtarı                                           │
│  ┌──────────▼──────────────┐                                                                    │
│  │ libllama_server.so      │  alt süreç (nativeLibraryDir), yalnız FGS etkinken çalışır        │
│  └─────────────────────────┘                                                                    │
└────────────────────────────────────────────────────────────────────────────────────────────────┘
 Uygulama-özel dizin: pla.db, cache.db, modeller, loglar      Vault klasörü: §6 kararı
```

### 5.2 Yaşam döngüsü: "süreç her an ölebilir", ama tek süreç

Masaüstü kabuk tek uzun ömürlü süreç varsayar (`AppState.session`, 30 s'lik zamanlayıcı döngüsü, iş kuyruğu thread'i). Android'de `MainActivity`, `BroadcastReceiver`, `Worker` ve foreground service — `android:process` verilmedikçe — **aynı Linux sürecinde** çalışır. Bu yüzden model "iki ayrı giriş, iki oturum" değil, **"süreç başına tek oturum, birden çok kapı"** olmalı (denetçi bulgusu; aksi halde iki `ModelHost` = iki `llama-server` = 2 × 1,85 GB ve LMK; iki zamanlayıcı = çift bildirim).

**Kurallar:**
1. **Tek oturum (MOB-PLT-007):** Rust tarafında süreç genelinde tek bir `Session` nesnesi (`static SESSION: OnceLock<Mutex<Option<Session>>>`). Tauri komutları ve JNI kapıları aynı nesneyi kullanır; ilk gelen açar. Oturumun içinde tek `ModelHost`, tek worker thread'i, tek `pla.db` yazma bağlantısı.
2. **Tek sohbet modeli süreci (MOB-PLT-008):** aynı anda en fazla bir sohbet `llama-server`'ı; tüm kapılar `Session.model_host` üzerinden geçer. Anlamsal arama açıkken yanında, en az 1,5 GB kullanılabilir bellek kalıyorsa, kısa süre bir embedding `llama-server`'ı çalışabilir.
3. **Ayrı süreç yasak:** hiçbir Android bileşeni `android:process` ile ayrı sürece alınmaz (manifest testiyle denetlenir).
4. **Kapılar (JNI, Tauri çalışma zamanı gerekmez):**
   - `run_pending_jobs(budget)` — kuyruktaki çıkarımı / bakımı bütçe (süre, termal) dolana kadar çalıştırır.
   - `reminder_action(task_id, action)` — bildirimden Done / Snooze.
   - `next_alarms(horizon)` — kurulması gereken alarmlar (açılış, yeniden başlatma, görev değişimi).
   Oturum yoksa kapı onu açar (vault yolu ve veri dizini Android `SharedPreferences`'tan); arayüz sonradan gelirse aynı oturuma bağlanır.
5. **Android'de masaüstü zamanlayıcısı bildirim göstermez:** hatırlatıcıların tek kaynağı `next_alarms` + `AlarmManager` (MOB-NTF-007: "her hatırlatıcı en fazla bir kez gösterilir"). Zamanlayıcı thread'i Android'de yalnız uygulama öndeyken haftalık/gün işleri için çalışır ya da hiç başlamaz (M2 tasarımında kesinleşir). Bugün rutin görevlerini üreten `routines::roll` bu zamanlayıcıdan çağrılıyor (`scheduler.rs:160`); uygulama o gün hiç açılmazsa ertesi günün rutin görevi oluşmaz ve hatırlatıcısı gelmez. Bu yüzden **`next_alarms` önce `roll`'u çalıştırır** ve her gün 00:05'e ayrıca bir "gün dönümü" alarmı kurulur (MOB-NTF-008).
6. **Kurtarma (`recovery::before_open`):** masaüstünde `pla.running` dosyası "temiz kapanmadı" işaretidir; Android'de süreç öldürülmesi normal kapanış yolu olduğu için dosya hep duracaktır. Android'de: `before_open` süreç başına **yalnız bir kez**, oturum açılırken çağrılır; "temiz kapanış" bilgisi `onStop`/`UI_HIDDEN`'da WAL checkpoint ile birlikte yazılır; bütünlük denetimi başarısız olmadıkça `pla.db` asla kenara taşınmaz; açık bir bağlantı varken geri yükleme yapılmaz (MOB-PLT-009).
7. **Kuyruk kirası (lease):** `extraction_queue` bugün yalnız `note_path, queued_at, generation, attempts, last_error` taşır ve model çağrısı `write_tx` dışında yapılır (`pipeline/mod.rs:183-200`). Tek oturum kuralı çift işlemeyi zaten önler; yine de süreç ölümünde yarıda kalan işin sahibini bilmek için `lease_owner`, `lease_until` kolonları eklenir (migrasyon 011). Süresi geçen kira devralınır.
8. **Idempotent:** yarıda kesilen iş bir sonraki kapıda kaldığı yerden devam eder (kuyruk zaten not bazında, `generation` sayacı düzenlemeyi korur).

**Test (M2):** arayüz açıkken alarm ve Worker aynı anda tetiklenir; çift öğe, çift bildirim ve ikinci model süreci sayısı 0.

### 5.3 Kod düzeni
| Yol | İçerik |
|---|---|
| `crates/pla-core/` | Değişmez; yalnız platform `cfg`'leri (Windows'a özgü testler) ve gerekirse `VaultFs` soyutlaması (§6) |
| `apps/desktop/` → (yeniden adlandırma yok) | Tauri uygulaması masaüstü + mobil hedefleri birlikte taşır. Masaüstüne özgü plugin'ler (`tray-icon`, autostart, single-instance) `#[cfg(desktop)]` altına alınır |
| `apps/desktop/src-tauri/src/platform/` | `SystemProbe`, `Notifier`, `Watcher`, `ModelLauncher` trait'leri; `desktop.rs` (bugünkü kod taşınır) ve `android.rs` |
| `apps/desktop/src-tauri/src/headless.rs` | JNI giriş noktaları (`jni` crate), yalnız `cfg(target_os = "android")` |
| `apps/desktop/src-tauri/gen/android/` | `tauri android init` çıktısı (Gradle projesi), Kotlin plugin'leri |
| `apps/desktop/src/MobileApp.svelte` | Telefon kabuğu (§11) |
| `.github/workflows/android.yml` | Android derleme ve kontroller (§15) |

Klasör adı `apps/desktop` yanıltıcı olsa da yeniden adlandırma ayrı bir iş olarak bırakılır (geçmişi ve CI yollarını bozmamak için; İK-04).

### 5.4 iOS'a açık kapı
Tauri 2 iOS'u da destekliyor; `pla-core` ve Svelte UI aynı kalır. iOS'ta alt süreç çalıştırmak **mümkün değil**, bu yüzden iOS için B (süreç içi llama.cpp) ya da C (LiteRT-LM) yolu zorunlu olur. Bu, §7'deki "A ile başla, B/C'yi ikinci uygulama olarak ekle" planını iOS için de doğru sıraya koyar.

---

## 6. Depolama ve vault erişimi

Kaynak: araştırmacı raporu 2 (Obsidian yardım sayfası, Play "All files access" politikası, Android depolama belgeleri, Logseq/Markor/Syncthing-Fork/Joplin manifest'leri).

### 6.1 Seçenekler
| Seçenek | Çekirdek (`std::fs`, temp + rename) | Syncthing vb. ile paylaşım | Play riski | Not |
|---|---|---|---|---|
| **Cihaz deposu: `Documents/<vault>` + `MANAGE_EXTERNAL_STORAGE`** | Değişmeden çalışır (FUSE yolu gerçek dosya yolu gibi) | Var | Beyan formu ve inceleme: "document management" kategorisi; SAF'ın neden yetmediği gerekçelendirilir, video istenir | Obsidian'ın önerilen modu ("Google bunu document management uygulamaları için öneriyor"); Logseq, Markor, Syncthing-Fork Play'de bu izinle yayında |
| **Uygulama deposu (`getExternalFilesDir` / dahili)** | Değişmeden çalışır | Yok (Android 11+ başka uygulamalar `Android/data`'ya erişemez); uygulama silinince notlar gider | Yok | Obsidian'ın ikinci modu |
| SAF (`ACTION_OPEN_DOCUMENT_TREE`) | **Çalışmaz**: URI tabanlı, atomik rename garantisi yok, `"w"` modu kesmiyor (`"wt"` gerekir), 10 000 dosyada her `DocumentFile` çağrısı ayrı IPC | Var | Yok | Joplin bunu kullanıyor ama Joplin'in asıl verisi kendi veritabanı; PLA için çekirdeğin dosya katmanı baştan yazılır |
| Kapsamlı depolama + File API ile `Documents/PLA/` | Yalnız PLA'nın kendi oluşturduğu dosyalar | **Yok**: Syncthing'in bıraktığı `.md` dosyaları Syncthing'e atfedilir, okunamaz | Yok | Senkronda işe yaramaz |

### 6.2 Karar (İK-05): Obsidian modeli — iki mod, ikisi de `std::fs`
1. **Varsayılan "Cihaz deposu":** vault `Documents/PLA Vault` (ya da kullanıcının seçtiği bir klasör) altında; `MANAGE_EXTERNAL_STORAGE` istenir; Play'de document management beyanı verilir. Gerekçe metni: Markdown vault'unu Obsidian ve dosya senkron araçlarıyla paylaşmak, binlerce dosyada atomik yazma ve hızlı tarama; SAF bu üçünü sağlamıyor.
2. **"Uygulama deposu" modu:** kullanıcı izni vermezse ya da istemezse; uyarı: "Notlar yalnız PLA'nın içinde durur, uygulama silinince silinir; dışa aktarmayı kullan."
3. **SAF yalnız tek dosya içe/dışa aktarma** için (paylaşım, yedek dosyası kaydetme).
4. `pla.db`, `cache.db` ve modeller **her iki modda da** uygulamaya özel dahili depolamada; vault'a asla konmaz (senkron aracının WAL dosyalarını taşıması veritabanını bozar). Bu masaüstündeki düzenle aynı.

**Sonuç:** pla-core'da `VaultFs` soyutlaması v1 için **gerekmez**; masaüstü kodu yol tabanlı haliyle kalır. Bu, v1'in en büyük maliyet kalemini kaldırır.

**Risk ve geri dönüş (R5):** Play beyanı reddedilirse sürüm yalnız "uygulama deposu" moduyla yayımlanır (iki mod da baştan yapıldığı için bu bir yapılandırma değişikliği) ve senkron (M5) için SAF tabanlı `VaultFs` ayrı bir iş olarak planlanır.

### 6.3 Dış değişikliklerin algılanması
FUSE üzerinde başka bir uygulamanın (Syncthing, Obsidian) yaptığı değişikliklerin inotify/`FileObserver` ile yakalanması doğrulanamadı. Güvenli tasarım: (1) uygulama öne geldiğinde mtime + boyut taraması (MOB-VLT-003; 2 000 notta hedef ≤ 1 s), (2) uygulama açıkken `notify` izleyicisi yalnız ipucu olarak, (3) WorkManager bakımında da tarama. Masaüstündeki "kendi kaydını içerik hash'iyle tanı" kuralı (FR-EXT-003) aynen geçerli.

---

## 7. Cihaz üstü dil modeli

### 7.1 Zorunlu ölçütler
1. **JSON şeması kısıtlı çıktı** (çıkarım şeması ve asistandaki `anyOf` araç seçimi). Yoksa %100 geçerli JSON garantisi gider (§3).
2. **Arka planda çalışabilme** (foreground service içinde). Çıkarım kullanıcı uygulamadayken değil, sonra yapılır.
3. **Masaüstüyle aynı model ve kalite** ya da kalitenin yeniden ölçülebilmesi.
4. Çevrimdışı, hesap ve bulut olmadan.

### 7.2 Motor seçenekleri
| Motor | Kısıtlı çıktı | Arka plan | Gemma 4 E2B hızı (kaynak) | Değerlendirme |
|---|---|---|---|---|
| **llama.cpp — `llama-server` alt süreç (A yolu)** | Var (masaüstüyle aynı kod yolu) | Var (FGS içinde) | Bağımsız ölçüm az: decode 5–35 tk/s arası çelişkili kaynaklar; M0'da `llama-bench` ile ölçülecek | Rust kodunda neredeyse hiç değişiklik yok. Play'de örneği var: Syncthing-Fork (targetSdk 36) ikilisini `libsyncthingnative.so` olarak `nativeLibraryDir`'den çalıştırıyor; Play politikası yalnız **indirilen** kodu yasaklıyor, APK içindeki ikili serbest, GGUF veri sayılır |
| llama.cpp — süreç içi, `llama-cpp-2` 0.1.161 (B yolu) | Var: `json_schema_to_grammar()` + `LlamaSampler::grammar`; `llguidance` feature'ı | Var | A ile aynı motor | Ayrı süreç, port ve API anahtarı yok. Bedeli: Gemma 4 sohbet şablonu (llama.cpp'nin jinja dışı şablon fonksiyonu Gemma 4'ü tanımıyor; GGUF'taki `tokenizer.chat_template` `minijinja` ile render edilmeli), akış, prompt önbelleği ve `anyOf` grammar'ı PLA koduna taşınır |
| LiteRT-LM 0.19.1 (C yolu) | Var: `ResponseFormat.json(schema)` (llguidance); `anyOf` doğrulanmadı | Var | Resmi tablo, S26 Ultra: CPU prefill 557 / decode 47 tk/s, tepe 1,7 GB; **GPU prefill 3808** / decode 52 tk/s, tepe 0,7 GB | En hızlı prefill (RAG ve uzun notlarda belirleyici). Kotlin köprüsü, `.litertlm` model (2,59 GB), kalitenin baştan ölçülmesi gerekir |
| ML Kit GenAI / AICore (Gemini Nano) | Kısmen (`@Generable`, `anyOf` yok) | **Yok** — arka planda `BACKGROUND_USE_BLOCKED` | — | Uygun değil: arka plan yok, 4000 token sınırı, dar cihaz listesi, farklı model |
| MediaPipe LLM Inference | — | — | — | Bakım modunda, LiteRT-LM'e yönlendiriyor |
| ONNX Runtime GenAI 0.20 / MLC LLM / ExecuTorch 1.6 | llguidance / XGrammar / yerleşik değil | — | — | Android + JSON şeması pratikte doğrulanamadı; bu proje için ek risk |

**Karar (İK-02):** MVP'de **A yolu** (llama-server'ı `libllama_server.so` olarak arm64-v8a için 16 KB hizalı derleyip foreground service içinde çalıştırmak), masaüstüyle birebir aynı GGUF dosyalarıyla. Gerekçe: en az kod değişikliği, aynı grammar yolu, kalite farkı riski en düşük, Play'de canlı örneği var. **Sonraki adım (M3 sonrası):** gerçek cihaz ölçümüne göre B (süreç içi llama.cpp) ya da C (LiteRT-LM GPU) ikinci bir `ChatModel`/`Extractor` uygulaması olarak eklenir. Karar ölçütü: prefill hızı ve tepe RAM.

**A yolunun bilinen riskleri ve önlemleri:**
- `useLegacyPackaging = true` (extractNativeLibs) gerekir; tüm `.so`'lar kurulumda diske açılır, kurulum boyutu artar.
- 127.0.0.1 portu cihazdaki diğer uygulamalara da açıktır: masaüstündeki gibi rastgele port + ≥256 bit API anahtarı (NFR-SEC-002) korunur; anahtar hiçbir yere yazılmaz.
- Android 12+ "phantom process" denetimi: AOSP kaynağına göre FGS ya da çalışan job varken uygulama ve alt süreci CPU yoğun diye öldürülmez (§8.1); bu yüzden `llama-server` **yalnız** uygulama öndeyken ya da FGS / job etkinken çalışır. Yine de öldürülürse `ModelHost` bunu bugünkü gibi algılayıp işi yeniden kuyruğa alır.
- Windows Job Object ile ebeveyne bağlama (`kill_with_parent`) Android'de yok: uygulama süreci ölünce alt süreç de ölmeli; `prctl(PR_SET_PDEATHSIG)` ile sağlanır. Bu sinyal ebeveyn **thread**'i ölünce tetiklenir; bu yüzden `llama-server` oturumun uzun ömürlü model thread'inden başlatılır, kısa ömürlü bir thread'den değil (MOB-MDL-007 testi bunu da sınar). Yetim süreç için PID dosyası açılışta temizlenir (MOB-MDL-008).

### 7.3 Model, kuantizasyon ve bellek
- Bugünkü model: `gemma-4-E2B-it-Q3_K_M.gguf` (2,54 GB), çalışma belleği 1,85 GB (2048 bağlamda ölçüldü). Embedding: `embeddinggemma-300M-Q8_0.gguf` (0,33 GB).
- Q3_K_M x86 için seçildi ve **ARM'de iki hızlandırmanın da dışında kalıyor** (araştırma raporu 2, llama.cpp kaynağı): CPU repack (`ggml-cpu/repack.cpp`, NEON + i8mm/dotprod) Q4_0, Q4_K, Q5_K, Q6_K, Q8_0, IQ4_NL, MXFP4, Q2_K'yı yeniden paketliyor, **Q3_K'yı değil**; OpenCL (Adreno) backend'i de Q3_K'yı desteklemiyor. Bu yüzden M0 deneyi **Q3_K_M (2,54 GB) ile Q4_0 (2,84 GB)** ve gerekirse Q4_K_M'yi birlikte ölçer: hız, tepe RSS (repack edilen ağırlıklar mmap dışında, anonim bellekte durur) ve doğruluk. Kuantizasyon değişirse çıkarım değerlendirme seti hem masaüstünde hem telefonda yeniden koşulur (MH1); masaüstü de aynı dosyaya geçebilir (tek model dosyası, tek kalite ölçümü).
- **M0 kararı (İK-15, 2026-12-09): telefonda Q4_0** (`gemma-4-E2B-it-Q4_0.gguf`, 3,04 GB), 6 iş parçacığı. Referans telefonda prompt işleme Q4_0 54,7 tk/s, Q3_K_M 16,6, Q4_K_M 16,7; üretim üçünde ~10 tk/s (bellek bant genişliğine bağlı). Kalite ayrık test setinde telefonda %93,5 (masaüstü Q3_K_M %91, McNemar p = 0,30). Tepe RSS 2,5–2,9 GB (repack ağırlıkları anonim bellekte). Masaüstünün de Q4_0'a geçmesi önerilir (masaüstü Linux'ta Q4_0 %93), karar ayrı. Ayrıntı: `research/mobile-spike/RESULTS.md`.
- llama.cpp Android derlemesi (resmi tarif): `-DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-28 -DGGML_CPU_KLEIDIAI=ON -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DGGML_LLAMAFILE=OFF -DLLAMA_OPENSSL=OFF`; dotprod/i8mm/SVE/SME çekirdekleri çalışma anında seçilir. OpenCL için Khronos başlıkları + ICD loader NDK ile derlenir, `-DGGML_OPENCL=ON`. NDK r28+ 16 KB hizalamayı varsayılan yapar. Masaüstünde b11280 kullanılıyor; mobil derleme aynı sürümden başlar, yükseltme ayrı ve ölçümlü yapılır.
- Telefonda sohbet bağlamı masaüstündeki 8192'den küçük başlar (öneri 4096); asistan bağlam bütçesi buna göre ayarlanır (M0 ölçümüyle kesinleşir).
- v1'de embedding yok (§1.3). M6'da A sınıfı telefonda açılır (6.6 ölçümü, `research/mobile-spike/RESULTS.md`): embedding sunucusu Android'de `--no-repack` ile başlar (tepe RSS 387 MB, 68 MB'ı özel bellek; soğuk başlangıç + soru vektörü sohbet modelinin yanında p95 1,65 s). Sorunun vektörü, sohbet modeli kapalıyken ya da açıkken `MemAvailable` ≥ 1.686 MB (1.536 + sunucunun ondan aldığı en çok 150) ise çıkarılır ve sunucu hemen bırakılır; bellek yetmiyorsa soru kelime aramasıyla yanıtlanır. Sohbet modeli embedding için asla durdurulmaz (MOB-MEM-003).
- Notların dizini telefonda yalnız MOB-BG-009 koşullarında ve sohbet modeli kapalıyken işlenir: en çok 10 dakika, ardından en az 10 dakika ara.
- `onTrimMemory(UI_HIDDEN / BACKGROUND)` gelince (API 34+ yalnız bunlar gelir) etkin bir iş yoksa model hemen kapatılır (masaüstündeki 60 s boşta kapanma kuralının mobil karşılığı).

### 7.4 Modelin cihaza ulaşması
| Seçenek | Artı | Eksi |
|---|---|---|
| **İlk açılışta indirme (masaüstüyle aynı, önerilen v1)** | Mevcut `models::download` kodu (SHA-256 doğrulama, devam ettirme) yeniden kullanılır; kullanıcı onayı akışı aynı | Hugging Face'e bağımlılık; hücresel veri uyarısı PLA'nın sorumluluğunda |
| Play for On-device AI (AI pack, fast-follow) | Play dağıtır, RAM/SoC hedefleme, delta güncelleme | AI pack başına 1,5 GB: 2,54 GB model `llama-gguf-split` ile 2 pakete bölünmeli; Play'e bağımlılık, masaüstüyle ayrı yol |

**Karar (İK-03):** v1'de ilk açılışta indirme; Wi-Fi varsayılan, hücresel veride boyutu gösterip ayrıca onay ister; boş alan < model + 1 GB ise indirmeyi başlatmaz. AI pack v1.1'de yeniden değerlendirilir (özellikle RAM hedeflemesi için).

---

## 8. Arka plan işleri ve enerji

Kaynak: araştırmacı raporu 2 (Android FGS türleri ve zaman aşımları, arka plandan FGS başlatma kısıtları, Android 16 job kotaları, AOSP `ActivityManagerService`).

### 8.1 Android kuralları (özet)
- `dataSync` foreground service: Android 15+ hedefleyen uygulamada arka planda **24 saatte toplam 6 saat**; kullanıcı uygulamayı öne getirince sayaç sıfırlanır; süre dolunca `onTimeout()` → birkaç saniyede `stopSelf()` yoksa çökme. Tanımında "Local file processing" geçiyor; Play beyan kategorisi "Local processing: Other" (yalnız kullanıcının başlattığı işler).
- `mediaProcessing` yalnız medya içindir; `shortService` ~3 dk ve tek iş içindir; `specialUse` Play incelemesine tabi (Syncthing-Fork kullanıyor) — yedek seçenek.
- **Arka plandan FGS başlatmak yasak**; istisnalar: bildirim/eylem etkileşimi, exact alarm tetiklenmesi, boot vb.
- **Android 16:** WorkManager/JobScheduler işleri standby kovasına göre kotalı; FGS ile eşzamanlı ya da `setForeground` kullanan uzun işler de kotayı tüketir.
- **Süreç öldürme:** AOSP'de "aşırı CPU" denetimi yalnız proc state ≥ HOME olan süreçlere ve onların phantom alt süreçlerine uygulanıyor. **FGS ya da çalışan bir job varken uygulama ve `llama-server` alt süreci CPU yoğun diye öldürülmez**; ikisi de yokken 5–10 dk içinde öldürülme beklenir. Sistem genelinde en fazla 32 phantom süreç.
- **Bellek:** API 34'ten beri `onTrimMemory` RUNNING_* / MODERATE / COMPLETE düzeyleri uygulamalara gönderilmiyor; pratikte yalnız `UI_HIDDEN` ve `BACKGROUND` geliyor. LMK önce arka plandakileri öldürür. mmap ile yüklenen model ağırlıkları geri alınabilir sayfalardır; KV önbelleği ve (Q4_0 gibi) yeniden paketlenmiş ağırlıklar anonim bellektir.

### 8.2 Karar (İK-06): iki kanal
| Kanal | Ne zaman | Android mekanizması | Sınırlar |
|---|---|---|---|
| **Etkileşimli** | Kullanıcı notu kapatır, 45 s yazmaz (masaüstü tetikleri), asistana soru sorar, "şimdi işle" der — iş **uygulama öndeyken** kuyruğa girer Kuyrukta bir **kanal** alanı vardır (`extraction_queue.channel`: `interactive` / `auto`). Kullanıcının bu cihazda yaptığı düzenlemeler `interactive`, dış değişiklikler ve açılıştaki toplu iş (FR-EXT-030 son 30 gün) `auto` olarak girer. Uygulama öndeyken bir `interactive` iş kuyruğa girdiğinde, FGS çalışmıyorsa `dataSync` FGS başlatılır (ilerleme bildirimi + Durdur); FGS yalnız `interactive` işleri işler. Arka plana geçişte (`onStop`) **yeni FGS başlatılmaz**; çalışan servis sürer. `ForegroundServiceStartNotAllowedException` yakalanırsa iş otomatik kanala düşer (MOB-BG-006) | Oturum ≤ 10 dk (MOB-BG-003); bitince `stopSelf()`; 6 saatlik kota dolunca `onTimeout()` → blok sınırında dur, kalanı WorkManager'a (MOB-BG-007) |
| **Otomatik** | Dışarıdan gelen değişiklikler (senkron), kalan kuyruk, günlük bakım, telafi | WorkManager tek seferlik/periyodik iş; kısıtlar `requiresCharging` + `requiresBatteryNotLow` (+ isteğe bağlı `requiresDeviceIdle`) — masaüstündeki "boşta + şebeke gücü" kuralının karşılığı | `setForeground` **kullanılmaz** (Android 16 kota cezası); iş ≤ 8 dk'lık dilimlere bölünür, her not bir kontrol noktası, kalan iş yeniden kuyruğa |

- `llama-server` yalnız uygulama öndeyken ya da bu iki kanaldan biri etkinken ayakta durur. Uygulama arka plana geçtiğinde etkin iş yoksa **5 s içinde** kapanır (MOB-BG-010: Android, arkadaki uygulamanın alt süreçlerine öndeyken harcadıkları işlemci süresini de yazar ve sınırı aşanı uygulamayla birlikte kapatır); öndeyken son istekten sonra **90 s** dolunca kapanır (masaüstünde 60 s; telefonda hafıza adımı cevaptan 60 s sonra başladığı için daha uzun; kısa süreli uygulama değişiminde asistanın soğuk başlatma + FR-QA-017 ön okuma bedelini — masaüstü hızıyla ~48 s — her seferinde ödememek için). `BACKGROUND` gelirse beklemeden kapanır. Açılışta PID dosyasından yetim süreç temizlenir.
- Gerekli izinler: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC` (Android 14+), `POST_NOTIFICATIONS`.
- **M0 sonucu ve değişiklik (İK-19, 2026-12-09):** referans telefonda `setForeground`'suz WorkManager işi `/background` cpuset'ine düştü; model 47,5 s'de yüklendi ama tek bir blok 300 s'de yanıt vermedi. `dataSync` FGS ekran kapalıyken `/foreground-boost`'ta çalıştı: 10 bloklu not tipik ~65 s, p95 95,9 s; uygulama öndeyken (`/top-app`) ~47 / 86,7 s. Hiçbir koşuda alt süreç öldürülmedi. **Bu yüzden model işi yalnız FGS'de (ya da uygulama öndeyken) yapılır; WorkManager yalnız modelsiz işleri yapar** (bakım, tarama, alarmların yeniden kurulması, yedek) ve otomatik kanaldaki (`auto`) model işleri kuyrukta bekleyip uygulama bir sonraki açıldığında FGS oturumunda işlenir. Yukarıdaki tablonun "Otomatik" satırındaki çıkarım ve telafi bu kurala tabidir. Açık deneme (M3): şarjdayken bir Worker'ın `setForeground` ile çağrılması Android 12+'da arka plandan FGS başlatma yasağına takılıyor mu.
- **Termal / sürekli yük (M0):** soğuk başlangıçla 10 dk çıkarımda termal durum NONE kaldı (pil 35,5 → 39,9 °C) ama ~8. dakikadan sonra istek süresi ~2 kat uzadı; telefon önceden ısınmışsa MODERATE'ten başladı ve süre ~3 kat uzadı. Ön planda ekran açıkken MODERATE 5,3. dakikada geldi. SEVERE hiç görülmedi.
- **Termal:** iş sırasında her 10–15 s'de `PowerManager.getThermalHeadroom(10)` okunur (`getCurrentThermalStatus` bazı cihazlarda hep NONE döndüğü için headroom birincil, status yedek). Headroom ≥ 0,85 → iş parçacığı sayısı düşürülür; ≥ 0,95 ya da status ≥ SEVERE → blok sınırında duraklatılır (MOB-BG-002). Headroom NaN dönerse (10 s'den sık çağrı) son değer kullanılır.
- **Batarya:** şarjda değilken %20 altında model işi başlamaz.

---

## 9. Masaüstü ↔ telefon senkronizasyonu

### 9.1 Sorun
Notlar düz Markdown dosyası olduğu için herhangi bir dosya senkron aracıyla iki cihaza taşınabilir. Asıl sorun **`pla.db`**: görevlerin durumu (tamamlandı, ertelendi, düzenlendi), elle eklenen görevler, ölçümler, ret kayıtları ve "kullanıcı kazanır" kuralı bu veritabanında yaşar ve vault'un dışında, cihaza özel klasördedir. Bugünkü tasarım tek cihaz varsayar:

- İki cihaz aynı notu ayrı ayrı çıkarırsa her cihazın kendi görevleri olur. Telefonda "tamamlandı" denen görev bilgisayarda açık kalır ve **iki hatırlatıcı** gelir (anti-goal, §1.5).
- `block_id` cihazda bulanık eşleştirmeyle atanır; iki cihazda aynı blok farklı kimlik alır.
- Model çıktısı CPU mimarisine göre (x86 AVX vs ARM NEON) sayısal olarak farklılaşabilir; "iki cihaz da aynı sonucu üretir" varsayımı güvenli değil.
- SQLite dosyasını dosya senkron aracıyla taşımak (ör. `pla.db`'yi vault'a koymak) **yasak**: eşzamanlı yazmada dosya bozulur ya da bir tarafın değişiklikleri kaybolur.

### 9.2 Seçenekler
| Seçenek | Nasıl | Artı | Eksi |
|---|---|---|---|
| S1 — Bağımsız cihazlar | Her cihaz kendi `pla.db`'si; notlar senkronlanır | İş yok | Çift görev, çift bildirim; anti-goal'ü ihlal eder |
| S2 — Tek "işleyici" cihaz | Vault başına bir cihaz çıkarım yapar; diğeri yalnız not düzenler | Basit | Telefon tek başına ölçüm üretemez (MS-1 kırılır); görev durumu yine senkronlanmaz |
| **S3 — Vault içinde işlem günlüğü (önerilen)** | Her cihaz `pla.db` değişikliklerini vault'ta **kendine ait, yalnız eklenen** bir günlük dosyasına yazar; diğer cihazlar bu günlükleri okuyup kendi veritabanlarına uygular | Kullanıcının mevcut senkron aracıyla çalışır, sunucu yok, dosya çakışması yok (her dosyanın tek yazarı var) | Tasarım ve test işi; senkron gecikmesinde kısa süreli tutarsızlık |
| S4 — CRDT kütüphanesi (cr-sqlite, Automerge) | Veritabanını CRDT ile birleştirmek | Genel çözüm | cr-sqlite'ın son sürümü 2024-01 (sürüm çıkmıyor); Automerge aktif (Rust 0.12.0, 2026-09) ama belge modeli, SQLite şemasıyla eşleme işi büyük; yeni bağımlılık |

### 9.3 Önerilen tasarım (S3) — "cihaz günlükleri"

Bu desen yeni değil: **DecSync** (Syncthing üzerinden RSS/kişi/takvim senkronu) tam olarak "her cihazın kendi alt dizini, her dosyanın tek yazarı, anahtar bazında en yeni zaman damgası kazanır" tasarımını kullanıyor; **Actual Budget** alan düzeyinde LWW mesaj günlüğü + Hybrid Logical Clock + eksik mesaj tespiti için merkle ağacı kullanıyor (araştırma raporu 2).
- **Yer:** `<vault>/.pla/sync/<device_id>/<YYYY-MM>.jsonl`. Her cihaz yalnız kendi klasörüne yazar; dosya senkron aracı hiçbir dosyada iki yazar görmez. `.pla/` zaten PLA'nın vault içi klasörü (yedekler orada).
- **Kayıt:** `{"op":"task.complete","id":"<task_id>","at":"<ISO zaman>","dev":"<device_id>","hlc":"<hibrit mantıksal saat>","data":{…}}`. Kimlikler zaten UUID (`task_id`, `metric_id`, `routine_id`, `rejection_id` TEXT anahtar), bu yüzden cihazlar arası çakışmaz.
- **Birleştirme kuralı:** alan bazında "son yazan kazanır" (HLC ile sıralı); **silme ve "kullanıcı kazanır" işaretleri kalıcı** (tombstone): bir cihaz bir öğeyi silmiş ya da kullanıcı düzenlemişse diğer cihazın yapay zekâsı onu geri getiremez. Bu, masaüstündeki BR "kullanıcı kazanır" kuralının çok cihazlı hâli.
- **Çıkarımın tekilleştirilmesi (talep kaydı):** Bir cihaz bir bloğu çıkardığında günlüğe `claim(note_rel, block_hash)` yazar. Diğer cihaz aynı içerik hash'ine sahip bloğu dış değişiklik olarak gördüğünde önce talep var mı diye bakar; varsa çıkarmaz, öğeleri günlükten alır. Talep henüz gelmemişse (senkron gecikmesi) **bekleme süresi** kadar (öneri 10 dk, ayar) bekler. İki cihaz çevrimdışıyken aynı bloğu çıkarırsa birleştirmede **imza eşleştirme** (aynı not + blok hash + tür + normalize başlık + tarih) ile ikinci öğe birinciye bağlanır ve tek bildirim kalır.
- **Hatırlatıcı tekilliği:** Bir hatırlatıcı bir cihazda "tamamlandı/ertelendi" olursa günlük kaydı diğer cihaza ulaşınca o cihazın alarmı iptal edilir. Ulaşmadan önce iki cihaz da bildirim gösterebilir; bu kabul edilen kısa pencere (ölçüt NFR-MOB-SYN-002).
- **Sıkıştırma:** Ayda bir dosya; 12 aydan eski dosyalar bir anlık görüntüye (`snapshot-<YYYY-MM>.json.gz`) katlanır.
- **Tuzaklar ve önlemler (araştırma raporu 2):**
  - *Cihaz kimliği kopyalanması:* yedekten geri yükleme ya da klonlama iki cihaza aynı kimliği verir → kimlik ilk açılışta üretilir, uygulama yedeğinden (Auto Backup) hariç tutulur; masaüstünde kopya tespiti (`vault.rs`) cihaz kimliğine de uygulanır.
  - *Yarım satır:* Drive gibi araçlar dosyayı atomik yerleştirmeyebilir → okuyucu `\n` ile bitmeyen son satırı yok sayar, sonraki okumada tekrar dener.
  - *Saat kayması:* HLC; eşitlikte cihaz kimliğiyle deterministik karar.
  - *Idempotent uygulama:* her kaydın `event_id`'si var; uygulanan kayıtlar `sync_applied` tablosunda.
  - *Değişmeli olmayan işlemler* (tamamla / geri al): olay olarak değil, alan düzeyinde LWW kayıt olarak modellenir (`task.status = done @hlc`).
  - *Tombstone ömrü:* bir cihaz yalnız kendi günlüğünü sıkıştırabilir; tombstone'lar en az 180 gün tutulur.
  - *Şema sürümü* her satırda; eski istemci bilmediği alanı silmez, olduğu gibi korur.
- **Gizlilik:** Günlük, notlarla aynı yerde ve aynı senkron aracıyla taşınır; yeni bir veri akışı açmaz. İçerik düz JSON (notlar gibi); şifreleme V2.

**Bilinen zayıf noktalar (denetçi):** (1) Bir blok bir cihazda kısmen düzenlenip diğerinde başka türlü düzenlenirse iki farklı `block_hash` oluşur ve iki talep çakışmaz; bu durumda imza eşleştirmesi tek savunma hattıdır ve test matrisinde ayrı senaryo olmalı. (2) 10 dakikalık bekleme yalnız **dışarıdan gelen** (başka cihazdan senkronlanan) değişikliklere uygulanır; cihazın kendi editöründe yazılan blok beklemeden çıkarılır, bu yüzden MS-1 yavaşlamaz.

### 9.4 Tasarımın tamamlayıcı kuralları (denetçi, 2. tur)
1. **Blok kimliği cihazlar arası taşınmaz.** `pla.db`'de `foreign_keys = ON` (`db.rs:92`) ve `task.block_id`, `metric_record.block_id`, `rejection.block_id NOT NULL` → `block(block_id)`. Uzak cihazın `block_id`'si yerelde yoktur. Günlük bu yüzden blok yerine **blok imzası** `(note_rel, text_hash)` taşır; uygulama aşamasında yerel `block_id`'ye eşlenir (yerelde o blok yoksa `sync_pending` tablosunda bekler, not senkronlanıp bloklar oluşunca uygulanır). Ret kayıtları da imzayla taşınır; böylece "kullanıcı kazanır" cihazlar arasında geçerli olur.
2. **Rutinler ve rutin görevleri deterministik kimlik alır.** Bugün hem rutin (`routines.rs:92`) hem her günkü görevi (`routines.rs:177`) `new_id()` ile üretiliyor; iki cihaz aynı rutin için iki rutin, iki görev ve iki hatırlatıcı üretir. Kural: çıkarımdan doğan rutinde `routine_id = uuid_v5(blok imzası + rutin imzası)`, elle eklenen rutinde rastgele kimlik kalır ama günlükle taşınır; görevde `task_id = uuid_v5(routine_id, date)`. Mevcut kayıtlara dokunulmaz, yalnız yeni üretimler deterministik olur. Bu değişiklik M5'ten **önce**, masaüstüne de gider.
3. **İlk katılım:** telefon vault'u ilk açtığında `.pla/backup/` altında başka bir cihazın yedeği varsa, `before_open` onu geri yüklemeyi teklif eder; iki cihaz da kullanılmaya devam ederse aynı UUID'lerle ayrı ayrı ilerlerler. O cihaz son 30 günde görüldüyse (iki cihaz birlikte kullanılıyor olabilir) **teklif uyarıyla yapılır** (Ayberk, 2026-12-23; önceki kural teklifi gizliyordu ve yeni bilgisayara kopyalanan kasa tek söz edilmeden boş açılıyordu, B-04): uyarı cihazın adını ve son görüldüğü günü söyler, "PLA'yı orada bu kasayla hâlâ kullanıyorsan geri yükleme, iki cihazda da eşitlemeyi aç" der, ve "Geri yükle" ana düğme olmaz. Böylece "bilgisayarı bırakıp telefona taşınma" (ve masaüstünde yeni bilgisayara geçiş, FR-BKP-004) yolu açık kalır. Bu kasayı eşitleyen (`.pla/sync/<device_id>/` klasörü olan) bir cihazın yedeği hiç teklif edilmez: ona katılınır. Sağlam yedeklerin en yenisi teklif edilir; aynı günün iki yedeğinden uyarı gerektirmeyen seçilir. Eski adlı (cihaz kimliği olmayan) yedekler bugünkü gibi davranır (MOB-SYN-007). M5'te "katıl" akışı: en yeni anlık görüntüden başla, ardından günlüğü o anlık görüntünün HLC'sinden itibaren uygula.
4. **Önyükleme sırası:** yeni katılan cihaz, diğer cihazların günlüklerini tamamen uygulamadan ilk çıkarımı (FR-EXT-030 "son 30 gün") yapmaz.
5. **Değişikliklerin tek noktadan toplanması:** `tasks`, `metrics`, `routines`, `pipeline`, `review` modüllerinde onlarca doğrudan `UPDATE` var; hepsini elle günlüğe bağlamak hem pahalı hem kırılgan. Öneri: SQLite **trigger**'larıyla bir `sync_outbox` tablosu doldurulur, günlük yazıcı bu tablodan okur; uzak kayıt uygulanırken bir bağlantı ayarı (`PRAGMA`/geçici tablo bayrağı) trigger'ı susturur ki yankı oluşmasın.
6. **Çakışma tablosu** (aynı öğe, iki cihaz, senkron öncesi):

| A cihazı | B cihazı | Sonuç |
|---|---|---|
| Düzenle | Sil | Silme kazanır (tombstone); düzenleme kaybolur (masaüstünde çöp listesi yok; v1.1 adayı) |
| Tamamla | Ertele | Tamamla kazanır (durum alanında "done" ertelemeden üstün) |
| Tamamla | Tamamla | Tek kayıt; en erken `completed_at` |
| Ret (kullanıcı geri aldı) | Yeniden çıkarım | Ret kazanır (kullanıcı kazanır) |
| Düzenle | Düzenle (farklı alanlar) | Alan bazında birleşir |
| Düzenle | Düzenle (aynı alan) | HLC'si büyük olan |

7. **Masaüstüne erken kalp atışı:** M5 öncesi çok cihaz algılaması (MOB-VLT-006) bugünkü masaüstü sürümünde çalışmaz, çünkü masaüstü `.pla/devices/` yazmıyor. Bu yüzden M1'de çıkacak masaüstü sürümü (0.2) `.pla/devices/<device_id>.json` kalp atışı dosyasını yazar (ad, platform, son görülme); ayrıca yedek dosyası adına cihaz kimliği eklenir. Eski masaüstü sürümleri için ek sinyal: `.pla/backup/pla-*.db` dosyasının varlığı.

### 9.5 Vault'a yazılan dosyaların cihaz kuralları
| Dosya | Bugün | Çok cihazda kural |
|---|---|---|
| `.pla/config` (`vault_id`) | Boşsa ilk açılışta yazılır; kopya tespitinde yeniden yazılır | Yalnız vault'u **oluşturan** cihaz yazar; diğer cihaz `vault_id` yoksa bekler ve uyarır. Kopya tespiti `.pla/sync/` varken devre dışı |
| `.pla/backup/pla-YYYY-MM-DD.db` | Günlük yedek | Ad cihaz kimliği içerir: `pla-<device>-YYYY-MM-DD.db` |
| `reports/weekly/<hafta>.md` | Pazar günü üretilir | Raporu yalnız "rapor cihazı" yazar (ayar; varsayılan: masaüstü varsa masaüstü). Mobil v1'de telefon rapor yazmaz (§1.3) |
| Bugünün günlük notu (`daily/…`) | `open_today` yoksa oluşturur | Boş şablonla oluşturma çakışmaz sayılır ama senkron aracı iki dosya görür. Kural: dosya yoksa oluşturmadan önce 2 s senkron gecikmesi beklenmez; çakışma kopyası (`*.sync-conflict*`) algılanırsa PLA iki içeriği birleştirmeyi önerir |
| Hafıza dosyaları, asistan önerileri (`recall`, `qa/tools`) | Model vault'a yazar | Senkron açıkken PLA'nın ürettiği hafıza satırlarını yalnız **yazar cihaz** dosyaya yazar (MOB-SYN-011): son 30 günde görülmüş cihazlardan masaüstü telefondan önce gelir, eşitlikte küçük cihaz kimliği. Yazar olmayan cihaz konuşmadan öğrendiğini `memory_inbox` satırı olarak senkron günlüğüne koyar; yazar cihaz satırı dosyaya işler ve siler, silme öbür cihazlara gider; aynı konuda sonra söylenen kazanır, geç kalan söz arşive gider (MOB-MEM-001). Yazar cihazın PLA'sı bu satırı okuyamayacak kadar eskiyse (kalp atışında `sync_level` < 2) konuşma turu cihazda bekler. Senkron kapatılınca cihaz kendi yazarıdır ve bekleyen satırları da işler |
| `.pla/sync/<device>/…` | (yeni) | Her cihaz yalnız kendi klasörüne |
| `.pla/devices/<device>.json` | (yeni, M1 masaüstü 0.2 ile) | Her cihaz yalnız kendi dosyasına |
| Rutin görevleri (`pla.db`) | Her gün rastgele kimlikle üretilir | Deterministik kimlik (§9.4-2) |

### 9.6 Mobil v1'de durum
Senkron **M5 aşamasında** gelir (§18). M5'ten önce: PLA bir vault'ta başka bir PLA cihazının izini (`.pla/sync/` ya da `.pla/devices/<id>.json` kalp atışı dosyası) görürse kullanıcıyı uyarır ve "bu cihazda yalnız notlar, yapay zekâ ve hatırlatıcılar kapalı" seçeneğini önerir; böylece çift bildirim oluşmaz.

---

## 10. Bildirimler ve hatırlatıcılar

Kaynak: araştırmacı raporu 2 (Play izin politikası, Android 14 exact alarm değişikliği, Doze belgesi, `tauri-plugin-notification` Kotlin kaynağı).

### 10.1 Bulgular
- `USE_EXACT_ALARM` "çok kısıtlı": yalnız alarm/zamanlayıcı ve takvim uygulamaları; not/görev hatırlatıcıları açıkça sayılmıyor → **istenmez** (Play reddi riski).
- `SCHEDULE_EXACT_ALARM` Android 14+ yeni kurulumlarda **varsayılan reddedilmiş**; `canScheduleExactAlarms()` ile kontrol, kullanıcı ayarlardan verir, verilince `ACTION_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED` gelir.
- Doze'da `setExactAndAllowWhileIdle` uygulama başına **9 dakikada bir** tetiklenebilir.
- Exact alarm tetiklenmesi FGS başlatma istisnasıdır.
- Tauri notification plugin'i zamanlanmış bildirim ve boot'ta yeniden kurmayı destekliyor, ama **eylem düğmeleri uygulamanın arayüzünü açıyor** (`PendingIntent.getActivity`); arka planda Done/Snooze işlemiyor.

### 10.2 Karar (İK-07)
- İzin: `SCHEDULE_EXACT_ALARM` + `POST_NOTIFICATIONS` + `RECEIVE_BOOT_COMPLETED`. İzin ekranı **ilk hatırlatıcı oluşurken** gösterilir (ilk açılışta değil). İzin yoksa `setAndAllowWhileIdle` ile çalışılır ve görev panelinde "hatırlatıcılar birkaç dakika gecikebilir" uyarısı durur (MOB-NTF-004).
- Kendi `pla-android-alarms` plugin'imiz: `AlarmManager` + `BroadcastReceiver` (`goAsync()`), Rust cdylib'i `System.loadLibrary` ile yükleyip **başsız JNI** fonksiyonunu çağırır (§5.2): `reminder_action(id, done|snooze)` SQLite'a yazar ve sonraki alarmı döndürür. Uygulama arayüzü açılmaz.
- **Gruplama:** aynı dakikadaki ve 9 dakikalık Doze penceresine düşen hatırlatıcılar tek alarmda toplanır; alarm tetiklenince `next_alarms` o ana kadar vadesi gelen tümünü döndürür ve her biri için ayrı bildirim gösterilir (gruplanmış bildirim).
- Boot, saat dilimi değişikliği, uygulama güncellemesi ve izin değişiminde tüm alarmlar `pla.db`'den yeniden kurulur (MOB-NTF-003).
- Bildirim kanalları: "Hatırlatıcılar" (yüksek önem), "Arka plan işleri" (düşük önem, FGS ilerlemesi), "Uyarılar".
- Kaçırılan hatırlatıcılar masaüstündeki gibi tek listede toplanır (MOB-NTF-006).

---

## 11. Arayüz (telefon düzeni)

### 11.1 İlke
Masaüstündeki tasarım dili (DESIGN.md: gece mavisi yüzeyler, tek marka rengi nane-teal, yapay zekâ yalnız `sparkles` + `--color-ai` ile işaretlenir, WCAG AA) aynen korunur. Token'lar ve `lib/ui/` bileşenleri ortak; değişen yalnız **kabuk düzeni**. Masaüstünün üç bölmeli, sürüklenebilir düzeni (min 1024 px) telefonda tek sütuna iner.

### 11.2 Ekran yapısı
```
┌─────────────────────────┐
│ PLA          ⟳  ⚙       │  üst çubuk: başlık, model durumu, ayarlar
├─────────────────────────┤
│ [Hatırlatıcı şeridi]    │  ReminderBanner (ortak bileşen)
│                         │
│  sekmenin içeriği       │
│                         │
│                   (＋)  │  hızlı yakalama: bugünün notuna satır ekle
├─────────────────────────┤
│ Bugün Notlar Görevler ✦Asistan Ölçümler │  alt sekme çubuğu
└─────────────────────────┘
```
| Sekme | İçerik | Ortak bileşenler |
|---|---|---|
| Bugün | Bugünün günlük notu (editör), gün özeti, bugünün görevleri | `Editor`, `DaySummary`, `TaskRow` |
| Notlar | Klasör ağacı + arama + hızlı açma; not tam ekran editörde açılır, geri bağlantılar ve özellikler alt sayfada | `FileTree`, `SearchPanel`, `QuickOpen`, `Backlinks`, `Properties` |
| Görevler | Görev paneli, inceleme kutusu, rutinler | `TaskPanel`, `RoutineList` |
| Asistan | Asistan paneli tam ekran | `AssistantPanel` |
| Ölçümler | Ölçüm grafikleri ve hızlı giriş | `metrics/*` |

- **Graf görünümü** (d3-force) mobil v1'de yok; telefonda pil ve dokunmatik etkileşim maliyeti yüksek (v1.1 adayı).
- **Klavye:** Editör açıkken alt sekme çubuğu gizlenir; Markdown araç şeridi (başlık, liste, onay kutusu, `[[`) klavyenin üstünde durur.
- **Dokunmatik hedefler** en az 48×48 dp; masaüstü `IconButton` boyutları mobil kabukta büyütülür (token ile, sabit değerle değil).
- **Geri tuşu / hareketi:** her sekmenin kendi geçmişi; Android "predictive back" desteklenir.
- **Kenar boşlukları:** edge-to-edge (Android 15+ zorunlu), sistem çubukları için güvenli alan boşlukları.

### 11.3 Kod düzeni (UI)
`App.svelte` masaüstü kabuğu olarak kalır; yanına `MobileApp.svelte` eklenir. `main.ts` platforma göre birini yükler (Tauri `platform()` ya da derleme zamanı `import.meta.env`). Bileşenler `lib/` altında ortak kalır; yalnız düzen ve dokunmatik farkları kabukta çözülür. Mevcut testler (`*.test.ts`) iki kabukta da geçer; mobil kabuk için yeni testler eklenir.

---

## 12. Fonksiyonel gereksinimler

Masaüstü SRS v1.4'teki gereksinimler, aşağıda açıkça değiştirilmedikçe mobilde de geçerlidir ("Windows bildirimi" → "Android bildirimi" gibi platform adları dışında). Bu bölüm yalnız **mobile özgü** gereksinimleri tanımlar. Biçim masaüstü SRS ile aynı: EARS kalıbı (U: her zaman, E: olay, S: durum, W: istenmeyen durum, O: isteğe bağlı özellik), öncelik (Y yüksek / O orta / D düşük), doğrulama (T test, A analiz/ölçüm, İ inceleme, G gösterim, DS değerlendirme seti), aşama.

### 12.1 Platform ve yaşam döngüsü (MOB-PLT)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-PLT-001 | U | The Android app shall be built from the same `pla-core` crate and the same database migrations as the desktop app. | Y | İ | M1 |
| MOB-PLT-002 | U | The app shall support arm64-v8a devices running Android 11 (API 30) or later and target at least API level 36. | Y | İ | M1 |
| MOB-PLT-003 | E | WHEN the app process is started by a background component (worker, alarm, boot), the system shall open the user data through a headless entry point without starting the web view. | Y | T | M2 |
| MOB-PLT-004 | W | IF the process is killed while a job runs, THEN the next start shall resume the job from the queue without duplicating items. | Y | T | M2 |
| MOB-PLT-005 | U | Desktop-only features (tray, autostart, single instance, local model scan) shall be excluded from the Android build at compile time. | Y | İ | M1 |
| MOB-PLT-006 | E | WHEN the app receives `onTrimMemory` with UI_HIDDEN and no model job is active, the system shall stop the model process within 5 s (MOB-BG-010); in front it stops after 90 s without requests; WHEN it receives BACKGROUND, within 2 s. | Y | T | M3 |
| MOB-PLT-007 | U | All entry points in one process (Tauri commands, alarm receiver, worker, service) shall share a single session with one database writer and one model host. | Y | T | M2 |
| MOB-PLT-008 | U | At most one chat model server shall run at any time; WHERE semantic search is enabled, one embedding server may run beside it while at least 1.5 GB of memory stays available. | Y | T | M2, M6 |
| MOB-PLT-009 | U | Recovery checks shall run once per process when the session opens, and shall never move or restore `pla.db` while a connection to it is open. | Y | T | M2 |
| MOB-PLT-010 | U | No Android component shall declare a separate `android:process`. | Y | İ | M2 |

### 12.2 Vault ve depolama (MOB-VLT)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-VLT-001 | E | WHEN the app starts for the first time, the system shall offer Device storage (a folder under shared storage, requires all-files access) or App storage, explain the difference, and create or open the vault there. | Y | G | M2 |
| MOB-VLT-007 | W | IF all-files access is revoked or denied, THEN the system shall keep app-private data intact, show why the vault cannot be opened, and offer to grant access again or to move to App storage. | Y | T | M2 |
| MOB-VLT-008 | U | The foreground rescan of MOB-VLT-003 shall finish within 1 s for the 2 000-note reference vault when nothing changed. | O | A | M2 |
| MOB-VLT-009 | U | Atomic replace (temp file + rename) shall be verified by an automated test on both storage modes on a real device (FUSE shared storage and app storage). | Y | T | M2 |
| MOB-VLT-002 | U | Notes shall remain plain Markdown files openable by Obsidian; desktop FR-VLT-001…005 apply unchanged. | Y | T | M2 |
| MOB-VLT-003 | E | WHEN the app comes to the foreground, the system shall rescan the vault for changes made while it was closed and queue changed blocks for extraction. | Y | T | M2 |
| MOB-VLT-004 | U | A save shall leave each note either in its previous or new complete state on the chosen storage (desktop NFR-REL-001 re-verified on device). | Y | T | M2 |
| MOB-VLT-005 | U | `pla.db`, `cache.db`, models and logs shall be stored in app-private storage and excluded from Android Auto Backup unless the user enables it. | Y | İ | M2 |
| MOB-VLT-006 | E | WHEN the vault contains evidence of another PLA device (`.pla/devices/` or `.pla/sync/` of another device id) and sync (M5) is not enabled, the system shall warn the user and offer a notes-only mode with AI extraction and reminders off. | Y | T | M2 |

### 12.3 Arayüz (MOB-UI)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-UI-001 | U | The phone layout shall provide bottom tabs Today, Notes, Tasks and Metrics, and WHERE the assistant is enabled, an Assistant tab (§11). | Y | G | M2 |
| MOB-UI-002 | S | WHILE the soft keyboard is open, the editor caret and the Markdown toolbar shall remain visible above the keyboard. | Y | T | M2 |
| MOB-UI-003 | U | Turkish and English text input via Gboard and Samsung Keyboard, including composition, autocorrect and `ı İ ğ ş ç ö ü`, shall produce the same file content as typing on desktop. | Y | T | M2 |
| MOB-UI-004 | U | Every touch target shall be at least 48×48 dp and every text pair shall meet WCAG 2.1 AA in both themes. | Y | A | M2 |
| MOB-UI-005 | U | AI-created items shall keep the ✦ mark, Undo, and link to their source line as on desktop. | Y | T | M3 |
| MOB-UI-006 | E | WHEN the user presses back, the system shall navigate within the current tab's history before leaving the app. | O | G | M2 |

### 12.4 Hızlı yakalama (MOB-CAP)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-CAP-001 | E | WHEN text is shared to PLA from another app, the system shall append it to today's daily note (or `inbox/` per setting) with the source app name and time. | Y | T | M2 |
| MOB-CAP-002 | E | WHEN the user taps the quick-capture button, the system shall open today's note at the end, keyboard open, within 1 s. | O | A | M2 |
| MOB-CAP-003 | O | WHERE the launcher supports app shortcuts, the system shall offer "New note" and "Today" shortcuts. | D | G | M2 |

### 12.5 Model ve yapay zekâ (MOB-MDL)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-MDL-001 | E | WHEN the AI setup starts, the system shall classify the device (§2.3) by total RAM, ABI and CPU features and recommend a model or the AI-off mode. | Y | T | M3 |
| MOB-MDL-002 | W | IF the device is on a metered network, THEN the system shall show the download size and require a separate confirmation before downloading a model. | Y | T | M3 |
| MOB-MDL-003 | W | IF free storage is less than the model size plus 1 GB, THEN the system shall not start the download and shall say how much space is needed. | Y | T | M3 |
| MOB-MDL-004 | U | Model files shall be verified with SHA-256 before first use (desktop NFR-SEC-003). | Y | T | M3 |
| MOB-MDL-005 | U | Extraction on Android shall use the same JSON schema and validation as desktop; 100% of outputs on the extraction evaluation set shall be syntactically valid. | Y | DS | M3 |
| MOB-MDL-006 | U | The model process shall listen only on 127.0.0.1 with a per-run random port and a ≥256-bit API key that is never written to disk or logs. | Y | İ | M3 |
| MOB-MDL-007 | W | IF the app process dies, THEN the model process shall terminate within 5 s; the server shall be started from the session's long-lived model thread so that the parent-death signal is tied to the process lifetime. | Y | T | M1 |
| MOB-MDL-008 | E | WHEN the session opens, the system shall terminate a model server left from a previous run (PID file) before starting a new one. | Y | T | M1 |
| MOB-MDL-009 | O | WHERE the device is class B (6 GB) and the user chooses "try anyway", the system shall enable extraction only while charging and keep the assistant off. | O | T | M3 |

### 12.6 Arka plan işleri (MOB-BG)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-BG-001 | E | WHEN the user leaves a note or the app goes to background with queued blocks, the system shall run extraction in a foreground service showing a progress notification with a Stop action. | Y | T | M3 |
| MOB-BG-002 | S | WHILE the thermal headroom (10 s forecast) is at least 0.95, or the thermal status is SEVERE or higher, or the battery is below 20% and not charging, the system shall not start model work and shall pause running work at the next block boundary; at headroom 0.85 it shall reduce model threads. | Y | T | M3 |
| MOB-BG-003 | U | A single background extraction session shall run at most 10 minutes; remaining blocks wait for the next session. | Y | T | M3 |
| MOB-BG-004 | E | WHEN the device is charging and idle, the system shall run daily maintenance without the model through WorkManager (the mobile equivalent of desktop "idle + mains power"); catch-up extraction shall wait in the queue for the next foreground-service session (İK-19). | Y | T | M3 |
| MOB-BG-005 | O | WHERE the user enables "Only while charging", the system shall run all model work only while charging. | O | T | M3 |
| MOB-BG-006 | W | IF starting the foreground service is refused by the system, THEN the system shall keep the queued work for the next foreground-service session without losing it (İK-19). | Y | T | M3 |
| MOB-BG-007 | E | WHEN the foreground service time limit is reached (`onTimeout`), the system shall stop at the next block boundary within 3 s, stop the service, and keep the rest queued for the next session (İK-19). | Y | T | M3 |
| MOB-BG-008 | E | WHEN an interactive job (an edit made on this device) is queued while the app is in the foreground and the foreground service is not running, the system shall start it; the foreground service shall process interactive jobs first and then queued automatic jobs within the session limit (İK-19). | Y | T | M3 |
| MOB-BG-009 | U | The phone shall start daily summaries, memory inference and the weekly report by itself only while it is charging (a charger is connected) and model work is permitted (İK-19), and either PLA is in front and untouched for 1 minute or the foreground service is running. | Y | T | M6 |
| MOB-BG-010 | U | The model process shall not outlive PLA's time in front or its foreground service: once neither holds, it stops within 5 s. WHEN PLA is left while a question is being answered, the foreground service shall carry the answer to its end and then stop. | Y | T | M6 |

### 12.7 Hatırlatıcılar ve bildirimler (MOB-NTF)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-NTF-001 | E | WHEN `notify_at` is reached, the system shall show an Android notification with Done and Snooze 10 min actions, even if the app has not been opened since boot. | Y | T | M2 |
| MOB-NTF-002 | E | WHEN the user taps Done or Snooze on a notification, the system shall update `pla.db` without opening the app UI. | Y | T | M2 |
| MOB-NTF-003 | E | WHEN the device boots, the time zone changes or the app is updated, the system shall reschedule all pending reminder alarms. | Y | T | M2 |
| MOB-NTF-004 | W | IF exact alarms are not permitted, THEN the system shall explain the effect, link to the system setting, and fall back to inexact alarms. | Y | T | M2 |
| MOB-NTF-005 | E | WHEN notification permission is first needed, the system shall ask for POST_NOTIFICATIONS with an explanation, not at first launch. | Y | G | M2 |
| MOB-NTF-006 | U | Missed reminders (device off, app killed) shall be collected into one list on next start, as desktop FR-TSK-016. | Y | T | M2 |
| MOB-NTF-007 | U | Each reminder shall be shown at most once per device; on Android, `AlarmManager` driven by `next_alarms` shall be the only source of reminder notifications. | Y | T | M2 |
| MOB-NTF-008 | U | Routine tasks for the coming day shall be generated before alarms are computed and by a daily day-change alarm, so that routine reminders fire on days the app is not opened. | Y | T | M2 |

### 12.8 Senkron (MOB-SYN) — M5
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-SYN-001 | U | Each device shall write its database changes only to its own append-only log under `.pla/sync/<device_id>/`. | Y | T | M5 |
| MOB-SYN-002 | E | WHEN another device's log contains new entries, the system shall apply them with per-field last-writer-wins ordered by hybrid logical clock, except for the rules of §9.4-6, keeping deletions and user edits final. | Y | T | M5 |
| MOB-SYN-003 | W | IF two devices extracted the same block independently, THEN merging shall link the duplicate item to the first and leave a single reminder. | Y | T | M5 |
| MOB-SYN-004 | W | IF a log line is malformed or has a newer schema version, THEN the system shall skip it, keep reading, and show a warning once. | Y | T | M5 |
| MOB-SYN-005 | U | The same sync implementation shall ship in the desktop app, including cancelling a pending reminder when another device completed or snoozed it. | Y | İ | M5 |
| MOB-SYN-006 | U | Routines created by extraction shall get a deterministic id derived from their block and routine signature, and tasks generated from routines a deterministic id derived from routine id and date. | Y | T | M1 |
| MOB-SYN-007 | W | IF the vault holds no intact backup of this device AND the newest intact one is from another device AND that device's heartbeat in `.pla/devices/` is recent (≤ 30 days), THEN the system shall offer the restore with a warning that names the device and the day it was last seen, and that says not to restore while PLA is still used there with this vault but to turn sync on on both devices; a backup from a device that syncs this vault shall not be offered; manual restore shall stay available in settings with a warning that the other device should stop using this vault (moving from one device to another). | Y | T | M2 |
| MOB-SYN-008 | U | A device joining a synced vault shall apply all other devices' logs before its first extraction run. | Y | T | M5 |
| MOB-SYN-009 | U | Log entries shall reference blocks by signature (note path, text hash) and items by id; applying an entry whose block does not exist yet shall wait, not fail. | Y | T | M5 |
| MOB-SYN-010 | U | Conflicts shall be resolved as in the table of §9.4-6. | Y | T | M5 |
| MOB-SYN-011 | U | With sync on, only the writer device shall write memory lines that PLA produces (conversation, inference, Undo). Files the user edits or opens by hand are theirs. | Y | T | M6 |
| MOB-MEM-001 | E | WHEN a device that is not the writer learns something from the conversation, the system shall hand it to the writer device through the sync log, and the writer shall add it to the memory files once; what the user said later on a topic shall win, whatever order the logs arrive in. | Y | T | M6 |
| MOB-MEM-003 | O | WHERE semantic search is enabled on a class A phone, the system shall never stop a running chat model to compute a vector, and shall answer from keyword search when the vector is not available. | Y | T | M6 |

### 12.9 Gizlilik (MOB-PRV)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-PRV-001 | U | The only network requests shall be model downloads to the catalogue hosts (desktop NFR-SEC-001); this shall be verified by a test that fails on any other host. | Y | T | M3 |
| MOB-PRV-002 | U | The About screen and the Play listing shall link the same bilingual privacy policy. | Y | İ | M4 |
| MOB-PRV-003 | O | WHERE the user enables app lock, the system shall require device biometrics or PIN when the app returns from background. | D | T | v1.1 |
| MOB-PRV-004 | U | Assistant answers and AI-created items shall offer a Report action that opens a pre-filled e-mail draft to the developer and sends nothing automatically. | O | G | M3 |

### 12.10 Ana ekran widget'ı (MOB-WDG)
| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Aşama |
|---|---|---|---|---|---|
| MOB-WDG-001 | O | WHERE the user places the Today widget, the system shall show today's and overdue open tasks (as many as fit, at most 5, then a count of the rest) without starting the web view or a model. | Y | T | M6 |
| MOB-WDG-002 | E | WHEN the user taps a task's check on the widget, the system shall complete it without opening the app and keep the last completed task on the widget until the day changes, so a second tap reopens it; a widget with room for one task shall keep it only when no open task is left. | Y | T | M6 |
| MOB-WDG-003 | U | The widget shall be drawn again whenever PLA leaves the front, the foreground service ends, a reminder is shown or answered, the day changes, the device boots or the user taps refresh; it shall set no periodic wake-up. | Y | T | M6 |

---

## 13. Fonksiyonel olmayan gereksinimler

### 13.1 Referans ölçüm ortamı
Referans telefon (§2.3, §16 S1), uçak modu kapalı ama Wi-Fi bağlı, ekran parlaklığı %50, oda sıcaklığı, şarj %50–80. Referans vault: masaüstü SRS'teki 10 000 notluk set yerine **2 000 not** (telefon için gerçekçi; 10 000 ayrıca bir kez ölçülür). p95, 20 tekrar.

### 13.2 Performans ve kaynak (M0 ölçümüyle güncellendi, 2026-12-09)
| Kimlik | Gereksinim | Hedef |
|---|---|---|
| NFR-MOB-PERF-001 | Soğuk açılıştan düzenlenebilir bugünkü nota | ≤ 2,5 s |
| NFR-MOB-PERF-002 | Editörde tuş → ekran gecikmesi, arka planda iş varken | ≤ 32 ms (60 Hz'de 2 kare) |
| NFR-MOB-PERF-003 | Tam metin arama ilk sonuç (2 000 not) | ≤ 300 ms |
| NFR-MOB-PERF-004 | Model yokken uygulama özel belleği (WebView dahil), pencere açık ve boşta | ≤ 450 MB (masaüstü NFR-PERF-006'nın pencere açık sınırı; masaüstünde ölçülen 374 MB). M1 ölçümüyle gözden geçirilir |
| NFR-MOB-PERF-005 | Model süreci yerleşik bellek (RSS) | ≤ 3,0 GB (A sınıfı, ≥ 8 GB RAM). M0'da Q4_0 ile 2,5–2,9 GB ölçüldü; eski 2,2 GB sınırı repack'li Q4_0 ile karşılanamıyor (İK-20) |
| NFR-MOB-PERF-006 | 10 değişmiş bloklu not çıkarımı, model sıcak | MH2 |
| NFR-MOB-PERF-007 | AAB indirme boyutu (model hariç) | ≤ 100 MB |

### 13.3 Enerji ve ısı
"Tipik gün" senaryosu: 15 not düzenleme (toplam ~40 blok), 5 asistan sorusu, 6 hatırlatıcı, gece şarjda bakım.
| Kimlik | Gereksinim |
|---|---|
| NFR-MOB-PWR-001 | Tipik günde PLA'nın batarya payı (`batterystats`) ≤ %5 (MH3). |
| NFR-MOB-PWR-002 | 10 dakikalık sürekli çıkarımda termal durum SEVERE'e çıkmaz ve headroom 1,0'a ulaşmaz (MOB-BG-002 kuralı çalışırken). |
| NFR-MOB-PWR-003 | Uygulama arka plandayken ve kuyruk boşken PLA'nın CPU kullanımı sıfıra yakın: bekleyen alarm dışında uyanma kilidi (wakelock) tutulmaz. |

### 13.4 Güvenilirlik ve güvenlik
| Kimlik | Gereksinim |
|---|---|
| NFR-MOB-REL-001 | Kayıt sırasında 1 000 kez `kill -9` (uygulama süreci) ve 20 gerçek yeniden başlatmada (`adb reboot`) bozuk not ve bozuk `pla.db` sayısı 0. |
| NFR-MOB-REL-002 | Model olmadan (C sınıfı, indirilmemiş, kapalı) tüm yapay zekâ dışı özellikler çalışır (masaüstü NFR-REL-003). |
| NFR-MOB-REL-003 | Play Vitals: kullanıcı algılı çökme oranı < %1, ANR oranı < %0,47 (Play'in "kötü davranış" eşiklerinin altında). |
| NFR-MOB-SEC-001 | WebView yerel içerik dışında kaynak yüklemez; CSP masaüstündekiyle aynı. |
| NFR-MOB-SEC-002 | `android:allowBackup` yalnız vault dışı ayarlar için; `pla.db` bulut yedeğine kullanıcı açmadıkça girmez. |
| NFR-MOB-SYN-001 | Senkron özellik testlerinde (rastgele 10 000 işlem dizisi, 2–3 cihaz, gecikme ve çevrimdışı) iki cihazın son durumu aynı ve kayıp güncelleme 0. |
| NFR-MOB-SYN-002 | Bir cihazın günlük kaydı diğer cihazın diskine ulaştıktan sonra (senkron aracının teslim süresi PLA'nın kontrolünde değildir) o cihazdaki bekleyen alarm, uygulama öndeyse ≤ 1 dk, değilse sonraki iş/alarm tetiklenişinde iptal edilir. |

---

## 14. Google Play yayın gereksinimleri

Kaynak: araştırmacı agent raporu 1; her satır Google'ın resmi sayfasından (2026-11-23 itibarıyla).

| # | Şart | Değer / tarih | PLA için yapılacak |
|---|---|---|---|
| PLAY-1 | Hedef API | 31 Ağu 2026'dan beri yeni uygulama ve güncellemeler **API 36** hedeflemeli | Tauri 2.12 şablonu 37 hedefliyor; en az 36 |
| PLAY-2 | 16 KB sayfa boyutu | API 35+ hedefleyenler 64-bit cihazlarda desteklemeli; **1 Şub 2027**'den sonra desteklemeyen güncelleme yayımlanamaz | NDK r28+, AGP 8.5.1+; `libllama_server.so`, pdfium dahil tüm `.so`'lar `zipalign -c -P 16` ile CI'da kontrol |
| PLAY-3 | Paket boyutu | Base modül 500 MB; asset pack 1,5 GB; 200 MB üstünde mobil veride uyarı | Model APK'de değil (§7.4); AAB hedefi < 100 MB |
| PLAY-4 | Kapalı test (yeni kişisel hesap) | 13 Kas 2023 sonrası açılan kişisel hesaplarda üretimden önce **en az 12 testçi, 14 gün kesintisiz**; ardından anket; ayrıca Play Console uygulamasıyla bir Android cihaz doğrulaması | Testçi listesi M2'de hazırlanır (arkadaşlar, sınıf, Obsidian toplulukları). M2 AI'sız sürüm bu testi başlatır (§18) |
| PLAY-5 | Hesap | 25 USD tek seferlik; ön ödemeli kart kabul edilmez; kimlik doğrulaması | Ayberk açar; gerekirse kurumsal (organization) hesap değil kişisel hesap |
| PLAY-6 | Data safety formu | Herkes doldurur. **Yalnız cihazda işlenen ve cihazdan çıkmayan veri bildirilmez** | "Veri toplanmıyor / paylaşılmıyor" beyanı; model indirme yalnız dosya isteği, kişisel veri göndermez |
| PLAY-7 | Gizlilik politikası | Veri toplamayan uygulamalar da URL vermeli; sağlık beyanı uygulama içinde ve mağaza sayfasında link ister | GitHub Pages'te iki dilli gizlilik politikası; uygulama içi Hakkında ekranında link (masaüstü NFR-SEC-007 ile aynı metin) |
| PLAY-8 | Health apps declaration | Herkes için zorunlu (kapalı test dahil) | Kategoriler: Activity and Fitness (antrenman), Nutrition and Weight Management (kilo), Sleep Management (uyku). Health Connect kullanılmıyor (v1) |
| PLAY-9 | AI-Generated Content politikası | Merkezinde AI chatbot olan uygulamalar: uygulamadan çıkmadan rapor/işaretleme özelliği zorunlu. "Var olan özelliği AI ile iyileştiren verimlilik uygulamaları" kapsam dışı örnek | PLA bir not uygulaması, büyük olasılıkla kapsam dışı; yine de asistan yanıtlarına ve ✦ öğelere "Bildir" eylemi konur (yerel; geliştiriciye e-posta taslağı açar, otomatik gönderim yok) |
| PLAY-10 | Hesap silme | Yalnız uygulamada hesap oluşturuluyorsa | PLA'da hesap yok → uygulanmaz |
| PLAY-11 | İçerik derecelendirmesi (IARC anketi), hedef kitle, reklam beyanı | Standart | Reklam yok; 13+ hedef kitle önerisi |
| PLAY-12 | Android developer verification | 2026 sonunda 4 ülkede yürürlükte, **2027'de küresel**; Play'deki uygulamalar otomatik kaydolur | Play dağıtımı için ek iş yok. GitHub'dan APK da dağıtılacaksa 2027 küresel geçişinden önce paket adının Play Console / Android Developer Console'da kayıtlı ve imza anahtarının eşleşmiş olduğu kontrol edilir; ADB ile kurulum doğrulamadan muaf |
| PLAY-13 | İzin beyanları | Her FGS türü için açıklama + kullanıcıya etkisi + **video**; `MANAGE_EXTERNAL_STORAGE` için "All files access" beyanı (SAF'ın neden yetmediği); `USE_EXACT_ALARM` yalnız alarm/takvim uygulamalarına | `dataSync` ("Local processing: Other") beyanı + video; "document management" beyanı + video; `SCHEDULE_EXACT_ALARM` (beyan gerektirmez, kullanıcı verir); `USE_EXACT_ALARM` istenmez |
| PLAY-14 | Uygulama imzalama | Play App Signing zorunlu (AAB) | Yükleme anahtarı Ayberk'te, CI'da GitHub Secrets; kayıp anahtar sıfırlanabilir |

---

## 15. Test ve doğrulama stratejisi

| Katman | Ne | Nerede | Ne zaman |
|---|---|---|---|
| Rust çekirdek birim/entegrasyon | Mevcut `cargo test` paketi (değişmeden) | CI: Linux + Windows (bugünkü) | Her PR |
| Android çapraz derleme | `cargo build --target aarch64-linux-android` (pla-core + kabuk) ve `tauri android build` | CI: Linux runner + NDK | Her PR (M1'den itibaren) |
| Platform soyutlama | `SystemProbe`, `Notifier`, `Watcher`, model host trait'leri için sahte (mock) uygulamalarla testler | CI | Her PR |
| UI | Vitest (mevcut) + mobil kabuk bileşen testleri; mock backend (`lib/mock.ts`) | CI | Her PR |
| Android enstrümantasyon | Emülatörde açılış, not oluşturma, hatırlatıcı alarmı, paylaşım intent'i (smoke test) | CI: Android emülatör (x86_64 imaj; model kapalı) | Gece / sürüm öncesi |
| Yapay zekâ kalitesi | Mevcut değerlendirme setleri (`research/f1-model-eval`, `nl-eval`, `memory-eval`, `retrieval-eval`) **telefonda** çalıştırılır; masaüstü sonucuyla karşılaştırılır (MH1) | Referans telefon, adb ile | Model/motor değişikliğinde |
| Performans ve enerji | Soğuk açılış, editör gecikmesi, çıkarım süresi, tokens/s, RAM, sıcaklık (Thermal API), batarya (Android `batterystats` / Perfetto) | Referans telefon | Her aşama çıkışında |
| Play ön yayın raporu | Google'ın otomatik cihaz testleri (çökme, erişilebilirlik, güvenlik) | Play Console, iç test kanalı | Her yükleme |
| Senkron | İki sahte cihazla günlük birleştirme özellik testleri (property-based: rastgele işlem sıraları, gecikme, çevrimdışı) | CI | M5 |

**Kural:** Masaüstü davranışı mobil çalışması sırasında değişmez; Windows CI'ı (test + clippy + svelte-check) her PR'da yeşil kalmalı.

---

## 16. Riskler ve açık sorular

### 16.1 Riskler
| # | Risk | Olasılık | Etki | Önlem | Tetik / geri dönüş |
|---|---|---|---|---|---|
| R1 | Gemma 4 E2B telefonda çok yavaş ya da çok sıcak | Orta | Çok yüksek | M0 fizibilite deneyi ilk iş; Q4_0 repack, OpenCL (Adreno), daha küçük bağlam; C yolu (LiteRT-LM GPU) yedek | M0 çıkış ölçütü sağlanmazsa: (a) LiteRT-LM denenir, (b) olmazsa "telefon not + hatırlatıcı, çıkarım masaüstünde (M5 senkronuyla)" ürününe dönülür |
| R2 | CodeMirror + Android klavyesi (IME, Türkçe bileşim, klavye örtmesi) kullanılamaz | Orta | Yüksek | M0'da editör de denenir; tauri #7868/#13479 çözümleri; `visualViewport` ile düzen | Çözülmezse Kotlin/Compose kabuk (B) değerlendirilir |
| R3 | Alt süreç (llama-server) Android tarafından öldürülür (phantom process) | Düşük (FGS/job varken AOSP öldürmüyor) | Orta | Yalnız FGS ya da job içinde çalıştırma; ölüm algılanıp yeniden kuyruğa alma | B yoluna (süreç içi llama.cpp) erken geçiş |
| R4 | Kapalı test için 12 testçi × 14 gün bulunamaz | Orta | Yüksek (yayın kayar) | M2'de başlat; testçi listesini önceden hazırla | Yayın tarihi kayar; GitHub APK dağıtımı ara çözüm |
| R5 | `MANAGE_EXTERNAL_STORAGE` beyanı Play'de reddedilir | Orta (Obsidian, Logseq, Markor yayında; ret örneği bulunamadı) | Orta | Gerekçe + video; iki depolama modu baştan yapılır | Yalnız "uygulama deposu" ile yayın; senkron için SAF `VaultFs` ayrı iş |
| R10 | `dataSync` FGS beyanı reddedilir ya da Google `dataSync`'i ileride kaldırır (Google uzun aktarımlar için "user-initiated data transfer job" öneriyor) | Düşük–Orta | Orta | "Local processing: Other", yalnız kullanıcı başlattığı işler; iki kanallı tasarım FGS'siz de çalışır | `specialUse` ya da yalnız WorkManager (şarjda) |
| R11 | Q4_0'a geçiş doğruluğu düşürür ya da RSS'i artırır | Orta | Orta | M0'da üç kuantizasyon ölçülür | Q3_K_M ile CPU'da kal; LiteRT-LM GPU (C yolu) |
| R6 | Senkron (M5) beklenenden karmaşık, veri kaybı | Orta | Çok yüksek | M5'i v1 dışında tut; özellik tabanlı testler; önce tek yönlü (masaüstü → telefon salt okunur) ara adım | Senkron ertelenir; v1 tek cihazla yaşar |
| R7 | Masaüstü kodu mobil değişiklikleriyle bozulur | Düşük | Yüksek | Windows CI her PR'da; `cfg` sınırları; platform trait'leri önce masaüstünde uygulanıp testlenir | — |
| R8 | Kapsam şişmesi, tek kişi ve okul takvimi | Yüksek | Yüksek | v1 dar (§1.3), her aşamada çıkış ölçütü, v1.1 listesi | Aşamalar haftalık değil kilometre taşı bazında izlenir |
| R9 | Model indirme (2,5 GB) kullanıcıyı kaçırır | Orta | Orta | Önce yapay zekâsız değer (M2 sürümü), indirme isteğe bağlı ve Wi-Fi'de | AI pack ile Play'e devretmek (v1.1) |

### 16.2 Ayberk'e açık sorular (cevaplar planı değiştirir)
| # | Soru | Neden önemli | Varsayılan (cevap gelene kadar) |
|---|---|---|---|
| S1 | Telefonun hangisi (model, RAM, SoC)? | Referans cihaz; M0 ölçümleri ve cihaz sınıfları buna dayanır | A sınıfı (≥ 8 GB, Snapdragon 7/8 serisi) varsayıldı |
| S2 | Telefonu bilgisayarla **aynı vault'ta** mı kullanmak istiyorsun, yoksa telefon tek başına mı yeter? | Senkronun (M5) v1'e girip girmeyeceğini belirler | Önce tek başına (v1), senkron M5 |
| S3 | Notların telefonda nerede durmalı: yalnız PLA'nın içinde mi, yoksa Syncthing/Drive gibi bir araçla görünen bir klasörde mi? | §6 depolama kararı | İki mod da var; varsayılan "Cihaz deposu" (Obsidian gibi `Documents/` altında, Syncthing ile paylaşılabilir) |
| S4 | Google Play geliştirici hesabın var mı, yoksa açılacak mı (25 USD)? | Kapalı test sayacı hesap açılınca başlar | Açılacak; M2'de |
| S5 | 12 testçiyi kimlerden bulabilirsin? | R4 | — |
| S6 | Uygulama adı: "PLA" mağazada kalsın mı? (masaüstü SRS Ek D: kesin ad seçilmedi) | Paket adı (`dev.ayberkcerit.pla`) değişmez ama mağaza adı ve logo gerekir | Mağaza adı "PLA — Personal Life Assistant" (öneri) |
| S7 | Bu dönem haftada kaç saat ayırabilirsin? | Takvim | — |

### 16.3 Bu çalışmada bulunan, mobilden bağımsız masaüstü hatası
Linux'ta günlük bakım (yedek, özet, budama) hiç çalışmıyor: `system.rs`'deki Windows dışı `SystemProbe` `idle_seconds()` için hep 0 döndürüyor, zamanlayıcı ise bakım için ≥ 300 s boşta şartı arıyor (`scheduler.rs:187`). Aynı yerde `available_ram_mb()` `None` döndüğü için embedding modeli her soruda bırakılıyor. Bu hata mobil işten önce, ayrı bir PR ile düzeltilmeli; mobilde kullanılacak platform soyutlaması da aynı noktadan geçiyor.

---

## 17. İnisiyatif kararları

Ayberk uyurken alındı; **2026-12-02'de tamamı onaylandı.** Her satırda "onaylanmazsa ne değişir" yazıyor, böylece geri dönmenin maliyeti görünür.

| # | Karar | Gerekçe | Onaylanmazsa |
|---|---|---|---|
| İK-01 | Çerçeve: Tauri 2 Android (§4) | Mevcut ~44 bin satır korunur; iOS kapısı açık | Kotlin/Compose (B): UI baştan, ~2–3 ay ek iş; `pla-core` aynı kalır |
| İK-02 | Model motoru: `llama-server`'ı `libllama_server.so` olarak paketle, FGS/job içinde çalıştır (§7.2) | En az kod değişikliği, aynı grammar yolu, Play'de örneği var | Süreç içi `llama-cpp-2` (B) baştan: şablon + grammar + akış PLA'ya taşınır, M3 ~3–4 hafta uzar |
| İK-03 | Model ilk açılışta indirilir (Hugging Face, mevcut indirme kodu); AI pack v1.1 (§7.4) | Kod yeniden kullanımı; 2,54 GB tek AI pack'e sığmıyor | AI pack: model bölünür, Play'e bağımlı ikinci yol |
| İK-04 | Klasör adı `apps/desktop` değişmez; mobil hedef aynı Tauri uygulamasında (§5.3) | Geçmiş ve CI yolları bozulmaz | `apps/app`'e yeniden adlandırma ayrı PR |
| İK-05 | Depolama: Obsidian modeli, iki mod; varsayılan `MANAGE_EXTERNAL_STORAGE` ile cihaz deposu (§6) | `std::fs` çekirdeği değişmeden çalışır; Syncthing ile paylaşılabilir | Yalnız uygulama deposu: Play riski yok ama senkron için SAF `VaultFs` (büyük iş) gerekir |
| İK-06 | Arka plan: etkileşimli işler `dataSync` FGS, otomatik işler WorkManager (şarjda) (§8.2) | Android 15/16 kuralları ve Play beyanı | `specialUse` FGS: Play incelemesi daha belirsiz |
| İK-07 | Hatırlatıcı: `SCHEDULE_EXACT_ALARM` + kendi alarm plugin'i + başsız JNI; `USE_EXACT_ALARM` yok (§10.2) | Play reddi riski; uygulama kapalıyken Done/Snooze | Tauri notification plugin'i: Done/Snooze uygulamayı açar |
| İK-08 | minSdk 30, yalnız arm64-v8a (§2.3) | MANAGE izni ve termal API 30'da; 32-bit/x86 telefonlarda model zaten yok | minSdk 24–29: depolama için ayrı yol gerekir |
| İK-09 | v1 kapsamı daraltıldı: embedding, `recall`, PDF, graf, haftalık rapor v1.1; asistan M0 ölçümüne bağlı (§1.3) | Tek kişi, kapsam şişmesi (denetçi) | v1 ~1,5–2 kat uzar |
| İK-10 | Senkron: vault içi cihaz günlükleri (S3), M5'te; v1'de çok cihaz algılanınca uyarı (§9) | Sunucu yok, kullanıcının senkron aracıyla çalışır, DecSync/Actual ile kanıtlı desen | Senkron v1'e girerse v1 ~4–6 hafta uzar |
| İK-11 | M2a sonunda yapay zekâsız sürümle Play kapalı teste çık (§18) | 12 testçi × 14 gün beklemesi M3 ile paralel geçer | Kapalı test M3 sonuna kayar, yayın ≥ 2 hafta gecikir |
| İK-12 | Mobil NFR referans vault'u 2 000 not (§13.1) | Telefon için gerçekçi; 10 000 bir kez ölçülür | 10 000 ile hedefler gevşetilir |
| İK-13 | 6 GB cihazlarda yapay zekâ kapalı başlar (§2.3) | LMK ve kötü deneyim riski | 6 GB'ta açık: daha çok çökme/ısınma şikâyeti riski |
| İK-14 | Telefon kabuğu ayrı `MobileApp.svelte`, bileşenler ortak (§11.3) | Masaüstü düzenine dokunmadan | Tek duyarlı (responsive) kabuk: masaüstü regresyon riski |
| İK-15 | M0'da Q4_0 ölçülür; seçilirse masaüstü de aynı dosyaya geçebilir (§7.3). **Sonuç (2026-12-09): telefonda Q4_0, 6 iş parçacığı; masaüstü geçişi ayrı karar** | Q3_K ARM'de repack/OpenCL dışı | İki platformda iki model dosyası, iki kalite ölçümü |
| İK-16 | Asistan yanıtlarında ve ✦ öğelerde yerel "Bildir" eylemi (PLAY-9) | AI-Generated Content politikasına karşı ucuz güvence | Politika kapsamına girildiğine karar verilirse yayın engeli |
| İK-17 | Mağaza adı "PLA — Personal Life Assistant", paket `dev.ayberkcerit.pla` (masaüstüyle aynı) | Masaüstü kimliği; paket adı sonradan değişmez | Yeni ad seçilirse mağaza varlıkları baştan |
| İK-18 | Linux bakım hatası (§16.3) mobil işten önce ayrı PR ile düzeltilir (PR #32 açıldı, CI yeşil, birleşmedi) | Aynı platform soyutlaması mobilde kullanılacak | Hata mobile taşınır |
| İK-19 | Model işi yalnız FGS'de ya da uygulama öndeyken; WorkManager modelsiz işler için (§8.2) | M0: `setForeground`'suz WorkManager işi `/background`'da tek blok bile bitiremedi | Otomatik çıkarım gecikir (uygulama açılana kadar); FGS kotası (Android 15+ `dataSync` 6 sa/gün) tek sınır olur |
| İK-20 | Model RSS sınırı 2,2 → 3,0 GB (NFR-MOB-PERF-005) | Q4_0 repack ağırlıkları anonim bellekte; 2,5–2,9 GB ölçüldü | 6 GB cihazlar zaten B sınıfı; `--no-repack` (yavaş) ölçülmedi |

## 18. Yol haritası

İlke: **en riskli varsayım en önce doğrulanır.** Projenin tamamını belirleyen soru: "Gemma 4 E2B, grammar kısıtıyla, Ayberk'in telefonunda, **gerçek bir uygulamanın içinden, arka planda ve ekran kapalıyken** kabul edilebilir hızda ve sıcaklıkta çalışıyor mu?" `adb shell` ile `/data/local/tmp`'ta yapılan ölçüm bu soruyu yanıtlamaz (uygulama sandbox'ı, `nativeLibraryDir`'den exec, FGS, arka plan cpuset'i, phantom süreç denetimi farklı); bu yüzden M0 gerçek bir APK deneyi içerir. Her aşamanın **çıkış ölçütü** sağlanmadan sonrakine geçilmez.

Süreler haftada ~15 saat varsayımıyla tahmindir (§16 S7 ile güncellenir); denetçinin ikinci turdaki bağımsız tahminiyle uyumlu hale getirildi. Ayrıntılı uygulama planı: `docs/superpowers/plans/2026-11-23-pla-mobile-android.md`.

**Önkoşul:** S1 (referans telefon) cevaplanmış ve telefon USB hata ayıklamaya hazır.

| Aşama | Amaç | Teslim | Çıkış ölçütü (hepsi ölçülebilir) |
|---|---|---|---|
| **M0 — Fizibilite** (~3 hafta) | Model ve editörün telefonda, gerçek uygulama koşullarında çalıştığını kanıtla | `research/mobile-spike/`: (1) Android için derlenmiş `llama-server` + `llama-bench`; Q3_K_M / Q4_0 / Q4_K_M ölçümü; (2) çıkarım ayrık test setinin telefondaki sunucuya koşturulması; (3) **içinde `libllama_server.so` olan en küçük APK**: `dataSync` FGS altında ekran kapalıyken 10 dk çıkarım, aynı iş WorkManager'da (şarjda) tekrar; (4) Tauri Android + CodeMirror editör denemesi | (a) Geçerli JSON %100 ve MH1 doğruluk ölçütü; (b) 10 bloklu not, **FGS'de ekran kapalıyken**, p95 ≤ 95 s (MH2); (c) model süreci tepe RSS ≤ 2,2 GB (NFR-MOB-PERF-005); (d) 10 dk sürekli işte termal durum < SEVERE (NFR-MOB-PWR-002); (e) FGS ve WorkManager işinde alt süreç öldürülmedi; (f) MOB-UI-002 / -003 Gboard ve Samsung Keyboard kontrol listesinden geçti. **Başarısızsa:** R1/R2 geri dönüşleri. **Sonuç (2026-12-09, S25 FE, Q4_0):** (a) geçti (%93,5, p = 0,30); (b) 95,9 s, sınırda (yalnız 7 not; M3'te 20 tekrarla yeniden ölçülür); (c) 2,5–2,6 GB, aştı → İK-20; (d) geçti (en çok MODERATE); (e) öldürülmedi, ama WorkManager işi `/background`'da hiç ilerlemedi → İK-19; (f) Samsung Klavye ile geçti (Ayberk, "sıkıntı yok"; IME inset düzeltmesiyle), Gboard denenmedi. Ayberk kararı: (a) Q4_0 ile devam |
| **M1 — Çekirdek Android'de** (~2–3 hafta) | `pla-core` ve Tauri kabuğu Android için derlenir; platform kodu trait'lerin arkasında; masaüstü 0.2 çıkar | Linux bakım düzeltmesi; `platform/` modülü; `cfg(desktop)`; kuyruk kirası (migrasyon 011); deterministik rutin kimliği (MOB-SYN-006); masaüstüne cihaz kalp atışı ve cihaz adlı yedek (§9.4-7); model süreci başlatma/temizleme (MOB-MDL-007/008); Android CI | Linux + Windows CI yeşil; Android AAB CI'da üretiliyor ve 16 KB kontrolünden geçiyor; telefonda kabuk açılıyor, model süreci başlayıp temizleniyor; masaüstü 0.2 yayımlandı |
| **M2a — Mobil kabuk ve depolama** (~5 hafta) | Yapay zekâsız not uygulaması telefonda | Tek oturum modeli (§5.2); iki depolama modu + izin akışları (§6); `MobileApp.svelte` (§11); editör IME düzeltmesi; paylaşım intent'i; çok cihaz uyarısı | §12'deki M2 PLT/VLT/UI/CAP gereksinimleri testlerle geçiyor; **Play iç test → kapalı test başlar** (12 testçi × 14 gün sayacı, `MANAGE_EXTERNAL_STORAGE` beyanı ile) |
| **M2b — Hatırlatıcılar ve başsız kapılar** (~4 hafta) | Uygulama kapalıyken hatırlatıcılar | JNI kapıları; `pla-android-alarms`; boot / saat dilimi / güncelleme; çift bildirim testi | MOB-NTF-001…007, MOB-PLT-007…010 testleri; "UI + alarm + worker aynı anda" testinde çift öğe/bildirim 0 |
| **M3 — Cihaz üstü yapay zekâ** (~4 hafta) | Çıkarım (ve koşullu olarak asistan) telefonda | Cihaz sınıfı ve model indirme; `pla-android-runtime` (FGS + WorkManager, termal/batarya); ✦ öğeler; "Bildir" eylemi; **embedding yok** (v1.1) | MH1, MH2, MH3; NFR-MOB-PWR-*; **asistanın v1'e girip girmediği kararı** (ölçülen ilk yanıt süresine göre) |
| **Tampon — Play beyanları** (~1–2 hafta) | `dataSync` FGS beyanı + video ilk kez M3 derlemesiyle gider; ret/düzeltme payı | — | Beyanlar onaylandı |
| **M4 — Play yayını** (~2 hafta + inceleme) | Üretim kanalı | Mağaza sayfası, içerik derecelendirmesi, kapalı test anketi, imzalı AAB | Uygulama üretimde yayında (MH4) |
| **M5 — Senkron** (~6–8 hafta) | Masaüstü ↔ telefon aynı vault | Cihaz günlükleri (§9.3), §9.4 kuralları (blok imzası, ilk katılım, önyükleme sırası, trigger tabanlı outbox, çakışma tablosu), masaüstüne de ekleme | NFR-MOB-SYN-001/002; iki cihazla 1 hafta gerçek kullanımda çift görev / kayıp güncelleme 0 |
| M6 — Sonrası (aday) | v1.1: embedding / hafıza, PDF, graf, widget, AI pack; sonra tablet, Wear OS, iOS değerlendirmesi | — | — |

**Toplam:** v1 (M0–M4) **~20–22 hafta** (haftada 15 saatle yaklaşık 5 ay) + Play inceleme süreleri; M5 ile ~27–30 hafta. İlk taslaktaki "15 hafta" denetimde düşük bulundu (özellikle M2 ve M5). Paralel iş: Play hesabı ve testçi listesi M1'de hazırlanır, gizlilik politikası M2a'da yazılır.

**Dur / vazgeç noktaları:** M0 sonu (R1, R2: model ya da editör), M2a sonu (R5: depolama beyanı), tampon sonu (R10: FGS beyanı), M3 sonu (MH1–MH3).

M2a bilerek yapay zekâsız bir sürümle Play'e çıkar: yeni hesaplar için istenen kapalı test süresi takvimdeki en uzun bekleme ve M2b–M3 geliştirmesiyle paralel geçer.

---

## Ek A — Masaüstü SRS v1.4 gereksinimlerinin mobilde durumu

"Masaüstü gereksinimleri değiştirilmedikçe geçerlidir" kuralı tek başına 242 gereksinimi körlemesine devralır; bu tablo alan bazında durumu verir. Satır bazında ayrıntılı eşleme M2a başında `docs/srs/build/content/` içine mobil sütunu olarak eklenir (iş kalemi).

| Alan (masaüstü kimlikleri) | Mobil v1 durumu | Not |
|---|---|---|
| Vault (FR-VLT) | **Geçerli, değişiklikle** | FR-VLT-020 tek örnek kilidi uygulanmaz; vault konumu §6; dosya izleyici yerine öne gelince tarama (MOB-VLT-003) |
| Editör (FR-EDT) | **Geçerli, değişiklikle** | Klavye kısayolları dokunmatik araç şeridine (§11.2); graf görünümü v1.1 |
| Çıkarım (FR-EXT) | **Geçerli** | Tetikler aynı (not kapanınca, 45 s); arka plan kanalları §8 |
| Görev ve hatırlatıcı (FR-TSK) | **Geçerli, değişiklikle** | "Windows bildirimi" → Android bildirimi (MOB-NTF); toast eylemleri → bildirim eylemleri |
| Ölçümler (FR-MET) | **Geçerli** | Grafikler dar ekrana uyarlanır |
| Soru-cevap (FR-QA) | **Koşullu** | M3 kararına bağlı; embedding'siz (yalnız FTS) |
| Hafıza (FR-MEM) | **v1.1** | |
| Model yönetimi (FR-MDL) | **Değişti** | Yerel model taraması (Ollama vb.) uygulanmaz; indirme MOB-MDL; sunucu bayrakları M0 ölçümüyle |
| Zamanlanmış işler ve tepsi (FR-SCH) | **Büyük ölçüde değişti** | Tepsi (FR-SCH-001/002) uygulanmaz; haftalık rapor (FR-SCH-007) telefonda v1'de yok; fare/klavye boşta tespiti (FR-SCH-013) → WorkManager kısıtları |
| Ayarlar (FR-SET) | **Geçerli, değişiklikle** | Otomatik başlatma (FR-SET-016) uygulanmaz; yeni: depolama modu, yalnız şarjda çalış |
| Yedek ve dışa aktarma (FR-BKP) | **Geçerli, değişiklikle** | Yedek adı cihaz kimliği içerir (§9.5); dışa aktarma SAF ile dosya kaydı |
| Günlük (FR-LOG) | **Geçerli** | Log dosyası uygulama dizininde; paylaşım SAF ile |
| Güvenlik (FR-SEC / NFR-SEC) | **Geçerli** | NFR-SEC-010 (kaldırıcı) → Android'de uygulama silinince uygulama verisi silinir, vault (cihaz deposu modunda) kalır |
| Performans (NFR-PERF) | **Değişti** | Yerine NFR-MOB-PERF (§13.2), referans 2 000 not |
| Güvenilirlik, kullanılabilirlik, AI kalitesi (NFR-REL / USA / AIQ) | **Geçerli** | NFR-USA-003 "klavyeyle tam kullanım" → dokunmatik + TalkBack erişilebilirliği |
| Taşınabilirlik (NFR-POR) | **Değişti** | Android 11+ arm64-v8a eklenir |
