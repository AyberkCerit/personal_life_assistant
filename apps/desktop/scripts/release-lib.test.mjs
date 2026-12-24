import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  LLAMA_FILES,
  LLAMA_REQUIRED,
  PDFIUM_ASSETS,
  PDFIUM_BUILD,
  PDFIUM_REQUIRED,
  installerName,
  llamaProblems,
  pdfiumProblems,
  signConfig,
  strayFiles,
  versionProblems,
} from "./release-lib.mjs";

describe("release checks", () => {
  it("names the llama-server files that are missing", () => {
    // without them the installed PLA cannot run a language model, or ships without its licence
    const all = [...LLAMA_REQUIRED, "ggml-cpu-haswell.dll", "README.md"];
    expect(LLAMA_REQUIRED).toContain("LICENSE-llama.cpp.txt");
    expect(llamaProblems(all)).toEqual([]);
    expect(llamaProblems(all.filter((f) => f !== "llama.dll"))).toEqual(["llama.dll"]);
    expect(llamaProblems(LLAMA_REQUIRED)).toEqual(["ggml-cpu-*.dll"]);
    expect(llamaProblems(["README.md"])).toHaveLength(LLAMA_REQUIRED.length + 1);
  });

  it("finds files that do not belong in the installer", () => {
    // final review M6: the whole llama/ folder is bundled
    expect(strayFiles([...LLAMA_REQUIRED, "ggml-cpu-haswell.dll", "README.md"])).toEqual([]);
    expect(strayFiles(["llama.dll", "gemma.gguf", "notlar.txt"])).toEqual(["gemma.gguf", "notlar.txt"]);
  });

  it("names the PDFium files that are missing", () => {
    // without the library PDF import cannot read a PDF; without the licences it may not ship
    expect(pdfiumProblems(["pdfium.dll", "LICENSE", "licenses", "VERSION"])).toEqual([]);
    expect(pdfiumProblems(["pdfium.dll"])).toEqual(["LICENSE", "licenses"]);
    expect(pdfiumProblems([])).toEqual(PDFIUM_REQUIRED);
  });

  it("builds PDF import for the PDFium that ships", () => {
    // pdfium_latest moved on with a crate update, and no PDF could be read any more
    const cargo = readFileSync(new URL("../../../crates/pla-core/Cargo.toml", import.meta.url), "utf8");
    const features = /^pdfium-render = .*features = \[([^\]]*)\]/m.exec(cargo)?.[1];
    expect(features).toContain(`"pdfium_${PDFIUM_BUILD}"`);
    expect(features).not.toContain("pdfium_latest");
  });

  it("pins one PDFium build with a digest per platform", () => {
    expect(PDFIUM_BUILD).toMatch(/^\d+$/);
    for (const { lib, sha256 } of Object.values(PDFIUM_ASSETS)) {
      expect(lib).toMatch(/pdfium\.(dll|so)$/);
      expect(sha256).toMatch(/^[0-9a-f]{64}$/);
    }
  });

  it("wants one version in every manifest", () => {
    expect(versionProblems({ "tauri.conf.json": "0.1.0", "package.json": "0.1.0", "Cargo.toml": "0.1.0" })).toEqual([]);
    expect(versionProblems({ "tauri.conf.json": "0.2.0", "package.json": "0.1.0", "Cargo.toml": "0.2.0" })).toEqual(["package.json has 0.1.0, tauri.conf.json has 0.2.0"]);
  });

  it("names the installer as Tauri does", () => {
    expect(installerName("0.1.0")).toBe("PLA_0.1.0_x64-setup.exe");
  });

  it("signs only when a sign command is set", () => {
    // owner decision: unsigned until there is a certificate (NFR-SEC-009)
    expect(signConfig(undefined)).toBeNull();
    expect(signConfig("  ")).toBeNull();
    expect(signConfig("signtool sign /a %1")).toEqual({ bundle: { windows: { signCommand: "signtool sign /a %1" } } });
    expect(() => signConfig("signtool sign /a")).toThrow(/%1/);
    expect(() => signConfig("cmd /C echo %1>>log")).toThrow(/separate/);
  });
});
