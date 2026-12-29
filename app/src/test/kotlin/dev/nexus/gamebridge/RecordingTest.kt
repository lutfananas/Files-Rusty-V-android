package dev.nexus.gamebridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RecordingTest {
    private fun sample(i: Int, ms: Int = 16, fps: Double = 60.0, cap: Double = 1.0, gpu: Double? = 50.0, thread: Double? = 50.0, slow: Int = 0) =
        Sample(i * 5, 300, fps, mapOf(ms to 300 - slow, ms * 3 to slow), cpuCap = cap, gpuLoad = gpu, threadLoad = thread)

    private fun session(samples: List<Sample>) = Recording("com.game", 5, true, samples)
    private fun session(sample: (Int) -> Sample) = session(List(60, sample))

    @Test fun causes() {
        assertEquals(Cause.NO_FRAMES, judge(session(emptyList())).cause)
        assertEquals(Cause.TOO_SHORT, judge(session(List(10) { sample(it) })).cause)
        assertEquals(Cause.FRAME_CAP, judge(session { sample(it) }).cause)
        assertEquals(60, judge(session { sample(it) }).cap)
        assertEquals(Cause.HEAT, judge(session { if (it < 30) sample(it) else sample(it, 25, 40.0, 0.7) }).cause)
        assertEquals(Cause.GPU, judge(session { sample(it, 19, 52.0, gpu = 98.0) }).cause)
        assertEquals(Cause.GPU_LIMITED, judge(session { sample(it, 19, 52.0, gpu = 98.0).copy(gpuCap = 0.5) }).cause)
        assertEquals(Cause.MEMORY, judge(session { sample(it, 19, 52.0, gpu = 98.0).copy(stall = 12.0) }).cause)
        assertEquals(Cause.CPU, judge(session { sample(it, 19, 52.0, thread = 97.0) }).cause)
        assertEquals(Cause.UNCLEAR, judge(session { sample(it, 19, 52.0, gpu = null, thread = null) }).cause)
    }

    @Test fun lowFpsAndStutter() {
        val v = judge(session { sample(it, slow = 15) })
        assertEquals(1000.0 / 48, v.lowFps!!, 0.01)
        assertEquals(5.0, v.slowFrames!!, 0.01)
    }

    /** The same line as in rust/tests/record.rs. */
    @Test fun readsWhatTheRecorderWrites() {
        val r = parseRecording(
            "bridge game=com.game step=1 via=dumpsys\n" +
                "t=1 n=60 fps=57.10 ms=16:57,33:3 hz=120 wish=60 cap=0.500 gpu=93 gpu_mhz=754 gpu_cap=0.500 gpu_by=PEAK_POWER free_mb=1715 cpu_c=81.5 skin_c=42.0 bat_c=39.1 watt=6.00 hot=1\n" +
                "t=2 n=0 fps=0.00 stall=9.9 plugged=1 thread=90 name=Unity Main t=9\nend\n",
        )
        assertEquals("com.game", r.game)
        assertTrue(r.finished)
        assertEquals(
            listOf(
                Sample(1, 60, 57.1, mapOf(16 to 57, 33 to 3), 120, 60.0, 0.5, 93.0, 0.5, "PEAK_POWER", 1715.0, null, 81.5, null, 42.0, 39.1, 6.0, false, 1),
                Sample(2, stall = 9.9, pluggedIn = true, thread = "Unity Main t=9", threadLoad = 90.0),
            ),
            r.samples,
        )
    }

    @Test fun halfWrittenLogIsNotAProblem() {
        val r = parseRecording("bridge game=a.b step=2 via=binder\nt=2 n=10 fps=60\nt=4 n=1")
        assertFalse(r.finished)
        assertEquals(1, r.samples.size)
        assertEquals(0, parseRecording("").samples.size)
        assertEquals(Sample(1), parseRecording("t=1 n= fps=x ms=5,:,a:b cap=\n").samples.single())
    }

    /** The shape of a real session: loading, then a steady 62.5, which is 60 in whole milliseconds. */
    @Test fun loadingDoesNotHideTheFrameCap() {
        val r = session { i -> Sample(i * 5, 118, if (i < 12) 30.0 else 62.5, hz = 120, wish = 60.0) }
        val v = judge(r)
        assertEquals(Cause.FRAME_CAP, v.cause)
        assertEquals(60, v.cap)
        val text = describe(r)
        assertTrue(text, "game sendiri yang meminta 60 FPS" in text)
        assertFalse("Nothing was measured, so nothing may be claimed", "tersendat" in text || "terendah" in text)
    }

    @Test fun privateNumbersAreHidden() {
        assertEquals("a [disembunyikan] b [disembunyikan] c", redact("a 02:00:5e:10:00:ff b 356938035643809 c"))
        assertEquals("1000 5000000 23:59:59", redact("1000 5000000 23:59:59"))
    }
}
