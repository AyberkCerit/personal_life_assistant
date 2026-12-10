# PLA Mobil M3 Uygulama Planı (M3a model ve çalışma zamanı · M3b ✦ arayüz ve ölçümler)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Telefonda çıkarımı çalıştırmak: cihaz sınıfına göre model önerisi ve indirme (M3a), model işinin yalnız `dataSync` FGS'de ya da uygulama öndeyken termal/batarya kurallarıyla yapılması (M3a), ✦ öğeler ve "Bildir" eylemi, telefonda kalite/hız/batarya ölçümü ve asistanın v1'e girip girmediği kararı (M3b).

**Architecture:** Model motoru masaüstüyle aynı: `llama-server`, APK içinde `libllama_server.so` olarak, `ModelHost` aynı kod (İK-02). Yeni olan bir **model izni** (`ModelPermit`): çalışan oturumun worker'ı model işine yalnız izin açıkken başlar; izni uygulamanın önde olması ya da `PlaRuntimeService` (FGS) açar, termal/batarya/süre kuralları (`runtime_policy.rs`, saf Rust) kapatır. Android'e özgü parçalar üçüncü bir Kotlin plugin'inde durur: `pla-android-runtime` (FGS, ağ/batarya/termal okuma, `onTrimMemory`). WorkManager yalnız modelsiz günlük bakımı yapar (İK-19).

**Tech Stack:** Rust stable (pla-core, Tauri kabuğu, `jni` 0.21), Kotlin 2 (Tauri mobil plugin API'si, Android SDK 36, minSdk 30), Svelte 5 + Vitest 5 (mantık saf `.ts`), llama.cpp b11280 (NDK r28+, 16 KB hizalı).

**Spec:** `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` v1.1 (§2.3, §5.2, §7.2–7.4, §8, §12.1 MOB-PLT-006, §12.3 MOB-UI-005, §12.5, §12.6, §12.9, §13, §15, §18). Üst plan: `docs/superpowers/plans/2026-11-23-pla-mobile-android.md` (M3 madde 1–6; madde numaraları task başlıklarında `[M3-2]` gibi). Önceki aşama: `2026-12-09-pla-mobile-m2.md` (tek oturum, başsız kapılar, alarm plugin'i).

## Global Constraints

- Masaüstü davranışı değişmez (İK-14); her PR'da `test.yml` (Linux + Windows `cargo test`, clippy, rustfmt, svelte-check, vitest) ve `android.yml` yeşil. Commit öncesi `cargo fmt --all`; commit mesajları İngilizce, Conventional Commits; repo merge commit kullanır.
- Model işi yalnız `dataSync` FGS'de ya da uygulama öndeyken; WorkManager yalnız modelsiz işler (bakım, tarama, alarmların yeniden kurulması, yedek) (İK-19). `setForeground` kullanılmaz.
- Telefonda model: `gemma-4-E2B-it-Q4_0.gguf` (catalog `recommended()`), 6 iş parçacığı, sohbet bağlamı 4096 (İK-15, §7.3). Aynı anda tek model süreci; v1'de embedding yok (MOB-PLT-008, §1.3).
- Ağ yalnız katalogdaki model indirmesi için, yalnız `HuggingFace` politikasıyla (NFR-SEC-001, MOB-PRV-001). Model SHA-256 ile ilk kullanımdan önce doğrulanır (MOB-MDL-004).
- `llama-server` yalnız 127.0.0.1'de, çalıştırma başına rastgele port ve ≥ 256 bit API anahtarıyla; anahtar diske ya da loga yazılmaz (MOB-MDL-006, masaüstü kodu aynen).
- Hiçbir Android bileşeni `android:process` almaz (MOB-PLT-010; `check-manifest.mjs` denetler). Yeni izinler yalnız `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `ACCESS_NETWORK_STATE`.
- Renkler yalnız `--color-*` token'larıyla, simgeler Lucide, emoji simge yok (✦ bir metin işaretidir, mevcut kullanım aynen); dokunmatik hedef ≥ `--size-touch` (MOB-UI-004). Yeni metinler i18n'de TR ve EN.
- Gerçek Obsidian vault'u hiçbir testte kullanılmaz; telefon denemeleri sentetik vault'la.
- İnternetten indirme (crate, npm, Gradle bağımlılığı, SDK paketi, emülatör görüntüsü, model) gerekirse önce boyutu söylenip Ayberk'ten onay alınır. Telefonda deneme önce sorulur.

## Sıralama ve kapılar

| Task | Madde | Ne zaman başlar |
|---|---|---|
| 3.1 | M3-1 cihaz sınıfı | Hemen (saf Rust) |
| 3.2 | M3-1 indirme | 3.1 sonrası |
| 3.4 | M3-2 kural motoru | Hemen (saf Rust; `PauseReason`'ı tanımlar) |
| 3.3 | M3-2 kanal ve model izni | 3.4 sonrası (`PauseReason`'ı kullanır; pla-core + worker, masaüstünde test edilir) |
| 3.5 | M3-2 FGS | 3.3 ve 3.4 birleştikten sonra |
| 3.6 | M3-3 `onTrimMemory` | 3.5 sonrası (aynı plugin) |
| 3.7 | M3-2 WorkManager bakım | 3.5 sonrası; `androidx.work` indirmesi önce sorulur |
| 3.8 | M3-4 ✦ öğeler | Hemen |
| 3.9 | M3-6 Bildir | 3.8 sonrası (aynı bileşenler); geliştirici adresi Ayberk'ten |
| 3.10 | M3-2 gerçek `llama-server` CI'da | Hemen (CI işi) |
| 3.11 | M3-5 ölçümler | 3.1–3.10 birleşip telefona kurulunca; Ayberk'e sorulur |
| 3.12 | M3-4 asistan kararı | 3.11 sonucuyla |

Play `dataSync` FGS beyanı ve videosu (M3-6'nın belge yarısı) 2.10 ile birlikte Play thread'inde kalır; bu plan yalnız uygulama içi parçaları taşır. `gen/android/` ve `plugins/` altındaki Kotlin dosyalarına dokunan task'lar (3.5, 3.6, 3.7) başlamadan önce `main` güncellenir ve açık PR'lar kontrol edilir.

## Plan kararları (Ayberk onayladı, 2026-12-10)

1. **RAM eşikleri** çekirdeğin bildirdiği `MemTotal` üzerinden: 8 GB'lık telefon ~7,2–7,6 GiB bildirir. A: `MemTotal ≥ 6,5 GiB` ve `asimddp`; B: `≥ 4,8 GiB` (6 GB telefonlar ~5,4 GiB bildirir) ya da A'nın RAM'i var ama `asimddp` yok; C: daha azı ya da arm64 değil. Referans telefonun gerçek değeri 3.11'de kaydedilir.
2. **İş parçacığı azaltma** (headroom ≥ 0,85, MOB-BG-002) çalışan sunucuyu yeniden başlatmaz (Q4_0 yüklemesi ~47 s): azaltılmış sayı bir sonraki model başlatmada uygulanır. Çalışan iş için koruma ≥ 0,95'teki blok sınırında duraklatmadır.
3. **Hücresel onay** bir kez değil her indirme başlangıcında sorulur; indirme sırasında ağ ölçülü hale gelirse indirme duraklar ve yeniden sorar.
4. **Bildir** e-postası yalnız öğenin metnini, türünü ve kaynak satırını içerir (notun geri kalanı değil); taslak kullanıcının e-posta uygulamasında açılır, hiçbir şey otomatik gitmez.

## Review Focus

1. **FGS süresi (`onTimeout`) ya da Durdur, bir notun ortasında gelir**: o blok bitince durulur, aynı blokların öğeleri ikinci oturumda yeniden oluşmaz, kalan bloklar kuyrukta kalır. Test: Task 3.3 `stop_mid_note_keeps_the_rest_queued_without_duplicates`.
2. **Uygulama son uygulamalardan kaydırılıp kapatılır, FGS çıkarım yaparken**: WebView gider, süreç ve oturum FGS sayesinde kalır, iş biter; uygulama yeniden açılınca aynı oturuma bağlanır, ikinci model süreci yok. Test: Task 3.5 `ui_detached_while_the_service_runs_keeps_one_session`.
3. **Model dosyası silinmiş ya da bozuk** (depolama temizleyici, yarım kopya): FGS döngüye girmez, kuyruk kaybolmaz, Ayarlar > Yapay zekâ modeli yeniden indirmeyi önerir. Test: Task 3.3 `missing_model_file_closes_the_permit_and_keeps_the_queue`.
4. **Şarj kablosu çıkar ve pil %20'nin altındadır, iş sürerken**: blok sınırında duraklar, kablo takılınca (uygulama öndeyse ya da FGS hâlâ açıksa) kaldığı yerden sürer. Test: Task 3.4 `unplugged_below_twenty_percent_pauses_and_plugging_in_resumes`.
5. **İndirme sürerken Wi-Fi gider ve telefon hücresele geçer**: indirme duraklar, boyut gösterilip yeniden onay istenir; onaydan sonra `.part`'tan devam eder ve SHA-256 doğrulanır. Test: Task 3.2 `becoming_metered_mid_download_pauses_and_asks_again`.

---

## M3a — Model ve çalışma zamanı

### Task 3.1: Cihaz sınıfı [M3-1, MOB-MDL-001, MOB-MDL-009]

**Files:**
- Create: `crates/pla-core/src/models/device_class.rs` (`models/mod.rs`'e `pub mod device_class;`)
- Modify: `apps/desktop/src-tauri/src/model_cmds.rs` (`ModelStatus`'a `device_class` alanı)
- Test: `device_class.rs` birim testleri (kayıtlı `/proc` metinleriyle)

**Interfaces:**
- Produces: `pub enum DeviceClass { Full, Limited, NoAi }` (serde `"a" | "b" | "c"`); `pub fn mem_total_kib(meminfo: &str) -> Option<u64>`; `pub fn cpu_features(cpuinfo: &str) -> BTreeSet<String>`; `pub fn classify(mem_total_kib: u64, arch: &str, features: &BTreeSet<String>) -> DeviceClass`; `pub fn this_device() -> DeviceClass` (Linux/Android'de `/proc`'tan, diğerlerinde `Full`: masaüstü sınıflanmaz). `ModelStatus.device_class: DeviceClass`.

- [ ] **Step 1: Failing tests** — `reference_phone_is_class_a` (S25 FE'nin `cpuinfo` satırı `Features: ... asimddp ... i8mm ...` ve `MemTotal: 7563740 kB` → `Full`); `six_gb_phone_is_class_b` (`MemTotal: 5612000 kB`); `four_gb_phone_has_no_ai` (`3800000 kB` → `NoAi`); `eight_gb_without_dotprod_is_class_b`; `x86_64_emulator_has_no_ai` (`arch = "x86_64"`); `unreadable_meminfo_means_no_ai` (`mem_total_kib("") == None` → `this_device` `NoAi` döner, çökmez).
- [ ] **Step 2:** `cargo test -p pla-core device_class` → FAIL.
- [ ] **Step 3:** Uygula. Eşikler: A `≥ 6_815_744 KiB` (6,5 GiB) + `asimddp`; B `≥ 5_033_165 KiB` (4,8 GiB); sınıf yalnız `aarch64`'te A/B olabilir.
- [ ] **Step 4:** `cargo test -p pla-core`, `cargo test -p pla-desktop model` → PASS.
- [ ] **Step 5:** Commit: `feat(core): classify the phone for on-device AI`

### Task 3.2: Telefonda model kurulumu ve indirme [M3-1, MOB-MDL-001…004, MOB-MDL-009, MOB-PRV-001]

**Files:**
- Create: `apps/desktop/src/lib/modelSetup.ts` (+ `modelSetup.test.ts`)
- Create: `apps/desktop/src/lib/mobile/ModelSetup.svelte` (mobil Ayarlar > Yapay zekâ bölümünde `ModelCard` yerine)
- Create: `apps/desktop/src-tauri/plugins/pla-android-runtime/` (Tauri mobil plugin iskeleti, `pla-android-alarms` düzeninde; bu task'ta yalnız `network_status` komutu)
- Modify: `crates/pla-core/src/models/download.rs` (`Request.spare: u64`; masaüstü `SPARE_BYTES` = 500 MB aynı kalır, telefon `MOBILE_SPARE_BYTES` = 1 GiB)
- Modify: `apps/desktop/src-tauri/src/model_cmds.rs` (`model_download_start(confirmed_metered: bool)`), `model_download.rs` (ağ ölçülüye dönünce `pause` + `model-download-needs-confirm` olayı)
- Modify: `AndroidManifest.xml` (`ACCESS_NETWORK_STATE`)
- Create: `crates/pla-core/tests/network_hosts.rs`
- Modify: `apps/desktop/src/lib/i18n.ts`

**Interfaces:**
- Consumes: Task 3.1 `DeviceClass`, `ModelStatus.device_class`; `catalog::recommended()`; `models::download::download`
- Produces: TS `type NetworkStatus = { connected: boolean; metered: boolean }`; `type SetupStep = { kind: "recommend"; bytes: number } | { kind: "ai_off_class_c" } | { kind: "ai_off_class_b"; tryAnyway: true } | { kind: "confirm_metered"; bytes: number } | { kind: "no_space"; needBytes: number } | { kind: "offline" }`; `function setupStep(cls: "a"|"b"|"c", net: NetworkStatus, freeBytes: number, modelBytes: number, meteredOk: boolean): SetupStep`. Ayar: `AppSettings.ai_try_anyway: bool` (B sınıfında "yine de dene"; açıkken çıkarım yalnız şarjda, asistan kapalı — kural 3.4'te). Plugin komutu `network_status() -> NetworkStatus` (`ConnectivityManager.isActiveNetworkMetered`).

- [ ] **Step 1: Failing tests** — `modelSetup.test.ts`: A + Wi-Fi + yer var → `recommend`; A + hücresel + `meteredOk=false` → `confirm_metered` (bytes = model boyutu); boş alan `modelBytes + 1 GiB - 1` → `no_space`, `needBytes` = eksik miktar; C → `ai_off_class_c`; B → `ai_off_class_b`; bağlantı yok → `offline`. Rust: `mobile_download_needs_a_spare_gigabyte` (`spare = MOBILE_SPARE_BYTES`, boş alan model + 900 MB → `InsufficientSpace`); `becoming_metered_mid_download_pauses_and_asks_again` (sahte ağ durumu indirme ortasında ölçülü → durum `Paused`, olay bir kez, `.part` kalır; onayla devam → aynı dosya, SHA doğru); `network_hosts.rs` `no_code_outside_the_downloader_opens_network_connections` (crate kaynaklarında `reqwest::`/`ureq::`/`TcpStream::connect` yalnız `models/download.rs` ve 127.0.0.1'e bağlanan `llm.rs`'te geçer; başka dosyada geçerse test kalır).
- [ ] **Step 2:** `npm test -- modelSetup`, `cargo test -p pla-core download network_hosts` → FAIL.
- [ ] **Step 3:** Uygula. `ModelSetup.svelte` adımı gösterir: önerilen modelin adı ve boyutu, hücreselde ayrı onay düğmesi ("{boyut} hücresel veriyle indir"), yer yoksa ne kadar gerektiği, C'de "Bu telefonda yapay zekâ kapalı; notlar, görevler, ölçümler ve hatırlatıcılar çalışır" (NFR-MOB-REL-002). İndirme ilerlemesi masaüstü `model-download` olaylarıyla aynı.
- [ ] **Step 4:** `npm test`, `npm run check`, `cargo test` → PASS; `npm run dev` + `?shell=mobile` (mock) A/B/C ve hücresel durumlarının ekran görüntüleri PR'a.
- [ ] **Step 5:** Commit: `feat(mobile): recommend and download the model by device class`

### Task 3.3: Kuyruk kanalları ve model izni [M3-2, MOB-BG-008, MOB-BG-006, MOB-BG-003 (sınır), §8.2]

**Files:**
- Modify: `crates/pla-core/src/pipeline/mod.rs` (`enqueue_on`, `claim_next` sırası)
- Create: `apps/desktop/src-tauri/src/permit.rs`
- Modify: `apps/desktop/src-tauri/src/worker.rs` (model işine başlamadan ve her blok sınırında izin denetimi; `Command::Enqueue` kanal taşır)
- Modify: `apps/desktop/src-tauri/src/commands.rs` (`extractor()` artık pencere istemez: model ayarlıysa `ModelHost` kurulur, sunucu ilk istekte başlar; pencere sonradan gelince aynı worker kullanılır)
- Modify: `apps/desktop/src-tauri/src/watcher.rs` (dış değişiklik → `auto`), `fileops_cmds.rs`/editör kaydetme yolu (bu cihazdaki düzenleme → `interactive`)
- Test: `pipeline/mod.rs`, `permit.rs`, `worker.rs` testleri

**Interfaces:**
- Consumes: migrasyon 011 `extraction_queue.channel` (`'auto'` varsayılan), `claim_next`; Task 3.4 `PauseReason`
- Produces: `pub enum Channel { Interactive, Auto }` (`pipeline`); `pub fn enqueue_on(conn, note_path: &str, channel: Channel, now) -> rusqlite::Result<()>` (çakışmada `interactive` kazanır, `auto` asla `interactive`'i düşürmez); `enqueue` = `enqueue_on(.., Auto, ..)`; `claim_next` sırası `channel = 'interactive' DESC, attempts, queued_at, note_path`; `pub fn has_interactive(conn) -> rusqlite::Result<bool>`. `permit.rs`: `pub struct ModelPermit` (süreç başına tek, `permit::shared()`), `pub fn set_foreground(&self, on: bool)`, `pub fn set_service(&self, on: bool)`, `pub fn set_block(&self, reason: Option<PauseReason>)` (3.4 doldurur), `pub fn allows(&self) -> bool` (= (önde ∨ servis) ∧ engel yok), `pub fn wants_service(&self) -> bool` (önde ∧ servis kapalı ∧ kuyrukta `interactive` var). Masaüstünde izin hep açık (`ModelPermit::always()`), davranış aynı. Worker olayı `"runtime-wanted"` (Android plugin'i FGS'yi başlatır, 3.5).

- [ ] **Step 1: Failing tests** — `interactive_is_claimed_before_older_auto`; `auto_enqueue_never_demotes_interactive`; `permit_is_closed_in_background_without_service`; `worker_does_not_start_the_model_while_the_permit_is_closed` (sahte `Extractor` çağrı sayısı 0, kuyruk aynı); `stop_mid_note_keeps_the_rest_queued_without_duplicates` (3 bloklu not, 1. bloktan sonra izin kapanır → 1 blok işlenmiş, not kuyrukta; izin açılınca kalan 2 blok, toplam öğe sayısı tek oturumdakiyle aynı); `missing_model_file_closes_the_permit_and_keeps_the_queue` (model yolu yok → izin `PauseReason::NoModel`, `wants_service()` false, kuyruk aynı); `desktop_permit_is_always_open` (mevcut worker testleri değişmeden geçer).
- [ ] **Step 2:** `cargo test -p pla-core pipeline`, `cargo test -p pla-desktop permit worker` → FAIL.
- [ ] **Step 3:** Uygula. İzin kapalıyken worker modelsiz işleri (blok eşitleme, budama) sürdürür, yalnız `Extractor` çağrılarını bekletir. Android'de `MainActivity` `onStart`/`onStop` → `set_foreground` (3.5'te plugin üzerinden; bu task'ta Rust tarafı ve komut `runtime_foreground(on: bool)`).
- [ ] **Step 4:** `cargo test` (tüm paket) → masaüstü testleri aynı sayıda PASS + yeniler PASS; `cargo ndk -t arm64-v8a check -p pla-desktop` PASS.
- [ ] **Step 5:** Commit: `feat(android): queue this device's edits first and gate model work on a permit`

### Task 3.4: Termal, batarya ve süre kuralları [M3-2, MOB-BG-002, -003, -005, MOB-MDL-009, NFR-MOB-PWR-002]

**Files:**
- Create: `apps/desktop/src-tauri/src/runtime_policy.rs`
- Modify: `crates/pla-core/src/settings.rs` (`AppSettings.model_only_while_charging: bool`, varsayılan `false`)
- Modify: `apps/desktop/src/lib/settings/Ai.svelte` (yalnız mobilde "Yalnız şarjdayken" anahtarı), `i18n.ts`
- Test: `runtime_policy.rs` birim testleri

**Interfaces:**
- Consumes: Task 3.3 `ModelPermit::set_block`; Task 3.1 `DeviceClass`; `AppSettings.ai_try_anyway`
- Produces: `pub struct DeviceState { pub headroom: Option<f32>, pub thermal_status: u8, pub battery_pct: u8, pub charging: bool }` (`thermal_status` Android `PowerManager.THERMAL_STATUS_*`, SEVERE = 3); `pub enum PauseReason { Hot, LowBattery, NotCharging, SessionLimit, NoModel, UserStopped }`; `pub enum Decision { Run { threads: u32 }, Pause(PauseReason) }`; `pub struct Policy { last_headroom: Option<f32>, … }` ile `pub fn decide(&mut self, s: &DeviceState, class: DeviceClass, only_charging: bool, session_elapsed: Duration) -> Decision`. Sabitler: `HOT_HEADROOM = 0.95`, `WARM_HEADROOM = 0.85`, `LOW_BATTERY_PCT = 20`, `SESSION_LIMIT = 10 min`, `FULL_THREADS = 6`, `WARM_THREADS = 4`.

- [ ] **Step 1: Failing tests** — `hot_headroom_pauses` (0,95 → `Pause(Hot)`); `severe_status_pauses_even_with_low_headroom` (status 3, headroom 0,5); `warm_headroom_reduces_threads` (0,85 → `Run{threads: 4}`); `nan_headroom_reuses_the_last_value` (`None` → önceki 0,96 → `Pause(Hot)`); `unplugged_below_twenty_percent_pauses_and_plugging_in_resumes`; `session_stops_after_ten_minutes`; `only_while_charging_pauses_on_battery`; `class_b_try_anyway_runs_only_while_charging`; `class_c_never_runs`.
- [ ] **Step 2:** `cargo test -p pla-desktop runtime_policy` → FAIL.
- [ ] **Step 3:** Uygula. `Run{threads}` worker'a `ServerConfig.threads` olarak bir sonraki model başlatmada geçer (plan kararı 2).
- [ ] **Step 4:** `cargo test`, `npm test`, `npm run check` → PASS.
- [ ] **Step 5:** Commit: `feat(android): pause model work when hot, low on battery or past ten minutes`

### Task 3.5: `PlaRuntimeService` (dataSync FGS) [M3-2, MOB-BG-001, -003, -006, -007, -008]

**Files:**
- Modify: `apps/desktop/src-tauri/plugins/pla-android-runtime/android/src/main/java/RuntimePlugin.kt` (`runtime-wanted` olayını dinler → servisi başlatır; `onStart`/`onStop` → `runtime_foreground`)
- Create: `apps/desktop/src-tauri/gen/android/app/src/main/java/dev/ayberkcerit/pla/runtime/PlaRuntimeService.kt` (`foregroundServiceType="dataSync"`; ilerleme bildirimi + Durdur eylemi; 10–15 s'de bir `getThermalHeadroom(10)`, `getCurrentThermalStatus`, `BatteryManager` okur ve `Headless.runtimeState` ile Rust'a verir; `onTimeout(int, int)` → `Headless.runtimeStop("timeout")`, en geç 3 s'de `stopSelf`)
- Create: `apps/desktop/src-tauri/gen/android/app/src/main/java/dev/ayberkcerit/pla/runtime/RuntimeNotice.kt` (bildirim metni ve sayaç, saf sınıf, birim testli)
- Modify: `Headless.kt` (`runtimeStarted()`, `runtimeState(json)`, `runtimeStop(reason)`, `runtimeProgress(): String`)
- Modify: `apps/desktop/src-tauri/src/headless.rs` (JNI karşılıkları; `Decision`'ı `ModelPermit`'e uygular)
- Modify: `AndroidManifest.xml` (`FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`; `<service android:foregroundServiceType="dataSync" android:exported="false">`, `android:process` yok)
- Test: `headless.rs` testleri, `app/src/test/.../RuntimeNoticeTest.kt`

**Interfaces:**
- Consumes: Task 3.3 `ModelPermit`, `"runtime-wanted"`; Task 3.4 `Policy::decide`, `DeviceState`, `PauseReason`
- Produces: JNI `Java_dev_ayberkcerit_pla_Headless_runtimeStarted/State/Stop/Progress`; `pub fn gate_runtime_progress() -> RuntimeProgress` (`{ queued_notes: usize, done_blocks: usize, paused: Option<PauseReason>, finished: bool }`; servis `finished` görünce `stopSelf`). `ForegroundServiceStartNotAllowedException` yakalanır → iş kuyrukta kalır, uygulama bir sonraki öne gelişte yeniden dener (MOB-BG-006).

- [ ] **Step 1: Failing tests** — Rust: `service_start_opens_the_permit_in_background`; `timeout_closes_the_permit_at_the_next_block`; `refused_service_start_keeps_the_queue` (servis hiç başlamaz → kuyruk aynı, izin kapalı); `ui_detached_while_the_service_runs_keeps_one_session` (pencere ayrılır, servis kapısı `session::shared()`'ı kullanır, `open_in` yeni oturum açmaz, model süreci sayacı 1); `interactive_first_then_auto_within_the_session` (MOB-BG-008). Kotlin: `RuntimeNoticeTest` `progress_text_counts_notes`, `stop_action_targets_the_service`.
- [ ] **Step 2:** FAIL → uygula → `cargo test -p pla-desktop headless`, `node scripts/check-manifest.mjs`, CI `testUniversalDebugUnitTest` PASS.
- [ ] **Step 3:** Telefonda (Ayberk'e sorulur, model kurulu): notu düzenle, çık → bildirim "PLA notları işliyor" + Durdur; ekran kilitli 10 dk'dan uzun kuyrukta oturum 10. dakikada blok sınırında biter; Durdur → 3 s içinde bildirim kaybolur, kalan kuyrukta; uygulamayı son uygulamalardan kaydır → iş sürer, yeniden açınca `ps -A | grep llama` tek süreç.
- [ ] **Step 4:** Commit: `feat(android): run extraction in a dataSync foreground service`

### Task 3.6: `onTrimMemory` ve model yaşam döngüsü [M3-3, MOB-PLT-006]

**Files:**
- Modify: `RuntimePlugin.kt` (`ComponentCallbacks2` kaydı → `Headless.trimMemory(level)`)
- Modify: `apps/desktop/src-tauri/src/worker.rs` (`Command::Trim(TrimLevel)`), `headless.rs`
- Test: `worker.rs` testleri (sahte saat)

**Interfaces:**
- Consumes: `ModelHost` boşta kapanma (`MODEL_IDLE_AFTER` = 60 s), Task 3.3 `ModelPermit`
- Produces: `pub enum TrimLevel { UiHidden, Background }`; worker davranışı: `UiHidden` + etkin model işi yok → 60 s sonra `ModelHost` durur; `Background` + iş yok → ≤ 2 s içinde durur; servis açık ve iş varken ikisi de bir şey yapmaz.

- [ ] **Step 1: Failing tests** — `ui_hidden_without_a_job_stops_the_model_after_sixty_seconds`; `background_stops_the_model_within_two_seconds`; `trim_while_the_service_works_keeps_the_model`.
- [ ] **Step 2:** FAIL → uygula → `cargo test -p pla-desktop worker` PASS.
- [ ] **Step 3:** Telefonda (3.5 denemesiyle birlikte): uygulama arka plana → 60 s sonra `llama` süreci yok; `am send-trim-memory <pid> BACKGROUND` → 2 s içinde yok.
- [ ] **Step 4:** Commit: `feat(android): stop the model on memory trim when no job runs`

### Task 3.7: WorkManager ile modelsiz günlük bakım [M3-2, MOB-BG-004, NFR-MOB-PWR-003]

**Files:**
- Modify: `apps/desktop/src-tauri/gen/android/app/build.gradle.kts` (`androidx.work:work-runtime-ktx`; indirme boyutu önce sorulur)
- Create: `.../pla/runtime/MaintenanceWorker.kt` (`Headless.runPendingJobs`), `.../pla/runtime/MaintenancePlan.kt` (saf: kısıtlar ve aralık)
- Modify: `RuntimePlugin.kt` (`load`'da `enqueueUniquePeriodicWork("pla-maintenance", KEEP, …)`)
- Test: `MaintenancePlanTest.kt`

**Interfaces:**
- Consumes: mevcut `Headless.runPendingJobs(dataDir)` (yedek + budama; çıkarım kuyrukta kalır, `extraction_waiting` sayar)
- Produces: periyot 24 saat, kısıtlar `requiresCharging`, `requiresBatteryNotLow`, `requiresDeviceIdle`; `setForeground` yok.

- [ ] **Step 1: Failing tests** — `MaintenancePlanTest`: `maintenance_runs_daily_only_while_charging_and_idle`; `maintenance_never_asks_for_foreground`. Rust (mevcut): `run_pending_jobs_without_model_leaves_extraction_queued` geçmeye devam eder.
- [ ] **Step 2:** FAIL → uygula → CI Kotlin birim testleri PASS; APK boyut artışı PR'a yazılır.
- [ ] **Step 3:** Telefonda: `adb shell cmd jobscheduler run -f dev.ayberkcerit.pla <id>` → `pla.db` yedeği oluşur, `llama` süreci başlamaz.
- [ ] **Step 4:** Commit: `feat(android): run daily maintenance with WorkManager while charging`

### Task 3.10: Gerçek `llama-server` sürüm derlemesinde [M3-2, İK-02, NFR-MOB-PERF-007]

**Files:**
- Modify: `apps/desktop/scripts/fetch-llama-android.mjs` (`--build`: `research/mobile-spike/build-llama-android.sh cpu` tarifini taşır, b11280, `-DANDROID_PLATFORM=android-30`, `GGML_CPU_KLEIDIAI=ON`, `GGML_NATIVE=OFF`, `GGML_OPENMP=OFF`, `LLAMA_OPENSSL=OFF`, web UI yok)
- Modify: `.github/workflows/android.yml` (sürüm/elle tetiklenen işte gerçek derleme, llama.cpp kaynağı ve çıktısı `actions/cache` ile b11280 anahtarıyla; PR işinde placeholder kalır)
- Test: `fetch-llama-android` için `node --test` (16 KB hizalama denetimi: `llvm-readelf -l` LOAD hizası `0x4000`)

**Interfaces:**
- Produces: `src-tauri/gen/android/app/src/main/jniLibs/arm64-v8a/libllama_server.so` (sürüm derlemesinde gerçek, PR'da placeholder); `--check-alignment <so>` alt komutu.

- [ ] **Step 1: Failing test** — `alignment_check_rejects_4k_pages` (4 KB hizalı örnek ELF başlığı reddedilir), `alignment_check_accepts_16k`.
- [ ] **Step 2:** FAIL → uygula → `node --test scripts/` PASS.
- [ ] **Step 3:** CI'da elle tetiklenen iş: AAB < 100 MB (NFR-MOB-PERF-007), `.so` 16 KB hizalı; boyut PR'a.
- [ ] **Step 4:** Commit: `build(android): build the real llama-server for release bundles`

---

## M3b — ✦ arayüz, Bildir ve ölçümler

### Task 3.8: Telefonda ✦ öğeler, Geri al ve kaynak bağlantısı [M3-4, MOB-UI-005]

**Files:**
- Modify: `apps/desktop/src/lib/mobileNav.ts` (`push(note, reveal?)`), `apps/desktop/src/lib/mobile/TodayTasks.svelte`, `apps/desktop/src/MobileApp.svelte` (`items-added` → `AddedToast` zaten var; kaynak bağlantısı Notlar sekmesinde notu kaynak bloğu seçili açar, `revealRange` ile)
- Test: `mobileNav.test.ts`, `mobileShell.test.ts`

**Interfaces:**
- Consumes: masaüstü `TaskRow` ✦ işareti (`aiMark(task)`), kaynak `Task.note_path` + `Task.block_text`, `revealRange(fileText, block)`, `AddedToast` Geri al
- Produces: `type Screen = { tab: MobileTab; note: string | null; reveal: string | null }`; `TabHistory.push(note: string, reveal?: string): Screen`; `function sourceTarget(task: Task): { tab: "notes"; note: string; reveal: string } | null` (`source_missing` ya da `note_path` yoksa `null`, bağlantı gösterilmez)

- [ ] **Step 1: Failing tests** — `source_link_opens_the_note_at_its_block_in_notes` (`sourceTarget` + `push` → `{tab:"notes", note, reveal}`); `missing_source_has_no_link`; `back_from_a_source_note_returns_to_tasks` (Görevler'den kaynağa git, geri → Görevler); `state_round_trips_with_reveal` (`fromState(toState(s))`).
- [ ] **Step 2:** FAIL → uygula → `npm test`, `npm run check` PASS.
- [ ] **Step 3:** `?shell=mobile` (mock) 412×915: ✦ görev, Geri al tostu, kaynağa dokunma ekran görüntüleri PR'a.
- [ ] **Step 4:** Commit: `feat(mobile): show AI items with their mark, undo and source line`

### Task 3.9: Bildir eylemi [M3-6, MOB-PRV-004, PLAY-9]

**Files:**
- Create: `apps/desktop/src/lib/report.ts` (+ `report.test.ts`)
- Modify: `TaskRow.svelte` (✦ öğenin menüsünde "Bildir"), `AddedToast.svelte`, asistan yanıtı bileşeni (`AssistantPanel.svelte`; asistan 3.12'de açılırsa telefonda da görünür)
- Modify: `i18n.ts`

**Interfaces:**
- Produces: `const REPORT_ADDRESS: string` (Ayberk'in verdiği geliştirici adresi; boşsa eylem gizlenir); `function reportMail(r: { kind: "item" | "answer"; text: string; sourceLine?: string; appVersion: string; lang: Lang }): string` (`mailto:` URL'si, konu `PLA: yanlış öğe` / `PLA: wrong item`, gövde yalnız bu alanlar, plan kararı 4). Açma `About.svelte`'deki dış bağlantılar gibi `<a href={mailto} target="_blank" rel="noreferrer">` ile (yeni plugin yok); hiçbir şey otomatik gönderilmez.

- [ ] **Step 1: Failing tests** — `report_mail_has_only_the_item_and_its_source_line` (gövdede notun başka satırı yok); `report_mail_escapes_turkish_and_newlines` (`ı İ ğ ş` ve `\n` doğru kodlanmış); `no_address_hides_the_action`.
- [ ] **Step 2:** FAIL → uygula → `npm test`, `npm run check` PASS.
- [ ] **Step 3:** Commit: `feat(ui): let the user report a wrong AI item by e-mail draft`

### Task 3.11: Telefonda kalite, hız, batarya ve ısı ölçümü [M3-5, MH1, MH2, MH3, NFR-MOB-PERF-005, NFR-MOB-PWR-001, -002]

**Files:**
- Modify: `research/mobile-spike/run-remote-eval.sh` (uygulamanın paketlediği `libllama_server.so` ve indirilen modelle, uygulama verisinden)
- Create: `research/mobile-spike/m3-perf.sh` (10 bloklu not, 20 tekrar, FGS'de ekran kapalı; `dumpsys thermalservice`, `dumpsys meminfo`, `batterystats`)
- Modify: `research/mobile-spike/RESULTS.md`, `BENCHMARKS.md`, spec §18 M3 satırına sonuç

- [ ] **Step 1:** Ayberk'e sorulur (telefon, ~3 GB model indirmesi Wi-Fi'de). Çıkarım ayrık test seti telefonda uygulamanın sunucusuyla: geçerli JSON %100, McNemar p ≥ 0,05, her dilde alan doğruluğu ≥ %85 (MH1).
- [ ] **Step 2:** 10 bloklu not, FGS'de ekran kapalı, 20 tekrar: p95 ≤ 95 s (MH2); model süreci tepe RSS ≤ 3,0 GB (NFR-MOB-PERF-005); 10 dk sürekli işte status < SEVERE ve headroom < 1,0 (NFR-MOB-PWR-002), 3.4 kuralları açıkken.
- [ ] **Step 3:** §13.3 "tipik gün" senaryosu 24 saat: PLA batarya payı ≤ %5 (MH3), arka planda boş kuyrukta wakelock yok (NFR-MOB-PWR-003).
- [ ] **Step 4:** Asistan: aynı telefonda ilk token süresi (araçsız / araçlı), 5 soru, p95; 3.12'nin girdisi.
- [ ] **Step 5:** Açık deneme (§8.2): şarjdayken bir Worker'dan `setForeground` Android 12+'da arka plandan FGS başlatma yasağına takılıyor mu; sonuç RESULTS.md'ye.
- [ ] **Step 6:** Commit: `docs(research): record on-device AI measurements for M3`

### Task 3.12: Asistan sekmesi kararı [M3-4, MOB-UI-001]

**Files:**
- Modify: `apps/desktop/src/lib/mobileShell.ts` (`tabsFor(assistantEnabled)` → `"assistant"` beşinci sekme), `MobileApp.svelte` (`AssistantPanel` telefonda, bağlam 4096)
- Modify: `apps/desktop/src-tauri/src/qa_cmds.rs` (telefonda `ctx_size` 4096, asistan bağlam bütçesi buna göre)
- Test: `mobileShell.test.ts`, `qa_cmds` testleri

**Interfaces:**
- Consumes: Task 3.11 ölçümü; Task 3.1 `DeviceClass`
- Produces: `assistantEnabled = class === "a" && modelInstalled && ASSISTANT_ON_PHONE`; `ASSISTANT_ON_PHONE` sabiti 3.11 sonucuna göre Ayberk'in kararıyla.

- [ ] **Step 1:** 3.11 Step 4 sonucunu Ayberk'e sun: ilk token ≤ 45 s araçsız / ≤ 70 s araçlı (MH2) karşılandıysa öneri "aç", değilse "v1.1'e bırak".
- [ ] **Step 2: Failing tests** — `tabsFor(true)` → beş sekme, Asistan sonda; `class_b_never_shows_the_assistant` (MOB-MDL-009); `phone_context_is_4096`.
- [ ] **Step 3:** FAIL → uygula → `npm test`, `cargo test` PASS.
- [ ] **Step 4:** Commit: `feat(mobile): add the assistant tab on class A phones`

**M3 çıkış ölçütü:** MOB-MDL-001…006, -009, MOB-BG-001…008, MOB-PLT-006, MOB-UI-005, MOB-PRV-001, -004 testleri geçti; MH1, MH2, MH3 telefonda ölçüldü ve RESULTS.md'de; asistan kararı spec §18'e yazıldı.
