import { describe, expect, it } from "vitest";
import { render } from "svelte/server";
import type { WorkerStatus } from "./api";
import { modelNotice, startFailed } from "./modelText";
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

describe("a model that cannot start (FR-MDL-014, user test O6)", () => {
  it("is said once in the status bar, with the technical text to read", () => {
    const body = bar({ model: "failed", last_error: "model_start||llama-server exited: bad magic", queued: 1 });
    expect(body).toContain("The model could not start");
    expect(body).toContain('title="llama-server exited: bad magic"');
    expect(body).not.toContain("The AI model could not start.");
    expect(bar({ model: "failed", last_error: "disk_full||" })).toContain("The disk is full");
  });
  it("offers another file, unless the server itself is missing", () => {
    expect(modelNotice(true, true, "model_start||bad magic")).toEqual({ text: "model.failed", offer: true });
    expect(modelNotice(true, true, null)).toEqual({ text: "model.failed", offer: true });
    expect(modelNotice(true, true, "model_server_missing|/opt/x|")).toEqual({ text: null, offer: false });
  });
  it("says that no model is installed when the file is gone, and nothing while all is well", () => {
    expect(modelNotice(false, false, null)).toEqual({ text: "model.banner", offer: true });
    expect(modelNotice(false, true, "model_file_missing|/m.gguf|")).toEqual({ text: "model.banner", offer: true });
    expect(modelNotice(true, false, null)).toBeNull();
  });
  it("stays while PLA tries again with the next note", () => {
    expect(startFailed(false, "failed")).toBe(true);
    expect(startFailed(true, "starting")).toBe(true);
    expect(startFailed(false, "starting")).toBe(false);
    for (const model of ["running", "off", "not_installed"] as const) expect(startFailed(true, model)).toBe(false);
  });
});
