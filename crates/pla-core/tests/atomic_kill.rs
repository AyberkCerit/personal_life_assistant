//! NFR-MOB-REL-001, MOB-VLT-004/-008 (mobile M2 plan Task 2.9): Android may kill PLA in the middle
//! of a save. A writer process saves two 1 MB notes in turn; this test kills it with SIGKILL at a
//! random moment, again and again. After every kill the note is byte for byte the old or the new
//! one, and the copy the dead writer left behind is gone once the next writer has saved.
//!
//! Ignored by default (it spawns and kills processes for a while). Run it on the desktop with
//! `cargo test -p pla-core --test atomic_kill -- --ignored --test-threads 1`, and on a phone with
//! `research/mobile-spike/atomic-test.sh`. `PLA_ATOMIC_DIR` picks the folder (default: a new temp
//! folder), `PLA_ATOMIC_ROUNDS` the number of kills (default 200).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use pla_core::fs_atomic::write_atomic;

const NOTE: &str = "note.md";
const SIZE: usize = 1 << 20;
const SAVES_PER_WRITER: usize = 500;
/// Set for the writer process; the folder it saves into.
const CHILD_ENV: &str = "PLA_ATOMIC_CHILD_DIR";

fn content(which: u8) -> Vec<u8> {
    let mut bytes = format!("# Not {}\n\n", which as char).into_bytes();
    bytes.resize(SIZE, which);
    bytes
}

/// The copies saves left in `dir` (`.tmp…`).
fn leftovers(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with(".tmp")).map(|e| e.path()).collect()
}

/// The writer: says it started, saves A and B in turn, says when the first save (which sweeps what
/// earlier writers left) is done, and goes on until killed.
#[test]
#[ignore]
fn writer() {
    let Ok(dir) = std::env::var(CHILD_ENV) else { return };
    let path = Path::new(&dir).join(NOTE);
    let (a, b) = (content(b'a'), content(b'b'));
    println!("ready");
    for i in 0..SAVES_PER_WRITER {
        write_atomic(&path, if i % 2 == 0 { &a } else { &b }).unwrap();
        if i == 0 {
            println!("saved");
        }
    }
}

#[test]
#[ignore]
fn a_killed_save_leaves_the_old_note_or_the_new_one() {
    let temp = tempfile::tempdir().unwrap();
    let dir = std::env::var("PLA_ATOMIC_DIR").map(PathBuf::from).unwrap_or_else(|_| temp.path().to_owned());
    std::fs::create_dir_all(&dir).unwrap();
    let rounds: usize = std::env::var("PLA_ATOMIC_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(200);
    let (a, b) = (content(b'a'), content(b'b'));
    let path = dir.join(NOTE);
    write_atomic(&path, &a).unwrap();
    for leftover in leftovers(&dir) {
        std::fs::remove_file(leftover).unwrap(); // from an earlier run of this test
    }
    let exe = std::env::current_exe().unwrap();
    let mut seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let (mut left_behind, mut swept, mut killed_while_saving) = (0, 0, 0);
    for round in 1..=rounds {
        let before = leftovers(&dir);
        let mut child = Command::new(&exe)
            .args(["writer", "--exact", "--ignored", "--nocapture", "--test-threads", "1"])
            .env(CHILD_ENV, &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
        assert!(lines.any(|l| l.ends_with("ready")), "round {round}: the writer did not start");
        // half the rounds kill during the first save; the other half check the sweep first
        if random(2) == 0 {
            assert!(lines.any(|l| l.ends_with("saved")), "round {round}: the first save failed");
            for old in &before {
                assert!(!old.exists(), "round {round}: {} was not swept", old.display());
            }
            swept += before.len();
        }
        std::thread::sleep(Duration::from_millis(1 + random(50)));
        if child.try_wait().unwrap().is_none() {
            killed_while_saving += 1;
        }
        child.kill().unwrap(); // SIGKILL on Unix
        child.wait().unwrap();
        let on_disk = std::fs::read(&path).unwrap();
        assert!(on_disk == a || on_disk == b, "round {round}: the note is half written ({} bytes)", on_disk.len());
        left_behind += leftovers(&dir).len().saturating_sub(before.len());
    }
    println!(
        "{rounds} rounds in {}, {killed_while_saving} killed while saving: the note was always whole; {left_behind} copies left by kills, {swept} swept by the next writer",
        dir.display()
    );
    assert!(killed_while_saving * 2 >= rounds, "most writers finished before the kill: the test proves little here");
}

/// MOB-VLT-008 (Task 2.9 step 3): the rescan when PLA comes back to the front, in a 2 000-note
/// synthetic vault where nothing changed, takes at most `PLA_SCAN_BUDGET_MS` (default 1 000).
#[test]
#[ignore]
fn an_unchanged_vault_of_two_thousand_notes_rescans_within_a_second() {
    let temp = tempfile::tempdir().unwrap();
    let base = std::env::var("PLA_ATOMIC_DIR").map(PathBuf::from).unwrap_or_else(|_| temp.path().to_owned());
    let vault = base.join("scan-vault");
    let _ = std::fs::remove_dir_all(&vault);
    for i in 0..2000 {
        let folder = vault.join(format!("notes/{:02}", i % 20));
        std::fs::create_dir_all(&folder).unwrap();
        let text =
            format!("# Not {i}\n\n- [ ] görev {i} yarın 9'da\n\n[[Not {}]] #etiket{}\n\n{}", (i + 1) % 2000, i % 7, "Sentetik içerik satırı.\n".repeat(20));
        std::fs::write(folder.join(format!("not-{i:04}.md")), text).unwrap();
    }
    // the databases stay in app storage, as on the phone (MOB-VLT-005)
    let conn = pla_core::db::open_databases(&temp.path().join("data")).unwrap().cache;
    let first = pla_core::index::sync_vault(&conn, &vault).unwrap();
    assert_eq!(first.indexed, 2000);
    let budget: u128 = std::env::var("PLA_SCAN_BUDGET_MS").ok().and_then(|b| b.parse().ok()).unwrap_or(1000);
    let mut times = Vec::new();
    for _ in 0..3 {
        let started = std::time::Instant::now();
        let again = pla_core::index::sync_vault(&conn, &vault).unwrap();
        times.push(started.elapsed().as_millis());
        assert_eq!((again.indexed, again.unchanged, again.removed), (0, 2000, 0));
    }
    println!("unchanged rescan of 2000 notes in {}: {times:?} ms", vault.display());
    assert!(times.iter().min().unwrap() <= &budget, "over the {budget} ms budget: {times:?}");
    std::fs::remove_dir_all(&vault).unwrap();
}
