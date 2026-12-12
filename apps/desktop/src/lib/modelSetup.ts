// The phone's model setup (mobile M3 Task 3.2; MOB-MDL-001…004, MOB-MDL-009): what to show before
// the model is downloaded, from the device class, the network and the free space.
import type { DeviceClass } from "./api";

export interface NetworkStatus { connected: boolean; metered: boolean }

/** MOB-MDL-002: a phone keeps 1 GiB free besides the model (`MOBILE_SPARE_BYTES` in pla-core). */
export const MOBILE_SPARE_BYTES = 1024 ** 3;

export type SetupStep =
  | { kind: "recommend"; bytes: number }
  | { kind: "ai_off_class_c" }
  | { kind: "ai_off_class_b"; tryAnyway: true }
  | { kind: "confirm_metered"; bytes: number }
  | { kind: "no_space"; needBytes: number }
  | { kind: "offline" };

/**
 * `modelBytes`: what is left to download (the whole model, or the rest of a paused one).
 * `meteredOk`: the user already said yes to a metered download. `tryAnyway`: on a class B phone
 * the user chose to run the model anyway (only while charging, MOB-MDL-009).
 */
export function setupStep(cls: DeviceClass, net: NetworkStatus, freeBytes: number, modelBytes: number, meteredOk: boolean, tryAnyway = false): SetupStep {
  if (cls === "c") return { kind: "ai_off_class_c" };
  if (cls === "b" && !tryAnyway) return { kind: "ai_off_class_b", tryAnyway: true };
  const need = modelBytes + MOBILE_SPARE_BYTES;
  if (freeBytes < need) return { kind: "no_space", needBytes: need - freeBytes };
  if (!net.connected) return { kind: "offline" };
  if (net.metered && !meteredOk) return { kind: "confirm_metered", bytes: modelBytes };
  return { kind: "recommend", bytes: modelBytes };
}
