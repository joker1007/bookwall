package net.joker1007.bookwall

import android.graphics.Bitmap
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import net.joker1007.bookwall.feature.catalog.BookDetailTags
import net.joker1007.bookwall.feature.reader.ReaderTags
import net.joker1007.bookwall.robot.onCatalogScreen
import net.joker1007.bookwall.robot.onServerForm
import net.joker1007.bookwall.robot.onServersScreen
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Before
import org.junit.Rule
import java.io.ByteArrayOutputStream

/**
 * Base for end-to-end tests that drive the app against a fake OPDS server.
 * Starts the server, keeps runs independent by removing every registered
 * server before and after, and offers the navigation steps the tests share.
 */
abstract class OpdsE2eTest {

    @get:Rule
    val composeRule = createAndroidComposeRule<MainActivity>()

    protected lateinit var server: MockWebServer

    protected abstract fun respond(request: RecordedRequest): MockResponse

    @Before
    fun startServer() {
        server = MockWebServer().apply {
            dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse = respond(request)
            }
            start()
        }
        deleteAllServers()
    }

    @After
    fun stopServer() {
        deleteAllServers()
        server.shutdown()
    }

    /** Registers the fake server, opens its catalog and waits for [awaitEntry] to load. */
    protected fun openCatalog(serverName: String, awaitEntry: String) {
        val baseUrl = server.url("/opds").toString()
        composeRule.onServersScreen { clickAdd() }
        composeRule.onServerForm {
            enterName(serverName)
            enterUrl(baseUrl)
            save()
        }
        waitForText(serverName)
        composeRule.onNodeWithText(serverName).performClick()
        composeRule.onCatalogScreen { assertDisplayed() }
        waitForText(awaitEntry)
    }

    /** Opens the detail sheet of [title] and waits until [awaitTag] is offered. */
    protected fun openBookDetail(title: String, awaitTag: String) {
        composeRule.onNodeWithText(title).performClick()
        waitForTag(awaitTag)
    }

    protected fun openReader(title: String) {
        openBookDetail(title, BookDetailTags.READ_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.READ_BUTTON).performClick()
        waitForTag(ReaderTags.PAGER)
    }

    protected fun waitForText(text: String, timeoutMillis: Long = TIMEOUT) {
        composeRule.waitUntil(timeoutMillis) {
            composeRule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        }
    }

    protected fun waitForTag(tag: String, timeoutMillis: Long = TIMEOUT) {
        composeRule.waitUntil(timeoutMillis) {
            composeRule.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()
        }
    }

    /** Deleting a server cascades to its cached books. */
    private fun deleteAllServers() {
        composeRule.waitForIdle()
        repeat(MAX_SERVERS) {
            val deletes = composeRule.onAllNodesWithContentDescription("削除").fetchSemanticsNodes()
            if (deletes.isEmpty()) return
            composeRule.onAllNodesWithContentDescription("削除")[0].performClick()
            composeRule.waitForIdle()
        }
    }

    protected companion object {
        const val TIMEOUT = 5_000L
        private const val MAX_SERVERS = 20

        fun feed(body: String): MockResponse = MockResponse().setResponseCode(200).setBody(body)

        fun png(): MockResponse = MockResponse().setResponseCode(200).setBody(Buffer().write(pngBytes()))

        fun notFound(): MockResponse = MockResponse().setResponseCode(404)

        fun png(width: Int, height: Int): MockResponse =
            MockResponse().setResponseCode(200).setBody(Buffer().write(pngBytes(width, height)))

        fun pngBytes(width: Int = 4, height: Int = 4): ByteArray {
            val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            val out = ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            return out.toByteArray()
        }
    }
}
