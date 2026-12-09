package net.joker1007.bookwall

import androidx.test.ext.junit.runners.AndroidJUnit4
import net.joker1007.bookwall.robot.onCatalogScreen
import net.joker1007.bookwall.ui.fastscroll.FastScrollTags
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A long catalog shows a thumb at the end edge while it scrolls. Dragging the
 * thumb jumps through the whole list and names the position being passed.
 */
@RunWith(AndroidJUnit4::class)
class CatalogFastScrollTest : OpdsE2eTest() {

    override fun respond(request: RecordedRequest): MockResponse = when (request.path) {
        "/opds" -> feed(FEED)
        else -> notFound()
    }

    @Test
    fun draggingTheThumbJumpsThroughTheList() {
        openCatalog(SERVER_NAME, awaitEntry = "Alpha 01")

        composeRule.onCatalogScreen {
            assertFastScrollThumbAbsent()
            scrollListDown()
        }
        waitForTag(FastScrollTags.THUMB)

        composeRule.onCatalogScreen {
            holdFastScrollThumb(fraction = 1f)
            assertFastScrollLabel("Z")
            assertEntryShown("Zulu $BOOKS_PER_GROUP")
            releaseFastScrollThumb()

            holdFastScrollThumb(fraction = -1f)
            assertFastScrollLabel("A")
            assertEntryShown("Alpha 01")
            releaseFastScrollThumb()
        }
    }

    private companion object {
        const val SERVER_NAME = "FastScroll E2E"
        const val BOOKS_PER_GROUP = 40

        val FEED = buildString {
            append("""<?xml version="1.0" encoding="UTF-8"?>""")
            append("""<feed xmlns="http://www.w3.org/2005/Atom"><title>All</title><id>urn:bookwall:all</id>""")
            append("""<link rel="self" href="/opds" type="application/atom+xml"/>""")
            listOf("Alpha", "Zulu").forEachIndexed { group, name ->
                for (i in 1..BOOKS_PER_GROUP) {
                    val id = group * BOOKS_PER_GROUP + i
                    append("<entry><title>$name %02d</title><id>urn:bookwall:book:$id</id>".format(i))
                    append("""<link rel="http://opds-spec.org/acquisition" href="/opds/books/$id/download" """)
                    append("""type="application/x-cbz"/></entry>""")
                }
            }
            append("</feed>")
        }
    }
}
