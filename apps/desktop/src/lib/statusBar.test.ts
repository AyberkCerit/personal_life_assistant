import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import type { WorkerStatus } from "./api";
import { workingKey } from "./qa";
import StatusBar from "./StatusBar.svelte";

const status = (over: Partial<WorkerStatus>): WorkerStatus => ({ queued: 0, model: "off", busy: false, last_error: null, added: 0, paused: false, ...over });
const bar = (over: Partial<WorkerStatus>) => render(StatusBar, { props: { status: status(over), onResume: () => {} } }).body;

// the test environment speaks English
describe("the model while its server starts (user test B-20)", () => {
  it("says so in the status bar", () => {
    expect(bar({ model: "starting", busy: true })).toContain("The model is starting");
  });
  it("says so under a question that waits for it, until a tool or the answer comes", () => {
    expect(workingKey(null, true)).toBe("status.model.starting");
    expect(workingKey(null, false)).toBe("qa.thinking");
    expect(workingKey("search_notes", true)).toBe("qa.using.search_notes");
  });
});
