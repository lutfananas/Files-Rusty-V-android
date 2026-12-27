package dev.nexus.desktop

import dev.nexus.desktop.data.CpuTimes
import dev.nexus.desktop.data.RootShell
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The session logic, with an ordinary shell in place of `su`. */
class RootTest {
    private val shell = RootShell(listOf("sh"))

    @Test fun `results belong to their command`() = runBlocking {
        assertEquals("a\nb", shell.run("echo a; echo b").output)
        assertEquals(3, shell.run("exit 3").code)
        // `exit` ended only the subshell.
        assertEquals("still here", shell.run("echo still here").output)
        assertEquals("no newline", shell.run("printf 'no newline'").output)
        shell.close()
    }

    @Test fun `quoting keeps names in one piece`() = runBlocking {
        val hostile = "a'b; echo hacked \$(id) `id`"
        assertEquals(hostile, shell.run("printf %s ${RootShell.quote(hostile)}").output)
        shell.close()
    }

    @Test fun `a hanging command does not poison the next one`() = runBlocking {
        assertFalse(shell.run("sleep 5; echo late", timeoutMs = 200).ok)
        assertEquals("fresh", shell.run("echo fresh").output)
        shell.close()
    }

    @Test fun `missing su is an answer, not a crash`() = runBlocking {
        assertFalse(RootShell(listOf("/no/such/su")).available())
        assertFalse(RootShell(listOf("false")).available())
    }

    @Test fun `cpu load comes from two readings`() {
        val a = CpuTimes.parse("cpu  100 0 100 700 100 0 0 0 0 0")!!
        val b = CpuTimes.parse("cpu  150 0 150 750 150 0 0 0 0 0")!!
        assertEquals(0.5f, b.since(a)!!, 0.001f)
        assertNull(a.since(a))
        assertNull(CpuTimes.parse("cpu0 1 2 3 4 5"))
        assertNull(CpuTimes.parse(""))
        assertTrue(a.busy == 200L)
    }
}
