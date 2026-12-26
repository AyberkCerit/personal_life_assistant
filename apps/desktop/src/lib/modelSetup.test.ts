import { describe, expect, it } from "vitest";
import { MOBILE_SPARE_BYTES, setupBytes, setupStep } from "./modelSetup";
import type { CatalogEntry } from "./api";

const MODEL = 3_041_378_400;
const WIFI = { connected: true, metered: false };
const CELL = { connected: true, metered: true };
const ROOM = 64 * 1024 ** 3;

const SEARCH = 333_590_944;

describe("setupBytes", () => {
  const recommended = { size: MODEL } as CatalogEntry;

  it("the_setup_size_counts_both_models", () => {
    expect(setupBytes({ recommended, search_bytes: SEARCH }, 0)).toBe(MODEL + SEARCH);
    expect(setupBytes({ recommended, search_bytes: SEARCH }, 1_000_000_000)).toBe(MODEL - 1_000_000_000 + SEARCH);
  });

  it("leaves the search model out where it is off or already here", () => {
    expect(setupBytes({ recommended, search_bytes: 0 }, 0)).toBe(MODEL);
    expect(setupBytes({ recommended, search_bytes: 0 }, MODEL + 1)).toBe(0);
  });
});

describe("setupStep", () => {
  it("asks about both models but needs room only for the language model", () => {
    const room = MODEL + MOBILE_SPARE_BYTES;
    expect(setupStep("a", WIFI, room, MODEL, false, false, MODEL + SEARCH)).toEqual({ kind: "recommend", bytes: MODEL + SEARCH });
    expect(setupStep("a", CELL, room, MODEL, false, false, MODEL + SEARCH)).toEqual({ kind: "confirm_metered", bytes: MODEL + SEARCH });
  });

  it("recommends the model on a class A phone on Wi-Fi with room", () => {
    expect(setupStep("a", WIFI, ROOM, MODEL, false)).toEqual({ kind: "recommend", bytes: MODEL });
  });

  it("asks before a cellular download, with the size", () => {
    expect(setupStep("a", CELL, ROOM, MODEL, false)).toEqual({ kind: "confirm_metered", bytes: MODEL });
    expect(setupStep("a", CELL, ROOM, MODEL, true)).toEqual({ kind: "recommend", bytes: MODEL });
  });

  it("says how much room is missing, keeping a spare gigabyte", () => {
    expect(setupStep("a", WIFI, MODEL + MOBILE_SPARE_BYTES - 1, MODEL, false)).toEqual({ kind: "no_space", needBytes: 1 });
    expect(setupStep("a", WIFI, MODEL + MOBILE_SPARE_BYTES, MODEL, false).kind).toBe("recommend");
  });

  it("turns AI off on class C and offers to try anyway on class B", () => {
    expect(setupStep("c", WIFI, ROOM, MODEL, false)).toEqual({ kind: "ai_off_class_c" });
    expect(setupStep("b", WIFI, ROOM, MODEL, false)).toEqual({ kind: "ai_off_class_b", tryAnyway: true });
    expect(setupStep("b", WIFI, ROOM, MODEL, false, true).kind).toBe("recommend");
  });

  it("waits for a connection", () => {
    expect(setupStep("a", { connected: false, metered: false }, ROOM, MODEL, false)).toEqual({ kind: "offline" });
  });
});
