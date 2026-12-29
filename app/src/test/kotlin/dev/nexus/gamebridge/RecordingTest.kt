package dev.nexus.gamebridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.TimeUnit

class RecordingTest {
    private fun sample(i: Int, ms: Int = 16, fps: Double = 60.0, cap: Double = 1.0, gpu: Int? = 50, core: Double? = 50.0, thermal: Int = 0, slow: Int = 0) =
        Sample(i * 5L, 300, fps, mapOf(ms to 300 - slow, ms * 3 to slow), cap, core, gpu, 70.0, 70.0, 40.0, 38.0, false, thermal)

    private fun session(samples: List<Sample>) = Recording("com.game", 5, true, samples)
    private fun session(sample: (Int) -> Sample) = session(List(60, sample))

    @Test fun causes() {
        assertEquals(Cause.NO_FRAMES, judge(session(emptyList())).cause)
        assertEquals(Cause.TOO_SHORT, judge(session(List(10) { sample(it) })).cause)
        assertEquals(Cause.FRAME_CAP, judge(session { sample(it) }).cause)
        assertEquals(60, judge(session { sample(it) }).cap)
        assertEquals(Cause.HEAT, judge(session { if (it < 30) sample(it) else sample(it, 25, 40.0, 0.7) }).cause)
        assertEquals(Cause.GPU, judge(session { sample(it, 19, 52.0, gpu = 98) }).cause)
        assertEquals(Cause.CPU, judge(session { sample(it, 19, 52.0, core = 97.0) }).cause)
        assertEquals(Cause.UNCLEAR, judge(session { sample(it, 19, 52.0, gpu = null, core = null) }).cause)
    }

    @Test fun lowFpsAndStutter() {
        val v = judge(session { sample(it, slow = 15) })
        assertEquals(1000.0 / 48, v.lowFps, 0.01)
        assertEquals(5.0, v.slowFrames, 0.01)
    }

    @Test fun halfWrittenLogIsNotAProblem() {
        val r = parseRecording("PKG a.b\nSTEP 5\nTZ 0 cpu-big\nS 100\nL x\nN 10\nA 60\nT 0:50000\nS 105\nL x\nN 1")
        assertFalse(r.finished)
        assertEquals(1, r.samples.size)
        assertEquals(50.0, r.samples[0].cpuTemp!!, 0.0)
        assertEquals(0, parseRecording("").samples.size)
        assertEquals(1, parseRecording("S 1\nN\nA x\nH 5ms= y\nP 0 1\nC cpu0\nT 1:x\nB\nGU\nTS\nEND").samples.size)
    }

    @Test fun privateNumbersAreHidden() {
        assertEquals("a [disembunyikan] b [disembunyikan] c", redact("a 02:00:5e:10:00:ff b 356938035643809 c"))
        assertEquals("1000 5000000 23:59:59", redact("1000 5000000 23:59:59"))
    }

    /** Runs the real recorder in mksh, Android's shell, on a made-up /sys, /proc and dumpsys. */
    @Test fun recorderEndToEnd() {
        assumeTrue("mksh is not installed", File("/usr/bin/mksh").exists())
        val dir = Files.createTempDirectory("bridge").toFile()
        fun put(path: String, text: String) = File(dir, path).run { parentFile!!.mkdirs(); writeText(text); setExecutable(true) }
        put("sys/fs/cgroup/cgroup.procs", "")
        put("sys/class/thermal/thermal_zone0/type", "soc_max\n")
        put("sys/class/thermal/thermal_zone0/temp", "81500\n")
        put("sys/class/thermal/thermal_zone12/type", "mtk skin\n")
        put("sys/class/thermal/thermal_zone12/temp", "42000\n")
        put("sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq", "1000000\n")
        put("sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "1700000\n")
        put("sys/devices/system/cpu/cpufreq/policy0/cpuinfo_max_freq", "3400000\n")
        put("sys/kernel/ged/hal/gpu_utilization", "93 5 7\n")
        put("sys/class/power_supply/battery/temp", "391\n")
        put("sys/class/power_supply/battery/status", "Not charging\n")
        put("proc/stat", "cpu  1 1 1 1 1 1 1 1 0 0\ncpu0 100 0 100 700 100 0 0 0 0 0\nintr 5\n")
        put("proc/meminfo", "MemAvailable:   4000000 kB\n")
        put("bin/pidof", "#!/bin/sh\nexit 0\n")
        put(
            "bin/dumpsys",
            "#!/bin/sh\n" + """
            echo "${'$'}*" >> $dir/calls
            case "${'$'}*" in
            *-dump*) cat <<'D'
            layerName = StatusBar#77
            totalFrames = 9999
            averageFPS = 120.000
            presentToPresent histogram is as below:
            8ms=9998 9ms=1
            layerName = SurfaceView[com.game/com.game.Main]@0(BLAST)#132833
            packageName = com.game
            totalFrames = 60
            droppedFrames = 0
            presentToPresent histogram is as below:
            0ms=0 16ms=57
            33ms=3 34ms=0
            latchToPresent histogram is as below:
            5ms=60
            averageFPS = 57.100
            layerName = com.game/com.game.Main#5
            totalFrames = 2
            averageFPS = 1.0
            D
            ;;
            thermalservice) echo "Thermal Status: 1" ;;
            esac
            """.trimIndent() + "\n",
        )
        val log = File(dir, "record.log").apply { writeText("") }
        val run = File(dir, "record.log.run").apply { writeText("1") }
        val process = ProcessBuilder("mksh", File("src/main/assets/record.sh").path, log.path, "com.game", "60", "1")
            .apply { environment()["SYS"] = dir.path; environment()["PATH"] = "$dir/bin:/usr/bin:/bin" }
            .redirectErrorStream(true).start()
        Thread.sleep(3_500)
        run.delete()
        assertTrue("The recorder did not stop", process.waitFor(5, TimeUnit.SECONDS))

        val r = parseRecording(log.readText())
        assertTrue(r.finished)
        assertEquals("com.game", r.game)
        assertTrue(r.samples.size >= 2)
        val s = r.samples[1]
        assertEquals(60, s.frames)
        assertEquals(57.1, s.fps, 0.0)
        assertEquals(mapOf(16 to 57, 33 to 3), s.histogram)
        assertEquals(0.5, s.cpuCap!!, 0.0)
        assertEquals(93, s.gpuLoad)
        assertEquals(81.5, s.cpuTemp!!, 0.0)
        assertEquals(42.0, s.skinTemp!!, 0.0)
        assertEquals(39.1, s.batteryTemp!!, 0.001)
        assertFalse(s.charging)
        assertEquals(1, s.thermalStatus)
        assertEquals("SurfaceFlinger --timestats -disable", File(dir, "calls").readLines().last())
        dir.deleteRecursively()
    }
}
