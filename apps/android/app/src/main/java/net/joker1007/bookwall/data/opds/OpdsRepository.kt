package net.joker1007.bookwall.data.opds

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import net.joker1007.bookwall.data.server.OpdsServer
import net.joker1007.bookwall.di.IoDispatcher
import net.joker1007.bookwall.network.FeedCache
import net.joker1007.bookwall.network.OkHttpClientFactory
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONException
import org.json.JSONObject
import org.xmlpull.v1.XmlPullParserException
import java.io.IOException
import javax.inject.Inject

sealed interface FeedResult {
    data class Success(val feed: OpdsFeed) : FeedResult
    data object AuthFailed : FeedResult
    data class HttpError(val code: Int) : FeedResult
    data object InvalidUrl : FeedResult
    data object ParseError : FeedResult
    data class NetworkError(val message: String?) : FeedResult
}

class OpdsRepository @Inject constructor(
    private val clientFactory: OkHttpClientFactory,
    private val parser: FeedParser,
    @IoDispatcher private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val feedCache: FeedCache = FeedCache(null),
) {
    /**
     * Fetches and parses the OPDS feed at [url] using [server]'s credentials.
     *
     * A Bookwall server is asked for the feed without the reading progress, so
     * that it holds while books are read, and the progress of its books is
     * fetched from the link the feed gives and shown as their pse:lastRead.
     */
    suspend fun fetchFeed(server: OpdsServer, url: String): FeedResult = withContext(ioDispatcher) {
        val request = try {
            feedRequest(url)
        } catch (_: IllegalArgumentException) {
            return@withContext FeedResult.InvalidUrl
        }
        val client = client(server)
        try {
            val result = client.newCall(request).execute().use { response ->
                when {
                    response.isSuccessful -> {
                        val body = response.body
                        try {
                            FeedResult.Success(parser.parse(body.byteStream()))
                        } catch (_: XmlPullParserException) {
                            FeedResult.ParseError
                        }
                    }
                    response.code == 401 -> FeedResult.AuthFailed
                    else -> FeedResult.HttpError(response.code)
                }
            }
            if (result is FeedResult.Success) FeedResult.Success(withProgress(client, url, result.feed)) else result
        } catch (e: IOException) {
            FeedResult.NetworkError(e.message)
        }
    }

    private fun client(server: OpdsServer): OkHttpClient {
        val client = clientFactory.forServer(server)
        val cache = feedCache.cache ?: return client
        return client.newBuilder().cache(cache).build()
    }

    /** The feed with the progress of its books, when the server gives it apart. */
    private fun withProgress(client: OkHttpClient, url: String, feed: OpdsFeed): OpdsFeed {
        val href = feed.progressHref ?: return feed
        val progressUrl = resolveOpdsHref(url, href) ?: return feed
        val progress = try {
            client.newCall(feedRequest(progressUrl)).execute().use { response ->
                if (!response.isSuccessful) return feed
                parseProgress(response.body.string())
            }
        } catch (_: IOException) {
            return feed
        } catch (_: JSONException) {
            return feed
        }
        return feed.withProgress(progress)
    }

    private fun feedRequest(url: String): Request =
        Request.Builder().url(url).header(PROGRESS_HEADER, "separate").get().build()

    private companion object {
        /** Asks a Bookwall server to leave the reading progress out of a feed. */
        const val PROGRESS_HEADER = "X-Bookwall-Progress"
    }
}

/** Where a book was left, as a Bookwall server gives it for a feed. */
data class BookProgress(
    /** 0-based. */
    val currentPage: Int,
    val lastReadAt: String?,
)

internal fun parseProgress(json: String): Map<Long, BookProgress> {
    val list = JSONObject(json).getJSONArray("progress")
    return (0 until list.length()).associate { index ->
        val read = list.getJSONObject(index)
        read.getLong("book_id") to BookProgress(
            currentPage = read.getInt("current_page"),
            lastReadAt = if (read.isNull("last_read_at")) null else read.getString("last_read_at"),
        )
    }
}

/** Shows [progress] on the streamed books of the feed; a book it leaves out has not been read. */
fun OpdsFeed.withProgress(progress: Map<Long, BookProgress>): OpdsFeed = copy(
    entries = entries.map { entry ->
        val pse = (entry as? OpdsEntry.Book)?.pse ?: return@map entry
        val read = entry.numericId?.let(progress::get)
        // pse:lastRead is 1-based while current_page is 0-based.
        entry.copy(
            pse = pse.copy(
                lastRead = read?.let { (it.currentPage + 1).coerceAtMost(pse.pageCount) },
                lastReadDate = read?.lastReadAt,
            ),
        )
    },
)

/** Resolves an OPDS [href] (absolute or relative) against [baseUrl]. */
fun resolveOpdsHref(baseUrl: String, href: String): String? =
    baseUrl.toHttpUrlOrNull()?.resolve(href)?.toString()
