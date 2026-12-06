package net.joker1007.bookwall.data.reader

/** Default page jump for the "continuous" tap actions. */
const val CONTINUOUS_PAGE_STEP = 5

/** Action performed when a tap zone is tapped. */
enum class TapAction {
    NONE,
    TOGGLE_MENU,
    PREVIOUS,
    NEXT,

    /** Step exactly one page, even in spread mode (offset realignment). */
    PREVIOUS_SINGLE,
    NEXT_SINGLE,

    /** Jump several pages at once. */
    PREVIOUS_CONTINUOUS,
    NEXT_CONTINUOUS,
}

/** True for actions that advance the page (used to detect a tap past the last page). */
fun TapAction.isForward(): Boolean = when (this) {
    TapAction.NEXT, TapAction.NEXT_SINGLE, TapAction.NEXT_CONTINUOUS -> true
    else -> false
}

/** Horizontal screen regions that receive taps. */
enum class TapZone { LEFT, CENTER, RIGHT }

/**
 * Maps the left/right tap zones to reading actions. The center zone is fixed to
 * toggling the menu and is not customizable. Callers flip left/right via
 * [flippedForRtl] when reading right-to-left.
 */
data class TapZoneConfig(
    val left: TapAction = TapAction.PREVIOUS,
    val right: TapAction = TapAction.NEXT,
) {
    fun actionFor(zone: TapZone): TapAction = when (zone) {
        TapZone.LEFT -> left
        TapZone.RIGHT -> right
        TapZone.CENTER -> TapAction.TOGGLE_MENU
    }

    fun with(zone: TapZone, action: TapAction): TapZoneConfig = when (zone) {
        TapZone.LEFT -> copy(left = action)
        TapZone.RIGHT -> copy(right = action)
        TapZone.CENTER -> this
    }
}

/** Swaps left/right so a right-to-left reader advances on the physical left. */
fun TapZone.flippedForRtl(): TapZone = when (this) {
    TapZone.LEFT -> TapZone.RIGHT
    TapZone.RIGHT -> TapZone.LEFT
    TapZone.CENTER -> TapZone.CENTER
}

/**
 * Resolves the page a tap [action] should move to, given the current slots and
 * page. Returns null when the action does not move pages (menu toggle / none).
 * Callers clamp the result via the reader's goToPage.
 */
fun tapTargetPage(
    action: TapAction,
    slots: List<List<Int>>,
    currentPage: Int,
    continuousStep: Int = CONTINUOUS_PAGE_STEP,
): Int? {
    val currentSlot = slotIndexForPage(slots, currentPage)
    return when (action) {
        TapAction.NEXT -> slots.getOrNull(currentSlot + 1)?.firstOrNull() ?: currentPage
        TapAction.PREVIOUS -> slots.getOrNull(currentSlot - 1)?.firstOrNull() ?: currentPage
        TapAction.NEXT_SINGLE -> currentPage + 1
        TapAction.PREVIOUS_SINGLE -> currentPage - 1
        TapAction.NEXT_CONTINUOUS -> currentPage + continuousStep
        TapAction.PREVIOUS_CONTINUOUS -> currentPage - continuousStep
        TapAction.TOGGLE_MENU, TapAction.NONE -> null
    }
}

/**
 * The slot a tap [action] moves to among [slots] (see [buildHalfSlots]). Plain
 * next/previous step one slot; the "single" and "continuous" actions step whole
 * pages and land on the page's first slot. Returns null when the action does
 * not move pages.
 */
fun halfTapTargetSlot(
    action: TapAction,
    currentSlot: Int,
    slots: List<HalfSlot>,
    continuousStep: Int = CONTINUOUS_PAGE_STEP,
): Int? {
    val page = slots.getOrNull(currentSlot)?.page ?: return null
    fun firstSlotOf(target: Int): Int =
        slots.indexOfFirst { it.page >= target.coerceAtLeast(0) }.let { if (it < 0) slots.lastIndex else it }
    val target = when (action) {
        TapAction.NEXT -> currentSlot + 1
        TapAction.PREVIOUS -> currentSlot - 1
        TapAction.NEXT_SINGLE -> firstSlotOf(page + 1)
        TapAction.PREVIOUS_SINGLE -> firstSlotOf(page - 1)
        TapAction.NEXT_CONTINUOUS -> firstSlotOf(page + continuousStep)
        TapAction.PREVIOUS_CONTINUOUS -> firstSlotOf(page - continuousStep)
        TapAction.TOGGLE_MENU, TapAction.NONE -> return null
    }
    return target.coerceIn(0, slots.lastIndex)
}
