package net.joker1007.bookwall.ui.fastscroll

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FastScrollSnapshotTest {

    // 10 rows of 100px in a 400px viewport: 600px of scrolling.
    private fun snapshot(firstRow: Int = 0, scrolledPx: Int = 0, itemsPerRow: Int = 1) = FastScrollSnapshot(
        firstRow = firstRow,
        firstRowScrolledPx = scrolledPx,
        rowExtentPx = 100f,
        totalRows = 10,
        viewportPx = 400,
        itemsPerRow = itemsPerRow,
    )

    @Test
    fun `fraction runs from the top to the end of the content`() {
        assertEquals(0f, snapshot().fraction, 0.001f)
        assertEquals(0.5f, snapshot(firstRow = 3).fraction, 0.001f)
        assertEquals(0.25f, snapshot(firstRow = 1, scrolledPx = 50).fraction, 0.001f)
        assertEquals(1f, snapshot(firstRow = 6).fraction, 0.001f)
        assertEquals(1f, snapshot(firstRow = 6, scrolledPx = 30).fraction, 0.001f)
    }

    @Test
    fun `target is the row and offset a fraction points at`() {
        assertEquals(FastScrollTarget(0, 0), snapshot().target(0f))
        assertEquals(FastScrollTarget(3, 0), snapshot().target(0.5f))
        assertEquals(FastScrollTarget(1, 50), snapshot().target(0.25f))
        assertEquals(FastScrollTarget(6, 0), snapshot().target(1f))
        assertEquals(FastScrollTarget(6, 0), snapshot().target(1.5f))
    }

    @Test
    fun `target points at the first item of a grid row`() {
        assertEquals(FastScrollTarget(9, 0), snapshot(itemsPerRow = 3).target(0.5f))
    }

    @Test
    fun `content that fits the viewport cannot be scrolled`() {
        val fits = snapshot().copy(totalRows = 4)
        assertFalse(fits.canScroll)
        assertEquals(0f, fits.fraction, 0.001f)
        assertEquals(FastScrollTarget(0, 0), fits.target(0.7f))
        assertTrue(snapshot().canScroll)
    }

    @Test
    fun `padding adds to the scrollable range`() {
        val padded = snapshot().copy(extraContentPx = 200)
        assertEquals(800f, padded.maxScrollPx, 0.001f)
        assertEquals(0.5f, padded.copy(firstRow = 4).fraction, 0.001f)
    }

    @Test
    fun `rows round up for a partial last row`() {
        assertEquals(4, FastScrollSnapshot.rowsFor(itemCount = 10, itemsPerRow = 3))
        assertEquals(3, FastScrollSnapshot.rowsFor(itemCount = 9, itemsPerRow = 3))
        assertEquals(0, FastScrollSnapshot.rowsFor(itemCount = 0, itemsPerRow = 3))
    }
}
