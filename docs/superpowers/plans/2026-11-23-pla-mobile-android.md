# PLA Mobil (Android) Uygulama Planı

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** PLA'yı Android telefonda çalışır hale getirip Google Play'de yayımlamak; bu plan M0 (fizibilite) ve M1'i (çekirdek Android'de) adım adım, M2–M5'i kilometre taşı düzeyinde tanımlar.

**Architecture:** Aynı Tauri 2 uygulaması (`apps/desktop`) masaüstü ve Android hedeflerini birlikte taşır; `pla-core` değişmez. Model `llama-server`'ın Android derlemesi (`libllama_server.so`) foreground service içinde ya da uygulama öndeyken alt süreç olarak çalışır; WorkManager yalnız modelsiz işleri yapar (İK-19). Arayüz kapalıyken Kotlin bileşenleri Rust'a JNI başsız giriş noktasıyla girer.

**Tech Stack:** Rust (stable, MSRV ≥ 1.90 Tauri 2.12 için), Tauri 2.12, Svelte 5, CodeMirror 6, Android SDK (compileSdk/targetSdk 36–37, minSdk 30), NDK r28+, Kotlin 2, Gradle 9, llama.cpp b11280, cargo-ndk.

**Spec:** `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` (v0.2+). Bu plan o belgedeki kararları uygular; ikisi birlikte okunur.

## Global Constraints

- Masaüstü davranışı değişmez: her PR'da mevcut `test.yml` (Linux + Windows `cargo test`, clippy, svelte-check, vitest) yeşil kalır.
- Commit mesajları İngilizce, Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`, `ci:`).
- Android: `minSdk 30`, `targetSdk ≥ 36`, yalnız `arm64-v8a` (+ emülatör testleri için `x86_64` yalnız CI'da, model kapalı).
- Tüm `.so` dosyaları 16 KB hizalı (`zipalign -c -P 16 -v 4 <apk>` başarılı; ELF `LOAD` segment hizası `0x4000`).
- Ağ yalnız model indirme için (masaüstü NFR-SEC-001); model sunucusu yalnız `127.0.0.1`, rastgele port, ≥ 256 bit API anahtarı.
- `pla.db` / `cache.db` / modeller uygulamaya özel dahili depolamada; vault'a asla konmaz.
- Paket adı `dev.ayberkcerit.pla` (masaüstü `identifier` ile aynı).
- Gerçek Obsidian vault'u (`~/Documents/Obsidian Vault`) hiçbir testte ya da deneyde kullanılmaz; deneyler `research/` altındaki sentetik vault'larla yapılır.

## Review Focus

1. **Arayüz ve arka plan işi aynı anda `pla.db`'ye yazar** (kullanıcı görevi tamamlarken FGS çıkarım yazıyor ya da WorkManager bakımı çalışıyor): kilitlenme hatası kullanıcıya görünmemeli, iki yazma da kalmalı. `busy_timeout` 5 s zaten var (`db.rs:90`); test: Task 1.4'te iki worker'ın kuyruğu paylaşması, M2'de başsız giriş + arayüz eşzamanlı yazma enstrümantasyon testi.
2. **Süreç çıkarımın ortasında öldürülür** (`am kill`, düşük bellek): kuyruk kaldığı yerden devam etmeli, aynı blok için ikinci öğe oluşmamalı. Test: M2'de MOB-PLT-004 enstrümantasyon testi; M1'de kuyruk sahiplenme birim testi (Task 1.4); kira süresi dolup iş devralındığında aynı bloğun iki kez çıkarılması **açık bir risk** (`needs_extraction` commit'ten sonra hesaplanıyor, model çağrısı kilit dışında, `pipeline/mod.rs:183-200`); test bunu sınar, gerekirse öğe yazımına `(block_id, item_signature)` üzerinde `INSERT OR IGNORE` koruması eklenir.
3. **Tüm dosyalara erişim izni geri alınır** (kullanıcı ayarlardan kapatır): uygulama çökmemeli, MOB-VLT-007 ekranı gelmeli. Test: M2.
4. **Telefonun saat dilimi değişir / cihaz yeniden başlar**: bekleyen alarmlar yeniden kurulmalı, kaçanlar tek listede toplanmalı. Test: M2 (MOB-NTF-003, -006).
5. **Model süreci yetim kalır** (uygulama çöktü, `llama-server` yaşıyor): sonraki açılışta temizlenmeli, port/anahtar sızmamalı. Test: Task 1.6'da `PR_SET_PDEATHSIG` + PID dosyası temizliği.

---

## M0 — Fizibilite deneyi (~3 hafta)

Önkoşul: referans telefon belli (spec §16 S1).

Amaç: Spec §18 M0 çıkış ölçütlerini ölçmek. Ürün kodu yazılmaz; her şey `research/mobile-spike/` altında. Sonuçlar spec §2.3, §7.3, §13.2 ve §18'e işlenir.

### Task 0.1: Android araç zinciri

**Files:**
- Create: `research/mobile-spike/README.md` (kurulum adımları, sürümler, telefon modeli)

- [ ] **Step 1:** Android Studio (ya da yalnız command-line tools) + SDK Platform 36, Build-Tools 36, NDK r28 (ya da daha yeni r28+) kur; `ANDROID_HOME`, `NDK_HOME` ayarla.
- [ ] **Step 2:** `rustup target add aarch64-linux-android x86_64-linux-android` ve `cargo install cargo-ndk`.
- [ ] **Step 3:** Telefonda geliştirici seçenekleri + USB hata ayıklama; doğrulama: `adb devices` telefonu `device` olarak listeler; `adb shell getprop ro.product.model`, `adb shell cat /proc/meminfo | head -1`, `adb shell cat /proc/cpuinfo | grep -m1 Features` çıktısını README'ye yaz (S1 cevabı: model, RAM, `asimddp`/`i8mm` var mı).
- [ ] **Step 4:** Commit: `chore(spike): document the Android toolchain and reference phone`

### Task 0.2: llama.cpp'nin Android derlemesi

**Files:**
- Create: `research/mobile-spike/build-llama-android.sh`

- [ ] **Step 1:** Betik: llama.cpp `b11280` etiketini sığ klonla (`research/mobile-spike/.cache/`, gitignore'a ekle), `cmake -DCMAKE_TOOLCHAIN_FILE=$NDK_HOME/build/cmake/android.toolchain.cmake -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-30 -DGGML_CPU_KLEIDIAI=ON -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DGGML_LLAMAFILE=OFF -DLLAMA_OPENSSL=OFF -DLLAMA_CURL=OFF -DBUILD_SHARED_LIBS=OFF`, hedefler `llama-server llama-bench`. Çıktı `research/mobile-spike/out/cpu/`.
- [ ] **Step 2:** Doğrulama: `$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf -l out/cpu/llama-server | grep LOAD` → tüm `Align` değerleri `0x4000`.
- [ ] **Step 3:** (İsteğe bağlı, telefon Adreno GPU'luysa) OpenCL varyantı: Khronos `OpenCL-Headers` + `OpenCL-ICD-Loader` NDK ile; `-DGGML_OPENCL=ON`; çıktı `out/opencl/`.
- [ ] **Step 4:** Commit: `chore(spike): build llama-server and llama-bench for Android arm64`

### Task 0.3: Hız ve bellek ölçümü (`llama-bench`)

**Files:**
- Create: `research/mobile-spike/bench.sh`, `research/mobile-spike/results/bench-<telefon>.csv`

- [ ] **Step 1:** Modelleri `/data/local/tmp/pla/` altına `adb push` et: `gemma-4-E2B-it-Q3_K_M.gguf` (masaüstündeki), `gemma-4-E2B_q4_0-it.gguf` (F1'de kullanılan), Q4_K_M (Hugging Face `ggml-org`/`unsloth`, SHA-256'yı kaydet).
- [ ] **Step 2:** Her model ve `-t 2,4,6` için: `llama-bench -m <model> -p 512,1024 -n 128 -fa 1 -ctk q8_0 -ctv q8_0 -o csv` (masaüstündeki KV ayarlarıyla). Aynı anda `adb shell dumpsys meminfo` yerine `adb shell cat /proc/<pid>/status | grep VmRSS` ile tepe RSS örnekle (betik 1 s aralıkla).
- [ ] **Step 3:** Beklenen çıktı: CSV'de her (model, t, pp/tg) için tk/s ve tepe RSS; README'de kısa tablo.
- [ ] **Step 4:** Commit: `docs(spike): record on-device llama.cpp speed and memory`

### Task 0.4: Çıkarım kalitesi telefonda

**Files:**
- Modify: `research/f1-model-eval/run_eval.py` (sunucuyu başlatmadan var olan bir adrese bağlanan `REMOTE` ortam değişkeni)
- Create: `research/mobile-spike/run-remote-eval.sh`

- [ ] **Step 1:** `run_eval.py`: `REMOTE` tanımlıysa (`http://127.0.0.1:8765`) sunucuyu başlatma/durdurma adımlarını atla, `/health` beklemesini koru, RAM ölçümünü `psutil` yerine "uzak" diye işaretle. Masaüstü kullanımı (REMOTE yok) bayt bayt aynı kalır.
- [ ] **Step 2:** Betik: telefonda `llama-server` masaüstüyle aynı bayraklarla (`-c 2048 -fa on -ctk q8_0 -ctv q8_0 -np 1 --reasoning off --host 127.0.0.1 --port 8765`) başlat (`adb shell` arka planda), `adb forward tcp:8765 tcp:8765`, ardından `REMOTE=http://127.0.0.1:8765 DATA=<ayrık test seti> python run_eval.py gemma4-e2b-q3km` (ve q4_0).
- [ ] **Step 3:** Beklenen: `results/summary.json` içinde geçerli JSON oranı 1.0; aynı örneklerde masaüstü sonucuyla eşleştirilmiş McNemar testi p ≥ 0,05 ve her dilde alan doğruluğu ≥ %85 (spec MH1; betik hesaplar). p95 süre kaydedilir.
- [ ] **Step 4:** Commit: `feat(eval): run the extraction eval against a remote llama-server`

### Task 0.5: Termal ve sürekli yük

**Files:**
- Create: `research/mobile-spike/thermal.sh`, `research/mobile-spike/results/thermal-<telefon>.csv`

- [ ] **Step 1:** 10 dakika boyunca ayrık test setini döngüyle çalıştır; her 15 s'de `adb shell dumpsys thermalservice` (durum + sıcaklıklar) ve `adb shell dumpsys battery | grep temperature` kaydet; her istek için süreyi yaz.
- [ ] **Step 2:** Beklenen: CSV; README'de "kaçıncı dakikada MODERATE'e çıktı", "tk/s düşüşü %" satırları. MODERATE ≤ 5 dk'da geliyorsa spec MOB-BG-003 (10 dk oturum) gözden geçirilir.
- [ ] **Step 3:** Commit: `docs(spike): record thermal behaviour under sustained extraction`

### Task 0.6: Gerçek uygulama koşullarında model (APK + FGS + WorkManager)

`adb shell` ölçümü uygulama sandbox'ını, `nativeLibraryDir`'den exec'i, FGS'yi, ekran kapalı durumu ve arka plan cpuset'ini göstermez (denetçi bulgusu). Bu task spec §18 M0 ölçütlerinden (b), (c), (e)'yi ölçer.

**Files:**
- Create: `research/mobile-spike/fgs-app/` (en küçük Kotlin Android uygulaması; Compose yok, tek Activity)
- Create: `research/mobile-spike/fgs-app/app/src/main/jniLibs/arm64-v8a/libllama_server.so` (Task 0.2 çıktısı; gitignore'da, betik kopyalar)

- [ ] **Step 1:** Manifest: `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`; `<service android:foregroundServiceType="dataSync">`; Gradle `packaging.jniLibs.useLegacyPackaging = true`, `minSdk 30`, `targetSdk 36`.
- [ ] **Step 2:** Servis: `ProcessBuilder(applicationInfo.nativeLibraryDir + "/libllama_server.so", "-m", <model yolu: uygulama files dizini>, … masaüstü bayrakları …)` ile sunucuyu başlat; 10 dk boyunca ayrık test setinden (assets'e kopyalanmış JSONL) blokları sırayla `/v1/chat/completions`'a gönder; her yanıt için süre, `/proc/<pid>/status` VmRSS, `getThermalHeadroom(10)`, `getCurrentThermalStatus()` ve `/proc/<pid>/cpuset`'i CSV'ye yaz.
- [ ] **Step 3:** Aynı döngüyü `CoroutineWorker` içinde (`setRequiresCharging(true)`, `setForeground` yok) 8 dk'lık dilimlerle çalıştır.
- [ ] **Step 4:** Koşular: (i) uygulama önde, (ii) FGS + ekran kapalı, (iii) WorkManager + şarjda + ekran kapalı. Beklenen: üç CSV; alt süreç hiçbir koşuda öldürülmedi (`adb logcat | grep -i "phantom\|excessive cpu"` boş); p95 10-blok süresi ve tepe RSS spec ölçütleriyle karşılaştırıldı.
- [ ] **Step 5:** Commit: `chore(spike): measure llama-server inside an app under FGS and WorkManager`

### Task 0.7: Editör denemesi (Tauri Android + CodeMirror)

**Files:**
- Create: `research/mobile-spike/editor-app/` (`npm create tauri-app` Svelte-TS şablonu, `tauri android init`)
- Create: `research/mobile-spike/editor-app/src/App.svelte` (`apps/desktop/src/lib/Editor.svelte`'deki CodeMirror eklentileri kopyalanır, Tauri komutu yok)

- [ ] **Step 1:** `npm run tauri android dev` ile telefonda aç.
- [ ] **Step 2:** `MainActivity.kt`'ye IME inset düzeltmesi: `WindowCompat.enableEdgeToEdge(window)` + `ViewCompat.setOnApplyWindowInsetsListener` ile `WindowInsetsCompat.Type.ime()` alt boşluğunu kök görünüme padding olarak uygula (tauri #7868/#13479 geçici çözümü).
- [ ] **Step 3:** Elle kontrol listesi (README'ye ✓/✗ ile): Gboard ve (varsa) Samsung Keyboard'da Türkçe metin + otomatik düzeltme + `ı İ ğ ş ç ö ü`; uzun notta imleç klavyenin üstünde kalıyor mu; seçim tutamaçları; geri al; `[[` otomatik tamamlama; kaydırma sıçraması (codemirror #1663).
- [ ] **Step 4:** Beklenen: README'de kontrol listesi + ekran görüntüleri. Engelleyici sorun varsa spec R2 tetiklenir.
- [ ] **Step 5:** Commit: `chore(spike): try CodeMirror in a Tauri Android web view`

### Task 0.8: M0 raporu ve karar

**Files:**
- Create: `research/mobile-spike/RESULTS.md`
- Modify: `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` (§2.3 eşikleri, §7.3 kuantizasyon kararı, §13.2 değerler, §18 M0 satırı "tamam/başarısız")

- [ ] **Step 1:** RESULTS.md: telefon, model × iş parçacığı tablosu, kalite (McNemar + dil bazında ≥ %85), APK/FGS/WorkManager koşuları, termal, editör kontrol listesi; spec §18 M0 ölçütleri (a)–(f) için geçti/kaldı; **karar**: (a) devam (hangi kuantizasyon, kaç iş parçacığı), (b) C yolu (LiteRT-LM) denemesi, (c) "telefon yapay zekâsız" ürünü.
- [ ] **Step 2:** Spec'teki geçici değerleri ölçülenlerle değiştir; İK-15'i karara bağla.
- [ ] **Step 3:** Commit: `docs(spike): M0 results and go/no-go decision`

---

## M1 — Çekirdek Android'de (~2–3 hafta)

Ön koşul: M0 kararı "devam".

### Task 1.1: Linux bakım hatası (spec §16.3, İK-18)

**Files:**
- Modify: `apps/desktop/src-tauri/src/system.rs`
- Test: aynı dosyadaki `mod tests`

**Interfaces:**
- Produces: `pub fn parse_meminfo_available_mb(meminfo: &str) -> Option<u64>`, `pub fn parse_power_supply_online(entries: &[(String, String)]) -> bool` (Linux probe'un saf, test edilebilir parçaları)

- [ ] **Step 1: Failing tests**
```rust
#[test]
fn meminfo_available_is_read_in_mib() {
    let m = "MemTotal:       16000000 kB\nMemFree:  100 kB\nMemAvailable:    4194304 kB\n";
    assert_eq!(parse_meminfo_available_mb(m), Some(4096));
}
#[test]
fn any_online_mains_supply_means_ac_power() {
    let e = vec![("BAT0/type".into(), "Battery".into()), ("AC/type".into(), "Mains".into()), ("AC/online".into(), "1".into())];
    assert!(parse_power_supply_online(&e));
}
#[test]
fn no_supply_information_counts_as_ac_power() {
    assert!(parse_power_supply_online(&[])); // desktop PC without /sys/class/power_supply
}
```
- [ ] **Step 2:** `cargo test -p pla-desktop system::` → FAIL (fonksiyonlar yok).
- [ ] **Step 3:** Uygula. Linux `SystemProbe`: `on_ac_power` `/sys/class/power_supply/*/{type,online}`; `available_ram_mb` `/proc/meminfo`; `idle_seconds`: kullanıcı girdisi Linux'ta taşınabilir biçimde okunamadığı için **PLA penceresinin son etkileşiminden geçen süre** (arayüzün gönderdiği `user_active` olayı; masaüstü Windows'ta değişmez). Bu davranış değişikliğini fonksiyonun doc yorumunda belirt.
- [ ] **Step 4:** `cargo test -p pla-desktop` → PASS; Windows CI yeşil.
- [ ] **Step 5:** Commit: `fix(desktop): run daily maintenance and memory checks on Linux`

### Task 1.2: Platform modülü (davranış değişikliği yok)

**Files:**
- Create: `apps/desktop/src-tauri/src/platform/mod.rs`, `platform/desktop.rs`
- Modify: `system.rs`, `notify.rs`, `watcher.rs`, `scheduler.rs`, `lib.rs` (yalnız yol değişiklikleri)

**Interfaces:**
- Produces: `platform::SystemProbe` (mevcut trait taşınır), `platform::Notifier` (mevcut `scheduler::Notifier` taşınır), `platform::start_watcher(root, tx) -> Option<WatcherHandle>`, `platform::current() -> Box<dyn SystemProbe>`

- [ ] **Step 1:** Mevcut testleri çalıştır, sayıyı kaydet (`cargo test -p pla-desktop 2>&1 | grep "test result"`).
- [ ] **Step 2:** Trait'leri ve masaüstü uygulamalarını `platform/` altına taşı; çağıranlar yeni yolları kullanır.
- [ ] **Step 3:** Aynı komut → aynı test sayısı, hepsi PASS; `cargo clippy --all-targets -- -D warnings` temiz.
- [ ] **Step 4:** Commit: `refactor(desktop): gather platform-specific code under platform/`

### Task 1.3: Masaüstüne özgü kodun derleme zamanında ayrılması

**Files:**
- Modify: `apps/desktop/src-tauri/Cargo.toml` (`tauri-plugin-autostart`, `tauri-plugin-single-instance`, `tray-icon` özelliği `[target.'cfg(not(any(target_os = "android", target_os = "ios")))'.dependencies]` altına)
- Modify: `lib.rs`, `tray.rs`, `settings_screen.rs`, `model_paths.rs` (`#[cfg(desktop)]`)
- Modify: `crates/pla-core/Cargo.toml` (`pdf` özelliği, varsayılan açık; Android derlemesi `--no-default-features --features …` ile pdfium'suz — PDF v1.1)

- [ ] **Step 1:** `cargo ndk -t arm64-v8a check -p pla-core --no-default-features` → hataları listele.
- [ ] **Step 2:** `pdf` modülünü ve `pdfium-render` bağımlılığını `pdf` özelliğinin arkasına al; masaüstü varsayılanı değişmez.
- [ ] **Step 3:** `cargo ndk -t arm64-v8a check -p pla-core --no-default-features` → PASS; `cargo test -p pla-core` (masaüstü, varsayılan özellikler) → PASS.
- [ ] **Step 4:** `cargo ndk -t arm64-v8a check -p pla-desktop` → PASS (desktop plugin'leri yok).
- [ ] **Step 5:** Commit: `build: compile pla-core and the app shell for Android`

### Task 1.4: Kuyruk kirası (lease)

Bugün: `db.rs:90-91` zaten `busy_timeout` 5 s ve WAL açıyor (testi `db.rs:290`). Kuyruk **not bazında** (`extraction_queue.note_path` birincil anahtar, `generation` sayacı; `002_blocks_queue.sql`) ve tek worker thread'i varsayıyor. Android'de arayüz, alarm alıcısı ve WorkManager aynı süreçte çalışır ve spec §5.2'ye göre tek oturumu paylaşır; bu yüzden çift işlemeyi asıl önleyen tek oturum kuralıdır (M2b). Kira, süreç çıkarımın ortasında öldüğünde yarıda kalan işin kime ait olduğunu bilmek ve süresi geçince devralmak içindir.

**Files:**
- Create: `crates/pla-core/migrations/pla/011_queue_claim.sql` (`ALTER TABLE extraction_queue ADD COLUMN lease_owner TEXT; ADD COLUMN lease_until TEXT; ADD COLUMN channel TEXT NOT NULL DEFAULT 'auto';`)
- Modify: kuyruğu okuyan fonksiyon (`crates/pla-core/src/pipeline/` içinde, `extraction_queue`'dan sıradaki notu seçen yer)
- Test: `crates/pla-core/tests/concurrent_writers.rs`

**Interfaces:**
- Produces: `pub fn claim_next(conn: &Connection, owner: &str, stale_after: chrono::Duration, now: DateTime<FixedOffset>) -> rusqlite::Result<Option<String /* note_path */>>`, `pub fn release_claims(conn: &Connection, owner: &str) -> rusqlite::Result<usize>`

- [ ] **Step 1: Failing tests**
```rust
#[test]
fn two_owners_never_claim_the_same_note() { /* 100 not kuyrukta; iki bağlantı iki thread'de claim_next döngüsü; toplanan note_path kümeleri ayrık, birleşimi 100 */ }
#[test]
fn a_claim_older_than_stale_after_can_be_taken_over() { /* A sahiplenir; now + stale_after + 1 s ile B aynı notu alır */ }
#[test]
fn an_edit_during_processing_keeps_the_note_queued() { /* A sahiplenir, enqueue generation'ı artırır, A tamamlar → not kuyrukta kalır (bugünkü generation kuralı sahiplenmeyle bozulmaz) */ }
```
- [ ] **Step 2:** `cargo test -p pla-core --test concurrent_writers` → FAIL.
- [ ] **Step 3:** Uygula: kira tek `UPDATE … SET lease_owner = ?, lease_until = ? WHERE lease_owner IS NULL OR lease_until < ? RETURNING note_path` ile (SQLite 3.35+, bundled sürüm yeterli). Masaüstü worker'ı `owner = "desktop"`, açılışta `release_claims` çağırır; davranışı değişmez.
- [ ] **Step 4:** Tüm `pla-core` testleri → PASS.
- [ ] **Step 5:** Commit: `feat(core): let two workers share the extraction queue safely`

### Task 1.5: Android projesi ve paketleme

**Files:**
- Create: `apps/desktop/src-tauri/gen/android/` (`npm run tauri android init`; commit edilir)
- Modify: `apps/desktop/src-tauri/tauri.conf.json` (`bundle.android.minSdkVersion: 30`)
- Modify: `apps/desktop/src-tauri/gen/android/app/build.gradle.kts` (`packaging.jniLibs.useLegacyPackaging = true`, `ndk.abiFilters += "arm64-v8a"`)
- Create: `apps/desktop/scripts/fetch-llama-android.mjs` (M0 betiğinin çıktısını `gen/android/app/src/main/jniLibs/arm64-v8a/libllama_server.so` olarak koyar; masaüstündeki `fetch-llama` ile aynı sürüm sabiti)

- [ ] **Step 1:** `npm run tauri android build -- --target aarch64 --debug` → APK üretilir.
- [ ] **Step 2:** `zipalign -c -P 16 -v 4 <apk>` → "Verification successful".
- [ ] **Step 3:** `adb install` → uygulama açılıyor (beyaz ekran olsa bile çökmüyor; `adb logcat` hatasız).
- [ ] **Step 4:** Commit: `build(android): add the Android project and package llama-server`

### Task 1.6: Model host'unun Android'de başlatılması

**Files:**
- Modify: `crates/pla-core/src/llm.rs` (`kill_with_parent` için `cfg(target_os = "android")` / Linux kolu: `prctl(PR_SET_PDEATHSIG, SIGKILL)` `pre_exec` içinde; PID dosyası `data_dir/llama.pid`)
- Modify: `apps/desktop/src-tauri/src/model_paths.rs` (Android'de sunucu yolu `nativeLibraryDir/libllama_server.so`; Kotlin'den `applicationInfo.nativeLibraryDir` alınır)
- Test: `crates/pla-core/src/llm.rs` testleri (Linux'ta çalışır)

- [ ] **Step 1: Failing test** — `orphan_server_from_a_previous_run_is_killed_on_start`: PID dosyasına uyuyan bir alt süreç (`sleep 60`) yaz; `ModelHost::cleanup_orphan(data_dir)` sonrası süreç yok ve dosya silinmiş.
- [ ] **Step 2:** FAIL → uygula → PASS (Linux CI).
- [ ] **Step 3:** Telefonda elle: uygulama içinden (geçici hata ayıklama komutu) modeli başlat, `adb shell ps -A | grep llama` görünür; `adb shell am force-stop dev.ayberkcerit.pla` sonrası ≤ 5 s içinde süreç yok (MOB-MDL-007).
- [ ] **Step 4:** Commit: `feat(core): start and reap llama-server on Android`

### Task 1.7: Android CI

**Files:**
- Create: `.github/workflows/android.yml`

- [ ] **Step 1:** İş: `ubuntu-latest`, Java 17, `android-actions/setup-android`, NDK r28, `cargo-ndk`; adımlar: `cargo ndk -t arm64-v8a check -p pla-core --no-default-features`, `npm ci`, `npm run tauri android build -- --target aarch64 --debug` (llama `.so` yerine CI'da sahte boş ELF ya da önbellekli derleme), `zipalign -c -P 16`, APK boyutu raporu (`du -h`), boyut > 100 MB ise başarısız.
- [ ] **Step 2:** PR açıp iş yeşil olana kadar düzelt.
- [ ] **Step 3:** Commit: `ci: build and check the Android app on pull requests`

### Task 1.8: Deterministik rutin görev kimliği (MOB-SYN-006)

**Files:**
- Modify: `crates/pla-core/src/routines.rs:177` (`new_id()` yerine `routine_task_id(routine_id, date)`)
- Modify: `crates/pla-core/Cargo.toml` (`uuid` özelliklerine `v5`)
- Test: `routines.rs` testleri

**Interfaces:**
- Produces: `pub fn routine_task_id(routine_id: &str, date: &str) -> String` ve `pub fn extracted_routine_id(note_rel: &str, block_text_hash: &str, routine_signature: &str) -> String` (UUID v5, sabit bir PLA isim alanı UUID'si ile)
- Modify ayrıca: `crates/pla-core/src/routines.rs:92` (çıkarımdan doğan rutinde `new_id()` yerine `extracted_routine_id`)

- [ ] **Step 1: Failing tests** — `same_routine_and_date_give_the_same_task_id` (iki çağrı eşit), `different_dates_give_different_ids`, `the_same_extracted_routine_on_two_databases_gets_the_same_routine_id`, `rolling_twice_on_two_databases_gives_identical_task_ids` (iki ayrı bellek içi DB'de aynı bloktan rutin + `roll` → aynı `routine_id` ve `task_id` kümeleri).
- [ ] **Step 2:** FAIL → uygula → `cargo test -p pla-core routines` PASS. Mevcut görevlerin kimlikleri değişmez (migrasyon yok).
- [ ] **Step 3:** Commit: `feat(core): give routine tasks a deterministic id`

### Task 1.9: Masaüstü cihaz kalp atışı ve cihaz adlı yedek (spec §9.4-7, §9.5)

**Files:**
- Create: `crates/pla-core/src/device.rs` (`device_id` üretimi ve saklama — uygulama veri dizininde, vault'ta değil; `write_heartbeat(vault, device)`)
- Modify: `crates/pla-core/src/jobs.rs:115` (yedek adı `pla-<device_short>-YYYY-MM-DD.db`; eski adlar okunmaya devam eder)
- Modify: `crates/pla-core/src/recovery.rs` (kalp atışı yakın tarihli başka cihazın yedeğini otomatik teklif etme, elle geri yükleme kalsın — MOB-SYN-007)
- Test: `device.rs`, `jobs.rs`, `recovery.rs` testleri

- [ ] **Step 1: Failing tests** — `heartbeat_is_written_under_pla_devices_with_platform_and_last_seen`; `backup_name_contains_this_devices_short_id`; `old_style_backup_names_are_still_listed`; `a_backup_from_another_device_with_a_recent_heartbeat_is_not_offered_automatically`, `a_backup_from_another_device_without_heartbeat_is_offered_as_today` (FR-BKP-004 yeni bilgisayara geçiş korunur), `old_style_backup_names_behave_as_today`.
- [ ] **Step 2:** FAIL → uygula → `cargo test -p pla-core` PASS.
- [ ] **Step 3:** Masaüstü 0.2 sürümü (CHANGELOG/README, `chore: release 0.2.0`) — Ayberk'in onayıyla.
- [ ] **Step 4:** Commit: `feat(core): write a device heartbeat and device-named backups`

**M1 çıkış ölçütü:** Linux + Windows CI yeşil; Android CI yeşil; telefonda uygulama açılıyor ve (Task 1.6) model süreci başlayıp temizleniyor.

---

## M2–M5 — Kilometre taşları (her biri kendi ayrıntılı planını M'ye gelindiğinde alır)

Her kilometre taşı başlarken `superpowers:writing-plans` ile bu dosyanın yanına ayrı bir plan yazılır (`2026-MM-DD-pla-mobile-m2.md` vb.), çünkü ayrıntılar bir önceki aşamanın ölçümlerine bağlı. M2 planı: `2026-12-09-pla-mobile-m2.md`. M3 planı: `2026-12-10-pla-mobile-m3.md`.

### M2a — Mobil kabuk ve depolama (~5 hafta) · M2b — Hatırlatıcılar ve başsız kapılar (~4 hafta)

M2a: madde 2, 3, 4, 6, 7, 8 ve 9 (kapalı test M2a sonunda başlar). M2b: madde 1 ve 5, artı "UI + alarm + worker aynı anda" testi.

1. Tek oturum modeli ve başsız JNI kapıları (`headless.rs`, `jni` crate; Tauri `cdylib`'inden sembol dışa açma, Kotlin'den `System.loadLibrary`): `run_pending_jobs`, `reminder_action`, `next_alarms`; `before_open` süreç başına bir kez (spec §5.2, MOB-PLT-007…010).
2. `pla-android-storage`: ilk açılış ekranı (Cihaz deposu / Uygulama deposu), `MANAGE_EXTERNAL_STORAGE` isteği, izin geri alınma ekranı (MOB-VLT-001, -007); öne gelince tarama (MOB-VLT-003).
3. `MobileApp.svelte` kabuğu: alt sekmeler, Bugün / Notlar / Görevler / Ölçümler; Asistan sekmesi gizli (M3) (spec §11).
4. Editör: M0'daki IME düzeltmesi, Markdown araç şeridi, klavye açıkken sekme çubuğu gizleme (MOB-UI-002, -003).
5. `pla-android-alarms`: AlarmManager, gruplama, Done/Snooze receiver, boot/saat dilimi/güncelleme yeniden kurulumu, izin akışı, `next_alarms` öncesi `routines::roll` ve günlük 00:05 gün dönümü alarmı (MOB-NTF-001…008).
6. Paylaşım intent'i ve kısayollar (MOB-CAP-001…003).
7. Çok cihaz algılama ve uyarı (MOB-VLT-006).
8. Atomik yazma kesinti testi telefonda (NFR-MOB-REL-001).
9. Play: geliştirici hesabı, gizlilik politikası (GitHub Pages, TR/EN), Data safety, Health apps declaration, `MANAGE_EXTERNAL_STORAGE` beyanı + video; **iç test → kapalı test** (12 testçi × 14 gün sayacı başlar).

### M3 — Cihaz üstü yapay zekâ (~4 hafta) + Play beyan tamponu (~1–2 hafta)
1. Cihaz sınıfı tespiti (MOB-MDL-001) ve model indirme akışı (Wi-Fi, hücresel onay, boş alan) (MOB-MDL-002…004).
2. `pla-android-runtime`: model işi yalnız `dataSync` FGS'de ya da uygulama öndeyken (İK-19): FGS önce `interactive`, sonra oturum sınırı içinde kuyruktaki `auto` işleri işler (MOB-BG-008); WorkManager yalnız modelsiz işler (bakım, tarama, alarmların yeniden kurulması, yedek; MOB-BG-004); FGS reddinde ve `onTimeout`'ta iş kuyrukta kalıp bir sonraki FGS oturumunu bekler (MOB-BG-006, -007); termal headroom ve batarya kuralları (MOB-BG-001…008).
3. `ModelHost` Android yaşam döngüsü: yalnız FGS/job varken ayakta, `UI_HIDDEN`/`BACKGROUND`'da kapatma (MOB-PLT-006).
4. ✦ öğeler, Geri al, kaynak bağlantısı (MOB-UI-005); asistan sekmesi (M0 ölçümü MH2'yi karşıladıysa).
5. Değerlendirme setleri telefonda (MH1), performans ve batarya ölçümleri (MH2, MH3, §13).
6. Play: `dataSync` FGS beyanı + video; "Bildir" eylemi (PLAY-9).

### M4 — Play yayını (~2 hafta + inceleme)
Mağaza sayfası (TR/EN metin, ekran görüntüleri, simge), içerik derecelendirmesi, kapalı test anketi, üretim başvurusu, sürüm imzalama ve CI'dan AAB yükleme (`r0adkll/upload-google-play` ya da elle).

### M5 — Senkron (~6–8 hafta)
Cihaz günlükleri (spec §9.3), trigger tabanlı `sync_outbox`, `sync_applied` ve `sync_pending` tabloları, HLC, blok imzasıyla eşleme, çakışma tablosu, ilk katılım ve önyükleme sırası (§9.4), §9.5 dosya kuralları (rapor cihazı, vault_id), masaüstüne de ekleme (MOB-SYN-005…010), özellik tabanlı testler (NFR-MOB-SYN-001), iki cihazla 1 hafta gerçek kullanım.
