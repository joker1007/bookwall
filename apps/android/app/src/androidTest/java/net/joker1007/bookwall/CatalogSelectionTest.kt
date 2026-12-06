package net.joker1007.bookwall

import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.espresso.Espresso
import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.feature.catalog.CatalogTags
import net.joker1007.bookwall.robot.onCatalogScreen
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import okio.Buffer
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.util.concurrent.CopyOnWriteArrayList
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * Long-pressing a book starts selection mode, where the picked books are
 * downloaded, favorited, collected or dropped from the cache together.
 * Favorites and collections exist only on a Bookwall server.
 */
@RunWith(AndroidJUnit4::class)
class CatalogSelectionTest : OpdsE2eTest() {

    private var bookwallServer = true
    private val posts = CopyOnWriteArrayList<Pair<String, String>>()

    override fun respond(request: RecordedRequest): MockResponse {
        val path = request.path!!
        return when {
            request.method == "POST" -> {
                posts += path to request.body.readUtf8()
                MockResponse().setResponseCode(204)
            }
            path == "/opds" -> feed(booksFeed(bookwallServer))
            path == "/opds/collections" -> feed(COLLECTIONS_FEED)
            CBZ_PATH.matches(path) -> MockResponse().setResponseCode(200).setBody(Buffer().write(cbzBytes()))
            else -> notFound()
        }
    }

    @Test
    fun longPressStartsSelectionAndBackLeavesIt() {
        openCatalog(SERVER_NAME, awaitEntry = FIRST)

        composeRule.onCatalogScreen {
            longPressBook(FIRST)
            assertSelectionCount(1)
            assertBookSelected(FIRST, true)
            assertBookSelected(SECOND, false)

            tapBook(SECOND)
            assertSelectionCount(2)
            tapBook(FIRST)
            assertSelectionCount(1)
            selectAll()
            assertSelectionCount(2)
        }

        Espresso.pressBack()
        composeRule.onCatalogScreen {
            assertNotSelecting()
            assertDisplayed()
        }
    }

    @Test
    fun favoritesSelectedBooksOnABookwallServer() {
        openCatalog(SERVER_NAME, awaitEntry = FIRST)

        composeRule.onCatalogScreen {
            longPressBook(FIRST)
            tapBook(SECOND)
            assertBookwallActionsShown(true)
            favoriteSelected()
        }

        waitForText("2 件をお気に入りに追加しました")
        assertEquals(listOf("/opds/favorites" to """{"book_ids":[1,2]}"""), posts.toList())
        composeRule.onCatalogScreen { assertNotSelecting() }
    }

    @Test
    fun addsSelectedBooksToAPickedCollection() {
        openCatalog(SERVER_NAME, awaitEntry = FIRST)

        composeRule.onCatalogScreen {
            longPressBook(SECOND)
            openCollectionPicker()
        }
        waitForTag(CatalogTags.COLLECTION_PICKER)
        composeRule.onNodeWithText("Manga").performClick()

        waitForText("1 件を「Manga」に追加しました")
        assertEquals(listOf("/opds/collections/7/books" to """{"book_ids":[2]}"""), posts.toList())
    }

    @Test
    fun hidesBookwallActionsOnOtherServers() {
        bookwallServer = false
        openCatalog(SERVER_NAME, awaitEntry = FIRST)

        composeRule.onCatalogScreen {
            longPressBook(FIRST)
            assertBookwallActionsShown(false)
        }
    }

    @Test
    fun downloadsAndRemovesSelectedBooksTogether() {
        openCatalog(SERVER_NAME, awaitEntry = FIRST)

        composeRule.onCatalogScreen {
            longPressBook(FIRST)
            selectAll()
            downloadSelected()
        }
        waitForText("2 件をダウンロードキューに追加しました")
        waitForDownloadedBadges(2)

        composeRule.onCatalogScreen {
            longPressBook(FIRST)
            selectAll()
            removeSelectedCache()
        }
        waitForDownloadedBadges(0)
    }

    // testTag が clickable セルにマージされるため contentDescription で判定する。
    private fun waitForDownloadedBadges(count: Int) {
        composeRule.waitUntil(DOWNLOAD_TIMEOUT) {
            composeRule.onAllNodesWithContentDescription("ダウンロード済み").fetchSemanticsNodes().size == count
        }
    }

    private companion object {
        const val SERVER_NAME = "Selection E2E"
        const val FIRST = "First Book"
        const val SECOND = "Second Book"
        const val DOWNLOAD_TIMEOUT = 30_000L
        const val REL = "https://bookwall.joker1007.net/rel"
        val CBZ_PATH = Regex("/opds/books/[12]/file\\.cbz")

        fun cbzBytes(): ByteArray {
            val out = ByteArrayOutputStream()
            ZipOutputStream(out).use { zip ->
                zip.putNextEntry(ZipEntry("001.png"))
                zip.write(pngBytes())
                zip.closeEntry()
            }
            return out.toByteArray()
        }

        fun booksFeed(bookwall: Boolean): String {
            // Kept on one line so trimIndent() below still strips the indent before the XML declaration.
            val capabilities = if (bookwall) {
                """<link rel="$REL/favorites" href="/opds/favorites"/><link rel="$REL/collections" href="/opds/collections"/>"""
            } else {
                ""
            }
            return """
                <?xml version="1.0" encoding="UTF-8"?>
                <feed xmlns="http://www.w3.org/2005/Atom">
                  <title>Recent</title>
                  <id>urn:bookwall:recent</id>
                  <link rel="self" href="/opds" type="application/atom+xml"/>
                  $capabilities
                  <entry>
                    <title>First Book</title>
                    <id>urn:bookwall:book:1</id>
                    <link rel="http://opds-spec.org/acquisition"
                          href="/opds/books/1/file.cbz" type="application/x-cbz" length="1024"/>
                  </entry>
                  <entry>
                    <title>Second Book</title>
                    <id>urn:bookwall:book:2</id>
                    <link rel="http://opds-spec.org/acquisition"
                          href="/opds/books/2/file.cbz" type="application/x-cbz" length="1024"/>
                  </entry>
                </feed>
            """.trimIndent()
        }

        val COLLECTIONS_FEED = """
            <?xml version="1.0" encoding="UTF-8"?>
            <feed xmlns="http://www.w3.org/2005/Atom">
              <title>Collections</title>
              <id>urn:bookwall:collections</id>
              <entry>
                <title>Manga</title>
                <id>urn:bookwall:collection:7</id>
                <link rel="subsection" href="/opds/collections/7" type="application/atom+xml"/>
              </entry>
            </feed>
        """.trimIndent()
    }
}
