package com.rustyfiles.android.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class NaturalOrderTest {
    @Test
    fun numbersCompareByValue() {
        val names = listOf("file10.txt", "file2.txt", "File1.txt", "file02.txt", "a", "B", "file2.txt")
        assertEquals(listOf("a", "B", "File1.txt", "file2.txt", "file2.txt", "file02.txt", "file10.txt"), names.sortedWith(NaturalOrder))
    }

    @Test
    fun hugeNumbersDoNotOverflow() {
        assertTrue(NaturalOrder.compare("x99999999999999999999", "x100000000000000000000") < 0)
    }

    @Test
    fun sortOrderKeepsFoldersFirstAndFlips() {
        val items = listOf(
            FileItem("b.txt", "/b.txt", false, 5, 3),
            FileItem("z", "/z", true, 0, 1),
            FileItem("a.txt", "/a.txt", false, 50, 2),
        )
        assertEquals(listOf("z", "a.txt", "b.txt"), items.sortedBy(SortOrder()).map { it.name })
        assertEquals(listOf("z", "a.txt", "b.txt"), items.sortedBy(SortOrder(SortBy.Size, descending = true)).map { it.name })
        assertEquals(listOf("z", "b.txt", "a.txt"), items.sortedBy(SortOrder(SortBy.Name, descending = true, foldersFirst = false)).map { it.name })
    }
}

class ArchiveTreeTest {
    private fun e(p: String, dir: Boolean = false, size: Long = 1) = FileItem(p.trimEnd('/').substringAfterLast('/'), p, dir, size, if (dir) 5 else 7)

    @Test
    fun makesUpFoldersThatOnlyAppearInPaths() {
        val t = ArchiveTree("/x.zip", null, listOf(e("docs/a/b.txt", size = 3), e("top.txt", size = 4)), false)
        assertEquals(listOf("docs", "top.txt"), t.list("").map { it.name }.sorted())
        val docs = t.list("").first { it.name == "docs" }
        assertTrue(docs.isDir)
        assertEquals(1, docs.childCount)
        assertEquals(listOf("docs/a/b.txt"), t.list("docs/a").map { it.path })
        assertEquals(2, t.fileCount)
        assertEquals(7L, t.totalSize)
    }

    @Test
    fun realFolderEntryWinsAndSlashesAreNormalised() {
        val t = ArchiveTree("/x.zip", null, listOf(e("dir/f.txt"), e("dir/", dir = true), e("win\\path.txt")), false)
        val dir = t.list("").first { it.name == "dir" }
        assertEquals(5L, dir.modified)
        assertTrue(t.list("").any { it.name == "win" && it.isDir })
        assertEquals(listOf("win/path.txt"), t.list("win").map { it.path })
    }

    @Test
    fun emptyAndRootOnlyEntriesAreIgnored() {
        val t = ArchiveTree("/x.zip", null, listOf(e("/", dir = true), e("")), false)
        assertEquals(0, t.list("").size)
    }
}

class FileRepositoryTest {
    @Test
    fun freeNameNeverReplaces() {
        val dir = Files.createTempDirectory("rf").toFile()
        File(dir, "a.txt").writeText("1")
        File(dir, "a (2).txt").writeText("2")
        assertEquals("a (3).txt", FileRepository.freeName(dir, "a.txt").name)
        assertEquals("b.txt", FileRepository.freeName(dir, "b.txt").name)
        File(dir, "folder.v2").mkdirs()
        assertEquals("folder.v2 (2)", FileRepository.freeName(dir, "folder.v2").name)
        dir.deleteRecursively()
    }

    @Test
    fun kindsByExtension() {
        assertEquals(FileKind.Archive, FileKind.of("x.tar.zst"))
        assertEquals(FileKind.Apk, FileKind.of("app.APK"))
        assertEquals(FileKind.Image, FileKind.of("IMG_1.HEIC"))
        assertEquals(FileKind.Other, FileKind.of("noext"))
    }

    @Test(expected = java.io.IOException::class)
    fun badNamesAreRefused() = FileRepository.validName("a/b")
}
