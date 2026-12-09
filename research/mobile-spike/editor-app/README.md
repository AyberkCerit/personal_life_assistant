# Editor trial (Android plan Task 0.7)

The desktop editor's CodeMirror setup (`apps/desktop/src/lib/editorTheme.ts`, `editorBlocks.ts`, slash and `[[` completion with made-up note names) in a Tauri 2 Android web view, without Tauri commands.

`MainActivity.kt` pads the root view by the keyboard and the system bars (`WindowInsetsCompat.Type.ime()`), the workaround for tauri #7868 / #13479. `adb shell am start -n dev.ayberkcerit.plaeditortrial/.MainActivity --ez noImeFix true` starts without it.

## Build

```bash
ln -sfn ../../../apps/desktop/node_modules node_modules   # apps/desktop needs `npm ci` first
ANDROID_HOME=~/Android/Sdk NDK_HOME=~/Android/Sdk/ndk/30.0.16248370 ./node_modules/.bin/tauri android build --target aarch64 --debug --apk
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

## Result (2026-12-09, Galaxy S25 FE, Android 17, with the IME fix)

Ayberk tried the checklist below with **Samsung Keyboard** and reported no problem ("bir sıkıntı yok"). The items were not reported one by one. **Gboard was not tried**: it is not installed on the phone. No screenshots were taken.

| Check | Samsung Keyboard | Gboard |
|---|---|---|
| Turkish text, autocorrect, `ı İ ğ ş ç ö ü`; "İçeriği göster" matches what was typed | ✓ | not tried |
| Caret stays above the keyboard at the end of a long note | ✓ | not tried |
| No scroll jumps while typing (codemirror #1663) | ✓ | not tried |
| Selection handles | ✓ | not tried |
| Undo | ✓ | not tried |
| `[[` completion | ✓ | not tried |
| `/` block menu | ✓ | not tried |

No blocking problem, so spec R2 (fallback editor) is not triggered. M2a item 4 (MOB-UI-002/-003) should keep the IME fix, recheck with Gboard, and compare against `noImeFix` once.
