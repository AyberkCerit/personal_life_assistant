// Puts the Android llama-server into the APK as gen/android/app/src/main/jniLibs/arm64-v8a/libllama_server.so.
// The lib*.so name makes the package manager extract it to nativeLibraryDir, where the app may run it.
// Usage: npm run fetch-llama-android [-- --from <llama-server built for Android arm64>]
//        npm run fetch-llama-android -- --build [--cache <dir>]   (release builds, mobile M3 Task 3.10:
//            llama.cpp b<LLAMA_BUILD> from source with the NDK in NDK_HOME, cmake and ninja on PATH)
//        npm run fetch-llama-android -- --placeholder   (PR builds: an empty file, so the APK builds without llama.cpp)
//        npm run fetch-llama-android -- --check-alignment <file>   (16 KB pages, spec PLAY-2)
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LLAMA_BUILD as BUILD } from "./release-lib.mjs";

/** ELF, 64-bit, little-endian, e_machine 183 (AArch64): a desktop build would install and then fail to start. */
export function isArm64Elf(bytes) {
  return bytes.length > 64 && bytes.readUInt32BE(0) === 0x7f454c46 && bytes[4] === 2 && bytes[5] === 1 && bytes.readUInt16LE(18) === 183;
}

/** The `p_align` of every PT_LOAD segment of a 64-bit little-endian ELF (no llvm-readelf needed). */
export function loadAlignments(bytes) {
  const phoff = Number(bytes.readBigUInt64LE(32));
  const entSize = bytes.readUInt16LE(54);
  const count = bytes.readUInt16LE(56);
  const aligns = [];
  for (let i = 0; i < count; i++) {
    const at = phoff + i * entSize;
    if (at + 56 > bytes.length) throw new Error("program header table runs past the end of the file");
    if (bytes.readUInt32LE(at) === 1) aligns.push(Number(bytes.readBigUInt64LE(at + 48))); // PT_LOAD
  }
  return aligns;
}

/** Problems with `bytes` as the phone's llama-server: not arm64, or a LOAD segment below 16 KB (PLAY-2). */
export function alignmentProblems(bytes) {
  if (!isArm64Elf(bytes)) return ["not an arm64 ELF file"];
  const aligns = loadAlignments(bytes);
  if (aligns.length === 0) return ["no LOAD segments"];
  return aligns.filter((a) => a < 0x4000).map((a) => `a LOAD segment is aligned to 0x${a.toString(16)}, below 16 KB (0x4000)`);
}

/** The cmake options of the phone's build (the M0 spike's recipe, research/mobile-spike/build-llama-android.sh cpu). */
export function cmakeOptions(ndk, build = BUILD) {
  return [
    `-DCMAKE_TOOLCHAIN_FILE=${ndk}/build/cmake/android.toolchain.cmake`,
    "-DANDROID_ABI=arm64-v8a",
    "-DANDROID_PLATFORM=android-30", // MOB-PLT-002: minSdk 30
    "-DCMAKE_BUILD_TYPE=Release",
    "-DBUILD_SHARED_LIBS=OFF",
    "-DGGML_NATIVE=OFF",
    "-DGGML_CPU_KLEIDIAI=ON",
    "-DGGML_OPENMP=OFF",
    "-DGGML_LLAMAFILE=OFF",
    "-DLLAMA_OPENSSL=OFF",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    // a shallow clone has no history, so the build number is given; PLA runs --no-webui
    `-DLLAMA_BUILD_NUMBER=${build}`,
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    "-DLLAMA_BUILD_UI=OFF",
  ];
}

function build(cache) {
  const ndk = process.env.NDK_HOME || process.env.ANDROID_NDK_HOME;
  if (!ndk || !existsSync(join(ndk, "build", "cmake", "android.toolchain.cmake"))) throw new Error("set NDK_HOME to an NDK r28+ (16 KB pages)");
  const src = join(cache, `llama.cpp-b${BUILD}`);
  const run = (cmd, args) => execFileSync(cmd, args, { stdio: "inherit" });
  if (!existsSync(join(src, "CMakeLists.txt"))) {
    mkdirSync(cache, { recursive: true });
    run("git", ["clone", "--quiet", "--depth", "1", "--branch", `b${BUILD}`, "https://github.com/ggml-org/llama.cpp", src]);
  }
  const out = join(cache, "build-android-cpu");
  run("cmake", ["-S", src, "-B", out, "-G", "Ninja", ...cmakeOptions(ndk)]);
  run("cmake", ["--build", out, "--target", "llama-server"]);
  const server = join(out, "bin", "llama-server");
  run(join(ndk, "toolchains", "llvm", "prebuilt", "linux-x86_64", "bin", "llvm-strip"), [server]);
  return server;
}

function main(argv) {
  const desktop = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const target = join(desktop, "src-tauri", "gen", "android", "app", "src", "main", "jniLibs", "arm64-v8a", "libllama_server.so");
  const arg = (name) => {
    const i = argv.indexOf(name);
    if (i < 0) return null;
    if (!argv[i + 1]) throw new Error(`${name} needs a path`);
    return resolve(argv[i + 1]);
  };

  const checked = arg("--check-alignment");
  if (checked) {
    const problems = alignmentProblems(readFileSync(checked));
    for (const p of problems) console.error(`${checked}: ${p}`);
    if (problems.length) process.exit(1);
    console.log(`${checked}: 16 KB aligned`);
    return;
  }

  mkdirSync(dirname(target), { recursive: true });
  if (argv.includes("--placeholder")) {
    writeFileSync(target, "");
    console.log(`empty placeholder at ${target}`);
    return;
  }

  const source = argv.includes("--build")
    ? build(arg("--cache") ?? resolve(desktop, "../../research/mobile-spike/.cache"))
    : (arg("--from") ?? resolve(desktop, "../../research/mobile-spike/out/cpu/llama-server"));
  if (!existsSync(source)) {
    throw new Error(`No llama-server at ${source}. Build it with --build (llama.cpp b${BUILD}) or pass --from.`);
  }
  const bytes = readFileSync(source);
  const problems = alignmentProblems(bytes);
  if (problems.length) throw new Error(`${source}: ${problems.join("; ")}`);
  // The build number is compiled in as text ("build_number ... 11280"); the binary cannot run here to print it.
  if (!bytes.includes(Buffer.from(BUILD))) throw new Error(`${source} does not look like llama.cpp build ${BUILD}`);
  copyFileSync(source, target);
  console.log(`llama-server b${BUILD} (${(bytes.length / 1048576).toFixed(1)} MB, 16 KB aligned) -> ${target}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(e instanceof Error ? e.message : String(e));
    process.exit(1);
  }
}
