package net.joker1007.bookwall

import androidx.test.espresso.Espresso
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.data.reader.SpreadMode
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * In a spread, a landscape page is usually two pages scanned as one. With the
 * setting on it is shown alone instead of being paired with a neighbor.
 */
@RunWith(AndroidJUnit4::class)
class ReaderWideSpreadTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        request.path == "/opds/books/1/pages/1" -> png(width = 400, height = 200)
        request.path!!.startsWith("/opds/books/1/pages/") -> png(width = 200, height = 400)
        else -> notFound()
    }

    @Test
    fun pairsEveryPageByDefault() {
        openSpreadReader(widePagesSingle = false)

        composeRule.onReaderScreen {
            assertPageIndicator("1 / 5")
            tapLeftZone()
            assertPageIndicator("3 / 5")
        }
    }

    @Test
    fun showsAWidePageAlone() {
        openSpreadReader(widePagesSingle = true)

        // Page 2 is wide: 1 | 2 | 3-4 | 5.
        composeRule.onReaderScreen {
            assertPageIndicator("1 / 5")
            tapLeftZone()
            assertPageIndicator("2 / 5")
            tapLeftZone()
            assertPageIndicator("3 / 5")
            tapLeftZone()
            assertPageIndicator("5 / 5")
        }
    }

    private fun openSpreadReader(widePagesSingle: Boolean) {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)
        composeRule.onReaderScreen {
            tapCenterZone()
            openSettings()
            selectSpreadMode(SpreadMode.ON)
            if (widePagesSingle) toggleWidePagesSingle()
        }
        Espresso.pressBack()
        composeRule.waitForIdle()
    }

    private companion object {
        const val SERVER_NAME = "WideSpread E2E"
        const val BOOK_TITLE = "Mixed Book"

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Mixed Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="5"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
