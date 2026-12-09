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
