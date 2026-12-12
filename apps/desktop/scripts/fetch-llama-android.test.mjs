import { existsSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { alignmentProblems, cmakeOptions, isArm64Elf, loadAlignments } from "./fetch-llama-android.mjs";

/** A minimal ELF64 header with program headers of the given (type, align) pairs. */
function elf(segments, machine = 183) {
  const phoff = 64;
  const buf = Buffer.alloc(phoff + segments.length * 56);
  buf.writeUInt32BE(0x7f454c46, 0);
  buf[4] = 2; // 64-bit
  buf[5] = 1; // little-endian
  buf.writeUInt16LE(machine, 18);
  buf.writeBigUInt64LE(BigInt(phoff), 32);
  buf.writeUInt16LE(56, 54);
  buf.writeUInt16LE(segments.length, 56);
  segments.forEach(([type, align], i) => {
    buf.writeUInt32LE(type, phoff + i * 56);
    buf.writeBigUInt64LE(BigInt(align), phoff + i * 56 + 48);
  });
  return buf;
}

describe("the phone's llama-server", () => {
  it("alignment_check_rejects_4k_pages", () => {
    const file = elf([[6, 8], [1, 0x4000], [1, 0x1000]]);
    expect(loadAlignments(file)).toEqual([0x4000, 0x1000]);
    expect(alignmentProblems(file)).toEqual(["a LOAD segment is aligned to 0x1000, below 16 KB (0x4000)"]);
  });

  it("alignment_check_accepts_16k", () => {
    expect(alignmentProblems(elf([[1, 0x4000], [2, 8], [1, 0x10000]]))).toEqual([]);
  });

  it("refuses a desktop build", () => {
    expect(isArm64Elf(elf([[1, 0x4000]], 62))).toBe(false); // x86-64
    expect(alignmentProblems(elf([[1, 0x4000]], 62))).toEqual(["not an arm64 ELF file"]);
  });

  it("builds for minSdk 30 without OpenMP, the web UI or OpenSSL, with KleidiAI", () => {
    const opts = cmakeOptions("/ndk", "11280");
    expect(opts).toContain("-DCMAKE_TOOLCHAIN_FILE=/ndk/build/cmake/android.toolchain.cmake");
    for (const o of ["-DANDROID_PLATFORM=android-30", "-DGGML_CPU_KLEIDIAI=ON", "-DGGML_NATIVE=OFF", "-DGGML_OPENMP=OFF", "-DLLAMA_OPENSSL=OFF", "-DLLAMA_BUILD_UI=OFF", "-DLLAMA_BUILD_NUMBER=11280"]) {
      expect(opts).toContain(o);
    }
  });

  // the M0 spike's build, when this machine has it
  const spike = new URL("../../../research/mobile-spike/out/cpu/llama-server", import.meta.url);
  it.skipIf(!existsSync(spike))("passes for the spike's real build", () => {
    expect(alignmentProblems(readFileSync(spike))).toEqual([]);
  });
});
