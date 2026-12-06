package net.joker1007.bookwall.data.reader

/** How a single page is fitted to the screen. Spreads always show whole pages (WIDTH). */
enum class FitMode {
    /** The whole page is visible. */
    WIDTH,

    /** The page fills the height; the overflowing width is panned by swiping. */
    HEIGHT,

    /**
     * A landscape page is split down the middle and each half is shown as a page
     * of its own. Portrait pages are shown whole, as in [HEIGHT].
     */
    HALF,
    ;

    fun effective(spreadEnabled: Boolean): FitMode = if (spreadEnabled) WIDTH else this

    companion object {
        fun fromStorage(value: String?): FitMode =
            value?.let { v -> entries.firstOrNull { it.name == v } } ?: WIDTH
    }
}
