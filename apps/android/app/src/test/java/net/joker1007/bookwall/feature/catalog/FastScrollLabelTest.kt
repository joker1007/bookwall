package net.joker1007.bookwall.feature.catalog

import net.joker1007.bookwall.data.opds.OpdsEntry
import net.joker1007.bookwall.ui.fastscroll.initialOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FastScrollLabelTest {

    private val book = OpdsEntry.Book(
        id = "urn:1",
        title = " zebra",
        authors = listOf("夏目漱石", "Other"),
        added = "2026-03-09T10:00:00+09:00",
    )

    @Test
    fun `label follows the sort key`() {
        assertEquals("Z", fastScrollLabel(book, BookSort.TITLE))
        assertEquals("夏", fastScrollLabel(book, BookSort.AUTHOR))
        assertEquals("2026/03", fastScrollLabel(book, BookSort.ADDED))
    }

    @Test
    fun `no label when the sort key is missing`() {
        val bare = book.copy(authors = emptyList(), added = "not a date")
        assertNull(fastScrollLabel(bare, BookSort.AUTHOR))
        assertNull(fastScrollLabel(bare, BookSort.ADDED))
    }

    @Test
    fun `initial keeps a surrogate pair whole`() {
        assertEquals("𠮷", initialOf("𠮷野家"))
        assertNull(initialOf("  "))
    }
}
