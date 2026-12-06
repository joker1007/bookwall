package net.joker1007.bookwall.data.reader

import org.junit.Assert.assertEquals
import org.junit.Test

class FitModeTest {
    @Test
    fun `spreads always show whole pages`() {
        FitMode.entries.forEach { assertEquals(FitMode.WIDTH, it.effective(spreadEnabled = true)) }
    }

    @Test
    fun `single pages keep the chosen mode`() {
        FitMode.entries.forEach { assertEquals(it, it.effective(spreadEnabled = false)) }
    }

    @Test
    fun `fromStorage falls back to WIDTH for unknown values`() {
        assertEquals(FitMode.HALF, FitMode.fromStorage("HALF"))
        assertEquals(FitMode.WIDTH, FitMode.fromStorage(null))
        assertEquals(FitMode.WIDTH, FitMode.fromStorage("bogus"))
    }
}
