package net.joker1007.bookwall

import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.feature.catalog.BookDetailTags
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end: from a book's detail sheet, tapping its series name navigates to
 * that series' OPDS sub-catalog (the atom rel="related" link on the entry).
 */
@RunWith(AndroidJUnit4::class)
class CatalogSeriesNavigationTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse =
        feed(if (request.path.orEmpty().contains("/series/")) SERIES_FEED else CATALOG_FEED)

    @Test
    fun tappingSeriesNameOpensTheSeriesCatalog() {
        openCatalog(SERVER_NAME, awaitEntry = "Book One")

        openBookDetail("Book One", awaitTag = BookDetailTags.SERIES_LINK)
        composeRule.onNodeWithTag(BookDetailTags.SERIES_LINK).performClick()

        // The series sub-catalog opens; its feed title shows in the top bar.
        waitForText("My Series")
    }

    private companion object {
        const val SERVER_NAME = "Series Nav E2E"

        val CATALOG_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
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
                          pse:count="2"/>
              </entry>
            </feed>
        """.trimIndent()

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
                          pse:count="2"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
