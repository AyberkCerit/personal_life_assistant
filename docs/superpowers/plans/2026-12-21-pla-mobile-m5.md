# PLA Mobil M5 Uygulama Planı — Senkron (cihaz günlükleri)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Aynı vault'u kullanan masaüstü ve telefonun `pla.db` değişikliklerini, kullanıcının zaten kullandığı dosya senkron aracı üzerinden, sunucusuz ve çift görev/çift bildirim olmadan birleştirmek (spec §9, MS-5).

**Architecture:** Her cihaz `pla.db`'deki değişiklikleri SQLite trigger'larıyla `sync_outbox` tablosuna toplar; günlük yazıcı bu tabloyu `<vault>/.pla/sync/<device_id>/<YYYY-MM>.jsonl` dosyasına yalnız ekleyerek boşaltır (her dosyanın tek yazarı var). Okuyucu diğer cihazların günlüklerini imleçle okur; uygulayıcı her alanı hibrit mantıksal saatle (HLC) "son yazan kazanır" kuralıyla uygular, §9.4-6 çakışma tablosundaki istisnalarla. Blok kimliği cihazlar arası taşınmaz: günlük blok imzası `(note_path, text_hash)` taşır, yerelde blok yoksa kayıt `sync_pending`'de bekler. Uygulama sırasında `sync_state.muted` satırı trigger'ları susturur (yankı yok). Kod `crates/pla-core/src/sync/` altında, masaüstü ve telefon aynı kodu çalıştırır (MOB-SYN-005).

**Tech Stack:** Rust stable (pla-core, rusqlite 0.43 bundled SQLite'ın JSON1 fonksiyonları, serde_json), Tauri kabuğu (masaüstü + Android), Svelte 5 (ayar ekranı). Yeni crate yok: özellik testleri için kendi küçük PRNG'miz (indirme gerekmez).

**Spec:** `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` v1.1 (§9 tamamı, §12.8 MOB-SYN-001…010, §14 NFR-MOB-SYN-001/002, §15 test tablosu "Senkron", §18 M5). Üst plan: `docs/superpowers/plans/2026-11-23-pla-mobile-android.md` (M5 satırı). Önceki aşamalardan hazır olanlar: cihaz kimliği ve kalp atışı (`device.rs`, §9.4-7), cihaz kimlikli yedek adları, deterministik rutin kimlikleri (`routines.rs` `uuid_v5`, §9.4-2), çok cihaz uyarısı (MOB-VLT-006).

## Global Constraints

- Masaüstü davranışı senkron kapalıyken değişmez (İK-14): trigger'lar yalnız `sync_state` içinde `enabled` satırı varken yazar. Her PR'da `test.yml` (Linux + Windows `cargo test`, clippy, rustfmt, svelte-check, vitest) ve `android.yml` yeşil; commit öncesi `cargo fmt --all`; commit mesajları İngilizce, Conventional Commits.
- `pla.db` asla vault'a konmaz; vault'a yalnız `.pla/sync/<kendi device_id>/…` yazılır (MOB-SYN-001, §9.5).
- Günlük satırı tek satır JSON, `\n` ile biter; `\n` ile bitmeyen son satır yok sayılır ve sonraki okumada yeniden denenir (§9.3 "yarım satır").
- Her satırda şema sürümü `v`; bu sürüm `LOG_VERSION = 1`. Bilinmeyen ya da bozuk satır atlanır, okuma sürer, uyarı bir kez gösterilir (MOB-SYN-004).
- HLC eşitliğinde cihaz kimliği deterministik karar verir (§9.3 "saat kayması").
- Silme ve "kullanıcı kazanır" kalıcıdır; tombstone en az 180 gün tutulur; bir cihaz yalnız kendi günlüğünü sıkıştırır (§9.3).
- Dışarıdan gelen bloklar için talep bekleme süresi varsayılan 10 dk (ayar); cihazın kendi editöründe yazılan blok beklemeden çıkarılır (§9.3, denetçi notu 2).
- Gerçek Obsidian vault'u hiçbir testte kullanılmaz; iki cihaz denemesi sentetik ya da Ayberk'in onayladığı ayrı bir vault'la.
- İnternetten indirme gerekirse önce boyutu söylenip Ayberk'ten onay alınır.

## Review Focus

1. **Senkron aracı aynı anda yarım dosya bırakır** (Drive, Syncthing geçici dosyası): okuyucu yarım satırı uygulamamalı, imleç ilerlememeli. → Task 5.3 `reader_ignores_unterminated_last_line`.
2. **Uygulama yankısı:** uzak kaydı uygularken trigger yeni outbox kaydı üretirse iki cihaz sonsuza dek birbirine yazar. → Task 5.2 `muted_connection_writes_no_outbox`, Task 5.4 `applying_remote_entry_does_not_echo`.
3. **Yalnız yerel alan değişikliği** (`notified_at`, `reminder_seen_at`, `source_missing`) günlüğe gitmemeli; gitse bir cihazın bildirim gösterdiği diğerinde bildirimi susturur. → Task 5.2 `local_only_columns_are_not_logged`.
4. **Blok henüz bu cihaza gelmedi:** görev kaydı yabancı anahtar hatasıyla düşmemeli, beklemeli. → Task 5.4 `entry_for_unknown_block_waits_in_pending`.
5. **Aynı olay iki kez okunur** (imleç kaybı, yazıcı çöküşte aynı outbox satırını iki kez yazar): ikinci uygulama hiçbir şey değiştirmemeli. → Task 5.3 `event_id_is_stable_across_reflush`, Task 5.4 `applied_event_is_skipped`.

## Sıralama ve kapılar

| Task | Ne | Ne zaman |
|---|---|---|
| 5.1 | HLC | Hemen |
| 5.2 | Şema 012, trigger'lar, susturma | Hemen |
| 5.3 | Günlük biçimi, yazıcı, okuyucu | 5.1 + 5.2 |
| 5.4 | Uygulayıcı: alan LWW, blok imzası, `sync_pending`, silme | 5.3 |
| 5.5 | Çakışma tablosu §9.4-6 | 5.4 |
| 5.6 | Çıkarım talepleri ve imza eşleştirme (MOB-SYN-003) | 5.4 |
| 5.7 | Hatırlatıcı iptali iki platformda (MOB-SYN-005, NFR-MOB-SYN-002) | 5.4 |
| 5.8 | Katılma, önyükleme sırası, anlık görüntü ve sıkıştırma (MOB-SYN-008) | 5.4 |
| 5.9 | §9.5 dosya kuralları (`vault_id`, rapor cihazı, günlük not çakışması, hafıza yazarı) | 5.8 |
| 5.10 | Senkron döngüsü ve ayar ekranı (masaüstü + telefon) | 5.5–5.9 |
| 5.11 | Özellik testleri (NFR-MOB-SYN-001) | 5.5 (sonra her task'ta genişler) |
| 5.12 | İki cihazla 1 hafta gerçek kullanım | 5.10 telefona kurulunca; Ayberk'e sorulur |

---

### Task 5.1: Hibrit mantıksal saat

**Files:**
- Create: `crates/pla-core/src/sync/mod.rs`, `crates/pla-core/src/sync/hlc.rs`
- Modify: `crates/pla-core/src/lib.rs` (`pub mod sync;`)

**Interfaces:**
- Produces: `pub struct Hlc { pub wall_ms: u64, pub counter: u32, pub device: String }` (`Ord` alan sırasıyla: duvar, sayaç, cihaz); `Hlc::encode(&self) -> String` sabit genişlikli metin `"{wall_ms:016}-{counter:08x}-{device}"`, böylece metin sırası = saat sırası; `Hlc::decode(&str) -> Option<Hlc>`; `pub struct Clock` ile `Clock::new(device, last: Option<Hlc>)`, `Clock::tick(&mut self, now_ms) -> Hlc` (yerel olay), `Clock::observe(&mut self, remote: &Hlc, now_ms)` (uzak olay görüldü).

- [x] **Step 1: Testler:** `tick_is_monotonic_when_wall_clock_goes_back` (now 1000 sonra 900 → ikinci > birinci), `tick_resets_counter_when_wall_advances`, `observe_moves_past_remote` (uzak 5000/3, yerel now 1000 → sonraki tick > uzak), `equal_wall_and_counter_order_by_device` (`"a…" < "b…"`), `encode_order_matches_ord` (rastgele 1 000 çift), `decode_rejects_garbage`.
- [x] **Step 2:** Uygula; standart HLC (Kulkarni 2014). `observe` uzak saati, yerel duvardan 24 saatten fazla ilerideyse yerel saati yalnız `now + 24h`'e kadar ilerletir (bozuk saatli cihaz herkesi geleceğe itmesin); kayıt yine uygulanır.
- [x] **Step 3:** `cargo test -p pla-core sync::hlc` yeşil; commit `feat(sync): hybrid logical clock`.

### Task 5.2: Şema 012, outbox trigger'ları, susturma

**Files:**
- Create: `crates/pla-core/migrations/pla/012_sync.sql`, `crates/pla-core/src/sync/outbox.rs`
- Modify: `crates/pla-core/src/db.rs` (migration listesi)

**Tablolar:** `sync_state(key PK, value)` (anahtarlar: `enabled`, `muted`, `hlc`); `sync_outbox(seq INTEGER PRIMARY KEY AUTOINCREMENT, tbl, row_id, op CHECK IN ('upsert','delete'), fields_json, at)`; `sync_field_clock(tbl, row_id, field, hlc, PK(tbl,row_id,field))`; `sync_applied(event_id PK, applied_at)`; `sync_pending(event_id PK, line TEXT, block_note, block_hash, queued_at)`; `sync_cursor(device_id, file, offset, PK(device_id, file))`.

**Senkronlanan sütunlar** (geri kalanı yerel):
- `task`: title, details, date, time, notify_at, status, origin, block, item_signature, user_modified, completed_at, created_at, updated_at, routine_id, routine_date, superseded_by. Yerel: notified_at, reminder_seen_at, source_missing.
- `metric_record`: type, value_json, unit, date, origin, block, item_signature, user_modified, created_at. Yerel: source_missing.
- `routine`: title, days_json, paused, origin, block, item_signature, user_modified, created_at, updated_at. Yerel: source_missing.
- `rejection`: block, item_signature, rejected_at.
- `block` alanı `block_id` yerine `[note_path, text_hash]` imzasıdır (§9.4-1); `block_id` NULL ise `null`.

**Trigger biçimi:** her tablo için `AFTER INSERT`, `AFTER UPDATE`, `AFTER DELETE`; `WHEN EXISTS(enabled) AND NOT EXISTS(muted)`. Alanlar `json_patch('{}', json_object('title', CASE WHEN NEW.title IS NOT OLD.title THEN json_array(NEW.title) END, …))` ile yazılır: değişen alan `[değer]` dizisi olur (NULL'a çekilen alan `[null]`), değişmeyen alan `null` olup `json_patch` ile düşer. `fields_json = '{}'` ise satır yazılmaz (yalnız yerel sütun değişti).

**Interfaces:**
- Produces: `pub fn set_enabled(conn, bool) -> rusqlite::Result<()>`, `pub fn is_enabled(conn) -> rusqlite::Result<bool>`, `pub fn with_muted<T>(conn, f: impl FnOnce() -> rusqlite::Result<T>) -> rusqlite::Result<T>` (savepoint içinde `muted` satırını ekler, sonunda siler; hata olursa geri alır), `pub struct OutboxRow { seq: i64, tbl: String, row_id: String, op: Op, fields: serde_json::Map<String, Value>, at: String }`, `pub fn pending(conn, limit) -> rusqlite::Result<Vec<OutboxRow>>`.

- [x] **Step 1: Testler** (`sync::outbox`): `disabled_sync_writes_nothing`, `insert_logs_all_synced_fields`, `update_logs_only_changed_fields` (yalnız title değişti → `{"title":["x"]}`), `field_set_to_null_is_kept` (details NULL'a → `{"details":[null]}`), `local_only_columns_are_not_logged` (`reminders::mark_notified` sonrası outbox boş), `block_is_logged_by_signature`, `delete_is_logged`, `muted_connection_writes_no_outbox`, `muted_flag_is_cleared_after_error`.
- [x] **Step 2:** Migration ve `outbox.rs`. `db.rs` testindeki tablo listesi güncellenir.
- [x] **Step 3:** `cargo test -p pla-core` yeşil (mevcut testler etkilenmez: senkron kapalı); commit `feat(sync): capture pla.db changes in an outbox`.

### Task 5.3: Günlük biçimi, yazıcı ve okuyucu

**Files:**
- Create: `crates/pla-core/src/sync/log.rs`

**Satır:** `{"v":1,"id":"<device_id>:<seq>","dev":"<device_id>","hlc":"<Hlc::encode>","at":"<RFC 3339>","tbl":"task","row":"<id>","op":"upsert","data":{"status":["done"],…}}`. `id` outbox `seq`'inden türediği için aynı outbox satırı iki kez yazılırsa aynı olay kimliğini taşır.

**Interfaces:**
- Consumes: `Clock` (5.1), `outbox::pending` (5.2).
- Produces: `pub const LOG_VERSION: u32 = 1`; `pub struct Entry { v, id, dev, hlc: Hlc, at, tbl, row, op: Op, data: Map }`; `pub fn sync_dir(vault_root) -> PathBuf` (`.pla/sync`); `pub fn flush(conn, vault_root, device_id, now) -> Result<usize, SyncError>` (outbox → `<YYYY-MM>.jsonl` sonuna ekle + fsync; sonra tek işlemde `sync_field_clock`'u yaz, `sync_state.hlc`'yi kaydet, outbox satırlarını sil); `pub struct ReadBatch { entries: Vec<Entry>, skipped: usize }`; `pub fn read_new(conn, vault_root, own_device) -> Result<ReadBatch, SyncError>` (diğer cihaz klasörlerindeki dosyaları ad sırasıyla, `sync_cursor`'daki bayt konumundan okur; tam satırları döndürür, imleci yalnız tam satırların sonuna ilerletir); `pub fn advance_cursors(…)` okuyucunun döndürdüğü imleçleri uygulama başarılı olunca kaydeder.
- `SyncError` (`thiserror`): `Sqlite`, `Io`.

- [x] **Step 1: Testler:** `flush_appends_one_line_per_outbox_row_and_empties_outbox`, `flush_records_field_clocks`, `event_id_is_stable_across_reflush` (dosyaya yazıldı, outbox silinmeden çöktü → yeniden flush aynı `id`), `month_file_follows_entry_time`, `reader_skips_own_device`, `reader_ignores_unterminated_last_line` (sonra satır tamamlanınca okunur), `reader_skips_malformed_and_newer_version_lines_and_counts_them`, `reader_resumes_from_cursor`.
- [x] **Step 2:** Uygula. Dosyaya ekleme `OpenOptions::append` + `sync_data`; klasör yoksa oluşturulur.
- [x] **Step 3:** `cargo test -p pla-core sync::` yeşil; commit `feat(sync): append-only device logs`.

### Task 5.4: Uygulayıcı

**Files:** Create `crates/pla-core/src/sync/apply.rs`.

**Interfaces:**
- Consumes: `Entry`, `with_muted`, `Clock::observe`.
- Produces: `pub fn apply(conn, clock: &mut Clock, entries: &[Entry], now) -> Result<ApplyReport, SyncError>`; `pub struct ApplyReport { applied, skipped_seen, pending, cancelled_reminders: Vec<String> }`; `pub fn retry_pending(conn, clock, now)` (bloklar oluştuktan sonra indeks/pipeline çağırır).

**Kurallar:** `sync_applied`'da olan olay atlanır. Her alan için `sync_field_clock`'taki HLC'den büyükse yazılır ve saat güncellenir; satır yoksa `upsert` satırı oluşturur (eksik NOT NULL alanlar olaydan gelir; gelmiyorsa beklemeye alınır). `block` imzası yerel `block`'ta (`missing = 0`, aynı `note_path` + `text_hash`) aranır; yoksa olay `sync_pending`'e. `delete` bir tombstone yazar (`sync_field_clock`'ta `field = '__deleted'`) ve satırı siler; daha eski HLC'li upsert artık satırı geri getirmez. Hepsi `with_muted` içinde, olay başına savepoint.

- [x] **Step 1: Testler:** iki bellek içi cihaz (iki `tempdir` + ortak vault) üzerinde: `remote_task_appears_locally`, `newer_field_wins_older_is_ignored`, `different_fields_merge`, `applied_event_is_skipped`, `applying_remote_entry_does_not_echo`, `entry_for_unknown_block_waits_in_pending` (sonra blok indekslenince `retry_pending` uygular), `delete_beats_older_and_newer_edit` (§9.4-6 satır 1), `local_unflushed_edit_wins_over_an_older_remote_one` (outbox'ta bekleyen yerel alan uzak değeri almaz; flush'ta daha büyük HLC alacağı için iki cihaz aynı değerde birleşir, döngü sırasından bağımsız), `an_edit_of_a_row_not_here_yet_waits`, `same_rejection_on_both_devices_stays_one`, `unknown_tables_and_columns_never_reach_sql` (sütun adları `synced_columns` beyaz listesinden).
- [x] **Step 2:** Uygula; commit `feat(sync): apply other devices' logs field by field`.

### Task 5.5: Çakışma tablosu (§9.4-6, MOB-SYN-010)

**Files:** Modify `sync/apply.rs`.
- Tamamla × Ertele: ertele `status`'a dokunmadığı için alan LWW zaten `done` bırakır; ek kural, `status = done` olan görevde uzak `notify_at` değişimi hatırlatıcıyı yeniden kurmaz. `status` alanında iki cihaz farklı değer yazarsa (ör. biri tamamladı, öbürü "geri al" ile açtı) HLC kazanır, çünkü ikisi de kullanıcı eylemidir.
- `completed_at`: iki cihaz da tamamladıysa en erken değer.
- `rejection`: imzası eşleşen yerel öğe ret edilir; aynı imzayla yeni çıkarım öğe üretmez (kullanıcı kazanır).
- [x] Testler: `complete_beats_snooze`, `double_complete_keeps_earliest_completed_at`, `rejection_beats_reextraction` (iki cihaz aynı öğeyi ayrı kimlikle çıkarmış, biri ret etmiş: ikisinde de öğe kalmaz), aynı alan için HLC kuralı Task 5.4'teki `newer_field_wins_older_is_ignored`'da. Ret, eşleşen yerel öğeyi `user_modified` olsa da siler (Düzenle × Sil satırı); rutinlerin ret yan etkileri ret eden cihazın günlüğünden zaten gelir, ayrı kimlikli rutin kopyaları Task 5.6'ya kalır. Commit `feat(sync): resolve conflicts as in the spec's table`.

### Task 5.6: Çıkarım talepleri ve imza eşleştirme (MOB-SYN-003)

**Files:** Modify `sync/log.rs` (`tbl = "claim"` olayı: `{note, hash}`), `pipeline/mod.rs` (kuyruk işleyicisi), Create `sync/claims.rs`.
- Bir cihaz bloğu çıkarınca `claim` yazar. Dış değişiklik olarak gelen blok için kuyruk işleyici önce talep var mı bakar; varsa çıkarmaz, öğeler günlükten gelir. Yoksa `claim_wait_minutes` (varsayılan 10, ayar) kadar `extraction_queue` öğesini erteler (`lease_until` gibi bir `not_before` sütunu; migration 013).
- İki cihaz çevrimdışı aynı bloğu çıkarırsa uygulayıcı imza eşleştirmesiyle (not + blok hash + tür + normalize başlık + tarih) ikinci öğeyi siler, `superseded_by` benzeri bir bağla birinciye bağlar ve hatırlatıcısını iptal eder.
- [x] Testler: `claimed_block_is_not_extracted_again`, `external_block_waits_for_claim_then_extracts`, `a_claim_found_at_once_needs_no_wait`, `own_editor_block_is_extracted_without_waiting`, `a_device_alone_does_not_wait`, `a_claim_from_another_device_is_kept`, `offline_double_extraction_keeps_one_item_and_one_reminder`, `same_item_on_another_date_is_not_merged`.
- **Yapılan (2026-12-21):** talep, `block.extracted_hash` değişince migration 013'ün trigger'ıyla günlüğe `tbl = "claim"`, `row = [note_path, hash]` olarak gider; uzak talep `sync_claim`'e. Başka cihazın talebini devralmak susturulmuş yapılır (talep sayılmaz). Bekleme `extraction_queue.not_before`'da; yalnız senkron açık, kanal `auto` ve başka bir cihaz biliniyorsa (`sync_cursor` ya da `sync_claim` satırı). Çift çıkarımda her cihaz küçük kimlikli kopyayı tutar (sıra bağımsız). Bağlama: imza = aynı blok + `item_signature` (tür + normalize başlık) + `date`; yalnız `task` ve `metric_record` (rutin kimlikleri zaten deterministik).
- **Açık (5.10'a):** worker bekleyen notu `not_before` geçince yeniden işlemeli ve telefonun "kuyruk bitti" hesabı (`runtime.rs` `queued == 0`) zamanı gelmemiş notları saymamalı. Denetçi zayıf nokta 1 (iki cihazda farklı düzenlenmiş blok → farklı `block_id` imzası) bu eşleştirmeyle yakalanmaz; aynı not + imza + tarih ile blok dışı eşleştirme gerekirse 5.11 özellik testleri gösterecek.

### Task 5.7: Hatırlatıcı iptali (MOB-SYN-005, NFR-MOB-SYN-002)

**Files:** Modify masaüstü hatırlatıcı zamanlayıcısı (`apps/desktop/src-tauri`, `due_reminders` döngüsü) ve Android alarm plugin'inin yeniden kurma çağrısı.
- `ApplyReport::cancelled_reminders` boş değilse masaüstü bildirim kuyruğundan, Android `AlarmManager`'dan bu görevlerin alarmı kaldırılır; uygulama öndeyken senkron döngüsü ≤ 1 dk'da bir çalışır, arka planda WorkManager bakımında ve alarm tetiklenişinde (başsız kapı önce `read_new` + `apply` yapar, görev artık `done` ise bildirim göstermez).
- [x] Testler: `two_rounds_carry_a_completion_across` (pla-core `sync::cycle`), `a_reminder_completed_on_another_device_is_not_shown`, `the_phone_drops_the_alarm_of_a_task_completed_elsewhere`, `sync_runs_at_most_once_a_minute_and_not_while_off` (scheduler), `a_rung_alarm_for_a_task_completed_elsewhere_shows_nothing`, `a_failing_sync_does_not_cost_a_reminder` (headless).
- **Yapılan (2026-12-21):** `sync::cycle::run_once` (flush → oku → uygula → imleç → bekleyenleri yeniden dene) 5.10'dan öne alındı. Masaüstü ve telefon zamanlayıcısı, cihaz kimliği varken her tick'te en çok dakikada bir tur çalıştırır, hatırlatıcılardan önce; telefonda `upcoming` değişince `alarms_changed` alarmı zaten kaldırıyor. Başsız alarm alıcısı (`gate_take_due`, `gate_next_alarms`) göstermeden önce bir tur yapar; senkron hatası loglanır, hatırlatıcı yine gösterilir. Zaten gösterilmiş masaüstü bildirimi geri alınmaz; bant listesi veritabanından okunduğu için `tasks_changed` ile düşer.

### Task 5.8: Katılma, önyükleme sırası, anlık görüntü (§9.4-3/4, MOB-SYN-008)

**Files:** Create `sync/snapshot.rs`; Modify `sync/mod.rs`, `recovery.rs` (yedekten geri yükleme teklifi).
- Senkron açılınca, vault'ta başka cihazın günlüğü varsa: en yeni `snapshot-<YYYY-MM>.json.gz` (yoksa boş) yüklenir, sonra tüm günlükler o anlık görüntünün HLC'sinden itibaren uygulanır; bu bitmeden çıkarım kuyruğu işlenmez (`sync_state.bootstrapped`).
- Sıkıştırma: cihaz yalnız kendi 12 aydan eski dosyalarını `snapshot`'a katlar; tombstone ≥ 180 gün kalır. `.gz` için yeni crate gerekiyorsa (flate2 ~100 KB) indirmeden önce sorulur; alternatif düz `snapshot-<YYYY-MM>.json`.
- [x] Testler: `enabling_publishes_existing_rows_once`, `extraction_waits_until_the_first_round`, `a_device_that_just_turned_sync_on_extracts_nothing_before_its_first_round`, `snapshot_plus_tail_equals_full_replay`, `compaction_drops_overwritten_writes_and_keeps_tombstones`, `compacting_again_folds_the_old_snapshot_in`, `a_device_that_already_applied_everything_changes_nothing`, `a_backup_from_a_device_that_syncs_this_vault_is_not_offered`.
- **Yapılan (2026-12-21):** `sync::join::enable` senkronu açarken cihazdaki tüm satırları (ve çıkarılmış bloklar için talepleri) outbox'a koyar; trigger'lar yalnız sonraki değişiklikleri görür. `bootstrapped` bayrağı ilk `run_once` sonunda konur, o zamana kadar `process_queue` hiçbir şey çıkarmaz (MOB-SYN-008). Anlık görüntü `snapshot-<YYYY-MM>.jsonl` (gz yerine düz JSONL, yeni crate yok): her alanın en yeni yazımı, satırın ilk yazımı bütün (satırı oluşturmak her sütunu ister), her silme (süresiz tombstone), blok başına bir talep; olay kimlikleri korunur. Okuyucu anlık görüntüyü ay dosyalarından önce okur. Sıkıştırma günlük bakımda, senkron açıkken. Senkronlu vault'ta senkron yapan cihazın yedeği otomatik teklif edilmez (katılma yolu günlük).

### Task 5.9: §9.5 dosya kuralları

**Files:** Modify `vault.rs` (`vault_id`), `report.rs`, `jobs.rs`, `notes.rs` (bugünün notu), `recall/` (hafıza yazarı), `settings.rs` (`report_device`, `memory_device`).
- `.pla/sync/` varken kopya tespiti devre dışı; `vault_id` yoksa yalnız oluşturan cihaz yazar, diğeri bekler ve uyarır.
- Haftalık rapor ve hafıza dosyalarını yalnız seçili cihaz yazar (varsayılan: masaüstü varsa masaüstü).
- `daily/` altında `*.sync-conflict*` kopyası görülürse birleştirme önerisi.
- [x] Testler her kural için bir tane; commit `feat(sync): one writer for each vault file`.
- **Yapılan (2026-12-21):** Ayar yerine deterministik seçim (`sync::writer::is_writer`): her cihaz vault'taki kalp atışlarından aynı sonuca varır, ayarın cihazlar arasında taşınması gerekmez. Sıra: masaüstü telefondan önce, sonra küçük cihaz kimliği; 30 gündür görülmeyen cihaz düşer. Senkron kapalıyken herkes yazar. Zamanlayıcı rapor istemeden, işçi hafıza yazmadan önce sorar. `.pla/sync/<cihaz>` varken `vault_id` yazılmaz (`VaultError::ConfigNotSynced`, arayüzde `error.config_not_synced`) ve kopya tespiti atlanır. `sync::daily`: `daily/` altında `*.sync-conflict*` kopyalarını bulur, satır satır birleştirir; bu kopyalar artık çıkarılmaz. Birleştirme önerisinin arayüzü 5.10 ayar ekranında. Bugünün notu ve kullanıcının elle istediği rapor her cihazda açık kalır.

### Task 5.10: Senkron döngüsü ve ayar ekranı

**Files:** Create `sync/cycle.rs` (`pub fn run_once(…) -> SyncStatus`: flush → read_new → apply → advance_cursors → retry_pending); Modify Tauri komutları (masaüstü + Android), `apps/desktop/src/lib/settings/`, i18n TR/EN.
- Ayarlar: "Bu vault'u diğer cihazlarla eşitle" anahtarı (açılınca katılma akışı), son eşitleme zamanı, atlanan satır uyarısı (bir kez), talep bekleme süresi, rapor cihazı. MOB-VLT-006 uyarısı senkron açıkken gösterilmez, "Eşitlemeyi aç" eylemi eklenir.
- [x] Testler: `run_once` uçtan uca iki cihaz; vitest ayar bileşeni mantığı.
- **Yapılan (2026-12-21):** `run_once` 5.7'de geldi; şimdi son tur zamanını ve atlanan satır sayısını `sync_state`'e yazar, `cycle::status` bunları ve bekleyen girdileri verir. `pipeline::due_count`/`next_deferred`: işçi durumu yalnız vakti gelmiş notları sayar (telefon servisi yalnız bekleyen notlar için açık kalmaz), işçi tick'i talep süresi dolunca ya da ilk senkron turu bitince kuyruğu kendisi yeniden çalıştırır. Tauri: `sync_status`, `sync_set` (açınca "yalnız notlar" kalkar), `sync_skipped_seen`, `sync_merge_conflict`; `other_devices` senkron açıkken boş. Arayüz: Ayarlar › Kasa altında `Sync.svelte`; telefon uyarısında "Eşitlemeyi aç". Plandan sapma: rapor cihazı ayarı yok (5.9 otomatik seçim), talep bekleme süresi ayarı yok (10 dk sabit).
- Testler: `status_tells_the_last_round_and_skipped_lines_once`, `a_waiting_note_is_not_due_until_its_time`, `notes_held_for_the_first_sync_round_are_extracted_once_it_ran` (işçi), `sync.test.ts`.

### Task 5.11: Özellik testleri (NFR-MOB-SYN-001)

**Files:** Create `crates/pla-core/tests/sync_properties.rs`.
- Kendi PRNG'miz (xorshift64*, tohum testte yazılır, hata olursa tohum basılır). 2–3 sahte cihaz; rastgele 10 000 işlem (ekle, düzenle, tamamla, ertele, sil, ret, not düzenle → blok değişir), rastgele senkron gecikmesi ve çevrimdışı dönemler; sonunda herkes her şeyi gördükten sonra tüm cihazların senkronlanan sütunları **aynı** ve kayıp güncelleme 0 (her cihazın son yazdığı alan değeri, daha büyük HLC'li bir yazma yoksa, sonuçta duruyor).
- CI'da 10 000 işlem; yerelde `PLA_SYNC_PROP_ITERS` ile büyütülür.
- [x] **Yapılan (2026-12-21):** `tests/sync_properties.rs`: 2 ve 3 cihaz, görev ekle/düzenle/tamamla/geri al/sil, ±5 dk saat kayması, her cihazın kendi vault kopyası ve dosyaları geç taşıyan sahte eşitleme aracı, 6 saate kadar çevrimdışı. Kontroller: tüm cihazlarda senkron sütunlar aynı; outbox ve bekleyenler boş; title/details/date/time en büyük HLC'li yazımı taşıyor; silinen geri gelmiyor; tüm günlükler anlık görüntüye katlandıktan sonra katılan yeni cihaz da aynı. Kapsam dışı: çıkarım/blok/ret/rutin akışları (5.4–5.6 birim testleri kapsıyor).
- **Testin bulduğu iki hata, düzeltildi:** (1) "en erken tamamlanma kazanır" kuralı yerel duruma bakıyordu; arada geri alma varken günlüklerin geliş sırası sonucu değiştiriyordu. Şimdi `sync_completion` (migration 014) her tamamlama/geri almayı saatiyle tutar, `settle_completion` son geri almadan sonraki en erken tamamlamayı seçer; sıkıştırma bu geçmişi korur. (2) Çevrimdışı uzun dönemde 500'lük flush grupları arasında aynı görevin sonraki değişikliği yerel tamamlanmanın yerleşmesini atlatıyordu; yerleştirme artık tüm gruplardan sonra. Birim testleri: `earliest_completion_does_not_depend_on_arrival_order`, `a_completion_flushed_in_an_earlier_batch_still_settles`. 4 ek tohum ve 50 000 işlem de geçti.

### Task 5.12: İki cihazla 1 hafta gerçek kullanım

- Ayberk'e sorulur: masaüstü + telefon, ayrı deneme vault'u, Syncthing ya da Drive. Günlük not: çift görev, çift bildirim, kaçan güncelleme, `sync_pending`'de takılan kayıt sayısı. Bulgular bu plana ve spec §18 M5 satırına işlenir.
