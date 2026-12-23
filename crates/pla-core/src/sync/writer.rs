//! One writer for the vault files the devices would otherwise both write in the background
//! (spec §9.5): the weekly report and the memory files. Every device reaches the same answer from
//! the heartbeats in the vault, so no setting has to travel: a desktop before a phone, then the
//! smaller device id. A device not seen for `HEARTBEAT_FRESH_DAYS` drops out, so a computer that is
//! no longer used does not keep the job. With sync off every device writes, as before.

use std::path::Path;

use chrono::{DateTime, FixedOffset};
use rusqlite::Connection;

use crate::device::{heartbeats, recently_seen, Device, Heartbeat, SYNC_LEVEL};

/// Whether `own` writes the shared background files of this vault.
pub fn is_writer(conn: &Connection, vault_root: &Path, own: &Device, now: DateTime<FixedOffset>) -> rusqlite::Result<bool> {
    Ok(other_writer(conn, vault_root, own, now)?.is_none())
}

/// What the writer device can read in the logs (`device::SYNC_LEVEL`): this device's own level when
/// it writes itself, 0 for a PLA from before the level. `None`: not known (the database failed).
pub fn writer_level(conn: &Connection, vault_root: &Path, own: &Device, now: DateTime<FixedOffset>) -> Option<u32> {
    Some(other_writer(conn, vault_root, own, now).ok()?.map_or(SYNC_LEVEL, |b| b.sync_level))
}

/// The device that writes instead of `own`; `None` when `own` writes.
fn other_writer(conn: &Connection, vault_root: &Path, own: &Device, now: DateTime<FixedOffset>) -> rusqlite::Result<Option<Heartbeat>> {
    if !super::outbox::is_enabled(conn)? {
        return Ok(None);
    }
    let rank = |platform: &str, id: &str| (platform == "android", id.to_owned());
    Ok(heartbeats(vault_root)
        .into_iter()
        .filter(|b| b.device_id != own.id && recently_seen(vault_root, &b.device_id, now))
        .min_by_key(|b| rank(&b.platform, &b.device_id))
        .filter(|b| rank(&b.platform, &b.device_id) < rank(&own.platform, &own.id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::device::write_heartbeat;

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn device(id: char, platform: &str) -> Device {
        Device { id: id.to_string().repeat(32), name: platform.into(), platform: platform.into() }
    }

    #[test]
    fn the_desktop_writes_and_the_phone_does_not() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("kasa");
        let conn = open_databases(&tmp.path().join("d")).unwrap().pla;
        let now = at("2026-12-21T10:00:00+03:00");
        let (phone, pc) = (device('a', "android"), device('b', "linux"));
        assert!(is_writer(&conn, &vault, &phone, now).unwrap(), "sync off: everyone writes as before");
        crate::sync::outbox::set_enabled(&conn, true).unwrap();
        assert!(is_writer(&conn, &vault, &phone, now).unwrap(), "alone in the vault");
        for d in [&phone, &pc] {
            write_heartbeat(&vault, d, now).unwrap();
        }
        assert!(!is_writer(&conn, &vault, &phone, now).unwrap());
        assert!(is_writer(&conn, &vault, &pc, now).unwrap());
    }

    #[test]
    fn the_writers_level_comes_from_its_heartbeat() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("kasa");
        let conn = open_databases(&tmp.path().join("d")).unwrap().pla;
        let now = at("2026-12-23T10:00:00+03:00");
        let (phone, pc) = (device('a', "android"), device('b', "linux"));
        let beat = write_heartbeat(&vault, &pc, now).unwrap();
        let old = format!(r#"{{"device_id":"{}","name":"PC","platform":"linux","last_seen":"{}"}}"#, pc.id, now.to_rfc3339());
        std::fs::write(&beat, old).unwrap();
        assert_eq!(writer_level(&conn, &vault, &phone, now), Some(SYNC_LEVEL), "sync off: this device writes");
        crate::sync::outbox::set_enabled(&conn, true).unwrap();
        assert_eq!(writer_level(&conn, &vault, &phone, now), Some(0), "the desktop's PLA is older");
        assert_eq!(writer_level(&conn, &vault, &pc, now), Some(SYNC_LEVEL), "the writer itself");
        write_heartbeat(&vault, &pc, now).unwrap();
        assert_eq!(writer_level(&conn, &vault, &phone, now), Some(2), "the desktop was updated");
    }

    #[test]
    fn two_desktops_pick_the_smaller_id_and_a_gone_one_drops_out() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("kasa");
        let conn = open_databases(&tmp.path().join("d")).unwrap().pla;
        crate::sync::outbox::set_enabled(&conn, true).unwrap();
        let now = at("2026-12-21T10:00:00+03:00");
        let (old_pc, new_pc) = (device('a', "windows"), device('c', "linux"));
        write_heartbeat(&vault, &old_pc, now).unwrap();
        write_heartbeat(&vault, &new_pc, now).unwrap();
        assert!(is_writer(&conn, &vault, &old_pc, now).unwrap());
        assert!(!is_writer(&conn, &vault, &new_pc, now).unwrap());
        let later = at("2027-02-01T10:00:00+03:00");
        write_heartbeat(&vault, &new_pc, later).unwrap();
        assert!(is_writer(&conn, &vault, &new_pc, later).unwrap(), "the old computer was not seen for a month");
    }
}
