# PLA Mobil M6 Uygulama Planı (M6a zemin ve widget · M6b hafıza ve anlamsal arama · M6c PDF ve graf)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Telefonu günlük kullanımda masaüstünün yanında tam bir uç yapmak: bugünün görevleri ana ekranda (widget), telefonda söylenen kişisel bilgiler ortak hafızada, PDF'ler paylaş menüsünden nota, notların grafı dokunmatik ekranda. Anlamsal arama telefona yalnız ölçüm kazancını gösterirse girer.

**Architecture:** Önce zemin: telefonda bugün izinsiz ya da yanlış koşulda çalışan arka plan işleri düzeltilir (6.1, 6.2). Widget, Kotlin `RemoteViews` ile çizilir ve verisini yeni bir başsız JNI kapısından alır; model ve WebView gerekmez. Hafıza yazımı M5'in senkron makinesini kullanır: yazar olmayan cihaz önerisini yeni bir senkron tabloya (`memory_inbox`) koyar, yazar cihaz dosyaya işleyip satırı siler. PDF, masaüstündeki `pla_core::pdf` ile aynı kod; Android'e yalnız `libpdfium.so` ve dosya yoluyla teslim eklenir. Graf, var olan `GraphView.svelte`'in dokunmatik uyarlamasıdır.

**Tech Stack:** Rust stable (pla-core, Tauri 2.13 kabuğu, `jni` 0.21, rusqlite 0.43, pdfium-render 0.9.7), Kotlin 2 (Android SDK 36, minSdk 30, `RemoteViews`), Svelte 5 + Vitest 5, d3-force (mevcut). Yeni crate, npm paketi ya da Gradle bağımlılığı yok.

**Spec:** `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` v1.1 (§1.3, §2.3, §7.3, §8.2, §9.5, §11.2, §12.1 MOB-PLT-008, §13, §18 M6 satırı, Ek A). Spec M6 için yalnız aday listesi verir; gereksinimler bu planda tanımlanır ("Yeni gereksinimler") ve her task kendi gereksinim satırını PR'ında spec'e işler; 6.10 yalnız özet bölümleri günceller. Üst plan: `2026-11-23-pla-mobile-android.md`. Önceki aşama: `2026-12-21-pla-mobile-m5.md`.

## Kapsam önerisi

| Aday (spec §18) | Öneri | Gerekçe |
|---|---|---|
| Widget | **M6a** | Her gün kullanılır, model istemez, indirme istemez |
| Hafıza (`recall`) | **M6b** | Telefon hafızayı zaten okuyor; eksik olan yazma: senkron açıkken telefonda söylenen bilgi bugün kayboluyor (bkz. Bulgular 2) |
| Embedding (anlamsal arama) | **M6b, ölçüm kapısıyla** | Eldeki ölçümde kazancı küçük: bağ genişletmesiyle kelime araması 20/22, hibrit 21/22 (`research/retrieval-eval/RESULTS.md`). Bedeli 334 MB indirme ve ikinci model süreci |
| PDF | **M6c** | Dönüştürme kodu hazır ve model istemiyor; ders notu gibi dosyalar telefona geliyor |
| Graf | **M6c** | Bileşen hazır; yalnız dokunma işi. En düşük günlük değer, bu yüzden sonda |
| Haftalık raporun telefonda üretimi | **M6a, 6.1 içinde** | Kod zaten çalışıyor (PR #67); yalnız koşulu düzelir |
| Play AI pack | Dışarıda | Play hesabı yok. Paket sınırı 1,5 GB (sıkıştırılmış), model 3,04 GB: en az 3 parça gerekir. M4'ün Play kısmıyla ele alınır |
| Uygulama kilidi (MOB-PRV-003, spec'te v1.1, öncelik D) | Dışarıda | Düşük öncelik; istenirse ayrı küçük iş |
| Silinenler için çöp listesi (§9.4, v1.1 adayı) | Dışarıda | Silme bugün de geri alınabiliyor (tost); ayrı istek olarak ele alınır |
| Telefonda asistanın notlara öneri yazması (§9.5) | Dışarıda | Telefon asistanı araçsız kısa istemle çalışıyor; önce hafıza yazımı oturmalı |
| Tablet, Wear OS, iOS | Dışarıda | Ayrı ürün kararları. iOS süreç içi model motoru gerektirir (§5.4), `llama-server` yolu orada çalışmaz |

## Bulgular (kod okuması, 2026-12-22, `main` 364f19e)

Plan yazılırken ve denetimde kodda doğrulandı, telefonda denenmedi. İlki süren M5 denemesini (5.12) de ilgilendirir.

1. **İki cihaz da hafıza dosyasına yazabilir.** M5'in tek yazar kuralı yalnız konuşmadan öğrenmede soruluyor (`worker.rs:1196`). Notlardan durum çıkaran `infer` (`worker.rs:995`) sormuyor; iki cihaz aynı `memory/` durum dosyasını yazarsa Syncthing çakışma kopyası üretir.
2. **Telefonda söylenen kişisel bilgi neredeyse hiç öğrenilmiyor.** İki ayrı neden var. (a) Hafıza adımı cevaptan 60 sn sonra başlıyor (`CONVERSATION_QUIET`), ama model de 60 sn boşta kalınca kapanıyor (`MODEL_IDLE_AFTER`) ve `tick` önce çalışıyor; model kapalıysa `remember_queued` hemen dönüyor (`worker.rs:32,122,653-656,1169`). Yalnız sonradan bir not modeli yeniden açarsa çalışıyor; kuyruk bellekte olduğu için süreç ölünce kayboluyor. (b) Senkron açıkken telefon yazar değilse sonuç `continue` ile atılıyor (`worker.rs:1196`).
3. **Telefonun "boşta" ve "prizde" bilgisi yanlış.** `MobileApp.svelte` `user_active` göndermiyor, bu yüzden boşta süre süreç açılışından sayılıyor; `on_ac_power` Android'de hep `true` (`platform/desktop.rs:117`). Sonuç: PLA öndeyken açılıştan 5 dakika sonra günlük özetler ve hafıza çıkarımı, 1 dakika sonra haftalık rapor, pilde ve kullanıcı yazarken başlayabilir.
4. **Embedding telefonda kapalı değil.** Dil modeli inince EmbeddingGemma da iniyor (334 MB, `model_cmds.rs:202`), kullanıcıya gösterilen boyutta yok ve ölçülü ağda da sürüyor. Dizinleyici onu `ModelPermit`'e sormadan çalıştırıyor (`indexer.rs:32`); sohbet modeli ayaktayken ikinci `llama-server` açılabilir (MOB-PLT-008 ihlali).
5. **Telefonda PDF ve resim ekleme hiç çalışamaz.** Tauri Android'de ham gövde taşımaz (`InvokeBody::Raw` hiç gelmez, tauri 2.13 `ipc/mod.rs:55`); `save_image` yalnız `Raw` kabul ediyor. `import_pdf` telefonda her zaman `no_pdfium` dönen bir taslak (`media_cmds.rs:123`); gerçeği konsa aynı `Raw` engeline takılırdı. Asistan panelindeki ataç düğmesi telefonda görünüyor ve hata veriyor.

## Yeni gereksinimler

| Kimlik | Tür | Gereksinim | Önc. | Doğr. | Task |
|---|---|---|---|---|---|
| MOB-BG-009 | U | The phone shall start daily summaries, memory inference and the weekly report by itself only while it is charging and model work is permitted (İK-19), and either PLA is in front and untouched for 1 minute or the foreground service is running. | Y | T | 6.1 |
| MOB-SYN-011 | U | With sync on, only the writer device shall write memory lines that PLA produces (conversation, inference, Undo). Files the user edits or opens by hand are theirs. | Y | T | 6.1, 6.4 |
| MOB-WDG-001 | O | WHERE the user places the Today widget, the system shall show today's and overdue open tasks (as many as fit, at most 5, then a count of the rest) without starting the web view or a model. | Y | T | 6.3 |
| MOB-WDG-002 | E | WHEN the user taps a task's check on the widget, the system shall complete it without opening the app and keep the last completed task on the widget until the day changes, so a second tap reopens it. | Y | T | 6.3 |
| MOB-WDG-003 | U | The widget shall be drawn again whenever PLA leaves the front, the foreground service ends, a reminder is shown or answered, the day changes, the device boots or the user taps refresh; it shall set no periodic wake-up. | Y | T | 6.3 |
| MOB-MEM-001 | E | WHEN a device that is not the writer learns something from the conversation, the system shall hand it to the writer device through the sync log, and the writer shall add it to the memory files once. | Y | T | 6.4 |
| MOB-MEM-002 | S | WHILE such a line waits for the writer, the device it was said on shall already use it in new conversations. | O | T | 6.5 |
| MOB-MEM-003 | O | WHERE semantic search is enabled on a class A phone, the system shall never stop a running chat model to compute a vector, and shall answer from keyword search when the vector is not available. | Y | T | 6.7 |
| MOB-PDF-001 | E | WHEN a PDF is shared to PLA or picked on the phone, the system shall save it under `attachments/`, its text under `sources/`, and open the new note. | O | T | 6.8 |
| MOB-GRF-001 | O | WHERE the user opens the graph on the phone, the system shall support pinch, pan, and select-then-open by touch, and shall stop the layout when the graph is not visible. | D | T | 6.9 |

## Global Constraints

- Masaüstü davranışı, bir task açıkça söylemedikçe değişmez. Her PR'da `test.yml` (Linux + Windows `cargo test`, clippy, rustfmt, svelte-check, vitest) ve `android.yml` yeşil; commit öncesi `cargo fmt --all`; commit mesajları İngilizce, Conventional Commits.
- Model işi yalnız uygulama öndeyken ya da `dataSync` FGS'de; WorkManager, alarm ve widget modelsizdir (İK-19).
- Hiçbir Android bileşeni `android:process` almaz (MOB-PLT-010); yeni izin eklenmez. `node scripts/check-manifest.mjs` yeşil.
- APK'daki bütün `.so` dosyaları 16 KB hizalı (PLAY-2, son tarih 1 Şubat 2027); PR APK'sı ≤ 100 MB (NFR-MOB-PERF-007; ölçülen debug APK 88 MB).
- Senkron günlüğü güvenilmez girdidir: tablo ve sütun adları yalnız `synced_columns` beyaz listesinden, değerler doğrulanarak kullanılır. Eski sürüm bilmediği tabloyu "uygulandı" diye işaretler ve güncellenince de geri okumaz; o yüzden yeni tabloya ancak yazar cihaz onu okuyabiliyorsa yazılır (6.4 `sync_level`).
- Dokunmatik hedef ≥ 48 dp; renkler `--color-*` token'larından (widget'ta aynı değerlerin `res/values` karşılığı), simgeler Lucide, emoji yok; yeni metinler TR ve EN.
- Testler ve denemeler gerçek Obsidian vault'una ve süren denemenin `PLA Ortak` vault'una dokunmaz.
- **5.12 denemesi bitene kadar telefona ve masaüstündeki deneme kurulumuna yeni sürüm kurulmaz**, Ayberk açıkça istemedikçe. Kod ve CI bu sürede ilerleyebilir. Spec §18 her aşamanın çıkış ölçütü sağlanmadan sonrakine geçilmemesini ister; deneme sürerken kod yazmak bu kuraldan bilinçli bir sapmadır ve K2'de Ayberk'e sorulur.
- Task içindeki "Telefonda" adımları commit'i ya da PR'ı bekletmez; hepsi 6.10'da, 5.12 bittikten sonra tek kurulumda yapılır.
- İnternetten indirmeden önce boyut söylenir ve onay alınır. Bu planda bilinen tek indirme: `pdfium-android-arm64.tgz`, 3,3 MB (6.8). EmbeddingGemma (334 MB) bu bilgisayarda var, telefona USB ile kopyalanır.

## Review Focus

1. **Süreç kapalıyken widget'a iki hızlı dokunuş:** ikinci dokunuş ilkinin yazdığını görmeli, görev kaybolmamalı ya da ters duruma düşmemeli. → 6.3 `the_widget_sends_the_state_it_wants_not_a_flip`.
2. **Yazar cihaz öneriyi dosyaya yazdıktan sonra, satırı silmeden çökerse ya da kullanıcı tam o arada Geri al derse:** aynı satır ikinci kez eklenmemeli, geri alınan satır dosyada kalmamalı. → 6.4 `a_proposal_applied_twice_leaves_one_line`, 6.5 `undo_works_before_and_after_the_writer_wrote_the_line`.
3. **Kullanıcının hafızadan sildiği satır telefondan yeniden önerilir:** geri gelmemeli. → 6.4 `a_line_the_user_deleted_is_not_brought_back_by_a_proposal`.
4. **Paylaşılan PDF şifreli, taranmış ya da 50 MB'tan büyük:** arayüz donmamalı, yarım dosya kalmamalı, neden söylenmeli. → 6.8 `an_unreadable_pdf_leaves_nothing_behind`, `a_too_big_pdf_says_so`.
5. **Depolama izni kapanmış ya da vault hiç açılmamışken widget:** boş liste "görev yok" gibi görünmemeli, "PLA'yı aç" demeli. → 6.3 `an_error_is_not_an_empty_day`.

## Sıralama ve kapılar

| Task | Ne | Kod ne zaman başlar | Telefon adımı (hepsi 5.12 sonrası, 6.10'da) |
|---|---|---|---|
| 6.1 | Arka plan koşulları ve tek hafıza yazarı | Hemen; ayrı küçük PR | Şarjda ve pilde birer deneme (K2'ye göre daha erken) |
| 6.2 | Embedding'i telefonda gerçekten kapat | 6.1 sonrası | Yok |
| 6.3 | "Bugün" widget'ı | 6.1 sonrası | Var |
| 6.4 | Telefon öğrensin, yazar cihaz yazsın | 6.2 sonrası | 6.5 ile birlikte |
| 6.5 | Bekleyen öneriyi telefonda hemen kullan | 6.4 sonrası | Var |
| 6.6 | Anlamsal arama ölçümü (kapı) | (a) hemen | (b) telefon ölçümü |
| 6.7 | Anlamsal arama: aç ya da kaldır | 6.6 kararı ve 6.5 sonrası | Yalnız açılırsa |
| 6.8 | PDF'yi paylaş menüsünden al | 6.3 sonrası; 3,3 MB onayıyla | Var |
| 6.9 | Dokunmatik graf | 6.8 sonrası | Var |
| 6.10 | Telefonda kabul ve belge | Hepsi birleşip 5.12 bitince | Var |

Aynı anda en çok iki kol yürür: arayüz kolu (6.3 → 6.8 → 6.9; hepsi `MobileApp.svelte`'e dokunur) ve model kolu (6.2 → 6.4 → 6.5 → 6.7; hepsi `worker.rs` ya da `memory_cmds.rs`'e dokunur). 6.1 ikisinden de öncedir.

---

## M6a — Zemin ve widget

### Task 6.1: Arka plan koşulları ve tek hafıza yazarı

**Files:**
- Create: `apps/desktop/src-tauri/src/platform/phone.rs`
- Modify: `platform/mod.rs` (`current()`), `platform/desktop.rs` (`LAST_ACTIVE` paylaşılır), `scheduler.rs` (`tick`, `weekly_report`), `permit.rs`, `task_cmds.rs` (`undo_memory`), `worker.rs` (`infer`, `writes_memory`), `commands.rs` (worker kurulumu); `plugins/pla-android-runtime/src/lib.rs` ve `RuntimePlugin.kt` (`powerStatus`); `apps/desktop/src/MobileApp.svelte`

**Interfaces:**
- Produces: `pub struct PhoneProbe<P: Fn() -> bool + Send>(pub P)`, `impl SystemProbe`: `idle_seconds` `DesktopProbe` ile aynı `LAST_ACTIVE`'den, `on_ac_power` = `P()`. Her platformda derlenir ve test edilir; `current()` onu yalnız Android'de döndürür.
- Produces: `pla_android_runtime::PowerStatus { charging: bool, battery_pct: u8 }`, `RuntimeService::power_status()`; Kotlin `powerStatus` komutu takılı şarj aletini (`EXTRA_PLUGGED`; `isCharging` geç kalıyor) ve `BATTERY_PROPERTY_CAPACITY` okur. Pencere yoksa ya da çağrı hata verirse şarjda değil sayılır.
- Produces: `pub fn self_started_work_ok(charging: bool, allows: bool, service: bool, idle_seconds: u64) -> bool` (`permit.rs`, saf): `charging && allows && (service || idle_seconds >= IDLE_FOR_REPORT_SECS)`.
- Zamanlayıcıda telefonda günlük bakımın model işi (özet + hafıza çıkarımı, `notifier.maintenance()`) yedekten ayrılır: kendi başarı anahtarı `DAILY_MODEL = "daily_model"`, günde bir. Yedek WorkManager'da ya da açılışta günü tüketse de model işi o gün koşul oluşunca çalışır. Masaüstünde tek adım kalır.
- Produces: `Worker::with_memory_writer(self, Box<dyn Fn(&Connection) -> bool + Send>) -> Self`; `writes_memory()` bunu çağırır. Varsayılan bugünkü `is_writer` yolu; testler kendi cevabını verir.

- [ ] **Step 1: Failing tests** — `worker.rs`: `a_device_that_is_not_the_writer_infers_nothing` (yazar cevabı `false`, değişen bir not → model isteği 0, `memory/` altında yeni dosya yok). `permit.rs`: `self_started_work_needs_charge_permit_and_quiet` (dört koşulun tablosu). `scheduler.rs`: `the_phone_writes_the_weekly_report_only_while_charging` (`with_alarm_manager()`, boşta 600 s, şarjsız → istek yok; şarjda → bir istek), `the_phones_daily_model_work_waits_for_its_own_conditions` (şarjsız: yedek var, `maintenance` çağrısı yok; aynı gün şarja takılınca bir kez), `the_desktop_report_does_not_ask_for_power` (davranış aynı). `platform/phone.rs`: `the_phone_is_on_power_only_when_the_plugin_says_so`.
- [ ] **Step 2:** `cargo test -p pla-desktop` → yeni testler FAIL.
- [ ] **Step 3:** Uygula. `infer` ilk iş olarak `writes_memory()` sorar. `weekly_report` ve günlük model işi telefonda (`alarm_manager.is_some()`) `self_started_work_ok` ister. Hafıza tostunun Geri al'ı yazar olmayan cihazda 6.5'e kadar `own_code("not_writer", "", "")` döner (bugün oraya tost hiç gelmez, yalnız yazar değişmişse). `MobileApp.svelte`, `App.svelte:493`'teki gibi `activityReporter`'ı `ACTIVITY_EVENTS` için bağlar ve sayfa görünür olduğunda bir kez `userActive()` gönderir.
- [ ] **Step 4:** `cargo test --workspace`, `npm run check`, `npm test`, `node scripts/check-manifest.mjs` yeşil. Spec §12.6'ya MOB-BG-009, §12.8'e MOB-SYN-011 eklenir.
- **Bilinen sınır:** ekran kapanınca PLA önde sayılmaz ve bildirimli servis yalnız düzenlenen not beklerken başlar. Yalnız telefon kullanan birinde rapor ve özet bu yüzden seyrek kalabilir; masaüstüyle senkronda raporu masaüstü yazar. 6.10'daki hafta boyunca kaç gün çalıştığı sayılır; yetmezse "Raporu şimdi yaz" düğmesi önerilir.
- [ ] **Step 5:** Commit `fix(mobile): background AI waits for an idle, charging phone and one memory writer`.
- [ ] **Step 6: Telefonda (Ayberk'e sorulur)** — pilde 10 dk açık bırak: model işi başlamaz; şarjda 1 dk dokunma: o günün işi bir kez başlar.

### Task 6.2: Embedding'i telefonda gerçekten kapat

Spec §1.3 ve §7.3'ün söylediği durum koda gelir; 6.6 kararı bunu açar ya da kalıcı yapar.

**Files:** Modify `memory_cmds.rs`, `model_cmds.rs:202`, `apps/desktop/src/lib/api.ts` (`MemoryStatus`), `lib/settings/Ai.svelte`, `lib/mock.ts`.

**Interfaces:**
- Produces: `memory_cmds::SEMANTIC_ON_PHONE: bool = false`; `pub fn semantic_allowed(phone: bool, on_phone: bool) -> bool` (`!phone || on_phone`); `pub fn semantic_enabled() -> bool` (bu platform için). Kapalıyken `model_file()` `None` döner, bu yüzden dizinleyici ve soru yolu embedding sunucusu açmaz; `start_download` `own_code("semantic_off", "", "")` döner. `MemoryStatus`'a `available: bool` eklenir, kart yalnız `available` iken görünür.

- [ ] **Step 1: Failing tests** — `semantic_search_is_off_on_the_phone_and_on_on_the_desktop` (`semantic_allowed(true, false) == false`, `(false, false) == true`, `(true, true) == true`); vitest: `memoryCardShown({ available: false }, …) === false` (karar `lib/settings.ts`'e saf fonksiyon olarak çıkar: `memoryCardShown(status, phone, modelInstalled)`).
- [ ] **Step 2:** Uygula; `model_cmds.rs`'deki otomatik indirme `semantic_enabled()` ister. Önceden inmiş dosya yerinde kalır (6.7 karar verir).
- [ ] **Step 3:** Testler yeşil; commit `fix(mobile): no second model on the phone until it is measured`.

### Task 6.3: "Bugün" widget'ı (MOB-WDG-001…003)

**Files:**
- Create: `apps/desktop/src-tauri/src/widget.rs`; `gen/android/app/src/main/java/dev/ayberkcerit/pla/widget/TodayWidget.kt` (`AppWidgetProvider`), `widget/WidgetPlan.kt` (düz değerler → görünüm modeli, saf JVM); `res/layout/widget_today.xml`, `res/layout/widget_task.xml`, `res/xml/widget_today_info.xml`, `res/drawable/ic_widget_{check,circle,plus,refresh}.xml` (Lucide yolları); `gen/android/app/src/test/java/dev/ayberkcerit/pla/widget/WidgetPlanTest.kt`
- Modify: `lib.rs` (mod), `headless.rs` (iki kapı), `Headless.kt`, `alarms/AlarmScheduler.kt` (`rearm` sonunda `TodayWidget.refresh(context)`), `runtime/PlaRuntimeService.kt` (`finish` sonunda `TodayWidget.refresh`), `AndroidManifest.xml`, `res/values{,-night,-tr}` (hata metni burada), `notify.rs` (öbür metinler), `StoragePlugin.kt` (`captureOf`: `pla://capture`), `apps/desktop/src/lib/captures.ts`, `MobileApp.svelte`

**Interfaces:**
- Produces (Rust, saf, her platformda test edilir):
  - `pub struct WidgetTask { pub task_id: String, pub title: String, pub time: Option<String>, pub overdue: bool, pub done: bool }`
  - `pub struct WidgetToday { pub notes_only: bool, pub open: usize, pub more: usize, pub tasks: Vec<WidgetTask> }`
  - `pub const WIDGET_ROWS_MAX: usize = 5;`
  - `pub fn today(conn: &mut Connection, now: DateTime<FixedOffset>, rows: usize) -> Result<WidgetToday, String>` (`rows` 1–5'e sıkıştırılır): önce `routines::roll`; `tasks::list_tasks(Today)` (gecikenler dahil) sırasıyla açık görevler; bugün tamamlanan varsa son satır en son tamamlanana ayrılır (`completed_at` yerel günü = bugün), kalan boş satırlara daha önce tamamlananlar gelir. `rows == 1` iken satır, yalnız açık görev yoksa bitene verilir; `more` = gösterilmeyen açık görev sayısı.
  - `pub fn set_task(conn: &mut Connection, task_id: &str, done: bool, now: …) -> Result<(), String>`: `tasks::set_done`. İstenen durum açıkça gelir, ters çevirme yok.
- Produces (JNI, `Headless`): `widgetToday(dataDir: String, rows: Int): String`, `widgetSetTask(dataDir: String, taskId: String, done: Boolean): String`; cevap biçimi diğer kapılarla aynı (`ok` / `error`), metinler (`title`, `empty`, `notes_only`, `more`) `ok` içinde PLA'nın dilinde. Hata cevabında metin yoktur; "PLA'yı aç" `res/values`'tan, telefonun dilinde gelir. İki kapı da `open(now)` + `sync_session` yolunu kullanır; `notes_only` ayarında liste boş, `notes_only: true`.
- Produces (Kotlin): `TodayWidget.refresh(context)` (widget yoksa hiçbir şey yapmaz, Rust'ı çağırmaz); `WidgetPlan.view(answer: WidgetAnswer?): WidgetView` (`Rows(list, more)`, `Empty`, `NotesOnly`, `Failed`; `null` = hata) ve `WidgetPlan.rows(heightDp: Int): Int` = `((heightDp - 56) / 48).coerceIn(1, 5)`. JSON'u `TodayWidget` ayrıştırıp düz `WidgetAnswer`'a çevirir: `org.json` JVM testinde boş taslaktır ve yeni test bağımlılığı eklenmez.
- `captures.ts`: `captureSteps` `kind: "capture"` için `show: "capture"` döner; `MobileApp` bunda mevcut `capture()`'ı çağırır (MOB-CAP-002: bugünün notunun sonu, klavye açık).

**Kararlar:** Liste servisi yerine boya göre 1–5 sabit satır `RemoteViews.addView` ile eklenir (`RemoteCollectionItems` API 31 ister, minSdk 30; geri uyum kütüphanesi yeni bağımlılık olurdu). `updatePeriodMillis = 0`: periyodik uyanma yok (NFR-MOB-PWR-003); bedeli, telefon uyurken masaüstünde tamamlanan görevin PLA bir sonraki kez uyanana ya da yenile düğmesine basılana kadar widget'ta kalmasıdır. `widgetCategory="home_screen"`, `resizeMode="horizontal|vertical"`, en küçük 3×2 hücre; `onAppWidgetOptionsChanged` satır sayısını yeniden hesaplar. Sağlayıcı `android:exported="false"`; dokunuşlar kendi sınıfına açık intent + `FLAG_IMMUTABLE` ile gelir, her görev ve durum için ayrı istek kodu.

- [ ] **Step 1: Failing tests (Rust, `widget.rs`)** — `overdue_and_todays_open_tasks_come_first` (dün, bugün 09:00, bugün saatsiz → bu sırada; `overdue` yalnız ilkinde), `only_five_rows_and_the_rest_counted` (8 açık → 5 satır, `open == 8`, `more == 3`), `the_last_done_task_keeps_a_row_when_many_are_open` (8 açıktan biri tamamlandı → 4 açık + o görev `done`, `more == 3`), `yesterdays_done_task_is_not_there`, `the_widget_sends_the_state_it_wants_not_a_flip` (`set_task(id, true)` iki kez → `done`; sonra `false` → `open`, `completed_at` NULL), `a_routine_of_today_is_there_before_the_app_was_opened`.
- [ ] **Step 2: Failing tests (Kotlin)** — `rows_keep_their_order_and_state`, `an_error_is_not_an_empty_day` (`null` → `Failed`), `no_tasks_is_an_empty_day`, `each_task_and_state_has_its_own_request_code`, `rows_follow_the_height` (110 dp → 1, 200 → 3, 400 → 5). `check-manifest.mjs`: widget bilgisi `updatePeriodMillis="0"` taşır. Vitest: `captureSteps([{ kind: "capture" }]).show === "capture"`.
- [ ] **Step 3:** Rust ve kapıları uygula; `cargo test -p pla-desktop widget` PASS.
- [ ] **Step 4:** Kotlin tarafı. `TodayWidget.onUpdate`, `ACTION_SET` ve `ACTION_REFRESH` işi `AlarmScheduler.inBackground` ile yapar; tamamlanan görevin bildirimi `AlarmPlan.notificationId` ile kaldırılır ve `rearm` çağrılır (o da widget'ı çizer). Başlığa dokunmak `pla://today`, artı düğmesi `pla://capture` açar.
- [ ] **Step 5:** `./gradlew :app:testUniversalDebugUnitTest`, `node scripts/check-manifest.mjs`, bütün Rust/TS testleri yeşil; commit `feat(mobile): today widget with tasks to tick off`.
- [ ] **Step 6: Telefonda (Ayberk'e sorulur)** — `am kill` sonrası widget'tan tamamla ve geri aç; hatırlatıcılı görevi widget'tan tamamlayınca bildirim gelmez; yeniden başlatmadan sonra dolu; koyu ve açık tema; büyük yazı ölçeğinde taşma yok; TalkBack satırı ve durumunu okur; PLA'dan çıkınca, hatırlatıcı gelince ve gece yarısından sonra widget yenilenir (MOB-WDG-003).

---

## M6b — Hafıza ve anlamsal arama

### Task 6.4: Telefon öğrensin, yazar cihaz yazsın (MOB-MEM-001)

**Files:**
- Create: `crates/pla-core/migrations/pla/016_memory_inbox.sql`, `crates/pla-core/src/recall/inbox.rs`
- Modify: `db.rs` (migration listesi), `sync/outbox.rs` (`SYNCED_TABLES`, `synced_columns`), `recall/mod.rs`, `recall/apply.rs` (`Proposal`, `Change`: `Serialize, Deserialize`), `recall/format.rs` (`Kind`, `Role`: aynı), `recall/extract.rs` (`guard`), `device.rs` (`Heartbeat`), `sync/writer.rs`, `worker.rs` (`MODEL_IDLE_AFTER`, `queue_remember`, `remember_queued`, `tick`), `tests/sync_properties.rs`

**Şema:** `memory_inbox(proposal_id TEXT PRIMARY KEY, changes_json TEXT NOT NULL, created_at TEXT NOT NULL)`; 012'deki biçimde üç outbox trigger'ı (`every_synced_table_has_three_triggers` testi üçünü ister; satır normalde güncellenmez). `synced_columns("memory_inbox")` = `("proposal_id", &["changes_json", "created_at"])`. Uygulayıcıda özel durum yok: genel `upsert` ve `delete` yolu yeter, silme M5'teki gibi kalıcıdır. Aynı migration senkronlanmayan `memory_turn(turn_id TEXT PRIMARY KEY, previous_id TEXT, queued_at TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0)` tablosunu da açar: hafıza adımını bekleyen konuşma turları. Metin kopyalanmaz, `qa_turn`'den okunur; en çok 20 satır (`REMEMBER_BACKLOG`).

**Önce adım gerçekten çalışsın (Bulgular 2a):** Android'de `MODEL_IDLE_AFTER` 90 sn olur (`CONVERSATION_QUIET` 60 sn'den uzun), böylece hafıza adımı model hâlâ ayaktayken başlar. Uygulama arka plana geçip model kapanırsa tur `memory_turn`'de bekler ve modelin bir sonraki açılışında işlenir; bu iş için model ayrıca açılmaz.

**Sürüm uyumu:** `Heartbeat`'e `#[serde(default)] sync_level: u32` eklenir (bu sürüm 2). `sync::writer::writer_level(conn, root, device, now) -> Option<u32>` yazar cihazın düzeyini verir. Düzey 2'den küçükse hafıza adımı çalışmaz, tur `memory_turn`'de bekler.

**Akış:** yazar olmayan cihaz, `guard`'dan geçen `changes`'i dosyaya yazmak yerine satır olarak ekler. Yazar cihaz satırı senkronla alır, dosyaya uygular, satırı siler; silme günlükle öbür cihazlara gider. Senkron kapalıyken ya da cihaz yazarken bugünkü doğrudan yol aynen kalır. Senkron kapatılırsa cihaz kendi vault'unun yazarı sayılır ve bekleyen satırları da dosyaya işler.

**Sonra söylenen kazanır (inceleme, 2026-12-23):** Aynı konuda kullanıcının sonra söylediği geçerlidir, günlükler hangi sırayla gelirse gelsin; söylenme zamanı turun `queued_at`'i ve önerinin `created_at`'idir, geç kalan söz arşive "eskiyen" olarak gider, geç kalan `Forget` sonra söylenmiş satıra dokunmaz.

**Interfaces:**
- Produces:
  - `pub fn propose(conn: &Connection, changes: &[Change], now: DateTime<FixedOffset>) -> rusqlite::Result<String>` (yeni kimlik)
  - `pub fn propose_turn(conn, turn: &WaitingTurn, changes: &[Change]) -> rusqlite::Result<String>`: öneriyi turun söylendiği zamanla (`WaitingTurn.said_at`) ekler ve turu aynı işlemde bitirir
  - `pub fn waiting(conn: &Connection) -> rusqlite::Result<Vec<Waiting>>`, `pub struct Waiting { id: String, said_at: DateTime<FixedOffset>, changes: Vec<Change> }` (`said_at` sırasıyla; bir cihazda söylenenlerin zamanı kesin artar. `said_at` söyleyen cihazın saatidir, ileride olabilir: kullanan şimdiyle sınırlar). Kural dışı satırların kimlikleri `pub fn invalid(conn) -> rusqlite::Result<Vec<String>>` ile gelir, `drain` onları siler
  - `pub fn drain(vault: &Vault, conn: &Connection, now, lang: Lang, wrote: &dyn Fn(&str)) -> Result<Vec<Entry>, RecallError>`: önce `reconcile`; her öneride reddedilmiş satırları düşürür (`guard`'daki `closeness ≥ REJECTED_SIMILARITY` kuralı `pub(super) fn not_rejected(changes, &rejected)` olarak ayrılır, `guard` da onu kullanır), `recall::apply_said(…, said_at, now, …)` ile yazar, satırı siler. `RecallError` olursa satır kalır, sonraki turda yeniden denenir.
- Günlük güvenilmez girdi olduğu için `waiting` yalnız `Kind::Said` ekleme ve `Forget` kabul eder, öneri başına en çok 20 değişiklik ve satır başına en çok 300 karakter; aşan ya da okunamayan öneri uygulanmadan silinir.

- [ ] **Step 1: Failing tests (`recall::inbox`)** — iki bellek içi cihaz + ortak vault (M5 `cycle` test düzeni): `what_the_phone_heard_reaches_the_memory_file_once` (telefon önerir → masaüstü turu → `drain` → `About` dosyasında satır bir kez; sonraki turda iki cihazda da `memory_inbox` boş), `a_proposal_applied_twice_leaves_one_line` (`apply` sonrası silmeden önce kesilme), `a_line_the_user_deleted_is_not_brought_back_by_a_proposal`, `two_proposals_on_one_topic_end_with_the_later_one`, `an_oversized_or_manual_proposal_is_dropped`, `an_unreadable_memory_file_keeps_the_proposal`. `a_proposal_waits_for_a_writer_that_can_read_it` (yazarın kalp atışında `sync_level` yok → `memory_inbox` boş, tur bekler), `turning_sync_off_writes_what_was_waiting`. `worker.rs`: `the_memory_step_runs_before_the_idle_model_stops` (gerçek sıra: sessizlik 60, boşta 90 birim, kısaltılmış süreyle), `a_turn_survives_a_restart`, `a_device_that_is_not_the_writer_proposes_instead_of_writing` (yazar cevabı `false` → dosya yok, `memory_inbox`'ta 1 satır).
- [ ] **Step 2:** FAIL gör, uygula. `drain`'i işçi çağırır: `tick` içinde en çok dakikada bir; koşul `writes_memory()` ve senkron açıksa `is_bootstrapped` ile bu işçi başladıktan sonra bitmiş bir senkron turu; model gerekmez.
- [ ] **Step 3:** `sync_properties.rs`'e öneri işlemi ekle: cihazlar rastgele önerir, biri yazar; sonunda her cihazda `memory_inbox` boş ve eşit, her konunun etkin satırı en son söylenen. 10 000 işlem yeşil.
- [ ] **Step 4:** Spec §9.5 hafıza satırı ve §12'ye MOB-MEM-001; commit `feat(sync): memory learned on another device goes through its writer`.

### Task 6.5: Bekleyen öneriyi telefonda hemen kullan (MOB-MEM-002)

Yazar cihaz günlerce kapalı kalabilir; telefon söyleneni o sürede unutmuş gibi davranmamalı.

**Files:** Modify `recall/load.rs`, `worker.rs` (`ask`, `warm` ve `remember_queued`'daki `recall::load` çağrıları; sonuncusu olmadan "bunu unut" bekleyen satırı bulamaz; `remember_queued`'un `on_added` bildirimi), `task_cmds.rs:80` (hafıza Geri al).

**Interfaces:**
- Consumes: `inbox::waiting`, `inbox::propose` (6.4).
- Produces: `pub fn load_with_waiting(vault: &Vault, conn: &Connection) -> Recall`: `load` sonucu + bekleyen değişiklikler, sırayla. `Add`, aynı `topic_key`'li `Said`/`Inferred` satırın yerine geçer, `Manual` satıra dokunmaz; `Forget` konuyu düşürür. 6.4'teki "sonra söylenen kazanır" kuralı burada da geçerlidir: `Waiting.said_at`'i, konunun etkin `Said` satırının `memory_entry.changed_at`'inden eski olan bekleyen satır onun yerine geçmez, eski `Forget` de onu düşürmez (zaman olarak karşılaştırılır; yazarın dosyaya yazdığı satırı bu cihaz yalnız gün olarak bilir). Dosyaya yazmaz; 600 tokenlık bütçe aynen geçerli.
- Telefonda öneri eklenince de "hafızaya eklendi" tostu çıkar (`AddedItem { kind: "memory", id: "topic:<konu>", … }`). Yazar olmayan cihazda Geri al her durumda `Forget { topic, reason: UNDONE }` önerir (konu ya kimlikten ya `memory_entry`'den); dosyaya hiç dokunmaz ve bekleyen satırı silmeye çalışmaz. Öneriler sırayla işlendiği için sonuç, yazar satırı yazmış olsa da olmasa da aynıdır. Yazar cihazda bugünkü `recall::undo` kalır. 6.1'deki `not_writer` hatası kalkar. **Açık nokta:** konuya göre Geri al, masaüstünde aynı konuda sonradan söylenmiş satırı da reddeder; Geri al yalnız kendi metnini taşıyan satırı geri almalı.

- [ ] **Step 1: Failing tests** — `a_waiting_line_is_used_before_the_writer_has_it`, `a_waiting_line_never_replaces_a_manual_one`, `once_the_writer_wrote_it_the_line_is_not_there_twice` (dosyada ve bekleyende aynı konu → tek satır), `undo_works_before_and_after_the_writer_wrote_the_line` (iki sırada da sonuç: etkin satır yok, reddedilenlerde var, yazar olmayan cihaz dosyaya yazmaz), `forget_finds_a_waiting_line`.
- [ ] **Step 2:** Uygula; testler yeşil; commit `feat(mobile): the assistant knows at once what it was just told`.
- [ ] **Step 3: Telefonda** — "Kahveyi bıraktım" de, 1 dk bekle, tostu gör; yeni konuda sor, bilsin; masaüstü açılınca satır hafıza dosyasında bir kez; bir başkasını Geri al, dosyada kalmasın.

### Task 6.6: Anlamsal arama ölçümü (kapı)

> **Durum (2026-12-22):** (a) bitti, [PR 84](https://github.com/AyberkCerit/personal_life_assistant/pull/84). Anlamsal arama elenmedi: ortak kök taşımayan 20 soruda hibrit + bağ 20/20, kelime + bağ 0/20; günlük 20 soruda 20/20 ve 16/20; eski 22 vakada gerileme yok. (b) telefon ölçümü 5.12 bitince yapılır. **Karar (2026-12-23, anlamsal arama thread'inden aktarıldı):** anlamsal arama telefonda olacak. (b) artık aç/kapat kapısı değil, 6.7'nin değerlerini verir (`EMBED_PEAK_MB`, hız, ısı); sınırlardan biri tutmazsa kapatılmaz, çözüm Ayberk'e sorulur. Ayrıntı ve soru kelimelerini 5 harfe kesme fikri `research/retrieval-eval/RESULTS.md`'de (43142b8); o fikir uygulanmadan önce yeni, daha önce kullanılmamış sorularla doğrulanmalı.
>
> **(b) bitti (2026-12-26):** eski bayraklarla iki sınır sohbet modelinin yanında tutmadı (başlangıç p95 3,97 s, `MemAvailable` 1.426 MB); `--no-repack` ile hepsi tuttu (1,65 s; 1.787 MB; dizin 38 dk; termal durum 1). Tablo: `research/mobile-spike/RESULTS.md`.

Kod yazmadan önce iki soru: telefonda ek değer var mı, telefon kaldırıyor mu. Ölçütler ölçümden önce sabitlenir.

**Files:** Modify `crates/pla-core/tests/retrieval/vault.json` (yeni vakalar), `examples/retrieval_eval.rs` (kategori bazında özet); Create `research/mobile-spike/m6-embed.py`; sonuçlar `research/retrieval-eval/RESULTS.md` ve `research/mobile-spike/RESULTS.md`.

**(a) Kalite, bilgisayarda:**
- [ ] **Step 1:** 40 yeni vaka: 20 `paraphrase` (soru ile cevabı tutan not ortak kök taşımaz; "araba" ↔ "otomobil" gibi, TR 14 / EN 6) ve 20 `plain` (günlük, kısa, telefonda sorulacak türden). Vakaları kodu ve arama yöntemini görmeyen bir alt agent yazar; sonuç görülmeden ayrı commit'le dondurulur: `test(recall): freeze the phone retrieval cases`.
- [ ] **Step 2:** `retrieval_eval` dört modda: 40 yeni vaka, eski 22 vaka ve `vault.json`'daki 6 `none` (cevabı olmayan) vaka. `PLA_EMBED_MODEL` = `~/.local/share/PLA/models/embeddinggemma-300M-Q8_0.gguf`; sunucu GPU sarmalayıcısıyla, CPU ısıtılmaz.

**(b) Maliyet, telefonda (5.12 bitince, Ayberk'e sorularak):**
- [ ] **Step 3:** `m6-embed.py`, `m3-ram-load.py`'nin yöntemiyle uygulamanın kendi `libllama_server.so`'sunu `ServerConfig::embedding` bayraklarıyla başlatır. Ölçülenler: soğuk başlangıç + ilk vektör (20 tekrar), sıcak soru vektörü p50/p95 (20 tekrar), 8'li parça grubunda parça/s, tek başına ve sohbet modeli ayaktayken `RssAnon` + `RssFile` tepesi, `MemAvailable` en düşüğü, 10 dk'lık bir dizinleme oturumunda (MOB-BG-003 sınırı) termal durum ve son 2 dk'nın hızı.

**Karar ölçütü (hepsi gerekir):**

| Ölçüt | Sınır |
|---|---|
| 40 yeni vakada hibrit + bağ, kelime + bağdan iyi | `paraphrase`'da ≥ 4 vaka fazla; `plain`, eski 22 ve `none` vakalarında gerileme yok. Yarısı bilerek kelime aramasının zorlandığı türden: soru "hibrit daha mı iyi" değil, "zor soruda fark, kolay soruda zarar var mı" |
| Sohbet modeliyle birlikte | `MemAvailable` hep ≥ 1,5 GB, hiçbir süreç öldürülmez |
| Soru vektörü, soğuk başlangıç dahil | p95 ≤ 3 s |
| 2 000 notluk referans vault'un ilk dizini | 10 dk'lık oturumların toplamı ≤ 60 dk (vault'un gerçek parça sayısı ÷ son 2 dk'nın hızı), termal durum SEVERE'e çıkmaz |

- [ ] **Step 4:** (a) sınırı geçmezse (b) hiç koşulmaz, karar "kaldır" olur. Sonuç RESULTS.md'ye, karar spec §7.3'e yazılır; Ayberk'e tablo gösterilir. Commit `docs(research): is semantic search worth it on the phone`.

### Task 6.7: Anlamsal arama: aç ya da kaldır (MOB-MEM-003)

**Karar (2026-12-23):** aşağıdaki "Kapı geçtiyse" yolu yapılır, plandaki sırasında.

> **Uygulama notları (2026-12-26), plandan sapmalar:**
> - `EMBED_PEAK_MB` yerine `EMBED_COST_MB` = 150: sunucunun tepe RSS'i 387 MB, ama 320 MB'ı model dosyasının sayfaları ve `MemAvailable` onları zaten kullanılabilir sayıyor; ölçülen düşüş en çok 132 MB. 400 ile gerçek uygulamada vektör hiç çıkarılmadı (altı soruda 0).
> - A sınıfı koşulu `vector_plan`'da değil `semantic_allowed`'da: B ve C'de kart, indirme ve sunucu da yok.
> - Bellek, sunucu açıldıktan sonra ayrıca izlenmiyor: telefonda sunucu soru vektöründen hemen sonra bırakılıyor (`should_release`, 4 GB altı), yan yana kalma ~1–2 s.
> - Dizin yalnız ekran açıkken ilerler (MOB-BG-009: PLA önde). Ekran zaman aşımı bir dakikadan kısa telefonda hiç başlamaz; kart koşulu söyler.
> - Boş alan yalnız dil modeli için şart: arama modeline yer yoksa asistan yine kurulur.
> - 10 dakikalık oturumdan sonra 10 dakika ara verilir; telefon dizini 2'li parça gruplarıyla ve ara vermeden (0,1 s) işler, yoksa 2 s'lik beklemeler 38 dakikayı 60'ın üstüne çıkarırdı.
> - Bulunan metin telefonda en çok 600 token ve soru başına bir kez okunuyor (ayrı mesaj; karar ve cevap onu önbellekten paylaşır). Öncesinde ilk kelime 73–114 s'de geliyordu; son ölçüm araçlı 37,6 s, araçsız 43,7 s.

**Kapı geçmediyse (artık yalnız Ayberk vazgeçerse):** `SEMANTIC_ON_PHONE` `false` kalır; `memory_cmds::remove_unused_model()` telefonda açılışta daha önce inmiş EmbeddingGemma dosyasını ve `.part` kopyasını siler (yalnız PLA'nın model klasöründeki katalog adı). Test `only_the_catalogue_embedding_file_goes`. Spec: Hafıza satırı "telefonda kelime araması + bağ". Commit `chore(mobile): drop the unused search model`. Task biter.

**Kapı geçtiyse:**

**Files:** Modify `memory_cmds.rs`, `indexer.rs` (`MemoryJob`, `embed_step`), `worker.rs` (`ask`), `platform/desktop.rs:39` (`available_ram_mb` Android'de de `/proc/meminfo`), `commands.rs`, `lib/mobile/ModelSetup.svelte`; spec MOB-PLT-008.

**Interfaces / kurallar:**
- MOB-PLT-008 yeni metni: "At most one chat model server shall run at any time; WHERE semantic search is enabled, one embedding server may run beside it while at least 1.5 GB of memory stays available." Aynı commit spec §7.3'teki "sırayla yüklenir" cümlesini ve §5.2 kural 2'yi de değiştirir.
- Yalnız A sınıfı cihazda (§2.3; B'de asistan, C'de model yok).
- `pub enum VectorPlan { Embed, KeywordsOnly }`, `pub fn vector_plan(phone: bool, class_a: bool, chat_running: bool, available_mb: Option<u64>) -> VectorPlan`: masaüstü hep `Embed`; telefonda sohbet modeli kapalıyken `Embed`, açıkken yalnız `available_mb ≥ 1536 + EMBED_PEAK_MB` ise `Embed` (`EMBED_PEAK_MB` = 6.6'da ölçülen tepe). Açıldıktan sonra kullanılabilir bellek 1536'nın altına inerse embedding sunucusu bırakılır ve soru kelimeyle sürer. `KeywordsOnly`'de `ask` embedding'e hiç dokunmaz; sohbet modeli asla durdurulmaz (istem önbelleği kaybı ilk token'ı onlarca saniye uzatıyor, RESULTS.md 3.12).
- Telefonda soru anında bekleyen parçalar işlenmez (bugünkü 10 s'lik ön işleme masaüstünde kalır).
- `MemoryJob`'a `may_run: Box<dyn Fn() -> bool + Send>`: telefonda 6.1'deki `self_started_work_ok` ve sohbet modeli kapalı, oturum başına en çok 10 dk (MOB-BG-003); masaüstünde hep `true`. Kapalıyken `embed_step` sunucuyu da bırakır (`release`).
- İndirme ekranı iki modelin toplam boyutunu gösterir; ölçülü ağ onayı embedding'i de kapsar ve ağ değişince ikisi de durur (`network::metered_check`).

- [ ] **Step 1: Failing tests** — `a_running_chat_model_is_never_stopped_for_a_vector`, `short_memory_answers_from_keywords`, `a_class_b_phone_never_embeds`, `an_index_session_ends_after_ten_minutes`, `the_phone_embeds_only_while_charging_with_its_permit_open`, `closing_the_permit_releases_the_embedding_server`, `the_setup_size_counts_both_models`.
- [ ] **Step 2:** Uygula, `SEMANTIC_ON_PHONE = true`; testler yeşil; `m3-assistant.py` ile ilk token p95'i 45/70 s sınırının altında kalır. Commit `feat(mobile): semantic search beside the chat model`.

---

## M6c — PDF ve graf

### Task 6.8: PDF'yi paylaş menüsünden al (MOB-PDF-001)

**Files:**
- Modify: `apps/desktop/scripts/release-lib.mjs` (`PDFIUM_ASSETS["android-arm64"] = { lib: "lib/libpdfium.so", sha256 }`), `scripts/fetch-pdfium.mjs`, `.github/workflows/android.yml`, `src-tauri/Cargo.toml` (`pdf` özelliği ortak bağımlılığa), `media_cmds.rs`, `lib.rs`, `AndroidManifest.xml` (`ACTION_SEND` `application/pdf`), `StoragePlugin.kt`, `plugins/pla-android-storage/src/lib.rs` (`Capture`), `capture_cmds.rs`, `lib/captures.ts`, `lib/api.ts`, `MobileApp.svelte`, `lib/AssistantPanel.svelte`
- Test: `scripts/release-lib.test.mjs`, `lib/captures.test.ts`, `media_cmds.rs`

**Interfaces:**
- `npm run fetch-pdfium -- --platform android-arm64` → `gen/android/app/src/main/jniLibs/arm64-v8a/libpdfium.so`, lisansları `gen/android/app/src/main/assets/licenses/pdfium/`; `fetch-llama-android.mjs`'in `alignmentProblems` denetimi geçmezse dosya konmaz. SHA-256 ilk indirmede hesaplanıp sabitlenir.
- `pub fn pdfium_dir(app)`: Android'de `loaded_library_dir(maps, ANDROID_APP_LIB)` (llama-server ile aynı klasör).
- Kotlin: paylaşılan ya da seçilen `content://` adresi ana iş parçacığında yalnız saklanır; `takeCaptures` / `pickPdf` komutu arka plan iş parçacığında (Rust'taki `mobile_take_captures` de `#[tauri::command(async)]` olur, yoksa kopya sürerken sayfa donar) `cacheDir/imports/<uuid>.pdf`'e kopyalar. 50 MB aşılırsa kopya silinir ve `error: "too_big"` döner. `Capture`'a `path: Option<String>`, `name: Option<String>`, `error: Option<String>` eklenir, `kind: "pdf"`.
- `#[tauri::command(async)] pub fn import_pdf_file(app, state, path: String, name: String) -> Result<Imported, String>`: yol kanonik haliyle `cacheDir/imports/` altında değilse `own_code("bad_path", "", "")`; `pdf::import` sonrası, sonuç ne olursa olsun kopya silinir. Açılışta klasörde kalanlar temizlenir.
- `save_image` için `fn body_bytes(body: &InvokeBody) -> Option<Cow<'_, [u8]>>`: `Raw` olduğu gibi, `Json` yalnız 0–255 tamsayı dizisiyse. Böylece telefonda yapıştırılan resim çalışır (Bulgular 5).
- `captureSteps`: `kind: "pdf"` → `{ do: "pdf", path, name }`; `MobileApp` içe aktarır ve `sources/` notunu açar. Asistan panelindeki ataç telefonda `api.pickPdf()` kullanır.

- [ ] **Step 1:** 3,3 MB'lık indirme için Ayberk'ten onay al; indir; hizalama denetimini koş. 16 KB değilse dur ve bildir (seçenekler: daha yeni pdfium-binaries sürümü ya da kaynaktan derleme).
- [ ] **Step 2: Failing tests** — `an_import_path_outside_the_cache_is_refused` (`../` ve sembolik bağ dahil), `an_unreadable_pdf_leaves_nothing_behind` (bozuk, şifreli ve metinsiz (taranmış) örnek → her birinin kendi hata kodu, kopya yok, `attachments/` ve `sources/` boş), `image_bytes_arrive_as_a_json_array_on_android`, `a_json_body_that_is_not_bytes_is_refused`; vitest `a_shared_pdf_is_imported_and_opened`, `a_too_big_pdf_says_so`.
- [ ] **Step 3:** Uygula. `android.yml`: "Check pla-core for Android" artık `pdf` özelliğiyle; `apk` ve `release-bundle` işlerinin ikisinde de derlemeden önce PDFium indirilir; hizalama ve ≤ 100 MB denetimi aynen.
- PDF metni `pla_generated` işaretiyle yazılır, çıkarım kuyruğuna girmez (`pdf/mod.rs:2`); uzun PDF model işi doğurmaz.
- [ ] **Step 4:** Testler ve CI yeşil; commit `feat(mobile): PDFs shared to PLA become notes`.
- [ ] **Step 5: Telefonda (Ayberk'e sorulur)** — Drive'dan ve Dosyalar'dan paylaş; 100+ sayfalık ders PDF'i; şifreli ve taranmış PDF'te anlaşılır hata; içe aktarırken uygulama donmaz.

### Task 6.9: Dokunmatik graf (MOB-GRF-001)

**Files:** Create `apps/desktop/src/lib/graphTouch.ts`, `graphTouch.test.ts`; Modify `lib/GraphView.svelte`, `lib/mobileNav.ts` (+ test), `lib/mobileShell.ts` (`editorPath`), `lib/mobile/NotesTab.svelte` (graf düğmesi), `MobileApp.svelte`, i18n.

**Interfaces:**
- `export interface View { k: number; x: number; y: number }`; `pinch(view: View, from: [Pt2, Pt2], to: [Pt2, Pt2]): View` (iki parmağın ortasındaki dünya noktası parmakların altında kalır; `k` 0,1–8 arasında, fare tekerleğiyle aynı); `tap(selected: number, hit: number): { selected: number; open: number | null }` (boşluk → seçim kalkar; yeni nokta → seçilir; seçili nokta → açılır); `TOUCH_SLACK = 24` (CSS px, 48 dp hedef).
- `GraphView`: `pointerType === "touch"` iken `tap` ve `TOUCH_SLACK`; ikinci parmak sürüklemeyi iptal edip `pinch`'e geçer. Fare davranışı değişmez. Seçili notun başlığı altta bir çubukta "Aç" düğmesiyle görünür (erişilebilir yol).
- `Screen`'e `graph: boolean`; `TabHistory.openGraph(): Screen` Notlar sekmesinde bir girdi ekler; `editorPath` graf açıkken `null`; `toState`/`fromState` alanı taşır (yoksa `false`). Graftan açılan nottan geri, grafa döner.
- Graf ekranda değilken bileşen sökülür; `document.hidden` olunca simülasyon durur, dönünce kaldığı yerden sürer (`simulationMayRun(visible, docHidden)` saf fonksiyonu). Nokta konumları (`seen`) ve görünüm modül düzeyinde tutulur ki nottan geri dönünce yerleşim sıfırlanmasın.

- [ ] **Step 1: Failing tests** — `pinching_keeps_the_point_between_the_fingers`, `pinch_stays_within_the_zoom_limits`, `the_first_tap_selects_and_the_second_opens`, `back_from_a_note_opened_in_the_graph_returns_to_the_graph`, `an_old_history_state_without_graph_still_reads`, `the_layout_stops_when_the_graph_is_hidden`.
- [ ] **Step 2:** Uygula; `npm test`, `npm run check` yeşil; `?shell=mobile` mock önizlemede dokunmatik emülasyonla dene. Commit `feat(mobile): the note graph by touch`.
- [ ] **Step 3: Telefonda** — 2 000 sentetik notla açılış + yerleşme ≤ 5 s, kaydırırken kare süresi p95 ≤ 33 ms. Yerleşme uzunsa 300 adım çizimsiz hesaplanır ("hareketi azalt" yolu zaten böyle); yerleşme sonrası kaydırma takılıyorsa kaydırma sürerken etiketler ve seçili olmayan kenarlar çizilmez.

### Task 6.10: Telefonda kabul ve belge

- [ ] **Step 1:** Sentetik vault'la kabul turu: 6.1, 6.3, 6.5, 6.8, 6.9'un ve açıldıysa 6.7'nin telefon adımları tek kurulumda. Başlamadan önce telefondaki PLA verisi yedeklenir; Ayberk'e sorulur.
- [ ] **Step 2:** `m3-ram.py` ile dört kullanım yeniden: model kapalıyken PSS artışı ≤ 30 MB. Başlangıç, M6 öncesi sürümle aynı gün aynı betikle ölçülür.
- [ ] **Step 3:** 24 saatlik pil ölçümü (MH3, NFR-MOB-PWR-003) bu sürümle yapılır, widget ana ekranda; sınır PLA'nın batarya payı ≤ %5. M3'ten açık kalan ölçüm de böylece kapanır.
- [ ] **Step 4:** Bir haftalık kullanım: telefon + masaüstü, ikisi de M6 sürümünde, o sırada kullanılan ortak vault'ta (hangisi olduğuna ve ne zaman başlayacağına Ayberk karar verir). Her gün `memory/` altında çakışma kopyası ve telefonda günlük model işinin çalıştığı günler sayılır.
- [ ] **Step 5:** Spec v1.2: §1.3 v1.1 listesi, §7.3, §9.5, §11.2 (graf), §18 M6 satırı, Ek A (Hafıza, Haftalık rapor, Graf, PDF); CHANGELOG; RESULTS.md. Commit `docs: mobile M6 results`.

**M6 çıkış ölçütü:** Yeni gereksinim tablosundaki Y ve O satırlarının testleri geçti (MOB-MEM-003 yalnız kapı geçtiyse); telefon kabul turu temiz; 6.10 Step 4'teki haftada `memory/` altında çakışma kopyası 0.

## Ayberk'in kararları

| # | Karar | Seçenekler ve sonucu | Önerim |
|---|---|---|---|
| K1 | Kapsam ve sıra | Tam kapsam (widget, hafıza, anlamsal arama ölçümü, PDF, graf) ya da yalnız M6a + M6b; PDF ve graf sonraya kalabilir | Tam kapsam, bu sırayla. AI pack, uygulama kilidi, çöp listesi, tablet, Wear OS, iOS dışarıda |
| K2 | Süren bir haftalık senkron denemesi (5.12) sırasında ne yapılsın | (a) 6.1 düzeltmesi şimdi yazılıp iki cihaza kurulur, 7 gün sayımı kurulumdan yeniden başlar. (b) Şimdi yazılır, deneme bitince kurulur; o zamana kadar hafıza dosyasında çakışma çıkarsa nedeni bu hata olabilir. (c) M6 kodu deneme bitene kadar hiç başlamaz (spec §18'in kuralı) | (a); öbür task'ların kodu da deneme sürerken ilerler, telefona kurulmaz |
| K3 | Telefonda söylenen bilgiyi ortak hafıza dosyasına kim yazsın | Yazar cihaz (genelde masaüstü): çakışma olmaz, ama bilgi dosyaya masaüstü açılınca girer; telefon o arada bilgiyi yine kullanır. Her cihaz kendi dosyasını yazar: bekleme yok, ama aynı konu iki dosyada çelişebilir | Yazar cihaz |
| K4 | Anlamsal arama telefona gelsin mi | Ölçüm kapısı geçerse gelir: 334 MB indirme ve ikinci model süreci. Geçmezse kelime araması + bağ kalır; telefona daha önce inmiş 334 MB dosya silinir | 6.6'daki sınırlarla ölçüp ona göre karar vermek **Karar (2026-12-23): gelecek** |
| K5 | Widget ana ekranda neyi göstersin | Görev başlıkları açıkta (telefonu eline alan görür) ya da yalnız sayı ("3 görev") | Başlıklar, dokununca tamamla / geri aç, hızlı not düğmesi |
| K6 | PDF kütüphanesi (PDFium) indirilsin mi | 3,3 MB, bir kez, 6.8 başlarken; APK da birkaç MB büyür. Hayırsa 6.8 yapılmaz | Evet |

## Denetim notu

Plan 2026-12-22'de üç bağımsız alt agent'a denetletildi (spec'e göre, koda göre, iç tutarlılık). Kritik ve orta bulgular kaynaktan doğrulanıp bu metne işlendi.
