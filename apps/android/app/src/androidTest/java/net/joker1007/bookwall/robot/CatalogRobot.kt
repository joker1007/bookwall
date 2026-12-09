package net.joker1007.bookwall.robot

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import net.joker1007.bookwall.feature.catalog.CatalogTags
import net.joker1007.bookwall.ui.fastscroll.FastScrollTags

/** Robot driving the OPDS catalog browse screen. */
class CatalogRobot(composeRule: ComposeTestRule) : ComposeRobot(composeRule) {

    fun assertDisplayed() = apply {
        composeRule.onNodeWithTag(CatalogTags.ROOT).assertIsDisplayed()
    }

    fun toggleViewMode() = apply {
        composeRule.onNodeWithTag(CatalogTags.VIEW_MODE_TOGGLE).performClick()
    }

    fun openSortMenu() = apply {
        composeRule.onNodeWithTag(CatalogTags.SORT_BUTTON).performClick()
    }

    fun openFilter() = apply {
        composeRule.onNodeWithTag(CatalogTags.FILTER_TOGGLE).performClick()
    }

    fun typeFilter(query: String) = apply {
        composeRule.onNodeWithTag(CatalogTags.FILTER_FIELD).performTextInput(query)
    }

    // Match the clickable entry cell, not the filter field that may echo the query text.
    fun assertEntryShown(title: String) = apply {
        composeRule.onNode(hasText(title) and hasClickAction()).assertIsDisplayed()
    }

    fun assertEntryAbsent(title: String) = apply {
        composeRule.onAllNodes(hasText(title) and hasClickAction()).assertCountEquals(0)
    }

    fun openFacetSheet() = apply {
        composeRule.onNodeWithTag(CatalogTags.FACET_TOGGLE).performClick()
    }

    fun selectFacet(title: String) = apply {
        composeRule.onNode(hasText(title) and hasAnyAncestor(hasTestTag(CatalogTags.FACET_SHEET))).performClick()
    }

    fun openDownloads() = apply {
        composeRule.onNodeWithTag(CatalogTags.OVERFLOW_BUTTON).performClick()
        composeRule.onNodeWithTag(CatalogTags.DOWNLOADS_MENU_ITEM).performClick()
    }

    fun longPressBook(title: String) = apply {
        composeRule.onNodeWithText(title).performTouchInput { longClick() }
    }

    fun tapBook(title: String) = apply {
        composeRule.onNodeWithText(title).performClick()
    }

    fun selectAll() = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECT_ALL_BUTTON).performClick()
    }

    fun assertSelectionCount(count: Int) = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECTION_COUNT).assertTextEquals("$count 件選択")
    }

    fun assertNotSelecting() = apply {
        composeRule.onAllNodesWithTag(CatalogTags.SELECTION_COUNT).assertCountEquals(0)
    }

    fun assertBookSelected(title: String, selected: Boolean) = apply {
        composeRule.onNodeWithText(title).run { if (selected) assertIsOn() else assertIsOff() }
    }

    fun assertBookwallActionsShown(shown: Boolean) = apply {
        val count = if (shown) 1 else 0
        composeRule.onAllNodesWithTag(CatalogTags.SELECTION_FAVORITE).assertCountEquals(count)
        composeRule.onAllNodesWithTag(CatalogTags.SELECTION_COLLECT).assertCountEquals(count)
        composeRule.onNodeWithTag(CatalogTags.SELECTION_DOWNLOAD).assertIsDisplayed()
        composeRule.onNodeWithTag(CatalogTags.SELECTION_REMOVE_CACHE).assertIsDisplayed()
    }

    fun downloadSelected() = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECTION_DOWNLOAD).performClick()
    }

    fun favoriteSelected() = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECTION_FAVORITE).performClick()
    }

    fun openCollectionPicker() = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECTION_COLLECT).performClick()
    }

    fun removeSelectedCache() = apply {
        composeRule.onNodeWithTag(CatalogTags.SELECTION_REMOVE_CACHE).performClick()
        composeRule.onNodeWithTag(CatalogTags.SELECTION_REMOVE_CACHE_CONFIRM).performClick()
    }

    fun scrollListDown() = apply {
        composeRule.onNodeWithTag(CatalogTags.LIST).performTouchInput { swipeUp() }
    }

    fun assertFastScrollThumbAbsent() = apply {
        composeRule.onAllNodesWithTag(FastScrollTags.THUMB).assertCountEquals(0)
    }

    /** Grabs the thumb and moves it by [fraction] of the list height, keeping the finger down. */
    fun holdFastScrollThumb(fraction: Float) = apply {
        val listHeight = composeRule.onNodeWithTag(CatalogTags.LIST).fetchSemanticsNode().size.height
        composeRule.onNodeWithTag(FastScrollTags.THUMB).performTouchInput {
            down(center)
            repeat(DRAG_STEPS) { moveBy(Offset(0f, listHeight * fraction / DRAG_STEPS)) }
        }
        composeRule.waitForIdle()
    }

    fun releaseFastScrollThumb() = apply {
        composeRule.onNodeWithTag(FastScrollTags.THUMB).performTouchInput { up() }
    }

    fun assertFastScrollLabel(text: String) = apply {
        composeRule.onNodeWithTag(FastScrollTags.LABEL).assertTextEquals(text)
    }

    fun clearFacets() = apply {
        composeRule.onNodeWithTag(CatalogTags.FACET_CLEAR).performClick()
    }
}

private const val DRAG_STEPS = 10

fun ComposeTestRule.onCatalogScreen(block: CatalogRobot.() -> Unit): CatalogRobot =
    CatalogRobot(this).apply(block)
