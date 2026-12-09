// Puts the Android llama-server into the APK as gen/android/app/src/main/jniLibs/arm64-v8a/libllama_server.so.
// The lib*.so name makes the package manager extract it to nativeLibraryDir, where the app may run it.
// Usage: npm run fetch-llama-android [-- --from <llama-server built for Android arm64 by research/mobile-spike/build-llama-android.sh>]
//        npm run fetch-llama-android -- --placeholder   (CI: an empty file, so the APK builds without llama.cpp)
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LLAMA_BUILD as BUILD } from "./release-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const desktop = resolve(here, "..");
const target = join(desktop, "src-tauri", "gen", "android", "app", "src", "main", "jniLibs", "arm64-v8a", "libllama_server.so");
mkdirSync(dirname(target), { recursive: true });

if (process.argv.includes("--placeholder")) {
  writeFileSync(target, "");
  console.log(`empty placeholder at ${target}`);
  process.exit(0);
}

const fromArg = process.argv.indexOf("--from");
if (fromArg > 0 && !process.argv[fromArg + 1]) {
  console.error("--from needs the path of an Android arm64 llama-server");
  process.exit(1);
}
const source = fromArg > 0 ? resolve(process.argv[fromArg + 1]) : resolve(desktop, "../../research/mobile-spike/out/cpu/llama-server");
if (!existsSync(source)) {
  console.error(`No llama-server at ${source}. Build it with research/mobile-spike/build-llama-android.sh (llama.cpp b${BUILD}) or pass --from.`);
  process.exit(1);
}
const bytes = readFileSync(source);
// ELF, 64-bit, little-endian, e_machine 183 (AArch64): a desktop build would install and then fail to start.
const isArm64Elf = bytes.length > 20 && bytes.readUInt32BE(0) === 0x7f454c46 && bytes[4] === 2 && bytes[5] === 1 && bytes.readUInt16LE(18) === 183;
if (!isArm64Elf) {
  console.error(`${source} is not an arm64 ELF executable`);
  process.exit(1);
}
// The build number is compiled in as text ("build_number ... 11280"); the binary cannot run here to print it.
if (!bytes.includes(Buffer.from(BUILD))) {
  console.error(`${source} does not look like llama.cpp build ${BUILD}`);
  process.exit(1);
}
copyFileSync(source, target);
console.log(`llama-server b${BUILD} (${(bytes.length / 1048576).toFixed(1)} MB) -> ${target}`);
