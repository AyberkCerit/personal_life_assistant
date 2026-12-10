// The plugin has no commands of its own: the app's `alarm_cmds` commands call it from Rust.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
