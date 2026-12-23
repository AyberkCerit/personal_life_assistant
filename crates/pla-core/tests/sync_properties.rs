//! NFR-MOB-SYN-001 (M5 plan Task 5.11): random operations on 2–3 devices, with clock skew, file
//! sync that arrives late and devices that stay offline for a while. Once every device has seen
//! every log, all devices hold the same synced data, and no update is lost: every field holds the
//! value of the log entry with the greatest clock that wrote it, and a deleted row is gone everywhere.
//! Any device also proposes memory lines and the first one, the writer, puts them into its memory
//! files (MOB-MEM-001), as it does with its own turns, some of them late. In the end no proposal
//! waits anywhere, every line is there once, and each topic's active line is the one said last,
//! whatever order the logs arrived in. (Said by one true clock: with skewed clocks "last" itself is
//! only as exact as the skew.)
//!
//! The devices also extract the same paragraphs without having read each other, each in its own words
//! (MOB-SYN-003, user test finding B-05), while the users edit, finish and delete those tasks and the
//! notes change. In the end every device shows the same tasks, no task is hidden behind one that is
//! gone, nothing a user touched is hidden, and copies nobody touched are down to one.
//!
//! `PLA_SYNC_PROP_ITERS` (default 10 000 operations) and `PLA_SYNC_PROP_SEED` reproduce a run; the
//! seed is printed first, so a failure can be run again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset, TimeZone};
use pla_core::db::open_databases;
use pla_core::extraction::parse_extraction;
use pla_core::lang::Lang;
use pla_core::pipeline::items::apply_block_items;
use pla_core::recall::{apply_said, inbox, parse, topic_key, Change, Kind, Proposal, Role};
use pla_core::sync::cycle::run_once;
use pla_core::sync::hlc::Hlc;
use pla_core::sync::log::{sync_dir, Entry};
use pla_core::sync::outbox::{synced_columns, Op};
use pla_core::tasks::{add_task, delete_task, edit_task, set_done, TaskInput};
use pla_core::vault::{open_vault, Vault};
use rusqlite::Connection;
use serde_json::Value;

/// xorshift64*: small, and the same sequence everywhere for a seed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

struct Device {
    id: String,
    conn: Connection,
    /// Each device sees its own copy of the vault; `carry` is the file sync tool.
    vault: PathBuf,
    skew_ms: i64,
    offline_until: u64,
    _dir: tempfile::TempDir,
}

impl Device {
    fn now(&self, global_ms: u64) -> DateTime<FixedOffset> {
        let ms = global_ms as i64 + self.skew_ms;
        FixedOffset::east_opt(3 * 3600).unwrap().timestamp_millis_opt(ms).unwrap()
    }
    /// What the user sees and acts on; every fifth paragraph's tasks they leave as they are.
    fn tasks(&self) -> Vec<String> {
        let mut s = self
            .conn
            .prepare("SELECT task_id FROM task WHERE status <> 'cancelled' AND CAST(COALESCE(substr(block_id, 2), '1') AS INTEGER) % 5 <> 0 ORDER BY task_id")
            .unwrap();
        s.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }
    fn sync(&self, global_ms: u64) {
        let ms = (global_ms as i64 + self.skew_ms) as u64;
        run_once(&self.conn, &self.vault, &self.id, ms).unwrap();
    }
}

/// The file sync tool: copies `from`'s log folder into `to`'s vault, whole files (as Syncthing does).
fn carry(from: &Device, to: &Device) {
    let src = sync_dir(&from.vault).join(&from.id);
    let Ok(files) = std::fs::read_dir(&src) else { return };
    let dst = sync_dir(&to.vault).join(&from.id);
    std::fs::create_dir_all(&dst).unwrap();
    for f in files {
        let f = f.unwrap();
        std::fs::copy(f.path(), dst.join(f.file_name())).unwrap();
    }
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

/// The synced columns of every task (but `block`: manual tasks have none), one map per device.
fn snapshot(conn: &Connection) -> BTreeMap<String, Vec<Value>> {
    let (_, cols) = synced_columns("task").unwrap();
    let cols: Vec<&str> = cols.iter().copied().filter(|c| *c != "block").collect();
    let sql = format!("SELECT task_id, {} FROM task", cols.iter().map(|c| format!("json_array({c})")).collect::<Vec<_>>().join(", "));
    let mut s = conn.prepare(&sql).unwrap();
    s.query_map([], |r| {
        let id: String = r.get(0)?;
        let vals: Vec<Value> = (1..=cols.len()).map(|i| serde_json::from_str::<Value>(&r.get::<_, String>(i).unwrap()).unwrap()).collect();
        Ok((id, vals))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn proposals(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM memory_inbox", [], |r| r.get(0)).unwrap()
}

/// Every active line in the writer's memory, by topic: a list, so a second line on a topic shows.
fn active_lines(vault: &Vault) -> Vec<(String, String)> {
    let file = vault.root.join(&vault.config.folders.memory).join(Role::About.file_name(Lang::Tr));
    let mut lines: Vec<_> = parse(Role::About, &std::fs::read_to_string(file).unwrap_or_default()).into_iter().map(|e| (e.topic, e.text)).collect();
    lines.sort();
    lines
}

/// How often each line stands in the writer's memory files, replaced ones in the archive included.
fn memory_lines(vault: &Vault) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    for role in [Role::About, Role::Archive] {
        let file = vault.root.join(&vault.config.folders.memory).join(role.file_name(Lang::Tr));
        for e in parse(role, &std::fs::read_to_string(file).unwrap_or_default()) {
            *found.entry(e.text).or_default() += 1;
        }
    }
    found
}

/// Every entry in every device's log, read from one vault that holds them all.
fn all_entries(vault: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    for dev in std::fs::read_dir(sync_dir(vault)).unwrap() {
        for f in std::fs::read_dir(dev.unwrap().path()).unwrap() {
            let text = std::fs::read_to_string(f.unwrap().path()).unwrap();
            out.extend(text.lines().filter_map(Entry::parse));
        }
    }
    out
}

/// The paragraphs of the vault's notes, known to every device from the start: `p<k>`, one bill each.
fn add_paragraphs(conn: &Connection, n: u64) {
    for k in 0..n {
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text_hash, first_seen_at, last_seen_at) VALUES (?1, ?1 || '.md', 0, 'h', 'x', 'x')",
            [format!("p{k}")],
        )
        .unwrap();
    }
}

/// What a device's model makes of paragraph `k`: one task in its own words, sometimes two.
fn extract(d: &Device, k: u64, titles: &[String], date: &str, now: DateTime<FixedOffset>) {
    let time = if k.is_multiple_of(3) { r#","time":"10:00""# } else { "" };
    let items: Vec<String> = titles.iter().map(|t| format!(r#"{{"type":"task","title":"{t}","when":{{"date":"{date}"{time}}}}}"#)).collect();
    let answer = parse_extraction(&format!(r#"{{"items":[{}]}}"#, items.join(","))).unwrap();
    apply_block_items(&d.conn, &format!("p{k}"), now.date_naive(), &answer, &Default::default(), None, now).unwrap();
}

/// The tasks of paragraph `k` a device shows: (id, title), untouched ones only when asked.
fn shown_of(conn: &Connection, k: u64, untouched: bool) -> Vec<(String, String)> {
    let mut s =
        conn.prepare("SELECT task_id, title FROM task WHERE block_id = ?1 AND status <> 'cancelled' AND (user_modified = 0 OR NOT ?2) ORDER BY 1").unwrap();
    s.query_map((format!("p{k}"), untouched), |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// The signature extraction gave, also of a linked copy (`sync::twins`: `twin|to|date|time|own`).
fn own_signature(s: &str) -> &str {
    s.strip_prefix("twin|").map_or(s, |l| l.splitn(4, '|').nth(3).unwrap())
}

fn run(seed: u64, devices: usize, iters: u64) {
    eprintln!("sync properties: seed {seed}, {devices} devices, {iters} operations");
    let mut rng = Rng(seed.max(1));
    let paragraphs = 1 + iters / 60;
    let mut extracted: HashSet<(usize, u64)> = HashSet::new();
    let mut two_from_one: HashSet<u64> = HashSet::new();
    let mut devs: Vec<Device> = (0..devices)
        .map(|i| {
            let dir = tempfile::tempdir().unwrap();
            let conn = open_databases(&dir.path().join("data")).unwrap().pla;
            add_paragraphs(&conn, paragraphs);
            pla_core::sync::join::enable(&conn).unwrap();
            let vault = dir.path().join("vault");
            std::fs::create_dir_all(&vault).unwrap();
            let id = char::from(b'a' + i as u8).to_string().repeat(32);
            let skew_ms = rng.below(10 * 60_000) as i64 - 5 * 60_000; // ±5 min
            Device { id, conn, vault, skew_ms, offline_until: 0, _dir: dir }
        })
        .collect();
    let writer = open_vault(&devs[0].vault).unwrap();
    let true_time = |global: u64| FixedOffset::east_opt(3 * 3600).unwrap().timestamp_millis_opt(global as i64).unwrap();
    // The writer's memory work: the proposals that reached it, then its own turns.
    let remember = |d: &Device, turns: &mut Vec<(Change, u64)>, global: u64| {
        inbox::drain(&writer, &d.conn, true_time(global), Lang::Tr, &|_| {}).unwrap();
        for (change, said) in turns.drain(..) {
            apply_said(&writer, &d.conn, &[change], true_time(said), true_time(global), Lang::Tr, &|_| {}).unwrap();
        }
    };
    let mut own_turns: Vec<(Change, u64)> = Vec::new();
    let mut proposed: Vec<String> = Vec::new();
    let mut last_said: BTreeMap<String, String> = BTreeMap::new();
    let mut global: u64 = 1_766_300_000_000;
    let mut counter = 0u64;
    for _ in 0..iters {
        global += 1 + rng.below(90_000); // up to 1.5 min between operations
        let d = rng.below(devices as u64) as usize;
        let roll = rng.below(118);
        counter += 1;
        let now = devs[d].now(global);
        let tasks = devs[d].tasks();
        let pick = |rng: &mut Rng| (!tasks.is_empty()).then(|| tasks[rng.below(tasks.len() as u64) as usize].clone());
        match roll {
            0..=19 => {
                let input = TaskInput { title: format!("iş {counter}"), date: rng.chance(50).then(|| "2026-12-24".into()), ..Default::default() };
                add_task(&devs[d].conn, &input, now).unwrap();
            }
            20..=49 => {
                if let Some(id) = pick(&mut rng) {
                    let input = TaskInput {
                        title: format!("düzenleme {counter}"),
                        details: rng.chance(50).then(|| format!("ayrıntı {counter}")),
                        date: rng.chance(50).then(|| format!("2026-12-{:02}", 1 + rng.below(28))),
                        time: rng.chance(30).then(|| format!("{:02}:{:02}", rng.below(24), rng.below(60))),
                        remind: None,
                    };
                    edit_task(&devs[d].conn, &id, &input, now).unwrap();
                }
            }
            50..=62 => {
                if let Some(id) = pick(&mut rng) {
                    set_done(&devs[d].conn, &id, rng.chance(80), now).unwrap();
                }
            }
            63..=66 => {
                // An extracted task is rejected by its title: only where the user has one task of the
                // paragraph, and in paragraphs whose note does not change (the odd ones).
                let paragraph =
                    |id: &str| devs[d].conn.query_row("SELECT block_id FROM task WHERE task_id = ?1", [id], |r| r.get::<_, Option<String>>(0)).unwrap();
                if let Some(id) = pick(&mut rng) {
                    let k: Option<u64> = paragraph(&id).map(|b| b[1..].parse().unwrap());
                    if k.is_none_or(|k| k % 2 == 1 && shown_of(&devs[d].conn, k, false).len() == 1) {
                        delete_task(&devs[d].conn, &id, now).unwrap();
                    }
                }
            }
            67..=86 => {
                if devs[d].offline_until <= global {
                    devs[d].sync(global);
                }
            }
            87..=96 => {
                // the file sync tool brings one device's log to another, late
                let to = rng.below(devices as u64) as usize;
                if to != d && devs[to].offline_until <= global && devs[d].offline_until <= global {
                    carry(&devs[d], &devs[to]);
                }
            }
            97..=99 => devs[d].offline_until = global + rng.below(6 * 3_600_000), // offline for up to 6 hours
            100..=104 => {
                let text = format!("öneri {counter}");
                let topic = format!("konu {}", rng.below(8));
                last_said.insert(topic_key(&topic), text.clone());
                let line = Proposal { text: text.clone(), topic, role: Role::About, person: None, kind: Kind::Said, source: None };
                if d == 0 {
                    own_turns.push((Change::Add(line), global));
                } else {
                    inbox::propose(&devs[d].conn, &[Change::Add(line)], true_time(global)).unwrap();
                }
                proposed.push(text);
            }
            105..=107 => remember(&devs[0], &mut own_turns, global),
            108..=115 => {
                // Extracted here before another device's items (its claim) arrived.
                let k = rng.below(paragraphs);
                let known: i64 = devs[d]
                    .conn
                    .query_row(
                        "SELECT (SELECT COUNT(*) FROM task WHERE block_id = ?1) + (SELECT COUNT(*) FROM rejection WHERE block_id = ?1)",
                        [format!("p{k}")],
                        |r| r.get(0),
                    )
                    .unwrap();
                if known == 0 && extracted.insert((d, k)) {
                    let words = ["Fatura ödemesi", "Faturayı öde", "Fatura öde", "Faturaları ödemek"];
                    let first = rng.below(4) as usize;
                    let mut titles = vec![format!("{} {k}", words[first])];
                    if rng.chance(20) {
                        titles.push(format!("{} {k}", words[(first + 1) % 4]));
                        two_from_one.insert(k);
                    }
                    extract(&devs[d], k, &titles, "2026-12-25", now);
                }
            }
            _ => {
                // The note's day changed; the model gives the task's title again.
                let k = rng.below(paragraphs) / 2 * 2;
                if let Some((_, title)) = shown_of(&devs[d].conn, k, true).first() {
                    extract(&devs[d], k, std::slice::from_ref(title), &format!("2026-12-{}", 26 + rng.below(3)), now);
                }
            }
        }
    }
    // Everyone back online: rounds until every device has seen every log.
    for dev in &mut devs {
        dev.offline_until = 0;
    }
    for round in 0..8 {
        global += 60_000;
        if round == 2 {
            remember(&devs[0], &mut own_turns, global); // the writer has every proposal now
        }
        for d in &devs {
            d.sync(global);
        }
        for a in &devs {
            for b in &devs {
                if a.id != b.id {
                    carry(a, b);
                }
            }
        }
        for d in &devs {
            d.sync(global);
        }
    }

    // 1. Every device holds the same synced data.
    let first = snapshot(&devs[0].conn);
    for d in &devs[1..] {
        let other = snapshot(&d.conn);
        assert_eq!(first.len(), other.len(), "seed {seed}: device {} has another set of tasks", d.id);
        let (_, cols) = synced_columns("task").unwrap();
        let cols: Vec<&str> = cols.iter().copied().filter(|c| *c != "block").collect();
        for (row, a) in &first {
            let b = &other[row];
            let diff: Vec<String> = cols.iter().zip(a.iter().zip(b)).filter(|(_, (x, y))| x != y).map(|(c, (x, y))| format!("{c}: {x} / {y}")).collect();
            assert!(diff.is_empty(), "seed {seed}: device {} differs on {row}: {diff:?}", d.id);
        }
    }
    // Nothing waits any more, nothing is left unsent.
    for d in &devs {
        let left: i64 = d.conn.query_row("SELECT (SELECT COUNT(*) FROM sync_outbox) + (SELECT COUNT(*) FROM sync_pending)", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "seed {seed}: device {} has entries left", d.id);
    }
    // No task is hidden behind one that is gone, and none a user touched is hidden.
    let (mut linked, mut single) = (0, 0);
    let row_of = |id: &str| devs[0].conn.query_row("SELECT item_signature FROM task WHERE task_id = ?1", [id], |r| r.get::<_, Option<String>>(0));
    let mut s = devs[0].conn.prepare("SELECT task_id, item_signature, status, user_modified FROM task WHERE block_id IS NOT NULL").unwrap();
    let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))).unwrap();
    for (id, signature, status, touched) in rows.map(Result::unwrap) {
        assert_eq!(status == "cancelled", signature.starts_with("twin|"), "seed {seed}: {id} is hidden without a link, or linked and shown");
        assert!(!(touched && status == "cancelled"), "seed {seed}: the user's {id} is hidden");
        let (mut at, mut steps) = (signature, 0);
        while let Some(link) = at.strip_prefix("twin|") {
            let to = link.split('|').next().unwrap();
            at = row_of(to).unwrap_or_else(|_| panic!("seed {seed}: {id} is hidden behind {to}, which is gone")).unwrap();
            steps += 1;
            assert!(steps < 10, "seed {seed}: {id} is hidden in a circle");
        }
        linked += usize::from(steps > 0);
    }
    // Copies nobody touched, one from each device and all of one day, are one task.
    for k in (0..paragraphs).filter(|k| !two_from_one.contains(k)) {
        let (rows, touched, days): (i64, i64, i64) = devs[0]
            .conn
            .query_row("SELECT COUNT(*), TOTAL(user_modified), COUNT(DISTINCT date) FROM task WHERE block_id = ?1", [format!("p{k}")], |r| {
                Ok((r.get(0)?, r.get::<_, f64>(1)? as i64, r.get(2)?))
            })
            .unwrap();
        if rows > 1 && touched == 0 && days == 1 {
            assert_eq!(shown_of(&devs[0].conn, k, false).len(), 1, "seed {seed}: paragraph {k} is shown more than once");
            single += 1;
        }
    }
    assert!(linked > 0 && single > 0 || iters < 10_000, "seed {seed}: no task was extracted twice");
    // No proposal waits, and each one reached the writer's memory once.
    for d in &devs {
        assert_eq!(proposals(&d.conn), 0, "seed {seed}: device {} still holds proposals", d.id);
    }
    let lines = memory_lines(&writer);
    for text in &proposed {
        assert_eq!(lines.get(text), Some(&1), "seed {seed}: {text}");
    }
    assert_eq!(lines.len(), proposed.len(), "seed {seed}: and nothing else is there");
    assert!(!proposed.is_empty() || iters < 200, "seed {seed}: nothing was proposed");
    assert_eq!(active_lines(&writer), last_said.into_iter().collect::<Vec<_>>(), "seed {seed}: what was said last is not what is remembered");
    // 2. No lost update: each plain field holds what the entry with the greatest clock wrote; a
    // deleted row is gone. (status and completed_at follow the earliest-completion rule, not the clock.)
    let entries = all_entries(&devs[0].vault);
    let deleted: HashSet<&str> = entries.iter().filter(|e| e.tbl == "task" && e.op == Op::Delete).map(|e| e.row.as_str()).collect();
    let mut newest: HashMap<(&str, &str), (&Hlc, &Value)> = HashMap::new();
    for e in entries.iter().filter(|e| e.tbl == "task" && e.op == Op::Upsert) {
        for (field, value) in &e.data {
            let slot = newest.entry((e.row.as_str(), field.as_str())).or_insert((&e.hlc, value));
            if e.hlc > *slot.0 {
                *slot = (&e.hlc, value);
            }
        }
    }
    // A rejection takes the other devices' copies of that title along, without entries of their own.
    let rejections: HashSet<(String, &str)> =
        entries.iter().filter(|e| e.tbl == "rejection").map(|e| (e.data["block"][0].to_string(), e.data["item_signature"][0].as_str().unwrap())).collect();
    let made = entries.iter().filter(|e| e.tbl == "task" && e.data.contains_key("block"));
    let rejected: HashSet<&str> = made
        .filter(|e| e.data["item_signature"][0].as_str().is_some_and(|s| rejections.contains(&(e.data["block"][0].to_string(), own_signature(s)))))
        .map(|e| e.row.as_str())
        .collect();
    let (_, cols) = synced_columns("task").unwrap();
    let cols: Vec<&str> = cols.iter().copied().filter(|c| *c != "block").collect();
    let mut checked = 0;
    for ((row, field), (_, value)) in &newest {
        if deleted.contains(row) {
            assert!(!first.contains_key(*row), "seed {seed}: deleted task {row} came back");
            continue;
        }
        if rejected.contains(row) {
            assert!(!first.contains_key(*row), "seed {seed}: rejected task {row} came back");
            continue;
        }
        if !["title", "details", "date", "time"].contains(field) {
            continue;
        }
        let at = cols.iter().position(|c| c == field).unwrap();
        let held = &first.get(*row).unwrap_or_else(|| panic!("seed {seed}: task {row} lost"))[at][0]; // json_array(col)
        assert_eq!(held, &value[0], "seed {seed}: {row}.{field} lost its newest write");
        checked += 1;
    }
    assert!(checked > 0 || iters < 200, "seed {seed}: nothing was checked");
    // 3. A device joining after every log was folded into snapshots gets the same data.
    for d in &devs {
        pla_core::sync::compact::compact(&devs[0].vault, &d.id, chrono::NaiveDate::from_ymd_opt(2030, 1, 1).unwrap()).unwrap();
    }
    let late_dir = tempfile::tempdir().unwrap();
    let late = open_databases(late_dir.path()).unwrap().pla;
    add_paragraphs(&late, paragraphs);
    pla_core::sync::join::enable(&late).unwrap();
    run_once(&late, &devs[0].vault, &"f".repeat(32), global + 60_000).unwrap();
    assert!(snapshot(&late) == first, "seed {seed}: a device joining after compaction differs");
    assert_eq!(proposals(&late), 0, "seed {seed}: an old proposal came back after compaction");
    eprintln!(
        "sync properties: {} tasks alike, {checked} fields checked, {} deleted, {} rejected elsewhere, {linked} copies linked, {} proposals written once",
        first.len(),
        deleted.len(),
        rejected.len(),
        proposed.len()
    );
}

#[test]
fn two_devices_converge_without_lost_updates() {
    let seed = env("PLA_SYNC_PROP_SEED").unwrap_or(0x5EED_0002);
    run(seed, 2, env("PLA_SYNC_PROP_ITERS").unwrap_or(10_000));
}

#[test]
fn three_devices_converge_without_lost_updates() {
    let seed = env("PLA_SYNC_PROP_SEED").map_or(0x5EED_0003, |s| s + 1);
    run(seed, 3, env("PLA_SYNC_PROP_ITERS").unwrap_or(10_000));
}
