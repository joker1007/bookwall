package net.joker1007.bookwall

import androidx.compose.ui.test.onAllNodesWithTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.feature.reader.ReaderTags
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.TimeUnit

/**
 * The reader shows a per-page spinner while the server is still preparing a
 * streamed page image, and hides it once the page renders.
 */
@RunWith(AndroidJUnit4::class)
class ReaderPageLoadingTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        // Simulate slow server-side page extraction.
        request.path!!.startsWith("/opds/books/1/pages/") -> png().setBodyDelay(PAGE_DELAY_MS, TimeUnit.MILLISECONDS)
        else -> notFound()
    }

    @Test
    fun showsASpinnerUntilTheStreamedPageArrives() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        openReader(BOOK_TITLE)

        // The spinner shows after its grace period while the page is delayed...
        waitForTag(ReaderTags.PAGE_LOADING)
        // ...and disappears once the image arrives.
        composeRule.waitUntil(PAGE_DELAY_MS + TIMEOUT) {
            composeRule.onAllNodesWithTag(ReaderTags.PAGE_LOADING).fetchSemanticsNodes().isEmpty()
        }
    }

    private companion object {
        const val SERVER_NAME = "PageLoading E2E"
        const val BOOK_TITLE = "Slow Book"
        const val PAGE_DELAY_MS = 2_000L

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Slow Book</title>
                <id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="3"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
