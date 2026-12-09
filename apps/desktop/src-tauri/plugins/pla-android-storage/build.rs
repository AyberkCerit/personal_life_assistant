// The plugin has no commands of its own: the app's `mobile_storage` commands call it from Rust.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
