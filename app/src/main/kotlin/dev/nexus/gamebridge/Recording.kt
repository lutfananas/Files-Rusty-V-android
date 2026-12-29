package dev.nexus.gamebridge

import java.util.Locale

/** One interval of a recording made by the Rust recorder. Null means the phone did not offer the value. */
data class Sample(
    val time: Int,
    val frames: Int = 0,
    val fps: Double = 0.0,
    /** Frame time in ms to number of frames. */
    val histogram: Map<Int, Int> = emptyMap(),
    /** Refresh rate of the display, and the frame rate that the game asked Android for. */
    val hz: Int? = null,
    val wish: Double? = null,
    /** The lowest allowed clock among the CPU clusters, as a share of what the hardware can do. */
    val cpuCap: Double? = null,
    val gpuLoad: Double? = null,
    /** The same for the GPU, and the part of the system that sets the limit. */
    val gpuCap: Double? = null,
    val gpuLimiter: String? = null,
    val freeMb: Double? = null,
    /** Share of the time in which everything waited for memory, 0 to 100. */
    val stall: Double? = null,
    val cpuTemp: Double? = null,
    val gpuTemp: Double? = null,
    val skinTemp: Double? = null,
    val batteryTemp: Double? = null,
    val watts: Double? = null,
    val pluggedIn: Boolean = false,
    val thermalStatus: Int? = null,
    /** The thread of the game that worked most, and its share of one core, 0 to 100. */
    val thread: String? = null,
    val threadLoad: Double? = null,
)

data class Recording(val game: String, val step: Int, val finished: Boolean, val samples: List<Sample>)

/** Reads the lines that rust/src/sample.rs writes: `t=2 n=120 fps=59.9 ms=16:118,33:2 …`. */
fun parseRecording(text: String): Recording {
    // Everything after the last line break may still be half written.
    val lines = text.substringBeforeLast('\n', "").lines()
    val head = values(lines[0])
    return Recording(
        game = head["game"].orEmpty(),
        step = head["step"]?.toIntOrNull() ?: 1,
        finished = lines.last() == "end",
        samples = lines.mapNotNull { line ->
            // The name of the thread comes last and can hold spaces.
            val v = values(line.substringBefore(" name="))
            Sample(
                time = v["t"]?.toIntOrNull() ?: return@mapNotNull null,
                frames = v["n"]?.toIntOrNull() ?: 0,
                fps = v["fps"]?.toDoubleOrNull() ?: 0.0,
                histogram = v["ms"].orEmpty().split(',').mapNotNull {
                    val (ms, n) = it.split(':').takeIf { pair -> pair.size == 2 } ?: return@mapNotNull null
                    (ms.toIntOrNull() ?: return@mapNotNull null) to (n.toIntOrNull() ?: return@mapNotNull null)
                }.toMap(),
                hz = v["hz"]?.toIntOrNull(),
                wish = v["wish"]?.toDoubleOrNull(),
                cpuCap = v["cap"]?.toDoubleOrNull(),
                gpuLoad = v["gpu"]?.toDoubleOrNull(),
                gpuCap = v["gpu_cap"]?.toDoubleOrNull(),
                gpuLimiter = v["gpu_by"],
                freeMb = v["free_mb"]?.toDoubleOrNull(),
                stall = v["stall"]?.toDoubleOrNull(),
                cpuTemp = v["cpu_c"]?.toDoubleOrNull(),
                gpuTemp = v["gpu_c"]?.toDoubleOrNull(),
                skinTemp = v["skin_c"]?.toDoubleOrNull(),
                batteryTemp = v["bat_c"]?.toDoubleOrNull(),
                watts = v["watt"]?.toDoubleOrNull(),
                pluggedIn = v["plugged"] == "1",
                thermalStatus = v["hot"]?.toIntOrNull(),
                thread = line.substringAfter(" name=", "").ifEmpty { null },
                threadLoad = v["thread"]?.toDoubleOrNull(),
            )
        },
    )
}

private fun values(line: String) = line.split(' ').filter { '=' in it }.associate { it.substringBefore('=') to it.substringAfter('=') }

enum class Cause { NO_FRAMES, TOO_SHORT, HEAT, MEMORY, GPU_LIMITED, GPU, CPU, FRAME_CAP, UNCLEAR }

data class Verdict(
    val cause: Cause,
    val fps: Double = 0.0,
    /** From the frame time that 99% of the frames stay under. */
    val lowFps: Double? = null,
    val firstFps: Double = 0.0,
    val lastFps: Double = 0.0,
    val slowFrames: Double? = null,
    val cap: Int? = null,
    val gaps: Boolean = false,
)

private val CAPS = listOf(30, 40, 45, 48, 60, 90, 120, 144, 165)

private fun averageFps(s: List<Sample>): Double {
    val seconds = s.sumOf { it.frames / it.fps }
    return if (seconds > 0) s.sumOf { it.frames } / seconds else 0.0
}

private fun List<Double?>.mean(): Double? = filterNotNull().takeIf { it.isNotEmpty() }?.average()

fun judge(r: Recording): Verdict {
    val gaps = r.samples.zipWithNext().any { (a, b) -> b.time - a.time > r.step * 4 + 10 }
    val played = r.samples.filter { it.frames > 0 && it.fps > 0 }
    if (played.isEmpty()) return Verdict(Cause.NO_FRAMES, gaps = gaps)

    val histogram = sortedMapOf<Int, Int>()
    for (s in played) for ((ms, n) in s.histogram) histogram.merge(ms, n, Int::plus)
    val total = histogram.values.sum()
    fun percentile(p: Double): Int {
        var seen = 0
        for ((ms, n) in histogram) { seen += n; if (seen >= total * p) return ms }
        return 0
    }
    val typical = percentile(0.5)
    val part = (played.size / 4).coerceAtLeast(1)
    val first = averageFps(played.take(part))
    val last = averageFps(played.takeLast(part))
    val fps = averageFps(played)
    val slow = if (total == 0) null else 100.0 * histogram.filterKeys { it > typical * 1.5 + 1 }.values.sum() / total
    val base = Verdict(
        Cause.UNCLEAR, fps, percentile(0.99).let { if (it > 0) 1000.0 / it else null }, first, last, slow,
        // Menus and loading screens are slower, so the usual rate counts and not the average. Android measures in
        // whole milliseconds, which makes 60 FPS look like 62.5.
        played.map { it.fps }.sorted()[played.size / 2].let { usual -> CAPS.firstOrNull { usual in it * 0.95..it * 1.045 } }, gaps,
    )
    // Heat needs time to build up, so a short session cannot rule it out.
    if (played.size * r.step < 180) return base.copy(cause = Cause.TOO_SHORT)

    val end = played.takeLast(part)
    fun fell(cap: (Sample) -> Double?) = (played.take(part).map(cap).mean() ?: 1.0) - (end.map(cap).mean() ?: 1.0) > 0.05
    val capFell = fell { it.cpuCap } || fell { it.gpuCap }
    val hot = end.any { (it.thermalStatus ?: 0) >= 2 }
    return base.copy(
        cause = when {
            last < first * 0.9 && (capFell || hot) -> Cause.HEAT
            base.cap != null && (slow ?: 0.0) < 3 -> Cause.FRAME_CAP
            (played.map { it.stall }.mean() ?: 0.0) >= 5 -> Cause.MEMORY
            (played.map { it.gpuLoad }.mean() ?: 0.0) >= 90 ->
                if ((played.map { it.gpuCap }.mean() ?: 1.0) < 0.8) Cause.GPU_LIMITED else Cause.GPU
            (played.map { it.threadLoad }.mean() ?: 0.0) >= 85 -> Cause.CPU
            else -> Cause.UNCLEAR
        },
    )
}

fun describe(r: Recording): String {
    val v = judge(r)
    val id = Locale.forLanguageTag("id")
    fun n(x: Double) = String.format(id, "%.1f", x)
    val conclusion = when (v.cause) {
        Cause.NO_FRAMES -> "FPS game tidak terbaca. Kirim laporan ini bersama hasil Baca HP agar pembacanya bisa disesuaikan."
        Cause.TOO_SHORT -> "Rekaman terlalu pendek untuk disimpulkan. Main minimal 3 menit, sebaiknya 15 menit, supaya efek panas terlihat."
        Cause.HEAT -> "Panas. FPS turun seiring waktu sementara sistem membatasi kecepatan. Menaikkan clock akan memperburuknya; " +
            "yang membantu adalah mengurangi beban atau menahan FPS di angka yang stabil."
        Cause.MEMORY -> "RAM kurang. Game sering menunggu data dipindah dari dan ke memori terkompresi. " +
            "Menutup aplikasi latar sebelum main paling membantu."
        Cause.GPU_LIMITED -> "GPU penuh, padahal sistem tidak mengizinkannya berjalan secepat kemampuannya. " +
            "Yang perlu diperiksa adalah pembatas di bawah ini, dan suhunya."
        Cause.GPU -> "GPU penuh. Yang paling membantu adalah menurunkan resolusi render atau efek grafis."
        Cause.CPU -> "CPU penuh di satu thread game. Menurunkan resolusi tidak banyak menolong; penempatan inti dan clock lebih berpengaruh."
        Cause.FRAME_CAP -> {
            val hz = r.samples.mapNotNull { it.hz }.maxOrNull()
            val wish = r.samples.mapNotNull { it.wish }.maxOrNull()
            val spare = (r.samples.map { it.gpuLoad }.mean() ?: 100.0) < 70
            "Stabil di batas ${v.cap} FPS" + (if (spare) ", dan GPU masih punya sisa tenaga. " else ". ") + when {
                hz == null || v.cap == null -> "Pembatasnya kemungkinan pengaturan game atau sistem."
                hz <= v.cap * 1.05 -> "Layarnya sendiri berjalan di $hz Hz selama bermain, jadi batasnya di layar."
                wish != null && wish <= v.cap * 1.05 -> "Layarnya $hz Hz, dan game sendiri yang meminta ${v.cap} FPS. Naikkan di pengaturan game."
                else -> "Layarnya $hz Hz, jadi batasnya di pengaturan game atau di sistem."
            }
        }
        Cause.UNCLEAR -> "Penyebabnya belum jelas dari angka ini. Kirim laporannya untuk diperiksa."
    }
    val s = r.samples
    fun peak(name: String, unit: String, get: (Sample) -> Double?) =
        s.mapNotNull(get).maxOrNull()?.let { "$name: ${n(it)}$unit" }
    return buildList {
        add(conclusion)
        add("")
        if (v.cause != Cause.NO_FRAMES) {
            add("FPS rata-rata: ${n(v.fps)}")
            v.lowFps?.let { add("FPS terendah 1%: ${n(it)}") }
            add("FPS awal → akhir: ${n(v.firstFps)} → ${n(v.lastFps)}")
            v.slowFrames?.let { add("Frame tersendat: ${n(it)}%") }
        }
        s.map { it.gpuLoad }.mean()?.let { add("Beban GPU rata-rata: ${n(it)}%") }
        s.map { it.threadLoad }.mean()?.let { load ->
            val name = s.mapNotNull { it.thread }.groupingBy { it }.eachCount().maxByOrNull { it.value }?.key
            add("Thread game tersibuk: $name, rata-rata ${n(load)}% dari satu inti")
        }
        s.map { it.watts }.mean()?.let { add("Daya rata-rata: ${n(it)} watt") }
        s.mapNotNull { it.cpuCap }.minOrNull()?.let { add("Batas clock CPU terendah: ${n(it * 100)}%") }
        s.map { it.gpuCap }.mean()?.let { cap ->
            val by = s.mapNotNull { it.gpuLimiter }.groupingBy { it }.eachCount().maxByOrNull { it.value }?.key
            add("Batas clock GPU rata-rata: ${n(cap * 100)}%" + if (by == null) "" else ", paling sering oleh $by")
        }
        s.mapNotNull { it.freeMb }.minOrNull()?.let { add("RAM tersedia paling sedikit: ${n(it / 1024)} GB") }
        s.map { it.stall }.mean()?.let { add("Waktu menunggu memori: ${n(it)}%") }
        listOfNotNull(
            peak("Suhu CPU tertinggi", " °C") { it.cpuTemp },
            peak("Suhu GPU tertinggi", " °C") { it.gpuTemp },
            peak("Suhu bodi tertinggi", " °C") { it.skinTemp },
            peak("Suhu baterai tertinggi", " °C") { it.batteryTemp },
        ).forEach(::add)
        if (s.any { it.pluggedIn }) add("Catatan: kabel daya terpasang, jadi HP lebih panas dan daya game tidak bisa diukur.")
        if (v.gaps) add("Catatan: ada bagian yang tidak terekam karena sistem menahan perekam.")
    }.joinToString("\n")
}

private val PRIVATE = listOf(
    Regex("""\b(?:[0-9a-fA-F]{2}:){5}[0-9a-fA-F]{2}\b"""),
    Regex("""\b\d{15}\b"""),
    Regex("""[\w.+-]+@[\w-]+\.[\w.]+"""),
)

/** Second safety net after the choices made in probe.sh: MAC addresses, IMEI and e-mail addresses. */
fun redact(text: String) = PRIVATE.fold(text) { t, r -> r.replace(t, "[disembunyikan]") }
