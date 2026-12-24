//! Which llama-server and which model PLA uses (model-manager spec § 5).

use std::path::{Path, PathBuf};

use pla_core::llm::ServerConfig;
use pla_core::settings::AppSettings;

/// The first candidate that is an existing file.
pub fn first_existing(candidates: impl IntoIterator<Item = Option<PathBuf>>) -> Option<PathBuf> {
    candidates.into_iter().flatten().find(|p| p.is_file())
}

/// The first candidate that is an existing folder.
#[cfg(desktop)]
pub fn first_dir(candidates: impl IntoIterator<Item = Option<PathBuf>>) -> Option<PathBuf> {
    candidates.into_iter().flatten().find(|p| p.is_dir())
}

/// Server: settings, `PLA_LLAMA_SERVER`, then the bundled copy. Model: settings, then `PLA_MODEL`.
pub fn server_config(settings: &AppSettings, env: &dyn Fn(&str) -> Option<PathBuf>, bundled_server: Option<PathBuf>) -> Option<ServerConfig> {
    let model = first_existing([settings.model_path.clone(), env("PLA_MODEL")])?;
    Some(ServerConfig::new(server_bin(settings, env, bundled_server)?, model))
}

/// The llama-server both models run on: settings, `PLA_LLAMA_SERVER`, then the bundled copy.
pub fn server_bin(settings: &AppSettings, env: &dyn Fn(&str) -> Option<PathBuf>, bundled_server: Option<PathBuf>) -> Option<PathBuf> {
    first_existing([settings.llama_server.clone(), env("PLA_LLAMA_SERVER"), bundled_server])
}

/// Android packages llama-server as `libllama_server.so` (Android plan Task 1.5): the package manager
/// extracts it to `nativeLibraryDir`, the only app folder it may run from, next to PLA's own library.
pub const ANDROID_SERVER_LIB: &str = "libllama_server.so";
/// PLA's own library on Android (the Tauri `cdylib`).
pub const ANDROID_APP_LIB: &str = "libpla_desktop_lib.so";

/// The folder `lib` was loaded from, read from a `/proc/self/maps` text. Saves a JNI call for
/// `applicationInfo.nativeLibraryDir`: it is where the package manager put PLA's own library.
pub fn loaded_library_dir(maps: &str, lib: &str) -> Option<PathBuf> {
    maps.lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .find(|path| path.starts_with('/') && Path::new(path).file_name().is_some_and(|n| n == lib))
        .and_then(|path| Path::new(path).parent().map(Path::to_path_buf))
}

/// `nativeLibraryDir/libllama_server.so` on this phone.
pub fn android_server() -> Option<PathBuf> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    first_existing([loaded_library_dir(&maps, ANDROID_APP_LIB).map(|d| d.join(ANDROID_SERVER_LIB))])
}

/// The real environment, for `server_config`.
pub fn process_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from)
}

/// FR-MDL-019: what removing the active model does. Only a model PLA downloaded itself (a catalogue
/// id, inside PLA's models folder) is deleted; a file the user chose stays where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Delete(PathBuf),
    Unlink,
}

pub fn removal(settings: &AppSettings, models_dir: Option<&Path>) -> Option<Removal> {
    let path = settings.model_path.as_ref()?;
    let ours = settings.model_id.is_some() && models_dir.zip(path.parent()).is_some_and(|(dir, parent)| same_dir(dir, parent));
    Some(if ours { Removal::Delete(path.clone()) } else { Removal::Unlink })
}

pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().trim_end_matches(['/', '\\']).eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['/', '\\'])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn file(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, b"x").unwrap();
        p
    }

    #[test]
    fn the_server_is_found_next_to_plas_own_library() {
        // Android plan Task 1.6 (MOB-MDL-007): an extracted APK's nativeLibraryDir, as /proc/self/maps shows it.
        let dir = "/data/app/~~x1Q==/dev.ayberkcerit.pla-Yz2==/lib/arm64";
        let maps = format!(
            "7b1c000000-7b1c021000 r--p 00000000 fd:2e 131 /apex/com.android.runtime/lib64/bionic/libc.so\n\
             7b2a000000-7b2a800000 r-xp 00000000 fe:35 9 {dir}/libpla_desktop_lib.so\n\
             7b2b000000-7b2b001000 rw-p 00000000 00:00 0 [anon:libc_malloc]\n"
        );
        assert_eq!(loaded_library_dir(&maps, ANDROID_APP_LIB), Some(PathBuf::from(dir)));
        assert_eq!(loaded_library_dir(&maps, "libother.so"), None);
        assert_eq!(loaded_library_dir("7b2b000000-7b2b001000 rw-p 00000000 00:00 0\n", ANDROID_APP_LIB), None, "anonymous mapping");
    }

    #[test]
    fn a_library_folder_is_found_next_to_the_program() {
        // Linux without a package: the resource folder is /usr/lib/PLA, and PDFium lies next to the program
        let tmp = tempfile::tempdir().unwrap();
        let (missing, next_to_exe) = (tmp.path().join("usr/lib/PLA/pdfium"), tmp.path().join("pdfium"));
        std::fs::create_dir(&next_to_exe).unwrap();
        assert_eq!(first_dir([Some(missing.clone()), Some(next_to_exe.clone())]), Some(next_to_exe));
        assert_eq!(first_dir([None, Some(missing)]), None);
        assert_eq!(first_dir([Some(file(tmp.path(), "a file"))]), None);
    }

    #[test]
    fn settings_win_over_the_environment_which_wins_over_the_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let (set_bin, env_bin, bundled) = (file(tmp.path(), "a.exe"), file(tmp.path(), "b.exe"), file(tmp.path(), "c.exe"));
        let (set_model, env_model) = (file(tmp.path(), "a.gguf"), file(tmp.path(), "b.gguf"));
        let env = |k: &str| match k {
            "PLA_LLAMA_SERVER" => Some(env_bin.clone()),
            "PLA_MODEL" => Some(env_model.clone()),
            _ => None,
        };
        let s = AppSettings { llama_server: Some(set_bin.clone()), model_path: Some(set_model.clone()), ..AppSettings::default() };
        let cfg = server_config(&s, &env, Some(bundled.clone())).unwrap();
        assert_eq!((cfg.server_bin, cfg.model), (set_bin, set_model));
        let cfg = server_config(&AppSettings::default(), &env, Some(bundled.clone())).unwrap();
        assert_eq!((cfg.server_bin, cfg.model), (env_bin, env_model.clone()));
        let only_model = |k: &str| (k == "PLA_MODEL").then(|| env_model.clone());
        assert_eq!(server_config(&AppSettings::default(), &only_model, Some(bundled.clone())).unwrap().server_bin, bundled);
    }

    #[test]
    fn only_a_model_pla_downloaded_is_deleted() {
        // FR-MDL-019, settings Review Focus 2
        let tmp = tempfile::tempdir().unwrap();
        let models = tmp.path().join("PLA").join("models");
        std::fs::create_dir_all(&models).unwrap();
        let ours = file(&models, "gemma.gguf");
        let theirs = file(tmp.path(), "benim.gguf");
        let downloaded = AppSettings { model_path: Some(ours.clone()), model_id: Some("gemma-4-e2b-it-q3km".into()), ..AppSettings::default() };
        assert_eq!(removal(&downloaded, Some(&models)), Some(Removal::Delete(ours.clone())));
        let chosen = AppSettings { model_path: Some(theirs.clone()), model_id: None, ..AppSettings::default() };
        assert_eq!(removal(&chosen, Some(&models)), Some(Removal::Unlink));
        let chosen_inside = AppSettings { model_path: Some(ours.clone()), model_id: None, ..AppSettings::default() };
        assert_eq!(removal(&chosen_inside, Some(&models)), Some(Removal::Unlink), "no catalogue id: the user's own file");
        let id_elsewhere = AppSettings { model_path: Some(theirs), model_id: Some("x".into()), ..AppSettings::default() };
        assert_eq!(removal(&id_elsewhere, Some(&models)), Some(Removal::Unlink), "outside PLA's folder");
        assert_eq!(removal(&downloaded, None), Some(Removal::Unlink), "no LOCALAPPDATA: never guess");
        assert_eq!(removal(&AppSettings::default(), Some(&models)), None);
    }

    #[test]
    fn missing_files_are_skipped_and_no_model_means_no_config() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = file(tmp.path(), "c.exe");
        let s = AppSettings { llama_server: Some(tmp.path().join("gone.exe")), model_path: Some(tmp.path().join("gone.gguf")), ..AppSettings::default() };
        assert_eq!(server_config(&s, &|_| None, Some(bundled.clone())), None, "no model file");
        let model = file(tmp.path(), "m.gguf");
        let s = AppSettings { llama_server: Some(tmp.path().join("gone.exe")), model_path: Some(model), ..AppSettings::default() };
        assert_eq!(server_config(&s, &|_| None, Some(bundled.clone())).unwrap().server_bin, bundled);
    }
}
