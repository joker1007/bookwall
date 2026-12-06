package net.joker1007.bookwall.data.reader

/**
 * Groups page indices into reader slots. Single mode yields one page per slot;
 * spread mode pairs two pages per slot. [offset] == 1 makes the first page a
 * lone slot, shifting pairing by one to realign mismatched spreads. Pages in
 * [widePages] (landscape images, usually a spread scanned as one page) are
 * never paired.
 */
fun buildSpreads(
    pageCount: Int,
    spreadEnabled: Boolean,
    offset: Int,
    widePages: Set<Int> = emptySet(),
): List<List<Int>> {
    if (pageCount <= 0) return emptyList()
    if (!spreadEnabled) return (0 until pageCount).map { listOf(it) }

    val slots = mutableListOf<List<Int>>()
    var i = 0
    if (offset % 2 == 1) {
        slots += listOf(0)
        i = 1
    }
    while (i < pageCount) {
        val next = i + 1
        if (next < pageCount && i !in widePages && next !in widePages) {
            slots += listOf(i, next)
            i += 2
        } else {
            slots += listOf(i)
            i += 1
        }
    }
    return slots
}

/** Index of the slot that contains [page], or 0 if not found. */
fun slotIndexForPage(slots: List<List<Int>>, page: Int): Int =
    slots.indexOfFirst { page in it }.coerceAtLeast(0)

enum class HalfPart { WHOLE, FIRST, SECOND }

data class HalfSlot(val page: Int, val part: HalfPart)

/**
 * Slots for [FitMode.HALF]: a page takes two consecutive slots, the half read
 * first and then the other one. [wholePages] (those found to be portrait) take
 * a single slot instead.
 */
fun buildHalfSlots(pageCount: Int, wholePages: Set<Int> = emptySet()): List<HalfSlot> =
    (0 until pageCount.coerceAtLeast(0)).flatMap { page ->
        if (page in wholePages) {
            listOf(HalfSlot(page, HalfPart.WHOLE))
        } else {
            listOf(HalfSlot(page, HalfPart.FIRST), HalfSlot(page, HalfPart.SECOND))
        }
    }
