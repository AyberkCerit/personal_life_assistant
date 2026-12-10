# PLA Mobil M2 Uygulama Planı (M2a mobil kabuk ve depolama · M2b hatırlatıcılar ve başsız kapılar)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** PLA'yı telefonda yapay zekâsız ama tam bir not + görev + ölçüm uygulaması yapmak (M2a, Play kapalı testi bununla başlar) ve hatırlatıcıların uygulama kapalıyken de çalışmasını sağlamak (M2b).

**Architecture:** Aynı Tauri 2 uygulaması; telefonda `main.ts` masaüstü `App.svelte` yerine `MobileApp.svelte`'yi yükler, bileşenler `lib/` altında ortak kalır (İK-14). Android'e özgü yetenekler iki Kotlin Tauri plugin'inde (`pla-android-storage`, `pla-android-alarms`) durur. Arayüz kapalıyken Kotlin bileşenleri Rust'a JNI başsız kapılarıyla (`headless.rs`) girer; tüm kapılar süreç başına tek `Session`'ı paylaşır (spec §5.2). M2'de telefonda model çalışmaz: model işi M3'te yalnız `dataSync` FGS'de ya da uygulama öndeyken yapılır, WorkManager yalnız modelsiz işler içindir (İK-19).

**Tech Stack:** Svelte 5, Vite 8, Vitest 5 (node ortamı; bileşen render testi yok, mantık saf `.ts` modüllerinde test edilir), Tauri 2.12/2.13 (mobil plugin API'si), Kotlin 2, Android SDK 36, `jni` crate, Rust stable.

**Spec:** `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` v1.1 (§5.2, §6, §10, §11, §12.1–12.4, §12.7, §14, §18). Üst plan: `docs/superpowers/plans/2026-11-23-pla-mobile-android.md` (M2a/M2b madde listesi). Bu plan o listedeki her maddeyi bir ya da birkaç task'a açar; madde numaraları task başlıklarında `[M2a-3]` gibi yazılır.

## Global Constraints

- Masaüstü davranışı ve düzeni değişmez (İK-14): `App.svelte` ve masaüstünün kullandığı bileşenlerin dış davranışı aynı kalır; her PR'da `test.yml` (Linux + Windows `cargo test`, clippy, rustfmt, svelte-check, vitest) ve `android.yml` yeşil.
- Commit mesajları İngilizce, Conventional Commits. Commit öncesi `cargo fmt --all`. Repo merge commit kullanır.
- Renkler yalnız `--color-*` token'larıyla; simgeler Lucide; emoji simge yok (`src/theme/style-rules.test.ts`).
- Dokunmatik hedef en az 48×48 dp, token ile (`--size-touch`), sabit sayı ile değil (MOB-UI-004).
- Telefonda Asistan sekmesi M2'de gizli (MOB-UI-001: "WHERE the assistant is enabled"); model, model indirme ve ✦ akışı M3.
- Android'de model işi yalnız FGS'de ya da uygulama öndeyken; WorkManager yalnız modelsiz işler (bakım, tarama, alarmların yeniden kurulması, yedek) (İK-19). M2'deki hiçbir kapı modeli başlatmaz.
- Hiçbir Android bileşeni `android:process` almaz (MOB-PLT-010).
- `pla.db`, `cache.db`, modeller, loglar uygulamaya özel dahili depolamada, Android Auto Backup dışında (MOB-VLT-005).
- `USE_EXACT_ALARM` istenmez; `SCHEDULE_EXACT_ALARM` kullanıcı izniyle (İK-07, PLAY-13).
- Gerçek Obsidian vault'u hiçbir testte kullanılmaz; telefon testleri sentetik vault'la.
- İnternetten indirme (npm paketi, crate, Gradle bağımlılığı, SDK paketi) gerekirse önce boyutu söylenip Ayberk'ten onay alınır.

## Sıralama ve kapılar

| Task | Madde | Ne zaman başlar |
|---|---|---|
| 2.1–2.3 | M2a-3 kabuk | Hemen |
| 2.4–2.5 | M2a-2 depolama | M0 Task 0.7 (editör denemesi) sonucu "devam" olunca (R2 tetiklenirse kabuk Kotlin/Compose'a döner ve depolama ekranı da oraya yazılır) |
| 2.6 | M2a-4 editör | Task 0.7 sonucu "devam" olunca; IME düzeltmesi 0.7'nin bulduğu çözümü taşır |
| 2.7 | M2a-6 paylaşım | 2.1 sonrası |
| 2.8 | M2a-7 çok cihaz | Hemen (yalnız `pla-core` + küçük UI) |
| 2.9 | M2a-8 atomik yazma | 2.4 sonrası, telefonla (Ayberk'e sorulur) |
| 2.10 | M2a-9 Play | Belge kısmı ayrı thread'de (`docs/play/`); bu plan yalnız uygulama içi parçaları taşır |
| 2.11–2.14 | M2b-1, M2b-5 | M2a kabuğu birleştikten sonra |

`gen/android/` altındaki Kotlin dosyaları paralel Android thread'iyle çakışabilir: 2.4, 2.6, 2.7, 2.12, 2.13 başlamadan önce `main` güncellenir ve açık PR'lar kontrol edilir.

## Review Focus

1. **Telefonda uygulama arka plana gider ve dakikalar sonra geri gelir** (başka uygulamada not değişti, editörde kaydedilmemiş metin var): açık not önce kaydedilir, sonra öne gelişteki tarama çalışır; metin kaybolmaz, ağaç güncellenir. Test: Task 2.5 `rescan_on_resume_never_overwrites_the_open_note` + Task 2.2 `mobileShell` "visibilitychange hidden önce close çağırır".
2. **Android geri tuşu sekme geçmişi boşken basılır**: uygulama yalnız Bugün sekmesinin kökündeyken çıkar; başka sekmenin kökünde ise önce Bugün'e döner (MOB-UI-006). Test: Task 2.1 `back_from_another_tabs_root_goes_to_today`.
3. **Tüm dosyalara erişim izni uygulama açıkken ayarlardan kapatılır**: bir sonraki dosya işleminde `PermissionDenied` çökme değil MOB-VLT-007 ekranı getirir; `pla.db` dokunulmaz. Test: Task 2.5 `permission_denied_on_save_reports_storage_lost`.
4. **Aynı dakikada iki hatırlatıcı ve bir gün dönümü alarmı**: bildirimler gruplanır, her hatırlatıcı bir kez görünür; gün dönümü `roll` iki kez çalışsa da rutin görevi iki kez oluşmaz (MOB-NTF-007/008, deterministik kimlik). Test: Task 2.12 `next_alarms_twice_on_the_same_day_creates_routine_tasks_once`.
5. **Paylaşılan metin bugünün notu hiç yokken gelir ve uygulama kapalıdır**: not günlük şablondan oluşturulur, metin kaynak uygulama adı ve saatle eklenir, ikinci paylaşım ilkini ezmez. Test: Task 2.7 `two_shares_into_a_missing_daily_note_keep_both`.

---

## M2a — Mobil kabuk ve depolama

### Task 2.1: Platform seçimi ve mobil gezinme modeli [M2a-3]

**Files:**
- Create: `apps/desktop/src/lib/platform.ts`, `apps/desktop/src/lib/platform.test.ts`
- Create: `apps/desktop/src/lib/mobileNav.ts`, `apps/desktop/src/lib/mobileNav.test.ts`
- Modify: `apps/desktop/vite.config.ts` (`envPrefix: ["VITE_", "TAURI_ENV_"]`; Tauri CLI `TAURI_ENV_PLATFORM`'u derlemede verir)
- Modify: `apps/desktop/src/main.ts` (shell'e göre `App` ya da `MobileApp`; ikisi de dinamik `import()` ile, masaüstü paketine mobil kod girmesin)

**Interfaces:**
- Produces: `type Shell = "desktop" | "mobile"`; `function shellFor(platform: string | undefined, search: string): Shell` (`android`/`ios` → mobile; tarayıcıda `?shell=mobile` → mobile, mock ile önizleme için; diğerleri desktop)
- Produces: `type MobileTab = "today" | "notes" | "tasks" | "metrics"` (Asistan M3'te eklenir); `type Screen = { tab: MobileTab; note: string | null }`; `class TabHistory` → `current(): Screen`, `select(tab: MobileTab): Screen` (seçili sekmeye yeniden basmak o sekmenin köküne döner), `push(note: string): Screen`, `back(): Screen | "exit"`

- [ ] **Step 1: Failing tests** — `platform.test.ts`: `shellFor("android", "") === "mobile"`, `shellFor("ios", "")`, `shellFor("windows", "?shell=mobile") === "mobile"`, `shellFor(undefined, "") === "desktop"`, `shellFor("linux", "") === "desktop"`. `mobileNav.test.ts`: `back_inside_a_tab_returns_to_the_previous_note`, `each_tab_keeps_its_own_history` (Notlar'da iki not, Görevler'e geç, Notlar'a dön → ikinci not açık), `reselecting_the_active_tab_returns_to_its_root`, `back_from_another_tabs_root_goes_to_today`, `back_on_todays_root_exits`.
- [ ] **Step 2:** `npm test -- platform mobileNav` → FAIL.
- [ ] **Step 3:** Uygula. `main.ts`: `shellFor(import.meta.env.TAURI_ENV_PLATFORM, location.search)`; mobilde `<html data-shell="mobile">` koyar (CSS bunu kullanır).
- [ ] **Step 4:** `npm test`, `npm run check` → PASS; `npm run build` → masaüstü paketi `MobileApp` içermiyor (ayrı chunk).
- [ ] **Step 5:** Commit: `feat(mobile): pick the phone shell at start and model tab history`

### Task 2.2: `MobileApp.svelte` kabuğu ve dört sekme [M2a-3]

**Files:**
- Create: `apps/desktop/src/MobileApp.svelte` (başlangıç, sihirbaz, vault yok ekranı, üst çubuk, banner'lar, sekme gövdesi, alt sekme çubuğu, hızlı yakalama düğmesi)
- Create: `apps/desktop/src/lib/mobile/TopBar.svelte`, `TabBar.svelte`, `TodayTab.svelte`, `NotesTab.svelte`, `TasksTab.svelte`, `MetricsTab.svelte`
- Create: `apps/desktop/src/lib/mobileShell.ts`, `mobileShell.test.ts` (kabuğun saf kararları)
- Modify: `apps/desktop/src/theme/tokens.css` (`--size-touch: 48px`, `--size-tabbar`, güvenli alan değişkenleri `env(safe-area-inset-*)`), yalnız ekleme
- Modify: `apps/desktop/src/lib/i18n.ts` (`mobile.tab.*`, `mobile.capture` TR/EN)

**Interfaces:**
- Consumes: Task 2.1 `TabHistory`, `MobileTab`; mevcut `api` (`startup`, `listTree`, `openToday`, `workerStatus`, `onStatus`, `onTreeChanged`, `onTasksChanged`), bileşenler `Editor`, `ReminderBanner`, `ErrorBanner`, `Wizard`, `FileTree`, `SearchPanel`, `QuickOpen`, `Backlinks`, `TaskPanel`, `MetricsView`, `QuickMetric`, `Settings`, `RestoreDialog`
- Produces: `function tabsFor(assistantEnabled: boolean): MobileTab[]` (M2'de hep dört sekme; Asistan M3'te `"assistant"` ile genişler); `function captureTarget(todayRel: string): { path: string; at: "end" }`; `async function leaveNote(close: () => Promise<void>): Promise<boolean>` (kaydetme başarısızsa `false`, gezinme durur)

Sekme içerikleri (spec §11.2): **Bugün** — `api.openToday(lang)` notu `Editor`'de (günlük notta `DaySummary` editörün içinde zaten görünür) ve altında bugünün görevleri (`TaskPanel` bugün listesiyle). **Notlar** — `FileTree` + arama düğmesi (`SearchPanel` tam ekran) + `QuickOpen`; not seçilince tam ekran `Editor`, altta açılır sayfada `Backlinks`. **Görevler** — `TaskPanel` (inceleme kutusu ve rutinler kendi sekmelerinde). **Ölçümler** — `MetricsView` + `QuickMetric`. Graf ve hafıza (`recall`) telefonda yok (İK-09). Üst çubuk: logo/başlık, ayarlar düğmesi (`Settings` tam ekran). Hızlı yakalama düğmesi bugünün notunu sonunda açar (MOB-CAP-002).

- [ ] **Step 1: Failing tests** — `mobileShell.test.ts`: `tabsFor(false)` → `["today","notes","tasks","metrics"]`; `captureTarget("daily/2026-12-09.md")` → `{ path, at: "end" }`; `leaveNote` close hata atınca `false` döner ve hatayı yutmaz (çağırana iletir); `leaveNote` başarıyla `true`.
- [ ] **Step 2:** `npm test -- mobileShell` → FAIL.
- [ ] **Step 3:** Uygula. Sekme değişimi, not açma ve geri her zaman önce `leaveNote(() => editor.close())` (masaüstündeki "metin asla düşmez" kuralı); `visibilitychange` → `hidden` olunca da `editor.close()`. Sekme çubuğu düğmeleri `role="tab"`, `aria-selected`, en az `--size-touch`.
- [ ] **Step 4:** `npm test`, `npm run check` → PASS; `npm run dev` + `http://localhost:5173/?shell=mobile` (mock) 412×915 görünümde dört sekme açılıyor, ekran görüntüsü PR'a.
- [ ] **Step 5:** Commit: `feat(mobile): add the phone shell with Today, Notes, Tasks and Metrics tabs`

### Task 2.3: Geri tuşu ve kenardan kenara düzen [M2a-3, MOB-UI-006]

**Files:**
- Modify: `apps/desktop/src/MobileApp.svelte` (her `TabHistory` adımında `history.pushState`; `popstate` → `TabHistory.back()`; `"exit"` gelince geçmişe yeni durum eklenmez, WebView geri gidecek yer bulamaz ve Tauri etkinliği kapatır)
- Modify: `apps/desktop/src/lib/mobileNav.ts` (`toState(s: Screen)`, `fromState(x: unknown): Screen | null`)
- Test: `mobileNav.test.ts`

- [ ] **Step 1: Failing tests** — `state_round_trips_through_history` (`fromState(toState(s))` eşit), `unknown_state_is_ignored` (`fromState({})` → `null`).
- [ ] **Step 2:** FAIL → uygula → PASS.
- [ ] **Step 3:** Telefonda elle (Ayberk'e sorulur): Notlar'da iki not aç, geri → ilk not, geri → ağaç, geri → Bugün, geri → uygulama kapanır. Sistem çubukları içeriği örtmüyor (edge-to-edge, `enableEdgeToEdge` zaten `MainActivity.kt`'de).
- [ ] **Step 4:** Commit: `feat(mobile): let the back gesture walk each tab's history`

### Task 2.4: Depolama plugin'i ve ilk açılış ekranı [M2a-2, MOB-VLT-001, -005]

Ön koşul: Task 0.7 sonucu "devam".

**Files:**
- Create: `apps/desktop/src-tauri/plugins/pla-android-storage/` (Tauri mobil plugin'i: `android/src/main/java/StoragePlugin.kt`, `src/lib.rs`, `src/mobile.rs`, `build.rs`, `permissions/`)
- Modify: `apps/desktop/src-tauri/Cargo.toml` (`[target.'cfg(target_os = "android")'.dependencies] pla-android-storage = { path = "plugins/pla-android-storage" }`)
- Modify: `apps/desktop/src-tauri/gen/android/app/src/main/AndroidManifest.xml` (`MANAGE_EXTERNAL_STORAGE`; `android:allowBackup="false"` ve `dataExtractionRules` ile uygulama verisi yedek dışı)
- Create: `apps/desktop/src-tauri/src/mobile_storage.rs` (komutlar, `cfg(mobile)`; saf parçalar her platformda derlenip test edilir)
- Create: `apps/desktop/src/lib/mobile/StorageChoice.svelte`, `apps/desktop/src/lib/storageChoice.ts` (+ test)

**Interfaces:**
- Produces (Kotlin → Rust): `storage_status() -> { all_files: bool, documents_dir: String, app_dir: String }`, `request_all_files()` (`Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION` açar; dönüşte `storage_status` yeniden okunur)
- Produces (Rust): `pub enum StorageMode { Device, App }`; `pub fn vault_dir(mode: StorageMode, documents_dir: &Path, app_dir: &Path, name: &str) -> PathBuf` (Device → `documents_dir/<name>`, App → `app_dir/<name>`; varsayılan ad `PLA Vault`); komut `mobile_setup_vault(mode: StorageMode, lang: String) -> Result<VaultInfo, String>` (masaüstü `setup_vault` yolunu kullanır)
- Produces (TS): `function storageOptions(status: { all_files: boolean }): { mode: "device" | "app"; needsPermission: boolean }[]`

- [x] **Step 1: Failing tests** — Rust: `device_mode_puts_the_vault_under_documents`, `app_mode_puts_the_vault_under_the_app_dir`, `vault_dir_never_lands_in_the_data_dir_of_pla_db`. TS: izin varsa cihaz seçeneği `needsPermission: false`.
- [x] **Step 2:** FAIL → uygula → `cargo test -p pla-desktop mobile_storage`, `npm test` PASS; `cargo ndk -t arm64-v8a check -p pla-desktop` PASS.
- [x] **Step 3:** Mobil sihirbaz: dil → depolama seçimi (iki kart, fark cümlesi spec §6.2-2'deki uyarı) → vault. Uygulama deposu seçilince kalıcı uyarı banner'ı.
- [x] **Step 4:** Commit: `feat(android): choose device or app storage for the vault on first start`

Uygulandığı gibi (2026-12-10): App modunun klasörü `getExternalFilesDir(null)` (`/storage/emulated/0/Android/data/<paket>/files`): uygulamayla silinir, izin istemez, `pla.db`'nin durduğu özel `dataDir`'in dışındadır ve notlar USB ile bilgisayara kopyalanabilir. Telefonda denendi (2026-12-10, S25 FE): durum okuma, izinsiz Belgeler reddi (`needs_permission`), `../x` reddi, App modunda vault + karşılama notu ve kalıcı uyarı banner'ı. `pla-android-storage` her platformda bağımlılık (masaüstünde boş), `StorageStatus` tek tip kalsın diye; plugin yalnız Android'de kaydolur. Masaüstü sihirbazı telefona sığmıyordu (kaymayan pencerede ortalanmış sütun, yazılacak yol, model adımı): telefonun kendi sihirbazı `lib/mobile/MobileWizard.svelte` (dil → depolama → klasör adı → bitti), sistem çubukları arasında kayar, düğmeler altta sabit. Hoş geldin ekranındaki klasör seçici telefonda `content://` adresi verdiği için sihirbazın depolama adımına gider.


### Task 2.5: İzin geri alınması ve öne gelince tarama [M2a-2, MOB-VLT-003, -007, -008]

**Files:**
- Modify: `apps/desktop/src-tauri/src/mobile_storage.rs` (`storage_lost` hata kodu; `rescan_on_resume` komutu)
- Modify: `apps/desktop/src-tauri/src/watcher.rs` (`rescan_everything`'i komuttan çağrılabilir yap; davranış aynı)
- Create: `apps/desktop/src/lib/mobile/StorageLost.svelte`
- Test: `mobile_storage.rs` testleri, `crates/pla-core` tarama testi

**Interfaces:**
- Produces: `pub fn classify_io_error(e: &std::io::Error, mode: StorageMode) -> Option<&'static str>` (Device + `PermissionDenied` → `Some("storage_lost")`); komut `rescan_on_resume() -> Result<usize /* kuyruğa giren not */, String>`

- [x] **Step 1: Failing tests** — `permission_denied_on_save_reports_storage_lost`, `permission_denied_in_app_mode_is_an_ordinary_error`, `rescan_on_resume_never_overwrites_the_open_note` (açık notun diskteki hash'i değişmeden kalır; dış değişiklik FR-EXT-003 kuralıyla kuyruğa girer), `rescan_of_2000_unchanged_notes_takes_under_one_second` (masaüstünde ölçü olarak; telefonda Task 2.9'da tekrar).
- [x] **Step 2:** FAIL → uygula → PASS.
- [x] **Step 3:** `StorageLost` ekranı: neden açılamadığını söyler, "İzni yeniden ver" ve "Uygulama deposuna geç" (ikincisi notları taşımaz, yeni boş vault açar ve bunu açıkça söyler). `pla.db` hiçbir yolda silinmez ya da taşınmaz.
- [x] **Step 4:** `MobileApp` `visibilitychange` → `visible` olunca önce açık not kaydedilmiş olmalı (Task 2.2), sonra `rescan_on_resume`.
- [x] **Step 5:** Commit: `feat(android): survive revoked file access and rescan the vault on resume`

Uygulandığı gibi (2026-12-10): `rescan_on_resume` her notu yeniden kuyruğa koymaz: indeksleyici `Resume` komutuyla tüm vault'a boyut/zamana göre bakar (`index::sync_vault_changes`), yalnız değişen notları döner; bunlar izleyicinin kaçırdığı olaylar gibi `watcher::classify` + `watcher::apply`'dan geçer (PLA'nın kendi kayıtları sessiz kalır, dış değişiklik FR-EXT-003 bekleme süresiyle kuyruğa girer). Dönüş değeri kuyruğa giren not sayısı. `classify_io_error` yanında `storage_lost(root, status)` var: Belgeler'deki vault için izin kapalıysa ya da klasör okunamıyorsa `storage_lost`; sayfa `permission` ya da `storage_lost` hatası görünce `mobile_storage_lost` ile sorar ve StorageLost ekranını açar (açılışta vault okunamadığında da). "Uygulama deposuna geç" sihirbazı App modunda klasör adımından açar. Telefonda denenmedi.

### Task 2.6: Telefonda editör [M2a-4, MOB-UI-002, -003]

Ön koşul: Task 0.7 sonucu "devam"; IME düzeltmesi 0.7 README'sinde işe yarayan biçimiyle taşınır.

**Files:**
- Modify: `apps/desktop/src-tauri/gen/android/app/src/main/java/dev/ayberkcerit/pla/MainActivity.kt` (IME inset: `ViewCompat.setOnApplyWindowInsetsListener` ile `WindowInsetsCompat.Type.ime()` alt boşluğu kök görünüme padding)
- Create: `apps/desktop/src/lib/mdToolbar.ts`, `mdToolbar.test.ts`; `apps/desktop/src/lib/mobile/MarkdownToolbar.svelte`
- Create: `apps/desktop/src/lib/keyboard.ts`, `keyboard.test.ts`
- Modify: `apps/desktop/src/lib/Editor.svelte` (yalnız isteğe bağlı `toolbar` snippet'i / `view` erişimi; masaüstü çağrısı değişmez)

**Interfaces:**
- Produces: `type MdAction = "heading" | "bullet" | "checkbox" | "link"`; `function applyMd(doc: string, from: number, to: number, action: MdAction): { doc: string; from: number; to: number }` (satır başı önekleri aç/kapa; `link` seçimi `[[…]]` içine alır, seçim yoksa `[[` ekler ve tamamlamayı açar); `function keyboardOpen(innerHeight: number, viewportHeight: number): boolean` (fark ≥ 150 px)

- [x] **Step 1: Failing tests** — `heading_toggles_on_and_off`, `bullet_on_a_checkbox_line_replaces_the_prefix`, `checkbox_keeps_turkish_text_intact` (`"ığşçöü İ"`), `link_wraps_the_selection`, `keyboard_is_open_when_the_viewport_shrinks_by_150px`.
- [x] **Step 2:** FAIL → uygula → PASS.
- [x] **Step 3:** Klavye açıkken (`visualViewport` resize) sekme çubuğu ve hızlı yakalama düğmesi gizlenir, araç şeridi klavyenin üstünde durur.
- [ ] **Step 4:** Telefonda MOB-UI-002/-003 kontrol listesi (0.7 README'deki liste) Gboard ve Samsung Keyboard'da yeniden; sonuç PR açıklamasına.
- [x] **Step 5:** Commit: `feat(mobile): keep the editor above the keyboard and add a Markdown toolbar`

Uygulandığı gibi (2026-12-10): M0 0.7 denemesi Samsung Klavye ile 7 maddenin tamamından geçti (PR 48), yedek editör (R2) gerekmedi. **Gboard denenmedi** (telefonda kurulu değil): Step 4'ün Gboard yarısı açık. Kök görünüm yalnız klavye kadar doldurulur; denemedeki gibi sistem çubukları da doldurulup tüketilmez, çünkü kabuk üst/alt boşluğu kendi `--safe-top`/`--safe-bottom` değerleriyle verir. Klavye açıkken alt sistem çubuğunun payı sayfaya geçmez (klavye onu zaten örter). Sayfa klavyeyle birlikte küçüldüğü için `keyboardOpen` iki yüksekliği değil, aynı genişlikte görülen en uzun yüksekliği karşılaştırır (`KeyboardWatch`).

### Task 2.7: Paylaşım ve kısayollar [M2a-6, MOB-CAP-001…003]

**Files:**
- Create: `crates/pla-core/src/capture.rs` (+ `lib.rs`'de `pub mod capture`)
- Modify: `apps/desktop/src-tauri/gen/android/app/src/main/AndroidManifest.xml` (`ACTION_SEND` `text/plain` intent-filter; `res/xml/shortcuts.xml`: "Yeni not", "Bugün")
- Modify: `MainActivity.kt` (gelen intent'i ve kısayolu `pla://share?…` / `pla://today` olayına çevirir; `onNewIntent` dahil)
- Create: `apps/desktop/src-tauri/src/capture_cmds.rs` (`share_capture(text, source_app) -> Result<String /* note rel */, String>`)
- Modify: `apps/desktop/src/MobileApp.svelte` (olayları dinler: today → Bugün sekmesi; new → Notlar'da yeni not; share → kaydedip Bugün)

**Interfaces:**
- Produces: `pub fn capture_line(text: &str, source_app: Option<&str>, at: DateTime<FixedOffset>, lang: Lang) -> String` (`- 14:32 · <kaynak>: <metin>`; çok satırlı metin girintili alt satırlar olur); `pub fn append_capture(vault: &Path, note_rel: &str, line: &str) -> std::io::Result<()>` (`fs_atomic::write_atomic` ile, not yoksa çağıran günlük şablondan oluşturur)

- [x] **Step 1: Failing tests** — `capture_line_has_time_and_source`, `capture_without_source_omits_it`, `multiline_share_is_indented`, `two_shares_into_a_missing_daily_note_keep_both`, `capture_appends_after_a_note_without_trailing_newline`.
- [x] **Step 2:** FAIL → uygula → `cargo test -p pla-core capture` PASS.
- [x] **Step 3:** Ayarlar: "Paylaşılanlar nereye" (bugünün notu / `inbox/`) — masaüstü ayar dosyasına `capture_target` alanı, varsayılan bugünün notu.
- [ ] **Step 4:** Telefonda: tarayıcıdan metin paylaş → uygulama açılır, Bugün'de satır görünür; uzun basma kısayolları çalışır.
- [x] **Step 5:** Commit: `feat(android): append text shared from other apps to today's note`

Uygulandığı gibi (2026-12-10): Paylaşım ve kısayollar `pla://` olayı olarak değil, `pla-android-storage` plugin'inde kuyruk olarak taşınır: plugin `load` ve `onNewIntent`'te intent'i okur (`ACTION_SEND text/*` ya da kısayolların `pla://today` / `pla://new` VIEW intent'i), sayfa `mobile_take_captures` ile alır (açılışta ve her öne gelişte). Böylece uygulama kapalıyken gelen paylaşım sayfa yüklenmeden kaybolmaz ve olay dinleyicisi izni gerekmez. MainActivity değişmedi. Kısayol intent'leri MainActivity'yi açıkça adlandırır, `pla://` için intent-filter yok (başka uygulama gönderemez). Kaynak uygulama adı `Activity.referrer`'dan okunur. `capture_line`'da `lang` parametresi yok (biçim dilden bağımsız). Ayar: `capture_target` (`today` / `inbox`; inbox'ta `Paylaşılanlar.md` / `Shared.md`), yalnız telefonun Genel ayarlarında görünür. Step 4 (telefonda deneme) Ayberk'te.

### Task 2.8: Çok cihaz algılama [M2a-7, MOB-VLT-006]

**Files:**
- Modify: `crates/pla-core/src/device.rs`
- Modify: `crates/pla-core/src/settings.rs` (`notes_only: bool`, varsayılan `false`)
- Create: `apps/desktop/src/lib/mobile/OtherDeviceBanner.svelte`
- Modify: `apps/desktop/src-tauri/src/commands.rs` (`startup` yanıtına `other_devices: Vec<Heartbeat>`)

**Interfaces:**
- Consumes: mevcut `device::heartbeats(vault_root)`, `Device::short_id()`
- Produces: `pub fn other_devices(vault_root: &Path, own_id: &str) -> Vec<Heartbeat>` (`.pla/devices/` altındaki başka kimlikler; `.pla/sync/<id>` klasörü olan ama kalp atışı olmayan cihaz da sayılır, adı "bilinmeyen cihaz")

- [x] **Step 1: Failing tests** — `own_heartbeat_is_not_another_device`, `a_second_heartbeat_is_reported`, `a_sync_folder_without_heartbeat_counts_as_a_device`, `notes_only_defaults_to_off`.
- [x] **Step 2:** FAIL → uygula → `cargo test -p pla-core device` PASS.
- [x] **Step 3:** Banner: "Bu vault başka bir PLA cihazında da açılıyor; senkron gelene kadar çift görev ve çift hatırlatıcı olabilir." Seçenek: "Yalnız notlar" (çıkarım ve hatırlatıcılar kapalı) / "Yine de devam". Seçim ayara yazılır, banner bir daha sorulmaz; ayarlardan değiştirilebilir. Masaüstünde bu banner yok (masaüstü davranışı değişmez).
- [x] **Step 4:** Commit: `feat(mobile): warn when the vault is used by another PLA device`

> Uygulandı (2026-12-10): `startup` alanı yerine ayrı `other_devices` komutu (sihirbazdan ya da vault değişince açılan vault için de aynı yol); "bir daha sorulmaz" için ikinci ayar `other_device_answered`. "Yalnız notlar" bugün çıkarımı oturum başında kapatır (yeniden açılışta geçerli); hatırlatıcı tarafını M2b alarm plugin'i (Task 2.13) `notes_only`'den okur.

### Task 2.9: Atomik yazma ve tarama telefonda [M2a-8, NFR-MOB-REL-001, MOB-VLT-004, -008, -009]

**Files:**
- Create: `crates/pla-core/tests/atomic_kill.rs` (`#[ignore]`; `PLA_ATOMIC_DIR` ortam değişkeniyle verilen dizinde çalışır)
- Create: `research/mobile-spike/atomic-test.sh` (test ikilisini `cargo ndk -t arm64-v8a test --no-run` ile derler, `adb push`, iki modda çalıştırır: `/sdcard/Documents/pla-atomic` (FUSE) ve `/data/local/tmp/pla-atomic`; her turda yazma sırasında `kill -9`)

- [x] **Step 1:** Test: alt süreç 1 MB'lık iki içerik arasında 500 kez `write_atomic` yapar; ana süreç rastgele 1–50 ms'de `SIGKILL` atar; her ölümden sonra dosya ya eski ya yeni içerikle bayt bayt aynı, `.tmp` artığı bir sonraki yazmada temizleniyor.
- [x] **Step 2:** Masaüstü Linux'ta `cargo test -p pla-core --test atomic_kill -- --ignored` PASS.
- [x] **Step 3:** Telefonda iki modda (Ayberk'e sorulur) PASS; 2 000 notluk sentetik vault'ta değişiklik yokken tarama süresi ölçülür (hedef ≤ 1 s); sonuç `research/mobile-spike/RESULTS.md`'ye bir bölüm.
- [x] **Step 4:** Commit: `test(android): verify atomic note writes on shared and app storage`

> Uygulandı (2026-12-10): `write_atomic` bir klasördeki süreç içi ilk kayıtta önceki süreçlerin `.tmpXXXXXX` kopyalarını siler (süreç başına tek PLA, MOB-PLT-010). Telefonda (SM-S731B) iki klasörde 200/200 öldürmede not tam kaldı; değişmemiş 2 000 not taraması FUSE'ta 52–85 ms, uygulama deposunda 27–28 ms (`research/mobile-spike/RESULTS.md`).

### Task 2.10: Play için uygulama içi parçalar [M2a-9]

Gizlilik politikası, Data safety, Health apps ve `MANAGE_EXTERNAL_STORAGE` beyan metinleri ayrı Play thread'inde `docs/play/` altında yazılır; geliştirici hesabını Ayberk açar. Bu task yalnız uygulamanın kendisine düşenleri yapar.

**Files:**
- Modify: `apps/desktop/src/lib/Settings.svelte` "Gizlilik ve veri" bölümü (gizlilik politikası bağlantısı, NFR-SEC-007, iki kabukta da; telefonda `settings.privacy.statement` yerine "bu telefonda" diyen `settings.privacy.statement.mobile`)
- Modify: `apps/desktop/src-tauri/tauri.conf.json` (`version` ve Android `versionCode` sürüm betiğinden)
- Modify: `.github/workflows/android.yml` (imzasız release AAB'yi artifact olarak yükle; imzalama ve Play yüklemesi M4)

- [ ] **Step 1:** Gizlilik bölümüne bağlantı ve mobil cümle; i18n TR/EN; `npm test` PASS (i18n testleri iki dilde aynı anahtarları ister).
- [ ] **Step 2:** CI'da `npm run tauri android build -- --aab --target aarch64` adımı yeşil, AAB < 100 MB.
- [ ] **Step 3:** Ayberk iç test kanalına ilk AAB'yi elle yükler; 12 testçi listesi hazırsa kapalı test başlar (M2a çıkış ölçütü).
- [ ] **Step 4:** Commit: `build(android): produce a release bundle and link the privacy policy`

**M2a çıkış ölçütü:** Task 2.1–2.10 birleşti; MOB-VLT-001…009, MOB-UI-001…004, -006, MOB-CAP-001…003 testleri ya da gösterimleri geçti; Play kapalı test başladı.

---

## M2b — Hatırlatıcılar ve başsız kapılar

### Task 2.11: Süreç başına tek oturum [M2b-1, MOB-PLT-007, -008, -009]

**Files:**
- Create: `apps/desktop/src-tauri/src/session.rs`
- Modify: `apps/desktop/src-tauri/src/commands.rs` (`AppState.session` yerine `session::shared()`; masaüstünde tek süreç olduğu için davranış aynı)
- Test: `session.rs` testleri

**Interfaces:**
- Produces: `pub fn shared() -> &'static Mutex<Option<Session>>` (`static SESSION: OnceLock<Mutex<Option<Session>>>`); `pub fn open_if_needed(paths: &SessionPaths, now: DateTime<FixedOffset>) -> Result<(), String>` (oturum varsa dokunmaz; yoksa `recovery::before_open`'ı süreç başına bir kez çağırıp açar); `pub struct SessionPaths { pub data_dir: PathBuf, pub vault: PathBuf }`

- [x] **Step 1: Failing tests** — `two_openers_share_one_session` (iki thread aynı anda `open_if_needed` → tek `Session`, tek DB yazma bağlantısı), `before_open_runs_once_per_process` (sayaçlı sahte), `open_while_a_session_exists_does_not_restore_pla_db`.
- [x] **Step 2:** FAIL → uygula → `cargo test -p pla-desktop session` PASS; tüm masaüstü testleri aynı sayıda PASS.
- [x] **Step 3:** Commit: `refactor(desktop): keep one session per process for every entry point`

> Uygulandı (2026-12-10): `SESSION` bir `OnceLock` değil `static Mutex<Option<Session>>` (Mutex::new const); `AppState.session` aynı nesneye `&'static` başvuru, komutlar değişmedi. Oturum artık pencere istemiyor: olaylar `session::emit` ile gider, pencere `attach_ui` ile sonradan bağlanır; pencere yokken model ve gömme modeli kurulmaz (M2'de telefonda model yok, pencere sonradan gelince modelin nasıl katılacağı M3'te). `SessionPaths.data_dir` yerine `app_root` (veri dizini vault'tan türetiliyor). Ek: `session::hold_closed()` geri yükleme ve vault değişiminde oturum boşken başsız bir kapının `pla.db`'yi açmasını engeller (MOB-PLT-009); `begin` de `open_in` üzerinden açar. Kendi kayıtların listesi (`self_writes`) süreç başına tek.

### Task 2.12: JNI başsız kapıları [M2b-1, MOB-PLT-003, -004]

**Files:**
- Create: `apps/desktop/src-tauri/src/headless.rs` (`cfg(target_os = "android")` JNI sarmalayıcıları + her platformda derlenen saf `gate_*` fonksiyonları)
- Modify: `apps/desktop/src-tauri/Cargo.toml` (`jni` crate, Android hedefinde; indirme boyutu önce sorulur)
- Create: `apps/desktop/src-tauri/gen/android/app/src/main/java/dev/ayberkcerit/pla/Headless.kt` (`System.loadLibrary("pla_desktop_lib")`, `external fun` bildirimleri; vault yolu ve veri dizini `SharedPreferences`'tan)

**Interfaces:**
- Consumes: Task 2.11 `open_if_needed`, `shared()`; `routines::roll(conn, today, now)`; `reminders` modülü
- Produces: `pub fn gate_run_pending_jobs(budget: Duration, allow_model: bool) -> JobsReport` (M2'de Android hep `allow_model = false`: bakım, tarama, yedek; model işi kuyrukta kalır, İK-19); `pub fn gate_reminder_action(task_id: &str, action: ReminderAction, now) -> Result<(), String>` (`Done` / `Snooze10`); `pub fn gate_next_alarms(horizon: Duration, now) -> Vec<Alarm>` (önce `roll`, sonra bekleyen `notify_at`'ler; `pub struct Alarm { task_id: String, at: DateTime<FixedOffset>, title: String }`); JNI adları `Java_dev_ayberkcerit_pla_Headless_runPendingJobs` vb., dönüşler JSON string

- [x] **Step 1: Failing tests** — `next_alarms_rolls_routines_first` (bugünün rutin görevi yokken çağrı → görev ve alarmı var), `next_alarms_twice_on_the_same_day_creates_routine_tasks_once`, `reminder_done_marks_the_task_without_ui`, `snooze_moves_notify_at_by_ten_minutes`, `run_pending_jobs_without_model_leaves_extraction_queued`, `a_job_killed_midway_resumes_without_duplicate_items` (kuyruk kirası, migrasyon 011).
- [x] **Step 2:** FAIL → uygula → `cargo test -p pla-desktop headless` PASS; `cargo ndk -t arm64-v8a check -p pla-desktop` PASS.
- [x] **Step 3:** Commit: `feat(android): open the session from background components without the web view`

> Uygulandı (2026-12-10): kapılar `&mut Connection` üzerinde saf fonksiyon (`next_alarms`, `reminder_action`, `run_pending_jobs`), `gate_*` sarmalayıcıları süreç oturumunu açıp onlara verir. Farklar: `Alarm.at` `DateTime` değil yerel dakika metni (`YYYY-MM-DDTHH:MM`, `notify_at` gibi); Android onu o anki saat diliminde anına çevirir, saat dilimi değişince yalnız alarmlar yeniden kurulur. `run_pending_jobs` M2'de `budget`/`allow_model` almıyor: yalnız günlük bakım (yedek + budama, `scheduler::maintain` ortak), çıkarım kuyrukta bekler. Vault yolu `SharedPreferences`'tan değil `settings.json`'dan; Kotlin yalnız `Context.getDataDir()`'i verir (Tauri'nin `app_data_dir`'i), Rust pencere yokken `APPDATA`'yı oraya kurar. `notes_only` açıkken `next_alarms` boş döner (MOB-VLT-006). `jni` 0.21 Tauri'nin Android çalışma zamanıyla zaten geliyordu, indirme olmadı. Kotlin derlemesi CI'daki APK adımında.

### Task 2.13: Alarm plugin'i [M2b-5, MOB-NTF-001…008]

**Files:**
- Create: `apps/desktop/src-tauri/gen/android/app/src/main/java/dev/ayberkcerit/pla/alarms/` (`AlarmScheduler.kt`, `ReminderReceiver.kt` (gösterir, gruplar), `ActionReceiver.kt` (Done/Snooze → `Headless.reminderAction`), `RescheduleReceiver.kt` (`BOOT_COMPLETED`, `TIMEZONE_CHANGED`, `TIME_SET`, `MY_PACKAGE_REPLACED` → `Headless.nextAlarms` → yeniden kur), `DayChangeReceiver.kt` (her gün 00:05))
- Modify: `AndroidManifest.xml` (`SCHEDULE_EXACT_ALARM`, `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED`; receiver'lar, hiçbiri `android:process` almaz)
- Modify: `apps/desktop/src-tauri/src/scheduler.rs` (Android'de `Notifier::reminder`/`missed` bildirim göstermez; tek kaynak `AlarmManager`, MOB-NTF-007)
- Create: `apps/desktop/src/lib/mobile/AlarmPermission.svelte` (exact alarm izni yoksa etkisini anlatır, ayara götürür; izin yoksa inexact `setWindow` ile devam)

- [x] **Step 1: Failing tests (Rust)** — `android_notifier_shows_nothing` (`cfg(test)` sahte platformla), `missed_reminders_are_listed_once_on_next_start` (FR-TSK-016 aynen). **Kotlin birim testleri** (`app/src/test/`, Robolectric yok, saf sınıflar): `alarms_in_the_same_minute_share_one_group`, `inexact_window_is_used_without_permission`.
- [x] **Step 2:** FAIL → uygula → `cargo test`, `./gradlew :app:testDebugUnitTest` PASS.
- [x] **Step 3:** `POST_NOTIFICATIONS` ilk açılışta değil, ilk hatırlatıcılı görev kaydedilince açıklamayla istenir (MOB-NTF-005).
- [x] **Step 4:** Telefonda (Ayberk'e sorulur): uygulamayı `am force-stop` ile kapat, 2 dk sonraya hatırlatıcı → bildirim gelir; Done uygulamayı açmadan görevi kapatır; telefonu yeniden başlat → bekleyen alarm yine gelir; saat dilimini değiştir → alarm doğru yerel saatte.
- [x] **Step 5:** Commit: `feat(android): deliver reminders with AlarmManager while the app is closed`

> Uygulandı (2026-12-10): aynı anda tek hatırlatıcı alarmı kurulur, en yakın hatırlatıcıya; çalınca `ReminderReceiver` `Headless.takeDueReminders` ile o an vadesi gelenleri alır (her biri `notified_at` ile işaretlenir, bir kez gösterilir; aynı dakikadakiler bir grup), sonra bir sonrakini kurar. Bu sayede silinen/taşınan görevin eski alarmı boş çalar, iptal listesi tutulmaz. `DayChangeReceiver` ayrı sınıf değil: `RescheduleReceiver` `DAY_CHANGE` eylemini de karşılar (00:05, pencereli). Android'de masaüstü zamanlayıcısı hatırlatıcı göstermez (`Scheduler::with_alarm_manager`); her 30 s'de yaklaşan alarmlar değiştiyse `pla-android-alarms` plugin'iyle `REARM` yayını gönderir; uygulama arka plana geçerken (`onStop`) de kurulur. Bildirim metinleri Rust'tan PLA'nın dilinde gelir. İzinler: `pla-android-alarms` plugin'i (`alarm_status`, `request_notification_permission`, `open_exact_alarm_settings`); `AlarmPermission.svelte` ilk hatırlatıcı varken bir kez sorar (önce bildirim, sonra tam saatli alarm), "Şimdi değil" de cevap sayılır. Plandaki `android_notifier_shows_nothing` yerine `android_scheduler_leaves_reminders_to_the_alarms` ve `the_phone_hears_of_changed_alarms_once`; `missed_reminders_are_listed_once_on_next_start` masaüstünde zaten var. Kotlin birim testleri (`AlarmPlanTest`) CI'da APK'dan sonra `testUniversalDebugUnitTest` ile koşar.

> Telefon denemesi (SM-S731B, 2026-12-10, tam saatli alarm izni yokken): `am force-stop` yerine `am kill` kullanıldı, çünkü force-stop Android'de uygulamanın bütün alarmlarını siler ve kullanıcı uygulamayı yeniden açana kadar alıcıları durdurur; kullanıcının uygulamayı kapatması bu değildir. Uygulama kapalıyken iki hatırlatıcı (19:25, 19:26) aynı alarmda, pencere içinde 19:30'da ikisi birden geldi. Bildirimdeki Tamamlandı görevi arayüz açılmadan kapattı (`status=done`) ve bildirimi kaldırdı, 10 dk ertele alarmı 19:41'e taşıdı. Yeniden başlatmadan sonra `RescheduleReceiver` alarmı kilit açılınca yeniden kurdu, bildirim geldi; kaçırılmış alarm pencerenin sonunda (≈5–10 dk sonra) geliyor. Saat dilimi değişince ilk denemede alarm eski dilimin saatinde kaldı: `TIMEZONE_CHANGED` geldiğinde sürecin varsayılan dilimi henüz eskiydi. Düzeltme: alıcı dilimi yayının `time-zone` ekinden alır (`AlarmPlan.zoneOf`); düzeltmeden sonra İstanbul ↔ Londra geçişlerinde 20:15 hatırlatıcısı iki dilimde de 20:15'e kuruldu. Bildirim izni kartı ilk hatırlatıcılı görevden sonra çıktı, izin verilince tam saatli alarm kartına geçti.

### Task 2.14: Eşzamanlılık ve manifest denetimi [M2b, MOB-PLT-007, -008, -010]

**Files:**
- Create: `apps/desktop/src-tauri/gen/android/app/src/androidTest/java/dev/ayberkcerit/pla/OneSessionTest.kt`
- Create: `apps/desktop/scripts/check-manifest.mjs` (+ `check-manifest.test.mjs`)
- Modify: `.github/workflows/android.yml` (manifest denetimi her PR'da; enstrümantasyon testi gece/sürüm öncesi emülatörde, model kapalı)

- [ ] **Step 1: Failing tests** — `check-manifest.test.mjs`: `android:process` içeren manifest reddedilir; `USE_EXACT_ALARM` içeren reddedilir; mevcut manifest geçer. `OneSessionTest`: arayüz açıkken `ReminderReceiver`, `ActionReceiver` ve bir `run_pending_jobs` aynı anda tetiklenir → çift görev öğesi 0, çift bildirim 0, `llama` süreci 0.
- [ ] **Step 2:** FAIL → uygula → `node --test scripts/check-manifest.test.mjs` PASS; emülatörde `./gradlew connectedDebugAndroidTest` PASS.
- [x] **Step 3:** Commit: `test(android): check one session and one model process under concurrent entry points`

> Uygulandı kısmen (2026-12-10): manifest denetimi (`check-manifest.mjs`, vitest ile `check-manifest.test.mjs`; `android:allowBackup="false"` kuralı da eklendi) her PR'da Android işinin ilk adımı. Eşzamanlılık testi emülatörde değil, gerçek kapılar üzerinden Rust bütünleşik testi olarak her PR'da koşuyor: `tests/one_session.rs` (`concurrent_entry_points_share_one_session`: gün dönümü, yeniden kurma, iki alarm çalışı, bildirimden Done ve bir arka plan işi aynı anda → rutin görevi 1, her hatırlatıcı bir kez, model çalışmıyor; 30 tekrarda kararlı). `OneSessionTest.kt` enstrümantasyon testi ve gece emülatör işi açık kaldı: emülatör görüntüsü indirme ister (onay gerekir) ve Kotlin alıcılarının uçtan uca kısmı Task 2.13'ün telefon denemesinde görülecek.

**M2b çıkış ölçütü:** MOB-NTF-001…008 ve MOB-PLT-003, -004, -007…010 testleri geçti; "UI + alarm + worker aynı anda" testinde çift öğe/bildirim 0.
