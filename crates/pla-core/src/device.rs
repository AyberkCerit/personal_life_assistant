//! This device's identity and its heartbeat in the vault (Android spec §9.4-7, §9.5, MOB-SYN-007).
//! Until sync (M5), a vault used by two PLA devices must be noticed: each device writes
//! `.pla/devices/<device_id>.json` with its name, platform and when it was last seen, and puts its
//! short id in its backup names, so one device never takes another's backup for its own.
//!
//! The id lives in PLA's own data folder, never in the vault: a vault copied to a new computer must
//! not bring the old computer's id along.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, FixedOffset};
use serde::{Deserialize, Serialize};

/// Where the id is kept, in PLA's data folder.
const DEVICE_FILE: &str = "device.json";
/// How long a heartbeat counts as "this device may still be in use" (MOB-SYN-007).
pub const HEARTBEAT_FRESH_DAYS: i64 = 30;
/// What this PLA reads in the other devices' logs. An older PLA marks an entry for a table it does
/// not know as applied and never reads it again, so such an entry is written only for a device whose
/// level can read it (known limit: `recall::inbox::READS_INBOX`). 2: `memory_inbox` (mobile M6). A
/// heartbeat without a level is older than that.
pub const SYNC_LEVEL: u32 = 2;
/// Characters of the id in backup names.
pub const SHORT_ID_LEN: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// 32 lowercase hex digits, made once per data folder.
    pub id: String,
    /// The computer's name, for the user to tell devices apart.
    pub name: String,
    /// `std::env::consts::OS`: `windows`, `linux`, `android`, …
    pub platform: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    device_id: String,
}

/// One device's heartbeat file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heartbeat {
    pub device_id: String,
    pub name: String,
    pub platform: String,
    /// RFC 3339.
    pub last_seen: String,
    /// The device's `SYNC_LEVEL`; 0 when its PLA does not say.
    #[serde(default)]
    pub sync_level: u32,
}

impl Device {
    /// This device: the id stored in `data_dir`, made (and stored) on first use.
    pub fn load_or_create(data_dir: &Path) -> std::io::Result<Self> {
        let file = data_dir.join(DEVICE_FILE);
        let stored = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Stored>(&t).ok()).filter(|s| is_device_id(&s.device_id));
        let id = match stored {
            Some(s) => s.device_id,
            None => {
                let id = crate::util::new_id();
                std::fs::create_dir_all(data_dir)?;
                crate::fs_atomic::write_atomic(&file, serde_json::to_string(&Stored { device_id: id.clone() }).expect("serializes").as_bytes())?;
                id
            }
        };
        Ok(Self { id, name: host_name(), platform: std::env::consts::OS.to_owned() })
    }

    /// The first `SHORT_ID_LEN` digits, used in backup names.
    pub fn short_id(&self) -> &str {
        &self.id[..SHORT_ID_LEN]
    }
}

pub(crate) fn is_device_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `s` looks like a short device id (`SHORT_ID_LEN` lowercase hex digits).
pub(crate) fn is_short_id(s: &str) -> bool {
    s.len() == SHORT_ID_LEN && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The computer's name, or "PLA" when the system does not say.
fn host_name() -> String {
    let from_env = ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|k| std::env::var(k).ok());
    let from_proc = || std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    from_env.or_else(from_proc).map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "PLA".to_owned())
}

fn devices_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".pla").join("devices")
}

/// Writes (or refreshes) this device's heartbeat in the vault. Atomic, so a sync tool never copies
/// half a file.
pub fn write_heartbeat(vault_root: &Path, device: &Device, now: DateTime<FixedOffset>) -> std::io::Result<PathBuf> {
    let dir = devices_dir(vault_root);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.json", device.id));
    let beat = Heartbeat {
        device_id: device.id.clone(),
        name: device.name.clone(),
        platform: device.platform.clone(),
        last_seen: now.to_rfc3339(),
        sync_level: SYNC_LEVEL,
    };
    crate::fs_atomic::write_atomic(&file, serde_json::to_string_pretty(&beat).expect("serializes").as_bytes())?;
    Ok(file)
}

/// Every readable heartbeat in the vault, in name order; unreadable files are skipped.
pub fn heartbeats(vault_root: &Path) -> Vec<Heartbeat> {
    let Ok(entries) = std::fs::read_dir(devices_dir(vault_root)) else { return Vec::new() };
    let mut beats: Vec<Heartbeat> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .filter_map(|e| serde_json::from_str::<Heartbeat>(&std::fs::read_to_string(e.path()).ok()?).ok())
        .filter(|b| is_device_id(&b.device_id))
        .collect();
    beats.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    beats
}

/// Whether the device whose id starts with `short_id` was seen within `HEARTBEAT_FRESH_DAYS` of `now`.
pub fn recently_seen(vault_root: &Path, short_id: &str, now: DateTime<FixedOffset>) -> bool {
    recent_heartbeat(vault_root, short_id, now).is_some()
}

/// The heartbeat `recently_seen` goes by, and when it was written.
pub fn recent_heartbeat(vault_root: &Path, short_id: &str, now: DateTime<FixedOffset>) -> Option<(Heartbeat, DateTime<FixedOffset>)> {
    let since = now - Duration::days(HEARTBEAT_FRESH_DAYS);
    heartbeats(vault_root)
        .into_iter()
        .filter(|b| b.device_id.starts_with(short_id))
        .filter_map(|b| DateTime::parse_from_rfc3339(&b.last_seen).ok().map(|seen| (b, seen)))
        .filter(|(_, seen)| *seen >= since)
        .max_by_key(|(_, seen)| *seen)
}

/// The other PLA devices that use this vault (MOB-VLT-006): every heartbeat but `own_id`'s, and a
/// device that has a `.pla/sync/<id>/` folder but no heartbeat (its `name`, `platform` and
/// `last_seen` are empty: the interface calls it an unknown device). In id order.
pub fn other_devices(vault_root: &Path, own_id: &str) -> Vec<Heartbeat> {
    let mut others: Vec<Heartbeat> = heartbeats(vault_root).into_iter().filter(|b| b.device_id != own_id).collect();
    if let Ok(entries) = std::fs::read_dir(vault_root.join(".pla").join("sync")) {
        for entry in entries.filter_map(|e| e.ok()).filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let id = entry.file_name().to_string_lossy().into_owned();
            if is_device_id(&id) && id != own_id && !others.iter().any(|b| b.device_id == id) {
                others.push(Heartbeat { device_id: id, name: String::new(), platform: String::new(), last_seen: String::new(), sync_level: 0 });
            }
        }
    }
    others.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    others
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    #[test]
    fn the_device_id_is_made_once_and_kept_in_the_data_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let first = Device::load_or_create(tmp.path()).unwrap();
        assert!(is_device_id(&first.id));
        assert_eq!(Device::load_or_create(tmp.path()).unwrap().id, first.id);
        assert_eq!(first.short_id().len(), SHORT_ID_LEN);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(Device::load_or_create(other.path()).unwrap().id, first.id, "another data folder is another device");
    }

    #[test]
    fn a_damaged_device_file_gets_a_new_id() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(DEVICE_FILE), "{ yarım").unwrap();
        let device = Device::load_or_create(tmp.path()).unwrap();
        assert!(is_device_id(&device.id));
        assert_eq!(Device::load_or_create(tmp.path()).unwrap().id, device.id);
    }

    #[test]
    fn heartbeat_is_written_under_pla_devices_with_platform_and_last_seen() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("kasa");
        let device = Device::load_or_create(&tmp.path().join("data")).unwrap();
        let file = write_heartbeat(&vault, &device, at("2026-12-09T10:00:00+03:00")).unwrap();
        assert_eq!(file, vault.join(".pla/devices").join(format!("{}.json", device.id)));
        let beat: Heartbeat = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(beat.platform, std::env::consts::OS);
        assert_eq!(beat.last_seen, "2026-12-09T10:00:00+03:00");
        assert!(!beat.name.is_empty());
        write_heartbeat(&vault, &device, at("2026-12-10T10:00:00+03:00")).unwrap();
        assert_eq!(heartbeats(&vault).len(), 1, "refreshed, not added");
        assert_eq!(heartbeats(&vault)[0].last_seen, "2026-12-10T10:00:00+03:00");
    }

    #[test]
    fn a_heartbeat_tells_what_its_device_can_read() {
        let tmp = tempfile::tempdir().unwrap();
        let device = Device::load_or_create(&tmp.path().join("data")).unwrap();
        let file = write_heartbeat(tmp.path(), &device, at("2026-12-09T10:00:00+03:00")).unwrap();
        assert_eq!(heartbeats(tmp.path())[0].sync_level, 2);
        // written by a PLA from before the level
        let old = format!(r#"{{"device_id":"{}","name":"PC","platform":"linux","last_seen":"2026-12-09T10:00:00+03:00"}}"#, device.id);
        std::fs::write(file, old).unwrap();
        assert_eq!(heartbeats(tmp.path())[0].sync_level, 0);
    }

    #[test]
    fn a_heartbeat_is_recent_for_thirty_days() {
        let tmp = tempfile::tempdir().unwrap();
        let device = Device::load_or_create(&tmp.path().join("data")).unwrap();
        write_heartbeat(tmp.path(), &device, at("2026-11-09T10:00:00+03:00")).unwrap();
        assert!(recently_seen(tmp.path(), device.short_id(), at("2026-12-09T10:00:00+03:00")));
        assert!(!recently_seen(tmp.path(), device.short_id(), at("2026-12-09T10:00:01+03:00")));
        assert!(!recently_seen(tmp.path(), "00000000", at("2026-11-10T10:00:00+03:00")), "another device");
    }

    #[test]
    fn own_heartbeat_is_not_another_device() {
        let tmp = tempfile::tempdir().unwrap();
        let device = Device::load_or_create(&tmp.path().join("data")).unwrap();
        write_heartbeat(tmp.path(), &device, at("2026-12-09T10:00:00+03:00")).unwrap();
        assert!(other_devices(tmp.path(), &device.id).is_empty());
        assert!(other_devices(&tmp.path().join("yok"), &device.id).is_empty(), "a vault without .pla");
    }

    #[test]
    fn a_second_heartbeat_is_reported() {
        // MOB-VLT-006: the desktop and the phone open the same vault
        let tmp = tempfile::tempdir().unwrap();
        let phone = Device::load_or_create(&tmp.path().join("phone")).unwrap();
        let desktop = Device { name: "Masaüstü".into(), platform: "windows".into(), ..Device::load_or_create(&tmp.path().join("desktop")).unwrap() };
        write_heartbeat(tmp.path(), &phone, at("2026-12-09T10:00:00+03:00")).unwrap();
        write_heartbeat(tmp.path(), &desktop, at("2026-12-08T22:00:00+03:00")).unwrap();
        let others = other_devices(tmp.path(), &phone.id);
        assert_eq!(others.len(), 1);
        assert_eq!((others[0].device_id.as_str(), others[0].name.as_str(), others[0].platform.as_str()), (desktop.id.as_str(), "Masaüstü", "windows"));
        assert_eq!(other_devices(tmp.path(), &desktop.id)[0].device_id, phone.id, "and the other way round");
    }

    #[test]
    fn a_sync_folder_without_heartbeat_counts_as_a_device() {
        let tmp = tempfile::tempdir().unwrap();
        let own = Device::load_or_create(&tmp.path().join("data")).unwrap();
        let sync = tmp.path().join(".pla/sync");
        let stranger = "0123456789abcdef0123456789abcdef";
        std::fs::create_dir_all(sync.join(stranger)).unwrap();
        std::fs::create_dir_all(sync.join(&own.id)).unwrap(); // our own log is not another device
        std::fs::create_dir_all(sync.join("not-a-device")).unwrap();
        std::fs::write(sync.join("fedcba9876543210fedcba9876543210"), "a file, not a folder").unwrap();
        let others = other_devices(tmp.path(), &own.id);
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].device_id, stranger);
        assert!(others[0].name.is_empty() && others[0].last_seen.is_empty(), "unknown device");
        // with a heartbeat too, it is listed once, by its heartbeat
        let beat = Heartbeat {
            device_id: stranger.into(),
            name: "Telefon".into(),
            platform: "android".into(),
            last_seen: "2026-12-09T10:00:00+03:00".into(),
            sync_level: 0,
        };
        std::fs::create_dir_all(tmp.path().join(".pla/devices")).unwrap();
        std::fs::write(tmp.path().join(format!(".pla/devices/{stranger}.json")), serde_json::to_string(&beat).unwrap()).unwrap();
        assert_eq!(other_devices(tmp.path(), &own.id), vec![beat]);
    }
}
