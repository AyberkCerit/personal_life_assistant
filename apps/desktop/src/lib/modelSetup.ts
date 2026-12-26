// The phone's model setup (mobile M3 Task 3.2; MOB-MDL-001…004, MOB-MDL-009): what to show before
// the model is downloaded, from the device class, the network and the free space.
import type { DeviceClass, ModelStatus } from "./api";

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

/** What the setup still downloads: the language model without the `received` part of it, and the
 *  search model that follows it (MOB-MEM-003). */
export function setupBytes(status: Pick<ModelStatus, "recommended" | "search_bytes">, received: number): number {
  return Math.max(0, status.recommended.size - received) + status.search_bytes;
}

/**
 * `modelBytes`: what is left to download (`setupBytes`).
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
