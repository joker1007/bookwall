package net.joker1007.bookwall.robot

import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import net.joker1007.bookwall.feature.downloads.DownloadsTags

/** Robot driving the downloaded books screen. */
class DownloadsRobot(composeRule: ComposeTestRule) : ComposeRobot(composeRule) {

    fun assertDisplayed() = apply {
        composeRule.onNodeWithTag(DownloadsTags.ROOT).assertIsDisplayed()
    }

    fun assertBooksFromServer(serverName: String, count: Int) = apply {
        composeRule.onAllNodesWithText(serverName).assertCountEquals(count)
    }

    fun longPressBook(title: String) = apply {
        composeRule.onNodeWithText(title).performTouchInput { longClick() }
    }

    fun tapBook(title: String) = apply {
        composeRule.onNodeWithText(title).performClick()
    }

    fun startSelection() = apply {
        composeRule.onNodeWithTag(DownloadsTags.SELECT_BUTTON).performClick()
    }

    fun selectAll() = apply {
        composeRule.onNodeWithTag(DownloadsTags.SELECT_ALL_BUTTON).performClick()
    }

    fun assertSelectionCount(count: Int) = apply {
        composeRule.onNodeWithTag(DownloadsTags.SELECTION_COUNT).assertTextEquals("$count 件選択")
    }

    fun assertBookSelected(title: String, selected: Boolean) = apply {
        composeRule.onNodeWithText(title).run { if (selected) assertIsOn() else assertIsOff() }
    }

    fun deleteSelected() = apply {
        composeRule.onNodeWithTag(DownloadsTags.DELETE_SELECTED_BUTTON).performClick()
        composeRule.onNodeWithTag(DownloadsTags.DELETE_CONFIRM).performClick()
    }
}

fun ComposeTestRule.onDownloadsScreen(block: DownloadsRobot.() -> Unit): DownloadsRobot =
    DownloadsRobot(this).apply(block)
