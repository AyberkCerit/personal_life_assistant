/** Which window layout PLA shows: the three-pane desktop shell or the phone shell (spec §11.3, İK-14). */
export type Shell = "desktop" | "mobile";

/**
 * `platform` is `TAURI_ENV_PLATFORM` from the build (`android`, `ios`, `windows`, `linux`, `macos`;
 * undefined in a plain `vite` run). A browser preview with the mock backend asks for the phone shell
 * with `?shell=mobile`.
 */
export function shellFor(platform: string | undefined, search: string): Shell {
  const asked = new URLSearchParams(search).get("shell");
  if (asked === "mobile" || asked === "desktop") return asked;
  return platform === "android" || platform === "ios" ? "mobile" : "desktop";
}

/** Whose words the texts use (`variants` in i18n.ts); a plain browser reads as Windows. */
export type System = "windows" | "linux" | "phone";

export function systemFor(platform: string | undefined, search: string): System {
  if (shellFor(platform, search) === "mobile") return "phone";
  return platform === "linux" ? "linux" : "windows";
}

/** What the settings can hand to the system on `on` (user test: buttons that did nothing). */
export function systemButtons(on: System) {
  return {
    /** "Show in folder": a phone has no file manager to open one of PLA's folders in. */
    folders: on !== "phone",
    /** A phone's dialog cannot choose a folder (`FolderPickerNotImplemented`, user test finding Y7). */
    pickFolder: on !== "phone",
    /** Linux desktops share no address for their notification settings. */
    notificationSettings: on === "windows",
    /** Start at sign-in is a desktop's. */
    autostart: on !== "phone",
  };
}

/** The system this page runs on. */
export const system: System = systemFor(import.meta.env.TAURI_ENV_PLATFORM, globalThis.location?.search ?? "");
export const buttons = systemButtons(system);
