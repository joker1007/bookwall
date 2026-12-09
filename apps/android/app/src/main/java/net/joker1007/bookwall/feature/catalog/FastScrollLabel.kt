package net.joker1007.bookwall.feature.catalog

import net.joker1007.bookwall.data.opds.OpdsEntry
import java.time.OffsetDateTime

/** What the fast scroller shows for [book]: the part of it the list is sorted by. */
internal fun fastScrollLabel(book: OpdsEntry.Book, sort: BookSort): String? = when (sort) {
    BookSort.TITLE -> initialOf(book.title)
    BookSort.AUTHOR -> book.authors.firstOrNull()?.let(::initialOf)
    BookSort.ADDED -> book.added
        ?.let { runCatching { OffsetDateTime.parse(it) }.getOrNull() }
        ?.let { "%d/%02d".format(it.year, it.monthValue) }
}

internal fun initialOf(text: String): String? {
    val trimmed = text.trim()
    if (trimmed.isEmpty()) return null
    return String(Character.toChars(trimmed.codePointAt(0))).uppercase()
}
