package net.joker1007.bookwall.data.reader

enum class ReadingDirection { LTR, RTL }

/** Per-book reader state: reading position and book-scoped settings. */
data class ReaderState(
    val currentPage: Int = 0,
    val direction: ReadingDirection = ReadingDirection.RTL,
    val spreadMode: SpreadMode = SpreadMode.OFF,
    val fitMode: FitMode = FitMode.WIDTH,
    /** In a spread, show landscape pages alone instead of pairing them. */
    val wideSingle: Boolean = false,
)
