package dev.nexus.gamebridge

import java.util.Locale

/** One interval of a recording made by assets/record.sh. Null means the phone did not offer the value. */
data class Sample(
    val time: Long,
    val frames: Int,
    val fps: Double,
    /** Frame time in ms to number of frames. */
    val histogram: Map<Int, Int>,
    /** The lowest allowed clock among the CPU clusters, as a share of what the hardware can do. */
    val cpuCap: Double?,
    /** Load of the busiest core, 0 to 100. */
    val busiestCore: Double?,
    val gpuLoad: Int?,
    val cpuTemp: Double?,
    val gpuTemp: Double?,
    val skinTemp: Double?,
    val batteryTemp: Double?,
    val charging: Boolean,
    val thermalStatus: Int?,
)

data class Recording(val game: String, val step: Int, val finished: Boolean, val samples: List<Sample>)

fun parseRecording(text: String): Recording {
    var game = ""
    var step = 5
    var finished = false
    val zones = mutableMapOf<String, String>()
    val samples = mutableListOf<Sample>()
    var block = mutableListOf<List<String>>()
    var before = emptyMap<String, Pair<Long, Long>>()

    fun flush() {
        if (block.isEmpty()) return
        val cores = block.filter { it[0] == "C" && it.size == 4 && it[1] != "cpu" }
            .mapNotNull { l -> l[2].toLongOrNull()?.let { t -> l[3].toLongOrNull()?.let { i -> l[1] to (t to i) } } }.toMap()
        toSample(block, zones, before, cores)?.let { samples += it }
        before = cores
        block = mutableListOf()
    }

    for (line in text.lineSequence()) {
        val f = line.trim().split(' ')
        when (f[0]) {
            "" -> Unit
            "PKG" -> game = f.getOrElse(1) { "" }
            "STEP" -> step = f.getOrNull(1)?.toIntOrNull() ?: step
            "TZ" -> if (f.size > 2) zones[f[1]] = f.drop(2).joinToString(" ").lowercase()
            "END" -> finished = true
            "S" -> { flush(); block += f }
            else -> if (block.isNotEmpty()) block += f
        }
    }
    // Without END, the last interval may still be half written.
    if (finished) flush()
    return Recording(game, step, finished, samples)
}

private class Layer(var frames: Int = 0, var fps: Double = 0.0, val histogram: MutableMap<Int, Int> = mutableMapOf())

private fun toSample(
    block: List<List<String>>,
    zones: Map<String, String>,
    before: Map<String, Pair<Long, Long>>,
    cores: Map<String, Pair<Long, Long>>,
): Sample? {
    val time = block[0].getOrNull(1)?.toLongOrNull() ?: return null
    val layers = mutableListOf<Layer>()
    for (f in block) when (f[0]) {
        "L" -> layers += Layer()
        "N" -> layers.lastOrNull()?.frames = f.getOrNull(1)?.toIntOrNull() ?: 0
        "A" -> layers.lastOrNull()?.fps = f.getOrNull(1)?.toDoubleOrNull() ?: 0.0
        "H" -> for (pair in f.drop(1)) {
            val ms = pair.substringBefore("ms=", "").toIntOrNull() ?: continue
            val n = pair.substringAfter('=').toIntOrNull() ?: continue
            if (n > 0) layers.lastOrNull()?.histogram?.merge(ms, n, Int::plus)
        }
    }
    // A game has several layers; the one that draws most is the picture.
    val layer = layers.maxByOrNull { it.frames } ?: Layer()

    val temps = block.lastOrNull { it[0] == "T" }.orEmpty().drop(1).mapNotNull {
        val celsius = (it.substringAfter(':').toDoubleOrNull() ?: return@mapNotNull null) / 1000
        (zones[it.substringBefore(':')] ?: return@mapNotNull null) to celsius
    }.filter { it.second in 1.0..130.0 }
    fun hottest(vararg names: String) = temps.filter { (type, _) -> names.any { it in type } }.maxOfOrNull { it.second }

    val battery = block.lastOrNull { it[0] == "B" }.orEmpty()
    return Sample(
        time = time,
        frames = layer.frames,
        fps = layer.fps,
        histogram = layer.histogram,
        cpuCap = block.filter { it[0] == "P" && it.size == 5 }.mapNotNull {
            val hardware = it[4].toDoubleOrNull()?.takeIf { max -> max > 0 } ?: return@mapNotNull null
            it[3].toDoubleOrNull()?.div(hardware)
        }.minOrNull(),
        busiestCore = cores.mapNotNull { (name, now) ->
            val old = before[name] ?: return@mapNotNull null
            val total = now.first - old.first
            if (total <= 0) null else (100.0 * (total - (now.second - old.second)) / total).coerceIn(0.0, 100.0)
        }.maxOrNull(),
        gpuLoad = block.lastOrNull { it[0] == "GU" }?.getOrNull(1)?.toIntOrNull()?.takeIf { it in 0..100 },
        cpuTemp = hottest("cpu", "soc"),
        gpuTemp = hottest("gpu", "mali"),
        skinTemp = hottest("skin", "shell"),
        batteryTemp = battery.getOrNull(1)?.toDoubleOrNull()?.div(10)?.takeIf { it in 1.0..100.0 },
        charging = battery.getOrNull(2) == "Charging",
        thermalStatus = block.lastOrNull { it[0] == "TS" }?.lastOrNull()?.toIntOrNull(),
    )
}

enum class Cause { NO_FRAMES, TOO_SHORT, HEAT, GPU, CPU, FRAME_CAP, UNCLEAR }

data class Verdict(
    val cause: Cause,
    val fps: Double = 0.0,
    /** From the frame time that 99% of the frames stay under. */
    val lowFps: Double = 0.0,
    val firstFps: Double = 0.0,
    val lastFps: Double = 0.0,
    val slowFrames: Double = 0.0,
    val cap: Int? = null,
    val gaps: Boolean = false,
)

private val CAPS = listOf(30, 40, 45, 48, 60, 90, 120, 144, 165)

private fun averageFps(s: List<Sample>): Double {
    val seconds = s.sumOf { it.frames / it.fps }
    return if (seconds > 0) s.sumOf { it.frames } / seconds else 0.0
}

private fun <T : Number> List<T?>.mean(): Double? = filterNotNull().takeIf { it.isNotEmpty() }?.map { it.toDouble() }?.average()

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
    val slow = if (total == 0) 0.0 else 100.0 * histogram.filterKeys { it > typical * 1.5 + 1 }.values.sum() / total
    val base = Verdict(
        Cause.UNCLEAR, fps, percentile(0.99).let { if (it > 0) 1000.0 / it else 0.0 }, first, last, slow,
        CAPS.firstOrNull { fps in it * 0.95..it * 1.02 }, gaps,
    )
    // Heat needs time to build up, so a short session cannot rule it out.
    if (played.size * r.step < 180) return base.copy(cause = Cause.TOO_SHORT)

    val end = played.takeLast(part)
    val capFell = (played.take(part).map { it.cpuCap }.mean() ?: 1.0) - (end.map { it.cpuCap }.mean() ?: 1.0) > 0.05
    val hot = end.any { (it.thermalStatus ?: 0) >= 2 }
    return base.copy(
        cause = when {
            last < first * 0.9 && (capFell || hot) -> Cause.HEAT
            base.cap != null && slow < 3 -> Cause.FRAME_CAP
            (played.map { it.gpuLoad }.mean() ?: 0.0) >= 90 -> Cause.GPU
            (played.map { it.busiestCore }.mean() ?: 0.0) >= 90 -> Cause.CPU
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
        Cause.GPU -> "GPU penuh. Yang paling membantu adalah menurunkan resolusi render atau efek grafis."
        Cause.CPU -> "Satu inti CPU penuh. Menurunkan resolusi tidak banyak menolong; penempatan inti dan clock lebih berpengaruh."
        Cause.FRAME_CAP -> "Stabil di batas ${v.cap} FPS. Pembatasnya kemungkinan pengaturan game atau sistem, bukan tenaga HP."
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
            add("FPS terendah 1%: ${n(v.lowFps)}")
            add("FPS awal → akhir: ${n(v.firstFps)} → ${n(v.lastFps)}")
            add("Frame tersendat: ${n(v.slowFrames)}%")
        }
        s.map { it.gpuLoad }.mean()?.let { add("Beban GPU rata-rata: ${n(it)}%") }
        s.map { it.busiestCore }.mean()?.let { add("Inti CPU tersibuk rata-rata: ${n(it)}%") }
        s.mapNotNull { it.cpuCap }.minOrNull()?.let { add("Batas clock CPU terendah: ${n(it * 100)}%") }
        listOfNotNull(
            peak("Suhu CPU tertinggi", " °C") { it.cpuTemp },
            peak("Suhu GPU tertinggi", " °C") { it.gpuTemp },
            peak("Suhu bodi tertinggi", " °C") { it.skinTemp },
            peak("Suhu baterai tertinggi", " °C") { it.batteryTemp },
        ).forEach(::add)
        if (s.any { it.charging }) add("Catatan: HP sedang diisi daya, jadi lebih panas dari biasanya.")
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
