package net.joker1007.bookwall.data.opds

import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import net.joker1007.bookwall.data.server.OpdsServer
import net.joker1007.bookwall.di.IoDispatcher
import net.joker1007.bookwall.network.OkHttpClientFactory
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import javax.inject.Inject

/** Bulk book actions only a Bookwall server offers, advertised by links on its acquisition feeds. */
class BookActionsRepository @Inject constructor(
    private val clientFactory: OkHttpClientFactory,
    @IoDispatcher private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) {
    suspend fun addFavorites(server: OpdsServer, favoritesUrl: String, bookIds: List<Long>): Boolean =
        postBookIds(server, favoritesUrl, bookIds)

    /** [collectionUrl] is the collection's entry href in the collections navigation feed. */
    suspend fun addToCollection(server: OpdsServer, collectionUrl: String, bookIds: List<Long>): Boolean =
        postBookIds(server, "${collectionUrl.trimEnd('/')}/books", bookIds)

    private suspend fun postBookIds(server: OpdsServer, url: String, bookIds: List<Long>): Boolean {
        val body = JSONObject().put("book_ids", JSONArray(bookIds)).toString()
        return withContext(ioDispatcher) {
            try {
                val request = Request.Builder().url(url).post(body.toRequestBody(JSON_MEDIA_TYPE)).build()
                clientFactory.forServer(server).newCall(request).execute().use { it.isSuccessful }
            } catch (_: IOException) {
                false
            } catch (_: IllegalArgumentException) {
                false
            }
        }
    }

    private companion object {
        val JSON_MEDIA_TYPE = "application/json".toMediaType()
    }
}
