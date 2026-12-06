package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.robot.onCatalogScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/** End-to-end: add a server, open its catalog, and filter the loaded entries client-side. */
@RunWith(AndroidJUnit4::class)
class CatalogFilterTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = feed(ACQUISITION_FEED)

    @Test
    fun filtersCatalogEntriesByQuery() {
        openCatalog(SERVER_NAME, awaitEntry = "Zzz Book")

        composeRule.onCatalogScreen {
            openFilter()
            // A prefix of the kept title: narrows to "Zzz Book" without the
            // filter field text itself echoing the full asserted title.
            typeFilter("Zzz B")
            assertEntryShown("Zzz Book")
            assertEntryAbsent("Aaa Book")
        }
    }

    private companion object {
        const val SERVER_NAME = "Filter E2E"

        val ACQUISITION_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/elements/1.1/">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds/recent" type="application/atom+xml"/>
              <entry>
                <title>Zzz Book</title>
                <id>urn:bookwall:book:1</id>
                <author><name>Aaa Author</name></author>
                <link rel="http://opds-spec.org/acquisition" href="/opds/books/1/file.cbz" type="application/vnd.comicbook+zip"/>
              </entry>
              <entry>
                <title>Aaa Book</title>
                <id>urn:bookwall:book:2</id>
                <author><name>Zzz Author</name></author>
                <link rel="http://opds-spec.org/acquisition" href="/opds/books/2/file.cbz" type="application/vnd.comicbook+zip"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
