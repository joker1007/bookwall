package net.joker1007.bookwall.data.opds

import kotlinx.coroutines.test.runTest
import net.joker1007.bookwall.data.server.OpdsServer
import net.joker1007.bookwall.network.FeedCache
import net.joker1007.bookwall.network.OkHttpClientFactory
import okhttp3.Cache
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TemporaryFolder
import org.junit.Test
import org.kxml2.io.KXmlParser
import org.xmlpull.v1.XmlPullParser
import java.io.InputStream

class OpdsRepositoryTest {

    private lateinit var server: MockWebServer
    private lateinit var repository: OpdsRepository

    /** FeedParser backed by kxml2 so it runs off-device (no android.util.Xml). */
    private val feedParser = object : FeedParser {
        private val core = OpdsParser()
        override fun parse(input: InputStream): OpdsFeed {
            val pull = KXmlParser().apply {
                setFeature(XmlPullParser.FEATURE_PROCESS_NAMESPACES, false)
                setInput(input, "UTF-8")
            }
            return core.parse(pull)
        }
    }

    @Before
    fun setUp() {
        server = MockWebServer().apply { start() }
        repository = OpdsRepository(OkHttpClientFactory(OkHttpClient()), feedParser)
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    private fun server() = OpdsServer(name = "t", baseUrl = server.url("/opds").toString())

    @Test
    fun `fetchFeed parses a successful response`() = runTest {
        server.enqueue(MockResponse().setResponseCode(200).setBody(FEED))

        val result = repository.fetchFeed(server(), server.url("/opds").toString())

        assertTrue(result is FeedResult.Success)
        assertEquals("Bookwall", (result as FeedResult.Success).feed.title)
    }

    @Test
    fun `fetchFeed maps 401 to AuthFailed`() = runTest {
        server.enqueue(MockResponse().setResponseCode(401))
        assertEquals(FeedResult.AuthFailed, repository.fetchFeed(server(), server.url("/opds").toString()))
    }

    @Test
    fun `fetchFeed maps 500 to HttpError`() = runTest {
        server.enqueue(MockResponse().setResponseCode(500))
        assertEquals(FeedResult.HttpError(500), repository.fetchFeed(server(), server.url("/opds").toString()))
    }

    @get:Rule
    val folder = TemporaryFolder()

    private fun lastReads(result: FeedResult): List<Int?> =
        (result as FeedResult.Success).feed.entries.filterIsInstance<OpdsEntry.Book>().map { it.pse?.lastRead }

    @Test
    fun `fetchFeed merges the progress a Bookwall feed links to`() = runTest {
        server.enqueue(MockResponse().setResponseCode(200).setBody(SPLIT_FEED))
        server.enqueue(MockResponse().setResponseCode(200).setBody(PROGRESS))

        val result = repository.fetchFeed(server(), server.url("/opds/recent").toString())

        assertEquals(listOf(3, null), lastReads(result))
        val book = (result as FeedResult.Success).feed.entries.first() as OpdsEntry.Book
        assertEquals("2026-12-01T00:00:00Z", book.pse?.lastReadDate)
        val feedRequest = server.takeRequest()
        assertEquals("separate", feedRequest.getHeader("X-Bookwall-Progress"))
        assertEquals("/opds/recent?view=progress", server.takeRequest().path)
    }

    @Test
    fun `fetchFeed keeps the feed when its progress cannot be fetched`() = runTest {
        server.enqueue(MockResponse().setResponseCode(200).setBody(SPLIT_FEED))
        server.enqueue(MockResponse().setResponseCode(500))

        val result = repository.fetchFeed(server(), server.url("/opds/recent").toString())

        assertEquals(listOf(null, null), lastReads(result))
    }

    @Test
    fun `fetchFeed revalidates a kept feed with its ETag`() = runTest {
        val cache = Cache(folder.newFolder("feeds"), 1024L * 1024L)
        val cached = OpdsRepository(OkHttpClientFactory(OkHttpClient()), feedParser, feedCache = FeedCache(cache))
        val tag = "private, no-cache"
        server.enqueue(MockResponse().setBody(SPLIT_FEED).setHeader("ETag", "\"feed\"").setHeader("Cache-Control", tag))
        server.enqueue(MockResponse().setBody(PROGRESS).setHeader("ETag", "\"p1\"").setHeader("Cache-Control", tag))
        server.enqueue(MockResponse().setResponseCode(304).setHeader("ETag", "\"feed\""))
        server.enqueue(MockResponse().setBody(PROGRESS_LATER).setHeader("ETag", "\"p2\"").setHeader("Cache-Control", tag))
        val url = server.url("/opds/recent").toString()

        cached.fetchFeed(server(), url)
        val again = cached.fetchFeed(server(), url)

        assertEquals(listOf(5, null), lastReads(again))
        repeat(2) { server.takeRequest() }
        assertEquals("\"feed\"", server.takeRequest().getHeader("If-None-Match"))
        assertEquals("\"p1\"", server.takeRequest().getHeader("If-None-Match"))
    }

    @Test
    fun `parseProgress reads the progress of each book`() {
        val progress = parseProgress(PROGRESS)
        assertEquals(BookProgress(currentPage = 2, lastReadAt = "2026-12-01T00:00:00Z"), progress[1L])
        assertNull(progress[2L])
    }

    @Test
    fun `resolveOpdsHref resolves absolute path against base`() {
        val resolved = resolveOpdsHref("https://host/opds", "/opds/books/42/file.cbz")
        assertEquals("https://host/opds/books/42/file.cbz", resolved)
    }

    private companion object {
        val SPLIT_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title><id>urn:bookwall:recent</id>
              <link rel="https://bookwall.joker1007.net/rel/progress" href="/opds/recent?view=progress"/>
              <entry><title>Comic</title><id>urn:bookwall:book:1</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/1/pages/{pageNumber}" pse:count="5"/>
              </entry>
              <entry><title>Unread</title><id>urn:bookwall:book:2</id>
                <pse:link rel="http://vaemendis.net/opds-pse/stream" href="/opds/books/2/pages/{pageNumber}" pse:count="5"/>
              </entry>
            </feed>
        """.trimIndent()

        val PROGRESS = """
            {"progress":[{"book_id":1,"current_page":2,"progress_fraction":0.5,"last_read_at":"2026-12-01T00:00:00Z"}]}
        """.trimIndent()

        val PROGRESS_LATER = """
            {"progress":[{"book_id":1,"current_page":9,"progress_fraction":1.0,"last_read_at":"2026-12-02T00:00:00Z"}]}
        """.trimIndent()

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom">
              <title>Bookwall</title>
              <id>urn:bookwall:root</id>
              <link rel="self" href="/opds" type="application/atom+xml;profile=opds-catalog;kind=navigation"/>
              <entry>
                <title>Recent</title>
                <id>urn:bookwall:nav:Recent</id>
                <link rel="subsection" href="/opds/recent" type="application/atom+xml"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
