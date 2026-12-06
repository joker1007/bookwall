package net.joker1007.bookwall.data.reader

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TapActionTest {

    private val singleSlots = buildSpreads(pageCount = 10, spreadEnabled = false, offset = 0)
    private val spreadSlots = buildSpreads(pageCount = 10, spreadEnabled = true, offset = 0)

    @Test
    fun `default config maps zones to previous, menu, next`() {
        val config = TapZoneConfig()
        assertEquals(TapAction.PREVIOUS, config.actionFor(TapZone.LEFT))
        assertEquals(TapAction.TOGGLE_MENU, config.actionFor(TapZone.CENTER))
        assertEquals(TapAction.NEXT, config.actionFor(TapZone.RIGHT))
    }

    @Test
    fun `with replaces a single zone and center stays menu`() {
        val config = TapZoneConfig().with(TapZone.LEFT, TapAction.NEXT_CONTINUOUS)
        assertEquals(TapAction.NEXT_CONTINUOUS, config.left)
        assertEquals(TapAction.TOGGLE_MENU, config.actionFor(TapZone.CENTER))
    }

    @Test
    fun `center is not customizable`() {
        val config = TapZoneConfig().with(TapZone.CENTER, TapAction.NEXT)
        assertEquals(TapAction.TOGGLE_MENU, config.actionFor(TapZone.CENTER))
    }

    @Test
    fun `rtl flip swaps left and right but keeps center`() {
        assertEquals(TapZone.RIGHT, TapZone.LEFT.flippedForRtl())
        assertEquals(TapZone.LEFT, TapZone.RIGHT.flippedForRtl())
        assertEquals(TapZone.CENTER, TapZone.CENTER.flippedForRtl())
    }

    @Test
    fun `next advances by one slot in spread mode`() {
        // current page 0 -> slot 0 [0,1]; NEXT -> slot 1 [2,3] first page = 2
        assertEquals(2, tapTargetPage(TapAction.NEXT, spreadSlots, currentPage = 0))
    }

    @Test
    fun `next single advances by one page even in spread mode`() {
        assertEquals(1, tapTargetPage(TapAction.NEXT_SINGLE, spreadSlots, currentPage = 0))
    }

    @Test
    fun `continuous jumps by the step`() {
        assertEquals(5, tapTargetPage(TapAction.NEXT_CONTINUOUS, singleSlots, currentPage = 0, continuousStep = 5))
        assertEquals(-3, tapTargetPage(TapAction.PREVIOUS_CONTINUOUS, singleSlots, currentPage = 2, continuousStep = 5))
    }

    @Test
    fun `menu and none do not move pages`() {
        assertNull(tapTargetPage(TapAction.TOGGLE_MENU, singleSlots, currentPage = 3))
        assertNull(tapTargetPage(TapAction.NONE, singleSlots, currentPage = 3))
    }

    // Page 1 is portrait: slots are 0a 0b 1 2a 2b.
    private val halfSlots = buildHalfSlots(pageCount = 3, wholePages = setOf(1))

    @Test
    fun `half mode steps one slot at a time`() {
        assertEquals(1, halfTapTargetSlot(TapAction.NEXT, currentSlot = 0, slots = halfSlots))
        assertEquals(2, halfTapTargetSlot(TapAction.NEXT, currentSlot = 1, slots = halfSlots))
        assertEquals(3, halfTapTargetSlot(TapAction.NEXT, currentSlot = 2, slots = halfSlots))
        assertEquals(2, halfTapTargetSlot(TapAction.PREVIOUS, currentSlot = 3, slots = halfSlots))
    }

    @Test
    fun `half mode single and continuous actions land on a page's first slot`() {
        assertEquals(2, halfTapTargetSlot(TapAction.NEXT_SINGLE, currentSlot = 1, slots = halfSlots))
        assertEquals(3, halfTapTargetSlot(TapAction.NEXT_SINGLE, currentSlot = 2, slots = halfSlots))
        assertEquals(2, halfTapTargetSlot(TapAction.PREVIOUS_SINGLE, currentSlot = 4, slots = halfSlots))
        assertEquals(3, halfTapTargetSlot(TapAction.NEXT_CONTINUOUS, currentSlot = 1, slots = halfSlots, continuousStep = 2))
    }

    @Test
    fun `half mode clamps to the first and last slot`() {
        assertEquals(0, halfTapTargetSlot(TapAction.PREVIOUS, currentSlot = 0, slots = halfSlots))
        assertEquals(0, halfTapTargetSlot(TapAction.PREVIOUS_SINGLE, currentSlot = 1, slots = halfSlots))
        assertEquals(4, halfTapTargetSlot(TapAction.NEXT, currentSlot = 4, slots = halfSlots))
        assertEquals(4, halfTapTargetSlot(TapAction.NEXT_CONTINUOUS, currentSlot = 2, slots = halfSlots))
        assertNull(halfTapTargetSlot(TapAction.TOGGLE_MENU, currentSlot = 2, slots = halfSlots))
    }
}
