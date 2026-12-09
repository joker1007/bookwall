package net.joker1007.bookwall.ui.fastscroll

import kotlin.math.ceil
import kotlin.math.roundToInt

data class FastScrollTarget(val index: Int, val offsetPx: Int)

/**
 * Where a lazy list or grid is scrolled to, estimated from the visible rows:
 * every row is assumed to be [rowExtentPx] tall (its height plus spacing).
 */
data class FastScrollSnapshot(
    val firstRow: Int,
    /** How far the first visible row is scrolled past the top of the viewport. */
    val firstRowScrolledPx: Int,
    val rowExtentPx: Float,
    val totalRows: Int,
    val viewportPx: Int,
    /** Content padding minus the spacing that the last row does not have. */
    val extraContentPx: Int = 0,
    val itemsPerRow: Int = 1,
) {
    val maxScrollPx: Float get() = totalRows * rowExtentPx + extraContentPx - viewportPx

    val canScroll: Boolean get() = rowExtentPx > 0f && maxScrollPx >= 1f

    val fraction: Float
        get() = if (canScroll) {
            ((firstRow * rowExtentPx + firstRowScrolledPx) / maxScrollPx).coerceIn(0f, 1f)
        } else {
            0f
        }

    fun target(fraction: Float): FastScrollTarget {
        if (!canScroll) return FastScrollTarget(0, 0)
        val px = fraction.coerceIn(0f, 1f) * maxScrollPx
        val row = (px / rowExtentPx).toInt().coerceIn(0, totalRows - 1)
        return FastScrollTarget(row * itemsPerRow, (px - row * rowExtentPx).roundToInt())
    }

    companion object {
        fun rowsFor(itemCount: Int, itemsPerRow: Int): Int =
            ceil(itemCount / itemsPerRow.coerceAtLeast(1).toDouble()).toInt()
    }
}
