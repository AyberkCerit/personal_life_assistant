import { describe, expect, it } from "vitest";
import { AUTOSAVE_MAX_MS, AUTOSAVE_MS, EXTRACT_IDLE_MS, NoteSession, type Clock } from "./triggers";

class FakeClock implements Clock {
  now = 0;
  private next = 1;
  private timers = new Map<number, { at: number; fn: () => void }>();
  set(fn: () => void, ms: number): number {
    const id = this.next++;
    this.timers.set(id, { at: this.now + ms, fn });
    return id;
  }
  clear(id: number): void {
    this.timers.delete(id);
  }
  advance(ms: number): void {
    const end = this.now + ms;
    for (;;) {
      const due = [...this.timers.entries()].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
      if (!due) break;
      this.timers.delete(due[0]);
      this.now = due[1].at;
      due[1].fn();
    }
    this.now = end;
  }
}

function setup() {
  const clock = new FakeClock();
  const saves: string[] = [];
  const queued: string[] = [];
  const session = new NoteSession("notes/a.md", async (p) => void saves.push(p), (p) => void queued.push(p), clock);
  return { clock, saves, queued, session };
}

describe("NoteSession", () => {
  it("autosaves once, 2 s after the last keystroke", () => {
    const { clock, saves, session } = setup();
    session.edited();
    clock.advance(1500);
    session.edited();
    clock.advance(AUTOSAVE_MS - 1);
    expect(saves).toEqual([]);
    clock.advance(1);
    expect(saves).toEqual(["notes/a.md"]);
  });

  it("saves every 5 s while the user types on without a pause (user test Y8)", () => {
    const { clock, saves, queued, session } = setup();
    const typeFor = (ms: number) => {
      for (let t = 0; t < ms; t += 500) {
        session.edited();
        clock.advance(500);
      }
    };
    typeFor(AUTOSAVE_MAX_MS - 500);
    expect(saves).toEqual([]);
    typeFor(500);
    expect(saves).toEqual(["notes/a.md"]);
    typeFor(13_000 - AUTOSAVE_MAX_MS);
    expect(saves.length).toBe(2); // at 5 and 10 s: a forced stop loses 5 s at most
    clock.advance(AUTOSAVE_MS);
    expect(saves.length).toBe(3); // and the pause save as before
    expect(queued).toEqual([]); // saving while typing never starts extraction (FR-EXT-003)
  });

  it("counts the longest wait from the first unsaved change, not from an earlier save", async () => {
    const { clock, saves, session } = setup();
    session.edited();
    await session.blurred();
    expect(saves.length).toBe(1);
    clock.advance(AUTOSAVE_MAX_MS - 1000);
    session.edited(); // the first unsaved change since: nothing is due 1 s later
    clock.advance(1000);
    expect(saves.length).toBe(1);
    clock.advance(1000);
    expect(saves.length).toBe(2);
    clock.advance(AUTOSAVE_MAX_MS);
    expect(saves.length).toBe(2); // nothing new typed, nothing saved
  });

  it("never queues extraction because of autosave alone (FR-EXT-003)", () => {
    const { clock, queued, session } = setup();
    session.edited();
    clock.advance(EXTRACT_IDLE_MS - 1);
    expect(queued).toEqual([]);
  });

  it("queues after 45 s without typing (FR-EXT-002)", () => {
    const { clock, queued, session } = setup();
    session.edited();
    clock.advance(EXTRACT_IDLE_MS);
    expect(queued).toEqual(["notes/a.md"]);
    clock.advance(EXTRACT_IDLE_MS * 2);
    expect(queued).toEqual(["notes/a.md"]);
  });

  it("closing saves pending text and queues only an edited note", async () => {
    const { saves, queued, session } = setup();
    await session.close();
    expect(queued).toEqual([]);
    session.edited();
    await session.close();
    expect(saves).toEqual(["notes/a.md"]);
    expect(queued).toEqual(["notes/a.md"]);
  });

  it("blur saves at once without queueing", async () => {
    const { clock, saves, queued, session } = setup();
    session.edited();
    await session.blurred();
    expect(saves).toEqual(["notes/a.md"]);
    clock.advance(AUTOSAVE_MS);
    expect(saves).toEqual(["notes/a.md"]);
    expect(queued).toEqual([]);
  });

  it("going to the background saves and queues an edited note at once, and editing goes on", async () => {
    const { clock, saves, queued, session } = setup();
    session.edited();
    await session.hidden();
    expect(saves).toEqual(["notes/a.md"]);
    expect(queued).toEqual(["notes/a.md"]);
    clock.advance(EXTRACT_IDLE_MS);
    expect(queued).toEqual(["notes/a.md"]);
    session.edited();
    clock.advance(EXTRACT_IDLE_MS);
    expect(queued).toEqual(["notes/a.md", "notes/a.md"]);
  });
});
