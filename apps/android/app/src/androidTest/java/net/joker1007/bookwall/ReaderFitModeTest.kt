package net.joker1007.bookwall

import android.graphics.Bitmap
import androidx.test.espresso.Espresso
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.data.reader.FitMode
import net.joker1007.bookwall.data.reader.SpreadMode
import net.joker1007.bookwall.robot.ReaderRobot
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream

/**
 * Fit modes for landscape pages on a portrait screen: height fit pans the
 * overflowing width before a swipe turns the page, and half mode steps through
 * each landscape page as two halves while portrait pages stay whole. Spreads
 * fall back to showing whole pages.
 */
@RunWith(AndroidJUnit4::class)
class ReaderFitModeTest : OpdsE2eTest() {

    private var portraitFirstPage = false

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        request.path == "/opds/books/1/pages/0" && portraitFirstPage -> page(width = 200, height = 400)
        request.path!!.startsWith("/opds/books/1/pages/") -> page(width = 400, height = 200)
        else -> notFound()
    }

    @Test
    fun halfModeStepsThroughBothHalvesOfAPage() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)
        selectInSettings { selectFitMode(FitMode.HALF) }

        composeRule.onReaderScreen {
            // Right-to-left reading starts on the right half.
            assertHalfShown(page = 0, right = true)
            tapLeftZone()
            assertHalfShown(page = 0, right = false)
            tapLeftZone()
            assertHalfShown(page = 1, right = true)
        }
    }

    @Test
    fun halfModeKeepsPortraitPagesWhole() {
        portraitFirstPage = true
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)
        selectInSettings { selectFitMode(FitMode.HALF) }

        composeRule.onReaderScreen {
            assertHeightFitShown(page = 0)
            assertNoHalfPages(page = 0)
            tapLeftZone()
            assertHalfShown(page = 1, right = true)
            tapLeftZone()
            assertHalfShown(page = 1, right = false)
        }
    }

    @Test
    fun spreadDisablesHalfMode() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)
        selectInSettings { selectFitMode(FitMode.HALF) }
        composeRule.onReaderScreen { assertHalfShown(page = 0, right = true) }

        composeRule.onReaderScreen {
            openSettings()
            selectSpreadMode(SpreadMode.ON)
            assertSpreadActive(true)
            assertNoHalfPages(page = 0)
        }
    }

    @Test
    fun heightFitPansBeforeTurningThePage() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)
        selectInSettings { selectFitMode(FitMode.HEIGHT) }

        composeRule.onReaderScreen {
            assertHeightFitShown(page = 0)
            awaitPanBias(page = 0) { it == 1f }

            // The drag moves the view toward the left edge instead of paging.
            dragRight()
            awaitPanBias(page = 0) { it < 1f }
            assertHeightFitShown(page = 0)
        }
    }

    /** Opens the menu and the settings sheet, applies [block], then closes the sheet. */
    private fun selectInSettings(block: ReaderRobot.() -> Unit) {
        composeRule.onReaderScreen {
            tapCenterZone()
            openSettings()
            block()
        }
        Espresso.pressBack()
        composeRule.waitForIdle()
    }

    private companion object {
        const val SERVER_NAME = "FitMode E2E"
        const val BOOK_TITLE = "Landscape Book"

        fun page(width: Int, height: Int): MockResponse {
            val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            return MockResponse().setResponseCode(200).setBody(Buffer().write(out.toByteArray()))
        }

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Landscape Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="3"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
