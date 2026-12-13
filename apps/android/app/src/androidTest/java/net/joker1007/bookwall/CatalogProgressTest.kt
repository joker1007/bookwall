package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.feature.catalog.BookDetailTags
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * End-to-end: a Bookwall feed asked for without its progress links to the
 * progress of its books, which the book detail shows.
 */
@RunWith(AndroidJUnit4::class)
class CatalogProgressTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.getHeader("X-Bookwall-Progress") != "separate" -> MockResponse().setResponseCode(400)
        request.requestUrl?.queryParameter("view") == "progress" ->
            MockResponse().setResponseCode(200).setHeader("Content-Type", "application/json").setBody(PROGRESS)
        else -> feed(CATALOG_FEED)
    }

    @Test
    fun bookDetailShowsTheProgressFetchedApart() {
        openCatalog(SERVER_NAME, awaitEntry = "Book One")

        openBookDetail("Book One", awaitTag = BookDetailTags.READ_BUTTON)

        waitForText("進捗: 3 / 5 ページ")
    }

    private companion object {
        const val SERVER_NAME = "Progress E2E"

        val CATALOG_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <link rel="https://bookwall.joker1007.net/rel/progress" href="/opds?view=progress" type="application/json"/>
              <entry>
                <title>Book One</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="5"/>
              </entry>
            </feed>
        """.trimIndent()

        val PROGRESS = """
            {"progress":[{"book_id":1,"current_page":2,"progress_fraction":0.4,"last_read_at":"2026-12-01T00:00:00Z"}]}
        """.trimIndent()
    }
}
