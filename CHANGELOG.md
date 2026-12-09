# Changelog

## 0.2.0 (2026-12)

The desktop release that prepares PLA for a second device (the Android app). Most of it is groundwork; on the desktop you will notice the last two items under "Changed".

### Changed

- **llama-server ends with PLA on Linux too.** If PLA crashes or is killed, the model server no longer keeps running and holding memory. At the next start PLA also ends a server a previous run left behind (#38).
- **This computer has a device id.** PLA keeps it in its own data folder and writes a small heartbeat file to `.pla/devices/` in the vault. Backups are now named `pla-<device>-YYYY-MM-DD.db`. Older `pla-YYYY-MM-DD.db` backups are still listed and can be restored. A backup from another device that used this vault in the last 30 days is no longer offered automatically, so two devices do not end up with forked data; you can still restore it from the settings (#39).

### Fixed

- Daily maintenance and memory checks now run on Linux (#32).
- Dependencies updated within their versions; this also closes a vite security advisory (#33).

### Under the hood

- Routine tasks get deterministic ids, so two devices that roll the same routine make the same task (#35).
- Two workers can share the extraction queue safely: a note is claimed before it is processed, and a claim left by a stopped worker is taken over (#36).
- Desktop-only code (tray, start at sign-in, single instance, PDF import) is separated at compile time, so the core and the app shell build for Android (#37).
- CI checks formatting with rustfmt (#34).

## 0.1.1 and earlier

See the [GitHub releases](https://github.com/AyberkCerit/personal_life_assistant/releases).
