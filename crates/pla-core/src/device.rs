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
/// How long a heartbeat counts as "this device is still in use" (MOB-SYN-007).
pub const HEARTBEAT_FRESH_DAYS: i64 = 30;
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

fn is_device_id(id: &str) -> bool {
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
    let beat = Heartbeat { device_id: device.id.clone(), name: device.name.clone(), platform: device.platform.clone(), last_seen: now.to_rfc3339() };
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
    let since = now - Duration::days(HEARTBEAT_FRESH_DAYS);
    heartbeats(vault_root)
        .iter()
        .filter(|b| b.device_id.starts_with(short_id))
        .filter_map(|b| DateTime::parse_from_rfc3339(&b.last_seen).ok())
        .any(|seen| seen >= since)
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
    fn a_heartbeat_is_recent_for_thirty_days() {
        let tmp = tempfile::tempdir().unwrap();
        let device = Device::load_or_create(&tmp.path().join("data")).unwrap();
        write_heartbeat(tmp.path(), &device, at("2026-11-09T10:00:00+03:00")).unwrap();
        assert!(recently_seen(tmp.path(), device.short_id(), at("2026-12-09T10:00:00+03:00")));
        assert!(!recently_seen(tmp.path(), device.short_id(), at("2026-12-09T10:00:01+03:00")));
        assert!(!recently_seen(tmp.path(), "00000000", at("2026-11-10T10:00:00+03:00")), "another device");
    }
}
