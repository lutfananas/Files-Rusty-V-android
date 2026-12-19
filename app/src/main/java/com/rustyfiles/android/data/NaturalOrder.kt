package com.rustyfiles.android.data

/**
 * Names compared the way people read them, as rustyfiles' list does: "file2" before "file10", letter case ignored.
 */
object NaturalOrder : Comparator<String> {
    override fun compare(a: String, b: String): Int {
        var i = 0
        var j = 0
        while (i < a.length && j < b.length) {
            val ca = a[i]
            val cb = b[j]
            if (ca.isDigit() && cb.isDigit()) {
                val si = i
                val sj = j
                while (i < a.length && a[i] == '0') i++
                while (j < b.length && b[j] == '0') j++
                val ni = i
                val nj = j
                while (i < a.length && a[i].isDigit()) i++
                while (j < b.length && b[j].isDigit()) j++
                val la = i - ni
                val lb = j - nj
                if (la != lb) return la - lb
                for (k in 0 until la) {
                    val d = a[ni + k] - b[nj + k]
                    if (d != 0) return d
                }
                // equal numbers: fewer leading zeros first
                val za = ni - si
                val zb = nj - sj
                if (za != zb) return za - zb
            } else {
                val la = ca.lowercaseChar()
                val lb = cb.lowercaseChar()
                if (la != lb) return la.compareTo(lb)
                i++
                j++
            }
        }
        val rest = (a.length - i) - (b.length - j)
        return if (rest != 0) rest else a.compareTo(b)
    }
}

fun List<FileItem>.sortedBy(order: SortOrder): List<FileItem> {
    val byName = compareBy<FileItem, String>(NaturalOrder) { it.name }
    val base: Comparator<FileItem> = when (order.by) {
        SortBy.Name -> byName
        SortBy.Date -> compareBy<FileItem> { it.modified }.then(byName)
        SortBy.Size -> compareBy<FileItem> { it.size }.then(byName)
        SortBy.Kind -> compareBy<FileItem> { it.extension }.then(byName)
    }
    val directed = if (order.descending) base.reversed() else base
    val cmp = if (order.foldersFirst) compareBy<FileItem> { !it.isDir }.then(directed) else directed
    return sortedWith(cmp)
}
