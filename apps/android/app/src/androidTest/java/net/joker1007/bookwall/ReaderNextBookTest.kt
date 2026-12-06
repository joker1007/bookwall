package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.feature.reader.ReaderTags
import net.joker1007.bookwall.robot.onReaderScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end: open the first PSE book from the catalog, reach its last page, and
 * roll over to the next volume in the same series via the confirmation dialog.
 * The reader learns the next volume by fetching the book's series sub-catalog
 * (advertised as an atom rel="related" link on the entry).
 */
@RunWith(AndroidJUnit4::class)
class ReaderNextBookTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse =
        feed(if (request.path.orEmpty().contains("/series/")) SERIES_FEED else CATALOG_FEED)

    @Test
    fun rollsOverToTheNextBookFromTheLastPage() {
        openCatalog(SERVER_NAME, awaitEntry = "Book One")

        // "Book One" starts on its last page (pse:lastRead).
        openReader("Book One")

        // Advancing past the last page offers the next book; confirm it.
        composeRule.onReaderScreen {
            tapLeftZone()
            assertNextBookDialogShown()
            confirmNextBook()
        }

        // The second book's reader is now shown; open the menu to read its title.
        waitForTag(ReaderTags.PAGER)
        composeRule.onReaderScreen { tapCenterZone() }
        waitForText("Book Two")
    }

    private companion object {
        const val SERVER_NAME = "NextBook E2E"

        // Catalog feed: two image (PSE) books in one series. "Book One" opens on
        // its last page (pse:lastRead == pse:count) and links to its series feed.
        val CATALOG_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:dc="http://purl.org/dc/elements/1.1/"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds/recent" type="application/atom+xml"/>
              <entry>
                <title>Book One</title>
                <id>urn:bookwall:book:1</id>
                <link rel="related" href="/opds/series/1" title="My Series"
                      type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="2" pse:lastRead="2"/>
              </entry>
              <entry>
                <title>Book Two</title>
                <id>urn:bookwall:book:2</id>
                <link rel="related" href="/opds/series/1" title="My Series"
                      type="application/atom+xml;profile=opds-catalog;kind=acquisition"/>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/2/pages/{pageNumber}" type="image/jpeg"
                          pse:count="3"/>
              </entry>
            </feed>
        """.trimIndent()

        // Series feed: the same books in volume order, so the reader rolls over
        // from Book One to Book Two.
        val SERIES_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>My Series</title>
              <id>urn:bookwall:series:1</id>
              <link rel="self" href="/opds/series/1" type="application/atom+xml"/>
              <entry>
                <title>Book One</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="2" pse:lastRead="2"/>
              </entry>
              <entry>
                <title>Book Two</title>
                <id>urn:bookwall:book:2</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/2/pages/{pageNumber}" type="image/jpeg"
                          pse:count="3"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
