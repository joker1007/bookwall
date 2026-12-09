package net.joker1007.bookwall

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.espresso.Espresso
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import net.joker1007.bookwall.data.cache.AndroidCacheDownloadNotifier
import net.joker1007.bookwall.feature.catalog.BookDetailTags
import net.joker1007.bookwall.feature.downloads.DownloadsTags
import net.joker1007.bookwall.feature.reader.ReaderTags
import net.joker1007.bookwall.feature.servers.ServersScreenTags
import net.joker1007.bookwall.robot.onCatalogScreen
import net.joker1007.bookwall.robot.onDownloadsScreen
import net.joker1007.bookwall.robot.onServersScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * End-to-end offline cache flows: manual download with badge + delete, offline
 * open of the cached CBZ (server down), and the downloads screen.
 */
@RunWith(AndroidJUnit4::class)
class CacheE2ETest : OpdsE2eTest() {

    private val context: Context get() = composeRule.activity.applicationContext

    override fun respond(request: RecordedRequest): MockResponse = when {
        request.path == "/opds" -> feed(FEED)
        CBZ_PATH.matches(request.path!!) ->
            MockResponse().setResponseCode(200).setBody(Buffer().write(cbzBytes()))
        PAGE_PATH.containsMatchIn(request.path!!) -> png()
        else -> notFound()
    }

    @After
    fun restoreDeviceState() {
        restoreWifi()
        context.getSystemService(NotificationManager::class.java).cancelAll()
    }

    @Test
    fun downloadsFromDetailShowsBadgeAndDeletesCache() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)

        openBookDetail(BOOK_TITLE, awaitTag = BookDetailTags.DOWNLOAD_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.DOWNLOAD_BUTTON).performClick()

        // The background worker completes the download; the badge turns into a check.
        composeRule.waitUntil(DOWNLOAD_TIMEOUT) {
            composeRule.onAllNodesWithContentDescription("ダウンロード済み").fetchSemanticsNodes().isNotEmpty()
        }

        waitForTag(BookDetailTags.DELETE_CACHE_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.DELETE_CACHE_BUTTON).performClick()
        composeRule.onNodeWithTag(BookDetailTags.DELETE_CACHE_CONFIRM).performClick()

        // testTag が clickable セルにマージされるため contentDescription で判定する。
        composeRule.waitUntil(TIMEOUT) {
            composeRule.onAllNodesWithContentDescription("ダウンロード済み").fetchSemanticsNodes().isEmpty()
        }
    }

    @Test
    fun opensCachedBookOfflineFromDownloadsScreen() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)

        openBookDetail(BOOK_TITLE, awaitTag = BookDetailTags.DOWNLOAD_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.DOWNLOAD_BUTTON).performClick()
        composeRule.waitUntil(DOWNLOAD_TIMEOUT) {
            composeRule.onAllNodesWithContentDescription("ダウンロード済み").fetchSemanticsNodes().isNotEmpty()
        }

        // Everything from here on must work without the server.
        server.shutdown()

        Espresso.pressBack() // close the detail sheet
        composeRule.waitForIdle()
        Espresso.pressBack() // catalog -> servers
        composeRule.onServersScreen { assertScreenDisplayed() }
        composeRule.onNodeWithTag(ServersScreenTags.DOWNLOADS_BUTTON).performClick()

        waitForText(BOOK_TITLE)
        composeRule.onNodeWithText(BOOK_TITLE).performClick()

        // The cached CBZ opens in the image reader fully offline.
        waitForTag(ReaderTags.PAGER)
    }

    @Test
    fun opensDownloadsScreenFromTheCatalogMenu() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)

        composeRule.onCatalogScreen { openDownloads() }
        waitForTag(DownloadsTags.ROOT)

        Espresso.pressBack()
        composeRule.onCatalogScreen { assertDisplayed() }
    }

    @Test
    fun deletesSelectedBooksTogether() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        download(BOOK_TITLE)
        download(SECOND_BOOK_TITLE)

        composeRule.onCatalogScreen { openDownloads() }
        waitForText(SECOND_BOOK_TITLE)
        composeRule.onDownloadsScreen {
            assertBooksFromServer(SERVER_NAME, count = 2)
            longPressBook(BOOK_TITLE)
            assertSelectionCount(1)
            assertBookSelected(BOOK_TITLE, true)
            assertBookSelected(SECOND_BOOK_TITLE, false)

            tapBook(SECOND_BOOK_TITLE)
            assertSelectionCount(2)

            tapBook(BOOK_TITLE)
            assertSelectionCount(1)
            selectAll()
            assertSelectionCount(2)

            deleteSelected()
        }
        waitForTag(DownloadsTags.EMPTY_MESSAGE)
    }

    @Test
    fun backLeavesSelectionModeBeforeTheScreen() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        download(BOOK_TITLE)

        composeRule.onCatalogScreen { openDownloads() }
        waitForText(BOOK_TITLE)
        composeRule.onDownloadsScreen {
            startSelection()
            assertSelectionCount(0)
        }

        Espresso.pressBack()
        waitForTag(DownloadsTags.SELECT_BUTTON)
        composeRule.onDownloadsScreen { assertDisplayed() }
    }

    @Test
    fun autoCachesTheBookOpenedInTheReader() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)

        // Default settings: auto-cache on read is ON. Just read the book.
        openReader(BOOK_TITLE)

        Espresso.pressBack() // reader -> catalog
        composeRule.waitUntil(DOWNLOAD_TIMEOUT) {
            composeRule.onAllNodesWithContentDescription("ダウンロード済み").fetchSemanticsNodes().isNotEmpty()
        }
    }

    @Test
    fun cancelsDownloadOnMeteredNetworkAndNotifies() {
        openCatalog(SERVER_NAME, awaitEntry = BOOK_TITLE)
        useMeteredNetwork()

        openBookDetail(BOOK_TITLE, awaitTag = BookDetailTags.DOWNLOAD_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.DOWNLOAD_BUTTON).performClick()

        composeRule.waitUntil(DOWNLOAD_TIMEOUT) { cancelNotificationText() != null }
        assertTrue(cancelNotificationText()!!.contains("「$BOOK_TITLE」"))
        // The book is no longer queued, so the detail sheet offers the download again.
        waitForTag(BookDetailTags.DOWNLOAD_BUTTON)
    }

    private fun download(title: String) {
        openBookDetail(title, awaitTag = BookDetailTags.DOWNLOAD_BUTTON)
        composeRule.onNodeWithTag(BookDetailTags.DOWNLOAD_BUTTON).performClick()
        waitForTag(BookDetailTags.DELETE_CACHE_BUTTON, DOWNLOAD_TIMEOUT)
        Espresso.pressBack()
        composeRule.waitForIdle()
    }

    private fun useMeteredNetwork() {
        shell("svc wifi disable")
        composeRule.waitUntil(NETWORK_TIMEOUT) { activeNetworkUnmetered() == false }
    }

    /** Later tests download over Wi-Fi, so wait until it is back as the active network. */
    private fun restoreWifi() {
        shell("svc wifi enable")
        composeRule.waitUntil(NETWORK_TIMEOUT) { activeNetworkUnmetered() == true }
    }

    private fun activeNetworkUnmetered(): Boolean? {
        val connectivity = context.getSystemService(ConnectivityManager::class.java)
        val caps = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return null
        return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    }

    private fun cancelNotificationText(): String? =
        context.getSystemService(NotificationManager::class.java).activeNotifications
            .firstOrNull { it.id == AndroidCacheDownloadNotifier.NOTIFICATION_ID }
            ?.notification?.extras?.getCharSequence(Notification.EXTRA_TEXT)?.toString()

    private fun shell(command: String) {
        InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command).close()
    }

    private companion object {
        const val SERVER_NAME = "Cache E2E"
        const val BOOK_TITLE = "Cache Book"
        const val SECOND_BOOK_TITLE = "Second Book"
        val CBZ_PATH = Regex("/opds/books/[12]/file\\.cbz")
        val PAGE_PATH = Regex("^/opds/books/[12]/pages/")
        const val DOWNLOAD_TIMEOUT = 30_000L
        const val NETWORK_TIMEOUT = 20_000L

        fun cbzBytes(): ByteArray {
            val out = ByteArrayOutputStream()
            ZipOutputStream(out).use { zip ->
                listOf("001.png", "002.png").forEach { name ->
                    zip.putNextEntry(ZipEntry(name))
                    zip.write(pngBytes())
                    zip.closeEntry()
                }
            }
            return out.toByteArray()
        }

        val FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom"
                  xmlns:dc="http://purl.org/dc/elements/1.1/"
                  xmlns:pse="http://vaemendis.net/opds-pse/ns">
              <title>Recent</title>
              <id>urn:bookwall:recent</id>
              <link rel="self" href="/opds" type="application/atom+xml"/>
              <entry>
                <title>Cache Book</title>
                <id>urn:bookwall:book:1</id>
                <author><name>Author A</name></author>
                <link rel="http://opds-spec.org/acquisition"
                      href="/opds/books/1/file.cbz" type="application/x-cbz" length="1024"/>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/1/pages/{pageNumber}" type="image/jpeg"
                          pse:count="2"/>
              </entry>
              <entry>
                <title>Second Book</title>
                <id>urn:bookwall:book:2</id>
                <link rel="http://opds-spec.org/acquisition"
                      href="/opds/books/2/file.cbz" type="application/x-cbz" length="1024"/>
                <pse:link rel="http://vaemendis.net/opds-pse/stream"
                          href="/opds/books/2/pages/{pageNumber}" type="image/jpeg"
                          pse:count="2"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
