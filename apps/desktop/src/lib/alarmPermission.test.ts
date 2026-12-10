import { describe, expect, it } from "vitest";
import { alarmAsk, readAnswered, withAnswered } from "./alarmPermission";

const off = { notifications: false, exact: false };

describe("alarmAsk", () => {
  it("asks nothing before the first reminder (MOB-NTF-005)", () => {
    expect(alarmAsk(off, false, [])).toBeNull();
  });
  it("asks for notifications first, then explains exact alarms", () => {
    expect(alarmAsk(off, true, [])).toBe("notifications");
    expect(alarmAsk({ notifications: true, exact: false }, true, [])).toBe("exact");
    expect(alarmAsk(off, true, ["notifications"])).toBe("exact");
  });
  it("asks each question once", () => {
    expect(alarmAsk(off, true, ["notifications", "exact"])).toBeNull();
    expect(alarmAsk({ notifications: true, exact: true }, true, [])).toBeNull();
  });
});

describe("answered cards", () => {
  it("survive a restart through one stored value", () => {
    expect(readAnswered(null)).toEqual([]);
    const stored = withAnswered(readAnswered(withAnswered([], "exact")), "exact");
    expect(stored).toBe("exact");
    expect(readAnswered(withAnswered(readAnswered(stored), "notifications"))).toEqual(["exact", "notifications"]);
    expect(readAnswered("exact,bogus")).toEqual(["exact"]);
  });
});
