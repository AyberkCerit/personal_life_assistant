package dev.ayberkcerit.plaspike

import android.app.ActivityManager
import android.content.Context
import android.os.PowerManager
import java.io.File
import java.net.HttpURLConnection
import java.net.ServerSocket
import java.net.URL
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Starts llama-server from nativeLibraryDir (spec §7.2, A path), sends the extraction test set's
 * request bodies in a loop for [seconds], and writes one CSV row per request:
 * latency, server RSS, thermal headroom/status, process importance, server cpuset, server alive.
 * Every 10 consecutive requests count as one "note" (spec MH2: a note with 10 changed blocks).
 */
class Runner(private val ctx: Context, private val mode: String, private val stop: AtomicBoolean) {

    fun run(modelName: String, threads: Int, seconds: Int): File {
        val out = File(ctx.getExternalFilesDir(null), "results").apply { mkdirs() }
        val stamp = System.currentTimeMillis() / 1000
        val csv = File(out, "$mode-$stamp.csv")
        val answers = File(out, "$mode-$stamp.answers.jsonl")
        val server = File(ctx.applicationInfo.nativeLibraryDir, "libllama_server.so")
        val model = File(ctx.getExternalFilesDir(null), modelName)
        require(server.canExecute()) { "missing or not executable: $server" }
        require(model.isFile) { "model not found: $model (adb push it there, see README)" }

        val port = ServerSocket(0).use { it.localPort }
        val args = listOf(
            server.path, "-m", model.path, "-t", "$threads", "-c", "2048", "-ngl", "0", "-np", "1",
            "--no-webui", "--reasoning", "off", "-fa", "on", "-ctk", "q8_0", "-ctv", "q8_0",
            "-ub", "256", "-b", "512", "--host", "127.0.0.1", "--port", "$port",
        )
        val proc = ProcessBuilder(args).redirectErrorStream(true)
            .redirectOutput(File(out, "$mode-$stamp.server.log")).start()
        val base = "http://127.0.0.1:$port"
        try {
            val t0 = System.nanoTime()
            while (!healthy(base)) {
                check(proc.isAlive) { "llama-server exited during start, see server.log" }
                // A WorkManager job with the screen off took over 120 s to load the model; give it 6 minutes
                // so the load time itself is measured (load_s in the CSV header).
                check(System.nanoTime() - t0 < 360_000_000_000) { "llama-server not healthy in 360 s" }
                Thread.sleep(250)
            }
            val loadS = (System.nanoTime() - t0) / 1e9
            val requests = ctx.assets.open("requests.jsonl").bufferedReader().readLines().filter { it.isNotBlank() }
            val pm = ctx.getSystemService(PowerManager::class.java)
            val start = System.nanoTime()
            var noteStart = start
            var i = 0
            csv.printWriter().use { w ->
                w.println("# mode=$mode model=$modelName threads=$threads load_s=${"%.2f".format(loadS)}")
                w.println("t_s,idx,id,latency_s,note_idx,note_s,rss_kb,headroom,thermal_status,importance,cpuset,server_alive")
                answers.printWriter().use { a ->
                    while (!stop.get() && (System.nanoTime() - start) / 1e9 < seconds) {
                        val line = requests[i % requests.size]
                        val id = Regex("\"id\":\\s*\"([^\"]+)\"").find(line)?.groupValues?.get(1) ?: "?"
                        val body = line.substringAfter("\"body\":").trimEnd().removeSuffix("}")
                        val t = System.nanoTime()
                        val (ok, raw) = post("$base/v1/chat/completions", body)
                        val lat = (System.nanoTime() - t) / 1e9
                        a.println("{\"id\":\"$id\",\"ok\":$ok,\"raw\":${jsonString(raw)}}")
                        val pid = serverPid()
                        val noteS = if ((i + 1) % 10 == 0) (System.nanoTime() - noteStart) / 1e9 else null
                        if (noteS != null) noteStart = System.nanoTime()
                        w.println(listOf(
                            "%.1f".format((System.nanoTime() - start) / 1e9), i, id, "%.2f".format(lat), i / 10,
                            noteS?.let { "%.2f".format(it) } ?: "", pid?.let(::rssKb) ?: "",
                            "%.3f".format(pm.getThermalHeadroom(10)), pm.currentThermalStatus, importance(),
                            pid?.let(::cpuset) ?: "", proc.isAlive,
                        ).joinToString(","))
                        w.flush()
                        if (!proc.isAlive) break // recorded as server_alive=false: the system killed it
                        i++
                    }
                }
            }
        } finally {
            proc.destroy()
        }
        return csv
    }

    private fun healthy(base: String) = try {
        (URL("$base/health").openConnection() as HttpURLConnection).run {
            connectTimeout = 1000; readTimeout = 1000; responseCode == 200
        }
    } catch (_: Exception) { false }

    private fun post(url: String, body: String): Pair<Boolean, String> = try {
        val c = URL(url).openConnection() as HttpURLConnection
        c.requestMethod = "POST"; c.doOutput = true; c.readTimeout = 300_000
        c.setRequestProperty("Content-Type", "application/json")
        c.outputStream.use { it.write(body.toByteArray()) }
        val ok = c.responseCode == 200
        (ok to (if (ok) c.inputStream else c.errorStream).bufferedReader().readText())
    } catch (e: Exception) { false to e.toString() }

    /** The server's pid: our own processes are readable in /proc. */
    private fun serverPid(): Int? = File("/proc").listFiles()?.firstNotNullOfOrNull { d ->
        d.name.toIntOrNull()?.takeIf {
            runCatching { File(d, "cmdline").readText().contains("libllama_server.so") }.getOrDefault(false)
        }
    }

    private fun rssKb(pid: Int) = runCatching {
        File("/proc/$pid/status").readLines().first { it.startsWith("VmRSS") }.filter(Char::isDigit)
    }.getOrDefault("")

    private fun cpuset(pid: Int) = runCatching { File("/proc/$pid/cpuset").readText().trim() }.getOrDefault("")

    private fun importance(): Int = ActivityManager.RunningAppProcessInfo().also {
        ActivityManager.getMyMemoryState(it)
    }.importance

    private fun jsonString(s: String) = buildString {
        append('"')
        for (ch in s) when (ch) {
            '"' -> append("\\\""); '\\' -> append("\\\\"); '\n' -> append("\\n"); '\r' -> append("\\r"); '\t' -> append("\\t")
            else -> if (ch < ' ') append("\\u%04x".format(ch.code)) else append(ch)
        }
        append('"')
    }
}
