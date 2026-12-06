package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end coverage for pinch-zoom in the image reader: pinching magnifies the
 * page, a swipe while zoomed does not page (which would reset the zoom), and an
 * explicit page turn resets back to fit.
 */
@RunWith(AndroidJUnit4::class)
class ReaderZoomTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        request.path!!.startsWith("/opds/books/1/pages/") -> png()
        else -> notFound()
    }

    @Test
    fun pinchZoomsAndPageTurnResetsIt() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)

        composeRule.onReaderScreen {
            // Pinching out magnifies the current page.
            pinchToZoom()
            assertZoomed()

            // While zoomed, a swipe pans instead of paging: the page never
            // settles on a new index, so the zoom is still in effect.
            swipePage()
            assertZoomed()

            // An explicit tap-zone page turn changes the page and resets to fit.
            tapLeftZone()
            assertNotZoomed()
        }
    }

    private companion object {
        const val SERVER_NAME = "Zoom E2E"
        const val BOOK_TITLE = "Zoomable Book"

        // The reader opens on page 1 (no pse:lastRead) so a forward tap turns a page.
        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Zoomable Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="4"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
