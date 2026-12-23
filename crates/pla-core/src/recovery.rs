//! What opening a vault's data needs to know first (M6 acceptance): whether the last run ended
//! cleanly, whether `pla.db` survived it (FR-LOG-006/007), and whether a backup should be offered
//! because there is no `pla.db` at all, as on another computer (FR-BKP-004/008).

use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use rusqlite::{Connection, OpenFlags};

/// Present while a session has the data open; left behind by a crash or a forced stop.
const RUNNING: &str = "pla.running";
/// The offer not yet answered (final review I1): the empty pla.db the session makes meanwhile must
/// not hide it at the next start, and no backup is taken while it waits (C1).
const OFFER: &str = "pla.restore-offer";

/// A backup to offer when the vault opens.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RestoreOffer {
    /// The newest intact backup's file name (`jobs::backups`); `None` when a damaged pla.db had
    /// none to come back from (the user still hears it was moved aside).
    pub backup: Option<String>,
    /// `pla.db` failed its integrity check after an unclean stop and was moved aside (FR-LOG-007);
    /// otherwise there was none.
    pub damaged: bool,
    /// The backup is another device's, and that device was seen in the last month: it may still be in
    /// use, and then both would go on with the same data apart. The dialog warns (MOB-SYN-007).
    #[serde(default)]
    pub other_device: Option<OtherDevice>,
}

/// The device a backup is from, for the warning.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OtherDevice {
    /// Empty when its heartbeat has none: the interface has its own words for that.
    pub name: String,
    /// The day it was last seen, `YYYY-MM-DD`, by this device's clock.
    pub last_seen: String,
}

/// Run before the databases open. After an unclean stop a damaged `pla.db` (with its WAL) is moved
/// aside as `pla-damaged-<time>.db`, never deleted; then, when there is no `pla.db` and the vault
/// has a backup, the newest intact one is offered, and offered again at every start until it is
/// answered (`answered`). Marks the data as open until `closed_cleanly`.
///
/// `this_device` is this device's short id (`Device::short_id`). Another device's backup is offered
/// too, as on a new computer (FR-BKP-004), but while that device's heartbeat is recent both may be
/// in use on this vault, and restoring would make them continue the same data apart: the offer then
/// names it, for the dialog to warn (`other_device`, MOB-SYN-007). A device that syncs this vault is
/// joined, never restored from (spec §9.4-3).
pub fn before_open(data_dir: &Path, vault_root: &Path, this_device: Option<&str>, now: DateTime<FixedOffset>) -> std::io::Result<Option<RestoreOffer>> {
    std::fs::create_dir_all(data_dir)?;
    let db = data_dir.join("pla.db");
    let mut damaged = false;
    if data_dir.join(RUNNING).exists() && db.exists() && !intact(&db) {
        move_aside(data_dir, "pla-damaged", now)?;
        damaged = true;
    }
    std::fs::write(data_dir.join(RUNNING), now.to_rfc3339())?;
    if let Some(mut waiting) = waiting(data_dir).filter(|_| !damaged) {
        // what the other device did since the offer was made counts
        let from = waiting.backup.as_deref().and_then(|name| another_device(name, this_device));
        if !from.is_some_and(|device| syncs(vault_root, device)) {
            waiting.other_device = from.and_then(|device| maybe_in_use(vault_root, device, now));
            return Ok(Some(waiting));
        }
        answered(data_dir);
    }
    if db.exists() {
        return Ok(None);
    }
    // the newest that passes the check (FR-BKP-006): a cut-off copy is never the one offered
    let folder = vault_root.join(".pla").join("backup");
    let mut offerable = Vec::new();
    for name in crate::jobs::backups(vault_root) {
        let from = another_device(&name, this_device);
        if !from.is_some_and(|device| syncs(vault_root, device)) {
            let other = from.and_then(|device| maybe_in_use(vault_root, device, now));
            offerable.push((name, other));
        }
    }
    // this device's own first, then the newest; of two of the same day, the one that needs no warning
    let own = |name: &str| this_device.is_some() && crate::jobs::backup_parts(name).is_some_and(|(device, _)| device == this_device);
    offerable.sort_by_key(|(name, other)| (!own(name), Reverse(crate::jobs::backup_parts(name).map(|(_, day)| day)), other.is_some()));
    let (backup, other_device) = offerable.into_iter().find(|(name, _)| backup_intact(&folder.join(name))).unzip();
    let offer = (backup.is_some() || damaged).then_some(RestoreOffer { backup, damaged, other_device: other_device.flatten() });
    if let Some(offer) = &offer {
        std::fs::write(data_dir.join(OFFER), serde_json::to_string(offer).expect("offer serializes"))?;
    }
    Ok(offer)
}

/// The short id in a backup's name when it is not this device's; `None` for the names before devices.
fn another_device<'a>(backup: &'a str, this_device: Option<&str>) -> Option<&'a str> {
    crate::jobs::backup_parts(backup)?.0.filter(|device| Some(*device) != this_device)
}

/// The device with this short id, when it was seen recently enough to be still in use.
fn maybe_in_use(vault_root: &Path, short_id: &str, now: DateTime<FixedOffset>) -> Option<OtherDevice> {
    let (beat, seen) = crate::device::recent_heartbeat(vault_root, short_id, now)?;
    Some(OtherDevice { name: beat.name.trim().to_owned(), last_seen: seen.with_timezone(now.offset()).format("%Y-%m-%d").to_string() })
}

/// Whether the device with this short id writes a sync log in the vault.
fn syncs(vault_root: &Path, short_id: &str) -> bool {
    std::fs::read_dir(crate::sync::log::sync_dir(vault_root))
        .map(|dirs| dirs.filter_map(|d| d.ok()?.file_name().into_string().ok()).any(|name| name.starts_with(short_id) && crate::device::is_device_id(&name)))
        .unwrap_or(false)
}

fn waiting(data_dir: &Path) -> Option<RestoreOffer> {
    serde_json::from_str(&std::fs::read_to_string(data_dir.join(OFFER)).ok()?).ok()
}

/// Whether an offer waits for its answer in `data_dir`: no backup may be taken meanwhile.
pub fn pending(data_dir: &Path) -> bool {
    data_dir.join(OFFER).exists()
}

/// The user restored or chose to start empty.
pub fn answered(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(OFFER));
}

/// The session closed: the next start need not check `pla.db`.
pub fn closed_cleanly(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(RUNNING));
}

/// Moves `pla.db` and its WAL files aside as `<prefix>-<time>[-n].db…`, never over an earlier one,
/// all or none: when one file cannot move, those already moved go back (final review: an orphaned
/// WAL beside a new pla.db would be applied to it). Returns the new name of `pla.db`.
pub(crate) fn move_aside(data_dir: &Path, prefix: &str, now: DateTime<FixedOffset>) -> std::io::Result<PathBuf> {
    let stamp = format!("{prefix}-{}", now.format("%Y%m%d-%H%M%S"));
    let free = |base: &str| ["", "-wal", "-shm"].iter().all(|s| !data_dir.join(format!("{base}{s}")).exists());
    let base = std::iter::once(format!("{stamp}.db")).chain((2..).map(|n| format!("{stamp}-{n}.db"))).find(|b| free(b)).expect("a free name");
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let (from, to) = (data_dir.join(format!("pla.db{suffix}")), data_dir.join(format!("{base}{suffix}")));
        if !from.exists() {
            continue;
        }
        if let Err(e) = std::fs::rename(&from, &to) {
            for (back_from, back_to) in moved.iter().rev() {
                let _ = std::fs::rename(back_to, back_from);
            }
            return Err(e);
        }
        moved.push((from, to));
    }
    Ok(data_dir.join(base))
}

/// Puts files `move_aside` moved back as `pla.db…` (a restore that could not finish).
pub(crate) fn put_back(data_dir: &Path, kept: &Path) -> std::io::Result<()> {
    let base = kept.file_name().expect("a file").to_string_lossy().into_owned();
    for suffix in ["", "-wal", "-shm"] {
        let from = data_dir.join(format!("{base}{suffix}"));
        if from.exists() {
            std::fs::rename(&from, data_dir.join(format!("pla.db{suffix}")))?;
        }
    }
    Ok(())
}

/// SQLite's full integrity check (FR-LOG-006) of a `pla.db` with its WAL; a file it cannot even open
/// fails it.
fn intact(db: &Path) -> bool {
    Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).is_ok_and(|c| passes(&c))
}

/// `intact` for a backup in the vault.
pub(crate) fn backup_intact(backup: &Path) -> bool {
    read_backup(backup, |c| Ok(passes(c))).unwrap_or(false)
}

fn passes(conn: &Connection) -> bool {
    conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).is_ok_and(|check| check == "ok")
}

/// Reads a backup and leaves its folder as it was. A backup is in WAL mode like the database it came
/// from, so even a reader makes an empty `-wal` and a `-shm` beside it, in the user's vault, and a
/// read-only connection does not remove them. Those that were there before stay.
pub(crate) fn read_backup<T>(backup: &Path, read: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let beside = ["-wal", "-shm"].map(|end| {
        let mut name = backup.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    });
    let made: Vec<PathBuf> = beside.into_iter().filter(|p| !p.exists()).collect();
    let result = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY).and_then(|c| read(&c));
    for file in made {
        let _ = std::fs::remove_file(file); // the connection is closed: nothing reads them
    }
    result
}

/// The files `before_open` moved aside, newest first (for the restore dialog to name).
pub fn damaged_files(data_dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(data_dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pla-damaged-") && n.to_string_lossy().ends_with(".db")))
        .collect();
    files.sort();
    files.reverse();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use chrono::NaiveDate;

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn vault_with_backup(tmp: &Path) -> PathBuf {
        let vault = tmp.join("kasa");
        let conn = open_databases(&tmp.join("elsewhere")).unwrap().pla;
        crate::jobs::backup(&conn, &vault, NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(), None).unwrap();
        vault
    }

    #[test]
    fn a_vault_with_no_data_here_offers_its_newest_backup() {
        // FR-BKP-004/008: the vault was copied to another computer
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        let offer = before_open(&tmp.path().join("pc2"), &vault, None, at("2026-10-06T10:00:00+03:00")).unwrap();
        assert_eq!(offer, Some(RestoreOffer { backup: Some("pla-2026-10-05.db".into()), damaged: false, other_device: None }));
        assert_eq!(before_open(&tmp.path().join("pc3"), &tmp.path().join("no-backups"), None, at("2026-10-06T10:00:00+03:00")).unwrap(), None);
    }

    #[test]
    fn after_a_crash_a_damaged_pla_db_is_kept_aside_and_a_backup_offered() {
        // FR-LOG-006/007 (M6 decision: notes stay usable, the data waits for a restore)
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        let data = tmp.path().join("data");
        drop(open_databases(&data).unwrap());
        assert_eq!(before_open(&data, &vault, None, at("2026-10-06T09:00:00+03:00")).unwrap(), None, "a healthy start");
        // the process is killed (no closed_cleanly), and the file is damaged meanwhile
        std::fs::write(data.join("pla.db"), b"half written".repeat(500)).unwrap();
        let offer = before_open(&data, &vault, None, at("2026-10-06T10:00:00+03:00")).unwrap();
        assert_eq!(offer, Some(RestoreOffer { backup: Some("pla-2026-10-05.db".into()), damaged: true, other_device: None }));
        assert!(!data.join("pla.db").exists());
        assert_eq!(damaged_files(&data), [data.join("pla-damaged-20261006-100000.db")], "kept, never deleted");
    }

    #[test]
    fn a_damaged_backup_is_never_the_one_offered() {
        // FR-BKP-006: the newest backup that passes the check, not just the newest
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        std::fs::write(vault.join(".pla/backup/pla-2026-10-06.db"), b"cut off".repeat(400)).unwrap();
        let offer = before_open(&tmp.path().join("pc2"), &vault, None, at("2026-10-07T10:00:00+03:00")).unwrap();
        assert_eq!(offer, Some(RestoreOffer { backup: Some("pla-2026-10-05.db".into()), damaged: false, other_device: None }));
    }

    #[test]
    fn a_damaged_pla_db_with_no_backup_is_still_told() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        drop(open_databases(&data).unwrap());
        let no_backups = tmp.path().join("kasa");
        before_open(&data, &no_backups, None, at("2026-10-06T09:00:00+03:00")).unwrap();
        std::fs::write(data.join("pla.db"), b"half written".repeat(500)).unwrap();
        assert_eq!(
            before_open(&data, &no_backups, None, at("2026-10-06T10:00:00+03:00")).unwrap(),
            Some(RestoreOffer { backup: None, damaged: true, other_device: None })
        );
    }

    #[test]
    fn a_healthy_database_after_a_crash_is_left_alone_and_a_clean_close_skips_the_check() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        let data = tmp.path().join("data");
        drop(open_databases(&data).unwrap());
        before_open(&data, &vault, None, at("2026-10-06T09:00:00+03:00")).unwrap();
        assert_eq!(before_open(&data, &vault, None, at("2026-10-06T10:00:00+03:00")).unwrap(), None, "crashed, but intact");
        assert!(data.join("pla.db").exists());
        closed_cleanly(&data);
        assert!(!data.join(RUNNING).exists());
    }

    #[test]
    fn an_unanswered_offer_is_made_again_at_the_next_start() {
        // final review I1: the empty pla.db made meanwhile hid it, and AI filled it
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        let data = tmp.path().join("pc2");
        let first = before_open(&data, &vault, None, at("2026-10-06T10:00:00+03:00")).unwrap();
        assert!(first.is_some());
        drop(open_databases(&data).unwrap()); // the session made an empty pla.db, then PLA quit
        assert!(pending(&data));
        assert_eq!(before_open(&data, &vault, None, at("2026-10-06T11:00:00+03:00")).unwrap(), first);
        answered(&data);
        assert!(!pending(&data));
        assert_eq!(before_open(&data, &vault, None, at("2026-10-06T12:00:00+03:00")).unwrap(), None);
    }

    #[test]
    fn two_files_moved_aside_in_the_same_second_both_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        for body in ["birinci", "ikinci"] {
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("pla.db"), body).unwrap();
            std::fs::write(data.join("pla.db-wal"), body).unwrap();
            move_aside(&data, "pla-damaged", at("2026-10-06T10:00:00+03:00")).unwrap();
        }
        let mut kept: Vec<String> = std::fs::read_dir(&data).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        kept.sort();
        assert_eq!(
            kept,
            [
                "pla-damaged-20261006-100000-2.db",
                "pla-damaged-20261006-100000-2.db-wal",
                "pla-damaged-20261006-100000.db",
                "pla-damaged-20261006-100000.db-wal"
            ]
        );
        assert_eq!(std::fs::read_to_string(data.join("pla-damaged-20261006-100000.db")).unwrap(), "birinci");
    }

    /// A vault holding one backup of device `0a1b2c3d` (the other device), and maybe its heartbeat.
    fn vault_with_other_devices_backup(tmp: &Path, seen: Option<&str>) -> PathBuf {
        let vault = tmp.join("kasa");
        let conn = open_databases(&tmp.join("phone")).unwrap().pla;
        crate::jobs::backup(&conn, &vault, NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(), Some("0a1b2c3d")).unwrap();
        if let Some(seen) = seen {
            let phone = crate::device::Device { id: "0a1b2c3d".repeat(4), name: "Telefon".into(), platform: "android".into() };
            crate::device::write_heartbeat(&vault, &phone, at(seen)).unwrap();
        }
        vault
    }

    fn in_use(name: &str, last_seen: &str) -> Option<OtherDevice> {
        Some(OtherDevice { name: name.into(), last_seen: last_seen.into() })
    }

    /// Adds a backup of `day` by the device with this short id (`None`: an old-style name).
    fn add_backup(tmp: &Path, vault: &Path, day: &str, device: Option<&str>) {
        let conn = open_databases(&tmp.join("elsewhere")).unwrap().pla;
        crate::jobs::backup(&conn, vault, day.parse().unwrap(), device).unwrap();
    }

    #[test]
    fn a_backup_from_a_device_seen_recently_is_offered_with_a_warning() {
        // MOB-SYN-007, user test finding B-04: a vault copied to a new computer started empty
        // without a word. Both may still be in use, so the offer names the other one.
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-12-08T22:30:00+00:00"));
        let offer = before_open(&tmp.path().join("pc"), &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap();
        // the day as this computer's clock has it
        let expected = RestoreOffer { backup: Some("pla-0a1b2c3d-2026-12-08.db".into()), damaged: false, other_device: in_use("Telefon", "2026-12-09") };
        assert_eq!(offer, Some(expected));
        assert!(pending(&tmp.path().join("pc")), "no backup and no AI until it is answered");
    }

    #[test]
    fn a_recently_seen_device_without_a_name_is_warned_about_too() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), None);
        let nameless = crate::device::Device { id: "0a1b2c3d".repeat(4), name: "  ".into(), platform: "android".into() };
        crate::device::write_heartbeat(&vault, &nameless, at("2026-12-08T22:00:00+03:00")).unwrap();
        let offer = before_open(&tmp.path().join("pc"), &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap();
        assert_eq!(offer.unwrap().other_device, in_use("", "2026-12-08"));
    }

    #[test]
    fn this_devices_own_backup_comes_before_a_newer_one_of_another() {
        // its data was damaged: its own goes on where it stopped, another's would fork that one's
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-12-08T22:00:00+03:00")); // the phone's, of the 8th
        let offer = |data: &str| {
            let offer = before_open(&tmp.path().join(data), &vault, Some("ffff0000"), at("2026-12-10T10:00:00+03:00")).unwrap().unwrap();
            (offer.backup.unwrap(), offer.other_device.is_some())
        };
        add_backup(tmp.path(), &vault, "2026-12-07", Some("ffff0000"));
        assert_eq!(offer("a"), ("pla-ffff0000-2026-12-07.db".into(), false));
        // its only one is cut off: the phone's is better than none
        std::fs::write(vault.join(".pla/backup/pla-ffff0000-2026-12-07.db"), b"cut off".repeat(400)).unwrap();
        assert_eq!(offer("b"), ("pla-0a1b2c3d-2026-12-08.db".into(), true));
        // of the others' the newest, also when an older one needs no warning
        add_backup(tmp.path(), &vault, "2026-08-01", Some("00000001"));
        assert_eq!(offer("c"), ("pla-0a1b2c3d-2026-12-08.db".into(), true));
    }

    #[test]
    fn of_two_backups_of_one_day_the_one_without_a_warning_is_offered() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-12-08T22:00:00+03:00"));
        add_backup(tmp.path(), &vault, "2026-12-08", Some("00000001")); // sorts after the phone's name
        let offer = before_open(&tmp.path().join("pc"), &vault, Some("00000001"), at("2026-12-09T10:00:00+03:00")).unwrap().unwrap();
        assert_eq!((offer.backup.as_deref(), offer.other_device), (Some("pla-00000001-2026-12-08.db"), None));
    }

    #[test]
    fn an_offer_kept_by_an_older_pla_still_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), None);
        let data = tmp.path().join("pc");
        drop(open_databases(&data).unwrap());
        std::fs::write(data.join(OFFER), r#"{"backup":"pla-0a1b2c3d-2026-12-08.db","damaged":true}"#).unwrap();
        let expected = RestoreOffer { backup: Some("pla-0a1b2c3d-2026-12-08.db".into()), damaged: true, other_device: None };
        assert_eq!(before_open(&data, &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap(), Some(expected));
    }

    #[test]
    fn a_waiting_offer_knows_what_the_other_device_did_since() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), None);
        let data = tmp.path().join("pc");
        let start = || before_open(&data, &vault, Some("ffff0000"), at("2026-12-10T10:00:00+03:00")).unwrap();
        assert_eq!(start().unwrap().other_device, None);
        drop(open_databases(&data).unwrap()); // the session's empty pla.db
        let phone = crate::device::Device { id: "0a1b2c3d".repeat(4), name: "Telefon".into(), platform: "android".into() };
        crate::device::write_heartbeat(&vault, &phone, at("2026-12-10T09:00:00+03:00")).unwrap();
        assert_eq!(start().unwrap().other_device, in_use("Telefon", "2026-12-10"), "it is in use after all");
        // sync was turned on there, as the warning says: from now on it is joined, not restored from
        std::fs::create_dir_all(vault.join(".pla/sync").join(&phone.id)).unwrap();
        assert_eq!(start(), None);
        assert!(!pending(&data), "backups of this computer go on");
    }

    #[test]
    fn a_backup_from_another_device_without_heartbeat_is_offered_as_today() {
        // FR-BKP-004: moving to a new computer still works
        let tmp = tempfile::tempdir().unwrap();
        let expected = Some(RestoreOffer { backup: Some("pla-0a1b2c3d-2026-12-08.db".into()), damaged: false, other_device: None });
        let vault = vault_with_other_devices_backup(tmp.path(), None);
        assert_eq!(before_open(&tmp.path().join("pc"), &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap(), expected);
        // a heartbeat older than 30 days: that device is no longer used here
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-11-01T10:00:00+03:00"));
        assert_eq!(before_open(&tmp.path().join("pc"), &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap(), expected);
    }

    #[test]
    fn a_backup_from_a_device_that_syncs_this_vault_is_not_offered() {
        // M5: such a device's data comes through its log; restoring its backup would fork it
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-12-08T22:00:00+03:00"));
        std::fs::create_dir_all(vault.join(".pla/sync").join("0a1b2c3d".repeat(4))).unwrap();
        assert_eq!(before_open(&tmp.path().join("pc"), &vault, Some("ffff0000"), at("2026-12-09T10:00:00+03:00")).unwrap(), None);
    }

    #[test]
    fn this_devices_own_backup_is_offered_without_a_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_other_devices_backup(tmp.path(), Some("2026-12-08T22:00:00+03:00"));
        let offer = before_open(&tmp.path().join("again"), &vault, Some("0a1b2c3d"), at("2026-12-09T10:00:00+03:00")).unwrap();
        assert_eq!(offer, Some(RestoreOffer { backup: Some("pla-0a1b2c3d-2026-12-08.db".into()), damaged: false, other_device: None }));
    }

    #[test]
    fn old_style_backup_names_behave_as_today() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = vault_with_backup(tmp.path());
        let phone = crate::device::Device { id: "0a1b2c3d".repeat(4), name: "Telefon".into(), platform: "android".into() };
        crate::device::write_heartbeat(&vault, &phone, at("2026-10-06T09:00:00+03:00")).unwrap();
        let offer = before_open(&tmp.path().join("pc2"), &vault, Some("ffff0000"), at("2026-10-06T10:00:00+03:00")).unwrap();
        assert_eq!(offer, Some(RestoreOffer { backup: Some("pla-2026-10-05.db".into()), damaged: false, other_device: None }));
    }
}
