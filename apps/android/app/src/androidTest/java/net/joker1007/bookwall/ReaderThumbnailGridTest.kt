package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The thumbnail overlay lists every page; picking one jumps there and closes
 * the overlay, while the close button and Back leave the page untouched.
 */
@RunWith(AndroidJUnit4::class)
class ReaderThumbnailGridTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        request.path!!.startsWith("/opds/books/1/pages/") -> png()
        else -> notFound()
    }

    @Test
    fun pickingAThumbnailJumpsToThatPage() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)

        composeRule.onReaderScreen {
            tapCenterZone()
            assertPageIndicator("1 / 12")

            openThumbnails()
            assertThumbnailsOrderedLeftToRight(0, 1)
            clickThumbnail(8)
            assertThumbnailsHidden()
            assertPageIndicator("9 / 12")

            openThumbnails()
            closeThumbnails()
            assertThumbnailsHidden()
            assertPageIndicator("9 / 12")
        }
    }

    private companion object {
        const val SERVER_NAME = "Thumbnail E2E"
        const val BOOK_TITLE = "Thumb Book"

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Thumb Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="12"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
