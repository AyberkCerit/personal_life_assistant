// MOB-VLT-006: the other PLA devices that use the vault, named for the phone's warning.
import type { OtherDevice } from "./api";

/** The devices' names, comma-separated; a device known only by its sync folder is `unknown`. */
export function deviceNames(devices: OtherDevice[], unknown: string): string {
  return devices.map((d) => d.name.trim() || unknown).join(", ");
}
