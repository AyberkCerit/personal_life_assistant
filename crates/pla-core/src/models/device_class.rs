//! Which on-device AI a phone gets (mobile spec §2.3, MOB-MDL-001, -009): read from the kernel's
//! `/proc/meminfo` and `/proc/cpuinfo`, so it needs no Android API and is tested on any machine.
//!
//! The kernel reports less than the box says: an 8 GB phone shows ~7.2–7.6 GiB of `MemTotal`, a
//! 6 GB one ~5.4 GiB. The thresholds sit below those (mobile M3 plan, plan decision 1).

use std::collections::BTreeSet;

use serde::Serialize;

/// The spec's device classes. Desktops are not classified: they report `Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DeviceClass {
    /// A: arm64, ≥ 8 GB, dot-product instructions. Extraction and the assistant.
    #[serde(rename = "a")]
    Full,
    /// B: arm64, 6 GB (or 8 GB without dot product). AI starts off; "try anyway" extracts only
    /// while charging and keeps the assistant off.
    #[serde(rename = "b")]
    Limited,
    /// C: less memory, or not arm64. Notes, tasks, metrics and reminders; no model.
    #[serde(rename = "c")]
    NoAi,
}

/// Class A's `MemTotal` floor: 6.5 GiB.
pub const FULL_MIN_KIB: u64 = 6_815_744;
/// Class B's `MemTotal` floor: 4.8 GiB.
pub const LIMITED_MIN_KIB: u64 = 5_033_165;

/// `MemTotal` in KiB from a `/proc/meminfo` text.
pub fn mem_total_kib(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| line.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok())
}

/// The CPU feature flags from a `/proc/cpuinfo` text (the first `Features` line; every core of a
/// phone reports the same set to user space).
pub fn cpu_features(cpuinfo: &str) -> BTreeSet<String> {
    cpuinfo
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "Features").then(|| value.split_whitespace().map(str::to_owned).collect())
        })
        .unwrap_or_default()
}

/// The class for a device with `mem_total_kib` of memory, CPU architecture `arch`
/// (`std::env::consts::ARCH`) and CPU `features`.
pub fn classify(mem_total_kib: u64, arch: &str, features: &BTreeSet<String>) -> DeviceClass {
    if arch != "aarch64" || mem_total_kib < LIMITED_MIN_KIB {
        return DeviceClass::NoAi;
    }
    if mem_total_kib >= FULL_MIN_KIB && features.contains("asimddp") {
        DeviceClass::Full
    } else {
        DeviceClass::Limited
    }
}

/// This device's class: phones from `/proc` (unreadable means no AI rather than a guess),
/// desktops always `Full`.
pub fn this_device() -> DeviceClass {
    if !cfg!(target_os = "android") {
        return DeviceClass::Full;
    }
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    match mem_total_kib(&read("/proc/meminfo")) {
        Some(kib) => classify(kib, std::env::consts::ARCH, &cpu_features(&read("/proc/cpuinfo"))),
        None => DeviceClass::NoAi,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference phone's (SM-S731B) feature line, as `/proc/cpuinfo` shows it.
    const S25_FE_CPUINFO: &str = "processor\t: 0\nBogoMIPS\t: 52.00\nFeatures\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp asimdhp cpuid asimdrdm jscvt fcma lrcpc dcpop sha3 sm3 sm4 asimddp sha512 sve asimdfhm dit uscat ilrcpc flagm ssbs sb paca pacg dcpodp sve2 sveaes svepmull svebitperm svesha3 svesm4 flagm2 frint svei8mm svebf16 i8mm bf16 dgh bti\nCPU implementer\t: 0x41\n";
    /// An older core without the dot-product instructions.
    const OLD_CPUINFO: &str = "processor\t: 0\nFeatures\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp asimdhp cpuid asimdrdm lrcpc dcpop\n";

    fn meminfo(kib: u64) -> String {
        format!("MemTotal:       {kib} kB\nMemFree:          812344 kB\nMemAvailable:    3021884 kB\n")
    }

    fn class_of(kib: u64, cpuinfo: &str) -> DeviceClass {
        classify(mem_total_kib(&meminfo(kib)).unwrap(), "aarch64", &cpu_features(cpuinfo))
    }

    #[test]
    fn reference_phone_is_class_a() {
        assert_eq!(mem_total_kib(&meminfo(7_563_740)), Some(7_563_740));
        assert!(cpu_features(S25_FE_CPUINFO).contains("i8mm"));
        assert_eq!(class_of(7_563_740, S25_FE_CPUINFO), DeviceClass::Full);
    }

    #[test]
    fn six_gb_phone_is_class_b() {
        assert_eq!(class_of(5_612_000, S25_FE_CPUINFO), DeviceClass::Limited);
    }

    #[test]
    fn four_gb_phone_has_no_ai() {
        assert_eq!(class_of(3_800_000, S25_FE_CPUINFO), DeviceClass::NoAi);
    }

    #[test]
    fn eight_gb_without_dotprod_is_class_b() {
        assert_eq!(class_of(7_563_740, OLD_CPUINFO), DeviceClass::Limited);
    }

    #[test]
    fn x86_64_emulator_has_no_ai() {
        assert_eq!(classify(16_000_000, "x86_64", &cpu_features(S25_FE_CPUINFO)), DeviceClass::NoAi);
    }

    #[test]
    fn unreadable_meminfo_means_no_ai() {
        assert_eq!(mem_total_kib(""), None);
        assert_eq!(mem_total_kib("MemTotal: lots kB\n"), None);
        assert!(cpu_features("").is_empty());
    }

    #[test]
    fn classes_serialise_as_the_specs_letters() {
        let letters: Vec<String> = [DeviceClass::Full, DeviceClass::Limited, DeviceClass::NoAi].iter().map(|c| serde_json::to_string(c).unwrap()).collect();
        assert_eq!(letters, ["\"a\"", "\"b\"", "\"c\""]);
    }

    #[test]
    fn desktops_are_not_classified() {
        if !cfg!(target_os = "android") {
            assert_eq!(this_device(), DeviceClass::Full);
        }
    }
}
